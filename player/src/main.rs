use anyhow::Context;
use std::env;
use std::sync::{Arc, Mutex};
mod desktop;
use desktop::ClientBootstrap;
use whatever_engine::{debug::DebugConfig, logging, runtime};
use winit::event_loop::EventLoop;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = env::args().collect();
    let debug_config = DebugConfig::from_args(&args);
    let cwd = runtime::installation_root()?;

    let options = runtime::LaunchOptions::parse(&args)?;

    let log_mirror = Arc::new(Mutex::new(Vec::new()));
    let log_writer = logging::init(&cwd, Arc::clone(&log_mirror))?;

    use whatever_engine::packing::{PackPassword, PasswordRequired, UnlockFailed};
    let stdin = args.iter().any(|arg| arg == "--password-stdin");
    // With an explicit pipe, consume the secret even for a plain game. It must
    // never fall through to the headless console as a command.
    let password = stdin.then(PackPassword::from_stdin).transpose()?;
    let mut source = runtime::GameSource::open(&options, &cwd)?;
    let mode = source.mode;
    let name = source.meta.game.name.clone();
    let load = move |progress: runtime::StartupProgress,
                     window: Option<&whatever_engine::packing::PromptWindow>| {
        let mut password = password;
        loop {
            match source.load(
                &debug_config,
                log_writer.clone(),
                password.as_ref(),
                &progress,
            ) {
                Ok(game) => return Ok(game),
                Err(e) if !stdin && (e.is::<PasswordRequired>() || e.is::<UnlockFailed>()) => {
                    progress.set("Waiting for the build password");
                    password = Some(PackPassword::prompt_for_window(password.is_some(), window)?);
                }
                Err(e) => return Err(e),
            }
        }
    };
    if mode == runtime::RuntimeMode::Server {
        return runtime::run_server(load(Default::default(), None)?);
    }
    let mut client = ClientBootstrap::new(name, log_mirror, move |progress, window| {
        load(progress, Some(&window))
    });
    let event_loop = EventLoop::new().context("create event loop")?;
    event_loop.run_app(&mut client).context("event loop")?;
    client.finish()
}
