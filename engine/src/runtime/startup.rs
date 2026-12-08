use std::sync::{Arc, Mutex};

/// Latest startup milestone. The renderer never waits for the loader to finish a stage.
#[derive(Clone, Default)]
pub struct StartupProgress(Arc<Mutex<String>>);
impl StartupProgress {
    pub fn set(&self, label: impl Into<String>) {
        if let Ok(mut stage) = self.0.lock() {
            *stage = label.into();
        }
    }
    pub fn label(&self) -> String {
        self.0.lock().map(|stage| stage.clone()).unwrap_or_default()
    }
}
