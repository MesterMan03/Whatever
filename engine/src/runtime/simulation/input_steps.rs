//! Opt-in desktop test transport. The host can provide input and tick counts
//! through the child's own stdin. It cannot inspect or mutate world state.
use super::super::{RuntimeMode, bridge::RuntimeInput};
use anyhow::{Context, ensure};
use serde::Deserialize;
use std::{
    io::{self, BufRead},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    time::Duration,
};

pub(super) fn enabled(mode: RuntimeMode) -> bool {
    mode == RuntimeMode::Client
        && std::env::var("WHATEVER_BACKGROUND_TEST").as_deref() == Ok("1")
        && std::env::var("WHATEVER_STEP_INPUT").as_deref() == Ok("1")
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    ticks: u32,
    #[serde(default)]
    keys: Vec<String>,
    #[serde(default)]
    mouse: [f32; 2],
    #[serde(default)]
    left: bool,
    #[serde(default)]
    text: String,
    #[serde(default)]
    done: Option<u64>,
}

impl Step {
    fn parse(line: &str) -> anyhow::Result<Self> {
        ensure!(line.len() <= 16_384, "oversize input step");
        let s: Self = serde_json::from_str(line)?;
        ensure!((1..=3600).contains(&s.ticks), "invalid step duration");
        ensure!(
            s.keys.len() <= 64 && s.keys.iter().all(|k| k.len() <= 48),
            "invalid key set"
        );
        ensure!(
            s.mouse
                .iter()
                .all(|v| v.is_finite() && v.abs() <= 100_000.0),
            "invalid mouse delta"
        );
        Ok(s)
    }

    fn begin(self, input: &mut RuntimeInput) {
        input.update_keys(self.keys);
        input.mouse_captured = true;
        input.mouse = (self.mouse[0], self.mouse[1]);
        if self.left && input.mouse_buttons.is_empty() {
            input.mouse_buttons.push("Left".into());
            input.mouse_buttons_pressed.push("Left".into());
        } else if !self.left && !input.mouse_buttons.is_empty() {
            input.mouse_buttons.clear();
            input.mouse_buttons_released.push("Left".into());
        }
        if !self.text.is_empty() {
            input.pointer.get_or_insert_with(Default::default).text = self.text;
        }
    }
}

pub(super) struct Steps {
    rx: Receiver<anyhow::Result<Step>>,
    remaining: u32,
    done: Option<u64>,
}

pub(super) enum Advance {
    Tick,
    Idle,
    Closed,
}

impl Steps {
    pub(super) fn listen() -> anyhow::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(64);
        std::thread::Builder::new()
            .name("test-steps".into())
            .spawn(move || {
                for line in io::stdin().lock().lines() {
                    let step = line
                        .context("test input")
                        .and_then(|line| Step::parse(&line));
                    if tx.send(step).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            rx,
            remaining: 0,
            done: None,
        })
    }

    pub(super) fn advance(&mut self, input: &mut RuntimeInput) -> anyhow::Result<Advance> {
        if self.remaining == 0 {
            if let Some(id) = self.done.take() {
                tracing::info!("STEP_FINISHED {id}");
            }
            match self.rx.recv_timeout(Duration::from_millis(32)) {
                Ok(step) => {
                    let step = step?;
                    self.remaining = step.ticks;
                    self.done = step.done;
                    step.begin(input);
                }
                Err(RecvTimeoutError::Timeout) => return Ok(Advance::Idle),
                Err(RecvTimeoutError::Disconnected) => return Ok(Advance::Closed),
            }
        }
        self.remaining -= 1;
        Ok(Advance::Tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_are_sampled_once_and_holds_survive_the_second_tick() -> anyhow::Result<()> {
        let mut input = RuntimeInput::default();
        Step::parse(r#"{"ticks":2,"keys":["KeyW"],"mouse":[4,-2],"left":true,"text":"hi"}"#)?
            .begin(&mut input);
        let first = input.take_tick();
        assert_eq!(first.0, ["KeyW"]);
        assert_eq!(first.1, (4., -2.));
        assert_eq!(first.4, ["Left"]);
        assert_eq!(first.7.map(|p| p.text).as_deref(), Some("hi"));
        let second = input.take_tick();
        assert_eq!(second.0, ["KeyW"]);
        assert_eq!(second.1, (0., 0.));
        assert_eq!(second.3, ["Left"]);
        assert!(second.4.is_empty());
        assert_eq!(second.7.map(|p| p.text).as_deref(), Some(""));
        Step::parse(r#"{"ticks":1}"#)?.begin(&mut input);
        let third = input.take_tick();
        assert!(third.0.is_empty());
        assert!(third.3.is_empty());
        assert_eq!(third.6, ["Left"]);
        Ok(())
    }
    #[test]
    fn invalid_input_does_not_run_the_clock() {
        for line in [
            r#"{"ticks":0}"#,
            r#"{"ticks":3601}"#,
            r#"{"ticks":1,"command":"noop"}"#,
        ] {
            assert!(Step::parse(line).is_err());
        }
    }
}
