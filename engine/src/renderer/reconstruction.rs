//! Scene-only reconstruction. A generated picture is presented first. The
//! second display slot reads the unmodified current scene, without repeating
//! world updates, transforms, camera effects or simulation.
#[cfg(all(windows, not(target_vendor = "uwp")))]
mod dx12;
#[cfg(any(
    target_vendor = "apple",
    all(windows, not(target_vendor = "uwp"), target_arch = "x86_64")
))]
mod inputs;
#[cfg(target_vendor = "apple")]
mod metal;
#[cfg(any(
    target_vendor = "apple",
    all(windows, not(target_vendor = "uwp"), target_arch = "x86_64")
))]
mod objects;

use glam::{Mat4, Vec3};
use web_time::{Duration, Instant};
use wgpu::{BindingResource, Device, RenderPipeline, TextureFormat, TextureView};

const SHADER: &str = include_str!("reconstruction.wgsl");
const FLOW_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Upscaler {
    #[default]
    Auto,
    Nis,
    Fsr1,
    Fsr3,
    MetalFxSpatial,
    MetalFxTemporal,
    Bilinear,
}

impl Upscaler {
    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Nis => "nis",
            Self::Fsr1 => "fsr1",
            Self::Fsr3 => "fsr3",
            Self::MetalFxSpatial => "metalFxSpatial",
            Self::MetalFxTemporal => "metalFxTemporal",
            Self::Bilinear => "bilinear",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PresentationSettings {
    pub upscaler: Upscaler,
    pub render_scale: f32,
    pub sharpness: f32,
    pub frame_generation: bool,
}
impl Default for PresentationSettings {
    fn default() -> Self {
        Self {
            upscaler: Upscaler::Auto,
            render_scale: 1.,
            sharpness: 0.35,
            frame_generation: false,
        }
    }
}
impl PresentationSettings {
    pub(super) fn bounded(mut self) -> Self {
        if !self.render_scale.is_finite() || !self.sharpness.is_finite() {
            return Self::default();
        }
        self.render_scale = self.render_scale.clamp(0.5, 1.);
        self.sharpness = self.sharpness.clamp(0., 1.);
        self
    }
    pub(super) fn size(self, output: [u32; 2]) -> [u32; 2] {
        output.map(|n| ((n as f32 * self.render_scale).round() as u32).max(1))
    }
}

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub vp: Mat4,
    pub eye: Vec3,
    pub at: Instant,
}
impl Sample {
    fn reproject_previous(self, previous: Self) -> Option<Mat4> {
        // Do not interpolate a loading stall, teleport, change of projection
        // or hard camera turn. A script can explicitly mark smaller cuts.
        if self.at.saturating_duration_since(previous.at) > Duration::from_millis(110)
            || self.eye.distance_squared(previous.eye) > 2.25
        {
            return None;
        }
        let transform = previous.vp * self.vp.inverse();
        if !transform.is_finite() {
            return None;
        }
        for xy in [[0., 0.], [-0.72, 0.72], [0.72, -0.72]] {
            let at = Vec3::new(xy[0], xy[1], 0.99999);
            let projected = transform * at.extend(1.);
            if projected.w <= 0.
                || (projected.truncate() / projected.w - at)
                    .truncate()
                    .length_squared()
                    > 0.36
            {
                return None;
            }
        }
        Some(transform)
    }
}

struct Motion {
    analyse: RenderPipeline,
    estimate: RenderPipeline,
    interpolate: RenderPipeline,
    multisampled: bool,
}

struct History {
    previous: Color,
    midpoint: Option<Color>,
    analysis: TextureView,
    motion: TextureView,
}

struct Images {
    current: Color,
    history: Option<History>,
}

struct Color {
    view: TextureView,
    #[cfg(any(target_vendor = "apple", all(windows, not(target_vendor = "uwp"))))]
    texture: wgpu::Texture,
}

impl Color {
    fn new(device: &Device, name: &str, format: TextureFormat, [width, height]: [u32; 2]) -> Self {
        // The native shader reads display-referred UNORM bytes from the same
        // texture that receives sRGB render writes. No format-conversion copy.
        let alias = cfg!(all(windows, not(target_vendor = "uwp"))) && format.is_srgb();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(name),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            dimension: wgpu::TextureDimension::D2,
            format: if alias {
                format.remove_srgb_suffix()
            } else {
                format
            },
            mip_level_count: 1,
            sample_count: 1,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: if alias {
                std::slice::from_ref(&format)
            } else {
                &[]
            },
        });
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(format),
                ..Default::default()
            }),
            #[cfg(any(target_vendor = "apple", all(windows, not(target_vendor = "uwp"))))]
            texture,
        }
    }
}

