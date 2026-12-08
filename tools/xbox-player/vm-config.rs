// Shared settings keep the PC-built engine image compatible with its Xbox host.
// Select baseline x64 explicitly so PC-specific CPU features never enter the image.
pub fn config() -> anyhow::Result<wasmtime::Config> {
    let mut config = wasmtime::Config::new();
    config.target("x86_64-uwp-windows-msvc")?;
    config.consume_fuel(true);
    config.max_wasm_stack(1024 * 1024);
    config.signals_based_traps(false);
    config.memory_reservation(0);
    config.memory_guard_size(0);
    Ok(config)
}
