//! Deterministic CPU baking shared by the editor and CLI. Static obstructors
//! use the same mesh import and world transforms as the live renderer.
use super::{
    BakedVolume, Grid,
    geometry::{EPS, Geometry},
};
use crate::{
    ecs::{LightMode, World},
    renderer::{LocalLight, for_local_lights},
    vfs::Vfs,
};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use whatever_orchestra::{Conductor, Job};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BakeQuality {
    Preview,
    Final,
}

#[derive(Default)]
pub struct BakeControl {
    cancelled: Arc<AtomicBool>,
    completed: Arc<AtomicUsize>,
    total: AtomicUsize,
}

impl BakeControl {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
    pub fn progress(&self) -> (usize, usize) {
        (
            self.completed.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }
    pub fn check(&self) -> Result<()> {
        ensure!(
            !self.cancelled.load(Ordering::Relaxed),
            "lighting bake cancelled"
        );
        Ok(())
    }
}

#[derive(Debug)]
pub struct BakeReport {
    pub asset: String,
    pub volume: BakedVolume,
    pub triangles: usize,
    pub baked: usize,
    pub mixed: usize,
}

const AXES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];
struct Source {
    direct: bool,
    light: LocalLight,
}

impl Source {
    /// Match the starter shaders' finite quadratic attenuation and smooth cone.
    fn incoming(&self, p: Vec3, geometry: &Geometry) -> Option<(Vec3, Vec3)> {
        let lamp = &self.light;
        let delta = Vec3::from(lamp.position) - p;
        let d2 = delta.length_squared();
        if d2 >= lamp.range * lamp.range || d2 <= EPS * EPS {
            return None;
        }
        let d = d2.sqrt();
        let dir = delta / d;
        let mut fade = 1. - d / lamp.range;
        fade *= fade;
        if lamp.outer_cos >= 0. {
            let ct = -dir.dot(lamp.direction.into());
            let t = ((ct - lamp.outer_cos) / (lamp.inner_cos - lamp.outer_cos).max(1.0e-6))
                .clamp(0., 1.);
            fade *= t * t * (3. - 2. * t);
        }
        if fade <= 0. || geometry.trace(p, dir, d - EPS, true).is_some() {
            return None;
        }
        Some((
            dir,
            Vec3::from(lamp.color).max(Vec3::ZERO) * (lamp.intensity * fade),
        ))
    }
}

struct Sampler {
    geometry: Geometry,
    sources: Vec<Source>,
    directions: Vec<Vec3>,
    grid: Grid,
    albedo: f32,
    distance: f32,
}

impl Sampler {
    fn sample(&self, index: usize) -> [u32; 6] {
        let p = self.grid.position(index);
        let mut lobes = [Vec3::ZERO; 6];
        let mut add = |direction: Vec3, radiance: Vec3| {
            for (lobe, axis) in lobes.iter_mut().zip(AXES) {
                *lobe += radiance * direction.dot(axis).max(0.);
            }
        };
        for source in &self.sources {
            if source.direct
                && let Some((dir, value)) = source.incoming(p, &self.geometry)
            {
                add(dir, value);
            }
        }
        // A single diffuse bounce. Uniform sphere sampling gives a 4*pi/N
        // solid angle and Lambert's BRDF contributes albedo/pi. Mixed
        // sources participate here only. Their direct light stays live.
        if self.albedo > 0. {
            let factor = 4. * self.albedo / self.directions.len() as f32;
            for &dir in &self.directions {
                let Some(hit) = self.geometry.trace(p, dir, self.distance, false) else {
                    continue;
                };
                let point = p + dir * hit.distance + hit.normal * (EPS * 3.);
                let mut reflected = Vec3::ZERO;
                for source in &self.sources {
                    if let Some((incoming, value)) = source.incoming(point, &self.geometry) {
                        reflected += value * hit.normal.dot(incoming).max(0.);
                    }
                }
                add(dir, reflected * factor);
            }
        }

        let mut encoded = [0u32; 6];
        for (i, (axis, c)) in AXES.into_iter().zip(lobes).enumerate() {
            // The fourth channel is free space to the nearest surface along
            // this axis. Reject interpolation across a wall in the shader.
            let step = self.grid.step[i / 2];
            let visibility = self.geometry.trace(p, axis, step, false).map_or(255, |h| {
                (h.distance / step * 255.).round().clamp(0., 254.) as u8
            });
            let [r, g, b] = c
                .to_array()
                .map(|v| (v.clamp(0., 16.).sqrt() * 63.75).round() as u8);
            encoded[i] = u32::from_le_bytes([r, g, b, visibility]);
        }
        encoded
    }
}

pub fn bake_lighting(
    world: &World,
    vfs: &dyn Vfs,
    quality: BakeQuality,
    control: &BakeControl,
) -> Result<BakeReport> {
    bake_with(world, vfs, quality, control, dispatch)
}

