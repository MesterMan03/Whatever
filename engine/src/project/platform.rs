//! Trusted project-owned settings. A mod manifest cannot choose an application.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SteamSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_id: Option<u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub achievements: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub leaderboards: BTreeMap<String, String>,
}

impl SteamSettings {
    fn is_empty(&self) -> bool {
        self.app_id.is_none() && self.achievements.is_empty() && self.leaderboards.is_empty()
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppleSettings {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bundle_id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    // Read only. Project moves this into build.numbers when loading legacy files.
    #[serde(rename = "build_number", skip_serializing)]
    pub(super) legacy_build_number: Option<u32>,
    /// Submitted by the game developer after reviewing their complete app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uses_non_exempt_encryption: Option<bool>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub game_center: bool,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub achievements: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub leaderboards: BTreeMap<String, String>,
}

impl AppleSettings {
    pub const GAME_CENTER_SWIFT: &str = include_str!("../../resources/apple/GameCenter.swift");
    pub const GAME_CENTER_ENTITLEMENT: &str = "<key>com.apple.developer.game-center</key><true/>";

    pub fn encryption_plist(&self) -> &'static str {
        match self.uses_non_exempt_encryption {
            None => "",
            Some(false) => "<key>ITSAppUsesNonExemptEncryption</key><false/>",
            Some(true) => "<key>ITSAppUsesNonExemptEncryption</key><true/>",
        }
    }

    pub fn identifier(&self, game_id: &str) -> String {
        if self.bundle_id.is_empty() {
            format!("engine.whatever.game.{}", game_id.replace('_', "-"))
        } else {
            self.bundle_id.clone()
        }
    }

    fn is_empty(&self) -> bool {
        self.bundle_id.is_empty()
            && self.label.is_empty()
            && self.uses_non_exempt_encryption.is_none()
            && !self.game_center
            && self.achievements.is_empty()
            && self.leaderboards.is_empty()
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MacosSettings {
    pub bundle_id: String,
}

impl MacosSettings {
    fn is_empty(&self) -> bool {
        self.bundle_id.is_empty()
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MicrosoftStoreSettings {
    pub package_name: String,
    pub publisher: String,
    pub publisher_display_name: String,
    pub store_id: String,
    pub msa_app_id: String,
    pub title_id: String,
    pub content_id: String,
}

impl MicrosoftStoreSettings {
    pub fn is_empty(&self) -> bool {
        [
            &self.package_name,
            &self.publisher,
            &self.publisher_display_name,
            &self.store_id,
            &self.msa_app_id,
            &self.title_id,
            &self.content_id,
        ]
        .iter()
        .all(|field| field.is_empty())
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(try_from = "PlatformInput")]
pub struct PlatformSettings {
    #[serde(skip_serializing_if = "SteamSettings::is_empty")]
    pub steam: SteamSettings,
    #[serde(skip_serializing_if = "AppleSettings::is_empty")]
    pub apple: AppleSettings,
    #[serde(skip_serializing_if = "MacosSettings::is_empty")]
    pub macos: MacosSettings,
    #[serde(skip_serializing_if = "MicrosoftStoreSettings::is_empty")]
    pub microsoft_store: MicrosoftStoreSettings,
    #[serde(skip_serializing_if = "AndroidSettings::is_empty")]
    pub android: AndroidSettings,
    #[serde(skip_serializing_if = "DiscordSettings::is_empty")]
    pub discord: DiscordSettings,
}

// Before 0.16.4 the platform table held a mixture of store and OS fields.
// Keep the compatibility schema read-only so the writer can never emit it.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PlatformInput {
    steam: Option<SteamSettings>,
    #[serde(alias = "ios")]
    apple: Option<AppleSettings>,
    macos: Option<MacosSettings>,
    microsoft_store: MicrosoftStoreSettings,
    android: AndroidSettings,
    discord: DiscordSettings,
    steam_app_id: Option<u32>,
    game_center: Option<bool>,
    ios_bundle_id: Option<String>,
    ios_label: Option<String>,
    ios_build_number: Option<u32>,
    ios_uses_non_exempt_encryption: Option<bool>,
    macos_bundle_id: Option<String>,
    achievements: BTreeMap<String, LegacyIds>,
    leaderboards: BTreeMap<String, LegacyIds>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LegacyIds {
    steam: String,
    game_center: String,
}

impl TryFrom<PlatformInput> for PlatformSettings {
    type Error = anyhow::Error;
    fn try_from(input: PlatformInput) -> anyhow::Result<Self> {
        use anyhow::ensure;
        ensure!(
            input.steam.is_none() || input.steam_app_id.is_none(),
            "Use either platform.steam.app_id or the old steam_app_id"
        );
        ensure!(
            input.macos.is_none() || input.macos_bundle_id.is_none(),
            "Use either platform.macos.bundle_id or the old macos_bundle_id"
        );
        ensure!(
            input.apple.is_none()
                || (input.ios_bundle_id.is_none()
                    && input.ios_label.is_none()
                    && input.ios_build_number.is_none()
                    && input.ios_uses_non_exempt_encryption.is_none()
                    && input.game_center.is_none()),
            "Move all legacy iOS settings to [platform.apple] before using that section"
        );
        let mut steam = input.steam.unwrap_or_else(|| SteamSettings {
            app_id: input.steam_app_id,
            ..Default::default()
        });
        let mut apple = input.apple.unwrap_or_else(|| AppleSettings {
            bundle_id: input.ios_bundle_id.unwrap_or_default(),
            label: input.ios_label.unwrap_or_default(),
            game_center: input.game_center.unwrap_or_default(),
            legacy_build_number: input.ios_build_number,
            uses_non_exempt_encryption: input.ios_uses_non_exempt_encryption,
            ..Default::default()
        });
        ensure!(
            apple.legacy_build_number != Some(0),
            "iOS build number must be positive"
        );
        for (old, steam_ids, apple_ids) in [
            (
                input.achievements,
                &mut steam.achievements,
                &mut apple.achievements,
            ),
            (
                input.leaderboards,
                &mut steam.leaderboards,
                &mut apple.leaderboards,
            ),
        ] {
            for (key, ids) in old {
                ensure!(
                    !ids.steam.is_empty() || !ids.game_center.is_empty(),
                    "Missing store ID for '{key}'"
                );
                if !ids.steam.is_empty() {
                    ensure!(
                        steam_ids.insert(key.clone(), ids.steam).is_none(),
                        "Duplicate Steam mapping for '{key}'"
                    );
                }
                if !ids.game_center.is_empty() {
                    ensure!(
                        apple_ids.insert(key.clone(), ids.game_center).is_none(),
                        "Duplicate Game Center mapping for '{key}'"
                    );
                }
            }
        }
        let mut macos = input.macos.unwrap_or_else(|| MacosSettings {
            bundle_id: input.macos_bundle_id.unwrap_or_default(),
        });
        // Keep distinct app identities from existing projects. Equal IDs
        // become one editable Apple ID instead of two independent copies.
        if apple.bundle_id == macos.bundle_id {
            macos.bundle_id.clear();
        }
        Ok(Self {
            steam,
            apple,
            macos,
            microsoft_store: input.microsoft_store,
            android: input.android,
            discord: input.discord,
        })
    }
}

impl PlatformSettings {
    pub(super) fn is_empty(&self) -> bool {
        self.microsoft_store.is_empty()
            && self.android.is_empty()
            && self.discord.is_empty()
            && self.steam.is_empty()
            && self.apple.is_empty()
            && self.macos.is_empty()
    }

    fn mac_bundle_id(&self) -> &str {
        if self.macos.bundle_id.is_empty() {
            &self.apple.bundle_id
        } else {
            &self.macos.bundle_id
        }
    }

    /// Keep a full authoring project but ship only the selected runtime's settings.
    pub fn for_export(
        &self,
        target: super::BuildTarget,
        distribution: super::Distribution,
    ) -> Self {
        use super::{BuildTarget, Distribution};
        let mut selected = Self::default();
        match target.concrete() {
            BuildTarget::Ios => selected.apple.clone_from(&self.apple),
            BuildTarget::Android => selected.android.clone_from(&self.android),
            BuildTarget::Macos if distribution == Distribution::AppStore => {
                selected.apple.clone_from(&self.apple);
                selected.apple.label.clear();
                selected.apple.bundle_id = self.mac_bundle_id().to_owned();
            }
            desktop if desktop.desktop() => {
                if desktop == BuildTarget::Macos {
                    // The bundle ID is also needed for Developer ID signing.
                    selected.macos.bundle_id = self.mac_bundle_id().to_owned();
                }
                if distribution == Distribution::Steam {
                    selected.steam.clone_from(&self.steam);
                }
                selected.discord.clone_from(&self.discord);
            }
            _ => {}
        }
        selected
    }

    pub fn validate(&self) -> anyhow::Result<()> {
        use anyhow::ensure;
        self.discord.validate()?;
        ensure!(
            self.steam.app_id != Some(0),
            "Steam App ID must be positive"
        );
        for bundle in [&self.apple.bundle_id, &self.macos.bundle_id] {
            ensure!(
                bundle.is_empty()
                    || (bundle.len() <= 255
                        && bundle.contains('.')
                        && bundle.split('.').all(|s| !s.is_empty()
                            && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))),
                "Use an Apple bundle ID like com.example.game"
            );
        }
        for (provider, kind, entries) in [
            ("Steam", "achievement", &self.steam.achievements),
            ("Steam", "leaderboard", &self.steam.leaderboards),
            ("Game Center", "achievement", &self.apple.achievements),
            ("Game Center", "leaderboard", &self.apple.leaderboards),
        ] {
            let mut seen = BTreeSet::new();
            for (key, id) in entries {
                ensure!(
                    (1..=96).contains(&key.len())
                        && key
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c)),
                    "Invalid {kind} key '{key}'"
                );
                ensure!(
                    (1..=127).contains(&id.len())
                        && id.trim() == id
                        && !id.chars().any(char::is_control),
                    "Invalid {provider} ID for {kind} '{key}' (up to 127 bytes)"
                );
                ensure!(seen.insert(id), "Duplicate {provider} {kind} ID '{id}'");
            }
        }
        Ok(())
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
    fn store_keys_survive_save_and_reject_bad_native_ids() -> anyhow::Result<()> {
        let platform: PlatformSettings = toml::from_str(
            r#"
            steam_app_id = 480
            game_center = true
            ios_bundle_id = "com.example.runner"
            ios_label = "Run"
            ios_build_number = 2
            ios_uses_non_exempt_encryption = false
            macos_bundle_id = "com.example.runner.mac"
            [achievements]
            win = { steam = "ACH_WIN", game_center = "runner.win" }
            [leaderboards]
            race = { steam = "Race Time" }
        "#,
        )?;
        platform.validate()?;
        let saved = toml::to_string_pretty(&platform)?;
        for section in [
            "[steam]",
            "[steam.achievements]",
            "[apple]",
            "[apple.achievements]",
            "[macos]",
        ] {
            assert!(saved.contains(section), "{saved}");
        }
        assert!(!saved.contains("steam_app_id") && !saved.contains("ios_"));
        let mut copy: PlatformSettings = toml::from_str(&saved)?;
        assert_eq!(copy.steam.app_id, Some(480));
        assert_eq!(copy.steam.leaderboards["race"], "Race Time");
        assert!(copy.apple.leaderboards.is_empty());
        assert_eq!(copy.apple.achievements["win"], "runner.win");
        assert_eq!(copy.steam.achievements["win"], "ACH_WIN");
        assert!(copy.apple.game_center);
        assert_eq!(copy.apple.label, "Run");
        assert_eq!(platform.apple.legacy_build_number, Some(2));
        assert!(!saved.contains("build_number"));
        assert_eq!(copy.apple.uses_non_exempt_encryption, Some(false));
        assert_eq!(copy.macos.bundle_id, "com.example.runner.mac");
        assert!(!copy.is_empty());
        copy.steam
            .achievements
            .insert("another".into(), copy.steam.achievements["win"].clone());
        assert!(copy.validate().is_err());
        for invalid in ["", "abc\0bad", &"x".repeat(128), " padded"] {
            let mut cfg = PlatformSettings::default();
            cfg.steam
                .achievements
                .insert("valid".into(), invalid.into());
            assert!(cfg.validate().is_err());
        }
        for bad in [
            "steam_app_id=0",
            "ios_bundle_id='a.b; other'",
            "ios_bundle_id='a..b'",
        ] {
            assert!(toml::from_str::<PlatformSettings>(bad)?.validate().is_err());
        }
        for bad in [
            "ios_build_number=0",
            "[ios]\nbuild_number=0",
            "[ios]\ngame_center=true\n[apple]\ngame_center=false",
            "steam_sdk_path='evil'",
            "[steam]\nsdk_path='evil'",
            "steam_app_id=480\n[steam]\napp_id=1",
            "ios_label='old'\n[ios]\nlabel='new'",
            "[achievements]\nwin={ steam='old' }\n[steam.achievements]\nwin='new'",
        ] {
            assert!(toml::from_str::<PlatformSettings>(bad).is_err(), "{bad}");
        }
        Ok(())
    }
    #[test]
    fn export_settings_do_not_cross_platforms() -> anyhow::Result<()> {
        use crate::project::{BuildTarget, Distribution};
        let settings: PlatformSettings = toml::from_str(
            r#"
            [steam]
            app_id = 480
            [steam.achievements]
            win = "WIN"
            [ios]
            bundle_id = "org.example.game"
            game_center = true
            [ios.achievements]
            win = "win"
            [microsoft_store]
            package_name = "Company.Title"
            [android]
            label = "Short"
        "#,
        )?;
        let steam = settings.for_export(BuildTarget::Windows, Distribution::Steam);
        assert_eq!(steam.steam.achievements["win"], "WIN");
        assert!(
            steam.apple.is_empty() && steam.android.is_empty() && steam.microsoft_store.is_empty()
        );
        let ios = settings.for_export(BuildTarget::Ios, Distribution::Steam);
        assert_eq!(ios.apple.achievements["win"], "win");
        assert!(ios.steam.is_empty() && ios.android.is_empty());
        let mac = settings.for_export(BuildTarget::Macos, Distribution::AppStore);
        assert!(mac.apple.game_center && mac.steam.is_empty());
        assert_eq!(mac.apple.achievements, ios.apple.achievements);
        for dist in [Distribution::Standalone, Distribution::Steam] {
            let other = settings.for_export(BuildTarget::Macos, dist);
            assert!(other.apple.is_empty());
            assert_eq!(other.macos.bundle_id, "org.example.game");
            let deployed = other.for_export(BuildTarget::Macos, dist);
            assert_eq!(deployed.macos.bundle_id, "org.example.game");
            assert!(deployed.apple.is_empty());
        }
        assert!(
            settings
                .for_export(BuildTarget::Windows, Distribution::MicrosoftStore)
                .is_empty()
        );
        assert!(
            settings
                .for_export(BuildTarget::Linux, Distribution::Standalone)
                .is_empty()
        );
        Ok(())
    }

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
