use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use whatever_engine::project::{self, Project, ScriptVm, game_icon, portable_path, publish};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const FRAMEWORK: &str = "Microsoft.VCLibs.x64.14.00.appx";

fn identity(id: &str) -> String {
    let readable: String = id
        .chars()
        .take(17)
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let hash = format!("{:x}", Sha256::digest(id.as_bytes()));
    format!("Whatever.Game.{readable}.{}", &hash[..16])
}
fn version(value: &str) -> Result<String> {
    let v = semver::Version::parse(value).context("invalid game version in Build Settings")?;
    ensure!(
        [v.major, v.minor, v.patch].into_iter().all(|n| n <= 65535),
        "Xbox version fields must fit in 0..65535"
    );
    Ok(format!("{}.{}.{}.0", v.major, v.minor, v.patch))
}
fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
const TRUSTED_JSC: &str = "xbox-jsc-trusted";

fn trusted_runtime(meta: &serde_json::Value, requested: bool) -> Result<bool> {
    // Older exporters reject format 2 instead of silently omitting JSC.
    if !requested && meta["format"] == 1 && meta["script_vm"].is_null() {
        return Ok(false);
    }
    ensure!(
        requested && meta["format"] == 2 && meta["script_vm"] == TRUSTED_JSC,
        "Xbox kit does not match the selected script runtime. Choose the matching kit or omit --runtime."
    );
    Ok(true)
}

