//! Camera-relative clustered forward lighting. Screen and log-depth masks are
//! factored instead of storing a fixed-length list in each 3-D cell. Their
//! intersection selects candidates without a per-object or per-cell light cap.
use super::lighting::{GpuLightingData, GpuPointLight};
use crate::ecs::{LightMode, LightVolume, PointLight, World};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3, Vec4};

pub const LIGHT_LIMIT: usize = 1024;
const COLS: usize = 32;
const ROWS: usize = 18;
const SLICES: usize = 64;
const CELL_COUNT: usize = COLS * ROWS + SLICES;
const HEADER: usize = 12;
pub(super) const MASK_BYTES: u64 =
    ((HEADER + CELL_COUNT * (1 + LIGHT_LIMIT / 32)) * size_of::<u32>()) as u64;
pub(super) const LIGHT_BYTES: u64 = (LIGHT_LIMIT * size_of::<LocalLight>()) as u64;

/// Shared with clustered.wgsl. A negative outer cosine denotes a point.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct LocalLight {
    pub position: [f32; 3],
    pub range: f32,
    pub color: [f32; 3],
    pub intensity: f32,
    pub direction: [f32; 3],
    pub outer_cos: f32,
    pub inner_cos: f32,
    /// Negative requests a shadow. Upload uses a one-based layer, or zero.
    pub(super) shadow: f32,
    pub(super) shadow_texel: f32,
    pub(super) scattering: f32,
}

impl LocalLight {
    pub fn from_point(light: &PointLight, position: [f32; 3]) -> Option<Self> {
        let color = Vec3::from(light.color);
        if !Vec3::from(position).is_finite()
            || !color.is_finite()
            || color.max_element() <= 0.
            || !light.range.is_finite()
            || light.range <= 0.
            || !light.intensity.is_finite()
            || light.intensity <= 0.
        {
            return None;
        }
        Some(Self {
            position,
            range: light.range,
            color: light.color,
            intensity: light.intensity,
            direction: [0.; 3],
            outer_cos: -1.,
            inner_cos: 1.,
            shadow: if light.shadows { -1. } else { 0. },
            shadow_texel: 0.,
            scattering: if light.scattering.is_finite() {
                light.scattering.clamp(0., 4.)
            } else {
                0.
            },
        })
    }
    pub fn as_spot(mut self, rotation: [f32; 4], inner: f32, outer: f32) -> Self {
        let q = Quat::from_array(rotation);
        let direction = if q.is_finite() && q.length_squared() > 1e-10 {
            q.normalize() * Vec3::NEG_Z
        } else {
            Vec3::NEG_Z
        };
        let outer = outer.clamp(0.1, 89.9);
        self.direction = direction.to_array();
        self.outer_cos = outer.to_radians().cos();
        self.inner_cos = inner.clamp(0., outer).to_radians().cos();
        self
    }
    /// The smallest enclosing ball of a finite spherical sector.
    pub(super) fn bounds(&self) -> (Vec3, f32) {
        let centre = Vec3::from(self.position);
        if self.outer_cos < 0. {
            return (centre, self.range);
        }
        let cosine = self.outer_cos;
        let (distance, radius) = if cosine >= std::f32::consts::FRAC_1_SQRT_2 {
            let r = self.range / (2. * cosine);
            (r, r)
        } else {
            (
                self.range * cosine,
                self.range * (1. - cosine * cosine).max(0.).sqrt(),
            )
        };
        (centre + Vec3::from(self.direction) * distance, radius)
    }
}

/// Keep light collection independent of the camera so Studio and the player
/// use the same interpolated world and cull against their own physical viewport.
#[derive(Clone, Default)]
pub struct FrameLights {
    pub global: GpuLightingData,
    /// World center and half extent of each requested directional shadow.
    pub sun_bounds: [[f32; 4]; 4],
    pub local: Vec<(u32, LocalLight)>,
    pub baked: Vec<(u32, LocalLight)>,
    pub volume: Option<LightVolume>,
}

