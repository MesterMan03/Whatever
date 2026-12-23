//! One persistent stereo source per audible speaker. Never block the device
//! callback on the simulation worker. Refill in small blocks, including silence.
use rodio::{Sink, Source};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

pub(crate) fn pcm_samples(pcm: &[u8]) -> impl Iterator<Item = f32> {
    pcm.as_chunks::<2>()
        .0
        .iter()
        .map(|&bytes| i16::from_le_bytes(bytes) as f32 / 32768.)
}

#[derive(Default)]
struct Queue {
    pcm: VecDeque<f32>,
    gains: [f32; 2],
    muffled: bool,
}
impl Queue {
    fn push(&mut self, pcm: &[u8], rate: usize) {
        if self.pcm.is_empty() {
            self.pcm.resize(rate * 60 / 1000, 0.);
        }
        self.pcm.extend(pcm_samples(pcm));
        // Catch up after a stall without replaying old conversations.
        let skip = self.pcm.len().saturating_sub(rate / 4);
        self.pcm.drain(..skip);
    }
}
struct Stream {
    queue: Arc<Mutex<Queue>>,
    rate: u32,
    low: f32,
    block: [f32; 128],
    next: usize,
}
impl Iterator for Stream {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.next == self.block.len() {
            self.next = 0;
            self.block.fill(0.);
            if let Ok(mut q) = self.queue.try_lock() {
                let alpha = if q.muffled {
                    1. - (-6000. / self.rate as f32).exp()
                } else {
                    1.
                };
                for pair in self.block.as_chunks_mut::<2>().0 {
                    self.low += alpha * (q.pcm.pop_front().unwrap_or_default() - self.low);
                    pair[0] = self.low * q.gains[0];
                    pair[1] = self.low * q.gains[1];
                }
            }
        }
        self.next += 1;
        Some(self.block[self.next - 1])
    }
}
impl Source for Stream {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub(crate) struct Speaker {
    _sink: Sink,
    queue: Arc<Mutex<Queue>>,
    rate: u32,
}
impl Speaker {
    pub fn new(sink: Sink, rate: u32) -> Self {
        let queue = Arc::new(Mutex::new(Queue::default()));
        sink.append(Stream {
            queue: queue.clone(),
            rate,
            low: 0.,
            block: [0.; 128],
            next: 128,
        });
        Self {
            _sink: sink,
            queue,
            rate,
        }
    }
    pub fn mix(&self, gains: [f32; 2], muffled: bool, pcm: &[u8]) {
        if let Ok(mut q) = self.queue.lock() {
            q.gains = gains;
            q.muffled = muffled;
            if !pcm.is_empty() {
                q.push(pcm, self.rate as usize);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_is_stereo_and_tracks_live_pan() {
        let q = Arc::new(Mutex::new(Queue {
            gains: [0., 1.],
            ..Default::default()
        }));
        let mut stream = Stream {
            queue: q.clone(),
            rate: 16000,
            low: 0.,
            block: [0.; 128],
            next: 128,
        };
        q.lock().expect("queue").push(&[0, 64].repeat(128), 16000);
        assert!(stream.by_ref().take(1920).all(|v| v == 0.));
        assert_eq!(
            stream.by_ref().take(128).collect::<Vec<_>>(),
            [0., 0.5].repeat(64)
        );
        let mut queue = q.lock().expect("queue");
        queue.gains = [1., 0.];
        drop(queue);
        assert_eq!(stream.next(), Some(0.5));
        assert_eq!(stream.next(), Some(0.));
    }
    #[test]
    fn delay_and_backlog_are_bounded() {
        let mut q = Queue::default();
        q.push(&[0, 64], 16000);
        assert_eq!(q.pcm.len(), 961);
        assert_eq!(q.pcm.back(), Some(&0.5));
        q.push(&[0; 16000], 16000);
        assert_eq!(q.pcm.len(), 4000);
    }
}
