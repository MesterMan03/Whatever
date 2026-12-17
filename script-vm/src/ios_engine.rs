//! Both the kit compiler and the iOS interpreter must use identical settings.
use wasmtime::{Config, Engine};

pub fn engine() -> anyhow::Result<Engine> {
    let mut config = Config::new();
    config.target("pulley64")?;
    config
        .signals_based_traps(false)
        .memory_reservation(64 << 20)
        .memory_guard_size(0)
        .memory_init_cow(false)
        .consume_fuel(true)
        .max_wasm_stack(1024 * 1024);
    Ok(Engine::new(&config)?)
}
