//! Reuse the glass draw for visibility tests. The result is a few frames
//! old by design. No waiting, depth copies or extra geometry passes.
use std::{collections::HashMap, sync::mpsc};
use web_time::Instant;

const CAP: u32 = 64;
const BYTES: u64 = CAP as u64 * 8;

struct Sample {
    at: Instant,
    requests: Vec<(u32, u32)>,
    buffer: wgpu::Buffer,
    ok: bool,
}

struct Probe {
    started: Instant,
    seen: Instant,
    tested: Instant,
    answer: Option<(Instant, bool)>,
}

pub(super) struct Tests {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    free: Vec<wgpu::Buffer>,
    tx: mpsc::Sender<Sample>,
    rx: mpsc::Receiver<Sample>,
    requests: Vec<(u32, u32)>,
    used: u32,
    probes: HashMap<u32, Probe>,
}

impl Tests {
    pub fn new(device: &wgpu::Device) -> Self {
        let (tx, rx) = mpsc::channel();
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("glass visibility"),
                size: BYTES,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            set: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("visible glass"),
                ty: wgpu::QueryType::Occlusion,
                count: CAP,
            }),
            resolve: buffer(wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC),
            free: (0..3)
                .map(|_| buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST))
                .collect(),
            tx,
            rx,
            requests: Vec::new(),
            used: 0,
            probes: HashMap::new(),
        }
    }

    pub fn begin(&mut self, now: Instant) {
        self.requests.clear();
        self.used = 0;
        self.probes
            .retain(|_, p| now.duration_since(p.seen).as_secs_f32() < 0.45);
        for Sample {
            at,
            requests,
            buffer,
            ok,
        } in self.rx.try_iter()
        {
            if ok {
                {
                    let bytes = buffer.slice(..).get_mapped_range();
                    let (mut counts, _) = bytes.as_chunks::<8>();
                    for (id, n) in requests {
                        // Advance by the full request even if its first primitive is visible.
                        let (samples, rest) = counts.split_at(n as usize);
                        counts = rest;
                        let visible = samples.iter().any(|&v| u64::from_ne_bytes(v) > 0);
                        if let Some(probe) = self.probes.get_mut(&id)
                            && probe.answer.is_none_or(|(t, _)| t <= at)
                        {
                            probe.answer = Some((at, visible));
                        }
                    }
                }
                buffer.unmap();
            }
            self.free.push(buffer);
        }
    }

    /// Probe periodically while visible and more often behind a possible
    /// occluder. If readback falls behind, fall back to geometric visibility.
    pub fn test(&mut self, id: u32, primitives: usize, now: Instant) -> (Option<u32>, bool) {
        if primitives == 0 || primitives > CAP as usize {
            return (None, true);
        }
        let n = primitives as u32;
        let prior = self.probes.get(&id);
        let interval = if prior.and_then(|p| p.answer).is_some_and(|(_, v)| v) {
            0.095
        } else {
            0.036
        };
        let due = prior.is_none_or(|p| now.duration_since(p.tested).as_secs_f32() >= interval);
        let mut query = None;
        if due && self.used + n <= CAP && !self.free.is_empty() {
            query = Some(self.used);
            self.requests.push((id, n));
            self.used += n;
            let probe = self.probes.entry(id).or_insert(Probe {
                started: now,
                seen: now,
                tested: now,
                answer: None,
            });
            probe.tested = now;
        }
        let Some(p) = self.probes.get_mut(&id) else {
            return (query, true);
        };
        p.seen = now;
        let allowed = match p.answer {
            Some((time, ok)) => ok || now.duration_since(time).as_secs_f32() > 0.35,
            None => now.duration_since(p.started).as_secs_f32() > 0.12,
        };
        (query, allowed)
    }
    pub fn active(&self) -> Option<&wgpu::QuerySet> {
        (self.used > 0).then_some(&self.set)
    }
    pub fn resolve(&mut self, encoder: &mut wgpu::CommandEncoder) -> Option<wgpu::Buffer> {
        if self.used == 0 {
            return None;
        }
        let buffer = self.free.pop()?;
        encoder.resolve_query_set(&self.set, 0..self.used, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &buffer, 0, self.used as u64 * 8);
        Some(buffer)
    }
    pub fn submit(&mut self, buffer: wgpu::Buffer, at: Instant) {
        let tx = self.tx.clone();
        let requests = std::mem::take(&mut self.requests);
        self.used = 0;
        buffer
            .clone()
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(Sample {
                    buffer,
                    at,
                    requests,
                    ok: r.is_ok(),
                });
            });
    }
}
