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
    #[serde(serialize_with = "script_pads")]
    pub pads: BTreeMap<usize, Pad>,
    connected: Vec<String>,
    disconnected: Vec<String>,
    pub keys_down: BTreeSet<String>,
    pub keys_up: BTreeSet<String>,
    #[serde(skip)]
    next_pad: u64,
}

// Native keys can be object addresses. Only expose the logical device IDs to mods.
fn script_pads<S: serde::Serializer>(
    pads: &BTreeMap<usize, Pad>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(pads.values().map(|pad| (&pad.id, pad)))
}

impl ControllerInput {
    pub fn has_button_press(&self) -> bool {
        !self.keys_down.is_empty() || self.pads.values().any(|pad| !pad.pressed.is_empty())
    }

    /// Full reading from a native controller provider. Preserve edges until the simulation consumes them.
    pub fn update_console_pad(&mut self, present: bool, buttons: u32, axes: [f32; 6]) {
        if !present {
            self.retain_pads(|_| false);
            return;
        }
        self.update_pad(0, true, buttons, axes);
    }

    pub fn retain_pads(&mut self, mut connected: impl FnMut(usize) -> bool) {
        self.pads.retain(|&key, pad| {
            if connected(key) {
                return true;
            }
            self.disconnected.push(pad.id.clone());
            false
        });
    }

    /// Native device handles stay private. Script IDs are stable until disconnect.
    pub fn update_pad(&mut self, key: usize, xbox: bool, buttons: u32, axes: [f32; 6]) {
        let p = self.pads.entry(key).or_insert_with(|| {
            self.next_pad += 1;
            let id = format!("pad-{}", self.next_pad);
            self.connected.push(id.clone());
            Pad {
                id,
                xbox,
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
    fn mobile_readings_keep_short_taps_and_drop_only_the_disconnected_device() {
        let mut input = ControllerInput::default();
        let axes = [-0.75, 0.5, 0.2, -0.5, 0.3, 0.1];
        input.update_pad(42, false, 1 << 2 | 1 << 6, axes);
        input.update_pad(42, false, 1 << 6, axes);
        input.update_pad(17, false, 1 << 0, [0.; 6]);
        let frame = input.take_tick();
        assert_eq!(frame.connected, ["pad-1", "pad-2"]);
        let first = &frame.pads[&42];
        assert!(first.pressed.contains("south") && first.released.contains("south"));
        assert!(first.down.contains("dpadUp") && first.down.contains("leftTrigger"));
        assert!(!first.down.contains("rightTrigger"));
        assert_eq!(first.left_stick, [-0.75, 0.5]);
        assert_eq!(first.right_stick, [0.2, -0.5]);
        input.retain_pads(|key| key == 17);
        let next = input.take_tick();
        assert_eq!(next.disconnected, ["pad-1"]);
        assert_eq!(next.pads.len(), 1);
        assert!(next.pads[&17].down.contains("start"));
        assert!(next.pads[&17].pressed.is_empty());
        input.update_pad(42, false, 0, [0.; 6]);
        assert_eq!(input.take_tick().connected, ["pad-3"]);
    }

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
