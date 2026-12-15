//! AMD records changing state each frame. Retain the list allocator and
//! imported wgpu allocations to a private fence on the existing direct queue.
use super::super::{
    GpuStage, State, Timestamps,
    commands::{adapter_desc, resource},
};
use super::{
    abi::*,
    api::{Context, Effect},
};
use anyhow::{Context as _, Result, ensure};
use wgpu::{CommandEncoder, Device, Queue, Texture, TextureFormat, hal::api::Dx12};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Graphics::{
            Direct3D12::*,
            Dxgi::{DXGI_ADAPTER_FLAG, DXGI_ADAPTER_FLAG_SOFTWARE},
        },
    },
    core::Interface,
};

struct Packet {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    resources: Vec<Texture>,
    ticket: u64,
}

pub(super) struct Commands {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    packets: Vec<Packet>,
    fence: ID3D12Fence,
    last: u64,
    upscale: Option<Context>,
    generate: Option<Context>,
}

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub id: u64,
    pub time_ms: f32,
    pub reset: bool,
    pub jitter: Pair,
    pub near: f32,
    pub far: f32,
    pub fov: f32,
    pub sharpness: f32,
}

pub(super) struct Job<'a> {
    pub frame: Frame,
    pub color: &'a Texture,
    pub depth: &'a Texture,
    pub motion: &'a Texture,
    pub reactive: Option<&'a Texture>,
    pub output: &'a Texture,
}

fn imported(texture: &Texture, write: bool) -> Result<Resource> {
    let format = match texture.format() {
        TextureFormat::Rgba16Float => RGBA16_FLOAT,
        TextureFormat::Rgba8Unorm => RGBA8_UNORM,
        TextureFormat::Rg16Float => RG16_FLOAT,
        TextureFormat::R32Float => R32_FLOAT,
        TextureFormat::R8Unorm => R8_UNORM,
        _ => anyhow::bail!("unexpected AMD resource {:?}", texture.format()),
    };
    Ok(Resource {
        resource: resource(texture)?.as_raw(),
        kind: TEXTURE_2D,
        format,
        size: [texture.width(), texture.height()],
        layers: 1,
        mips: 1,
        flags: 0,
        usage: if write {
            USAGE_UAV
        } else {
            USAGE_RENDER_TARGET
        },
        state: if write {
            UNORDERED_ACCESS
        } else {
            GENERIC_READ
        },
    })
}

