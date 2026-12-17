//! All callbacks run on UIKit's main thread. A replacement scene can reconnect
//! its Metal layer without booting a second game or duplicating the simulation.
use super::*;
use std::{
    cell::RefCell,
    ffi::{CStr, c_char, c_void},
    ptr::NonNull,
};
use whatever_engine::script::ipc::{TouchPhase, Viewport};
use whatever_platform::mobile::MetalWindow;

thread_local! {
    static PLAYER: RefCell<Option<Player>> = const { RefCell::new(None) };
}

fn with_player(f: impl FnOnce(&mut Player) -> Result<()>) -> bool {
    let result =
        PLAYER.with_borrow_mut(|slot| f(slot.as_mut().context("missing iPhone player")?));
    if let Err(e) = result {
        tracing::error!("iOS player: {e:#}");
        return false;
    }
    true
}

#[unsafe(no_mangle)]
/// # Safety
/// UIKit provides valid, nul-terminated filesystem paths and a live CAMetalLayer.
pub unsafe extern "C" fn whatever_ios_attach(
    game: *const c_char,
    data: *const c_char,
    layer: *mut c_void,
    width: u32,
    height: u32,
) -> bool {
    let start = || -> Result<()> {
        anyhow::ensure!(
            !game.is_null() && !data.is_null() && width > 0 && height > 0,
            "invalid game display"
        );
        let layer = NonNull::new(layer).context("missing Metal layer")?;
        let path = |p| PathBuf::from(unsafe { CStr::from_ptr(p) }.to_string_lossy().as_ref());
        PLAYER.with_borrow_mut(|slot| -> Result<()> {
            if slot.is_none() {
                *slot = Some(Player::load(path(game), path(data))?);
            }
            let window = unsafe { MetalWindow::new(layer, width, height) };
            slot.as_mut()
                .context("missing game")?
                .attach(NativePlatform::create_surface(window)?)
        })
    };
    if let Err(e) = start() {
        eprintln!("Whatever iOS startup: {e:#}");
        return false;
    }
    true
}

#[unsafe(no_mangle)]
extern "C" fn whatever_ios_viewport(
    width: u32,
    height: u32,
    scale: f32,
    refresh: f32,
    top: f32,
    right: f32,
    bottom: f32,
    left: f32,
) {
    with_player(|player| {
        let renderer = player.renderer.as_mut().context("missing display")?;
        if (width, height) != (renderer.ctx.config.width, renderer.ctx.config.height) {
            player.input.cancel(&player.simulation);
            renderer.resize(width, height);
        }
        let mut view = Viewport::native(width, height, scale, Some(refresh));
        view.insets = [top, right, bottom, left];
        player.input.set_viewport(&player.simulation, view);
        Ok(())
    });
}

#[unsafe(no_mangle)]
extern "C" fn whatever_ios_active(active: bool) {
    with_player(|p| {
        if let Ok(mut input) = p.simulation.shared.input.lock() {
            input.unfocused = !active;
        }
        if active {
            p.activate()
        } else {
            p.suspend()
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
extern "C" fn whatever_ios_detach() {
    with_player(|p| {
        p.suspend();
        p.renderer = None;
        Ok(())
    });
}

#[unsafe(no_mangle)]
extern "C" fn whatever_ios_touch(id: u32, phase: u8, x: f32, y: f32, pressure: f32) {
    let phase = match phase {
        0 => TouchPhase::Began,
        1 => TouchPhase::Moved,
        2 => TouchPhase::Ended,
        _ => TouchPhase::Cancelled,
    };
    with_player(|p| {
        if p.active {
            p.input
                .contact(&p.simulation, u64::from(id), [x, y], phase, pressure);
        }
        Ok(())
    });
}

#[unsafe(no_mangle)]
extern "C" fn whatever_ios_frame() -> bool {
    with_player(|p| {
        if !p.active {
            return Ok(());
        }
        poll_controllers(&p.simulation);
        anyhow::ensure!(p.draw()?, "game stopped");
        Ok(())
    })
}

fn poll_controllers(sim: &SimulationHandle) {
    use objc2_game_controller::GCController;
    // SAFETY: UIKit calls this on its main thread. The array retains the
    // controllers for this frame; no Objective-C object leaves this function.
    let devices = unsafe { GCController::controllers() };
    let mut readings = Vec::with_capacity(devices.count());
    for i in 0..devices.count() {
        let controller = devices.objectAtIndex(i);
        let key = (&*controller as *const GCController) as usize;
        // SAFETY: All reads are from the connected, retained extended profile.
        // Older profiles may lack the options button or clickable sticks.
        let (buttons, axes) = unsafe {
            let Some(pad) = controller.extendedGamepad() else {
                continue;
            };
            let dpad = pad.dpad();
            let left = pad.leftThumbstick();
            let right = pad.rightThumbstick();
            let held = [
                pad.buttonMenu().isPressed(),
                pad.buttonOptions().is_some_and(|b| b.isPressed()),
                pad.buttonA().isPressed(),
                pad.buttonB().isPressed(),
                pad.buttonX().isPressed(),
                pad.buttonY().isPressed(),
                dpad.up().isPressed(),
                dpad.down().isPressed(),
                dpad.left().isPressed(),
                dpad.right().isPressed(),
                pad.leftShoulder().isPressed(),
                pad.rightShoulder().isPressed(),
                pad.leftThumbstickButton().is_some_and(|b| b.isPressed()),
                pad.rightThumbstickButton().is_some_and(|b| b.isPressed()),
            ];
            let buttons = held
                .into_iter()
                .enumerate()
                .fold(0, |mask, (i, down)| mask | (u32::from(down) << i));
            (
                buttons,
                [
                    left.xAxis().value(),
                    left.yAxis().value(),
                    right.xAxis().value(),
                    right.yAxis().value(),
                    pad.leftTrigger().value(),
                    pad.rightTrigger().value(),
                ],
            )
        };
        readings.push((key, buttons, axes));
    }
    if let Ok(mut input) = sim.shared.input.lock() {
        input
            .controllers
            .retain_pads(|key| readings.iter().any(|r| r.0 == key));
        for (key, buttons, axes) in readings {
            input.controllers.update_pad(key, false, buttons, axes);
        }
    }
}
