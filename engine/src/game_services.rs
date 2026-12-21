//! Trusted store identifiers and caller policy stay outside the mod VM.
use crate::{project::PlatformSettings, runtime::RuntimeMode};
use serde_json::Value;
use whatever_platform::gaming::{Op, Provider, Reply};

#[derive(Default)]
pub(crate) struct GameServices {
    provider: Option<Box<dyn Provider>>,
    steam: bool,
    settings: PlatformSettings,
}

impl GameServices {
    pub fn new(mode: RuntimeMode, settings: &PlatformSettings) -> Self {
        if mode != RuntimeMode::Client || settings.validate().is_err() {
            return Self::default();
        }
        #[cfg(any(
            target_os = "macos",
            all(
                target_arch = "x86_64",
                not(target_vendor = "uwp"),
                any(windows, target_os = "linux")
            )
        ))]
        if let Some(app) = settings.steam.app_id {
            match whatever_platform::gaming::Steam::start(app) {
                Ok(steam) => {
                    return Self {
                        provider: Some(Box::new(steam)),
                        steam: true,
                        settings: settings.clone(),
                    };
                }
                Err(error) => tracing::warn!("Steamworks unavailable: {error:#}"),
            }
        }
        #[cfg(any(target_os = "ios", target_os = "macos"))]
        if settings.apple.game_center {
            use whatever_platform::gaming::GameCenter;
            #[cfg(target_os = "ios")]
            let host = GameCenter;
            #[cfg(target_os = "macos")]
            let host = match GameCenter::from_bundle() {
                Ok(Some(host)) => host,
                Ok(None) => return Self::default(),
                Err(error) => {
                    tracing::warn!("Game Center unavailable: {error:#}");
                    return Self::default();
                }
            };
            return Self {
                provider: Some(Box::new(host)),
                steam: false,
                settings: settings.clone(),
            };
        }
        Self::default()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn network(&self) -> Option<whatever_platform::gaming::SocketPort> {
        self.provider.as_ref()?.network()
    }
    pub fn pump(&mut self) {
        if self.steam
            && let Some(provider) = &mut self.provider
        {
            provider.call(Op::Pump, "", 0);
        }
    }

    pub fn call(&mut self, owner: &str, request: &Value, press: &mut bool) -> Value {
        let action = request["action"].as_str().unwrap_or_default();
        let fallback = || match action {
            "provider" => Value::from("none"),
            "status" | "achievement" | "submission" => Value::from("unavailable"),
            _ => Value::Bool(false),
        };
        let Some(provider) = self.provider.as_mut().filter(|_| owner == "core") else {
            return fallback();
        };
        let key = request["key"].as_str().unwrap_or_default();
        let mut id = "";
        let mut value = 0;
        let op = match action {
            "provider" => return Value::from(if self.steam { "steam" } else { "gameCenter" }),
            "status" => Op::Status,
            "achievement" | "unlock" | "submission" | "submit" => {
                let achievement = matches!(action, "achievement" | "unlock");
                let table = match (self.steam, achievement) {
                    (true, true) => &self.settings.steam.achievements,
                    (true, false) => &self.settings.steam.leaderboards,
                    (false, true) => &self.settings.apple.achievements,
                    (false, false) => &self.settings.apple.leaderboards,
                };
                let Some(store_id) = table.get(key) else {
                    return fallback();
                };
                id = store_id;
                match action {
                    "unlock" => Op::Unlock,
                    "achievement" => Op::Achievement,
                    "submission" => Op::Submission,
                    _ => {
                        let Some(score) = request["score"]
                            .as_i64()
                            .filter(|n| i32::try_from(*n).is_ok())
                        else {
                            return fallback();
                        };
                        value = score;
                        Op::Submit
                    }
                }
            }
            "showAchievements" => Op::ShowAchievements,
            "steamDeck" if self.steam => Op::SteamDeck,
            "overlayEnabled" if self.steam => Op::OverlayEnabled,
            "overlay" if self.steam => match request["panel"].as_str() {
                Some("friends") => Op::Friends,
                Some("community") => Op::Community,
                _ => return fallback(),
            },
            "dashboard" if !self.steam => Op::Dashboard,
            "accessPoint" if !self.steam => {
                let Some(visible) = request["visible"].as_bool() else {
                    return fallback();
                };
                value = i64::from(visible);
                Op::AccessPoint
            }
            _ => return fallback(),
        };
        if matches!(
            op,
            Op::ShowAchievements | Op::Friends | Op::Community | Op::Dashboard
        ) && !std::mem::take(press)
        {
            return Value::Bool(false);
        }
        let reply = provider.call(op, id, value);
        if !matches!(op, Op::Status | Op::Achievement | Op::Submission) {
            return Value::Bool(reply == Reply::Accepted);
        }
        Value::from(match reply {
            Reply::Loading => "loading",
            Reply::SignedOut => "signedOut",
            Reply::Ready => "ready",
            Reply::Locked => "locked",
            Reply::Pending => "pending",
            Reply::Unlocked => "unlocked",
            Reply::Failed => "failed",
            Reply::Idle => "idle",
            Reply::Submitted => "submitted",
            _ => "unavailable",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct Mock(bool);
    impl Provider for Mock {
        fn call(&mut self, op: Op, id: &str, value: i64) -> Reply {
            match op {
                Op::Unlock | Op::Achievement => {
                    assert_eq!(id, if self.0 { "ACH_WIN" } else { "game.win" });
                    if op == Op::Unlock {
                        Reply::Accepted
                    } else {
                        Reply::Pending
                    }
                }
                Op::Submit => {
                    assert_eq!(id, if self.0 { "FAST" } else { "game.fast" });
                    assert_eq!(value, 42);
                    Reply::Accepted
                }
                Op::ShowAchievements => Reply::Accepted,
                Op::Friends if self.0 => Reply::Accepted,
                Op::Dashboard if !self.0 => Reply::Accepted,
                _ => panic!("unexpected dispatch {op:?}"),
            }
        }
    }

    #[test]
    fn identical_game_calls_resolve_per_store_and_require_core() -> anyhow::Result<()> {
        let settings: PlatformSettings = toml::from_str(
            r#"
        [steam]
        app_id = 480
        [steam.achievements]
        win = "ACH_WIN"
        exclusive = "ONLY"
        [steam.leaderboards]
        lap = "FAST"
        [ios]
        game_center = true
        [ios.achievements]
        win = "game.win"
        [ios.leaderboards]
        lap = "game.fast"
        "#,
        )?;
        let mut server = GameServices::new(RuntimeMode::Server, &settings);
        assert_eq!(
            server.call("core", &json!({"action":"status"}), &mut true),
            "unavailable"
        );
        for steam in [true, false] {
            let mut services = GameServices {
                provider: Some(Box::new(Mock(steam))),
                steam,
                settings: settings.clone(),
            };
            let mut press = true;
            let mut call = |owner: &str, req: Value| services.call(owner, &req, &mut press);
            assert_eq!(
                call("core", json!({"action":"provider"})),
                if steam { "steam" } else { "gameCenter" }
            );
            assert_eq!(call("extra", json!({"action":"provider"})), "none");
            assert_eq!(call("extra", json!({"action":"unlock","key":"win"})), false);
            assert_eq!(
                call("core", json!({"action":"unlock","key":"ACH_WIN"})),
                false
            );
            assert_eq!(call("core", json!({"action":"unlock","key":"win"})), true);
            assert_eq!(
                call("core", json!({"action":"achievement","key":"win"})),
                "pending"
            );
            if !steam {
                assert_eq!(
                    call("core", json!({"action":"achievement","key":"exclusive"})),
                    "unavailable"
                );
            }
            for bad in [
                json!(2.25),
                json!(2147483648i64),
                json!(-2147483649i64),
                json!("42"),
            ] {
                assert_eq!(
                    call("core", json!({"action":"submit","key":"lap","score":bad})),
                    false
                );
            }
            assert_eq!(
                call("core", json!({"action":"submit","key":"lap","score":42})),
                true
            );
            assert_eq!(call("extra", json!({"action":"showAchievements"})), false);
            assert_eq!(
                call("core", json!({"action":"overlay","panel":"invalid"})),
                false
            );
            assert_eq!(call("core", json!({"action":"dashboard"})), !steam);
            assert_eq!(
                call("core", json!({"action":"overlay","panel":"friends"})),
                steam
            );
            assert_eq!(call("core", json!({"action":"showAchievements"})), false);
            assert!(!press);
        }
        Ok(())
    }
}
