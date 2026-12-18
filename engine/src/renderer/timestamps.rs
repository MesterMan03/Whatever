//! Non-blocking, opt-in GPU profiling. Each submission carries its own layout
//! through readback. A delayed result can never be attributed to a newer frame.
use serde::Serialize;
use std::{cell::RefCell, sync::mpsc};

const CAPACITY: u32 = 512;
const BYTES: u64 = CAPACITY as u64 * 8;
const ROOT_RESERVE: u32 = 96;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum GpuStage {
    Upload,
    Skinning,
    Graphics,
    Compute,
    Shadow,
    Camera,
    Reflection,
    Scene,
    Sprites,
    Depth,
    Material,
    Text,
    Volumetrics,
    Post,
    Analyse,
    Motion,
    Interpolate,
    Upscale,
    Ui,
    Transfer,
}

impl GpuStage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Upload => "Mesh uploads",
            Self::Skinning => "GPU skinning",
            Self::Graphics => "Graphics draw",
            Self::Compute => "Graphics compute",
            Self::Shadow => "Shadow depth",
            Self::Camera => "Camera feed",
            Self::Reflection => "Planar glass",
            Self::Scene => "Main view",
            Self::Sprites => "Sprites",
            Self::Depth => "Depth",
            Self::Material => "Material",
            Self::Text => "World text",
            Self::Volumetrics => "Volumetric light",
            Self::Post => "Post effects",
            Self::Analyse => "Image analysis",
            Self::Motion => "Motion estimation",
            Self::Interpolate => "Interpolation",
            Self::Upscale => "Upscale",
            Self::Ui => "Interface",
            Self::Transfer => "Present copy",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct Work {
    pub draws: u32,
    pub instances: u32,
    pub triangles: u64,
}

impl Work {
    pub fn quads(draws: u32) -> Self {
        Self {
            draws,
            instances: draws,
            triangles: u64::from(draws) * 2,
        }
    }
    pub(super) fn group(draws: &[super::instancing::Draw<'_>]) -> Self {
        let mut work = Self::default();
        for d in draws {
            let count = d.instances.len() as u32;
            work.draws += 1;
            work.instances = work.instances.saturating_add(count);
            work.triangles += u64::from(count) * (d.batch.indices.len() as u64 / 3);
        }
        work
    }
    pub fn add(&mut self, other: Self) {
        self.draws = self.draws.saturating_add(other.draws);
        self.instances = self.instances.saturating_add(other.instances);
        self.triangles = self.triangles.saturating_add(other.triangles);
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuSpan {
    pub stage: GpuStage,
    pub label: String,
    /// Parent index in the same submission. Never count a child twice.
    pub parent: Option<usize>,
    pub work: Work,
    pub start_ms: Option<f64>,
    pub ms: Option<f64>,
    #[serde(skip)]
    pair: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Submission {
    #[default]
    World,
    Endpoint,
    Copy,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuTimes {
    pub frame: u64,
    pub submission: Submission,
    /// Relative to the graphics queue's clock. No implied CPU synchronization.
    pub clock_ms: Option<f64>,
    pub scene_ms: f64,
    pub camera_ms: f64,
    pub reconstruction_ms: f64,
    pub reflection_ms: Option<f64>,
    /// Sum of non-overlapping measured top-level ranges on the graphics queue.
    pub total_ms: Option<f64>,
    pub partial: bool,
    pub spans: Vec<GpuSpan>,
}

#[derive(Default)]
struct Plan {
    spans: Vec<GpuSpan>,
    queries: u32,
    root: Option<usize>,
    saturated: bool,
}

impl Plan {
    fn allocate(
        &mut self,
        stage: GpuStage,
        label: &str,
        nested: bool,
        timed: bool,
        work: Work,
    ) -> Option<u32> {
        let parent = if nested { self.root } else { None };
        if let Some(i) = parent {
            self.spans[i].work.add(work);
        }
        // Keep GPU and CPU metadata bounded even with adversarial material counts.
        let limit = if nested {
            CAPACITY - ROOT_RESERVE
        } else {
            CAPACITY
        };
        if self.spans.len() >= (limit / 2) as usize {
            self.saturated = true;
            if !nested {
                self.root = None;
            }
            return None;
        }
        let pair = timed.then(|| {
            self.queries += 2;
            self.queries - 2
        });
        if !nested {
            self.root = Some(self.spans.len());
        }
        self.spans.push(GpuSpan {
            stage,
            label: label.chars().take(180).collect(),
            parent,
            work,
            start_ms: None,
            ms: None,
            pair,
        });
        pair
    }

    fn decode(self, frame: u64, submission: Submission, ticks: &[u64], period: f32) -> GpuTimes {
        let mut out = GpuTimes {
            frame,
            submission,
            spans: self.spans,
            partial: self.saturated || ticks.len() < self.queries as usize,
            ..Default::default()
        };
        let ms = |ticks: u64| ticks as f64 * f64::from(period) / 1e6;
        let first = ticks.first().copied().unwrap_or_default();
        if !ticks.is_empty() && period.is_finite() && period > 0. {
            out.clock_ms = Some(ms(first));
        }
        for s in &mut out.spans {
            let Some(i) = s.pair.map(|i| i as usize) else {
                continue;
            };
            let Some(&[start, end]) = ticks.get(i..i + 2) else {
                continue;
            };
            if end < start || start < first || !period.is_finite() || period <= 0. {
                out.partial = true;
                continue;
            }
            let value = ms(end - start);
            s.start_ms = Some(ms(start - first));
            s.ms = Some(value);
            if s.parent.is_some() {
                continue;
            }
            *out.total_ms.get_or_insert(0.) += value;
            match s.stage {
                GpuStage::Scene => out.scene_ms += value,
                GpuStage::Post | GpuStage::Volumetrics => out.camera_ms += value,
                GpuStage::Analyse
                | GpuStage::Motion
                | GpuStage::Interpolate
                | GpuStage::Upscale => out.reconstruction_ms += value,
                GpuStage::Reflection => *out.reflection_ms.get_or_insert(0.) += value,
                _ => {}
            }
        }
        out
    }
}

struct Clock {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    free: Vec<wgpu::Buffer>,
    in_pass: bool,
    encoder: bool,
}
impl Clock {
    fn new(device: &wgpu::Device) -> Option<Self> {
        let features = device.features();
        if !features.contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("GPU timeline"),
                size: BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("GPU timeline"),
                ty: wgpu::QueryType::Timestamp,
                count: CAPACITY,
            }),
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            free: (0..8)
                .map(|_| buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST))
                .collect(),
            in_pass: features.contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES),
            encoder: features.contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
        })
    }
}

