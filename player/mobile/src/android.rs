use super::*;
use std::{collections::HashMap, time::Duration};
use winit::platform::android::activity::{
    AndroidApp, InputStatus, MainEvent, PollEvent,
    input::{Axis, InputEvent, KeyAction, Keycode, Source},
};

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let start = || -> Result<()> {
        let local = app
            .internal_data_path()
            .context("missing private app directory")?;
        let root = local.join("Game");
        let assets = app.asset_manager();
        let requested = match assets.open(c"script-vm") {
            Some(mut asset) => std::str::from_utf8(asset.buffer()?)?.parse()?,
            None => whatever_engine::project::ScriptVm::Wasm,
        };
        // The pinned JSC build has 16 KB ELF alignment, but its allocator
        // still protects 4 KB pages. Check before the first context is created.
        unsafe extern "C" {
            fn getpagesize() -> std::ffi::c_int;
        }
        let page_size = unsafe { getpagesize() };
        let vm = if requested == whatever_engine::project::ScriptVm::JscTrusted && page_size != 4096
        {
            whatever_engine::project::ScriptVm::Wasm
        } else {
            requested
        };
        whatever_engine::project::set_android_script_vm(vm)?;
        let mut archive = assets.open(c"game.zip").context("missing game.zip")?;
        let mut identity = assets.open(c"game.sha256").context("missing game.sha256")?;
        let marker = root.join(".installed");
        if std::fs::read(&marker).ok().as_deref() != Some(identity.buffer()?) {
            // The archive is a read-only APK asset. Only replace our private, disposable game copy.
            let stage = local.join("Game.install");
            if stage.exists() {
                std::fs::remove_dir_all(&stage)?;
            }
            std::fs::create_dir_all(&stage)?;
            zip::ZipArchive::new(std::io::Cursor::new(archive.buffer()?))?.extract(&stage)?;
            std::fs::write(stage.join(".installed"), identity.buffer()?)?;
            if root.exists() {
                std::fs::remove_dir_all(&root)?;
            }
            std::fs::rename(stage, &root)?;
        }
        let player = Player::load(root, local)?;
        if requested != vm {
            tracing::warn!(
                page_size,
                "Using the bundled QuickJS fallback for this Android page size"
            );
        }
        Android {
            player,
            resumed: false,
            focused: false,
            pads: HashMap::new(),
            check_devices: Instant::now(),
        }
        .run(&app)
    };
    if let Err(e) = start() {
        eprintln!("Whatever Android player: {e:#}");
    }
}

// Read the NativeActivity queue before any motion events are translated into
// window touches. The NDK delivers analog axes and digital buttons separately.
struct Android {
    player: Player,
    resumed: bool,
    focused: bool,
    pads: HashMap<i32, Reading>,
    check_devices: Instant,
}

impl Android {
    fn run(&mut self, app: &AndroidApp) -> Result<()> {
        loop {
            let timeout = self.player.active.then(|| {
                self.player
                    .scene
                    .clock
                    .deadline()
                    .map_or(Duration::ZERO, |t| {
                        t.saturating_duration_since(Instant::now())
                    })
            });
            let mut keep = Ok(true);
            app.poll_events(timeout, |event| {
                if let PollEvent::Main(main) = event {
                    keep = self.event(app, main);
                }
            });
            if !keep? {
                return Ok(());
            }
            if self.player.active {
                if !self.pads.is_empty() && Instant::now() >= self.check_devices {
                    self.check_devices = Instant::now() + Duration::from_secs(1);
                    if let Ok(ids) = device_ids(app) {
                        self.pads.retain(|id, _| ids.contains(id));
                        if let Ok(mut input) = self.player.simulation.shared.input.lock() {
                            input
                                .controllers
                                .retain_pads(|key| self.pads.contains_key(&(key as i32)));
                        }
                    }
                }
                if !self.player.draw()? {
                    return Ok(());
                }
            }
        }
    }

    fn resize(&mut self, app: &AndroidApp) {
        let (Some(window), Some(renderer)) = (app.native_window(), self.player.renderer.as_mut())
        else {
            return;
        };
        let (w, h) = (window.width(), window.height());
        if w <= 0 || h <= 0 {
            return;
        }
        let (w, h) = (w as u32, h as u32);
        if (w, h) != (renderer.ctx.config.width, renderer.ctx.config.height) {
            renderer.resize(w, h);
        }
        self.player.input.resize(&self.player.simulation, app, w, h);
    }

