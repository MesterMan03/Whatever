pub(crate) use super::index::portable;
pub(super) use super::index::{Names, pack_name};
use anyhow::{Result, ensure};
use std::path::Path;
pub(crate) fn walk(root: &Path, dir: &Path, result: &mut Vec<String>) -> Result<()> {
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
