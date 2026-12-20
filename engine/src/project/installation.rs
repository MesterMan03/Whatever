use anyhow::{Context, ensure};
use std::path::{Path, PathBuf};

pub fn distribution_root() -> anyhow::Result<Option<PathBuf>> {
    let executable = std::env::current_exe()?;
    let directory = executable.parent().context("executable directory")?;
    #[cfg(target_os = "macos")]
    if let Some(resources) = app_resources(directory)
        && resources.join("distribution.json").is_file()
    {
        return Ok(Some(resources));
    }
    Ok([Some(directory), directory.parent()]
        .into_iter()
        .flatten()
        .find(|root| root.join("distribution.json").is_file())
        .map(Path::to_path_buf))
}

pub(super) use whatever_platform::tooling::binary_directory;

// These dependencies are loaded dynamically, so the PE import walker cannot
// discover them. Only ship the pinned files, never a developer's whole folder.
pub const JSC_LIBRARIES: &[&str] = &[
    "JavaScriptCore.dll",
    "icudt77.dll",
    "icuin77.dll",
    "icuuc77.dll",
    "msvcp140.dll",
    "msvcp140_2.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
];

pub(super) fn stage_jsc(source: &Path, destination: &Path) -> anyhow::Result<()> {
    let source = source.join("jsc");
    ensure!(
        source.is_dir() && !source.is_symlink(),
        "missing private JavaScriptCore runtime at {}. Rebuild or update the Windows runtime kit.",
        source.display()
    );
    for name in JSC_LIBRARIES {
        let file = source.join(name);
        ensure!(
            file.is_file(),
            "missing JavaScriptCore dependency {}",
            file.display()
        );
        super::deployment::copy_tree(&file, &destination.join("jsc").join(name))?;
    }
    std::fs::write(
        destination.join("jsc/JSC-LICENSES.txt"),
        include_str!("../../resources/JSC-LICENSES.txt"),
    )?;
    Ok(())
}

#[cfg(target_os = "android")]
static ANDROID_VM: std::sync::OnceLock<super::ScriptVm> = std::sync::OnceLock::new();

/// Called by NativeActivity with the signed APK asset, before loading any project.
#[cfg(target_os = "android")]
pub fn set_android_script_vm(vm: super::ScriptVm) -> anyhow::Result<()> {
    anyhow::ensure!(
        *ANDROID_VM.get_or_init(|| vm) == vm,
        "Android script runtime changed"
    );
    Ok(())
}

#[cfg(target_os = "android")]
pub(crate) fn installed_script_vm() -> anyhow::Result<Option<super::ScriptVm>> {
    Ok(Some(ANDROID_VM.get().copied().unwrap_or_default()))
}

#[cfg(target_os = "macos")]
pub(super) fn app_resources(directory: &Path) -> Option<PathBuf> {
    directory
        .ends_with("Contents/MacOS")
        .then(|| directory.with_file_name("Resources"))
}

pub(super) fn player_manifest(directory: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(resources) = app_resources(directory) {
        return resources.join("native-libraries.json");
    }
    directory.join("native-libraries.json")
}

/// Only an exported player's own binary manifest can pin the desktop VM.
/// Neither the working directory nor an opened project is trusted for this.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub(crate) fn installed_script_vm() -> anyhow::Result<Option<super::ScriptVm>> {
    if cfg!(target_vendor = "uwp") {
        return Ok(None); // The Xbox player pins its VM at compile time.
    }
    let exe = std::env::current_exe()?;
    let directory = exe.parent().context("missing player directory")?;
    let manifest = player_manifest(directory);
    let bytes = match std::fs::read(&manifest) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    #[derive(serde::Deserialize)]
    struct Selection {
        script_vm: Option<super::ScriptVm>,
    }
    Ok(serde_json::from_slice::<Selection>(&bytes)
        .with_context(|| format!("read runtime selection in {}", manifest.display()))?
        .script_vm)
}

/// Both debug and release source builds can use checkout resources. Relocated
/// executables must use their installed payload, even on a developer's machine.
pub fn development_resource(relative: &str) -> Option<PathBuf> {
    let source = crate::development_root().canonicalize().ok()?;
    if !source.join("Cargo.toml").is_file() {
        return None;
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| source.join("target"));
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let in_target = source
        .join(target)
        .canonicalize()
        .is_ok_and(|dir| exe.starts_with(dir));
    // Cargo runs test harnesses directly from the build directory, which
    // can live on another volume. Only trust harnesses of this checkout.
    let cargo_test = || {
        exe.parent().is_some_and(|p| p.ends_with("deps"))
            && std::env::var_os("CARGO_MANIFEST_DIR")
                .and_then(|dir| PathBuf::from(dir).canonicalize().ok())
                .is_some_and(|dir| dir.starts_with(&source) && dir.join("Cargo.toml").is_file())
    };
    if !in_target && !cargo_test() {
        return None;
    }
    let resource = source.join(relative);
    resource.exists().then_some(resource)
}

/// The package collector records the player's complete private dependency closure.
pub(super) fn player_libraries(directory: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let manifest = player_manifest(directory);
    let names: Vec<String> = if manifest.is_file() {
        let info: serde_json::Value = serde_json::from_slice(&std::fs::read(&manifest)?)?;
        ensure!(info["format"] == 1, "unsupported native library manifest");
        serde_json::from_value(info["player"].clone())?
    } else {
        let mut files: Vec<String> = [
            "whatever_engine",
            "whatever_script_vm",
            "whatever_render_deps",
            // The Windows x64 player opens this provider on demand.
            "amd_fidelityfx_dx12",
        ]
        .into_iter()
        .map(|name| {
            format!(
                "{}{name}{}",
                std::env::consts::DLL_PREFIX,
                std::env::consts::DLL_SUFFIX
            )
        })
        .filter(|name| directory.join(name).is_file())
        .collect();
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if (name.starts_with("std-") || name.starts_with("libstd-"))
                && name.ends_with(std::env::consts::DLL_SUFFIX)
            {
                files.push(name);
            }
        }
        files
    };
    names
        .into_iter()
        .map(|name| {
            ensure!(
                !name.is_empty()
                    && Path::new(&name)
                        .file_name()
                        .is_some_and(|file| file == name.as_str())
                    && !name.contains(['/', '\\', ':']),
                "invalid native library filename"
            );
            let file = directory.join(name);
            ensure!(file.is_file(), "missing native library {}", file.display());
            Ok(file)
        })
        .collect()
}

pub(super) fn write_library_manifest(
    directory: &Path,
    files: &[PathBuf],
    build: Option<(super::ScriptVm, super::BuildTarget)>,
) -> anyhow::Result<()> {
    let names = files
        .iter()
        .map(|file| {
            file.file_name()
                .context("native library filename")?
                .to_str()
                .context("native library name is not UTF-8")
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    let mut info = serde_json::json!({"format":1,"player":names});
    if let Some((vm, target)) = build {
        info["script_vm"] = serde_json::to_value(vm)?;
        if target.os() == "windows" && vm == super::ScriptVm::JscTrusted {
            info["jsc"] = serde_json::to_value(JSC_LIBRARIES)?;
        }
    } else if let Some((bridge, _, _)) =
        whatever_platform::gaming::steam_files(std::env::consts::OS)
        && directory.join(bridge).is_file()
    {
        // Player kits carry the bridge for later exports. Only games that
        // opt in to Steam include it in their player dependencies.
        info["extensions"] = serde_json::json!([bridge]);
    }
    std::fs::write(
        directory.join("native-libraries.json"),
        serde_json::to_vec_pretty(&info)?,
    )?;
    Ok(())
}
