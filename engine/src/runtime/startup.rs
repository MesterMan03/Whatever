use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A phase can be timed without having a meaningful percentage. Counts
/// describe only this phase, never a guess at total startup time.
#[derive(Clone, Debug, Default)]
pub struct StartupView {
    pub label: String,
    pub detail: String,
    pub item: Option<(usize, usize)>,
    pub elapsed: Duration,
}

struct Milestone {
    view: StartupView,
    started: Instant,
}
impl Default for Milestone {
    fn default() -> Self {
        Self {
            view: StartupView::default(),
            started: Instant::now(),
        }
    }
}

/// Keep only the latest operation. Never accumulate a queue of filenames
/// while the window is suspended or the compiler outpaces the display.
#[derive(Clone, Default)]
pub struct StartupProgress(Arc<Mutex<Milestone>>);
impl StartupProgress {
    pub fn set(&self, label: impl Into<String>) {
        self.task(label, "", None);
    }
    pub fn task(
        &self,
        label: impl Into<String>,
        detail: impl Into<String>,
        item: Option<(usize, usize)>,
    ) {
        let view = StartupView {
            label: label.into(),
            detail: detail.into(),
            item: item.filter(|(i, n)| *i > 0 && *i <= *n),
            elapsed: Duration::ZERO,
        };
        if let Ok(mut stage) = self.0.lock()
            && (stage.view.label != view.label
                || stage.view.detail != view.detail
                || stage.view.item != view.item)
        {
            tracing::debug!(target:"startup", step=%view.label, task=%view.detail, item=?view.item,
                    previous_ms=stage.started.elapsed().as_millis(), "startup operation");
            stage.started = Instant::now();
            stage.view = view;
        }
    }
    pub fn snapshot(&self) -> StartupView {
        self.0
            .lock()
            .map(|stage| {
                let mut view = stage.view.clone();
                view.elapsed = stage.started.elapsed();
                view
            })
            .unwrap_or_default()
    }
    pub fn label(&self) -> String {
        self.snapshot().label
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_only_current_work_and_real_counts() {
        let visible = StartupProgress::default();
        let worker = visible.clone();
        worker.task("Reading scripts", "main.ts", Some((2, 6)));
        let v = visible.snapshot();
        assert_eq!((v.detail.as_str(), v.item), ("main.ts", Some((2, 6))));
        worker.task("Linking", "core", Some((1, 0)));
        assert!(visible.snapshot().item.is_none());
        worker.set("Ready");
        assert_eq!(visible.label(), "Ready");
        assert!(visible.snapshot().detail.is_empty());
    }
}