impl FrameLights {
    pub fn collect_local(&mut self, world: &World) {
        self.local
            .reserve(world.point_lights.len() + world.spot_lights.len());
        self.volume = world
            .light_volumes
            .iter()
            .filter(|(index, volume)| {
                !volume.asset.is_empty()
                    && world
                        .allocator
                        .live_id(**index)
                        .is_some_and(|id| world.is_active(&id))
            })
            .min_by_key(|(index, _)| **index)
            .map(|(_, volume)| volume.clone());
        for_local_lights(world, |index, mode, light| {
            // If no volume is ready the renderer promotes these to realtime.
            if mode == LightMode::Baked {
                self.baked.push((index, light));
            } else {
                self.local.push((index, light));
            }
        });
    }
}
pub(crate) fn for_local_lights(world: &World, mut visit: impl FnMut(u32, LightMode, LocalLight)) {
    let mut gather = |index: u32, source: &PointLight, cone: Option<(f32, f32)>| {
        let Some(id) = world.allocator.live_id(index) else {
            return;
        };
        if !world.is_active(&id) {
            return;
        }
        let pose = world.world_transform(&id).unwrap_or_default();
        if let Some(mut light) = LocalLight::from_point(source, pose.position) {
            if let Some((inner, outer)) = cone {
                light = light.as_spot(pose.rotation, inner, outer);
            }
            visit(index, source.mode, light);
        }
    };
    for (&idx, light) in &world.point_lights {
        gather(idx, light, None);
    }
    for (&idx, light) in &world.spot_lights {
        gather(
            idx,
            &light.light,
            Some((light.inner_degrees, light.outer_degrees)),
        );
    }
}

#[derive(Default, Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LightStats {
    #[serde(default)]
    pub probes: u32,
    #[serde(default)]
    pub baked: u32,
    #[serde(default)]
    pub shadow_faces: u32,
    #[serde(default)]
    pub shadow_draws: u32,
    #[serde(default)]
    pub shadow_overflow: u32,
    pub active: u32,
    pub visible: u32,
    pub overflow: u32,
    pub max_tile_lights: u32,
    pub upload_bytes: u32,
    pub prepare_ms: f64,
}

fn normalized(plane: Vec4) -> Vec4 {
    let len = plane.truncate().length();
    if len > 0. { plane / len } else { plane }
}

struct View {
    x: [Vec4; COLS + 1],
    y: [Vec4; ROWS + 1],
    near: Vec4,
    far: Vec4,
    depth: Vec4,
    scale: f32,
}
impl View {
    fn new(vp: Mat4) -> Self {
        let [x, y, z, w] = vp.transpose().to_cols_array_2d().map(Vec4::from_array);
        let split =
            |axis: Vec4, i: usize, n: usize| normalized(axis - w * (2. * i as f32 / n as f32 - 1.));
        Self {
            x: std::array::from_fn(|i| split(x, i, COLS)),
            y: std::array::from_fn(|i| split(-y, i, ROWS)),
            near: normalized(z),
            far: normalized(w - z),
            depth: w,
            scale: w.truncate().length(),
        }
    }
    fn cells(&self, light: &LocalLight) -> Option<Cells> {
        let (centre, radius) = light.bounds();
        let p = centre.extend(1.);
        let r = radius * 1.00001 + 0.0001;
        if self.near.dot(p) < -r || self.far.dot(p) < -r {
            return None;
        }
        let depth = self.depth.dot(p);
        let half = r * self.scale;
        let slice = |d: f32| ((d.max(0.0625).log2() * 4. + 16.) as usize).min(SLICES - 1);
        let span = |planes: &[Vec4]| {
            let last = planes.len() - 1;
            if planes[0].dot(p) < -r || planes[last].dot(p) > r {
                return None;
            }
            let a = (0..last).find(|i| planes[i + 1].dot(p) <= r)?;
            let b = (a..last).rev().find(|&i| planes[i].dot(p) >= -r)?;
            Some((a, b))
        };
        Some(Cells {
            x: span(&self.x)?,
            y: span(&self.y)?,
            z: (slice(depth - half), slice(depth + half)),
        })
    }
}

#[derive(Debug, Clone, Copy)]
struct Cells {
    x: (usize, usize),
    y: (usize, usize),
    z: (usize, usize),
}
#[derive(Default)]
pub(super) struct Clusters {
    candidates: Vec<(f32, u32, LocalLight, Cells)>,
    pub lights: Vec<LocalLight>,
    pub mask: Vec<u32>,
    pub stats: LightStats,
}

