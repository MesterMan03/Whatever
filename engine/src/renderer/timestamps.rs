//! Opt-in GPU pass timing. Readbacks can finish several frames later.
//! The query layout travels with the buffer, even across a settings change.
use std::sync::mpsc;

const CAPACITY: u32 = 6;
const BYTES: u64 = CAPACITY as u64 * 8;

#[derive(Clone, Copy, Debug, Default)]
pub struct GpuTimes {
    pub frame: u64,
    pub scene_ms: f64,
    pub camera_ms: f64,
    pub reconstruction_ms: f64,
    pub reflection_ms: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Passes {
    pub post: bool,
    pub reconstruction: bool,
    pub reflections: bool,
}
impl Passes {
    pub fn last(self) -> u32 {
        1 + self.post as u32 + self.reconstruction as u32
    }
    fn decode(
        self,
        frame: u64,
        ticks: [u64; CAPACITY as usize],
        ns_per_tick: f32,
    ) -> Option<GpuTimes> {
        let last = self.last() as usize;
        if ticks[0] >= ticks[last] || !ticks[..=last].is_sorted() {
            return None;
        }
        let ms = |i: usize| (ticks[i] - ticks[i - 1]) as f64 * f64::from(ns_per_tick) / 1e6;
        Some(GpuTimes {
            frame,
            scene_ms: ms(1),
            camera_ms: if self.post { ms(2) } else { 0. },
            reconstruction_ms: if self.reconstruction { ms(last) } else { 0. },
            reflection_ms: (self.reflections && ticks[last + 2] >= ticks[last + 1])
                .then(|| ms(last + 2)),
        })
    }
}

type Readback = (u64, Passes, wgpu::Buffer, bool);
pub(super) struct Timestamps {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    free: Vec<wgpu::Buffer>,
    tx: mpsc::Sender<Readback>,
    rx: mpsc::Receiver<Readback>,
    pub completed: Vec<GpuTimes>,
}

impl Timestamps {
    pub fn new(device: &wgpu::Device) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("scene timestamps"),
                size: BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("scene, camera, reconstruction and planar reflections"),
                ty: wgpu::QueryType::Timestamp,
                count: CAPACITY,
            }),
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            free: (0..6)
                .map(|_| buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST))
                .collect(),
            tx,
            rx,
            completed: Vec::new(),
        })
    }

    pub fn writes(&self, end: u32) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        (!self.free.is_empty()).then_some(wgpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: (end == 1).then_some(0),
            end_of_pass_write_index: Some(end),
        })
    }

    /// Two extra queries bracket all reflection updates in a frame. The
    /// primary pass keeps its independent start and end timestamps.
    pub fn reflections(
        &self,
        passes: Passes,
        first: bool,
        last: bool,
    ) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        if self.free.is_empty() || !(first || last) {
            return None;
        }
        Some(wgpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: first.then_some(passes.last() + 1),
            end_of_pass_write_index: last.then_some(passes.last() + 2),
        })
    }

    pub fn resolve(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        passes: Passes,
    ) -> Option<wgpu::Buffer> {
        let buffer = self.free.pop()?;
        let count = passes.last() + 1 + 2 * passes.reflections as u32;
        encoder.resolve_query_set(&self.queries, 0..count, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &buffer, 0, u64::from(count) * 8);
        Some(buffer)
    }

    pub fn collect(
        &mut self,
        buffer: Option<wgpu::Buffer>,
        frame: u64,
        passes: Passes,
        queue: &wgpu::Queue,
        samples: &mut Vec<(u64, f64)>,
    ) {
        if let Some(buffer) = buffer {
            let tx = self.tx.clone();
            buffer
                .clone()
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = tx.send((frame, passes, buffer, result.is_ok()));
                });
        }
        // Submission advances callbacks. Never block waiting for the GPU.
        samples.clear();
        self.completed.clear();
        for (number, groups, buffer, ok) in self.rx.try_iter() {
            if ok {
                {
                    let bytes = buffer.slice(..).get_mapped_range();
                    if let Some(s) = groups.decode(
                        number,
                        bytemuck::pod_read_unaligned(&bytes),
                        queue.get_timestamp_period(),
                    ) {
                        samples.push((
                            number,
                            s.scene_ms
                                + s.camera_ms
                                + s.reconstruction_ms
                                + s.reflection_ms.unwrap_or_default(),
                        ));
                        self.completed.push(s);
                    }
                }
                buffer.unmap();
            }
            self.free.push(buffer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries_follow_the_submitted_frame() {
        for (post, reconstruction, expected) in [
            (false, false, [1., 0., 0.]),
            (true, false, [1., 2., 0.]),
            (false, true, [1., 0., 2.]),
            (true, true, [1., 2., 4.]),
        ] {
            let passes = Passes {
                post,
                reconstruction,
                reflections: false,
            };
            let t = passes
                .decode(23, [500, 1500, 3500, 7500, 0, 0], 1000.)
                .expect("monotonic hardware clock");
            assert_eq!(t.frame, 23);
            assert_eq!([t.scene_ms, t.camera_ms, t.reconstruction_ms], expected);
            assert!(passes.decode(23, [200, 100, 300, 400, 0, 0], 1.).is_none());
            assert!(t.reflection_ms.is_none());
            let mut ticks = [500, 1500, 3500, 7500, 0, 0];
            let i = passes.last() as usize;
            ticks[i + 1] = 160;
            ticks[i + 2] = 410;
            let glass = Passes {
                reflections: true,
                ..passes
            }
            .decode(24, ticks, 1000.)
            .expect("completed");
            assert_eq!(glass.reflection_ms, Some(0.25));
            assert_eq!(
                [glass.scene_ms, glass.camera_ms, glass.reconstruction_ms],
                expected
            );
        }
    }
}