struct Filters {
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    spatial: RenderPipeline,
    temporal: Option<Motion>,
}

#[derive(Default)]
pub(super) struct Reconstruction {
    #[cfg(target_vendor = "apple")]
    metal: Option<Box<metal::Native>>,
    format: Option<TextureFormat>,
    #[cfg(all(windows, not(target_vendor = "uwp")))]
    native: Option<Box<dx12::Native>>,
    #[cfg(all(windows, not(target_vendor = "uwp"), target_arch = "x86_64"))]
    fidelity: Option<Box<dx12::fidelity::Temporal>>,
    #[cfg(any(
        target_vendor = "apple",
        all(windows, not(target_vendor = "uwp"), target_arch = "x86_64")
    ))]
    projection: [f32; 3],
    output: [u32; 2],
    filters: Option<Filters>,
    images: Option<Images>,
    last: Option<Sample>,
    pub settings: PresentationSettings,
    pub size: [u32; 2],
    pub pending: bool,
}

#[cfg(any(target_vendor = "apple", all(windows, not(target_vendor = "uwp"))))]
fn native_image(
    device: &Device,
    name: &str,
    [width, height]: [u32; 2],
    format: TextureFormat,
    usage: wgpu::TextureUsages,
    view_formats: &[TextureFormat],
) -> wgpu::Texture {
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

fn image(
    device: &Device,
    name: &str,
    format: TextureFormat,
    [width, height]: [u32; 2],
) -> TextureView {
    super::gpu::Image::target([width, height], format, 1, true)
        .create(device, name, &[])
        .create_view(&Default::default())
}

fn pipeline(
    device: &Device,
    module: &wgpu::ShaderModule,
    entry: &str,
    format: TextureFormat,
) -> RenderPipeline {
    super::gpu::Pipeline::fullscreen(module, entry, format, None).create(device)
}

pub(super) fn source(multisampled: bool) -> std::borrow::Cow<'static, str> {
    if multisampled {
        SHADER
            .replace("texture_depth_2d", "texture_depth_multisampled_2d")
            .into()
    } else {
        SHADER.into()
    }
}

fn module(device: &Device, multisampled: bool) -> wgpu::ShaderModule {
    let source = source(multisampled);
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("scene reconstruction"),
        source: wgpu::ShaderSource::Wgsl(source),
    })
}

fn draw<const N: usize>(
    device: &Device,
    encoder: &mut wgpu::CommandEncoder,
    pipe: &RenderPipeline,
    output: &TextureView,
    bindings: [(u32, BindingResource<'_>); N],
    timestamp_writes: Option<wgpu::RenderPassTimestampWrites<'_>>,
) {
    let entries = bindings.map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource });
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene reconstruction"),
        layout: &pipe.get_bind_group_layout(0),
        entries: &entries,
    });
    let mut pass = super::gpu::Pass {
        color: Some((output, wgpu::LoadOp::Clear(wgpu::Color::BLACK))),
        timestamps: timestamp_writes,
        ..Default::default()
    }
    .begin(encoder, "scene reconstruction");
    pass.set_pipeline(pipe);
    pass.set_bind_group(0, &bind, &[]);
    pass.draw(0..3, 0..1);
}

impl Reconstruction {
    pub fn new(size: [u32; 2]) -> Self {
        Self {
            size,
            output: size,
            #[cfg(all(windows, not(target_vendor = "uwp"), target_arch = "x86_64"))]
            projection: [0.1, 1000., std::f32::consts::FRAC_PI_3],
            ..Self::default()
        }
    }
    pub fn reset(&mut self) {
        self.last = None;
        self.pending = false;
        #[cfg(target_vendor = "apple")]
        if let Some(native) = &mut self.metal {
            native.reset();
        }
        #[cfg(all(windows, not(target_vendor = "uwp"), target_arch = "x86_64"))]
        if let Some(fidelity) = &mut self.fidelity {
            fidelity.reset();
        }
    }
    pub fn active(&self) -> bool {
        self.images.is_some()
    }

