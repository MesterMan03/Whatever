use anyhow::{Context, ensure};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use whatever_engine::project::{
    self, BuildTarget, Distribution, Project, RuntimeFiles, ScriptVm, export_files_with,
};

pub(super) fn run(
    command: &mut Command,
    description: &str,
    progress: &mut impl FnMut(String),
) -> anyhow::Result<()> {
    progress(description.into());
    whatever_platform::tooling::background_command(command);
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| description.to_owned())?;
    let mut reason = None;
    let mut last = String::new();
    if let Some(stderr) = child.stderr.take() {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stderr).lines() {
            let line = line?;
            if reason.is_none() && line.trim_start().starts_with("error") {
                reason = Some(line.clone());
            }
            if !line.trim().is_empty() {
                last.clone_from(&line);
            }
            progress(line);
        }
    }
    let status = child.wait()?;
    ensure!(
        status.success(),
        "{description} failed ({status}) — {}",
        reason.unwrap_or(last)
    );
    Ok(())
}

fn installed() -> anyhow::Result<Option<RuntimeFiles>> {
    project::distribution_root()?
        .map(|root| RuntimeFiles::from_bundle(&root, BuildTarget::Desktop))
        .transpose()
}

fn source_player_target(source: &Path, release: bool) -> anyhow::Result<PathBuf> {
    // Ask Cargo to resolve config paths and workspace-specific placeholders.
    let mut command = Command::new("cargo");
    whatever_platform::tooling::background_command(&mut command);
    let output = command
        .current_dir(source)
        .args(["metadata", "--locked", "--no-deps", "--format-version", "1"])
        .output()
        .context("resolve Cargo build directories")?;
    ensure!(
        output.status.success(),
        "Cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let target = PathBuf::from(
        metadata["target_directory"]
            .as_str()
            .context("Cargo target directory")?,
    );
    let separate_build = metadata["build_directory"]
        .as_str()
        .is_some_and(|build| Path::new(build) != target);
    // On Windows a separate build directory can force Cargo to copy a DLL
    // even for an up-to-date build. Never copy over a running editor or CLI.
    // Debug Play also needs isolation from editor-only Cargo feature sets.
    if cfg!(windows) && (!release || separate_build) {
        Ok(target.join("editor-play"))
    } else {
        Ok(target)
    }
}

fn prepare(
    release: bool,
    vm: ScriptVm,
    progress: &mut impl FnMut(String),
) -> anyhow::Result<RuntimeFiles> {
    vm.check_host()?;
    if let Some(files) = installed()? {
        files.validate()?;
        if cfg!(windows) && vm == ScriptVm::JscTrusted {
            ensure!(
                files
                    .player
                    .with_file_name("jsc")
                    .join("JavaScriptCore.dll")
                    .is_file(),
                "This editor has no JavaScriptCore runtime. Install the complete Windows x64 editor."
            );
        }
        progress("Using the engine and mod runtime included with the editor".into());
        return Ok(files);
    }
    let source = whatever_engine::development_root();
    ensure!(
        source.join("player/Cargo.toml").is_file()
            && source.join("runtime/guest/src/lib.rs").is_file(),
        "This editor installation is missing its engine support files. Reinstall the complete Whatever editor distribution."
    );
    let target = source_player_target(&source, release)?;
    let mut cargo = Command::new("bun");
    cargo.env("CARGO_TARGET_DIR", &target);
    cargo
        .current_dir(&source)
        .args(["tools/build-native.ts", "--runtime-only"]);
    if release {
        cargo.arg("--release");
    }
    run(
        &mut cargo,
        if release {
            "Building the release player and launcher…"
        } else {
            "Preparing the player…"
        },
        progress,
    )?;
    let suffix = std::env::consts::EXE_SUFFIX;
    let profile = if release { "release" } else { "debug" };
    let binaries = target.join(profile);
    let runtime = binaries.join("runtime-bin");
    run(
        Command::new("bun")
            .current_dir(&source)
            .arg("tools/native-libraries.ts")
            .arg("--source")
            .arg(&binaries)
            .arg("--output")
            .arg(&runtime),
        "Collecting the player's native libraries…",
        progress,
    )?;
    if cfg!(windows) && vm == ScriptVm::JscTrusted {
        run(
            Command::new("powershell.exe")
                .current_dir(&source)
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-File",
                    "tools/setup-jsc.ps1",
                    "-Destination",
                ])
                .arg(project::portable_path(&runtime.join("jsc"))),
            "Verifying and staging JavaScriptCore for Windows x64…",
            progress,
        )?;
    }
    let files = RuntimeFiles {
        player: runtime.join(format!("Whatever{suffix}")),
        launcher: runtime.join(format!("whatever-launcher{suffix}")),
        libraries: Some(runtime),
        license: source.join("LICENSE"),
    };
    files.validate()?;
    Ok(files)
}

