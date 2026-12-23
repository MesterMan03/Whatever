//! End-to-end workflow using the same egui frame as the desktop editor.
//! Only click visible labels, type, scroll, and read rendered results while authoring.
use super::*;
use anyhow::{Result, bail};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect, Shape, pos2, vec2};
use std::fs;

#[path = "studio_render.rs"]
mod studio_render;

struct Walk {
    editor: Editor,
    out: PathBuf,
    canvas: studio_render::Canvas,
    frame: egui::FullOutput,
    labels: Vec<(String, Rect)>,
    trace: Vec<String>,
    clipboard: Option<String>,
    time: f64,
    screen: [usize; 2],
}

fn labels(shape: &Shape, clip: Rect, found: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Vec(group) => {
            for item in group {
                labels(item, clip, found)
            }
        }
        Shape::Text(t) => {
            let rect = Rect::from_min_size(t.pos, t.galley.size()).intersect(clip);
            if rect.is_positive() && !t.galley.text().trim().is_empty() {
                found.push((t.galley.text().to_owned(), rect));
            }
        }
        _ => {}
    }
}

impl Walk {
    fn new(out: PathBuf) -> Self {
        let editor = Editor::new(None, None);
        editor.theme();
        let mut walk = Self {
            editor,
            out,
            canvas: Default::default(),
            frame: Default::default(),
            labels: vec![],
            trace: vec![],
            clipboard: None,
            time: 0.,
            screen: [1440, 900],
        };
        walk.settle();
        walk
    }
    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1. / 30.;
        self.editor.poll_jobs();
        self.editor.poll_component_types();
        let ctx = self.editor.ctx.clone();
        let screen = Rect::from_min_size(
            Pos2::ZERO,
            vec2(self.screen[0] as f32, self.screen[1] as f32),
        );
        self.canvas.free(&self.frame);
        let modifiers = events
            .iter()
            .find_map(|e| {
                if let Event::Key { modifiers, .. } = e {
                    Some(*modifiers)
                } else {
                    None
                }
            })
            .unwrap_or_default();
        self.frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(screen),
                time: Some(self.time),
                events,
                modifiers,
                ..Default::default()
            },
            |ctx| self.editor.ui(ctx),
        );
        self.canvas.update(&self.frame);
        for action in &self.frame.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = action {
                self.clipboard = Some(text.clone());
            }
        }
        self.labels.clear();
        for item in &self.frame.shapes {
            labels(
                &item.shape,
                screen.intersect(item.clip_rect),
                &mut self.labels,
            );
        }
    }
    fn settle(&mut self) {
        for _ in 0..8 {
            self.frame(vec![]);
        }
    }
    fn capture(&mut self, name: &str) -> Result<()> {
        self.trace.push(format!("Capture {name}"));
        let [w, h] = self.screen;
        fs::write(
            self.out.join(format!("{name}.png")),
            self.canvas.png(&self.editor.ctx, &self.frame, w, h)?,
        )?;
        let mut report = String::new();
        for (text, rect) in &self.labels {
            report.push_str(&format!(
                "{:4.0} {:4.0}  {}\n",
                rect.center().x,
                rect.center().y,
                text
            ));
        }
        fs::write(self.out.join(format!("{name}.txt")), report)?;
        fs::write(self.out.join("actions.txt"), self.trace.join("\n"))?;
        Ok(())
    }
    fn find(&self, target: &str) -> Result<Rect> {
        self.labels
            .iter()
            .rev()
            .find(|(label, _)| label.trim() == target)
            .map(|(_, rect)| *rect)
            .with_context(|| format!("Can't see '{target}'"))
    }
    fn press(&mut self, pos: Pos2, button: PointerButton) {
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.settle();
    }
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: Some(key),
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.settle();
    }
    fn enter_text(&mut self, value: &str) {
        self.key(Key::A, Modifiers::COMMAND);
        self.frame(vec![Event::Paste(value.to_owned())]);
        self.settle();
    }
    fn copy_code(&mut self) -> Result<()> {
        self.clipboard = None;
        self.click("Copy code")?;
        ensure!(
            self.clipboard.is_some(),
            "The guide did not copy a code sample"
        );
        Ok(())
    }
    fn paste_example(&mut self, visible: &str) -> Result<()> {
        let value = self
            .clipboard
            .take()
            .context("Copy the example from the guide")?;
        let (_, rect) = self
            .labels
            .iter()
            .rev()
            .find(|(text, _)| text.contains(visible))
            .context("Expected an editable source tab")?;
        self.trace.push(format!(
            "Select all, paste {} lines from Studio's Guide and save",
            value.lines().count()
        ));
        self.press(rect.min + vec2(12., 9.), PointerButton::Primary);
        self.enter_text(&value);
        self.key(Key::S, Modifiers::COMMAND);
        Ok(())
    }
    fn field(&mut self, label: &str, value: &str) -> Result<()> {
        self.click(label)?;
        self.trace.push(format!("Enter {value}"));
        self.enter_text(value);
        Ok(())
    }
    fn wait_for(&mut self, label: &str) -> Result<()> {
        self.wait_until(label, |text, _| text.trim() == label)
    }
    fn wait_for_output(&mut self, label: &str) -> Result<()> {
        self.trace.push(format!("Check console output for {label}"));
        // The script editor above the console may contain the same string literal.
        let header = self.find("Copy log")?.bottom();
        self.wait_until(label, |text, rect| {
            rect.top() > header && text.contains(label)
        })
    }
    fn wait_until(&mut self, label: &str, visible: impl Fn(&str, Rect) -> bool) -> Result<()> {
        let start = std::time::Instant::now();
        while !self.labels.iter().any(|(s, rect)| visible(s, *rect)) {
            if self.labels.iter().any(|(s, _)| {
                s.starts_with("Check failed")
                    || s.contains("Build failed")
                    || s.contains("Test server exited with")
            }) {
                bail!("Validation failed while waiting for {label}");
            }
            if start.elapsed().as_secs() > 60 {
                bail!("Timed out waiting for {label}");
            }
            std::thread::sleep(std::time::Duration::from_millis(32));
            self.frame(vec![]);
        }
        self.settle();
        Ok(())
    }
    fn scroll(&mut self, x: f32, y: f32, amount: f32) {
        self.trace.push(format!("Scroll {amount}"));
        self.frame(vec![
            Event::PointerMoved(pos2(x, y)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0., amount),
                modifiers: Modifiers::NONE,
            },
        ]);
        self.settle();
    }
    fn click(&mut self, label: &str) -> Result<()> {
        self.trace.push(format!("Click {label}"));
        self.press(self.find(label)?.center(), PointerButton::Primary);
        Ok(())
    }
}