fn bake_with(
    world: &World,
    vfs: &dyn Vfs,
    quality: BakeQuality,
    control: &BakeControl,
    execute: impl FnOnce(Sampler, usize, &BakeControl) -> Result<Vec<[u32; 6]>>,
) -> Result<BakeReport> {
    control.check()?;
    let mut volumes = world.light_volumes.iter().filter_map(|(&idx, settings)| {
        let id = world.allocator.live_id(idx)?;
        world.is_active(&id).then_some((id, settings))
    });
    let (id, settings) = volumes
        .next()
        .context("add a Light Volume component to the scene")?;
    ensure!(
        volumes.next().is_none(),
        "enable exactly one Light Volume in the scene"
    );
    let transform = world.world_transform(&id).unwrap_or_default();
    let grid = Grid::new(transform.position.into(), settings)?;
    let mut lights = Vec::new();
    for_local_lights(world, |idx, mode, light| {
        if mode != LightMode::Realtime {
            lights.push((
                idx,
                Source {
                    direct: mode == LightMode::Baked,
                    light,
                },
            ));
        }
    });
    ensure!(
        !lights.is_empty(),
        "set a point or spot light to Baked or Mixed"
    );
    lights.sort_by_key(|(id, _)| *id);
    let sources: Vec<_> = lights.into_iter().map(|(_, source)| source).collect();
    let baked = sources.iter().filter(|s| s.direct).count();
    let mixed = sources.len() - baked;
    let count = grid.count();
    control.total.store(count, Ordering::Relaxed);
    control.completed.store(0, Ordering::Relaxed);
    let geometry = Geometry::from_world(world, vfs, control)?;
    let triangles = geometry.len();
    let rays = match quality {
        BakeQuality::Preview => 12,
        BakeQuality::Final => 64,
    };
    let directions = (0..rays)
        .map(|k| {
            let y = 1. - 2. * (k as f32 + 0.5) / rays as f32;
            let r = (1. - y * y).sqrt();
            let (s, c) = (k as f32 * 2.3999631).sin_cos();
            Vec3::new(r * c, y, r * s)
        })
        .collect();
    let sampler = Sampler {
        geometry,
        sources,
        directions,
        grid,
        albedo: settings.indirect,
        distance: Vec3::from(settings.size).length(),
    };
    let samples = execute(sampler, count, control)?;
    control.check()?;
    let volume = BakedVolume { grid, samples };
    Ok(BakeReport {
        asset: settings.asset.clone(),
        volume,
        triangles,
        baked,
        mixed,
    })
}

fn dispatch(sampler: Sampler, count: usize, control: &BakeControl) -> Result<Vec<[u32; 6]>> {
    if count < 256 || cfg!(target_arch = "wasm32") {
        return (0..count)
            .map(|i| {
                control.check()?;
                let pixel = sampler.sample(i);
                control.completed.fetch_add(1, Ordering::Relaxed);
                Ok(pixel)
            })
            .collect();
    }
    let sampler = Arc::new(sampler);
    let completed = control.completed.clone();
    let cancelled = control.cancelled.clone();
    let pool = Conductor::new(12, move || {
        let (sampler, completed, cancelled) =
            (sampler.clone(), completed.clone(), cancelled.clone());
        move |range: std::ops::Range<usize>, _: Vec<Arc<Vec<[u32; 6]>>>| {
            let mut rows = Vec::with_capacity(range.len());
            for i in range {
                if cancelled.load(Ordering::Relaxed) {
                    return Err("lighting bake cancelled".into());
                }
                rows.push(sampler.sample(i));
                if rows.len().is_multiple_of(32) {
                    completed.fetch_add(32, Ordering::Relaxed);
                }
            }
            completed.fetch_add(rows.len() % 32, Ordering::Relaxed);
            Ok(rows)
        }
    })?;
    // Occluded probes cost more. Give idle musicians another range instead
    // of partitioning the whole grid into one static slice per core.
    let size = count.div_ceil(pool.width() * 8).max(16);
    let jobs = (0..count)
        .step_by(size)
        .map(|i| Job::new(i..(i + size).min(count), vec![]))
        .collect();
    let report = pool
        .play(jobs)
        .map_err(anyhow::Error::msg)?
        .finished
        .recv()?;
    let mut samples = Vec::with_capacity(count);
    for batch in report.results {
        samples.extend_from_slice(&batch.map_err(anyhow::Error::msg)?);
    }
    Ok(samples)
}

#[cfg(test)]
fn previous(sampler: Sampler, count: usize, control: &BakeControl) -> Result<Vec<[u32; 6]>> {
    use std::thread;
    let workers = thread::available_parallelism()
        .map_or(2, |n| n.get().saturating_sub(1))
        .clamp(1, 12);
    let mut samples = vec![[0u32; 6]; count];
    thread::scope(|scope| {
        for (i, chunk) in samples.chunks_mut(count.div_ceil(workers)).enumerate() {
            let sampler = &sampler;
            scope.spawn(move || {
                for (j, pixel) in chunk.iter_mut().enumerate() {
                    if control.cancelled.load(Ordering::Relaxed) {
                        return;
                    }
                    *pixel = sampler.sample(i * count.div_ceil(workers) + j);
                    control.completed.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    Ok(samples)
}

#[cfg(test)]
pub(super) fn previous_bake(world: &World, vfs: &dyn Vfs) -> Result<BakeReport> {
    bake_with(
        world,
        vfs,
        BakeQuality::Final,
        &BakeControl::default(),
        previous,
    )
}
