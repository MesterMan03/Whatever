//! Desktop Rich Presence and user-activated, code-only game invites.
use crate::{project::DiscordSettings, runtime::RuntimeMode};
use anyhow::Result;
use serde_json::Value;

#[cfg(all(not(target_vendor = "uwp"), any(windows, unix)))]
mod activity;
#[cfg(all(not(target_vendor = "uwp"), any(windows, unix)))]
mod rpc;

#[derive(Default)]
pub(crate) struct Discord {
    #[cfg(all(not(target_vendor = "uwp"), any(windows, unix)))]
    client: Option<rpc::Client>,
}

/// Invite links are independent of RPC. Consume one real press per request
/// and construct the destination here so a mod can't launch arbitrary URLs.
pub(crate) fn invite(
    owner: &str,
    code: &str,
    gesture: &mut bool,
    open: impl FnOnce(&str) -> bool,
) -> bool {
    if owner != "core"
        || !std::mem::take(gesture)
        || !(2..=64).contains(&code.len())
        || !code
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        return false;
    }
    open(&format!("https://discord.gg/{code}"))
}

impl Discord {
    pub fn new(mode: RuntimeMode, settings: &DiscordSettings) -> Self {
        if cfg!(any(target_os = "android", target_os = "ios"))
            || mode != RuntimeMode::Client
            || settings.application_id.is_empty()
            || settings.validate().is_err()
        {
            return Self::default();
        }
        #[cfg(all(not(target_vendor = "uwp"), any(windows, unix)))]
        {
            match rpc::Client::start(settings.application_id.clone()) {
                Ok(client) => {
                    return Self {
                        client: Some(client),
                    };
                }
                Err(error) => tracing::warn!(%error,"Discord Rich Presence unavailable"),
            }
        }
        Self::default()
    }

    pub fn call(&self, owner: &str, request: &Value) -> Result<Value> {
        #[cfg(all(not(target_vendor = "uwp"), any(windows, unix)))]
        if owner == "core"
            && let Some(client) = &self.client
        {
            let accepted = match request["action"].as_str() {
                Some("available") => true,
                Some("connected") => client.connected(),
                Some("set") => client.set(Some(activity::parse(&request["activity"])?)),
                Some("clear") => client.set(None),
                _ => anyhow::bail!("unknown Discord action"),
            };
            return Ok(Value::Bool(accepted));
        }
        let _ = (owner, request);
        Ok(Value::Bool(false))
    }

    pub fn shutdown(&mut self) {
        #[cfg(all(not(target_vendor = "uwp"), any(windows, unix)))]
        if let Some(client) = self.client.take() {
            client.shutdown();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_a_fresh_core_action_can_open_a_discord_invite() {
        let mut press = true;
        assert!(!invite("extension", "abc", &mut press, |_| panic!(
            "unexpected link"
        )));
        assert!(invite("core", "Ab_12-z", &mut press, |url| url
            == "https://discord.gg/Ab_12-z"));
        assert!(!invite("core", "abc", &mut press, |_| panic!(
            "reused gesture"
        )));
        for invalid in [
            "",
            "https://example.org",
            "abc?x",
            "../foo",
            "a#b",
            "foo bar",
            "foo\n",
        ] {
            let mut press = true;
            assert!(!invite("core", invalid, &mut press, |_| panic!(
                "invalid code"
            )));
        }
    }
    #[test]
    fn disabled_and_server_calls_are_harmless() -> Result<()> {
        for host in [
            Discord::new(RuntimeMode::Client, &DiscordSettings::default()),
            Discord::new(
                RuntimeMode::Server,
                &DiscordSettings {
                    application_id: "123456789012345678".into(),
                },
            ),
        ] {
            for action in ["available", "connected", "set", "clear"] {
                assert_eq!(host.call("core", &json!({"action":action}))?, false);
            }
        }
        Ok(())
    }
}
