use super::*;
use crate::{
    audio::AudioManager,
    debug::{DebugConfig, DebugLogger},
    mods::{GameMeta, LoadedMod, ModManifest, ModRegistry},
    runtime::LoadedGame,
    vfs::VfsError,
};
use std::{
    collections::BTreeMap,
    io::{BufWriter, Cursor, Read},
    sync::{Arc, Mutex},
};

// Bound expanded data as well as downloaded bytes and never extract to disk.
#[derive(Default)]
struct WebVfs(
    BTreeMap<String, BTreeMap<String, Vec<u8>>>,
    Option<crate::cooking::Assets>,
);
impl Vfs for WebVfs {
    fn cooking(&self) -> Option<&crate::cooking::Assets> {
        self.1.as_ref()
    }
    fn size(&self, p: &VfsPath) -> Option<u64> {
        Some(self.0.get(&p.mod_id)?.get(&p.path)?.len() as u64)
    }
    fn read(&self, p: &VfsPath) -> Result<Vec<u8>, VfsError> {
        self.0
            .get(&p.mod_id)
            .and_then(|files| files.get(&p.path))
            .cloned()
            .ok_or_else(|| VfsError::NotFound(p.as_string()))
    }
    fn exists(&self, p: &VfsPath) -> bool {
        self.0
            .get(&p.mod_id)
            .is_some_and(|files| files.contains_key(&p.path))
    }
    fn list(&self, owner: &str, prefix: &str) -> Result<Vec<String>, VfsError> {
        let prefix = prefix.trim_end_matches('/');
        Ok(self
            .0
            .get(owner)
            .into_iter()
            .flat_map(|f| f.keys())
            .filter(|p| {
                prefix.is_empty()
                    || p.strip_prefix(prefix)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .cloned()
            .collect())
    }
}

pub(crate) async fn load_web_bundle(
    bytes: Vec<u8>,
    loading: impl AsyncFn(&str, &str, usize, usize),
) -> Result<LoadedGame> {
    ensure!(bytes.len() as u64 <= MAX_EXPANDED, "web package too large");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    let mut remaining = MAX_EXPANDED;
    let mut vfs = WebVfs::default();
    let mut manifest = None;
    let count = zip.len();
    let mut last = web_time::Instant::now();
    for i in 0..count {
        let file = zip.by_index(i)?;
        let name = file.name().to_owned();
        if i == 0 || last.elapsed().as_millis() >= 16 {
            let item = name.rsplit('/').next().unwrap_or(&name);
            loading("Opening game content", item, i + 1, count).await;
            last = web_time::Instant::now();
        }
        ensure!(file.size() <= remaining, "web package too large");
        let mut data = Vec::new();
        file.take(remaining + 1).read_to_end(&mut data)?;
        remaining = remaining
            .checked_sub(data.len() as u64)
            .context("expanded web package too large")?;
        if name == "web.json" {
            ensure!(
                manifest
                    .replace(serde_json::from_slice::<Bundle>(&data)?)
                    .is_none(),
                "duplicate web manifest"
            );
            continue;
        }
        let (owner, path) = name
            .strip_prefix("assets/")
            .and_then(|s| s.split_once('/'))
            .context("invalid web package entry")?;
        crate::packing::portable(path)?;
        ensure!(
            crate::sandbox::valid_storage_id(owner),
            "invalid web mod id"
        );
        if matches!(
            path.rsplit('.')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str(),
            "ogg" | "wav" | "mp3"
        ) {
            AudioManager::prepare(&data)?;
        }
        ensure!(
            vfs.0
                .entry(owner.into())
                .or_default()
                .insert(path.into(), data)
                .is_none(),
            "duplicate asset {name}"
        );
    }
    let bundle = manifest.context("missing web manifest")?;
    ensure!(
        bundle.engine == env!("CARGO_PKG_VERSION"),
        "web package and player versions do not match"
    );
    ensure!(
        crate::sandbox::valid_storage_id(&bundle.id),
        "invalid web game ID"
    );
    let mut meta = GameMeta::default();
    meta.game.id = bundle.id.clone();
    meta.game.name = bundle.name;
    meta.game.version = bundle.version.clone();
    meta.game.tick_rate = bundle.tick_rate;
    let mut registry = ModRegistry::new();
    registry.build_number = Some(bundle.build_number);
    registry.game = Some((bundle.id, bundle.version));
    for web_mod in bundle.mods {
        let manifest: ModManifest = toml::from_str(&web_mod.manifest)?;
        let owner = &manifest.meta.id;
        ensure!(
            crate::sandbox::valid_storage_id(owner) && registry.get(owner).is_none(),
            "invalid or duplicate mod {owner}"
        );
        if let Some(script) = web_mod.script {
            registry.web_scripts.insert(owner.clone(), script);
        }
        registry.register(LoadedMod {
            manifest,
            root: Default::default(),
        });
    }
    ensure!(registry.get("core").is_some(), "missing core mod");
    vfs.1 = Some(crate::cooking::Assets::discover(&registry, &vfs)?);
    if let Some(assets) = vfs.cooking() {
        assets.startup_web(&vfs, &registry, &loading).await?;
    }
    Ok(LoadedGame {
        services: Default::default(),
        platform: Default::default(),
        mode: RuntimeMode::Client,
        network: Default::default(),
        meta,
        registry: Arc::new(registry),
        vfs: Arc::new(vfs),
        debug: DebugLogger::new(
            &DebugConfig::from_args(&[]),
            Arc::new(Mutex::new(BufWriter::new(std::io::sink()))),
        ),
    })
}