#[test]
fn welcome_shows_multiple_recent_projects() -> Result<()> {
    let mut walk = Walk::new(PathBuf::new());
    walk.screen = [1080, 620];
    walk.editor.preferences.recent = (1..=7)
        .map(|i| format!("projects/Example{i}/whatever.wproject"))
        .collect();
    walk.settle();
    let first = walk.find("Example1")?;
    let third = walk.find("Example3")?;
    assert!(third.top() > first.bottom() + 64. && third.bottom() < walk.screen[1] as f32);
    if let Some(dir) = std::env::var_os("WHATEVER_LAYOUT_EVIDENCE") {
        walk.out = dir.into();
        fs::create_dir_all(&walk.out)?;
        walk.capture("welcome")?;
    }
    Ok(())
}

#[test]
fn macos_distribution_controls_and_legacy_xcode_selection() -> Result<()> {
    let root = std::env::temp_dir().join(format!(
        "whatever-editor-mac-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let mut project = engine::project::create_project(
        &root,
        "mac_qa",
        "Mac QA",
        &engine::development_root().join("engine/resources/core"),
    )?;
    project.platform.apple.game_center = true;
    project.save()?;
    let mac = BuildTarget::Macos;
    preferences::save_build_target(&project, mac)?;
    fs::write(
        root.join(format!(".whatever/distribution-{}", mac.counter_key())),
        "Xcode",
    )?;
    let settings = root.join("editor.json");
    let output = root.join("Previous Mac export");
    fs::write(
        &settings,
        serde_json::to_vec(&serde_json::json!({
            "build_outputs": { (display_path(&project.path)): { (format!("{}/xcode", mac.counter_key())): output } }
        }))?,
    )?;
    let mut walk = Walk::new(PathBuf::new());
    walk.editor.preferences = preferences::Preferences::load_from(&settings);
    walk.editor.set_project(project.clone())?;
    walk.editor.show_settings = true;
    walk.editor.studio.settings = 0;
    walk.settle();
    assert_eq!(walk.editor.distribution, ui::Distribution::AppStore);
    assert_eq!(
        walk.editor.build_destination(&project),
        Some(output.as_path())
    );
    assert!(walk.find("Xcode").is_err());
    walk.find("Enable Game Center")?;
    walk.find("Apple encryption declaration")?;
    for option in ["Standalone", "Steam"] {
        walk.click(option)?;
        walk.find("Bundle ID")?;
        assert!(walk.find("Enable Game Center").is_err());
        assert!(walk.find("Apple encryption declaration").is_err());
        assert_eq!(walk.find("Steam App ID").is_ok(), option == "Steam");
        assert!(walk.editor.build_destination(&project).is_none());
    }
    walk.click("App Store")?;
    walk.find("Enable Game Center")?;
    assert!(walk.find("Steam App ID").is_err());
    assert!(Project::open(&project.path)?.platform.apple.game_center);
    drop(walk);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn build_target_stays_local_across_editor_sessions() -> Result<()> {
    let root = std::env::temp_dir().join(format!(
        "whatever-editor-target-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    let project = engine::project::create_project(
        &root,
        "target_qa",
        "Target QA",
        &engine::development_root().join("engine/resources/core"),
    )?;
    let file = project.path.clone();
    let original = format!("# Keep this comment\n{}", fs::read_to_string(&file)?);
    fs::write(&file, &original)?;
    let mut walk = Walk::new(PathBuf::new());
    walk.editor.set_project(project)?;
    walk.editor.show_settings = true;
    walk.editor.studio.settings = 0;
    walk.editor.build_kit = Some(root.join("kit"));
    let host = BuildTarget::Desktop.concrete();
    let project = Project::open(&file)?;
    let standalone = root.join("Standalone output");
    let steam = root.join("Steam output");
    let web = root.join("Web output");
    walk.editor.preferences.remember_output(
        &project,
        host,
        ui::Distribution::Standalone,
        standalone.clone(),
    )?;
    assert_eq!(
        walk.editor.build_destination(&project),
        Some(standalone.as_path())
    );
    walk.settle();
    walk.find("Platform")?;
    walk.find("Sub-platform")?;
    walk.click("Steam")?;
    assert!(walk.editor.build_destination(&project).is_none());
    walk.editor.preferences.remember_output(
        &project,
        host,
        ui::Distribution::Steam,
        steam.clone(),
    )?;
    walk.find("Steam App ID")?;
    assert!(walk.find("Home screen name").is_err());
    walk.click("Standalone")?;
    assert_eq!(
        walk.editor.build_destination(&project),
        Some(standalone.as_path())
    );
    assert!(walk.find("Steam App ID").is_err());
    let button = walk.find("Build game")?;
    assert!(button.bottom() < walk.screen[1] as f32 && button.height() < 50.);
    if let Some(dir) = std::env::var_os("WHATEVER_LAYOUT_EVIDENCE") {
        walk.out = dir.into();
        fs::create_dir_all(&walk.out)?;
        walk.capture("build")?;
    }
    if walk.editor.build_target != BuildTarget::Windows {
        walk.click(walk.editor.build_target.label())?;
        walk.click(BuildTarget::Windows.label())?;
    }
    walk.click("Automatic")?;
    walk.click("Microsoft Store")?;
    assert!(walk.editor.build_destination(&project).is_none());
    walk.find("Partner Center identity")?;
    assert!(walk.find("Steam App ID").is_err());
    assert!(walk.find("Home screen name").is_err());
    assert_eq!(
        preferences::load_distribution(&Project::open(&file)?, BuildTarget::Windows),
        ui::Distribution::MicrosoftStore
    );
    if !walk.out.as_os_str().is_empty() {
        walk.capture("store")?;
    }
    walk.scroll(658., 480., -600.);
    walk.click("Additional identifiers")?;
    walk.scroll(658., 480., -400.);
    walk.find("Content ID")?;
    walk.find("Store ID")?;
    if !walk.out.as_os_str().is_empty() {
        walk.capture("store-settings")?;
    }
    walk.scroll(658., 480., 1000.);
    for target in [
        BuildTarget::Linux,
        BuildTarget::Android,
        BuildTarget::Ios,
        BuildTarget::Desktop.concrete(),
    ] {
        walk.click(walk.editor.build_target.label())?;
        walk.click(target.label())?;
        assert_eq!(walk.editor.build_target, target);
        if !target.desktop() {
            assert!(walk.find("Sub-platform").is_err());
        }
        if target != BuildTarget::Windows {
            assert!(walk.find("Microsoft Store").is_err());
            assert!(walk.find("Partner Center identity").is_err());
        } else {
            walk.find("Partner Center identity")?;
        }
        if target == BuildTarget::Ios {
            walk.find("Home screen name")?;
            assert!(walk.find("Steam App ID").is_err());
            if !walk.out.as_os_str().is_empty() {
                walk.capture("ios")?;
            }
        }
        assert!(walk.editor.build_kit.is_none());
        let expected = (target == host && walk.editor.distribution == ui::Distribution::Standalone)
            .then_some(standalone.as_path());
        assert_eq!(walk.editor.build_destination(&project), expected);
        assert_eq!(fs::read_to_string(&file)?, original);
        assert_eq!(
            preferences::load_build_target(&Project::open(&file)?),
            target
        );
    }
    walk.click(walk.editor.build_target.label())?;
    walk.click(BuildTarget::Web.label())?;
    assert!(walk.editor.build_destination(&project).is_none());
    walk.editor.preferences.remember_output(
        &project,
        BuildTarget::Web,
        walk.editor.distribution,
        web.clone(),
    )?;
    let settings = root.join("editor.json");
    walk.editor.preferences.save_to(&settings)?;
    drop(walk);
    let mut reopened = Walk::new(PathBuf::new());
    reopened.editor.preferences = preferences::Preferences::load_from(&settings);
    reopened.editor.set_project(Project::open(&file)?)?;
    assert_eq!(reopened.editor.build_target, BuildTarget::Web);
    assert_eq!(
        reopened.editor.build_destination(&project),
        Some(web.as_path())
    );
    let prefs = &reopened.editor.preferences;
    assert_eq!(
        prefs.build_output(&project, host, ui::Distribution::Steam),
        Some(steam.as_path())
    );
    assert_eq!(
        prefs.build_output(&project, host, ui::Distribution::Standalone),
        Some(standalone.as_path())
    );
    let mut other = project.clone();
    other.path = root.join("another.wproject");
    assert!(reopened.editor.build_destination(&other).is_none());
    assert_eq!(fs::read_to_string(&file)?, original);
    drop(reopened);
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn studio_first_time_modder() -> Result<()> {
    let Some(dir) = std::env::var_os("WHATEVER_STUDIO_EVIDENCE") else {
        let mut w = Walk::new(PathBuf::new());
        w.click("Create a mod…")?;
        w.field("My new mod", "Pulse Lab")?;
        w.find("pulse_lab")?;
        w.find("Game folder or whatever.wproject")?;
        w.find("Parent folder for your mod")?;
        return Ok(());
    };
    let out = PathBuf::from(dir);
    fs::create_dir(&out)?;
    let mut walk = Walk::new(out.canonicalize()?);
    let result = author(&mut walk);
    if result.is_err() {
        walk.capture("stopped")?;
    }
    result?;
    let game = PathBuf::from(std::env::var_os("WHATEVER_STUDIO_GAME").context("Choose game")?);
    verify_assets(&out, &game)?;
    let mut sdk = Walk::new(out.canonicalize()?);
    sdk.trace = walk.trace;
    sdk.trace
        .push("Start a separate session for SDK publishing".into());
    let sdk_result = publish_sdk(&mut sdk, &game);
    if sdk_result.is_err() {
        sdk.capture("stopped-sdk")?;
    }
    sdk_result?;
    // Install only in a separate disposable copy, as another author would.
    let installed = out.join("sdk-game");
    copy_game(&game, &installed)?;
    let storage = out.parent().context("missing test root")?.join("profile");
    anyhow::ensure!(
        std::env::var_os("WHATEVER_BACKGROUND_TEST").as_deref() == Some(std::ffi::OsStr::new("1"))
            && std::env::var_os("WHATEVER_TEST_STORAGE").as_deref() == Some(storage.as_os_str()),
        "use the private walkthrough profile"
    );
    let mods = engine::project::Project::open(&installed)?
        .game
        .user_mods_dir()?;
    fs::copy(out.join("beacon.wmod"), mods.join("beacon.wmod"))?;
    let mut consumer = Walk::new(out.canonicalize()?);
    consumer.trace = sdk.trace;
    consumer
        .trace
        .push("Install beacon.wmod into the second test game and start a fresh workspace".into());
    let result = consume_sdk(&mut consumer, &installed);
    if result.is_err() {
        consumer.capture("stopped-consumer")?;
    }
    result
}

fn copy_game(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir(to)?;
    for item in fs::read_dir(from)? {
        let entry = item?;
        let path = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_game(&entry.path(), &path)?;
        } else if kind.is_file() {
            fs::copy(entry.path(), path)?;
        }
    }
    Ok(())
}

fn author(w: &mut Walk) -> Result<()> {
    w.capture("01-home")?;
    w.click("Create a mod…")?;
    let game = PathBuf::from(
        std::env::var_os("WHATEVER_STUDIO_GAME").context("Choose a packed test game")?,
    );
    w.field("My new mod", "Pulse Lab")?;
    w.click("Create mod")?;
    w.find("Choose the game folder or its whatever.wproject file.")?;
    w.capture("01a-missing-game")?;
    w.field("Game folder or whatever.wproject", &display_path(&game))?;
    w.field("Parent folder for your mod", &display_path(&w.out))?;
    w.find("pulse_lab")?;
    w.capture("02-create")?;
    w.click("Create mod")?;
    w.capture("03-workspace")?;
    w.screen = [1080, 720];
    w.settle();
    w.capture("03a-compact")?;
    w.screen = [1440, 900];
    w.settle();
    w.find("Game Assets")?;
    w.click("Coinwatch tutorial")?;
    w.capture("03b-tutorial")?;
    w.scroll(658., 480., -515.);
    w.capture("03c-tutorial")?;
    w.click("Patches")?;
    w.capture("04-patches")?;
    w.click("Mixins")?;
    w.capture("05-mixins")?;
    w.click("API reference")?;
    w.field("Search the bundled manual", "Input")?;
    w.capture("06-api")?;
    w.click("Input")?;
    w.capture("07-input")?;
    w.field("Find game assets", "sentinel")?;
    w.click("sentinel.wprefab")?;
    w.capture("08-sentinel")?;
    w.click("Modify")?;
    w.capture("09-modify")?;
    w.click("Text patch")?;
    w.capture("10-text")?;
    w.click("Edit fields")?;
    w.field("Filter by field or value", "scale")?;
    w.click("1, 1, 1")?;
    w.find("All axes")?;
    w.capture("11-fields")?;
    w.field("1", "1.25")?;
    w.click("Apply edit")?;
    w.capture("12-review")?;
    w.find("+3")?;
    w.click("Save")?;
    w.field("sentinel", "textures/")?;
    w.capture("12a-textures")?;
    w.scroll(1214., 530., -530.);
    w.capture("12b-textures")?;
    w.field("textures/", "pulse")?;
    w.click("pulse.wprefab")?;
    w.capture("13-pulse")?;
    w.click("Modify")?;
    w.click("Structural patch")?;
    w.click("Edit fields")?;
    w.field("Filter by field or value", "texture")?;
    w.click("texture")?;
    w.capture("14-texture")?;
    w.click("Browse game assets")?;
    w.field("Filter game files", "pink")?;
    w.click("pink.png")?;
    w.capture("14a-picker")?;
    w.click("Use path")?;
    w.click("Apply edit")?;
    w.capture("15-structure")?;
    w.find("+1")?;
    w.click("Save")?;
    w.field("pulse", "coin.png")?;
    w.capture("16a-two-coins")?;
    w.click("core / assets/textures")?;
    w.find("core://assets/textures/coin.png")?;
    w.capture("16-coin")?;
    w.click("Modify")?;
    w.click("Binary patch")?;
    w.capture("17-binary")?;
    w.click("Use game file")?;
    w.field("Filter game files", "mint")?;
    w.click("mint.png")?;
    w.capture("18-mint")?;
    w.click("Use file")?;
    w.click("Save")?;
    w.find("Compare")?;
    w.capture("19-coin")?;
    w.click("Clear")?;
    w.field("Find game assets", "textures/orange.png")?;
    let target = w.find("orange.png")?.center();
    w.trace.push("Right-click orange.png".into());
    w.press(target, PointerButton::Secondary);
    w.capture("20-context-menu")?;
    w.click("Replace asset")?;
    w.click("Use game file")?;
    w.field("Filter game files", "purple")?;
    w.click("purple.png")?;
    w.capture("21-purple")?;
    w.click("Use file")?;
    w.click("Save")?;
    w.capture("22-replace")?;
    w.field("textures/orange.png", "ProjectileWeapon")?;
    w.click("ProjectileWeapon.ts")?;
    w.capture("23-source")?;
    for step in 1..=7 {
        w.scroll(651., 486., -360.);
        w.capture(&format!("23-source-{step}"))?;
    }
    for (name, stem) in [
        ("Projectile.ts", "24-projectile"),
        ("controls.ts", "25-controls"),
        ("PlaytestTools.ts", "26-tools"),
    ] {
        w.click("Clear")?;
        w.field("Find game assets", name)?;
        w.click("core / scripts")?;
        w.capture(stem)?;
        for step in 1..=6 {
            w.scroll(658., 480., -375.);
            w.capture(&format!("{stem}-{step}"))?;
        }
    }
    w.click("Guide")?;
    w.click("Mixins")?;
    w.scroll(651., 605., -440.);
    w.click("All mixin selectors")?;
    w.capture("27-selectors")?;
    for step in 1..=5 {
        w.scroll(658., 480., -320.);
        w.capture(&format!("27-selectors-{step}"))?;
    }
    for name in ["Physics", "Input", "Console", "Controllers and actions"] {
        if w.find("Browse topics").is_ok() {
            w.click("Browse topics")?;
        }
        w.field("Search the bundled manual", name)?;
        w.click(name)?;
        w.capture(&format!("28-{name}"))?;
        for step in 1..=6 {
            w.scroll(658., 480., -320.);
            w.capture(&format!("28-{name}-{step}"))?;
        }
        w.click("Clear")?;
    }
    w.click("Clear")?;
    w.field("Search the bundled manual", "Pulse Lab mixin")?;
    w.click("Pulse Lab mixin")?;
    w.capture("28a-example")?;
    w.copy_code()?;
    w.field("Find game assets", "ProjectileWeapon")?;
    w.click("core / scripts")?;
    w.click("Find")?;
    w.field("Find in file", "function fireProjectile")?;
    w.capture("29-find")?;
    w.click("Close")?;
    w.click("Modify")?;
    w.click("Add script mixin")?;
    w.wait_for("fireProjectile(options)")?;
    w.click("fireProjectile(options)")?;
    w.click("Wrap call")?;
    w.capture("29a-hook")?;
    w.click("Create mixin")?;
    w.capture("30-stub")?;
    w.find("Save")?;
    w.paste_example("class MyMixin")?;
    w.capture("31-mixin")?;
    w.scroll(645., 442., 425.);
    w.capture("31a-mixin")?;
    w.click("Tabs")?;
    w.capture("31b-tabs")?;
    w.click("Text patch  ·  sentinel.wprefab")?;
    w.find("+3")?;
    w.click("Tabs")?;
    w.click("Script mixin  ·  ProjectileWeapon.ts")?;
    w.click("Changes")?;
    w.click("Remove")?;
    w.capture("31c-remove")?;
    w.click("Remove change")?;
    w.find("Working copies  ·  4")?;
    w.click("Undo removal")?;
    w.find("Working copies  ·  5")?;
    w.capture("31d-restored")?;
    w.click("Tabs")?;
    w.click("Script mixin  ·  ProjectileWeapon.ts")?;
    w.click("Check changes")?;
    w.wait_for("Checks passed for all supported modes")?;
    w.capture("32-checked")?;
    w.click("Build mod")?;
    w.capture("33-review")?;
    w.click("Build package")?;
    w.wait_for("Mod built")?;
    w.capture("34-package")?;
    w.click("Build log")?;
    w.capture("35-log")?;
    w.click("Test server")?;
    w.capture("35a-start")?;
    w.click("Start in Wasm")?;
    w.wait_for_output("COINWATCH_READY")?;
    w.field("Enter a command (try help)", "prism")?;
    w.click("Send")?;
    w.wait_for_output("Prism hitscan")?;
    w.capture("35b-server")?;
    w.trace
        .push("Recall the previous command with Up, then press Enter".into());
    w.key(Key::ArrowUp, Modifiers::NONE);
    w.find("prism")?;
    w.key(Key::Enter, Modifiers::NONE);
    w.wait_for_output("Pulse projectile")?;
    w.click("Stop server")?;
    w.wait_for("Test server stopped")?;
    w.capture("35c-stopped")?;
    w.click("File")?;
    w.click("Welcome / Close Project")?;
    w.find("Recent projects")?;
    w.capture("35d-recent")?;
    w.click("pulse_lab")?;
    w.click("Changes")?;
    w.find("Working copies  ·  5")?;
    w.click("sentinel.wprefab")?;
    w.find("+3")?;
    w.capture("35e-reopen")?;
    Ok(())
}

fn publish_sdk(w: &mut Walk, game: &Path) -> Result<()> {
    w.click("Create a mod…")?;
    w.field("My new mod", "Beacon")?;
    w.field("Game folder or whatever.wproject", &display_path(game))?;
    w.field("Parent folder for your mod", &display_path(&w.out))?;
    w.click("Create mod")?;
    w.click("Mod SDKs")?;
    w.capture("36-sdks")?;
    w.click("Publish Beacon")?;
    w.capture("36a-handler")?;
    w.copy_code()?;
    w.click("Project")?;
    w.click("Mod settings")?;
    w.click("Scripts & SDK")?;
    w.capture("37-settings")?;
    w.click("Create SDK template")?;
    w.capture("38-template")?;
    w.click("Save settings")?;
    w.wait_for("Mod settings saved")?;
    w.capture("39-sdk")?;
    w.click("index.ts")?;
    w.paste_example("Add your mod logic")?;
    w.capture("39a-handler")?;
    w.click("Build mod")?;
    w.click("Build package")?;
    w.wait_for("Mod built")?;
    w.capture("40-sdk-package")?;
    Ok(())
}

fn consume_sdk(w: &mut Walk, game: &Path) -> Result<()> {
    w.click("Create a mod…")?;
    w.field("My new mod", "Receiver")?;
    w.click("Universal")?;
    w.field("Test game (optional)", &display_path(game))?;
    w.capture("40a-universal")?;
    w.field("Parent folder for your mod", &display_path(&w.out))?;
    w.click("Create mod")?;
    w.click("Mod SDKs")?;
    w.click("Call Beacon from Receiver")?;
    w.capture("40b-consumer")?;
    w.copy_code()?;
    w.click("Mod SDKs")?;
    w.click("Mod settings")?;
    w.click("Dependencies")?;
    w.find("SDK")?;
    w.click("beacon")?;
    w.capture("41-dependency")?;
    w.find("Copy import")?;
    w.click("Save settings")?;
    w.wait_for("Mod settings saved")?;
    w.click("index.ts")?;
    w.paste_example("Add your mod logic")?;
    w.capture("42-import")?;
    w.click("Changes")?;
    w.find("Universal mod")?;
    w.click("Check changes")?;
    w.wait_for("Checks passed for all supported modes")?;
    w.click("Build mod")?;
    w.click("Build package")?;
    w.wait_for("Mod built")?;
    w.capture("43-receiver")?;
    w.click("Build log")?;
    w.click("Test server")?;
    w.click("Start in Wasm")?;
    w.wait_for_output("BEACON_READY true")?;
    w.capture("44-reply")?;
    w.click("Stop server")?;
    w.wait_for("Test server stopped")?;
    w.capture("45-done")?;
    Ok(())
}

// Verification starts only once the human-visible build has succeeded.
fn verify_assets(out: &Path, game: &Path) -> Result<()> {
    use engine::{runtime::RuntimeMode, vfs::VfsPath};
    let project = Project::open(game)?;
    ensure!(
        project.build.packed,
        "Use an installed packed game for this walkthrough"
    );
    let mut report = String::new();
    for mode in [RuntimeMode::Client, RuntimeMode::Server] {
        let (_, base) = project.registry(mode)?;
        for name in ["pulse_lab", "pulse_lab.wmod"] {
            let (registry, layer) = project.registry_with_mod(mode, Some(&out.join(name)))?;
            ensure!(registry.get("pulse_lab").is_some(), "Player skipped {name}");
            let uri = |s: &str| VfsPath::parse(s).context("invalid test URI");
            let read = |s: &str| -> Result<Vec<u8>> { Ok(layer.read(&uri(s)?)?) };
            let json =
                |s: &str| -> Result<serde_json::Value> { Ok(serde_json::from_slice(&read(s)?)?) };
            let sentinel = json("core://prefabs/sentinel.wprefab")?;
            assert_eq!(
                sentinel["entity"]["components"]["core:transform"]["scale"],
                serde_json::json!([1.25, 1.25, 1.25])
            );
            let pulse = json("core://prefabs/pulse.wprefab")?;
            assert_eq!(
                pulse["entity"]["components"]["core:mesh_renderer"]["texture"],
                "core://libraries/whatever_starter/textures/pink.png"
            );
            let coin = read("core://textures/coin.png")?;
            let mint = read("core://libraries/whatever_starter/textures/mint.png")?;
            assert_eq!(
                engine::mods::preview_png(&coin)?,
                engine::mods::preview_png(&mint)?
            );
            assert_ne!(coin, base.read(&uri("core://textures/coin.png")?)?);
            let sprite = uri("core://libraries/whatever_starter/sprites/ui/coin.png")?;
            assert_eq!(layer.read(&sprite)?, base.read(&sprite)?);
            assert_eq!(
                read("core://libraries/whatever_starter/textures/orange.png")?,
                read("core://libraries/whatever_starter/textures/purple.png")?
            );
            let applied: Vec<_> = registry
                .modifications
                .iter()
                .filter(|s| s.starts_with("pulse_lab ·"))
                .collect();
            assert_eq!(applied.len(), 5);
            ensure!(
                applied
                    .iter()
                    .any(|a| a.contains("mixin") && a.contains("ProjectileWeapon.ts")),
                "No weapon hook"
            );
            report.push_str(&format!("{mode}  /  {name}\n"));
            for line in applied {
                report.push_str(line);
                report.push('\n');
            }
            report.push_str("Verified scale [1.25,1.25,1.25], pink Pulse texture, mint world coin, unchanged HUD coin and purple replacement.\n\n");
        }
    }
    fs::write(out.join("assets.txt"), report)?;
    Ok(())
}
