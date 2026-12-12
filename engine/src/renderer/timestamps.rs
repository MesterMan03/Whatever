//! Non-blocking scene pass timing. Readbacks can finish several frames later.
use std::sync::mpsc;

pub(super) struct Timestamps {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    free: Vec<wgpu::Buffer>,
    tx: mpsc::Sender<(u64, wgpu::Buffer, bool)>,
    rx: mpsc::Receiver<(u64, wgpu::Buffer, bool)>,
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
                size: 16,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("scene pass"),
                ty: wgpu::QueryType::Timestamp,
                count: 2,
            }),
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            free: (0..6)
                .map(|_| buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST))
                .collect(),
            tx,
            rx,
        })
    }

    pub fn writes(&self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        (!self.free.is_empty()).then_some(wgpu::RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(0),
            end_of_pass_write_index: Some(1),
        })
    }

    pub fn resolve(&mut self, encoder: &mut wgpu::CommandEncoder) -> Option<wgpu::Buffer> {
        let buffer = self.free.pop()?;
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &buffer, 0, 16);
        Some(buffer)
    }

    pub fn collect(
        &mut self,
        buffer: Option<wgpu::Buffer>,
        frame: u64,
        queue: &wgpu::Queue,
        samples: &mut Vec<(u64, f64)>,
    ) {
        if let Some(buffer) = buffer {
            let tx = self.tx.clone();
            buffer
                .clone()
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let _ = tx.send((frame, buffer, result.is_ok()));
                });
        }
        // Queue submission drives callbacks. Never block waiting for the GPU.
        samples.clear();
        for (number, buffer, ok) in self.rx.try_iter() {
            if ok {
                {
                    let bytes = buffer.slice(..).get_mapped_range();
                    let [start, end] = bytemuck::pod_read_unaligned::<[u64; 2]>(&bytes);
                    if end > start {
                        samples.push((
                            number,
                            (end - start) as f64 * queue.get_timestamp_period() as f64 / 1e6,
                        ));
                    }
                }
                buffer.unmap();
            }
            self.free.push(buffer);
        }
    }
}
