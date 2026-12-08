use gilrs::{Axis, Button, EventType, GamepadId, Gilrs, ff};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pad {
    id: String,
    xbox: bool,
    down: BTreeSet<&'static str>,
    pressed: BTreeSet<&'static str>,
    released: BTreeSet<&'static str>,
    left_stick: [f32; 2],
    right_stick: [f32; 2],
    left_trigger: f32,
    right_trigger: f32,
}

#[derive(Clone, Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControllerInput {
    pub pads: BTreeMap<usize, Pad>,
    connected: Vec<String>,
    disconnected: Vec<String>,
    pub keys_down: BTreeSet<String>,
    pub keys_up: BTreeSet<String>,
}
impl ControllerInput {
    /// Full reading from a native controller provider. Preserve edges until the simulation consumes them.
    #[cfg(target_vendor = "uwp")]
    pub(crate) fn update_console_pad(&mut self, present: bool, buttons: u32, axes: [f32; 6]) {
        if !present {
            if let Some(p) = self.pads.remove(&0) {
                self.disconnected.push(p.id);
            }
            return;
        }
        let p = self.pads.entry(0).or_insert_with(|| {
            let id = String::from("pad-1");
            self.connected.push(id.clone());
            Pad {
                id,
                xbox: true,
                ..Default::default()
            }
        });
        // Windows.Gaming.Input.GamepadButtons uses this order starting at bit zero.
        for (i, name) in [
            "start",
            "select",
            "south",
            "east",
            "west",
            "north",
            "dpadUp",
            "dpadDown",
            "dpadLeft",
            "dpadRight",
            "leftBumper",
            "rightBumper",
            "leftThumb",
            "rightThumb",
            "leftTrigger",
            "rightTrigger",
        ]
        .into_iter()
        .enumerate()
        {
            let held = match i {
                14 => axes[4] >= 0.25,
                15 => axes[5] >= 0.25,
                _ => buttons & (1 << i) != 0,
            };
            if held && p.down.insert(name) {
                p.pressed.insert(name);
            }
            if !held && p.down.remove(name) {
                p.released.insert(name);
            }
        }
        p.left_stick = [axes[0], axes[1]];
        p.right_stick = [axes[2], axes[3]];
        p.left_trigger = axes[4];
        p.right_trigger = axes[5];
    }
    #[cfg(test)]
    pub(crate) fn set_test_stick(&mut self, stick: [f32; 2]) {
        self.pads.entry(0).or_default().left_stick = stick;
    }
    pub fn take_tick(&mut self) -> Self {
        let snapshot = self.clone();
        self.connected.clear();
        self.disconnected.clear();
        self.keys_down.clear();
        self.keys_up.clear();
        for p in self.pads.values_mut() {
            p.pressed.clear();
            p.released.clear();
        }
        snapshot
    }
}
fn button(b: Button) -> Option<&'static str> {
    use Button::*;
    Some(match b {
        South => "south",
        East => "east",
        West => "west",
        North => "north",
        LeftTrigger => "leftBumper",
        RightTrigger => "rightBumper",
        LeftTrigger2 => "leftTrigger",
        RightTrigger2 => "rightTrigger",
        Start => "start",
        Select => "select",
        LeftThumb => "leftThumb",
        RightThumb => "rightThumb",
        DPadUp => "dpadUp",
        DPadDown => "dpadDown",
        DPadLeft => "dpadLeft",
        DPadRight => "dpadRight",
        _ => return None,
    })
}
pub(crate) struct Gamepads {
    backend: Option<Gilrs>,
    effects: HashMap<GamepadId, ff::Effect>,
    sequence: u64,
}
impl Gamepads {
    pub fn new() -> Self {
        let backend = Gilrs::new()
            .map_err(|e| tracing::warn!(%e,"controller input unavailable"))
            .ok();
        Self {
            backend,
            effects: Default::default(),
            sequence: 0,
        }
    }
    pub fn poll(&mut self, input: &mut ControllerInput, enabled: bool) {
        let Some(g) = &mut self.backend else { return };
        while let Some(event) = g.next_event() {
            let key = usize::from(event.id);
            if matches!(event.event, EventType::Disconnected) {
                if let Some(p) = input.pads.remove(&key) {
                    input.disconnected.push(p.id);
                }
                self.effects.remove(&event.id);
                continue;
            }
            if !g.gamepad(event.id).is_connected() {
                continue;
            }
            let p = input.pads.entry(key).or_insert_with(|| {
                self.sequence += 1;
                let id = format!("pad-{}", self.sequence);
                input.connected.push(id.clone());
                Pad {
                    id,
                    xbox: g
                        .gamepad(event.id)
                        .os_name()
                        .to_ascii_lowercase()
                        .contains("xbox")
                        || g.gamepad(event.id).vendor_id() == Some(0x045e),
                    ..Default::default()
                }
            });
            if !enabled {
                continue;
            }
            match event.event {
                EventType::ButtonPressed(b, _) => {
                    if let Some(b) = button(b)
                        && p.down.insert(b)
                    {
                        p.pressed.insert(b);
                    }
                }
                EventType::ButtonReleased(b, _) => {
                    if let Some(b) = button(b)
                        && p.down.remove(b)
                    {
                        p.released.insert(b);
                    }
                }
                EventType::ButtonChanged(Button::LeftTrigger2, v, _) => p.left_trigger = v,
                EventType::ButtonChanged(Button::RightTrigger2, v, _) => p.right_trigger = v,
                EventType::AxisChanged(axis, v, _) => match axis {
                    Axis::LeftStickX => p.left_stick[0] = v,
                    Axis::LeftStickY => p.left_stick[1] = v,
                    Axis::RightStickX => p.right_stick[0] = v,
                    Axis::RightStickY => p.right_stick[1] = v,
                    Axis::LeftZ => p.left_trigger = v.clamp(0., 1.),
                    Axis::RightZ => p.right_trigger = v.clamp(0., 1.),
                    _ => {}
                },
                _ => {}
            }
        }
        // Some backends enumerate devices present at startup without a connection event.
        for (id, device) in g.gamepads() {
            input.pads.entry(id.into()).or_insert_with(|| {
                self.sequence += 1;
                let id = format!("pad-{}", self.sequence);
                input.connected.push(id.clone());
                Pad {
                    id,
                    xbox: device.os_name().to_ascii_lowercase().contains("xbox")
                        || device.vendor_id() == Some(0x045e),
                    ..Default::default()
                }
            });
        }
        if !enabled {
            self.effects.clear();
            for p in input.pads.values_mut() {
                *p = Pad {
                    id: p.id.clone(),
                    xbox: p.xbox,
                    ..Default::default()
                };
            }
        }
    }
    pub fn rumble(&mut self, input: &ControllerInput, id: &str, low: f32, high: f32, ms: u32) {
        let Some(g) = self.backend.as_mut() else {
            return;
        };
        let Some((device, _)) = g
            .gamepads()
            .find(|(k, _)| input.pads.get(&usize::from(*k)).is_some_and(|p| p.id == id))
        else {
            return;
        };
        self.effects.remove(&device);
        if ms == 0 || (low <= 0. && high <= 0.) {
            return;
        }
        let time = ff::Ticks::from_ms(ms.min(5000));
        let magnitude = |v: f32| (v.clamp(0., 1.) * 65535.) as u16;
        let mut builder = ff::EffectBuilder::new();
        for kind in [
            ff::BaseEffectType::Strong {
                magnitude: magnitude(low),
            },
            ff::BaseEffectType::Weak {
                magnitude: magnitude(high),
            },
        ] {
            builder.add_effect(ff::BaseEffect {
                kind,
                scheduling: ff::Replay {
                    play_for: time,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        if let Ok(effect) = builder
            .gamepads(&[device])
            .repeat(ff::Repeat::For(time))
            .finish(g)
            && effect.play().is_ok()
        {
            self.effects.insert(device, effect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_expire_but_sticks_and_buttons_survive_until_disconnected() {
        let mut input = ControllerInput::default();
        input.connected.push("pad-1".into());
        input.keys_down.insert("Space".into());
        input.keys_up.insert("Space".into());
        let pad = input.pads.entry(0).or_default();
        pad.left_stick = [0.6, 0.0];
        pad.pressed.insert("south");
        pad.released.insert("south");
        pad.down.insert("east");
        let first = input.take_tick();
        let next = input.take_tick();
        assert!(
            first.pads[&0].pressed.contains("south") && first.pads[&0].released.contains("south")
        );
        assert!(!first.keys_down.is_empty() && !first.keys_up.is_empty());
        assert!(next.keys_down.is_empty() && next.keys_up.is_empty() && next.connected.is_empty());
        assert!(next.pads[&0].pressed.is_empty() && next.pads[&0].released.is_empty());
        assert!(next.pads[&0].down.contains("east"));
        assert_eq!(next.pads[&0].left_stick, [0.6, 0.0]);
    }
}
