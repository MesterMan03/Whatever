//! Durations are expressed on the same monotonic clock in the render and
//! simulation threads. GPU times have their own origin per submission.
use serde::Serialize;
use std::sync::OnceLock;
use web_time::Instant;

pub fn now_ms() -> f64 {
    static ZERO: OnceLock<Instant> = OnceLock::new();
    ZERO.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub name: String,
    pub start_ms: f64,
    pub ms: f64,
    pub depth: u8,
}

#[derive(Debug, Default)]
pub struct Track {
    start: Option<f64>,
    last: f64,
    pub spans: Vec<Span>,
}
impl Track {
    pub fn new(active: bool) -> Self {
        if !active {
            return Self::default();
        }
        let start = now_ms();
        Self {
            start: Some(start),
            last: start,
            spans: Vec::with_capacity(16),
        }
    }
    pub fn start(&self) -> Option<f64> {
        self.start
    }
    pub fn mark(&mut self, label: &'static str) {
        if self.start.is_some() {
            let at = now_ms();
            self.spans.push(Span {
                name: label.into(),
                start_ms: self.last,
                ms: at - self.last,
                depth: 0,
            });
            self.last = at;
        }
    }
    pub fn append(&mut self, steps: &mut Vec<Span>) {
        if self.start.is_some() {
            if let Some(step) = steps.last() {
                self.last = step.start_ms + step.ms;
            }
            self.spans.append(steps);
        }
    }
}
