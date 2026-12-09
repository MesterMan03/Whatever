use anyhow::Context;
use std::{collections::BTreeMap, path::PathBuf};
use whatever_script_vm::{EmbeddedRuntime, SourceCacheKey};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let source = PathBuf::from(args.next().context("missing probe TypeScript path")?);
    let out = PathBuf::from(args.next().context("missing output cache path")?);
    let files = BTreeMap::from([("scripts/index.ts".into(), std::fs::read_to_string(source)?)]);
    let key = SourceCacheKey::new("xbox_probe", &files);
    if key.read(&out).is_none() {
        key.write(
            &out,
            &EmbeddedRuntime::bundled()?.compile("xbox_probe", &files)?,
        )?;
    }
    Ok(())
}
