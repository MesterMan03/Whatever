//! Optional camera pass, executed once between the 3D scene and native UI.
//! No intermediate target or fullscreen draw when the camera has no effect.
use super::WgpuContext;
use crate::vfs::{Vfs, VfsPath};
use anyhow::{Context, ensure};
use std::collections::HashMap;

pub(super) fn source(effect: &str) -> anyhow::Result<String> {
    use naga::{
        front::wgsl,
        valid::{Capabilities, ValidationFlags, Validator},
    };
    #[cfg(not(target_arch = "wasm32"))]
    use wgpu::naga;
    let src = format!("{}\n{effect}", include_str!("camera_pass.wgsl"));
    let module =
        wgsl::parse_str(&src).map_err(|error| anyhow::anyhow!(error.emit_to_string(&src)))?;
    ensure!(
        module.entry_points.len() == 2,
        "camera shaders supply camera_main, not additional entry points"
    );
    ensure!(
        module
            .global_variables
            .iter()
            .filter(|(_, item)| item.binding.is_some())
            .count()
            == 3,
        "camera shader must use the provided scene and viewport bindings"
    );
    Validator::new(ValidationFlags::all(), Capabilities::empty())
        .validate(&module)
        .map_err(|error| anyhow::anyhow!(error.emit_to_string(&src)))?;
    Ok(src)
}

pub(super) fn color_target(
    ctx: &WgpuContext,
    samples: u32,
    [width, height]: [u32; 2],
) -> wgpu::TextureView {
    super::gpu::Image::target([width, height], ctx.output_format(), samples, samples == 1)
        .create(&ctx.device, "camera_color", &[])
        .create_view(&Default::default())
}

pub(super) struct Effect {
    pipeline: wgpu::RenderPipeline,
    retain_scene: bool,
}

// The world resolve survives UI changes. An unchanged staged overlay can also be reused.
pub(super) struct Snapshot {
    pub overlay: Option<(f32, Vec<egui::ClippedPrimitive>)>,
    pub vp: glam::Mat4,
    pub eye: glam::Vec3,
    pub lights: super::lighting::GpuLightingData,
    pub clear: wgpu::Color,
    pub rect: Option<[u32; 4]>,
    pub params: [f32; 8],
    pub graphics: super::graphics::Graphics,
    pub meshes: Vec<(u32, wgpu::Buffer, u64, bool)>,
}

impl Snapshot {
    // Callback primitives and externally managed textures can change without
    // a tessellation or texture delta. Only compare native egui meshes.
    pub fn same_overlay(&self, ui: &super::render::EguiOutput) -> bool {
        let Some((scale, jobs)) = &self.overlay else {
            return false;
        };
        ui.textures_delta.is_empty()
            && *scale == ui.screen_descriptor.pixels_per_point
            && jobs.len() == ui.paint_jobs.len()
            && jobs.iter().zip(&ui.paint_jobs).all(|(a, b)| {
                use egui::epaint::Primitive;
                let (Primitive::Mesh(x), Primitive::Mesh(y)) = (&a.primitive, &b.primitive) else {
                    return false;
                };
                a.clip_rect == b.clip_rect
                    && matches!(x.texture_id, egui::TextureId::Managed(_))
                    && x == y
            })
    }
}

pub(super) struct CameraPass {
    pub snapshot: Option<Snapshot>,
    pub msaa: Option<wgpu::TextureView>,
    size: [u32; 2],
    color: Option<(wgpu::TextureView, wgpu::BindGroup)>,
    external: bool,
    pub(super) layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    pub(super) effects: HashMap<String, Option<Effect>>,
    current: Option<String>,
    pub(super) params: [f32; 8],
    rect: Option<[u32; 4]>,
}

