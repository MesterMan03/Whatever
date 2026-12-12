//! Run the real server-side scripts and console without a game window or audio.
use super::*;
use anyhow::Result;
use std::{
    io::Write,
    process::Stdio,
    time::{Duration, Instant},
};

pub(super) struct Server {
    child: Child,
    commands: mpsc::SyncSender<String>,
    stopping: Option<Instant>,
    input: String,
    history: Vec<String>,
    recall: Option<usize>,
    draft: String,
    vm: ScriptVm,
}

impl Drop for Server {
    fn drop(&mut self) {
        // Cover workspace changes, closing Studio and an unresponsive game.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

impl Server {
    fn send(&self, command: &str) -> Result<()> {
        ensure!(
            !command.is_empty() && command.len() <= 4096 && !command.contains(['\n', '\r', '\0']),
            "Enter a single command of up to 4096 bytes."
        );
        self.commands
            .try_send(command.to_owned())
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => {
                    anyhow::anyhow!("The test server is busy. Try again in a moment.")
                }
                mpsc::TrySendError::Disconnected(_) => anyhow::anyhow!(
                    "This server stopped accepting commands. Restart the test server."
                ),
            })
    }
}

impl Editor {
    pub(super) fn launch_server(&mut self, path: &Path, vm: ScriptVm) -> Result<()> {
        let project = if self.studio.root.is_some() {
            self.compatible_game()?
        } else {
            self.project
                .as_ref()
                .context("Open a game or a mod to test")?
        };
        ensure!(
            vm == ScriptVm::Wasm || (project.build.script_vm == vm && self.jsc_play_trusted),
            "The scripting settings changed. Start the server again."
        );
        let mut command = Command::new(path);
        command
            .args(["--mode", "server", "--project"])
            .arg(&project.path)
            .env("WHATEVER_SCRIPT_VM", vm.id())
            .env("RUST_LOG", "whatever_engine=info")
            .env("NO_COLOR", "1")
            .env_remove("WHATEVER_EDITOR_ENDPOINT")
            .env_remove("WHATEVER_EDITOR_TOKEN")
            .env_remove("WHATEVER_EDITOR_EMBEDDED")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(root) = &self.studio.root {
            command.arg("--user-mod").arg(root);
        }
        let password = if project.build.packed && project.build.encrypt_packs {
            command.arg("--password-stdin");
            Some(
                project
                    .build
                    .password
                    .as_ref()
                    .context("Reopen the game with its pack password before testing")?
                    .clone(),
            )
        } else {
            None
        };
        let (commands, receiver) = mpsc::sync_channel::<String>(16);
        let mut server = Server {
            child: whatever_platform::tooling::background_command(&mut command)
                .spawn()
                .context("Start the test server")?,
            commands,
            stopping: None,
            input: String::new(),
            history: vec![],
            recall: None,
            draft: String::new(),
            vm,
        };
        let mut stdin = server
            .child
            .stdin
            .take()
            .context("Open the server console")?;
        if let Some(password) = password {
            password.send_to_player(&mut stdin)?;
        }
        // Never block a UI frame on a busy script or full OS pipe.
        std::thread::Builder::new()
            .name("studio-console".into())
            .spawn(move || {
                for line in receiver {
                    if writeln!(stdin, "{line}").is_err() {
                        break;
                    }
                }
            })?;
        self.capture_player_output(&mut server.child);
        self.studio.server = Some(server);
        self.browser_tab = browser::BrowserTab::Log;
        self.status = format!("Test server · {} · Type help for commands", vm.label());
        self.logs.push(self.status.clone());
        Ok(())
    }

    pub(super) fn poll_server(&mut self) {
        let Some(server) = self.studio.server.as_mut() else {
            return;
        };
        let message = match server.child.try_wait() {
            Ok(None)
                if server
                    .stopping
                    .is_some_and(|t| t.elapsed() >= Duration::from_secs(3)) =>
            {
                "Test server did not respond to quit. Studio stopped the process.".to_owned()
            }
            Ok(None) => return,
            Ok(Some(status)) if status.success() => "Test server stopped".to_owned(),
            Ok(Some(status)) => {
                format!("Test server exited with {status}. See the console output above.")
            }
            Err(error) => format!("Could not check the test server: {error}"),
        };
        self.studio.server = None;
        self.status = message;
        self.logs.push(self.status.clone());
    }

