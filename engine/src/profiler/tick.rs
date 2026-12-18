//! Keep a short, bounded hand-off queue between simulation and presentation.
//! Detailed per-mod samples never ride on the per-tick JS performance message.
use super::{Span, Track, now_ms};
use crate::runtime::TickTimings;
use serde::Serialize;
use std::collections::{BTreeMap, VecDeque};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use whatever_script_vm::HostRequest;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CallStats {
    pub count: u32,
    pub ms: f64,
    pub max_ms: f64,
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptSample {
    pub id: String,
    pub start_ms: f64,
    pub ms: f64,
    pub calls: BTreeMap<String, CallStats>,
    pub scopes: Vec<Span>,
    pub memory: Option<serde_json::Value>,
    /// Recent worker intervals relative to each submitted score, without any arguments.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orchestra: Vec<serde_json::Value>,
    #[serde(skip)]
    stack: Vec<usize>,
    #[serde(skip)]
    skipped: u32,
}

impl ScriptSample {
    pub fn new(id: &str) -> Self {
        Self {
            id: id.into(),
            start_ms: now_ms(),
            ..Default::default()
        }
    }

    /// Retain the operation kind only. Never copy IPC bodies or user values.
    pub fn operation(request: &HostRequest) -> &str {
        match request {
            HostRequest::Json(value) => {
                let op = value["op"].as_str().unwrap_or("query");
                if op == "command" {
                    value["message"]["type"].as_str().unwrap_or(op)
                } else {
                    op
                }
            }
            HostRequest::Sync(_) => "sync",
            HostRequest::Columns(_) => "columns",
            HostRequest::Commit(..) => "commit",
            HostRequest::ReadPose { .. } => "read pose",
            HostRequest::Pose { .. } => "write pose",
            HostRequest::Scalar { .. } => "write scalar",
            HostRequest::MoveMany(_) => "move many",
            HostRequest::GraphicsWrite(..) => "graphics write",
        }
    }

    pub fn call<T>(&mut self, request: HostRequest, f: impl FnOnce(HostRequest) -> T) -> T {
        let op = Self::operation(&request);
        let key = if op.len() > 96 || (self.calls.len() >= 64 && !self.calls.contains_key(op)) {
            "other"
        } else {
            op
        };
        // Don't allocate a new String for every pose/column update.
        if !self.calls.contains_key(key) {
            self.calls.insert(key.into(), Default::default());
        }
        let entry = self.calls.get_mut(key);
        let then = now_ms();
        let reply = f(request);
        if let Some(entry) = entry {
            let ms = now_ms() - then;
            entry.count += 1;
            entry.ms += ms;
            entry.max_ms = entry.max_ms.max(ms);
        }
        reply
    }

    pub fn scope(&mut self, name: Option<&str>) {
        if let Some(name) = name {
            if self.scopes.len() >= 128 || self.stack.len() >= 12 {
                self.skipped = self.skipped.saturating_add(1);
                return;
            }
            self.scopes.push(Span {
                name: name.chars().filter(|c| !c.is_control()).take(96).collect(),
                start_ms: now_ms(),
                ms: 0.,
                depth: self.stack.len() as u8,
            });
            self.stack.push(self.scopes.len() - 1);
        } else if self.skipped > 0 {
            self.skipped -= 1;
        } else if let Some(i) = self.stack.pop() {
            self.scopes[i].ms = now_ms() - self.scopes[i].start_ms;
        }
    }

    pub fn finish(&mut self) {
        self.skipped = 0;
        while !self.stack.is_empty() {
            self.scope(None);
        }
        self.ms = now_ms() - self.start_ms;
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TickSample {
    pub number: u64,
    pub rate: f64,
    pub start_ms: f64,
    pub ms: f64,
    pub entities: usize,
    pub commands: usize,
    pub spans: Vec<Span>,
    pub scripts: Vec<ScriptSample>,
}

#[derive(Default)]
pub struct TickQueue {
    snapshot: AtomicBool,
    active: AtomicBool,
    dropped: AtomicU64,
    pending: Mutex<VecDeque<TickSample>>,
}

impl TickQueue {
    pub fn request_heap(&self) {
        self.snapshot.store(true, Ordering::Relaxed);
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn snapshot_due(&self) -> bool {
        self.snapshot.swap(false, Ordering::Relaxed)
    }
    pub fn enable(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
    }
    pub fn active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }
    pub(crate) fn push(&self, t: &TickTimings, track: Track, scripts: Vec<ScriptSample>) {
        let Some(start_ms) = track.start() else {
            return;
        };
        let sample = TickSample {
            number: t.tick_number,
            rate: t.tick_rate,
            start_ms,
            ms: now_ms() - start_ms,
            entities: t.entities,
            commands: t.commands,
            spans: track.spans,
            scripts,
        };
        if let Ok(mut q) = self.pending.try_lock() {
            if q.len() >= 256 {
                q.pop_front();
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
            q.push_back(sample);
        } else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }
    pub fn take(&self) -> (VecDeque<TickSample>, u64) {
        let samples = self
            .pending
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default();
        (samples, self.dropped.swap(0, Ordering::Relaxed))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_calls_are_aggregated_and_scopes_cannot_overflow() {
        let mut sample = ScriptSample::new("clock");
        for i in 0..400 {
            sample.scope(Some("a"));
            sample.call(
                HostRequest::Json(serde_json::json!({"op":"entity_list","data":i})),
                |_| (),
            );
        }
        sample.finish();
        assert_eq!(sample.scopes.len(), 12);
        assert!(sample.scopes.iter().all(|s| s.ms >= 0.));
        assert_eq!(sample.calls.len(), 1);
        assert_eq!(sample.calls["entity_list"].count, 400);
    }
    #[test]
    fn overload_discards_old_ticks_and_counts_loss() {
        let bridge = TickQueue::default();
        for n in 1..=310 {
            bridge.push(
                &TickTimings {
                    tick_number: n,
                    ..Default::default()
                },
                Track::new(true),
                Vec::new(),
            );
        }
        let (samples, dropped) = bridge.take();
        assert_eq!(samples.len(), 256);
        assert_eq!(dropped, 54);
        assert_eq!(samples[0].number, 55);
        assert!(bridge.take().0.is_empty());
    }
}
