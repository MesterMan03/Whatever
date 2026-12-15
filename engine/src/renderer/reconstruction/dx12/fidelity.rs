//! Native temporal reconstruction and frame interpolation on DX12.
//! UI and controller sampling remain entirely in the existing player.
mod abi;
mod api;
mod commands;
mod inputs;
mod objects;
#[cfg(test)]
mod tests;

use super::super::{Color, PresentationSettings, Sample, Upscaler, draw, pipeline};
use super::{GpuStage, Timestamps, Work, image};
use crate::renderer::Scene;
use abi::Size;
use anyhow::{Result, ensure};
use api::Effect;
use commands::{Commands, Frame, Job};
use glam::{Mat4, Vec3};
use inputs::Inputs;
use wgpu::{
    BindingResource, CommandEncoder, Device, Queue, RenderPipeline, Texture,
    TextureFormat as Format, TextureUsages as Usage, TextureView,
};

/// The endpoint and midpoint use separate allocations. The UI can be
/// drawn twice at display resolution without ever entering the history.
struct Screen {
    texture: Texture,
    view: TextureView,
}

impl Screen {
    fn new(device: &Device, label: &str, size: Size, linear: bool, write: bool) -> Self {
        let mut usage = Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING;
        if write {
            usage |= Usage::STORAGE_BINDING;
        }
        let format = if linear {
            Format::Rgba16Float
        } else {
            Format::Rgba8Unorm
        };
        let display = if linear {
            format
        } else {
            Format::Rgba8UnormSrgb
        };
        let texture = image(
            device,
            label,
            size,
            format,
            usage,
            if linear {
                &[]
            } else {
                std::slice::from_ref(&display)
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(display),
            usage: Some(Usage::TEXTURE_BINDING | Usage::RENDER_ATTACHMENT),
            ..Default::default()
        });
        Self { texture, view }
    }
    fn initialize(&self, encoder: &mut CommandEncoder) {
        // Satisfy wgpu's first-use initialization before the native compute
        // pass writes this surface directly.
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("initialize FidelityFX output"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        }));
    }
}

struct Generation {
    present: Screen,
    generated: Screen,
    convert: RenderPipeline,
}

pub(in crate::renderer::reconstruction) struct Temporal {
    commands: Commands,
    inputs: Inputs,
    pub samples: u32,
    pub spatial: Option<Color>,
    temporal: Option<Screen>,
    generation: Option<Generation>,
    display: RenderPipeline,
    sequence: u64,
    phase: u32,
    phases: u32,
    input: Size,
    initialized: bool,
    last_projection: Option<[f32; 3]>,
}

fn halton(mut i: u32, base: u32) -> f32 {
    let mut result = 0.;
    let mut fraction = 1.;
    while i > 0 {
        fraction /= base as f32;
        result += fraction * (i % base) as f32;
        i /= base;
    }
    result - 0.5
}