    pub(super) fn request_server_stop(&mut self) {
        if let Some(server) = &mut self.studio.server
            && server.stopping.is_none()
        {
            let _ = server.send("quit");
            server.stopping = Some(Instant::now());
            self.status = "Stopping test server…".into();
        }
    }

    pub(super) fn server_controls(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(server) = &self.studio.server {
                let ready = server.stopping.is_none();
                let label = if ready { "Stop server" } else { "Stopping…" };
                let vm = server.vm;
                if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                    self.request_server_stop();
                }
                if ui.available_width() > 160. {
                    ui.colored_label(studio::BLUE, vm.label());
                }
                return;
            }
            let ready = self.job.is_none() && self.player.is_none();
            ui.add_enabled_ui(ready, |ui| {
                ui.menu_button("Test server", |ui| {
                    ui.set_width(245.);
                    ui.strong("Test server scripts");
                    ui.label("Save changes and run a game console here, without a window or sound. Restart to pick up edits.");
                    ui.add_space(6.);
                    if ui.button("Start in Wasm").clicked() {
                        ui.close_kind(egui::UiKind::Menu);
                        let result = self.begin_preview(Some(ScriptVm::Wasm));
                        self.report(result);
                    }
                    if self.studio.target.as_ref().or(self.project.as_ref())
                        .is_some_and(|g| g.build.script_vm == ScriptVm::JscTrusted)
                        && ui.button("Start in JavaScriptCore…").on_hover_text("Only for trusted games and mods").clicked() {
                        ui.close_kind(egui::UiKind::Menu);
                        let result = self.begin_preview(Some(ScriptVm::JscTrusted));
                        self.report(result);
                    }
                });
            });
        });
    }

    pub(super) fn server_command(&mut self, ui: &mut egui::Ui) {
        let Some(server) = &mut self.studio.server else {
            return;
        };
        ui.add_space(4.);
        ui.horizontal(|ui| {
            if server.stopping.is_some() {
                ui.disable();
            }
            let (prompt, _) = ui.allocate_exact_size(egui::vec2(12., 18.), egui::Sense::hover());
            let mid = prompt.center();
            ui.painter().add(egui::Shape::line(
                vec![
                    mid + egui::vec2(-3., -5.),
                    mid + egui::vec2(2., 0.),
                    mid + egui::vec2(-3., 5.),
                ],
                egui::Stroke::new(1.7_f32, studio::BLUE),
            ));
            let id = ui.make_persistent_id("studio_console_command");
            if ui.is_enabled() && ui.memory(|m| m.has_focus(id)) && !server.history.is_empty() {
                if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)) {
                    if server.recall.is_none() {
                        server.draft.clone_from(&server.input);
                    }
                    let index = server
                        .recall
                        .unwrap_or(server.history.len())
                        .saturating_sub(1);
                    server.recall = Some(index);
                    server.input.clone_from(&server.history[index]);
                } else if let Some(index) = server.recall
                    && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
                {
                    server.recall = (index + 1 < server.history.len()).then_some(index + 1);
                    server
                        .input
                        .clone_from(server.history.get(index + 1).unwrap_or(&server.draft));
                }
            }
            let field = ui
                .add(
                    studio::input(&mut server.input)
                        .id(id)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("Enter a command (try help)")
                        .desired_width((ui.available_width() - 74.).max(60.)),
                )
                .on_hover_text("Enter sends a command. Up and Down browse this session’s history.");
            if field.changed() {
                server.recall = None;
            }
            let command = server.input.trim();
            let submit = ui
                .add_enabled(!command.is_empty(), egui::Button::new("Send"))
                .clicked()
                || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if submit && !command.is_empty() {
                match server.send(command) {
                    Ok(()) => {
                        self.logs.push(format!("> {command}"));
                        if server.history.last().is_none_or(|last| last != command) {
                            server.history.push(command.to_owned());
                            if server.history.len() > 50 {
                                server.history.remove(0);
                            }
                        }
                        server.recall = None;
                        server.input.clear();
                    }
                    Err(error) => self.logs.push(error.to_string()),
                }
                field.request_focus();
            }
        });
    }
}
