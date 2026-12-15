//! Native reconstruction on the existing Direct3D 12 queue. The only raw
//! commands are the vendor compute shaders and their internal UAV barrier.
//! All inputs, outputs, dispatch boundaries and UI composition stay in wgpu.
mod commands;
#[cfg(target_arch = "x86_64")]
pub(super) mod fidelity;
mod kernel;
mod shaders;
#[cfg(test)]
mod tests;

use super::{PresentationSettings, Upscaler};
use crate::renderer::{GpuStage, Work, timestamps::Timestamps};
use anyhow::{Result, ensure};
use wgpu::{
    Device, Queue, Texture, TextureFormat, TextureUsages as Usage, TextureUses as State,
    TextureView,
};

struct Images {
    result: Texture,
    coefficients: Option<[Texture; 2]>,
    scratch: Option<Texture>,
}

pub(super) struct Native {
    commands: commands::Commands,
    images: Images,
    pipeline: wgpu::RenderPipeline,
    display: TextureView,
    initialized: bool,
}

fn image(
    device: &Device,
    name: &str,
    [width, height]: [u32; 2],
    format: TextureFormat,
    usage: Usage,
    view_formats: &[TextureFormat],
) -> Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(name),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats,
    })
}

fn coefficients(device: &Device, queue: &Queue, table: &str) -> Result<Texture> {
    let values = shaders::coefficients(table)?;
    let t = image(
        device,
        table,
        [2, 64],
        TextureFormat::Rgba32Float,
        Usage::TEXTURE_BINDING | Usage::COPY_DST,
        &[],
    );
    queue.write_texture(
        t.as_image_copy(),
        bytemuck::cast_slice(&values),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(32),
            rows_per_image: None,
        },
        t.size(),
    );
    Ok(t)
}

impl Native {
    pub fn new(
        device: &Device,
        queue: &Queue,
        format: TextureFormat,
        input: [u32; 2],
        output: [u32; 2],
        settings: PresentationSettings,
    ) -> Result<Self> {
        ensure!(
            matches!(
                format.remove_srgb_suffix(),
                TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm
            ),
            "expected an SDR output"
        );
        ensure!(
            input
                .iter()
                .zip(output)
                .all(|(&src, dst)| src > 0 && src <= dst && src >= dst.div_ceil(2)),
            "invalid upscale ratio"
        );
        let commands =
            commands::Commands::new(device, settings.upscaler, input, output, settings.sharpness)?;
        let nis = commands.provider == Upscaler::Nis;
        let result = image(
            device,
            "upscaled SDR scene",
            output,
            TextureFormat::Rgba8Unorm,
            Usage::TEXTURE_BINDING | Usage::STORAGE_BINDING | Usage::RENDER_ATTACHMENT,
            &[TextureFormat::Rgba8UnormSrgb],
        );
        let display = result.create_view(&wgpu::TextureViewDescriptor {
            format: Some(if format.is_srgb() {
                TextureFormat::Rgba8UnormSrgb
            } else {
                TextureFormat::Rgba8Unorm
            }),
            usage: Some(Usage::TEXTURE_BINDING),
            ..Default::default()
        });
        let coefficients = if nis {
            Some([
                coefficients(device, queue, "coef_scale")?,
                coefficients(device, queue, "coef_usm")?,
            ])
        } else {
            None
        };
        let scratch = (!nis && settings.sharpness > 0.).then(|| {
            image(
                device,
                "FSR EASU before RCAS",
                output,
                TextureFormat::Rgba16Float,
                Usage::TEXTURE_BINDING | Usage::STORAGE_BINDING,
                &[],
            )
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("native scale composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("dx12/composite.wgsl").into()),
        });
        let pipeline = super::pipeline(device, &shader, "present", format);
        Ok(Self {
            commands,
            images: Images {
                result,
                coefficients,
                scratch,
            },
            pipeline,
            display,
            initialized: false,
        })
    }

    pub fn provider(&self) -> Upscaler {
        self.commands.provider
    }

    pub fn encode(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut wgpu::CommandEncoder,
        source: &Texture,
        target: &TextureView,
        timer: Option<&Timestamps>,
    ) -> Result<()> {
        let index = self.commands.prepare(source, &self.images)?;
        if !self.initialized {
            // Inform wgpu that the UAV to be sampled is initialized. Without
            // this first-use store, its safety clear would erase the first
            // native result immediately before composition.
            let view = self.images.result.create_view(&Default::default());
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("initialize native output"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            }));
            self.initialized = true;
        }

        let read = std::iter::once(source).chain(self.images.coefficients.iter().flatten());
        let write = std::iter::once(&self.images.result).chain(&self.images.scratch);
        encoder.transition_resources(
            std::iter::empty(),
            read.map(|texture| wgpu::TextureTransition {
                texture,
                selector: None,
                state: State::RESOURCE,
            })
            .chain(write.map(|texture| wgpu::TextureTransition {
                texture,
                selector: None,
                state: State::STORAGE_WRITE_ONLY,
            })),
        );
        let name = match self.provider() {
            Upscaler::Nis => "NVIDIA Image Scaling",
            _ if self.images.scratch.is_some() => "AMD FSR 1 · EASU + RCAS",
            _ => "AMD FSR 1 · EASU",
        };
        let next = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("output and native-size UI"),
        });
        let end = timer.and_then(|t| t.command(encoder, GpuStage::Upscale, name));
        let world = std::mem::replace(encoder, next);
        queue.submit([world.finish()]);
        // SAFETY: queue.submit has enqueued the transitions above on the
        // exact DIRECT queue behind this device. Native reads stay in SRV,
        // writes stay in UAV, and scratch returns to its declared UAV state.
        // The next wgpu encoder transitions the result to a sampled texture.
        let result = unsafe { self.commands.execute(index) };
        if let Some(t) = timer {
            t.end_command(encoder, end);
        }
        result?;
        super::draw(
            device,
            encoder,
            &self.pipeline,
            target,
            [(0, wgpu::BindingResource::TextureView(&self.display))],
            timer.and_then(|t| t.pass(GpuStage::Upscale, "Output composite", Work::default())),
        );
        Ok(())
    }
}