impl CameraPass {
    pub fn new(ctx: &WgpuContext) -> Self {
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let layout = ctx
            .device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("camera_post_layout"),
                entries: &[
                    entry(
                        0,
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                    ),
                    entry(
                        1,
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ),
                    entry(
                        2,
                        wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                    ),
                ],
            });
        let uniform = super::gpu::buffer(
            &ctx.device,
            "camera_post_rect",
            64,
            wgpu::BufferUsages::UNIFORM,
        );
        let sampler = ctx.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            snapshot: None,
            msaa: None,
            size: [ctx.config.width, ctx.config.height],
            color: None,
            external: false,
            layout,
            uniform,
            sampler,
            effects: HashMap::new(),
            current: None,
            params: [0.; 8],
            rect: None,
        }
    }
    pub fn configure(&mut self, shader: Option<&str>, params: [f32; 8]) {
        self.params = params;
        let wanted = shader.filter(|v| !v.is_empty());
        if self.current.as_deref() != wanted {
            self.snapshot = None;
            self.current = wanted.map(str::to_owned);
            if wanted.is_none() {
                self.color = None;
            }
        }
    }
    pub fn resize(&mut self, ctx: &WgpuContext, count: u32, size: [u32; 2]) {
        self.snapshot = None;
        self.size = size;
        self.msaa = None;
        self.msaa = (count > 1).then(|| color_target(ctx, count, size));
        self.color = None;
    }
    pub(super) fn compile(
        binding: &wgpu::BindGroupLayout,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        vfs: &dyn Vfs,
        path: &str,
    ) -> anyhow::Result<Effect> {
        let uri = VfsPath::parse(path).context("invalid camera shader URI")?;
        let text = String::from_utf8(vfs.read(&uri)?).context("camera shader UTF-8")?;
        let code = source(&text)?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(path),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("camera_post_pipeline"),
            bind_group_layouts: &[binding],
            push_constant_ranges: &[],
        });
        let pipeline = super::gpu::Pipeline {
            label: path,
            layout: Some(&layout),
            vertex: "weCameraVertex",
            ..super::gpu::Pipeline::fullscreen(&module, "weCameraFragment", format, None)
        }
        .create(device);
        Ok(Effect {
            pipeline,
            retain_scene: text
                .lines()
                .take(8)
                .any(|s| s.trim() == "// whatever:cache-static"),
        })
    }
    pub fn prepare(
        &mut self,
        ctx: &WgpuContext,
        vfs: &dyn Vfs,
        rect: Option<[u32; 4]>,
        temporal: Option<&wgpu::TextureView>,
    ) {
        self.rect = None;
        let (Some(path), Some(rect)) = (self.current.as_deref(), rect) else {
            return;
        };
        if !self.effects.contains_key(path) {
            let pipeline =
                match Self::compile(&self.layout, &ctx.device, ctx.output_format(), vfs, path) {
                    Ok(p) => Some(p),
                    Err(e) => {
                        tracing::error!(shader = path, "camera shader disabled: {e:#}");
                        None
                    }
                };
            self.effects.insert(path.to_owned(), pipeline);
        }
        if self.effects[path].is_none() {
            return;
        }
        let size = if temporal.is_some() {
            [ctx.config.width, ctx.config.height]
        } else {
            self.size
        };
        if self.external != temporal.is_some()
            || self
                .color
                .as_ref()
                .is_none_or(|(view, _)| temporal.is_some_and(|input| view != input))
        {
            self.external = temporal.is_some();
            let view = temporal
                .cloned()
                .unwrap_or_else(|| color_target(ctx, 1, size));
            let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("camera_post_group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.uniform.as_entire_binding(),
                    },
                ],
            });
            self.color = Some((view, group));
        }
        let [x, y, w, h] = rect.map(|v| v as f32);
        let mut params = [0f32; 16];
        params[..8].copy_from_slice(&[
            x,
            y,
            w,
            h,
            1. / size[0] as f32,
            1. / size[1] as f32,
            0.,
            0.,
        ]);
        params[8..].copy_from_slice(&self.params);
        ctx.queue
            .write_buffer(&self.uniform, 0, bytemuck::cast_slice(&params));
        self.rect = Some(rect);
    }
    pub fn retains_scene(&self) -> bool {
        self.active()
            && self
                .current
                .as_ref()
                .and_then(|path| self.effects.get(path))
                .and_then(Option::as_ref)
                .is_some_and(|effect| effect.retain_scene)
    }
    pub fn active(&self) -> bool {
        self.rect.is_some()
    }
    pub fn invalidate(&mut self) {
        self.snapshot = None;
        self.effects.clear();
        self.rect = None;
    }
    pub fn target<'a>(&'a self, output: &'a wgpu::TextureView) -> &'a wgpu::TextureView {
        match (&self.color, self.rect) {
            (Some((view, _)), Some(_)) => view,
            _ => output,
        }
    }
    pub fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: wgpu::Color,
        writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let (Some([x, y, w, h]), Some((_, group)), Some(effect)) = (
            self.rect,
            self.color.as_ref(),
            self.current
                .as_ref()
                .and_then(|path| self.effects.get(path))
                .and_then(Option::as_ref),
        ) else {
            return;
        };
        let mut pass = super::gpu::Pass {
            color: Some((view, wgpu::LoadOp::Clear(clear))),
            timestamps: writes,
            ..Default::default()
        }
        .begin(encoder, "camera_post");
        pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0., 1.);
        pass.set_scissor_rect(x, y, w, h);
        pass.set_pipeline(&effect.pipeline);
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn post_effect_abi_and_broken_source() {
        super::source("fn camera_main(uv:vec2f, color:vec3f)->vec3f{return mix(color,weSample(uv+wePixel()),.25);}").expect("valid camera function");
        assert!(super::source("fn bad() {}").is_err());
        super::source("fn camera_main(uv:vec2f, color:vec3f)->vec3f{return color*wePost.params[0].rgb+wePost.params[1].www;}").expect("camera controls");
        assert!(super::source("fn camera_main(v: f32)->vec4f {return vec4f(v);}").is_err());
    }
}
