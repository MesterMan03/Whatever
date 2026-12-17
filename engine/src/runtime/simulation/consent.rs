//! Desktop permissions are held by the native host, outside all mod save roots.
use crate::{mods::ModRegistry, sandbox};
use anyhow::{Context, Result, ensure};
#[cfg(not(target_os = "ios"))]
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};
use whatever_platform::{NativePlatform, Platform};
#[cfg(target_os = "ios")]
use whatever_script_vm::apple_hash::Sha256;

fn field(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

// Include loose and packed content (including mod.toml), then the actual
// executable modules after applying SDK imports, mixins and script caches.
fn checksum(
    registry: &ModRegistry,
    id: &str,
    entry: &str,
    modules: &BTreeMap<String, String>,
) -> Result<String> {
    let mut hash = Sha256::new();
    field(&mut hash, b"Whatever microphone v1");
    field(&mut hash, id.as_bytes());
    field(&mut hash, entry.as_bytes());
    let root = &registry
        .loaded(id)
        .context("unknown microphone owner")?
        .root;
    let paths = registry.content(id)?.paths(false)?;
    hash.update((paths.len() as u64).to_le_bytes());
    for name in paths {
        field(&mut hash, name.as_bytes());
        if let Some(files) = registry.packs.owners.get(id)
            && files.size(&name).is_some()
        {
            field(&mut hash, &files.read(&name)?);
        } else {
            let path = sandbox::resolve_contained(root, &name)?;
            let mut input = fs::File::open(path)?;
            let size = input.metadata()?.len();
            hash.update(size.to_le_bytes());
            ensure!(
                std::io::copy(&mut input, &mut hash)? == size,
                "mod changed during permission check"
            );
        }
    }
    for (name, code) in modules {
        field(&mut hash, name.as_bytes());
        field(&mut hash, code.as_bytes());
    }
    Ok(format!("{:x}", hash.finalize()))
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Decision {
    checksum: String,
    allow: bool,
}

fn decide(
    root: &Path,
    game: &str,
    id: &str,
    checksum: &str,
    ask: impl FnOnce() -> Option<bool>,
) -> Result<bool> {
    ensure!(
        sandbox::valid_storage_id(game) && sandbox::valid_storage_id(id),
        "invalid permission identity"
    );
    let dir = root.join("Whatever").join(".permissions").join(game);
    let path = dir.join(format!("{id}.microphone.json"));
    if let Ok(bytes) = fs::read(&path)
        && let Ok(saved) = serde_json::from_slice::<Decision>(&bytes)
        && saved.checksum == checksum
    {
        return Ok(saved.allow);
    }
    let Some(allow) = ask() else {
        return Ok(false);
    };
    fs::create_dir_all(dir)?;
    sandbox::atomic_write(
        &path,
        &serde_json::to_vec(&Decision {
            checksum: checksum.into(),
            allow,
        })?,
    )?;
    Ok(allow)
}

pub(super) fn authorize(
    registry: &ModRegistry,
    game: &str,
    id: &str,
    entry: &str,
    modules: &BTreeMap<String, String>,
) -> Result<bool> {
    let manifest = registry.get(id).context("unknown microphone owner")?;
    if !manifest.permissions.microphone || cfg!(target_vendor = "uwp") {
        return Ok(false);
    }
    let root = NativePlatform::local_data().context("missing local data directory")?;
    let sum = checksum(registry, id, entry, modules)?;
    let name: String = manifest
        .meta
        .name
        .chars()
        .filter(|c| c.is_alphanumeric() || " ._-".contains(*c))
        .take(60)
        .collect();
    decide(&root, game, id, &sum, || {
        whatever_platform::microphone_consent(&format!(
            "Allow microphone access for this mod?\n\nGame ID   {game}\nMod ID   {id}\nName   {name}\nSHA-256   {sum}\n\nThis mod can list inputs and record audio while the game is focused. Only allow mods you trust. Your decision is saved locally for this version."
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn manifest_asset_and_effective_module_updates_change_identity() -> Result<()> {
        use crate::{
            debug::DebugConfig,
            runtime::{LaunchOptions, LoadedGame},
        };
        use std::sync::{Arc, Mutex};
        let root = std::env::temp_dir().join(format!(
            "whatever-input-checksum-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let owner = root.join("mods/core");
        fs::create_dir_all(owner.join("assets"))?;
        fs::write(
            root.join("whatever.wproject"),
            "version = 1\nname = 'Example'\nid = 'example'\nmods = ['mods/core']\n",
        )?;
        let metadata = "[mod]\nid='core'\nname='Test'\nversion='1.0.0'\n";
        assert!(
            !toml::from_str::<crate::mods::ModManifest>(metadata)?
                .permissions
                .microphone
        );
        let declaration = format!("{metadata}[permissions]\nmicrophone=true\n");
        fs::write(owner.join("mod.toml"), &declaration)?;
        let log = Arc::new(Mutex::new(std::io::BufWriter::new(fs::File::create(
            root.join("test.log"),
        )?)));
        let game = LoadedGame::load(
            &LaunchOptions {
                project: Some(root.join("whatever.wproject")),
                ..Default::default()
            },
            &DebugConfig::from_args(&[]),
            &root,
            log,
        )?;
        assert!(
            game.registry
                .get("core")
                .context("core")?
                .permissions
                .microphone
        );
        let mut modules = BTreeMap::from([("index.js".into(), "one".into())]);
        let identity = |modules: &BTreeMap<String, String>| {
            checksum(&game.registry, "core", "index.js", modules)
        };
        let initial = identity(&modules)?;
        assert_eq!(initial, identity(&modules)?);
        modules.insert("index.js".into(), "two".into());
        let edited = identity(&modules)?;
        assert_ne!(initial, edited);
        fs::write(owner.join("assets/test.txt"), b"asset")?;
        let asset = identity(&modules)?;
        assert_ne!(edited, asset);
        fs::write(
            owner.join("mod.toml"),
            declaration.replace("1.0.0", "1.0.1"),
        )?;
        assert_ne!(asset, identity(&modules)?);
        drop(game);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn decisions_follow_game_owner_and_content() -> Result<()> {
        let root = std::env::temp_dir().join(format!(
            "whatever-consent-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        let same = || panic!("prompted twice");
        assert!(decide(&root, "demo", "a", "one", || Some(true))?);
        assert!(decide(&root, "demo", "a", "one", same)?);
        assert!(!decide(&root, "demo", "b", "one", || None)?);
        assert!(!decide(&root, "other", "a", "one", || None)?);
        assert!(!decide(&root, "demo", "a", "two", || None)?);
        assert!(!decide(&root, "demo", "a", "two", || Some(false))?);
        assert!(!decide(&root, "demo", "a", "two", same)?);
        assert!(decide(&root, "demo", "a", "three", || Some(true))?);
        assert!(decide(&root, "demo", "../a", "three", same).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
