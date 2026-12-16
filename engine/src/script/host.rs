//! Engine-local message routing and persistent VM instances. No processes or pipes.
use super::{ipc::EngineMessage, runtime::ScriptPackage};
use crate::debug::DebugLogger;
use std::collections::{HashMap, HashSet, VecDeque};
use whatever_script_vm::SimulationRuntime;

pub struct PendingReply {
    pub recipient: String,
    pub sender_mod_id: String,
    pub original_request_id: String,
}
pub struct LoadedScript {
    pub package: std::sync::Arc<ScriptPackage>,
    pub entry: String,
    pub mode: crate::runtime::RuntimeMode,
    pub booted: bool,
}
pub struct ScriptHost {
    pub runtime: Option<SimulationRuntime>,
    pub scripts: HashMap<String, LoadedScript>,
    messages: HashMap<String, VecDeque<EngineMessage>>,
    pending_replies: HashMap<String, PendingReply>,
    dead: HashSet<String>,
}
impl ScriptHost {
    pub fn new() -> anyhow::Result<Self> {
        #[cfg(target_arch = "wasm32")]
        let selected = Some(crate::project::ScriptVm::Wasm);
        #[cfg(not(target_arch = "wasm32"))]
        let selected = crate::project::installed_script_vm()?;
        let runtime = SimulationRuntime::for_player(selected.map(crate::project::ScriptVm::id))?;
        if runtime.uses_jsc() {
            tracing::warn!(
                "JavaScriptCore enabled for trusted mods. Native execution has no hard Wasm memory or fuel limits."
            );
        }
        Ok(Self {
            runtime: Some(runtime),
            scripts: HashMap::new(),
            messages: HashMap::new(),
            pending_replies: HashMap::new(),
            dead: HashSet::new(),
        })
    }
    pub fn register(
        &mut self,
        id: &str,
        package: ScriptPackage,
        entry: &str,
        mode: crate::runtime::RuntimeMode,
    ) -> anyhow::Result<()> {
        let entry = entry.trim_start_matches("./");
        anyhow::ensure!(
            package.modules.contains_key(entry),
            "script entry '{entry}' is missing or outside the mod's source mount"
        );
        self.scripts.insert(
            id.into(),
            LoadedScript {
                package: std::sync::Arc::new(package),
                entry: entry.into(),
                mode,
                booted: false,
            },
        );
        Ok(())
    }
    pub fn send(&mut self, id: &str, message: &EngineMessage, _debug: &mut DebugLogger) -> bool {
        if !self.contains_mod(id) {
            return false;
        }
        let queue = self.messages.entry(id.into()).or_default();
        if queue.len() >= 4096 {
            self.terminate(id);
            return false;
        }
        queue.push_back(message.clone());
        true
    }
    pub fn take_messages(&mut self, id: &str) -> Vec<EngineMessage> {
        self.messages
            .remove(id)
            .unwrap_or_default()
            .into_iter()
            .collect()
    }
    pub fn contains_mod(&self, id: &str) -> bool {
        self.scripts.contains_key(id) && !self.dead.contains(id)
    }
    pub fn is_ready(&self, id: &str) -> bool {
        self.contains_mod(id) && self.scripts.get(id).is_some_and(|script| script.booted)
    }
    pub fn terminate(&mut self, id: &str) {
        self.pending_replies
            .retain(|_, reply| reply.sender_mod_id != id && reply.recipient != id);
        self.dead.insert(id.into());
        self.messages.remove(id);
    }
    pub fn reap_exited(&mut self) -> Vec<String> {
        let ids = self.dead.drain().collect::<Vec<_>>();
        for id in &ids {
            self.scripts.remove(id);
            if let Some(runtime) = &mut self.runtime {
                runtime.reset(id);
            }
        }
        ids
    }
    pub fn add_pending_reply(&mut self, sender: &str, request: &str, reply: PendingReply) {
        self.pending_replies
            .insert(format!("{sender}-{request}"), reply);
    }
    pub fn cancel_pending_reply(&mut self, sender: &str, request: &str) {
        self.pending_replies.remove(&format!("{sender}-{request}"));
    }
    pub fn take_pending_reply(&mut self, key: &str, recipient: &str) -> Option<PendingReply> {
        if self.pending_replies.get(key)?.recipient != recipient {
            return None;
        }
        self.pending_replies.remove(key)
    }
    pub fn shutdown_all(&mut self, _code: i32, _debug: &mut DebugLogger) {
        self.pending_replies.clear();
        self.scripts.clear();
        self.messages.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replies_are_consumed_once_and_expire_with_either_endpoint() {
        let mut host = ScriptHost {
            runtime: None,
            scripts: HashMap::new(),
            messages: HashMap::new(),
            pending_replies: HashMap::new(),
            dead: HashSet::new(),
        };
        for (sender, recipient, id) in [
            ("a", "b", "1"),
            ("a", "b", "2"),
            ("b", "a", "1"),
            ("b", "c", "2"),
        ] {
            host.add_pending_reply(
                sender,
                id,
                PendingReply {
                    recipient: recipient.into(),
                    sender_mod_id: sender.into(),
                    original_request_id: id.into(),
                },
            );
        }
        host.cancel_pending_reply("a", "1");
        assert!(host.take_pending_reply("a-1", "b").is_none());
        host.terminate("a");
        assert_eq!(host.pending_replies.len(), 1);
        assert!(host.take_pending_reply("b-2", "a").is_none());
        assert!(host.take_pending_reply("b-2", "c").is_some());
        assert!(host.take_pending_reply("b-2", "c").is_none());
    }
}
