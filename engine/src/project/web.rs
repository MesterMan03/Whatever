//! Browser packages are snapshots of the resolved client VFS, in dependency
//! order. No project paths, installed user mods, or native executables.
use crate::{
    mods::GameMeta,
    runtime::RuntimeMode,
    script::ScriptPackage,
    vfs::{Vfs, VfsPath},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

const MAX_EXPANDED: u64 = 512 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Bundle {
    engine: String,
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    build_number: u32,
    tick_rate: f64,
    mods: Vec<WebMod>,
}
#[derive(Serialize, Deserialize)]
struct WebMod {
    manifest: String,
    script: Option<ScriptPackage>,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn write_web_bundle(project: &super::Project, output: &std::path::Path) -> Result<()> {
    use std::{
        fs,
        io::{BufWriter, Write},
    };
    use zip::{ZipWriter, write::SimpleFileOptions};
    ensure!(
        !project.build.encrypt_packs && project.build.password.is_none(),
        "web packages cannot contain password-protected packs"
    );
    let project = project.for_build()?;
    let (registry, vfs) = project.registry(RuntimeMode::Client)?;
    let mut bundle = Bundle {
        engine: env!("CARGO_PKG_VERSION").into(),
        id: project.game_id(),
        name: project.name.clone(),
        version: project.build.version.clone(),
        build_number: project.build_number(),
        tick_rate: GameMeta::default().game.tick_rate,
        mods: Vec::new(),
    };
    let mut remaining = MAX_EXPANDED;
    let mut zip = ZipWriter::new(BufWriter::new(fs::File::create_new(output)?));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for loaded in registry.iter() {
        let owner = &loaded.manifest.meta.id;
        let meta = loaded.root.join("meta.toml");
        if owner == "core" && meta.is_file() {
            bundle.tick_rate = toml::from_str::<GameMeta>(&fs::read_to_string(meta)?)?
                .game
                .tick_rate;
        }
        let script = if loaded
            .manifest
            .script
            .as_ref()
            .and_then(|s| s.entry_for(RuntimeMode::Client))
            .is_some()
        {
            Some(
                crate::script::compile_with_packs(&registry, owner, false, None)
                    .with_context(|| format!("compiling {owner} for the web player"))?,
            )
        } else {
            None
        };
        bundle.mods.push(WebMod {
            manifest: fs::read_to_string(loaded.root.join("mod.toml"))?,
            script,
        });
        let mut files = vfs.list(owner, "")?;
        files.sort();
        for path in files {
            if path.split('/').any(|p| {
                matches!(
                    p,
                    ".git" | ".whatever" | "node_modules" | ".local" | "logs" | ".DS_Store"
                )
            }) {
                continue;
            }
            crate::packing::portable(&path)?;
            zip.start_file(format!("assets/{owner}/{path}"), options)?;
            let data = vfs.read(&VfsPath {
                mod_id: owner.clone(),
                path,
            })?;
            remaining = remaining
                .checked_sub(data.len() as u64)
                .context("expanded web package exceeds 512 MiB")?;
            zip.write_all(&data)?;
        }
    }
    zip.start_file("web.json", options)?;
    let data = serde_json::to_vec(&bundle)?;
    ensure!(
        data.len() as u64 <= remaining,
        "expanded web package exceeds 512 MiB"
    );
    zip.write_all(&data)?;
    zip.finish()?.flush()?;
    ensure!(
        fs::metadata(output)?.len() <= MAX_EXPANDED,
        "compressed web package exceeds 512 MiB"
    );
    Ok(())
}

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
pub(crate) use browser::load_web_bundle;