/// A plan is moved into the callback at submit, together with the original ID.
pub(super) struct Pending {
    buffer: Option<wgpu::Buffer>,
    plan: Plan,
}
type Readback = (u64, Submission, Pending, bool);

pub(super) struct Timestamps {
    clock: Option<Clock>,
    plan: RefCell<Plan>,
    tx: mpsc::Sender<Readback>,
    rx: mpsc::Receiver<Readback>,
    pub completed: Vec<GpuTimes>,
}

impl Timestamps {
    pub fn new(device: &wgpu::Device) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            clock: Clock::new(device),
            plan: RefCell::default(),
            tx,
            rx,
            completed: Vec::new(),
        }
    }

    fn clock(&self) -> Option<&Clock> {
        self.clock.as_ref().filter(|c| !c.free.is_empty())
    }

    pub fn begin(&self) {
        *self.plan.borrow_mut() = Plan::default();
    }

    pub fn pass(
        &self,
        stage: GpuStage,
        label: &str,
        work: Work,
    ) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let clock = self.clock();
        let start = self
            .plan
            .borrow_mut()
            .allocate(stage, label, false, clock.is_some(), work)?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &clock?.queries,
            beginning_of_pass_write_index: Some(start),
            end_of_pass_write_index: Some(start + 1),
        })
    }

    pub fn compute(
        &self,
        stage: GpuStage,
        label: &str,
    ) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let clock = self.clock();
        let start = self.plan.borrow_mut().allocate(
            stage,
            label,
            false,
            clock.is_some(),
            Work::default(),
        )?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set: &clock?.queries,
            beginning_of_pass_write_index: Some(start),
            end_of_pass_write_index: Some(start + 1),
        })
    }

    pub fn group(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        stage: GpuStage,
        label: &str,
        work: Work,
    ) -> Option<u32> {
        let clock = self.clock().filter(|c| c.in_pass);
        let start = self
            .plan
            .borrow_mut()
            .allocate(stage, label, true, clock.is_some(), work)?;
        pass.write_timestamp(&clock?.queries, start);
        Some(start + 1)
    }

    pub fn end_group(&self, pass: &mut wgpu::RenderPass<'_>, end: Option<u32>) {
        if let (Some(i), Some(c)) = (end, self.clock()) {
            pass.write_timestamp(&c.queries, i);
        }
    }

    pub fn command(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        stage: GpuStage,
        name: &str,
    ) -> Option<u32> {
        let clock = self.clock().filter(|c| c.encoder)?;
        let start = self
            .plan
            .borrow_mut()
            .allocate(stage, name, false, true, Work::default())?;
        encoder.write_timestamp(&clock.queries, start);
        Some(start + 1)
    }

    pub fn end_command(&self, encoder: &mut wgpu::CommandEncoder, end: Option<u32>) {
        if let (Some(i), Some(c)) = (end, self.clock()) {
            encoder.write_timestamp(&c.queries, i);
        }
    }

    pub fn resolve(&mut self, encoder: &mut wgpu::CommandEncoder) -> Pending {
        let mut plan = self.plan.take();
        let buffer = self.clock.as_mut().and_then(|c| {
            if plan.queries == 0 {
                return None;
            }
            let buffer = c.free.pop()?;
            encoder.resolve_query_set(&c.queries, 0..plan.queries, &c.resolve, 0);
            encoder.copy_buffer_to_buffer(&c.resolve, 0, &buffer, 0, u64::from(plan.queries) * 8);
            Some(buffer)
        });
        if self.clock.is_some() && buffer.is_none() && !plan.spans.is_empty() {
            plan.saturated = true;
        }
        Pending { buffer, plan }
    }

    pub fn submit(&self, pending: Pending, frame: u64, kind: Submission) {
        let tx = self.tx.clone();
        if let Some(buffer) = pending.buffer.clone() {
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = tx.send((frame, kind, pending, result.is_ok()));
                });
        } else {
            let _ = tx.send((frame, kind, pending, false));
        }
    }

    /// Called once per world frame after queue submission. Do not wait for GPU work.
    pub fn collect(&mut self, queue: &wgpu::Queue, samples: &mut Vec<(u64, f64)>) {
        samples.clear();
        self.completed.clear();
        for (frame, kind, pending, ok) in self.rx.try_iter() {
            let plan = pending.plan;
            let sample = if let (true, Some(buffer)) = (ok, pending.buffer.as_ref()) {
                let count = plan.queries as usize;
                let data = buffer.slice(..).get_mapped_range();
                plan.decode(
                    frame,
                    kind,
                    bytemuck::cast_slice(&data[..count * 8]),
                    queue.get_timestamp_period(),
                )
            } else {
                plan.decode(frame, kind, &[], 1.)
            };
            if let (Some(buffer), Some(clock)) = (pending.buffer, &mut self.clock) {
                if ok {
                    buffer.unmap();
                }
                clock.free.push(buffer);
            }
            if kind == Submission::World
                && !sample.partial
                && let Some(ms) = sample.total_ms
            {
                samples.push((frame, ms));
            }
            self.completed.push(sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_original_frame_and_excludes_nested_work_from_total() {
        let mut p = Plan::default();
        for (stage, nested) in [
            (GpuStage::Reflection, false),
            (GpuStage::Reflection, false),
            (GpuStage::Scene, false),
            (GpuStage::Material, true),
            (GpuStage::Post, false),
            (GpuStage::Upscale, false),
            (GpuStage::Ui, false),
        ] {
            p.allocate(
                stage,
                "test",
                nested,
                true,
                if nested {
                    Work::quads(5)
                } else {
                    Work::default()
                },
            );
        }
        let t = p.decode(
            318,
            Submission::World,
            &[
                100, 200, 210, 310, 350, 4350, 500, 3100, 4400, 4900, 5100, 5600, 5680, 5920,
            ],
            1000.,
        );
        assert_eq!(t.frame, 318);
        assert_eq!(t.reflection_ms, Some(0.2));
        assert_eq!(
            [t.scene_ms, t.camera_ms, t.reconstruction_ms],
            [4., 0.5, 0.5]
        );
        assert_eq!(t.spans[2].work.triangles, 10);
        assert_eq!(t.spans[3].ms, Some(2.6));
        assert_eq!(t.spans[3].parent, Some(2));
        assert_eq!(t.spans[3].start_ms, Some(0.4));
        assert!((t.total_ms.expect("measured") - 5.44).abs() < 0.00001);
        assert!(!t.partial);
    }
    #[test]
    fn missing_hardware_or_invalid_results_never_fabricate_zeroes() {
        for (enabled, values) in [
            (false, &[][..]),
            (true, &[900, 200][..]),
            (true, &[900][..]),
        ] {
            let mut p = Plan::default();
            p.allocate(GpuStage::Upscale, "test", false, enabled, Work::default());
            let s = p.decode(1, Submission::Endpoint, values, 1.);
            assert_eq!(s.total_ms, None);
            assert_eq!(s.spans[0].ms, None);
            assert_eq!(s.partial, enabled);
        }
    }
    #[test]
    fn reserves_queries_for_late_passes_on_large_scenes() {
        let mut plan = Plan::default();
        plan.allocate(GpuStage::Scene, "", false, true, Work::default());
        for _ in 0..1000 {
            plan.allocate(GpuStage::Material, "", true, true, Work::quads(1));
        }
        assert_eq!(plan.spans[0].work.draws, 1000);
        assert!(
            plan.allocate(GpuStage::Ui, "", false, true, Work::default())
                .is_some()
        );
        assert!(plan.saturated);
        assert!(plan.queries <= CAPACITY);
    }
}
