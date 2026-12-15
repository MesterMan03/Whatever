//! Bounded capture. CPU frames, independent worker ticks and completed GPU
//! submissions are joined by IDs. No GPU waits and no extrapolated samples.
use super::{Span, TickQueue, TickSample, Track, now_ms};
use crate::{
    renderer::{GpuTimes, Submission, Work},
    runtime::FrameTimings,
};
use serde::Serialize;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Counters {
    pub memory: super::Memory,
    pub meshes: u32,
    pub visible: u32,
    pub uploads: u32,
    pub bytes: u64,
    pub skin_dispatches: u32,
    pub palette_bytes: u64,
    pub skinned_vertices: u64,
    pub cameras: u32,
    pub pipelines: u32,
    pub msaa: u32,
    pub batching_ms: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Frame {
    pub tick: u64,
    pub start_ms: f64,
    pub presented_ms: f64,
    pub timing: FrameTimings,
    pub counters: Counters,
    pub spans: Vec<Span>,
    pub gpu: Vec<GpuTimes>,
    pub endpoint_ms: Option<f64>,
    pub endpoint_cpu_ms: Option<f64>,
    pub endpoint_acquire_ms: Option<f64>,
}
impl Frame {
    pub fn id(&self) -> u64 {
        self.timing.frame_number
    }

    /// Additional endpoint or queued-copy work is shown separately.
    pub fn world(&self) -> Option<&GpuTimes> {
        self.gpu.iter().find(|g| g.submission == Submission::World)
    }
    pub fn gpu_ms(&self) -> Option<f64> {
        self.world().filter(|g| !g.partial)?.total_ms
    }
    pub fn work(&self) -> Work {
        let mut work = Work::default();
        for g in &self.gpu {
            for span in g.spans.iter().filter(|s| s.parent.is_none()) {
                work.add(span.work);
            }
        }
        work
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Distribution {
    pub count: usize,
    pub mean: f64,
    pub p50: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
    pub over: usize,
}
impl Distribution {
    pub fn from_samples(samples: impl Iterator<Item = f64>, budget: f64) -> Self {
        let mut data: Vec<_> = samples.filter(|n| n.is_finite() && *n >= 0.).collect();
        if data.is_empty() {
            return Self::default();
        }
        data.sort_unstable_by(f64::total_cmp);
        let count = data.len();
        let pct = |p: usize| data[(count * p).div_ceil(100) - 1];
        Self {
            count,
            mean: data.iter().sum::<f64>() / count as f64,
            p50: pct(50),
            p95: pct(95),
            p99: pct(99),
            max: data[count - 1],
            over: data.iter().filter(|&&m| m > budget).count(),
        }
    }
}
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub frames: Distribution,
    pub cpu: Distribution,
    pub gpu: Distribution,
    pub ticks: Distribution,
    pub presents: usize,
    pub duration_ms: f64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub capacity: usize,
    pub budget_ms: f64,
    pub missed_ticks: u64,
    pub late_gpu: u64,
    pub frames: VecDeque<Frame>,
    pub ticks: VecDeque<TickSample>,
}

impl History {
    pub fn new(capacity: usize, target_hz: u32) -> Self {
        Self {
            capacity: capacity.clamp(60, 7200),
            budget_ms: 1000. / f64::from(target_hz.clamp(15, 1000)),
            missed_ticks: 0,
            late_gpu: 0,
            frames: VecDeque::new(),
            ticks: VecDeque::new(),
        }
    }
    pub fn clear(&mut self) {
        self.frames.clear();
        self.ticks.clear();
        self.missed_ticks = 0;
        self.late_gpu = 0;
    }
    pub fn ingest_ticks(&mut self, queue: &TickQueue) {
        let (samples, dropped) = queue.take();
        self.missed_ticks += dropped;
        for sample in samples {
            if self.ticks.len() >= self.capacity * 2 {
                self.ticks.pop_front();
            }
            self.ticks.push_back(sample);
        }
    }

    pub fn frame(&mut self, mut timing: FrameTimings, tick: u64, track: Track, counters: Counters) {
        let Some(start_ms) = track.start() else {
            return;
        };
        if self.frames.len() >= self.capacity {
            self.frames.pop_front();
        }
        let n = timing.frame_number;
        if self.frames.back().is_some_and(|f| f.id() >= n) {
            self.clear();
        }
        // Results in the scripting API intentionally lag. The capture exposes
        // only exact-ID matches in the GPU list.
        timing.gpu_ms = None;
        timing.gpu_frame = None;
        timing.reflections.gpu_ms = None;
        timing.reflections.gpu_frame = None;
        self.frames.push_back(Frame {
            tick,
            start_ms,
            presented_ms: now_ms(),
            timing,
            counters,
            spans: track.spans,
            gpu: Vec::new(),
            endpoint_ms: None,
            endpoint_cpu_ms: None,
            endpoint_acquire_ms: None,
        });
        if let Some(first) = self.frames.front() {
            while self
                .ticks
                .get(1)
                .is_some_and(|t| t.number <= first.tick && t.start_ms < first.start_ms)
            {
                self.ticks.pop_front();
            }
        }
    }

    pub fn endpoint(&mut self, number: u64, cpu: f64, acquire: f64) {
        if let Some(last) = self.frames.back_mut().filter(|f| f.id() == number) {
            last.endpoint_ms = Some(now_ms());
            last.endpoint_cpu_ms = Some(cpu);
            last.endpoint_acquire_ms = Some(acquire);
        }
    }

    pub fn join(&mut self, completed: &[GpuTimes]) {
        for result in completed {
            let Ok(i) = self.frames.binary_search_by_key(&result.frame, Frame::id) else {
                self.late_gpu += 1;
                continue;
            };
            let samples = &mut self.frames[i].gpu;
            if !samples.iter().any(|g| g.submission == result.submission) {
                samples.push(result.clone());
            }
        }
    }
    pub fn tick(&self, n: u64) -> Option<&TickSample> {
        self.ticks
            .binary_search_by_key(&n, |t| t.number)
            .ok()
            .map(|i| &self.ticks[i])
    }
    pub fn summary(&self, last: usize) -> Summary {
        let frames = || self.frames.iter().rev().take(last);
        // The worker can be ahead of the renderer or publish late. Use the
        // same inclusive tick IDs as the offline viewer, even while paused.
        let start = frames().next_back().map_or(u64::MAX, |f| f.tick);
        let end = frames().next().map_or(0, |f| f.tick);
        let ticks = || {
            self.ticks
                .iter()
                .filter(|t| (start..=end).contains(&t.number))
        };
        let tick_budget = ticks()
            .next_back()
            .filter(|t| t.rate > 0.)
            .map_or(self.budget_ms, |t| 1000. / t.rate);
        let world = Distribution::from_samples(frames().map(|f| f.timing.frame_ms), self.budget_ms);
        let duration_ms = world.mean * world.count as f64;
        Summary {
            frames: world,
            duration_ms,
            presents: frames()
                .map(|f| 1 + usize::from(f.endpoint_ms.is_some()))
                .sum(),
            cpu: Distribution::from_samples(frames().map(|f| f.timing.cpu_ms), self.budget_ms),
            gpu: Distribution::from_samples(frames().filter_map(Frame::gpu_ms), self.budget_ms),
            ticks: Distribution::from_samples(ticks().map(|t| t.ms), tick_budget),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn summary_includes_linked_ticks_and_excludes_later_worker_results() {
        let mut h = History::new(60, 60);
        for id in [8, 10, 11] {
            h.frame(
                FrameTimings {
                    frame_number: id,
                    ..Default::default()
                },
                id,
                Track::new(true),
                Default::default(),
            );
        }
        for number in 7..=13 {
            h.ticks.push_back(TickSample {
                number,
                ms: number as f64,
                rate: 60.,
                start_ms: 0.,
                entities: 0,
                commands: 0,
                spans: vec![],
                scripts: vec![],
            });
        }
        assert_eq!(h.summary(3).ticks.count, 4);
        assert_eq!(h.summary(2).ticks.mean, 10.5);
        assert_eq!(h.summary(0).ticks.count, 0);
    }

    #[test]
    fn joins_after_a_gap_wrap_and_out_of_order_readback() {
        let mut history = History::new(60, 60);
        for n in (1..=140).step_by(2) {
            history.frame(
                FrameTimings {
                    frame_number: n,
                    frame_ms: 10.,
                    ..Default::default()
                },
                n / 2,
                Track::new(true),
                Default::default(),
            );
        }
        let gpu = |frame, submission| GpuTimes {
            frame,
            submission,
            total_ms: Some(2.),
            ..Default::default()
        };
        history.join(&[
            gpu(139, Submission::Endpoint),
            gpu(137, Submission::World),
            gpu(1, Submission::World),
            gpu(132, Submission::World),
            gpu(137, Submission::World),
        ]);
        assert_eq!(history.frames.len(), 60);
        assert_eq!(history.frames[59].gpu_ms(), None);
        assert_eq!(history.frames[58].gpu.len(), 1);
        assert_eq!(history.missed_ticks, 0);
        assert_eq!(history.late_gpu, 2);
        let stats = history.summary(30);
        assert_eq!(stats.gpu.count, 1);
        assert_eq!(stats.frames.mean, 10.);
    }
    #[test]
    fn nearest_rank_distributions_count_budget_misses() {
        let summary =
            Distribution::from_samples((1..=100).rev().map(f64::from).chain([f64::NAN, -1.]), 90.);
        assert_eq!(
            [summary.p50, summary.p95, summary.p99, summary.max],
            [50., 95., 99., 100.]
        );
        assert_eq!(summary.over, 10);
        assert_eq!(Distribution::from_samples(std::iter::empty(), 10.).count, 0);
    }
}