/// A normal game developer only chooses a destination; the editor owns its support payload.
pub fn build_game(
    project: &Project,
    runtime_kit: Option<&Path>,
    destination: &Path,
    mut progress: impl FnMut(String),
) -> anyhow::Result<PathBuf> {
    // Serialize builds of one project, including builds from a second Studio or wmod.
    let directory = project.path.parent().context("missing project directory")?;
    let lock = whatever_engine::sandbox::resolve_contained(directory, ".whatever/build.lock")?;
    std::fs::create_dir_all(lock.parent().context("missing local settings directory")?)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock)?;
    lock.try_lock()
        .context("This project is already building")?;
    let target = project.build.target;
    let mut source = Project::open(&project.path)?;
    let number = source.next_number(target)?;
    progress(format!("{} · build {number}", target.concrete().label()));
    let mut request = project.clone();
    request.game = source.game.clone();
    request.build.numbers.clear();
    request.build.number = Some(number);
    if target == BuildTarget::Android {
        request.platform.android.version_code = Some(number);
    }
    let output = export_request(&request, runtime_kit, destination, progress)?;
    // Re-read to preserve changes to project settings made while exporting.
    source
        .record_build(target, number)
        .context("Export finished but the project counter could not be saved")?;
    Ok(output)
}

fn export_request(
    project: &Project,
    runtime_kit: Option<&Path>,
    destination: &Path,
    mut progress: impl FnMut(String),
) -> anyhow::Result<PathBuf> {
    let store = if project.distribution() == Distribution::MicrosoftStore {
        Some(crate::microsoft_store::Package::prepare(project)?)
    } else {
        None
    };
    let target = project.build.target;
    let mut request = project.clone();
    // Keep platform credentials and mappings out of unrelated builds.
    request.platform = project.platform.for_export(target, project.distribution());
    if target == BuildTarget::Web {
        return crate::web::export(&request, runtime_kit, destination, progress);
    }
    if !target.supports_jsc() && request.build.script_vm == ScriptVm::JscTrusted {
        progress(format!(
            "{} uses QuickJS. Keeping the project's desktop preference.",
            target.label()
        ));
        request.build.script_vm = ScriptVm::Wasm;
    }
    let project = &request;
    let vm = project.build.script_vm;
    progress(format!("Script runtime: {}", vm.label()));
    if vm == ScriptVm::JscTrusted {
        progress(
            "Only load trusted mods. JavaScriptCore has no hard Wasm memory or instruction limits."
                .into(),
        );
    }
    if project.build.target == BuildTarget::Xbox {
        return crate::xbox::export_xbox(project, runtime_kit, destination, progress);
    }
    if matches!(target, BuildTarget::Android | BuildTarget::Ios) {
        return crate::mobile::export(project, runtime_kit, destination, progress);
    }
    // Keep an imported kit alive until its binaries have been staged.
    let kit;
    let files = if runtime_kit.is_some() || !target.is_host() {
        kit = crate::kits::resolve(target, runtime_kit, &mut progress)?;
        progress("Packaging game with the selected player…".into());
        RuntimeFiles::from_bundle(&kit.root, target)?
    } else {
        progress("Validating project and scenes…".into());
        project.for_build()?;
        prepare(true, vm, &mut progress)?
    };
    progress("Packaging mods and branding the launcher…".into());
    let output = export_files_with(project, &files, destination, |layout, launcher| {
        if let Some(store) = store {
            store.pack(layout, launcher, &mut progress)?;
        }
        Ok(())
    })?;
    progress(format!(
        "Build complete: {}",
        project::display_path(&output)
    ));
    Ok(output)
}

fn matching_player(player: &Path) -> bool {
    let Some(built) = player.metadata().and_then(|m| m.modified()).ok() else {
        return false;
    };
    if !cfg!(windows) {
        return true;
    }
    [
        "whatever_engine.dll",
        "whatever_script_vm.dll",
        "whatever_render_deps.dll",
    ]
    .iter()
    .all(|dll| {
        player
            .with_file_name(dll)
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t <= built)
    })
}

pub fn prepare_player(vm: ScriptVm, progress: impl FnMut(String)) -> anyhow::Result<PathBuf> {
    prepare_player_for(&std::env::current_exe()?, vm, progress)
}

/// Use the same player discovery when Studio is hosted by a separate test executable.
pub fn prepare_player_for(
    exe: &Path,
    vm: ScriptVm,
    mut progress: impl FnMut(String),
) -> anyhow::Result<PathBuf> {
    progress(format!("Script runtime: {}", vm.label()));
    // The Windows development editor keeps the shared engine DLLs mapped.
    // Rebuilding the workspace here can try to relink those running binaries.
    if installed()?.is_none() {
        vm.check_host()?;
        let player = exe.with_file_name(format!("Whatever{}", std::env::consts::EXE_SUFFIX));
        if exe.file_stem().is_some_and(|s| s == "whatever-editor") && matching_player(&player) {
            if cfg!(windows)
                && vm == ScriptVm::JscTrusted
                && !exe.with_file_name("jsc/JavaScriptCore.dll").is_file()
            {
                run(
                    Command::new("powershell.exe")
                        .current_dir(whatever_engine::development_root())
                        .args([
                            "-NoProfile",
                            "-NonInteractive",
                            "-File",
                            "tools/setup-jsc.ps1",
                            "-Destination",
                        ])
                        .arg(project::portable_path(&exe.with_file_name("jsc"))),
                    "Staging JavaScriptCore for Play",
                    &mut progress,
                )?;
            }
            progress(format!(
                "Using development player {}",
                project::display_path(&player)
            ));
            return Ok(player);
        }
    }
    Ok(prepare(false, vm, &mut progress)?.player)
}