    pub fn set_camera(&mut self, camera: Option<&crate::ecs::CameraComponent>) {
        #[cfg(any(
            target_vendor = "apple",
            all(windows, not(target_vendor = "uwp"), target_arch = "x86_64")
        ))]
        if let Some(c) = camera {
            let projection = [c.znear, c.zfar, c.fovy_degrees.to_radians()];
            if self.metal_temporal() && projection != self.projection {
                self.reset();
            }
            self.projection = projection;
        }
        let _ = camera;
    }

    fn has_fidelity(&self) -> bool {
        #[cfg(all(windows, not(target_vendor = "uwp"), target_arch = "x86_64"))]
        {
            self.fidelity.is_some()
        }
        #[cfg(not(all(windows, not(target_vendor = "uwp"), target_arch = "x86_64")))]
        {
            false
        }
    }

    pub fn metal_temporal(&self) -> bool {
        self.temporal_output().is_some()
    }

    pub fn temporal_output(&self) -> Option<&TextureView> {
        #[cfg(target_vendor = "apple")]
        if let Some(native) = &self.metal
            && native.provider() == Upscaler::MetalFxTemporal
        {
            return Some(&native.display);
        }
        None
    }

    pub fn jitter(&self, vp: Mat4) -> Mat4 {
        #[cfg(target_vendor = "apple")]
        if let Some(native) = &self.metal {
            return native.jittered(vp);
        }
        #[cfg(all(windows, not(target_vendor = "uwp"), target_arch = "x86_64"))]
        if let Some(fidelity) = &self.fidelity {
            return fidelity.jittered(vp);
        }
        vp
    }

    pub fn generator(&self) -> &'static str {
        if self.settings.frame_generation && self.has_fidelity() {
            "fsr3"
        } else if self
            .images
            .as_ref()
            .is_some_and(|images| images.history.is_some())
        {
            "motion"
        } else {
            "off"
        }
    }

    pub fn provider(&self) -> &'static str {
        if self.settings.upscaler == Upscaler::Fsr3 && self.has_fidelity() {
            return Upscaler::Fsr3.key();
        }
        if self.size == self.output {
            return "native";
        }
        #[cfg(all(windows, not(target_vendor = "uwp")))]
        if let Some(native) = &self.native {
            return native.provider().key();
        }
        #[cfg(target_vendor = "apple")]
        if let Some(native) = &self.metal {
            return native.provider().key();
        }
        Upscaler::Bilinear.key()
    }

    pub fn configure(
        &mut self,
        device: &Device,
        queue: &wgpu::Queue,
        format: TextureFormat,
        output: [u32; 2],
        samples: u32,
        settings: PresentationSettings,
    ) {
        let settings = settings.bounded();
        let size = settings.size(output);
        let wants_fsr3 = settings.upscaler == Upscaler::Fsr3;
        let scaled = size != output;
        let format_changed = self.format != Some(format);
        if format_changed {
            self.format = Some(format);
            self.filters = None;
        }
        let changed = format_changed
            || size != self.size
            || output != self.output
            || self.settings.upscaler != settings.upscaler
            || settings.frame_generation != self.settings.frame_generation;
        let previous_vendor = self.has_fidelity();
        #[cfg(all(windows, not(target_vendor = "uwp"), target_arch = "x86_64"))]
        if changed || self.fidelity.as_ref().is_some_and(|f| f.samples != samples) {
            self.fidelity = None;
            if (wants_fsr3 || settings.frame_generation) && format.is_srgb() {
                match dx12::fidelity::Temporal::new(device, format, size, output, samples, settings)
                {
                    Ok(fidelity) => self.fidelity = Some(Box::new(fidelity)),
                    Err(error) => {
                        tracing::warn!("AMD FSR 3.1 unavailable, using fallback: {error:#}")
                    }
                }
            }
        }
        let vendor = self.has_fidelity();
        let active = settings.frame_generation || scaled || (wants_fsr3 && vendor);
        let temporal = settings.frame_generation && !vendor;
        let realloc = changed || previous_vendor != vendor || active != self.active();
        #[cfg(target_vendor = "apple")]
        let realloc = realloc || self.metal.as_ref().is_some_and(|m| m.samples != samples);
        #[cfg(target_vendor = "apple")]
        if realloc {
            self.metal = None;
        }
        #[cfg(all(windows, not(target_vendor = "uwp")))]
        let native_change = realloc || settings.sharpness != self.settings.sharpness;
        self.output = output;
        self.size = size;
        self.settings = settings;
        #[cfg(all(windows, not(target_vendor = "uwp")))]
        if native_change {
            self.native = None;
            if scaled && settings.upscaler != Upscaler::Bilinear && !(wants_fsr3 && vendor) {
                let mut settings = settings;
                if matches!(
                    settings.upscaler,
                    Upscaler::MetalFxSpatial | Upscaler::MetalFxTemporal
                ) {
                    settings.upscaler = Upscaler::Auto;
                } else if wants_fsr3 {
                    settings.upscaler = Upscaler::Fsr1;
                }
                match dx12::Native::new(device, queue, format, size, output, settings) {
                    Ok(native) => self.native = Some(Box::new(native)),
                    Err(error) => {
                        tracing::warn!("native upscaler unavailable, using bilinear: {error:#}")
                    }
                }
            }
        }
        #[cfg(not(all(windows, not(target_vendor = "uwp"))))]
        let _ = queue;
        if !active {
            self.reset();
            self.images = None;
            return;
        }
        let filters = self.filters.get_or_insert_with(|| Filters {
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("scene interpolation"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            params: super::gpu::buffer(
                device,
                "reconstruction constants",
                80,
                wgpu::BufferUsages::UNIFORM,
            ),
            spatial: pipeline(device, &module(device, false), "reconstruct", format),
            temporal: None,
        });
        if temporal
            && filters
                .temporal
                .as_ref()
                .is_none_or(|m| m.multisampled != (samples > 1))
        {
            let shader = module(device, samples > 1);
            filters.temporal = Some(Motion {
                analyse: pipeline(device, &shader, "analyse", FLOW_FORMAT),
                estimate: pipeline(device, &shader, "estimate", FLOW_FORMAT),
                interpolate: pipeline(device, &shader, "interpolate", format),
                multisampled: samples > 1,
            });
            self.last = None;
        }
        if realloc {
            self.reset();
            self.images = None;
            let current = Color::new(device, "current scene", format, size);
            #[cfg(target_vendor = "apple")]
            if scaled && settings.upscaler != Upscaler::Bilinear {
                // A generated midpoint has no matching scene depth or geometry.
                // Keep synthetic frames out of temporal history.
                let prefer_temporal = !settings.frame_generation
                    && matches!(
                        settings.upscaler,
                        Upscaler::Auto | Upscaler::MetalFxTemporal | Upscaler::Fsr3
                    );
                match metal::Native::new(device, &current, format, output, samples, prefer_temporal)
                {
                    Ok(native) => self.metal = Some(Box::new(native)),
                    Err(error) => tracing::warn!("using bilinear scaling: {error:#}"),
                }
            }
            self.images = Some(Images {
                current,
                history: temporal.then(|| History {
                    previous: Color::new(device, "previous scene", format, size),
                    midpoint: (scaled && self.provider() != Upscaler::Bilinear.key())
                        .then(|| Color::new(device, "interpolated scene", format, size)),
                    analysis: image(
                        device,
                        "paired luminance and camera motion",
                        FLOW_FORMAT,
                        size.map(|n| n.div_ceil(4)),
                    ),
                    motion: image(
                        device,
                        "bidirectional flow",
                        FLOW_FORMAT,
                        size.map(|n| n.div_ceil(8)),
                    ),
                }),
            });
        }
    }

    pub fn begin(&mut self, output: &TextureView) -> TextureView {
        self.pending = false;
        let Some(images) = &mut self.images else {
            return output.clone();
        };
        if let Some(history) = &mut images.history {
            std::mem::swap(&mut images.current, &mut history.previous);
        }
        images.current.view.clone()
    }

    pub fn spatial(
        &mut self,
        device: &Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        output: &TextureView,
        timer: Option<&super::timestamps::Timestamps>,
        midpoint: bool,
    ) {
        #[cfg(all(windows, not(target_vendor = "uwp"), target_arch = "x86_64"))]
        if self.pending
            && !midpoint
            && self
                .fidelity
                .as_ref()
                .is_some_and(|f| f.endpoint(device, encoder, output, timer))
        {
            return;
        }
        let (Some(filters), Some(images)) = (&self.filters, &self.images) else {
            return;
        };
        let source = images
            .history
            .as_ref()
            .and_then(|h| h.midpoint.as_ref())
            .filter(|_| midpoint)
            .unwrap_or(&images.current);
        #[cfg(all(windows, not(target_vendor = "uwp")))]
        if let Some(native) = &mut self.native {
            match native.encode(device, queue, encoder, &source.texture, output, timer) {
                Ok(()) => return,
                Err(error) => {
                    tracing::warn!("native upscale failed, using bilinear: {error:#}");
                    self.native = None;
                }
            }
        }
        #[cfg(target_vendor = "apple")]
        if let Some(native) = &mut self.metal {
            match native.encode(
                device,
                queue,
                encoder,
                source,
                Some(output),
                timer,
                [0.; 2],
                true,
            ) {
                Ok(()) => return,
                Err(error) => {
                    tracing::warn!("MetalFX failed, using bilinear: {error:#}");
                    self.metal = None;
                }
            }
        }
        #[cfg(not(any(target_vendor = "apple", all(windows, not(target_vendor = "uwp")))))]
        let _ = queue;
        let writes = timer.and_then(|t| {
            t.pass(
                super::GpuStage::Upscale,
                self.provider(),
                Default::default(),
            )
        });
        draw(
            device,
            encoder,
            &filters.spatial,
            output,
            [
                (0, BindingResource::TextureView(&source.view)),
                (1, BindingResource::Sampler(&filters.sampler)),
            ],
            writes,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn resolve(
        &mut self,
        device: &Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        depth: &TextureView,
        output: &TextureView,
        post_after: bool,
        sample: Option<Sample>,
        scene: Option<&super::Scene>,
        timer: Option<&super::timestamps::Timestamps>,
    ) -> u32 {
        let timing = |stage| timer.and_then(|t| t.pass(stage, "", Default::default()));
        if self.images.is_none() {
            return 0;
        }
        let previous = std::mem::replace(&mut self.last, sample);
        let transform = if self.settings.frame_generation && !self.has_fidelity() {
            sample
                .zip(previous)
                .and_then(|(now, before)| now.reproject_previous(before))
        } else {
            None
        };
        #[cfg(target_vendor = "apple")]
        if self.metal_temporal()
            && let (Some(native), Some(images)) = (&mut self.metal, &self.images)
        {
            match native.resolve(
                device,
                queue,
                encoder,
                &images.current,
                depth,
                scene,
                sample,
                previous,
                (!post_after).then_some(output),
                timer,
            ) {
                Ok(draws) => return draws,
                Err(error) => {
                    tracing::warn!("MetalFX failed, using bilinear: {error:#}");
                    self.metal = None;
                }
            }
        }
        #[cfg(all(windows, not(target_vendor = "uwp"), target_arch = "x86_64"))]
        if let (Some(fidelity), Some(sample)) = (&self.fidelity, sample) {
            let spatial = fidelity.spatial.as_ref().map(|s| s.view.clone());
            if let Some(target) = &spatial {
                self.spatial(device, queue, encoder, target, timer, false);
            }
            if let (Some(fidelity), Some(images)) = (&mut self.fidelity, &self.images) {
                match fidelity.render(
                    device,
                    queue,
                    encoder,
                    depth,
                    &images.current.view,
                    output,
                    scene,
                    sample,
                    previous,
                    self.projection,
                    self.settings.sharpness,
                    timer,
                ) {
                    Ok((draws, pending)) => {
                        self.pending = pending;
                        return draws + u32::from(spatial.is_some());
                    }
                    Err(error) => {
                        tracing::warn!(
                            "AMD FSR 3.1 dispatch failed, disabling temporal effects: {error:#}"
                        );
                        self.fidelity = None;
                        self.reset();
                    }
                }
            }
        }
        let _ = (scene, post_after);
        let (Some(filters), Some(images)) = (&self.filters, &self.images) else {
            return 0;
        };
        let (Some(transform), Some(pipes), Some(history)) =
            (transform, &filters.temporal, &images.history)
        else {
            self.spatial(device, queue, encoder, output, timer, false);
            return 1;
        };
        let mut constants = [0f32; 20];
        constants[..16].copy_from_slice(&transform.to_cols_array());
        constants[16..18].copy_from_slice(&self.size.map(|n| 1. / n as f32));
        queue.write_buffer(&filters.params, 0, bytemuck::cast_slice(&constants));
        use wgpu::BindingResource::TextureView as Texture;
        let sampler = || (1, BindingResource::Sampler(&filters.sampler));
        let params = || (2, filters.params.as_entire_binding());
        let current = || (0, Texture(&images.current.view));
        let previous = || (3, Texture(&history.previous.view));
        draw(
            device,
            encoder,
            &pipes.analyse,
            &history.analysis,
            [
                current(),
                sampler(),
                params(),
                previous(),
                (4, Texture(depth)),
            ],
            timing(super::GpuStage::Analyse),
        );
        draw(
            device,
            encoder,
            &pipes.estimate,
            &history.motion,
            [sampler(), params(), (5, Texture(&history.analysis))],
            timing(super::GpuStage::Motion),
        );
        draw(
            device,
            encoder,
            &pipes.interpolate,
            history.midpoint.as_ref().map_or(output, |c| &c.view),
            [
                current(),
                sampler(),
                params(),
                previous(),
                (5, Texture(&history.analysis)),
                (6, Texture(&history.motion)),
            ],
            timing(super::GpuStage::Interpolate),
        );
        self.pending = true;
        if history.midpoint.is_some() {
            self.spatial(device, queue, encoder, output, timer, true);
            4
        } else {
            3
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn read(
        device: &Device,
        queue: &wgpu::Queue,
        t: &wgpu::Texture,
    ) -> anyhow::Result<Vec<u8>> {
        let len = t.width() * 4;
        let stride = len.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let dst = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("native reconstruction readback"),
            size: u64::from(stride * t.height()),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            t.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &dst,
                layout: wgpu::TexelCopyBufferLayout {
                    bytes_per_row: Some(stride),
                    ..Default::default()
                },
            },
            t.size(),
        );
        queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        dst.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        device.poll(wgpu::PollType::Wait)?;
        receive.recv()??;
        let mapped = dst.slice(..).get_mapped_range();
        let result = mapped
            .chunks_exact(stride as usize)
            .flat_map(|row| row[..len as usize].iter().copied())
            .collect();
        drop(mapped);
        dst.unmap();
        Ok(result)
    }

    // Tests the real pipelines and readback. Run explicitly on a GPU host
    // because headless build agents need not provide an adapter.
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn intermediate_position_and_full_size_endpoint() -> anyhow::Result<()> {
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        let instance = wgpu::Instance::default();
        let adapter =
            rt.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
        let (device, queue) =
            rt.block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
        const W: u32 = 256;
        const H: u32 = 128;
        let format = TextureFormat::Rgba8Unorm;
        let size = wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        };
        let create = |format, size, usage, sample_count| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("reconstruction fixture"),
                size,
                format,
                usage,
                sample_count,
                mip_level_count: 1,
                dimension: wgpu::TextureDimension::D2,
                view_formats: &[],
            })
        };
        let result = create(
            format,
            size,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            1,
        );
        let output = result.create_view(&Default::default());
        let mut r = Reconstruction::default();
        let now = Instant::now();
        for (samples, scale, pan) in [
            (1, 1., false),
            (4, 1., true),
            (4, 0.5, false),
            (1, 0.5, true),
        ] {
            r.configure(
                &device,
                &queue,
                format,
                [W, H],
                samples,
                PresentationSettings {
                    render_scale: scale,
                    frame_generation: true,
                    ..Default::default()
                },
            );
            r.reset();
            let [w, h] = r.size;
            let src_size = wgpu::Extent3d {
                width: w,
                height: h,
                ..size
            };
            let depth = create(
                TextureFormat::Depth32Float,
                src_size,
                wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::RENDER_ATTACHMENT,
                samples,
            )
            .create_view(&Default::default());
            let movement = if pan { 6 } else { 8 };
            for i in 0..2 {
                let _ = r.begin(&output);
                let texture = create(
                    format,
                    src_size,
                    wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    1,
                );
                let mut pixels = vec![0u8; (w * h * 4) as usize];
                let left = 32 + i * movement;
                for y in 8..h - 8 {
                    for x in left..left + 32 {
                        pixels[((y * w + x) * 4) as usize..((y * w + x + 1) * 4) as usize]
                            .fill(255);
                    }
                }
                queue.write_texture(
                    texture.as_image_copy(),
                    &pixels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: None,
                    },
                    src_size,
                );
                r.images.as_mut().expect("scene target").current = Color {
                    view: texture.create_view(&Default::default()),
                    #[cfg(any(target_vendor = "apple", all(windows, not(target_vendor = "uwp"))))]
                    texture,
                };
                let mut encoder = device.create_command_encoder(&Default::default());
                let dx = if pan {
                    2. * (i * movement) as f32 / w as f32
                } else {
                    0.
                };
                let vp = Mat4::from_translation(Vec3::new(dx, 0., 0.));
                let sample = Sample {
                    vp,
                    eye: Vec3::ZERO,
                    at: now + Duration::from_millis(i as u64 * 16),
                };
                r.resolve(
                    &device,
                    &queue,
                    &mut encoder,
                    &depth,
                    &output,
                    false,
                    Some(sample),
                    None,
                    None,
                );
                queue.submit([encoder.finish()]);
                assert_eq!(r.pending, i == 1);
                let verify = |expected: f32| -> anyhow::Result<()> {
                    let data = read(&device, &queue, &result)?;
                    let mid = (W * 4 * (H / 2)) as usize;
                    let pixel = |x: usize| data[mid + 4 * x] as f32 / 255.;
                    let lo = (expected / scale).round() as usize;
                    let hi = ((expected + 32.) / scale).round() as usize;
                    for x in 0..W as usize {
                        if x.abs_diff(lo) < 2 || x.abs_diff(hi) < 2 {
                            continue;
                        }
                        let value = pixel(x);
                        assert!(
                            if (lo..hi).contains(&x) {
                                value > 0.95
                            } else {
                                value < 0.05
                            },
                            "scale {scale} MSAA {samples} pan {pan} expected {lo}..{hi} x {x} value {value}"
                        );
                    }
                    Ok(())
                };
                verify(32. + (i * movement) as f32 * 0.5)?;
                if r.pending {
                    let mut encoder = device.create_command_encoder(&Default::default());
                    r.spatial(&device, &queue, &mut encoder, &output, None, false);
                    queue.submit([encoder.finish()]);
                    verify(left as f32)?;
                }
            }
        }
        Ok(())
    }
    #[test]
    fn native_and_odd_sizes_are_bounded() {
        let mut s = PresentationSettings::default();
        assert_eq!(s.size([1921, 1081]), [1921, 1081]);
        s.render_scale = 2. / 3.;
        assert_eq!(s.size([3840, 2160]), [2560, 1440]);
        assert_eq!(s.size([1, 1]), [1, 1]);
        s.render_scale = f32::NAN;
        assert_eq!(s.bounded(), PresentationSettings::default());
        s.render_scale = 0.1;
        assert_eq!(s.bounded().size([1921, 1081]), [961, 541]);
    }
    #[test]
    fn history_rejects_jumps_stalls_and_singular_cameras() {
        let first = Sample {
            vp: Mat4::IDENTITY,
            eye: Vec3::ZERO,
            at: Instant::now(),
        };
        let mut next = Sample {
            at: first.at + Duration::from_millis(16),
            ..first
        };
        assert!(next.reproject_previous(first).is_some());
        next.vp = Mat4::from_rotation_y(1.);
        assert!(next.reproject_previous(first).is_none());
        next.vp = Mat4::ZERO;
        assert!(next.reproject_previous(first).is_none());
        next = first;
        next.eye.x = 3.;
        assert!(next.reproject_previous(first).is_none());
        next = first;
        next.at += Duration::from_millis(130);
        assert!(next.reproject_previous(first).is_none());
    }
    #[test]
    fn validate_reconstruction_shaders() {
        use naga::valid::{Capabilities, ValidationFlags, Validator};
        use wgpu::naga;
        for src in [
            SHADER.to_owned(),
            SHADER.replace("texture_depth_2d", "texture_depth_multisampled_2d"),
        ] {
            let shader = naga::front::wgsl::parse_str(&src).expect("parse reconstruction");
            Validator::new(ValidationFlags::all(), Capabilities::empty())
                .validate(&shader)
                .expect("valid reconstruction");
        }
    }
}
