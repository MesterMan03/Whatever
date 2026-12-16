use serde::Deserialize;
use wasm_bindgen::prelude::*;
use whatever_engine::{
    runtime::RuntimeInput,
    script::ipc::{InputMode, PointerInput, TouchInput, Viewport},
};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = WhateverWeb)]
    pub fn rumble(low: f32, high: f32, duration: u32);
}

#[derive(Deserialize)]
pub struct Frame {
    keys: Vec<String>,
    pressed: Vec<String>,
    released: Vec<String>,
    buttons: Vec<String>,
    down: Vec<String>,
    up: Vec<String>,
    motion: [f32; 2],
    captured: bool,
    focused: bool,
    pointer: PointerInput,
    touches: Vec<TouchInput>,
    viewport: Viewport,
    pad: Option<(u32, [f32; 6])>,
}

impl Frame {
    // Reserve the same two function keys as the desktop player. While the
    // console is open, route text and navigation to egui, never to the mod.
    pub fn engine_input(
        &mut self,
        console: &mut whatever_engine::console::DevConsole,
        overlay: &mut bool,
        height: u32,
    ) -> Vec<egui::Event> {
        use egui::{Event, Key, Modifiers, PointerButton};
        let was_open = console.is_open;
        for code in &self.pressed {
            match code.as_str() {
                "F1" => *overlay = !*overlay,
                "F2" => console.toggle(),
                "Escape" if console.is_open => console.escape(),
                _ => {}
            }
        }
        let mut events = Vec::new();
        if was_open && console.is_open {
            let modifiers = Modifiers {
                shift: self.keys.iter().any(|k| k.starts_with("Shift")),
                ctrl: self.keys.iter().any(|k| k.starts_with("Control")),
                command: self.keys.iter().any(|k| k.starts_with("Control")),
                ..Default::default()
            };
            for (keys, pressed) in [(&self.pressed, true), (&self.released, false)] {
                for name in keys {
                    let Some(key) = Key::from_name(name.strip_prefix("Key").unwrap_or(name)) else {
                        continue;
                    };
                    if matches!(key, Key::F1 | Key::F2 | Key::Escape) {
                        continue;
                    }
                    events.push(Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                }
            }
            if !self.pointer.text.is_empty() {
                events.push(Event::Text(std::mem::take(&mut self.pointer.text)));
            }
            if self.pointer.inside {
                let scale = height as f32 / 720.;
                let pos = egui::pos2(self.pointer.x * scale, self.pointer.y * scale);
                events.push(Event::PointerMoved(pos));
                for (fired, pressed) in
                    [(self.pointer.pressed, true), (self.pointer.released, false)]
                {
                    if fired {
                        events.push(Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers,
                        });
                    }
                }
                if self.pointer.scroll != 0. {
                    events.push(Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: egui::vec2(0., self.pointer.scroll),
                        modifiers,
                    });
                }
            }
        }
        for keys in [&mut self.keys, &mut self.pressed, &mut self.released] {
            keys.retain(|code| {
                !was_open && !console.is_open && !matches!(code.as_str(), "F1" | "F2")
            });
        }
        events
    }

    pub fn apply(self, input: &mut RuntimeInput, mode: InputMode, console: bool) {
        input.console_open = console;
        if console {
            *input = RuntimeInput {
                console_open: true,
                viewport: Some(self.viewport),
                unfocused: !self.focused,
                ..Default::default()
            };
            return;
        }
        input.unfocused = !self.focused;
        input.viewport = Some(self.viewport);
        for touch in self.touches {
            input.push_touch(touch);
        }
        input.update_keys(self.keys);
        input.controllers.keys_down.extend(self.pressed);
        input.controllers.keys_up.extend(self.released);
        let (buttons, axes) = self.pad.unwrap_or_default();
        input
            .controllers
            .update_console_pad(self.pad.is_some(), buttons, axes);
        input.mouse_captured =
            self.captured && matches!(mode, InputMode::Game | InputMode::Default) && self.focused;
        if input.mouse_captured {
            input.mouse.0 += self.motion[0];
            input.mouse.1 += self.motion[1];
            input.mouse_buttons = self.buttons;
            input.mouse_buttons_pressed.extend(self.down);
            input.mouse_buttons_released.extend(self.up);
        } else {
            input.mouse = (0., 0.);
            input.mouse_buttons.clear();
            input.mouse_buttons_pressed.clear();
            input.mouse_buttons_released.clear();
        }
        if self.focused && matches!(mode, InputMode::Pointer | InputMode::Text) {
            let mut p = self.pointer;
            if let Some(old) = input.pointer.take() {
                p.pressed |= old.pressed;
                p.released |= old.released;
                p.scroll += old.scroll;
                if old.text.len() + p.text.len() <= 4096 {
                    p.text.insert_str(0, &old.text);
                }
            }
            input.pointer = Some(p);
        } else {
            input.pointer = None;
        }
    }
}
