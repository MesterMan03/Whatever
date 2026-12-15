//! Reduced-resolution light integration with world-anchored mist. Both
//! passes use the screen camera's resolved color and actual depth. Captures,
//! planar materials, UI and generated presentation slots do no extra work.
use super::{
    clusters::{FrameLights, LocalLight},
    timestamps::{GpuStage, Timestamps, Work},
    visibility::{Bounds, Frustum},
};
use crate::ecs::{CameraComponent, MistVolume, VolumetricQuality as Quality};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec3A};
use web_time::Instant;
use wgpu::{
    BindingResource, CommandEncoder, Device, Queue, RenderPipeline, TextureFormat, TextureView,
};

const LIMIT: usize = 24;
const REGIONS: usize = 8;
const REACH: f32 = 56.;
const FORMAT: TextureFormat = TextureFormat::Rgba16Float;
const WGSL: &str = include_str!("volumetrics.wgsl");

pub(super) fn source(multisampled: bool) -> std::borrow::Cow<'static, str> {
    if multisampled {
        WGSL.replace("texture_depth_2d", "texture_depth_multisampled_2d")
            .into()
    } else {
        WGSL.into()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Region {
    lo: [f32; 4],
    hi: [f32; 4],
    tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    from_clip: [f32; 16],
    eye_time: [f32; 4],
    counts: [u32; 4],
    lamps: [LocalLight; LIMIT],
    regions: [Region; REGIONS],
}

fn visible(frustum: &Frustum, eye: Vec3, center: Vec3, radius: Vec3) -> bool {
    let edge = ((eye - center).abs() - radius).max(Vec3::ZERO);
    edge.length_squared() < REACH * REACH
        && frustum.contains(Some(Bounds {
            center: Vec3A::from(center),
            radius: Vec3A::from(radius),
        }))
}

impl Frame {
    fn gather(
        lights: &FrameLights,
        mist: &[MistVolume],
        quality: Quality,
        vp: Mat4,
        eye: Vec3,
        time: f32,
    ) -> Option<Self> {
        let (samples, scale, limit) = match quality {
            Quality::Off => return None,
            Quality::Low => (8, 4, 12),
            Quality::Balanced => (13, 3, 20),
            Quality::High => (20, 2, LIMIT),
        };
        let mut frame = Self::zeroed();
        let frustum = Frustum::new(vp);
        let mut regions = 0;
        for r in mist {
            let lo = Vec3::from(r.min);
            let hi = Vec3::from(r.max);
            let tint = Vec3::from(r.color);
            if !(lo.is_finite()
                && hi.is_finite()
                && lo.cmplt(hi).all()
                && tint.is_finite()
                && r.density.is_finite()
                && r.density > 0.
                && visible(&frustum, eye, (lo + hi) * 0.5, (hi - lo) * 0.5))
            {
                continue;
            }
            frame.regions[regions] = Region {
                lo: lo.extend(0.).to_array(),
                hi: hi.extend(0.).to_array(),
                tint: tint.max(Vec3::ZERO).extend(r.density.min(2.)).to_array(),
            };
            regions += 1;
            if regions == REGIONS {
                break;
            }
        }
        // Keep a deterministic nearest set even if the ECS iterates in a
        // different order. Baked surface lights can still scatter through air.
        let mut ranks = [(f32::INFINITY, u32::MAX); LIMIT];
        let mut used = 0;
        for &(id, l) in lights.local.iter().chain(lights.baked.iter()) {
            if l.scattering <= 0. {
                continue;
            }
            let (center, radius) = l.bounds();
            if !visible(&frustum, eye, center, Vec3::splat(radius)) {
                continue;
            }
            let d = (eye.distance(center) - radius).max(0.);
            let rank = (d, id);
            let i = ranks[..used].partition_point(|&item| item < rank);
            if i >= limit {
                continue;
            }
            let last = used.min(limit - 1);
            ranks.copy_within(i..last, i + 1);
            frame.lamps.copy_within(i..last, i + 1);
            ranks[i] = rank;
            let mut lamp = l;
            lamp.scattering *= ((REACH - d) / 9.).clamp(0., 1.);
            frame.lamps[i] = lamp;
            used = (used + 1).min(limit);
        }
        if regions + used == 0 {
            return None;
        }
        let inv = (vp.as_dmat4() * glam::DMat4::from_translation(eye.as_dvec3()))
            .inverse()
            .as_mat4();
        if !inv.is_finite() {
            return None;
        }
        frame.from_clip = inv.to_cols_array();
        frame.eye_time = eye.extend(time).to_array();
        frame.counts = [used as u32, regions as u32, samples, scale];
        Some(frame)
    }
}

// Periodic value noise. Sampling the resulting small 3D texture avoids
// hashing eight corners at each ray step. Octaves wrap at the texture edge.
fn noise() -> Vec<u8> {
    fn corner(x: u32, y: u32, z: u32, mask: u32) -> f32 {
        let mut h = (x & mask) | ((y & mask) << 6) | ((z & mask) << 12) | (mask << 18);
        h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
        h = (h ^ (h >> 15)).wrapping_mul(0x846ca68b);
        ((h ^ (h >> 16)) & 65535) as f32 / 65535.
    }
    fn value(p: Vec3, n: u32) -> f32 {
        let at = p * n as f32;
        let [x, y, z] = at.as_uvec3().to_array();
        let f = at - at.floor();
        let w = f * f * (Vec3::splat(3.) - 2. * f);
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let line = |y, z| mix(corner(x, y, z, n - 1), corner(x + 1, y, z, n - 1), w.x);
        let row = |z| mix(line(y, z), line(y + 1, z), w.y);
        mix(row(z), row(z + 1), w.z)
    }
    (0..32 * 32 * 32)
        .map(|i| {
            let p =
                (Vec3::new((i % 32) as f32, (i / 32 % 32) as f32, (i / 1024) as f32) + 0.5) / 32.;
            ((0.60 * value(p, 4) + 0.28 * value(p, 8) + 0.12 * value(p, 16) - 0.5) * 366. + 127.5)
                as u8
        })
        .collect()
}

struct Pipelines {
    multisampled: bool,
    format: TextureFormat,
    integrate: RenderPipeline,
    composite: RenderPipeline,
}
impl Pipelines {
    fn new(device: &Device, multisampled: bool, format: TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("volumetric lighting"),
            source: wgpu::ShaderSource::Wgsl(source(multisampled)),
        });
        let make = |entry: &str, format, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("triangle"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        Self {
            multisampled,
            format,
            integrate: make("integrate", FORMAT, None),
            composite: make(
                "composite",
                format,
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
        }
    }
}

struct Resources {
    noise: TextureView,
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    pipes: Pipelines,
    map: Option<([u32; 2], TextureView)>,
}

impl Resources {
    fn new(device: &Device, queue: &Queue, multisampled: bool, format: TextureFormat) -> Self {
        use wgpu::util::DeviceExt;
        let noise = device
            .create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("periodic mist"),
                    size: wgpu::Extent3d {
                        width: 32,
                        height: 32,
                        depth_or_array_layers: 32,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D3,
                    format: TextureFormat::R8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                &noise(),
            )
            .create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("mist"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            noise,
            sampler,
            map: None,
            pipes: Pipelines::new(device, multisampled, format),
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("visible light shafts"),
                size: std::mem::size_of::<Frame>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        }
    }
    fn resize(&mut self, device: &Device, size: [u32; 2]) {
        if self.map.as_ref().is_some_and(|(s, _)| *s == size) {
            return;
        }
        let [width, height] = size;
        let view = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("integrated light"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        self.map = Some((size, view));
    }
}

#[derive(Default)]
pub(super) struct Volumetrics {
    quality: Quality,
    mist: Vec<MistVolume>,
    start: Option<Instant>,
    gpu: Option<Resources>,
}

impl Volumetrics {
    pub fn enabled(&self) -> bool {
        self.quality != Quality::Off
    }
    pub fn configure(&mut self, camera: Option<&CameraComponent>) {
        self.quality = camera.map_or(Quality::Off, |c| c.volumetrics);
        self.mist.clear();
        if let Some(camera) = camera {
            self.mist.extend_from_slice(&camera.mist);
        }
        if !self.enabled() {
            self.gpu = None;
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        depth: &TextureView,
        format: TextureFormat,
        size: [u32; 2],
        samples: u32,
        vp: Mat4,
        eye: Vec3,
        lights: &FrameLights,
        timer: Option<&Timestamps>,
    ) -> u32 {
        if !self.enabled() {
            return 0;
        }
        let time = self
            .start
            .get_or_insert_with(Instant::now)
            .elapsed()
            .as_secs_f32();
        let Some(frame) = Frame::gather(lights, &self.mist, self.quality, vp, eye, time) else {
            return 0;
        };
        let multisampled = samples > 1;
        let gpu = self
            .gpu
            .get_or_insert_with(|| Resources::new(device, queue, multisampled, format));
        if gpu.pipes.multisampled != multisampled || gpu.pipes.format != format {
            gpu.pipes = Pipelines::new(device, multisampled, format);
        }
        let low = size.map(|n| n.div_ceil(frame.counts[3]));
        gpu.resize(device, low);
        let Some((_, map)) = &gpu.map else {
            return 0;
        };
        queue.write_buffer(&gpu.params, 0, bytemuck::bytes_of(&frame));
        let uniform = wgpu::BindGroupEntry {
            binding: 0,
            resource: gpu.params.as_entire_binding(),
        };
        let z = wgpu::BindGroupEntry {
            binding: 1,
            resource: BindingResource::TextureView(depth),
        };
        let mut render = |name: &str,
                          pipe: &RenderPipeline,
                          to: &TextureView,
                          entries: &[wgpu::BindGroupEntry<'_>],
                          load| {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(name),
                layout: &pipe.get_bind_group_layout(0),
                entries,
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(name),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: to,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: timer.and_then(|t| {
                    t.pass(
                        GpuStage::Volumetrics,
                        name,
                        Work {
                            draws: 1,
                            instances: 1,
                            triangles: 1,
                        },
                    )
                }),
                ..Default::default()
            });
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        };
        let name = timer.map(|_| {
            format!(
                "{} lights · {} banks · {}×{}",
                frame.counts[0], frame.counts[1], low[0], low[1]
            )
        });
        render(
            name.as_deref().unwrap_or("Light integration"),
            &gpu.pipes.integrate,
            map,
            &[
                uniform.clone(),
                z.clone(),
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::TextureView(&gpu.noise),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: BindingResource::Sampler(&gpu.sampler),
                },
            ],
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
        );
        render(
            "Depth-aware composite",
            &gpu.pipes.composite,
            target,
            &[
                uniform,
                z,
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: BindingResource::TextureView(map),
                },
            ],
            wgpu::LoadOp::Load,
        );
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(all(windows, not(target_vendor = "uwp")))]
    #[test]
    #[ignore = "requires a Direct3D 12 adapter"]
    fn direct3d_compiles_both_depth_variants() -> anyhow::Result<()> {
        let rt = tokio::runtime::Builder::new_current_thread().build()?;
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..Default::default()
        });
        let adapter = rt.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let (device, queue) =
            rt.block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
        for msaa in [false, true] {
            let _fixture = Resources::new(&device, &queue, msaa, TextureFormat::Bgra8UnormSrgb);
        }
        Ok(())
    }
    #[test]
    fn both_sample_counts_validate() {
        use wgpu::naga::{
            self,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        for multi in [false, true] {
            let src = source(multi);
            let shader = naga::front::wgsl::parse_str(&src)
                .map_err(|e| e.emit_to_string(&src))
                .expect("parse volumetrics");
            Validator::new(ValidationFlags::all(), Capabilities::empty())
                .validate(&shader)
                .expect("validate volumetrics");
        }
        assert_eq!(std::mem::size_of::<Frame>(), 96 + 64 * LIMIT + 48 * REGIONS);
        let voxels = noise();
        assert_eq!(voxels.len(), 32768);
        assert!(voxels.iter().any(|&v| v > 210) && voxels.iter().any(|&v| v < 45));
    }

    #[test]
    fn clip_and_budget_real_and_baked_sources() {
        let mut lights = FrameLights::default();
        let vp = Mat4::perspective_rh(1.0, 1.5, 0.1, 100.);
        let gather = |l: &FrameLights, q| Frame::gather(l, &[], q, vp, Vec3::ZERO, 0.);
        let mut lamp = LocalLight {
            range: 1.,
            position: [0., 0., -3.],
            color: [1.; 3],
            intensity: 3.,
            outer_cos: -1.,
            ..LocalLight::zeroed()
        };
        lights.local.push((50, lamp));
        lamp.scattering = 0.1;
        lights.baked.push((
            55,
            LocalLight {
                position: [0., 0., 10.],
                ..lamp
            },
        ));
        lights.baked.push((
            56,
            LocalLight {
                position: [0., 0., -70.],
                ..lamp
            },
        ));
        assert!(gather(&lights, Quality::Balanced).is_none());
        lights.baked.push((57, lamp));
        assert!(gather(&lights, Quality::Off).is_none());
        assert_eq!(gather(&lights, Quality::High).expect("baked").counts[0], 1);
        for id in (1..=30).rev() {
            lights.local.push((
                id,
                LocalLight {
                    position: [0., 0., -4. - id as f32],
                    ..lamp
                },
            ));
        }
        let f = gather(&lights, Quality::Low).expect("low budget");
        assert_eq!(f.counts, [12, 0, 8, 4]);
        assert_eq!(f.lamps[0].position, lamp.position);
        assert_eq!(f.lamps[11].position[2], -15.);
        lights.local.reverse();
        assert_eq!(
            bytemuck::bytes_of(&f),
            bytemuck::bytes_of(&gather(&lights, Quality::Low).expect("reordered"))
        );
        let mist = MistVolume {
            min: [-10., -1., -5.],
            max: [10., 1., -1.],
            density: 0.02,
            color: [0.1; 3],
        };
        let empty = FrameLights::default();
        assert!(Frame::gather(&empty, &[mist], Quality::Balanced, vp, Vec3::ZERO, 0.).is_some());
        assert!(Frame::gather(&empty, &[mist], Quality::High, vp, Vec3::splat(500.), 0.).is_none());
        assert!(
            Frame::gather(&empty, &[mist], Quality::High, Mat4::ZERO, Vec3::ZERO, 0.).is_none()
        );
    }
}
