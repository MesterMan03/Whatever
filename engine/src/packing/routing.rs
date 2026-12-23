use anyhow::{Context, Result, ensure};
use glob::{MatchOptions, Pattern};
use serde::Deserialize;
use std::path::Path;

#[derive(Default, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Packing {
    pub mode: Mode,
    pub default_pack: Option<String>,
    pub rules: Vec<Rule>,
}
#[derive(Default, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    Custom,
    None,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    include: Vec<String>,
    pack: Destination,
    compress: Option<bool>,
}
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum Destination {
    Name(String),
    Loose(bool),
}

pub fn bootstrap(owner: &str, path: &str) -> bool {
    path == "mod.toml" || (owner == "core" && path == "meta.toml")
}

pub fn default_pack(path: &str) -> &'static str {
    match Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" => "scripts",
        "wav" | "ogg" | "oga" | "opus" | "mp3" | "flac" | "aac" | "m4a" | "aiff" | "aif" => "audio",
        "obj" | "mtl" | "gltf" | "glb" | "fbx" | "dae" | "stl" | "ply" | "mesh" => "models",
        "png" | "jpeg" | "jpg" | "webp" | "bmp" | "gif" | "tga" | "tif" | "tiff" | "ico"
        | "dds" | "ktx" | "ktx2" | "hdr" | "exr" | "svg" | "avif" => "textures",
        "wscene" => "scenes",
        "wprefab" => "prefabs",
        "wgsl" | "glsl" | "vert" | "frag" | "hlsl" | "spv" => "shaders",
        "otf" | "ttf" | "woff" | "woff2" => "fonts",
        _ => "misc",
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Target<'a> {
    pub name: &'a str,
    pub compress: bool,
}
pub struct Router<'a> {
    packing: &'a Packing,
    rules: Vec<(Vec<Pattern>, Option<Target<'a>>)>,
}
impl<'a> Router<'a> {
    pub fn new(p: &'a Packing) -> Result<Self> {
        ensure!(
            p.mode != Mode::None || (p.default_pack.is_none() && p.rules.is_empty()),
            "packing mode none cannot specify routes"
        );
        if let Some(name) = &p.default_pack {
            super::paths::pack_name(name)?;
        }
        let mut rules = Vec::new();
        for r in &p.rules {
            let target = match &r.pack {
                Destination::Name(name) => {
                    super::paths::pack_name(name)?;
                    Some(Target {
                        name,
                        compress: r.compress.unwrap_or(true),
                    })
                }
                Destination::Loose(false) => {
                    ensure!(r.compress.is_none(), "compress requires a named pack");
                    None
                }
                Destination::Loose(true) => anyhow::bail!("pack must be a name or false"),
            };
            ensure!(
                !r.include.is_empty(),
                "packing rule requires include patterns"
            );
            let patterns = r
                .include
                .iter()
                .map(|pattern| {
                    ensure!(
                        !pattern.is_empty()
                            && !pattern.starts_with('/')
                            && !pattern.contains(['\\', ':'])
                            && !pattern.split('/').any(|p| matches!(p, "" | "." | "..")),
                        "invalid mod-relative pattern '{pattern}'"
                    );
                    Pattern::new(pattern)
                        .with_context(|| format!("invalid packing pattern '{pattern}'"))
                })
                .collect::<Result<_>>()?;
            rules.push((patterns, target));
        }
        Ok(Self { packing: p, rules })
    }
    pub(super) fn route(&self, owner: &str, path: &str) -> Option<Target<'a>> {
        if bootstrap(owner, path) || self.packing.mode == Mode::None {
            return None;
        }
        let options = MatchOptions {
            case_sensitive: true,
            require_literal_separator: true,
            require_literal_leading_dot: false,
        };
        for (patterns, dst) in &self.rules {
            if patterns.iter().any(|p| p.matches_with(path, options)) {
                return *dst;
            }
        }
        Some(Target {
            name: self
                .packing
                .default_pack
                .as_deref()
                .unwrap_or_else(|| default_pack(path)),
            compress: true,
        })
    }
}
