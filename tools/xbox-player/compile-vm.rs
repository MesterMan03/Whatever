// Build input is fixed to the engine-owned guest. Never accept mod binaries here.
#[path = "../../script-vm/src/xbox_config.rs"]
mod settings;
use anyhow::Context;
use std::path::PathBuf;
fn main() -> anyhow::Result<()> {
    let path = PathBuf::from(std::env::args_os().nth(1).context("missing output file")?);
    let engine = wasmtime::Engine::new(&settings::config()?)?;
    let image = engine.precompile_module(whatever_script_vm::EmbeddedRuntime::bundled_bytes())?;
    if std::fs::read(&path).ok().as_deref() != Some(image.as_slice()) {
        std::fs::create_dir_all(path.parent().context("output directory")?)?;
        std::fs::write(path, image)?;
    }
    Ok(())
}