impl Commands {
    pub fn new(
        device: &Device,
        input: Size,
        output: Size,
        upscale: bool,
        generate: bool,
    ) -> Result<Self> {
        // SAFETY: retain the device and command queue using COM AddRef while
        // inside the wgpu callback. No independent GPU or renderer is created.
        let (device, queue) = unsafe {
            device.as_hal::<Dx12, _, _>(|d| {
                d.map(|d| (d.raw_device().clone(), d.raw_queue().clone()))
            })
        }
        .context("FSR 3 requires a DX12 device")?;
        // The pinned FidelityFX provider crashes on WARP instead of returning
        // an error. Reject software devices before entering the vendor DLL.
        let flags = DXGI_ADAPTER_FLAG(adapter_desc(&device)?.Flags as i32);
        ensure!(
            !flags.contains(DXGI_ADAPTER_FLAG_SOFTWARE),
            "FSR 3 requires a hardware DX12 adapter"
        );
        let fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE)? };
        let upscale = upscale
            .then(|| Context::new(&device, Effect::Upscaling, input, output))
            .transpose()?;
        let generate = generate
            .then(|| Context::new(&device, Effect::Generation, input, output))
            .transpose()?;
        Ok(Self {
            device,
            queue,
            packets: Vec::new(),
            fence,
            last: 0,
            upscale,
            generate,
        })
    }

    fn next_packet(&mut self) -> Result<usize> {
        // SAFETY: a list and allocator are reset only after GPU completion.
        unsafe {
            let done = self.fence.GetCompletedValue();
            ensure!(done != u64::MAX, "FSR device removed");
            if let Some(i) = self.packets.iter().position(|p| p.ticket <= done) {
                let p = &mut self.packets[i];
                p.allocator.Reset()?;
                p.list.Reset(&p.allocator, None)?;
                p.resources.clear();
                return Ok(i);
            }
            ensure!(self.packets.len() < 12, "too many in-flight FSR jobs");
            let allocator = self
                .device
                .CreateCommandAllocator::<ID3D12CommandAllocator>(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            let list = self.device.CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                &allocator,
                None,
            )?;
            self.packets.push(Packet {
                allocator,
                list,
                resources: Vec::with_capacity(5),
                ticket: 0,
            });
            Ok(self.packets.len() - 1)
        }
    }

    fn record(&mut self, i: usize, effect: Effect, job: &Job) -> Result<()> {
        let packet = &mut self.packets[i];
        let commands = packet.list.as_raw();
        let frame = job.frame;
        let color = imported(job.color, false)?;
        let output = imported(job.output, true)?;
        let depth = imported(job.depth, false)?;
        let motion = imported(job.motion, false)?;
        let input_size = depth.size;
        let output_size = output.size;
        let motion_scale = input_size.map(|s| s as f32);
        let rect = [0, 0, output_size[0] as i32, output_size[1] as i32];
        match effect {
            Effect::Upscaling => {
                let ctx = self
                    .upscale
                    .as_mut()
                    .context("missing FSR upscale context")?;
                let desc = Upscale {
                    header: Header::new(0x10001),
                    commands,
                    color,
                    depth,
                    motion,
                    reactive: job
                        .reactive
                        .map(|t| imported(t, false))
                        .transpose()?
                        .unwrap_or_default(),
                    output,
                    jitter: frame.jitter,
                    motion_scale,
                    input_size,
                    output_size,
                    sharpen: frame.sharpness > 0.,
                    sharpness: frame.sharpness,
                    time_ms: frame.time_ms,
                    pre_exposure: 1.,
                    reset: frame.reset,
                    near: frame.near,
                    far: frame.far,
                    vertical_fov: frame.fov,
                    meters: 1.,
                    ..Default::default()
                };
                // SAFETY: all descriptors are pinned to this SDK revision, the
                // packet retains every external texture to the completion fence.
                unsafe {
                    ctx.dispatch(std::ptr::from_ref(&desc).cast())?;
                }
            }
            Effect::Generation => {
                let ctx = self
                    .generate
                    .as_mut()
                    .context("missing FSR generation context")?;
                let config = ConfigureGeneration {
                    header: Header::new(0x20002),
                    enabled: true,
                    flags: NO_SWAPCHAIN_NOTIFY,
                    frame: frame.id,
                    rect,
                    ..Default::default()
                };
                ctx.configure(&config)?;
                let prepare = PrepareGeneration {
                    header: Header::new(0x20004),
                    commands,
                    frame: frame.id,
                    depth,
                    motion,
                    jitter: frame.jitter,
                    motion_scale,
                    input_size,
                    time_ms: frame.time_ms,
                    near: frame.near,
                    far: frame.far,
                    vertical_fov: frame.fov,
                    meters: 1.,
                    ..Default::default()
                };
                let mut generate = Generate {
                    header: Header::new(0x20003),
                    commands,
                    frame: frame.id,
                    rect,
                    present: color,
                    count: 1,
                    reset: frame.reset,
                    transfer: 0,
                    luminance: [0., 1.],
                    ..Default::default()
                };
                generate.outputs[0] = output;
                // SAFETY: prepare and generation use the same frame and command
                // list. The AMD optical-flow history is owned by this context.
                unsafe {
                    ctx.dispatch(std::ptr::from_ref(&prepare).cast())?;
                    ctx.dispatch(std::ptr::from_ref(&generate).cast())?;
                }
            }
        }
        Ok(())
    }

    pub fn dispatch(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        effect: Effect,
        job: Job,
        timer: Option<&Timestamps>,
    ) -> Result<()> {
        let i = self.next_packet()?;
        let sources = [
            Some(job.color),
            Some(job.depth),
            Some(job.motion),
            job.reactive,
        ];
        let sources = sources.into_iter().flatten();
        self.packets[i]
            .resources
            .extend(sources.clone().chain([job.output]).cloned());
        self.record(i, effect, &job)?;
        let packet = &mut self.packets[i];
        // SAFETY: recording has completed on an open direct list.
        let list: ID3D12CommandList = unsafe {
            packet.list.Close()?;
            packet.list.cast()?
        };
        encoder.transition_resources(
            std::iter::empty(),
            sources
                .map(|texture| wgpu::TextureTransition {
                    texture,
                    selector: None,
                    state: State::RESOURCE,
                })
                .chain(std::iter::once(wgpu::TextureTransition {
                    texture: job.output,
                    selector: None,
                    state: State::STORAGE_WRITE_ONLY,
                })),
        );
        let (stage, label) = match effect {
            Effect::Upscaling => (GpuStage::Upscale, "AMD FSR 3.1"),
            Effect::Generation => (
                GpuStage::Interpolate,
                "AMD FSR 3.1 · optical flow and generation",
            ),
        };
        let end = timer.and_then(|t| t.command(encoder, stage, label));
        let next = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("after FidelityFX"),
        });
        queue.submit([std::mem::replace(encoder, next).finish()]);
        // SAFETY: the SDK restores each imported resource to its declared
        // initial state. Subsequent wgpu work runs on the same ordered queue.
        unsafe {
            self.queue.ExecuteCommandLists(&[Some(list)]);
            self.queue.Signal(&self.fence, self.last + 1)?;
        }
        self.last += 1;
        packet.ticket = self.last;
        if let Some(timer) = timer {
            timer.end_command(encoder, end);
        }
        Ok(())
    }
}

impl Drop for Commands {
    fn drop(&mut self) {
        // SAFETY: complete submitted jobs before the SDK releases its internal
        // histories. No GPU wait occurs on the normal frame path.
        unsafe {
            if self.fence.GetCompletedValue() < self.last
                && self
                    .fence
                    .SetEventOnCompletion(self.last, HANDLE::default())
                    .is_err()
            {
                while self.fence.GetCompletedValue() < self.last {
                    std::thread::yield_now();
                }
            }
        }
    }
}