    fn event(&mut self, app: &AndroidApp, event: MainEvent<'_>) -> Result<bool> {
        match event {
            MainEvent::Destroy => return Ok(false),
            MainEvent::InputAvailable => {
                let mut events = app.input_events_iter()?;
                while events.next(|event| self.input(event)) {}
                return Ok(true);
            }
            MainEvent::InitWindow { .. } => {
                if let Some(window) = app.native_window() {
                    self.player
                        .attach(NativePlatform::create_surface(window)?)?;
                    self.resize(app);
                }
            }
            MainEvent::TerminateWindow { .. } => self.player.renderer = None,
            MainEvent::WindowResized { .. }
            | MainEvent::ConfigChanged { .. }
            | MainEvent::ContentRectChanged { .. }
            | MainEvent::InsetsChanged { .. } => self.resize(app),
            MainEvent::GainedFocus => self.focused = true,
            MainEvent::LostFocus => self.focused = false,
            MainEvent::Resume { .. } => self.resumed = true,
            MainEvent::Pause => self.resumed = false,
            _ => return Ok(true),
        }
        let active = self.focused && self.resumed && self.player.renderer.is_some();
        if active != self.player.active {
            if let Ok(mut input) = self.player.simulation.shared.input.lock() {
                input.unfocused = !active;
            }
            if active {
                self.player.activate();
            } else {
                self.pads.clear();
                self.player.suspend();
            }
        }
        Ok(true)
    }

    fn input(&mut self, event: &InputEvent<'_>) -> InputStatus {
        use InputStatus::{Handled, Unhandled};
        if !self.player.active {
            return Unhandled;
        }
        let sim = &self.player.simulation;
        let (id, pad) = match event {
            InputEvent::MotionEvent(e)
                if matches!(
                    e.source(),
                    Source::Touchscreen | Source::Stylus | Source::BluetoothStylus
                ) =>
            {
                self.player.input.touch(sim, e);
                return Handled;
            }
            InputEvent::MotionEvent(e)
                if matches!(e.source(), Source::Joystick | Source::Gamepad)
                    && e.pointer_count() > 0 =>
            {
                let id = e.device_id();
                let pad = self.pads.entry(id).or_default();
                let pointer = e.pointer_at_index(0);
                pad.motion(|axis| pointer.axis_value(axis));
                (id, pad)
            }
            InputEvent::KeyEvent(e)
                if matches!(
                    e.source(),
                    Source::Gamepad | Source::Joystick | Source::Dpad
                ) =>
            {
                let Some(bit) = button(e.key_code()) else {
                    return Unhandled;
                };
                let id = e.device_id();
                let pad = self.pads.entry(id).or_default();
                match e.action() {
                    KeyAction::Down => pad.keys |= bit,
                    KeyAction::Up => pad.keys &= !bit,
                    _ => return Unhandled,
                }
                (id, pad)
            }
            _ => return Unhandled,
        };
        let mut axes = pad.axes;
        for i in 0..2 {
            if pad.keys & (1 << (14 + i)) != 0 && axes[4 + i] == 0. {
                axes[4 + i] = 1.;
            }
        }
        if let Ok(mut input) = sim.shared.input.lock() {
            input
                .controllers
                .update_pad(id as usize, false, pad.keys | pad.hat, axes);
        }
        Handled
    }
}

#[derive(Default)]
struct Reading {
    keys: u32,
    hat: u32,
    axes: [f32; 6],
}
impl Reading {
    fn motion(&mut self, axis: impl Fn(Axis) -> f32) {
        use Axis::*;
        let (x, y) = (axis(HatX), axis(HatY));
        self.hat = u32::from(y < -0.5) << 6
            | u32::from(y > 0.5) << 7
            | u32::from(x < -0.5) << 8
            | u32::from(x > 0.5) << 9;
        let (z, rz) = (axis(Z), axis(Rz));
        let (right_x, right_y) = if z == 0. && rz == 0. {
            (axis(Rx), axis(Ry))
        } else {
            (z, rz)
        };
        self.axes = [
            axis(X),
            -axis(Y),
            right_x,
            -right_y,
            axis(Ltrigger).max(axis(Brake)),
            axis(Rtrigger).max(axis(Gas)),
        ];
    }
}

fn button(key: Keycode) -> Option<u32> {
    use Keycode::*;
    [
        ButtonStart,
        ButtonSelect,
        ButtonA,
        ButtonB,
        ButtonX,
        ButtonY,
        DpadUp,
        DpadDown,
        DpadLeft,
        DpadRight,
        ButtonL1,
        ButtonR1,
        ButtonThumbl,
        ButtonThumbr,
        ButtonL2,
        ButtonR2,
    ]
    .iter()
    .position(|k| *k == key)
    .map(|i| 1 << i)
}

// A controller can disappear with a button held. NativeActivity has no removal
// event. Only query the device list while a pad is in use, outside the input lock.
fn device_ids(app: &AndroidApp) -> jni::errors::Result<Vec<i32>> {
    use jni::{JavaVM, objects::JIntArray};
    // SAFETY: AndroidApp owns the VM reference and android_main is attached.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }?;
    let mut env = vm.get_env()?;
    let result = env.with_local_frame(8, |env| {
        let ids = JIntArray::from(
            env.call_static_method("android/view/InputDevice", "getDeviceIds", "()[I", &[])?
                .l()?,
        );
        let mut values = vec![0; env.get_array_length(&ids)? as usize];
        env.get_int_array_region(&ids, 0, &mut values)?;
        Ok(values)
    });
    if result.is_err() && env.exception_check()? {
        env.exception_clear()?;
    }
    result
}
