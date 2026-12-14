//! Opt-in GPU pass timing. Readbacks can finish several frames later.
//! The query layout travels with the buffer, even across a settings change.
use std::sync::mpsc;

const CAPACITY: u32 = 4;
const BYTES: u64 = CAPACITY as u64 * 8;

#[derive(Clone, Copy, Debug, Default)]
pub struct GpuTimes {
    pub frame: u64,
    pub scene_ms: f64,
    pub camera_ms: f64,
    pub reconstruction_ms: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Passes {
    pub post: bool,
    pub reconstruction: bool,
}
impl Passes {
    pub fn last(self) -> u32 {
        1 + self.post as u32 + self.reconstruction as u32
    }
    fn decode(self, frame: u64, ticks: [u64; 4], ns_per_tick: f32) -> Option<GpuTimes> {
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
                label: Some("scene, camera and reconstruction"),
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

    pub fn resolve(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        passes: Passes,
    ) -> Option<wgpu::Buffer> {
        let buffer = self.free.pop()?;
        let count = passes.last() + 1;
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
                        samples.push((number, s.scene_ms + s.camera_ms + s.reconstruction_ms));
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
            };
            let t = passes
                .decode(23, [500, 1500, 3500, 7500], 1000.)
                .expect("monotonic hardware clock");
            assert_eq!(t.frame, 23);
            assert_eq!([t.scene_ms, t.camera_ms, t.reconstruction_ms], expected);
            assert!(passes.decode(23, [200, 100, 300, 400], 1.).is_none());
        }
    }
}
