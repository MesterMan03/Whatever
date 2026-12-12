//! Exercise the editor-built package (or the shipped example in native CI)
//! through real client ticks without a display or physical input or audio devices.
use super::*;
use crate::{debug::DebugConfig, runtime::LaunchOptions};
use anyhow::{Result, ensure};
use std::path::PathBuf;

fn check_hud(sim: &mut Simulation, expected: &str, step: &str, report: &mut String) -> Result<()> {
    for _ in 0..3 {
        sim.tick();
        ensure!(!sim.stopped(), "Stopped at {step}: {:?}", sim.fatal_error);
    }
    let hud = sim
        .world
        .text_renderers
        .values()
        .find(|t| t.text.starts_with("COINWATCH"))
        .with_context(|| format!("Missing Coinwatch HUD at {step}"))?;
    ensure!(
        hud.text.contains(expected),
        "{step} expected {expected}, got {}",
        hud.text
    );
    report.push_str(&format!("{step} → {expected}\n"));
    Ok(())
}

#[test]
#[ignore = "runs the full embedded client VM"]
fn studio_client_controls() -> Result<()> {
    let out = std::env::var_os("WHATEVER_STUDIO_EVIDENCE").map(PathBuf::from);
    let game = std::env::var_os("WHATEVER_STUDIO_GAME").map(PathBuf::from);
    let (game_root, package, log, pulse, prism) = match (&out, game) {
        (Some(dir), Some(game)) => (
            game,
            dir.join("pulse_lab.wmod"),
            std::fs::File::create(dir.join("client.log"))?,
            "PULSE / PROJECTILE",
            "PRISM / HITSCAN",
        ),
        (None, None) => {
            let games = crate::development_root().join("games");
            (
                games.join("coinwatch"),
                games.join("coinwatch_prism"),
                whatever_platform::tooling::null_file()?,
                "PULSE  /  ",
                "PRISM  /  ",
            )
        }
        _ => anyhow::bail!("Studio requires both a packed game and an evidence directory"),
    };
    let writer = Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(log)));
    let game = LoadedGame::load(
        &LaunchOptions {
            project: Some(game_root.join("whatever.wproject")),
            user_mods: vec![package],
            mode: Some(RuntimeMode::Client),
            ..Default::default()
        },
        &DebugConfig::from_args(&[]),
        &game_root,
        writer,
    )?;
    let shared = Arc::new(Shared::default());
    let (_tx, rx) = mpsc::channel();
    let mut sim = Simulation::with_audio(game, shared.clone(), rx, AudioManager::headless())?;
    let input = || {
        shared
            .input
            .lock()
            .map_err(|_| anyhow::anyhow!("Input lock poisoned"))
    };
    let projectiles = |s: &Simulation| {
        s.world
            .tags
            .values()
            .filter(|tags| tags.iter().any(|t| t == "projectile"))
            .count()
    };
    let fire = || -> Result<()> {
        let mut i = input()?;
        i.mouse_captured = true;
        i.mouse_buttons_pressed.push("Left".into());
        Ok(())
    };
    let mut report = String::new();
    check_hud(&mut sim, pulse, "Initial HUD", &mut report)?;
    ensure!(sim.main_camera.is_some(), "No active camera");
    input()?.update_keys(vec!["KeyQ".into()]);
    check_hud(&mut sim, prism, "Press Q", &mut report)?;
    check_hud(&mut sim, prism, "Keep Q held", &mut report)?;
    input()?.update_keys(vec![]);
    fire()?;
    check_hud(&mut sim, prism, "Release Q and click", &mut report)?;
    ensure!(projectiles(&sim) == 0, "Instant shot spawned a projectile");
    report.push_str("Instant shot → no projectile entities\n");
    for _ in 0..18 {
        sim.tick();
    }
    let pad = |buttons| -> Result<()> {
        input()?
            .controllers
            .update_console_pad(true, buttons, [0.; 6]);
        Ok(())
    };
    pad(0)?;
    check_hud(&mut sim, prism, "Connect controller", &mut report)?;
    pad(1 << 4)?;
    check_hud(&mut sim, pulse, "Press west", &mut report)?;
    check_hud(&mut sim, pulse, "Keep west held", &mut report)?;
    pad(0)?;
    fire()?;
    check_hud(&mut sim, pulse, "Release west and click", &mut report)?;
    ensure!(
        projectiles(&sim) == 1,
        "Projectile mode should spawn one projectile"
    );
    report.push_str("Projectile shot → one projectile entity\n");
    if let Some(dir) = out {
        std::fs::write(dir.join("client-input.txt"), report)?;
    }
    Ok(())
}
