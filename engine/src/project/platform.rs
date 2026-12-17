//! Trusted project-owned settings. A mod manifest cannot choose an application.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlatformSettings {
    #[serde(skip_serializing_if = "AndroidSettings::is_empty")]
    pub android: AndroidSettings,
    #[serde(skip_serializing_if = "DiscordSettings::is_empty")]
    pub discord: DiscordSettings,
}

impl PlatformSettings {
    pub(super) fn is_empty(&self) -> bool {
        self.android.is_empty() && self.discord.is_empty()
    }
}

/// Optional APK metadata. Leaving fields empty keeps existing projects install-compatible.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AndroidSettings {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub package_name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_code: Option<u32>,
}

impl AndroidSettings {
    pub const MAX_CODE: u32 = 2_100_000_000;

    fn is_empty(&self) -> bool {
        self.package_name.is_empty() && self.label.is_empty() && self.version_code.is_none()
    }

    pub fn default_package(game_id: &str) -> String {
        format!("engine.whatever.game.g{}", game_id.replace('-', "_"))
    }

    pub fn package(&self, game_id: &str) -> anyhow::Result<String> {
        let name = if self.package_name.is_empty() {
            Self::default_package(game_id)
        } else {
            self.package_name.clone()
        };
        anyhow::ensure!(
            name.contains('.')
                && name.split('.').all(|segment| {
                    segment
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_alphabetic)
                        && segment
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || c == b'_')
                }),
            "Use a package name like com.example.game. Each part must start with a letter and contain only ASCII letters, digits or underscores."
        );
        Ok(name)
    }

    pub fn launcher_label<'a>(&'a self, game_name: &'a str) -> &'a str {
        if self.label.is_empty() {
            game_name
        } else {
            &self.label
        }
    }

    pub fn code(&self, version: &semver::Version) -> anyhow::Result<u32> {
        if let Some(code) = self.version_code {
            anyhow::ensure!(
                (1..=Self::MAX_CODE).contains(&code),
                "Android version code must be between 1 and 2100000000"
            );
            return Ok(code);
        }
        let code = version
            .major
            .saturating_mul(1_000_000)
            .saturating_add(version.minor.saturating_mul(1000))
            .saturating_add(version.patch)
            .saturating_add(1);
        anyhow::ensure!(
            code <= u64::from(Self::MAX_CODE) && version.minor < 1000 && version.patch < 1000,
            "Game version is too large for automatic Android versioning. Set a custom version code."
        );
        Ok(code as u32)
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiscordSettings {
    /// Public application ID from the Discord developer portal. Empty disables RPC.
    pub application_id: String,
}

impl DiscordSettings {
    fn is_empty(&self) -> bool {
        self.application_id.is_empty()
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        let id = &self.application_id;
        anyhow::ensure!(
            id.is_empty()
                || (!id.starts_with('0')
                    && id.bytes().all(|c| c.is_ascii_digit())
                    && id.parse::<u64>().is_ok()),
            "Discord application ID must be a positive decimal ID in quotes"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn android_metadata_round_trips_and_preserves_legacy_defaults() -> anyhow::Result<()> {
        let defaults = AndroidSettings::default();
        let version = semver::Version::new(0, 1, 26);
        assert_eq!(
            defaults.package("my-game")?,
            "engine.whatever.game.gmy_game"
        );
        assert_eq!(defaults.launcher_label("My Game"), "My Game");
        assert_eq!(defaults.code(&version)?, 1027);
        assert!(defaults.code(&semver::Version::new(1, 1000, 0)).is_err());
        let settings: PlatformSettings = toml::from_str(
            "[android]\npackage_name='info.mester.unod'\nlabel='UNOD & Co'\nversion_code=42",
        )?;
        assert!(!settings.is_empty());
        let saved = toml::to_string(&settings)?;
        assert!(!saved.contains("discord"));
        let android = toml::from_str::<PlatformSettings>(&saved)?.android;
        assert_eq!(android.package("other")?, "info.mester.unod");
        assert_eq!(android.launcher_label("Other"), "UNOD & Co");
        assert_eq!(android.code(&version)?, 42);
        Ok(())
    }

    #[test]
    fn rejects_invalid_android_overrides() {
        for name in [
            "game",
            "test.2app",
            "a..b",
            "a.",
            ".app",
            "io._app",
            "a-b.app",
            "a.b\"",
            "a.b&c",
            "a.é",
        ] {
            let settings = AndroidSettings {
                package_name: name.into(),
                ..Default::default()
            };
            assert!(settings.package("game").is_err(), "{name}");
        }
        for code in [0, AndroidSettings::MAX_CODE + 1] {
            let settings = AndroidSettings {
                version_code: Some(code),
                ..Default::default()
            };
            assert!(settings.code(&semver::Version::new(1, 0, 0)).is_err());
        }
    }

    #[test]
    fn only_a_public_numeric_identifier_is_accepted() {
        for id in [
            "-3",
            "+4",
            "0",
            "01",
            "abc",
            " 123",
            "12.5",
            "18446744073709551616",
        ] {
            assert!(
                DiscordSettings {
                    application_id: id.into()
                }
                .validate()
                .is_err()
            );
        }
        let doc = "[discord]\napplication_id = \"123456789012345678\"";
        let cfg: PlatformSettings = toml::from_str(doc).expect("discord settings");
        assert!(cfg.discord.validate().is_ok());
        assert_eq!(cfg.discord.application_id, "123456789012345678");
        assert!(toml::from_str::<PlatformSettings>("[discord]\nsecret='invalid'").is_err());
        assert!(PlatformSettings::default().is_empty());
    }
}
