use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Frame deadlines stay on their original phase rather than accumulating wake-up lateness.
pub struct FrameClock {
    cap: Option<f64>,
    interval: Option<Duration>,
    next: Instant,
    endpoint: Option<Instant>,
}
impl Default for FrameClock {
    fn default() -> Self {
        Self {
            cap: None,
            interval: None,
            next: Instant::now(),
            endpoint: None,
        }
    }
}
impl FrameClock {
    pub fn set_cap(&mut self, cap: Option<f64>, now: Instant) -> anyhow::Result<()> {
        if self.cap == cap {
            return Ok(());
        }
        let interval = match cap {
            Some(rate) => {
                anyhow::ensure!(
                    rate.is_finite() && rate > 0.0,
                    "FPS cap must be positive and finite"
                );
                let duration = Duration::try_from_secs_f64(1.0 / rate)?;
                anyhow::ensure!(
                    !duration.is_zero() && now.checked_add(duration).is_some(),
                    "FPS cap is out of range"
                );
                Some(duration)
            }
            None => None,
        };
        self.cap = cap;
        self.interval = interval;
        self.next = now;
        self.endpoint = None;
        Ok(())
    }
    pub fn ready(&self, now: Instant) -> bool {
        self.deadline().is_none_or(|t| now >= t)
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.endpoint.or_else(|| self.interval.map(|_| self.next))
    }
    /// Insert a display slot halfway through a real frame period. Under
    /// uncapped VSync the swap chain supplies that clock. Without VSync
    /// estimate the period from the previous rendered pair, so the two
    /// images are not submitted in an immediate burst.
    pub fn insert_endpoint(&mut self, start: Instant, frame_ms: f64, vsync: bool) {
        self.endpoint = match self.interval {
            Some(period) => self.next.checked_sub(period / 2).map(|t| t.max(start)),
            None if vsync => Some(start),
            None => {
                let half_ms = if frame_ms.is_finite() {
                    (frame_ms * 0.5).clamp(0.5, 24.)
                } else {
                    0.5
                };
                Some(start + Duration::from_secs_f64(half_ms * 0.001))
            }
        };
    }
    pub fn clear_endpoint(&mut self) {
        self.endpoint = None;
    }
    pub fn complete(&mut self, start: Instant) {
        self.endpoint = None;
        let Some(interval) = self.interval else {
            return;
        };
        if start < self.next {
            return;
        }
        let steps = start.duration_since(self.next).as_nanos() / interval.as_nanos() + 1;
        self.next = u32::try_from(steps)
            .ok()
            .and_then(|steps| interval.checked_mul(steps))
            .and_then(|duration| self.next.checked_add(duration))
            .or_else(|| start.checked_add(interval))
            .unwrap_or(start);
    }
}

/// Wall-clock throughput over a rolling window of completed work.
#[derive(Default)]
pub struct RateMeter {
    samples: VecDeque<Instant>,
}
impl RateMeter {
    pub fn record(&mut self, now: Instant) -> f32 {
        self.samples.push_back(now);
        while self.samples.len() > 2
            && now.duration_since(self.samples[0]) > Duration::from_millis(500)
        {
            self.samples.pop_front();
        }
        let elapsed = now.duration_since(self.samples[0]).as_secs_f32();
        if elapsed > 0.0 {
            (self.samples.len() - 1) as f32 / elapsed
        } else {
            0.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn midpoint_respects_render_limit_without_changing_its_phase() {
        let start = Instant::now();
        let mut clock = FrameClock::default();
        clock.set_cap(Some(30.), start).expect("cap");
        clock.complete(start);
        let next = clock.deadline().expect("frame time");
        clock.insert_endpoint(start, 33., true);
        assert!(!clock.ready(start + Duration::from_millis(16)));
        assert!(clock.ready(start + Duration::from_millis(17)));
        clock.clear_endpoint();
        assert_eq!(clock.deadline(), Some(next));
        clock.set_cap(None, start).expect("unlimited");
        clock.insert_endpoint(start, 20., false);
        assert_eq!(clock.deadline(), Some(start + Duration::from_millis(10)));
        clock.clear_endpoint();
        assert!(clock.ready(start));
    }

    #[test]
    fn lateness_does_not_accumulate_and_missed_frames_do_not_burst() {
        let start = Instant::now();
        let mut clock = FrameClock::default();
        clock.set_cap(Some(60.0), start).expect("cap");
        let period = Duration::from_secs_f64(1.0 / 60.0);
        for n in 0..120 {
            let late = start + period * n + Duration::from_micros(800);
            assert!(clock.ready(late));
            clock.complete(late);
            assert_eq!(clock.deadline(), Some(start + period * (n + 1)));
        }
        clock.complete(start + period * 130 + Duration::from_micros(200));
        assert_eq!(clock.deadline(), Some(start + period * 131));
        assert!(!clock.ready(start + period * 131 - Duration::from_nanos(1)));
        clock.set_cap(None, start).expect("uncap");
        assert!(clock.ready(start));
        assert!(clock.deadline().is_none());
        assert!(clock.set_cap(Some(f64::NAN), start).is_err());
        assert!(clock.set_cap(Some(0.0), start).is_err());
    }
    #[test]
    fn fps_counts_elapsed_time_without_reciprocal_bias() {
        let start = Instant::now();
        let mut meter = RateMeter::default();
        meter.record(start);
        for n in 1..=20 {
            meter.record(start + Duration::from_millis(n * 20 - 5));
        }
        assert!((meter.record(start + Duration::from_millis(400)) - 52.5).abs() < 0.01);
    }
}
