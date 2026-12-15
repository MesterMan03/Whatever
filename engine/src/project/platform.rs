//! Trusted project-owned settings. A mod manifest cannot choose an application.
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PlatformSettings {
    pub discord: DiscordSettings,
}

impl PlatformSettings {
    pub(super) fn is_empty(&self) -> bool {
        self.discord.application_id.is_empty()
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiscordSettings {
    /// Public application ID from the Discord developer portal. Empty disables RPC.
    pub application_id: String,
}

impl DiscordSettings {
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
