//! Minimal native boundary for compute shaders that wgpu 25 cannot import
//! as DXBC. Use the same ID3D12Device, DIRECT queue and textures as wgpu.
//! Each recorded list owns a private descriptor heap. A list is reusable
//! only after its fence signals, including when a source alternates in history.
use super::super::Upscaler;
use super::{
    Images,
    kernel::Kernel,
    shaders::{self, Parameters, WORDS},
};
use anyhow::{Context, Result, ensure};
use std::mem::ManuallyDrop;
use wgpu::{Texture, TextureFormat, hal::api::Dx12};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Graphics::{
            Direct3D12::*,
            Dxgi::{
                Common::*, CreateDXGIFactory1, DXGI_ADAPTER_DESC1, IDXGIAdapter1, IDXGIFactory4,
            },
        },
    },
    core::Interface,
};

fn signature(device: &ID3D12Device, inputs: u32) -> Result<ID3D12RootSignature> {
    let ranges = [
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
            NumDescriptors: inputs,
            ..Default::default()
        },
        D3D12_DESCRIPTOR_RANGE {
            RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
            NumDescriptors: 1,
            OffsetInDescriptorsFromTableStart: inputs,
            ..Default::default()
        },
    ];
    let params = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                Constants: D3D12_ROOT_CONSTANTS {
                    Num32BitValues: WORDS as u32,
                    ..Default::default()
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
            Anonymous: D3D12_ROOT_PARAMETER_0 {
                DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                    NumDescriptorRanges: 2,
                    pDescriptorRanges: ranges.as_ptr(),
                },
            },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
    ];
    let sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D12_COMPARISON_FUNC_ALWAYS,
        MaxLOD: D3D12_FLOAT32_MAX,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..Default::default()
    };
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: 2,
        pParameters: params.as_ptr(),
        NumStaticSamplers: 1,
        pStaticSamplers: &sampler,
        ..Default::default()
    };
    // SAFETY: all descriptors are local and remain valid through serialization.
    // The returned blob owns the bytes until CreateRootSignature copies them.
    unsafe {
        let mut blob = None;
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
        let blob = blob.context("missing DX12 root signature")?;
        let data =
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
        Ok(device.CreateRootSignature(0, data)?)
    }
}

struct Pass {
    pipeline: ID3D12PipelineState,
    constants: Parameters,
    groups: (u32, u32),
}

impl Pass {
    fn new(
        device: &ID3D12Device,
        root: &ID3D12RootSignature,
        kernel: Kernel,
        output: [u32; 2],
        constants: Parameters,
    ) -> Result<Self> {
        let shader = kernel.bytecode()?;
        let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(root.clone())),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: shader.as_ptr().cast(),
                BytecodeLength: shader.len(),
            },
            ..Default::default()
        };
        // SAFETY: the shader and signature outlive pipeline creation. Release
        // the descriptor's extra COM reference on both success and failure.
        let result = unsafe {
            let pipeline = device.CreateComputePipelineState(&desc);
            ManuallyDrop::drop(&mut desc.pRootSignature);
            pipeline
        };
        Ok(Self {
            pipeline: result?,
            constants,
            groups: kernel.groups(output),
        })
    }

    fn dispatch(&self, list: &ID3D12GraphicsCommandList, table: D3D12_GPU_DESCRIPTOR_HANDLE) {
        // SAFETY: the table layout is the same one used for this pipeline.
        // SetComputeRoot32BitConstants copies the full constant block.
        unsafe {
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, WORDS as u32, self.constants.as_ptr().cast(), 0);
            list.SetComputeRootDescriptorTable(1, table);
            list.Dispatch(self.groups.0, self.groups.1, 1);
        }
    }
}

pub(super) fn resource(texture: &Texture) -> Result<ID3D12Resource> {
    // SAFETY: take a COM reference without altering wgpu's handle. The packet
    // also retains wgpu texture handles, protecting placed resource allocations.
    unsafe { texture.as_hal::<Dx12, _, _>(|t| t.map(|t| t.raw_resource().clone())) }
        .context("missing DX12 texture")
}

