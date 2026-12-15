use std::sync::{Arc, Mutex};
use web_time::{Duration, Instant};

pub struct Watchdog {
    state: Arc<Mutex<Progress>>,
}

#[derive(Clone, Default)]
struct Progress {
    start: Option<Instant>,
    tick: u64,
    phase: &'static str,
    owner: String,
}

impl Watchdog {
    pub fn new(warn_after: Duration) -> Self {
        let state = Arc::new(Mutex::new(Progress::default()));
        #[cfg(target_arch = "wasm32")]
        let _ = warn_after;
        #[cfg(not(target_arch = "wasm32"))]
        let weak = Arc::downgrade(&state);

        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let mut last_probe = Instant::now();
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let Some(arc) = weak.upgrade() else { return };
                let now = Instant::now();
                let probe_gap_ms = now.duration_since(last_probe).as_millis();
                last_probe = now;
                let (progress, elapsed) = {
                    let Ok(guard) = arc.lock() else { return };
                    let Some(start) = guard.start else { continue };
                    let elapsed = now.saturating_duration_since(start);
                    if elapsed < warn_after {
                        continue;
                    }
                    (guard.clone(), elapsed)
                };
                // Logging can block on disk or another subscriber. Never hold
                // the simulation's progress lock while writing the report.
                // A long gap between probes suggests process-wide suspension.
                let Progress {
                    tick, phase, owner, ..
                } = progress;
                if elapsed >= warn_after * 2 {
                    tracing::error!(
                        tick,
                        phase,
                        owner,
                        probe_gap_ms,
                        elapsed_ms = elapsed.as_millis(),
                        "tick has been running for {elapsed:?}"
                    );
                } else {
                    tracing::warn!(
                        tick,
                        phase,
                        owner,
                        probe_gap_ms,
                        elapsed_ms = elapsed.as_millis(),
                        "tick is taking {elapsed:?}"
                    );
                }
            }
        });

        Watchdog { state }
    }

    pub fn start_tick(&self) {
        if let Ok(mut g) = self.state.lock() {
            g.tick = g.tick.wrapping_add(1);
            g.phase = "commands";
            g.owner.clear();
            g.start = Some(Instant::now());
        }
    }

    pub(crate) fn phase(&self, phase: &'static str, owner: &str) {
        if let Ok(mut g) = self.state.lock() {
            g.phase = phase;
            g.owner.clear();
            g.owner.push_str(owner);
        }
    }

    pub fn end_tick(&self) {
        if let Ok(mut g) = self.state.lock() {
            g.start = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phases_belong_only_to_their_own_tick() -> anyhow::Result<()> {
        let monitor = Watchdog::new(Duration::from_secs(2));
        let snapshot = || {
            monitor
                .state
                .lock()
                .map(|g| g.clone())
                .map_err(|_| anyhow::anyhow!("watchdog lock poisoned"))
        };
        monitor.start_tick();
        let start = snapshot()?.start;
        monitor.phase("script", "example");
        let active = snapshot()?;
        assert_eq!(active.start, start);
        assert_eq!(active.owner, "example");
        monitor.end_tick();
        assert!(snapshot()?.start.is_none());
        monitor.start_tick();
        let next = snapshot()?;
        assert_eq!(next.tick, 2);
        assert!(next.owner.is_empty());
        assert_eq!(next.phase, "commands");
        monitor.end_tick();
        Ok(())
    }
}
