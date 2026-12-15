//! QUIC sockets are unavailable to a browser page.
#[path = "settings.rs"]
mod settings;
use crate::{runtime::RuntimeMode, script::ipc::EngineMessage};
use serde_json::Value;
pub use settings::NetworkSettings;

pub type NetworkRequest = Value;
pub struct NetworkRegistry;
impl NetworkRegistry {
    pub fn new(_: NetworkSettings) -> Self {
        Self
    }
    pub fn dispatch(
        &mut self,
        _: &str,
        _: RuntimeMode,
        _: NetworkRequest,
        _: &str,
    ) -> Option<anyhow::Result<Value>> {
        Some(Err(anyhow::anyhow!(
            "Native multiplayer is unavailable in web builds"
        )))
    }
    pub fn poll(&mut self) -> Vec<(String, EngineMessage)> {
        Vec::new()
    }
    pub fn remove_mod(&mut self, _: &str) {}
    pub fn shutdown(&mut self) {}
}