fn format(texture: &Texture) -> Result<DXGI_FORMAT> {
    // Both algorithms expect display-referred SDR. Access the encoded bytes
    // of an sRGB render target through its explicitly enabled UNORM alias.
    Ok(match texture.format().remove_srgb_suffix() {
        TextureFormat::Bgra8Unorm => DXGI_FORMAT_B8G8R8A8_UNORM,
        TextureFormat::Rgba8Unorm => DXGI_FORMAT_R8G8B8A8_UNORM,
        TextureFormat::Rgba16Float => DXGI_FORMAT_R16G16B16A16_FLOAT,
        TextureFormat::Rgba32Float => DXGI_FORMAT_R32G32B32A32_FLOAT,
        _ => anyhow::bail!("unsupported upscale texture"),
    })
}

fn transition(list: &ID3D12GraphicsCommandList, scratch: &ID3D12Resource, read: bool) {
    let (a, b) = (
        D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE,
    );
    let mut barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: ManuallyDrop::new(Some(scratch.clone())),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: if read { a } else { b },
                StateAfter: if read { b } else { a },
            }),
        },
    };
    // SAFETY: only the EASU intermediate changes state within the list. Its
    // first and final states match wgpu's explicit STORAGE_WRITE_ONLY use.
    unsafe {
        list.ResourceBarrier(std::slice::from_ref(&barrier));
        let transition = ManuallyDrop::take(&mut barrier.Anonymous.Transition);
        drop(ManuallyDrop::into_inner(transition.pResource));
    }
}

struct Packet {
    input: Texture,
    _textures: Vec<Texture>,
    _allocator: ID3D12CommandAllocator,
    _heap: ID3D12DescriptorHeap,
    list: ID3D12CommandList,
    ticket: u64,
}

pub(super) struct Commands {
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    signature: ID3D12RootSignature,
    first: Pass,
    second: Option<Pass>,
    fence: ID3D12Fence,
    last: u64,
    packets: Vec<Packet>,
    pub provider: Upscaler,
}

pub(super) fn adapter_desc(device: &ID3D12Device) -> Result<DXGI_ADAPTER_DESC1> {
    // SAFETY: query the live device by LUID, independent of OS enumeration order.
    unsafe {
        let adapter: IDXGIAdapter1 =
            CreateDXGIFactory1::<IDXGIFactory4>()?.EnumAdapterByLuid(device.GetAdapterLuid())?;
        Ok(adapter.GetDesc1()?)
    }
}

