#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    target_vendor = "uwp",
    target_arch = "wasm32"
)))]
#[path = "desktop_gamepads.rs"]
mod desktop;
#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    target_vendor = "uwp",
    target_arch = "wasm32"
)))]
pub use desktop::Gamepads;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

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
    pub fn has_button_press(&self) -> bool {
        !self.keys_down.is_empty() || self.pads.values().any(|pad| !pad.pressed.is_empty())
    }

    /// Full reading from a native controller provider. Preserve edges until the simulation consumes them.
    pub fn update_console_pad(&mut self, present: bool, buttons: u32, axes: [f32; 6]) {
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