impl Clusters {
    /// Camera grids have independent visibility and rankings. Only reuse
    /// a shadow layer for the exact light that populated it this frame.
    pub fn share_shadows(&mut self, primary: &Self) {
        for (light, (_, id, _, _)) in self.lights.iter_mut().zip(&self.candidates) {
            if light.shadow >= 0. {
                continue;
            }
            light.shadow = 0.;
            if let Some((source, _)) =
                primary
                    .lights
                    .iter()
                    .zip(&primary.candidates)
                    .find(|(source, (_, key, _, _))| {
                        source.shadow > 0. && key == id && source.outer_cos == light.outer_cos
                    })
            {
                light.shadow = source.shadow;
                light.shadow_texel = source.shadow_texel;
            }
        }
    }

    pub fn prepare(
        &mut self,
        sources: &FrameLights,
        vp: Mat4,
        eye: Vec3,
        rect: [u32; 4],
        debug: bool,
    ) -> GpuLightingData {
        let start = web_time::Instant::now();
        let view = View::new(vp);
        self.candidates.clear();
        for &(id, light) in &sources.local {
            if let Some(cells) = view.cells(&light) {
                // Approximate solid angle weighted by peak radiance. Stable
                // tie-breaking avoids selection flicker after hash-map edits.
                let d2 = eye.distance_squared(Vec3::from(light.position));
                let strength = (light.intensity * Vec3::from(light.color).max_element()).sqrt();
                let rank = d2 / (light.range * light.range * strength).max(1e-8);
                self.candidates.push((rank, id, light, cells));
            }
        }
        self.candidates.sort_unstable_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then(a.1.cmp(&b.1))
                .then(a.2.outer_cos.total_cmp(&b.2.outer_cos))
        });
        let count = self.candidates.len().min(LIGHT_LIMIT);
        let stride = 1 + count.div_ceil(32);
        self.lights.clear();
        self.mask.clear();
        self.mask.extend(rect.map(|x| (x as f32).to_bits()));
        self.mask
            .extend([COLS as u32, ROWS as u32, stride as u32, debug as u32]);
        // Reconstruct reciprocal clip W from NDC on every backend. Invert once
        // in double precision to avoid cancellation with translated cameras.
        let row = vp.as_dmat4().inverse().row(3).as_vec4();
        self.mask.extend(row.to_array().map(f32::to_bits));
        self.mask.resize(HEADER + CELL_COUNT * stride, 0);
        let mut globals = sources.global;
        let mut tile_counts = [0u32; COLS * ROWS];
        for (index, &(_, _, light, cells)) in self.candidates.iter().take(count).enumerate() {
            if light.outer_cos < 0.
                && (globals.point_light_count as usize) < globals.point_lights.len()
            {
                globals.point_lights[globals.point_light_count as usize] = GpuPointLight {
                    position: light.position,
                    range: light.range,
                    color: light.color,
                    intensity: light.intensity,
                };
                globals.point_light_count += 1;
            }
            self.lights.push(light);
            let word = index / 32;
            let mut add = |cell: usize| {
                let base = HEADER + cell * stride;
                self.mask[base] |= 1 << (word as u32);
                self.mask[base + 1 + word] |= 1 << (index % 32);
            };
            for y in cells.y.0..=cells.y.1 {
                for x in cells.x.0..=cells.x.1 {
                    let i = y * COLS + x;
                    add(i);
                    tile_counts[i] += 1;
                }
            }
            for z in cells.z.0..=cells.z.1 {
                add(COLS * ROWS + z);
            }
        }
        self.stats = LightStats {
            probes: 0,
            baked: 0,
            shadow_faces: 0,
            shadow_draws: 0,
            shadow_overflow: 0,
            active: sources.local.len() as u32,
            visible: count as u32,
            overflow: (self.candidates.len() - count) as u32,
            max_tile_lights: tile_counts.into_iter().max().unwrap_or_default(),
            upload_bytes: (self.lights.len() * size_of::<LocalLight>()
                + self.mask.len() * 4
                + size_of::<GpuLightingData>()) as u32,
            prepare_ms: start.elapsed().as_secs_f64() * 1000.,
        };
        globals
    }
}

#[cfg(test)]
#[path = "cluster_tests.rs"]
mod tests;