fn manifest(p: &Project, framework: &str, trusted: bool) -> Result<String> {
    ensure!(
        !p.game.name.trim().is_empty(),
        "Xbox display name cannot be empty"
    );
    let company = if p.game.company.trim().is_empty() {
        "Whatever Development"
    } else {
        &p.game.company
    };
    Ok(format!(
        include_str!("../resources/xbox-manifest.xml"),
        identity = identity(&p.game_id()),
        version = version(&p.game.version)?,
        title = xml(&p.game.name),
        company = xml(company),
        framework = xml(framework),
        code_generation = if trusted {
            "\n    <Capability Name=\"codeGeneration\"/>"
        } else {
            ""
        }
    ))
}
fn run(cmd: &mut Command, what: &str) -> Result<()> {
    whatever_platform::tooling::background_command(cmd);
    let out = cmd.output().with_context(|| format!("start {what}"))?;
    ensure!(
        out.status.success(),
        "{what} failed ({})\n{}\n{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}
fn sdk_tool() -> Result<PathBuf> {
    let bin = std::env::var_os("WindowsSdkDir")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("ProgramFiles(x86)").map(|p| PathBuf::from(p).join("Windows Kits/10"))
        })
        .context("locate Windows SDK")?
        .join("bin");
    let mut found = Vec::new();
    if let Ok(entries) = fs::read_dir(bin) {
        for e in entries.flatten() {
            let path = e.path().join("x64/MakeAppx.exe");
            if let Ok(parts) = e
                .file_name()
                .to_string_lossy()
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                && path.is_file()
            {
                found.push((parts, path));
            }
        }
    }
    if let Some((_, path)) = found.into_iter().max() {
        return Ok(path);
    }
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|p| p.join("MakeAppx.exe"))
        .find(|p| p.is_file())
        .context("Xbox exports need MakeAppx.exe from the Windows SDK")
}
fn runtime(
    explicit: Option<&Path>,
    trusted: bool,
    progress: &mut impl FnMut(String),
) -> Result<PathBuf> {
    if let Some(p) = explicit {
        return Ok(p.to_owned());
    }
    if let Some(root) = project::distribution_root()? {
        return Ok(root.join(if trusted {
            "resources/xbox-x64-jsc"
        } else {
            "resources/xbox-x64"
        }));
    }
    let tool = if trusted {
        "tools/xbox-player/package-jsc.ts"
    } else {
        "tools/xbox-player/build-kit.ts"
    };
    let script = project::development_resource(tool).context("Xbox runtime kit missing. Use the complete Windows editor distribution or --runtime <xbox-kit>")?;
    let root = script
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .context("checkout root")?;
    progress("Checking the Xbox player kit…".into());
    let mut command = Command::new("bun");
    command
        .current_dir(portable_path(root))
        .arg(portable_path(&script));
    if trusted {
        command.arg("--kit-only");
    }
    run(&mut command, "prepare Xbox runtime kit")?;
    Ok(root.join(if trusted {
        "target/xbox-jsc/kit"
    } else {
        "target/xbox-player/kit"
    }))
}
struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Build an unsigned x64 Developer Mode package and a loose, directly deployable layout.
pub(crate) fn export_xbox(
    p: &Project,
    kit: Option<&Path>,
    destination: &Path,
    mut progress: impl FnMut(String),
) -> Result<PathBuf> {
    ensure!(
        whatever_platform::tooling::SUPPORTS_XBOX_EXPORT,
        "Xbox exports currently require Windows and the Windows SDK"
    );
    let tool = sdk_tool()?;
    let requested = p.build.script_vm == ScriptVm::JscTrusted;
    let kit = runtime(kit, requested, &mut progress)?
        .canonicalize()
        .context("open Xbox runtime kit")?;
    let meta: serde_json::Value =
        serde_json::from_slice(&fs::read(kit.join("kit.json")).context("missing Xbox kit.json")?)?;
    ensure!(
        meta["engine_version"] == VERSION,
        "Xbox runtime kit does not match this engine ({VERSION})"
    );
    let trusted = trusted_runtime(&meta, requested)?;
    let manifest = manifest(
        p,
        meta["vclibs_min_version"]
            .as_str()
            .context("Xbox kit framework version")?,
        trusted,
    )?;
    let dest = std::path::absolute(destination)?;
    let parent = dest
        .parent()
        .context("choose an output folder")?
        .canonicalize()
        .context("build parent folder must exist")?;
    let dest = parent.join(dest.file_name().context("build folder name")?);
    ensure!(
        !p.path.starts_with(&dest) && !kit.starts_with(&dest) && !dest.starts_with(&kit),
        "destination overlaps the project or kit"
    );
    for root in p.roots()? {
        ensure!(
            !root.starts_with(&dest) && !dest.starts_with(&root),
            "destination overlaps a mod"
        );
    }
    if let Ok(md) = fs::symlink_metadata(&dest) {
        ensure!(
            md.is_dir() && !md.file_type().is_symlink(),
            "choose an ordinary build folder"
        );
        let owned = fs::read(dest.join("build.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .is_some_and(|m| {
                m["target"] == "xbox"
                    && m["game_id"] == p.game_id()
                    && dest.join("Layout/AppxManifest.xml").is_file()
            });
        ensure!(
            owned || fs::read_dir(&dest)?.next().is_none(),
            "choose an empty folder or a previous Xbox build of this game"
        );
    }
    let stage = parent.join(format!(
        ".whatever-xbox-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&stage)?;
    let _guard = Stage(stage.clone());
    let source = stage.join("package-input");
    fs::create_dir_all(source.join("Assets"))?;
    progress("Packing selected mods and game branding…".into());
    whatever_engine::packing::pack_game_content(p, &source.join("Game"))?;
    #[cfg(windows)]
    if meta["fxc_archive"] == 1 && !p.build.encrypt_packs {
        progress("Compiling Xbox shaders…".into());
        // Older kits omit this optional input. Never search mod folders for it.
        let ui_shader = fs::read_to_string(kit.join("egui.wgsl")).ok();
        match whatever_engine::renderer::precompile_xbox_shaders(
            &source.join("Game"),
            ui_shader.as_deref(),
            &mut progress,
        ) {
            Ok(count) => progress(format!("Packed {count} precompiled Xbox shader stages")),
            Err(err) => progress(format!("Shaders will compile on Xbox ({err:#})")),
        }
    }
    if trusted {
        for file in project::JSC_LIBRARIES
            .iter()
            .copied()
            .chain(["ICU-LICENSE.txt", "JSC-COPYING.LIB.txt"])
        {
            fs::copy(kit.join(file), source.join(file))
                .with_context(|| format!("copy trusted Xbox runtime file {file}"))?;
        }
    }
    for file in [
        "XboxPlayer.exe",
        "whatever_engine.dll",
        "LICENSE",
        "RUNTIME-LICENSES.md",
    ] {
        fs::copy(kit.join(file), source.join(file))
            .with_context(|| format!("copy Xbox kit file {file}"))?;
    }
    let icon = game_icon(p)?;
    for (name, size) in [("Store", 50), ("Icon", 44), ("Tile", 150)] {
        icon.resize_to_fill(size, size, image::imageops::FilterType::Lanczos3)
            .save(source.join(format!("Assets/{name}.png")))?;
    }
    fs::write(source.join("AppxManifest.xml"), manifest)?;
    let package = stage.join(format!("{}.msix", identity(&p.game_id())));
    progress("Creating and validating the Xbox MSIX…".into());
    run(
        Command::new(&tool)
            .args(["pack", "/d"])
            .arg(portable_path(&source))
            .arg("/p")
            .arg(portable_path(&package)),
        "pack Xbox MSIX",
    )?;
    run(
        Command::new(&tool)
            .args(["unpack", "/p"])
            .arg(portable_path(&package))
            .arg("/d")
            .arg(portable_path(&stage.join("Layout"))),
        "prepare loose Xbox layout",
    )?;
    fs::remove_dir_all(&source)?;
    fs::create_dir(stage.join("Dependencies"))?;
    fs::copy(
        kit.join(FRAMEWORK),
        stage.join("Dependencies").join(FRAMEWORK),
    )
    .context("copy Xbox C++ framework dependency")?;
    let mut build = serde_json::json!({"target":"xbox","arch":"x64","build_number":p.build_number(),"game_id":p.game_id(),"engine_version":VERSION,"identity":identity(&p.game_id())});
    build["script_vm"] = if trusted { TRUSTED_JSC } else { "wasm" }.into();
    fs::write(stage.join("build.json"), serde_json::to_vec_pretty(&build)?)?;
    publish(&stage, &dest)?;
    progress(format!(
        "Xbox build complete: {}",
        project::display_path(&dest)
    ));
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kit_must_match_the_selected_vm() -> Result<()> {
        let standard = serde_json::json!({"format":1});
        let trusted = serde_json::json!({"format":2, "script_vm":TRUSTED_JSC});
        assert!(!trusted_runtime(&standard, false)?);
        assert!(trusted_runtime(&standard, true).is_err());
        assert!(trusted_runtime(&trusted, false).is_err());
        assert!(trusted_runtime(&trusted, true)?);
        assert!(
            trusted_runtime(
                &serde_json::json!({"format":1,"script_vm":TRUSTED_JSC}),
                true
            )
            .is_err()
        );
        assert!(trusted_runtime(&serde_json::json!({"format":2}), true).is_err());
        Ok(())
    }
    #[test]
    fn distinct_stable_package_names() {
        assert_eq!(identity("test_game"), identity("test_game"));
        assert_ne!(identity("test_game"), identity("test-game"));
        assert!(identity(&"long".repeat(99)).len() <= 50);
    }
    #[test]
    fn version_and_xml() {
        assert_eq!(version("1.2.3-beta.1").expect("version"), "1.2.3.0");
        assert!(version("1.65536.0").is_err());
        assert!(version("abc").is_err());
        assert_eq!(xml("A & B <HD>"), "A &amp; B &lt;HD&gt;");
    }
}
