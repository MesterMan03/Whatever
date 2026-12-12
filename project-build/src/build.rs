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
    if let Some(stderr) = child.stderr.take() {
        use std::io::BufRead;
        for line in std::io::BufReader::new(stderr).lines() {
            progress(line?);
        }
    }
    ensure!(
        child.wait()?.success(),
        "{description} failed; see the build log"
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
    let mut cargo = Command::new("bun");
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

pub fn prepare_player(vm: ScriptVm, mut progress: impl FnMut(String)) -> anyhow::Result<PathBuf> {
    progress(format!("Script runtime: {}", vm.label()));
    Ok(prepare(false, vm, &mut progress)?.player)
}
