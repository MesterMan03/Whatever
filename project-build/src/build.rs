use anyhow::{Context, ensure};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use whatever_engine::project::{self, BuildTarget, Project, RuntimeFiles, ScriptVm, export_files};

fn run(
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
    Ok(project::distribution_root()?.map(|root| RuntimeFiles::from_bundle(&root)))
}

fn prepare(
    release: bool,
    vm: ScriptVm,
    progress: &mut impl FnMut(String),
) -> anyhow::Result<RuntimeFiles> {
    vm.check_host()?;
    if let Some(files) = installed()? {
        files.validate()?;
        if vm == ScriptVm::JscTrusted {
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
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                source.join(path)
            }
        })
        .unwrap_or_else(|| source.join("target"));
    // An editor-only Cargo build can leave a player linked against a different
    // feature set. Rebuild that player away from all mapped development DLLs.
    let target = if cfg!(windows) && !release {
        target.join("editor-play")
    } else {
        target
    };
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
    if vm == ScriptVm::JscTrusted {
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
    let vm = project.build.script_vm;
    vm.check_host()?;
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
    if let Some(kit) = runtime_kit {
        return project::export(project, kit, destination);
    }
    progress("Validating project and scenes…".into());
    let project = project.for_build()?;
    let files = prepare(true, vm, &mut progress)?;
    progress("Packaging mods and branding the launcher…".into());
    let output = export_files(&project, &files, destination)?;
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
            if vm == ScriptVm::JscTrusted && !exe.with_file_name("jsc/JavaScriptCore.dll").is_file()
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
