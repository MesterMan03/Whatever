//! Compile declarative recipes against effective VFS names. A game can keep
//! reading and patching ordinary assets regardless of the renderer's layout.
use super::cache::Store;
use crate::{
    mods::{ModManifest, ModRegistry},
    vfs::{Vfs, VfsPath},
};
use anyhow::{Context, Result, ensure};
use glob::{MatchOptions, Pattern};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Color {
    #[default]
    Srgb,
    Linear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Filter {
    #[default]
    Legacy,
    Nearest,
    Linear,
    Anisotropic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Wrap {
    #[default]
    Clamp,
    Repeat,
    Mirror,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum MipFilter {
    #[default]
    Standard,
    Rms,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Recipe {
    pub size: Option<[u32; 2]>,
    pub color: Color,
    pub mipmaps: bool,
    pub(super) mip_filter: MipFilter,
    pub independent_alpha: bool,
    pub alpha_coverage: Option<u8>,
    pub filter: Filter,
    pub wrap: Wrap,
}

impl Recipe {
    pub(super) fn validate(&self) -> Result<()> {
        if let Some([w, h]) = self.size {
            ensure!(
                w > 0
                    && h > 0
                    && w <= 8192
                    && h <= 8192
                    && u64::from(w) * u64::from(h) <= 32 * 1024 * 1024,
                "invalid target size {w}x{h}"
            );
        }
        ensure!(
            self.alpha_coverage
                .is_none_or(|t| t > 0 && self.mipmaps && !self.independent_alpha),
            "coverage requires mipmaps, a nonzero threshold and opacity alpha"
        );
        ensure!(
            self.mip_filter != MipFilter::Rms || self.mipmaps && self.color == Color::Srgb,
            "RMS mip filtering requires sRGB mipmaps"
        );
        ensure!(
            self.filter != Filter::Anisotropic || self.mipmaps,
            "anisotropic filtering requires mipmaps"
        );
        Ok(())
    }
}

#[derive(Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Strategy {
    #[default]
    Single,
    Atlas,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TextureRule {
    include: Vec<String>,
    #[serde(default)]
    strategy: Strategy,
    #[serde(default)]
    settings: Recipe,
    padding: Option<u32>,
    page_size: Option<u32>,
    #[serde(default)]
    preload: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MeshRule {
    include: Vec<String>,
    #[serde(default)]
    optimize: bool,
    #[serde(default)]
    scenes: Vec<String>,
    #[serde(default)]
    preload: bool,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    version: u32,
    #[serde(default)]
    preload_scenes: Vec<String>,
    #[serde(default)]
    textures: Vec<TextureRule>,
    #[serde(default)]
    meshes: Vec<MeshRule>,
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct Layer {
    pub name: String,
    pub texture: String,
    #[serde(default)]
    pub parameters: [f32; 4],
}

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct Material {
    version: u32,
    pub shader: Option<String>,
    /// A conventional 2D override, or the fallback for unnamed glTF primitives.
    pub texture: Option<String>,
    #[serde(default)]
    pub slots: BTreeMap<String, String>,
    #[serde(default)]
    pub layers: Vec<Layer>,
    pub grid: Option<super::grid::Grid>,
    pub auxiliary: Option<String>,
    #[serde(default)]
    pub settings: Recipe,
    #[serde(default)]
    pub preload: bool,
    /// Optional color channel reserved by the game for glTF material-name mapping.
    pub layer_channel: Option<usize>,
}

impl Material {
    pub fn array(&self) -> bool {
        !self.layers.is_empty()
    }

    fn validate(&self, owner: &ModManifest, vfs: &dyn Vfs) -> Result<()> {
        ensure!(
            self.version == 1,
            "unsupported material version {}",
            self.version
        );
        self.settings.validate()?;
        let file = |uri: &str| -> Result<()> {
            let path = VfsPath::parse(uri)
                .with_context(|| format!("expected mod://path, found '{uri}'"))?;
            crate::packing::portable(&path.path)?;
            ensure!(
                crate::scene::allows_namespace(owner, &path.mod_id),
                "{} must directly depend on {} for '{uri}'",
                owner.meta.id,
                path.mod_id
            );
            ensure!(vfs.exists(&path), "missing material input '{uri}'");
            Ok(())
        };
        if let Some(shader) = &self.shader {
            file(shader)?;
            let bytes = vfs.read(&VfsPath::parse(shader).context("invalid shader")?)?;
            ensure!(
                !super::uses_atlas(&bytes) && super::uses_array(&bytes) == self.array(),
                "material and shader '{shader}' require matching // whatever:materials declarations"
            );
        }
        if let Some(grid) = &self.grid {
            grid.size()?;
            ensure!(
                !self.array()
                    && self.texture.is_none()
                    && self.slots.is_empty()
                    && self.layer_channel.is_none()
                    && self.auxiliary.is_none(),
                "grid cannot be combined with texture, slots, layers, layer_channel or auxiliary"
            );
            ensure!(
                self.settings.size.is_none()
                    && !self.settings.mipmaps
                    && self.settings.wrap == Wrap::Clamp,
                "grid requires clamp, no mipmaps and grid.cell instead of settings.size"
            );
            for tile in &grid.tiles {
                ensure!(
                    !tile.to_ascii_lowercase().ends_with(".wmat"),
                    "nested materials are unsupported: {tile}"
                );
                file(tile)?;
            }
        } else if self.array() {
            ensure!(
                self.layers.len() <= 256 && self.texture.is_none() && self.slots.is_empty(),
                "array materials support up to 256 layers and cannot also bind texture or slots"
            );
            let [w, h] = self
                .settings
                .size
                .context("array material requires settings.size")?;
            ensure!(
                u64::from(w) * u64::from(h) * self.layers.len() as u64 * 4 <= 256 << 20,
                "material array exceeds 256 MiB at level zero"
            );
            ensure!(
                self.layer_channel.is_none_or(|c| c < 4),
                "layer_channel must be in 0..=3"
            );
        } else {
            ensure!(
                self.layer_channel.is_none()
                    && self.auxiliary.is_none()
                    && (self.texture.is_some() || !self.slots.is_empty()),
                "material requires texture, slots or layers"
            );
        }
        let mut names = BTreeSet::new();
        for layer in &self.layers {
            ensure!(
                !layer.name.is_empty() && names.insert(&layer.name),
                "empty or duplicate layer '{}'",
                layer.name
            );
            ensure!(
                layer.parameters.iter().all(|v| v.is_finite()),
                "non-finite layer parameters"
            );
        }
        ensure!(
            self.slots.len() <= 1024 && self.slots.keys().all(|k| !k.is_empty()),
            "invalid material slots"
        );
        for (uri, _) in self.images() {
            ensure!(
                !uri.to_ascii_lowercase().ends_with(".wmat"),
                "nested materials are unsupported: {uri}"
            );
            file(uri)?;
        }
        Ok(())
    }

    pub(super) fn images(&self) -> impl Iterator<Item = (&str, Recipe)> {
        self.texture
            .iter()
            .chain(self.slots.values())
            .chain(self.layers.iter().map(|l| &l.texture))
            .map(|s| (s.as_str(), self.settings))
            .chain(
                self.auxiliary
                    .iter()
                    .map(|s| (s.as_str(), Recipe::default())),
            )
    }
}

#[derive(Default)]
pub struct Assets {
    pub(crate) store: Store,
    pub(super) usage: super::usage::Usage,
    pub(super) preload_scenes: BTreeSet<String>,
    pub(super) documents: std::sync::OnceLock<BTreeMap<String, crate::scene::SceneDocument>>,
    pub(super) ready: std::sync::Mutex<super::ready::Ready>,
    pub(crate) materials: BTreeMap<String, Material>,
    pub(crate) textures: BTreeMap<String, Recipe>,
    pub(crate) meshes: BTreeMap<String, bool>,
    pub(super) scenes: BTreeMap<String, Vec<String>>,
    pub(super) preload: BTreeSet<String>,
    pub(super) atlases: Vec<AtlasPlan>,
    pub(crate) regions: BTreeMap<String, usize>,
}

pub(super) struct AtlasPlan {
    pub inputs: Vec<String>,
    pub padding: u32,
    pub limit: u32,
    pub recipe: Recipe,
}

fn document<T: serde::de::DeserializeOwned>(vfs: &dyn Vfs, path: &VfsPath) -> Result<T> {
    const LIMIT: u64 = 1024 * 1024;
    ensure!(
        vfs.size(path).is_none_or(|s| s <= LIMIT),
        "asset recipe too large"
    );
    let bytes = vfs.read(path)?;
    ensure!(bytes.len() as u64 <= LIMIT, "asset recipe too large");
    Ok(toml::from_str(std::str::from_utf8(&bytes)?)?)
}

fn patterns(list: &[String]) -> Result<Vec<Pattern>> {
    ensure!(
        !list.is_empty() && list.len() <= 256,
        "expected 1–256 include patterns"
    );
    list.iter()
        .map(|p| {
            ensure!(
                !p.contains(['\\', ':'])
                    && p.len() <= 512
                    && !p.split('/').any(|s| matches!(s, "" | "." | "..")),
                "invalid asset glob '{p}'"
            );
            Pattern::new(p).with_context(|| format!("invalid asset glob '{p}'"))
        })
        .collect()
}
fn matches_any(list: &[Pattern], path: &str) -> bool {
    list.iter().any(|p| {
        p.matches_with(
            path,
            MatchOptions {
                case_sensitive: true,
                require_literal_separator: true,
                require_literal_leading_dot: false,
            },
        )
    })
}

impl Assets {
    pub(crate) fn discover(registry: &ModRegistry, vfs: &dyn Vfs) -> Result<Self> {
        let mut assets = Self::default();
        for item in registry.iter() {
            let owner = &item.manifest;
            let id = &owner.meta.id;
            let path = VfsPath {
                mod_id: id.clone(),
                path: "cook.toml".into(),
            };
            let config = if vfs.exists(&path) {
                let config: Config = document(vfs, &path).with_context(|| path.as_string())?;
                ensure!(
                    config.version == 1,
                    "unsupported {} version {}",
                    path.as_string(),
                    config.version
                );
                config
            } else {
                Config::default()
            };
            let mut files = vfs.list(id, "")?;
            files.sort_unstable();
            files.dedup();
            for name in &config.preload_scenes {
                crate::packing::portable(name)?;
                ensure!(
                    name.starts_with("scenes/")
                        && name.ends_with(".wscene")
                        && files.binary_search(name).is_ok(),
                    "missing or invalid preload scene '{id}://{name}'"
                );
                ensure!(
                    assets.preload_scenes.insert(format!("{id}://{name}"))
                        && assets.preload_scenes.len() <= 64,
                    "duplicate or excessive scene preloads in {}",
                    path.as_string()
                );
            }
            assets
                .add_rules(id, &files, config)
                .with_context(|| path.as_string())?;
            for file in files {
                let uri = format!("{id}://{file}");
                match file
                    .rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "wmat" => {
                        let path = VfsPath {
                            mod_id: id.clone(),
                            path: file,
                        };
                        let mat: Material = document(vfs, &path).with_context(|| uri.clone())?;
                        mat.validate(owner, vfs).with_context(|| uri.clone())?;
                        if mat.preload {
                            assets.preload.insert(uri.clone());
                        }
                        assets.materials.insert(uri, mat);
                    }
                    "png" | "jpg" | "jpeg" | "ico" => {
                        assets.textures.entry(uri).or_default();
                    }
                    "glb" | "gltf" | "obj" => {
                        assets.meshes.entry(uri).or_default();
                    }
                    _ => (),
                }
            }
        }
        Ok(assets)
    }

    fn add_rules(&mut self, id: &str, files: &[String], config: Config) -> Result<()> {
        ensure!(
            config.textures.len() + config.meshes.len() <= 512,
            "too many cooking rules"
        );
        for rule in config.textures {
            let patterns = patterns(&rule.include)?;
            rule.settings.validate()?;
            let mut inputs = Vec::new();
            for file in files {
                if !matches_any(&patterns, file) {
                    continue;
                }
                let uri = format!("{id}://{file}");
                if self.textures.contains_key(&uri) {
                    continue;
                }
                ensure!(
                    matches!(
                        file.rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .as_str(),
                        "png" | "jpg" | "jpeg" | "ico"
                    ),
                    "texture rule matched unsupported image '{uri}'"
                );
                self.textures.insert(uri.clone(), rule.settings);
                if rule.preload {
                    self.preload.insert(uri.clone());
                }
                inputs.push(uri);
            }
            if rule.strategy == Strategy::Atlas {
                let padding = rule.padding.unwrap_or(2);
                let limit = rule.page_size.unwrap_or(4096);
                ensure!(
                    (1..=16).contains(&padding)
                        && (16..=8192).contains(&limit)
                        && limit.is_power_of_two(),
                    "invalid atlas padding or page_size"
                );
                ensure!(
                    !rule.settings.mipmaps && rule.settings.wrap == Wrap::Clamp,
                    "sprite atlas requires clamp and no mipmaps"
                );
                ensure!(inputs.len() <= 8192, "too many sprites in atlas");
                if !inputs.is_empty() {
                    for uri in &inputs {
                        self.regions.insert(uri.clone(), self.atlases.len());
                    }
                    self.atlases.push(AtlasPlan {
                        inputs,
                        padding,
                        limit,
                        recipe: rule.settings,
                    });
                }
            } else {
                ensure!(
                    rule.padding.is_none() && rule.page_size.is_none(),
                    "padding and page_size require strategy = 'atlas'"
                );
            }
        }
        for rule in config.meshes {
            let patterns = patterns(&rule.include)?;
            ensure!(
                rule.scenes.len() <= 256
                    && rule
                        .scenes
                        .iter()
                        .all(|s| !s.trim().is_empty() && s.len() <= 512),
                "invalid scene selection"
            );
            for file in files {
                if !matches_any(&patterns, file) {
                    continue;
                }
                let uri = format!("{id}://{file}");
                if self.meshes.contains_key(&uri) {
                    continue;
                }
                ensure!(
                    matches!(
                        file.rsplit('.')
                            .next()
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .as_str(),
                        "gltf" | "glb" | "json" | "obj"
                    ),
                    "mesh rule matched unsupported model '{uri}'"
                );
                ensure!(
                    !self.textures.contains_key(&uri),
                    "'{uri}' selected as both mesh and texture"
                );
                if !rule.scenes.is_empty() {
                    ensure!(
                        matches!(
                            file.rsplit('.')
                                .next()
                                .unwrap_or("")
                                .to_ascii_lowercase()
                                .as_str(),
                            "gltf" | "glb"
                        ),
                        "named scenes require a glTF asset: {uri}"
                    );
                    self.scenes.insert(uri.clone(), rule.scenes.clone());
                }
                self.meshes.insert(uri.clone(), rule.optimize);
                if rule.preload {
                    self.preload.insert(uri);
                }
            }
        }
        Ok(())
    }
}
