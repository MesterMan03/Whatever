//! Keep Cranelift and its hashing dependencies on the kit builder.
#[path = "../script-vm/src/ios_engine.rs"]
mod ios_engine;

fn main() -> anyhow::Result<()> {
    let engine = ios_engine::engine()?;
    let guest = whatever_script_vm::EmbeddedRuntime::bundled_bytes();
    let image = engine.precompile_module(guest)?;
    // SAFETY: these bytes were just produced by this engine in this process.
    unsafe { wasmtime::Module::deserialize(&engine, &image) }?;
    let output =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../runtime/dist/ios-guest.cwasm");
    std::fs::write(output, image)?;
    Ok(())
}