impl Temporal {
    pub fn new(
        device: &Device,
        format: Format,
        input: Size,
        output: Size,
        samples: u32,
        settings: PresentationSettings,
    ) -> Result<Self> {
        ensure!(
            matches!(format, Format::Rgba8UnormSrgb | Format::Bgra8UnormSrgb),
            "FSR 3 expects an SDR sRGB view"
        );
        let upscale = settings.upscaler == Upscaler::Fsr3;
        let generate = settings.frame_generation;
        ensure!(upscale || generate, "no temporal effect requested");
        let commands = Commands::new(device, input, output, upscale, generate)?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("temporal output"),
            source: wgpu::ShaderSource::Wgsl(include_str!("composite.wgsl").into()),
        });
        let generation = generate.then(|| Generation {
            present: Screen::new(device, "full real scene before UI", output, false, false),
            generated: Screen::new(device, "optical-flow midpoint", output, false, true),
            convert: pipeline(device, &shader, "present", Format::Rgba8UnormSrgb),
        });
        let ratio = output[0] as f32 / input[0] as f32;
        Ok(Self {
            commands,
            inputs: Inputs::new(device, input, samples, upscale),
            samples,
            generation,
            temporal: upscale
                .then(|| Screen::new(device, "FSR temporal reconstruction", output, true, true)),
            spatial: (!upscale && input != output)
                .then(|| Color::new(device, "spatial image before optical flow", format, output)),
            display: pipeline(device, &shader, "present", format),
            sequence: 0,
            phase: 0,
            phases: (8. * ratio * ratio).max(1.) as u32,
            input,
            initialized: false,
            last_projection: None,
        })
    }

    pub fn reset(&mut self) {
        self.phase = 0;
        self.last_projection = None;
        self.inputs.objects.clear();
    }

    fn jitter(&self) -> [f32; 2] {
        if self.temporal.is_none() {
            return [0.; 2];
        }
        let n = self.phase % self.phases + 1;
        [halton(n, 2), halton(n, 3)]
    }

    pub fn jittered(&self, vp: Mat4) -> Mat4 {
        let [x, y] = self.jitter();
        let delta = Vec3::new(
            2. * x / self.input[0] as f32,
            -2. * y / self.input[1] as f32,
            0.,
        );
        Mat4::from_translation(delta) * vp
    }

    pub fn endpoint(
        &self,
        device: &Device,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        timer: Option<&Timestamps>,
    ) -> bool {
        if let Some(g) = &self.generation {
            draw(
                device,
                encoder,
                &self.display,
                target,
                [(0, BindingResource::TextureView(&g.present.view))],
                timer.and_then(|t| t.pass(GpuStage::Transfer, "Real frame", Work::default())),
            );
            true
        } else {
            false
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        depth: &TextureView,
        current: &TextureView,
        output: &TextureView,
        scene: Option<&Scene>,
        sample: Sample,
        previous: Option<Sample>,
        projection: [f32; 3],
        sharpness: f32,
        timer: Option<&Timestamps>,
    ) -> Result<(u32, bool)> {
        let [near, far, fov] = projection;
        ensure!(
            near > 0. && far.is_finite() && far > near && fov > 0. && fov < std::f32::consts::PI,
            "invalid camera projection for temporal reconstruction"
        );
        let previous = previous.filter(|&p| {
            sample.reproject_previous(p).is_some() && self.last_projection == Some(projection)
        });
        let jitter = self.jitter();
        let mut draws = self.inputs.encode(
            device,
            queue,
            encoder,
            depth,
            current,
            scene,
            sample.vp,
            previous.map(|p| p.vp),
            jitter,
            timer,
        );
        self.sequence += 1;
        let frame = Frame {
            id: self.sequence,
            reset: previous.is_none(),
            jitter,
            near,
            far,
            fov,
            sharpness,
            time_ms: previous
                .map_or(16.667, |p| {
                    sample.at.saturating_duration_since(p.at).as_secs_f32() * 1000.
                })
                .clamp(0.1, 110.),
        };
        if !self.initialized {
            if let Some(t) = &self.temporal {
                t.initialize(encoder);
            }
            if let Some(g) = &self.generation {
                g.generated.initialize(encoder);
            }
            self.initialized = true;
        }
        let real = if let (Some(t), Some(source)) = (&self.temporal, &self.inputs.color) {
            self.commands.dispatch(
                device,
                queue,
                encoder,
                Effect::Upscaling,
                Job {
                    frame,
                    color: &source.texture,
                    depth: &self.inputs.depth.texture,
                    motion: &self.inputs.velocity.texture,
                    reactive: self.inputs.reactive.as_ref().map(|t| &t.texture),
                    output: &t.texture,
                },
                timer,
            )?;
            &t.view
        } else {
            self.spatial.as_ref().map_or(current, |s| &s.view)
        };
        let pending = self.generation.is_some() && !frame.reset;
        let visible = if let Some(g) = &self.generation {
            // The SDK expects an SDR present image here. Convert from the
            // linear scene, including the spatial path's sRGB sample view.
            draw(
                device,
                encoder,
                &g.convert,
                &g.present.view,
                [(0, BindingResource::TextureView(real))],
                timer.and_then(|t| {
                    t.pass(
                        GpuStage::Interpolate,
                        "Prepare presentation color",
                        Work::default(),
                    )
                }),
            );
            draws += 1;
            // A reset still feeds the first real frame into optical flow.
            // No generated image is displayed until a valid pair exists.
            self.commands.dispatch(
                device,
                queue,
                encoder,
                Effect::Generation,
                Job {
                    frame,
                    color: &g.present.texture,
                    depth: &self.inputs.depth.texture,
                    motion: &self.inputs.velocity.texture,
                    reactive: None,
                    output: &g.generated.texture,
                },
                timer,
            )?;
            if pending {
                &g.generated.view
            } else {
                &g.present.view
            }
        } else {
            real
        };
        draw(
            device,
            encoder,
            &self.display,
            output,
            [(0, BindingResource::TextureView(visible))],
            timer.and_then(|t| {
                t.pass(
                    if self.generation.is_some() {
                        GpuStage::Interpolate
                    } else {
                        GpuStage::Upscale
                    },
                    "Display composite",
                    Work::default(),
                )
            }),
        );
        self.phase = (self.phase + 1) % self.phases;
        self.last_projection = Some(projection);
        Ok((draws + 1, pending))
    }
}