impl Commands {
    pub fn new(
        device: &wgpu::Device,
        requested: Upscaler,
        input: [u32; 2],
        output: [u32; 2],
        sharpness: f32,
    ) -> Result<Self> {
        // SAFETY: borrow the backend just to clone the existing COM handles.
        let (device, queue) = unsafe {
            device.as_hal::<Dx12, _, _>(|d| {
                d.map(|d| (d.raw_device().clone(), d.raw_queue().clone()))
            })
        }
        .context("Direct3D 12 unavailable")?;
        let nvidia = adapter_desc(&device)?.VendorId == 0x10de;
        let provider = match requested {
            Upscaler::Auto if nvidia => Upscaler::Nis,
            Upscaler::Auto => Upscaler::Fsr1,
            other => other,
        };
        let nis = provider == Upscaler::Nis;
        let signature = signature(&device, if nis { 3 } else { 1 })?;
        let (kernel, constants) = if nis {
            (
                if nvidia {
                    Kernel::Nis128
                } else {
                    Kernel::Nis256
                },
                shaders::nis(input, output, sharpness),
            )
        } else {
            (Kernel::Easu, shaders::easu(input, output))
        };
        let first = Pass::new(&device, &signature, kernel, output, constants)?;
        let second = (!nis && sharpness > 0.)
            .then(|| {
                Pass::new(
                    &device,
                    &signature,
                    Kernel::Rcas,
                    output,
                    shaders::rcas(output, sharpness),
                )
            })
            .transpose()?;
        // SAFETY: this is a private fence on the device's existing direct queue.
        let fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE)? };
        Ok(Self {
            device,
            queue,
            signature,
            first,
            second,
            fence,
            last: 0,
            packets: vec![],
            provider,
        })
    }

    fn record(&self, source: &Texture, images: &Images) -> Result<Packet> {
        let ty = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        let mut textures = Vec::with_capacity(3);
        // SAFETY: one private heap and allocator per recorded list. The four
        // slots hold either t0,t1,t2,u0 or two pairs of t0,u0. All bound
        // textures and resources remain live through the completion fence.
        unsafe {
            let heap: ID3D12DescriptorHeap =
                self.device
                    .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: ty,
                        NumDescriptors: 4,
                        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                        ..Default::default()
                    })?;
            let stride = self.device.GetDescriptorHandleIncrementSize(ty);
            let start = heap.GetCPUDescriptorHandleForHeapStart();
            let handle = |offset: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
                ptr: start.ptr + (stride * offset) as usize,
            };
            let srv = |slot, t: &Texture| -> Result<()> {
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: format(t)?,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                        Texture2D: D3D12_TEX2D_SRV {
                            MipLevels: 1,
                            ..Default::default()
                        },
                    },
                };
                self.device
                    .CreateShaderResourceView(&resource(t)?, Some(&desc), handle(slot));
                Ok(())
            };
            let uav = |slot, t: &Texture| -> Result<()> {
                let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: format(t)?,
                    ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                        Texture2D: Default::default(),
                    },
                };
                self.device.CreateUnorderedAccessView(
                    &resource(t)?,
                    None,
                    Some(&desc),
                    handle(slot),
                );
                Ok(())
            };
            let allocator = self
                .device
                .CreateCommandAllocator::<ID3D12CommandAllocator>(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
            let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                &allocator,
                None,
            )?;
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            list.SetComputeRootSignature(&self.signature);
            let mut table = heap.GetGPUDescriptorHandleForHeapStart();
            srv(0, source)?;
            if let Some(coeffs) = &images.coefficients {
                srv(1, &coeffs[0])?;
                srv(2, &coeffs[1])?;
                textures.extend_from_slice(coeffs);
                uav(3, &images.result)?;
            } else if let Some(scratch) = &images.scratch {
                uav(1, scratch)?;
                srv(2, scratch)?;
                uav(3, &images.result)?;
                textures.push(scratch.clone());
            } else {
                uav(1, &images.result)?;
            }
            textures.push(images.result.clone());
            self.first.dispatch(&list, table);
            if let Some(second) = &self.second {
                let scratch = resource(
                    images
                        .scratch
                        .as_ref()
                        .context("missing FSR intermediate")?,
                )?;
                transition(&list, &scratch, true);
                table.ptr += u64::from(stride) * 2;
                second.dispatch(&list, table);
                transition(&list, &scratch, false);
            }
            list.Close()?;
            Ok(Packet {
                input: source.clone(),
                _textures: textures,
                _allocator: allocator,
                _heap: heap,
                list: list.cast()?,
                ticket: 0,
            })
        }
    }

    /// The source can alternate between current, previous and interpolated
    /// textures. Reuse an immutable list when the GPU has retired its last run.
    pub fn prepare(&mut self, input: &Texture, images: &Images) -> Result<usize> {
        // SAFETY: querying the private fence does not block or mutate the queue.
        let completed = unsafe { self.fence.GetCompletedValue() };
        ensure!(completed != u64::MAX, "upscaling device was removed");
        if let Some(i) = self
            .packets
            .iter()
            .position(|p| p.input == *input && p.ticket <= completed)
        {
            return Ok(i);
        }
        let packet = self.record(input, images)?;
        if let Some(i) = self
            .packets
            .iter()
            .position(|p| p.ticket <= completed && p.input != *input)
        {
            // Reserve enough slots to keep all rotating history inputs resident.
            if self.packets.len() >= 6 {
                self.packets[i] = packet;
                return Ok(i);
            }
        }
        ensure!(self.packets.len() < 12, "native command pool exhausted");
        self.packets.push(packet);
        Ok(self.packets.len() - 1)
    }

    /// Caller must submit wgpu's transitions before executing this packet.
    pub unsafe fn execute(&mut self, index: usize) -> Result<()> {
        let packet = &mut self.packets[index];
        // SAFETY: only prepared and completed lists enter this queue. The list
        // restores its scratch state before wgpu resumes on the same queue.
        unsafe {
            self.queue.ExecuteCommandLists(&[Some(packet.list.clone())]);
            self.queue.Signal(&self.fence, self.last + 1)?;
        }
        self.last += 1;
        packet.ticket = self.last;
        Ok(())
    }
}

impl Drop for Commands {
    fn drop(&mut self) {
        // SAFETY: only a resize, mode change or shutdown can retire an active
        // pool. Never wait during ordinary frame submission. A null event
        // requests a synchronous fence wait, which also ends on device loss.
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
