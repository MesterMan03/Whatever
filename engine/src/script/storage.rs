use base64::Engine as _;
use whatever_platform::{NativePlatform, Platform};

/// The directory has already gone through the same containment check as reads.
fn list_regular_files(folder: &std::path::Path) -> anyhow::Result<Vec<String>> {
    let dir = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut files = Vec::new();
    for entry in dir {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && let Ok(name) = entry.file_name().into_string()
            && !name.contains(['\\', ':'])
        {
            files.push(name);
        }
    }
    files.sort_unstable();
    Ok(files)
}

/// Returns the root of a mod's persistent data directory.
pub fn mod_data_root(game_id: &str, mod_id: &str) -> anyhow::Result<std::path::PathBuf> {
    if !crate::sandbox::valid_storage_id(game_id) || !crate::sandbox::valid_storage_id(mod_id) {
        anyhow::bail!(
            "game and mod IDs must contain only lowercase letters, digits, underscores or hyphens"
        );
    }
    let local = NativePlatform::local_data();
    let base = local.ok_or_else(|| anyhow::anyhow!("could not determine local data directory"))?;
    Ok(base.join("Whatever").join(game_id).join(mod_id))
}

pub(crate) fn resolve_mod_data_path(
    game_id: &str,
    mod_id: &str,
    path: &str,
) -> anyhow::Result<std::path::PathBuf> {
    let root = mod_data_root(game_id, mod_id)?;
    std::fs::create_dir_all(&root)?;
    crate::sandbox::resolve_contained(&root, path)
}

pub(super) fn write(
    game_id: &str,
    mod_id: &str,
    path: &str,
    data_base64: &str,
    atomic: bool,
) -> anyhow::Result<()> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(data_base64)?;
    write_bytes(game_id, mod_id, path, &bytes, atomic)
}

pub(super) fn write_bytes(
    game_id: &str,
    mod_id: &str,
    path: &str,
    bytes: &[u8],
    atomic: bool,
) -> anyhow::Result<()> {
    let full_path = resolve_mod_data_path(game_id, mod_id, path)?;
    if let Some(parent) = full_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if atomic {
        crate::sandbox::atomic_write(&full_path, bytes)?;
    } else {
        std::fs::write(&full_path, bytes)?;
    }
    Ok(())
}

pub(super) fn read(game_id: &str, mod_id: &str, path: &str) -> anyhow::Result<String> {
    let full_path = resolve_mod_data_path(game_id, mod_id, path)?;
    let bytes = std::fs::read(&full_path)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

pub(super) fn list(game_id: &str, mod_id: &str, path: &str) -> anyhow::Result<String> {
    let folder = resolve_mod_data_path(game_id, mod_id, path)?;
    let names = list_regular_files(&folder)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&names)?))
}

pub(super) fn delete(game_id: &str, mod_id: &str, path: &str) -> anyhow::Result<()> {
    let full_path = resolve_mod_data_path(game_id, mod_id, path)?;
    std::fs::remove_file(&full_path)?;
    Ok(())
}
