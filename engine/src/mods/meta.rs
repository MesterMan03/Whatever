use super::ModManifest;
use crate::runtime::RuntimeMode;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::path::Path;

/// The title and release already live in the ordinary [mod] declaration.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GameSettings {
    pub id: String,
    #[serde(default)]
    pub company: String,
    #[serde(default = "default_tick_rate")]
    pub tick_rate: f64,
    #[serde(default)]
    pub default_mode: RuntimeMode,
}

#[derive(Clone, Debug, Default)]
pub struct GameMeta {
    pub game: GameInfo,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GameInfo {
    pub id: String,
    pub name: String,
    pub company: String,
    pub version: String,
    pub tick_rate: f64,
    pub default_mode: RuntimeMode,
}

fn default_tick_rate() -> f64 {
    60.0
}

impl Default for GameInfo {
    fn default() -> Self {
        Self {
            id: "unknown".into(),
            name: "Whatever".into(),
            company: String::new(),
            version: String::new(),
            tick_rate: default_tick_rate(),
            default_mode: RuntimeMode::Client,
        }
    }
}

impl ModManifest {
    pub(crate) fn read(root: &Path) -> Result<Self> {
        let path = root.join("mod.toml");
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub(crate) fn game_info(&self, root: &Path) -> Result<GameInfo> {
        ensure!(self.meta.id == "core", "only core defines a game");
        let legacy;
        let settings = if let Some(settings) = &self.game {
            settings
        } else {
            // Old installations stored launch settings beside the manifest.
            // Never consult that file once [game] is present in mod.toml.
            let path = root.join("meta.toml");
            ensure!(
                path.is_file(),
                "missing [game] in {}",
                root.join("mod.toml").display()
            );
            let mut document: toml::Table = toml::from_str(&std::fs::read_to_string(path)?)?;
            let mut game = document
                .remove("game")
                .context("missing [game] in core/meta.toml")?;
            if let Some(table) = game.as_table_mut() {
                table.remove("name");
            }
            legacy = game.try_into()?;
            &legacy
        };
        ensure!(
            crate::sandbox::valid_storage_id(&settings.id) && settings.id != "core",
            "invalid game ID"
        );
        ensure!(!self.meta.name.trim().is_empty(), "missing game name");
        semver::Version::parse(&self.meta.version).context("invalid core game version")?;
        crate::runtime::TickClock::interval_for_rate(settings.tick_rate)?;
        let company = if settings.company.trim().is_empty() {
            self.meta.authors.first().map_or("", String::as_str)
        } else {
            &settings.company
        }
        .trim();
        super::profile::validate_identity(company, &settings.id)?;
        Ok(GameInfo {
            company: company.into(),
            id: settings.id.clone(),
            name: self.meta.name.clone(),
            version: self.meta.version.clone(),
            tick_rate: settings.tick_rate,
            default_mode: settings.default_mode,
        })
    }
}
