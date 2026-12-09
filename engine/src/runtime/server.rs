use super::{LoadedGame, SimulationHandle};
use std::sync::atomic::Ordering;
use whatever_platform::{NativePlatform, Platform};
pub fn run_server(game: LoadedGame) -> anyhow::Result<()> {
    let mut simulation = SimulationHandle::spawn(game)?;
    simulation.ready();
    let commands = simulation.commands.clone();
    std::thread::Builder::new()
        .name("whatever-server-stdin".into())
        .spawn(move || {
            use std::io::BufRead;
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if !line.trim().is_empty() {
                    let _ = commands.send(super::bridge::RuntimeCommand::ConsoleInput(line));
                }
            }
        })?;
    tracing::info!("headless server running; type help for commands, Ctrl+C or quit to stop");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let signal_result = runtime.block_on(async {
        tokio::select! {
            result = NativePlatform::shutdown_signal() => result,
            () = async {
                while !simulation.is_finished() && !simulation.shared.stop.load(Ordering::Relaxed) {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            } => Ok(()),
        }
    });
    let shutdown_result = simulation.shutdown();
    signal_result?;
    shutdown_result
}
