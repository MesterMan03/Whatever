use anyhow::{Result, ensure};
use std::path::Path;
pub(super) fn portable(path: &str) -> Result<()> {
    ensure!(
        path.len() <= 4096 && path.split('/').count() <= 64,
        "pack path too long"
    );
    for part in path.split('/') {
        let base = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        ensure!(
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
                && !part.chars().any(char::is_control)
                && !matches!(
                    base.as_str(),
                    "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
                )
                && !base
                    .strip_prefix("COM")
                    .or_else(|| base.strip_prefix("LPT"))
                    .is_some_and(|s| matches!(s, "¹" | "²" | "³")
                        || (s.len() == 1 && s.as_bytes()[0].is_ascii_digit())),
            "non-portable pack path '{path}'"
        );
    }
    Ok(())
}
pub(super) fn pack_name(name: &str) -> Result<()> {
    ensure!(
        name.len() <= 128 && crate::sandbox::valid_storage_id(name),
        "invalid WPAK name '{name}'"
    );
    portable(name)
}
pub(super) fn walk(root: &Path, dir: &Path, result: &mut Vec<String>) -> Result<()> {
    for item in std::fs::read_dir(dir)? {
        let item = item?;
        let path = item.path();
        if [".git", ".whatever", "node_modules", "logs", ".DS_Store"]
            .iter()
            .any(|s| item.file_name() == *s)
        {
            continue;
        }
        let rel = path
            .strip_prefix(root)?
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("non-UTF-8 pack path"))?
            .replace(std::path::MAIN_SEPARATOR, "/");
        portable(&rel)?;
        let ty = item.file_type()?;
        ensure!(
            ty.is_dir() || ty.is_file(),
            "cannot pack link or special file: {rel}"
        );
        if ty.is_dir() {
            walk(root, &path, result)?;
        } else {
            result.push(rel);
        }
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Names(std::collections::BTreeMap<String, (String, bool)>);
impl Names {
    pub fn add(&mut self, path: &str) -> Result<()> {
        for end in path.match_indices('/').map(|(i, _)| i).chain([path.len()]) {
            let part = &path[..end];
            let dir = end < path.len();
            match self.0.entry(part.to_lowercase()) {
                std::collections::btree_map::Entry::Vacant(slot) => {
                    slot.insert((part.into(), dir));
                }
                std::collections::btree_map::Entry::Occupied(slot) => ensure!(
                    dir && slot.get().1 && slot.get().0 == part,
                    "conflicting pack path '{part}'"
                ),
            }
        }
        Ok(())
    }
}
