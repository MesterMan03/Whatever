use super::{ControllerInput, Pad};
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs, ff};
use std::collections::HashMap;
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
pub struct Gamepads {
    backend: Option<Gilrs>,
    effects: HashMap<GamepadId, ff::Effect>,
    sequence: u64,
}
impl Default for Gamepads {
    fn default() -> Self {
        let backend = Gilrs::new()
            .map_err(|e| tracing::warn!(%e,"controller input unavailable"))
            .ok();
        Self {
            backend,
            effects: Default::default(),
            sequence: 0,
        }
    }
}
impl Gamepads {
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
