//! NativeActivity needs no classes.dex, Gradle project or installed NDK at export time.
use crate::{kits::Stage, mobile::xml};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::Command,
};
use whatever_engine::project::{self, Project, ScriptVm, portable_path};
use whatever_platform::{NativePlatform, Platform, tooling::background_command};
use zip::{ZipWriter, write::SimpleFileOptions};

fn sdk() -> Result<PathBuf> {
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Some(path) = env::var_os(var).filter(|p| !p.is_empty()) {
            return Ok(PathBuf::from(path));
        }
    }
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let path = if cfg!(windows) {
        PathBuf::from(env::var_os("LOCALAPPDATA").context("missing LOCALAPPDATA")?)
            .join("Android/Sdk")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Android/sdk")
    } else {
        home.join("Android/Sdk")
    };
    ensure!(path.is_dir(), "set ANDROID_HOME to your Android SDK folder");
    Ok(path)
}

fn latest(dir: &Path, prefix: &str, required: &str) -> Result<PathBuf> {
    fs::read_dir(dir)
        .with_context(|| format!("install Android SDK components in {}", dir.display()))?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let version = path
                .file_name()?
                .to_str()?
                .strip_prefix(prefix)?
                .split('.')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            path.join(required).is_file().then_some((version, path))
        })
        .max()
        .map(|(_, path)| path)
        .with_context(|| format!("missing {required} in {}", dir.display()))
}

fn run(dir: &Path, command: &mut Command) -> Result<()> {
    let name = command.get_program().to_string_lossy().into_owned();
    let result = background_command(command)
        .current_dir(portable_path(dir))
        .output()
        .with_context(|| {
            format!("run {name}. Install Android SDK Build Tools and set JAVA_HOME to a JDK")
        })?;
    ensure!(
        result.status.success(),
        "{name} failed: {} {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(())
}

pub(super) struct Metadata {
    pub id: String,
    pub code: u32,
    pub label: String,
}

impl Metadata {
    pub fn new(p: &Project, version: &semver::Version) -> Result<Self> {
        let settings = &p.platform.android;
        let label = settings.launcher_label(&p.game.name);
        ensure!(
            !label.trim().is_empty() && !label.chars().any(char::is_control),
            "Android launcher label must be a non-empty line of text"
        );
        Ok(Self {
            id: settings.package(&p.game_id())?,
            code: settings.code(version)?,
            label: label.to_owned(),
        })
    }
}

const ABIS: [&str; 2] = ["arm64-v8a", "x86_64"];

fn libraries(vm: ScriptVm) -> &'static [&'static str] {
    match vm {
        ScriptVm::Wasm => &["libwhatever_mobile.so"],
        ScriptVm::JscTrusted => &["libwhatever_mobile.so", "libjsc.so", "libc++_shared.so"],
    }
}

pub(super) fn check_runtime(kit: &Path, vm: ScriptVm) -> Result<()> {
    for abi in ABIS {
        for library in libraries(vm) {
            ensure!(
                kit.join(abi).join(library).is_file(),
                "Missing {abi}/{library}. Import an Android kit with {} support.",
                vm.label()
            );
        }
    }
    if vm == ScriptVm::JscTrusted {
        ensure!(
            kit.join("NOTICE.toolchain").is_file(),
            "Missing Android kit NOTICE.toolchain"
        );
    }
    Ok(())
}

pub(super) fn package(
    p: &Project,
    metadata: &Metadata,
    version: &semver::Version,
    root: &Path,
    kit: &Path,
    apk: &str,
) -> Result<()> {
    let sdk = sdk()?;
    let exe = env::consts::EXE_SUFFIX;
    let tools = latest(&sdk.join("build-tools"), "", &format!("aapt2{exe}"))?;
    let android = latest(&sdk.join("platforms"), "android-", "android.jar")?;
    let jdk = env::var_os("JAVA_HOME")
        .map(|dir| PathBuf::from(dir).join("bin"))
        .unwrap_or_default();
    let aapt = tools.join(format!("aapt2{exe}"));
    let stage = Stage::new(root)?;
    let dir = &stage.0;
    let Metadata { id, code, label } = metadata;
    let label = xml(label);
    fs::write(
        dir.join("AndroidManifest.xml"),
        format!(
            r#"<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="{id}" android:versionCode="{code}" android:versionName="{version}">
  <uses-sdk android:minSdkVersion="28" android:targetSdkVersion="36"/>
  <uses-feature android:name="android.hardware.vulkan.version" android:version="0x00401000" android:required="true"/>
  <uses-feature android:name="android.hardware.gamepad" android:required="false"/>
  <uses-permission android:name="android.permission.INTERNET"/>
  <application android:hasCode="false" android:allowBackup="false" android:extractNativeLibs="false" android:label="{label}" android:icon="@drawable/icon" android:theme="@android:style/Theme.Material.NoActionBar.Fullscreen">
    <activity android:name="android.app.NativeActivity" android:exported="true" android:screenOrientation="sensorLandscape" android:configChanges="orientation|screenSize|keyboardHidden|keyboard|navigation|density|uiMode|smallestScreenSize">
      <meta-data android:name="android.app.lib_name" android:value="whatever_mobile"/>
      <intent-filter><action android:name="android.intent.action.MAIN"/><category android:name="android.intent.category.LAUNCHER"/></intent-filter>
    </activity>
  </application>
</manifest>"#
        ),
    )?;
    fs::create_dir_all(dir.join("res/drawable-nodpi"))?;
    project::game_icon(p)?
        .resize_to_fill(192, 192, image::imageops::FilterType::Lanczos3)
        .save(dir.join("res/drawable-nodpi/icon.png"))?;
    run(
        dir,
        Command::new(&aapt).args(["compile", "--dir", "res", "-o", "icons.zip"]),
    )?;
    run(
        dir,
        Command::new(&aapt)
            .args(["link", "-I"])
            .arg(android.join("android.jar"))
            .args([
                "--manifest",
                "AndroidManifest.xml",
                "-o",
                "base.apk",
                "icons.zip",
            ]),
    )?;
    let game = dir.join("game.zip");
    project::archive_game(&root.join("Game"), &game, &[])?;
    fs::remove_dir_all(root.join("Game"))?;
    {
        let zip = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join("base.apk"))?;
        let mut zip = ZipWriter::new_append(zip)?;
        let stored =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("assets/script-vm", stored)?;
        zip.write_all(p.build.script_vm.id().as_bytes())?;
        if p.build.script_vm == ScriptVm::JscTrusted {
            zip.start_file("assets/JSC-LICENSES.txt", stored)?;
            zip.write_all(include_bytes!("../../engine/resources/JSC-LICENSES.txt"))?;
            zip.start_file("assets/NOTICE.toolchain", stored)?;
            std::io::copy(&mut fs::File::open(kit.join("NOTICE.toolchain"))?, &mut zip)?;
        }
        zip.start_file("assets/game.zip", stored)?;
        std::io::copy(&mut fs::File::open(&game)?, &mut zip)?;
        let mut digest = Sha256::new();
        std::io::copy(&mut fs::File::open(game)?, &mut digest)?;
        zip.start_file("assets/game.sha256", stored)?;
        zip.write_all(&digest.finalize())?;
        for abi in ABIS {
            for library in libraries(p.build.script_vm) {
                zip.start_file(format!("lib/{abi}/{library}"), stored)?;
                std::io::copy(&mut fs::File::open(kit.join(abi).join(library))?, &mut zip)?;
            }
        }
        zip.finish()?;
    }
    run(
        dir,
        Command::new(tools.join(format!("zipalign{exe}"))).args([
            "-P",
            "16",
            "4",
            "base.apk",
            "aligned.apk",
        ]),
    )?;
    let keys = NativePlatform::local_data()
        .context("Android signing directory")?
        .join("Whatever/android");
    fs::create_dir_all(&keys)?;
    let key = keys.join("debug.keystore");
    if !key.exists() {
        run(
            dir,
            Command::new(jdk.join(format!("keytool{exe}")))
                .args(["-genkeypair", "-keystore"])
                .arg(&key)
                .args([
                    "-storepass",
                    "android",
                    "-keypass",
                    "android",
                    "-alias",
                    "androiddebugkey",
                    "-keyalg",
                    "RSA",
                    "-keysize",
                    "2048",
                    "-validity",
                    "10000",
                    "-dname",
                    "CN=Android Debug,O=Whatever,C=US",
                ]),
        )?;
    }
    let signer = |action: &str| {
        let mut cmd = Command::new(jdk.join(format!("java{exe}")));
        cmd.arg("-jar")
            .arg(tools.join("lib/apksigner.jar"))
            .arg(action);
        cmd
    };
    run(
        dir,
        signer("sign").arg("--ks").arg(key).args([
            "--ks-pass",
            "pass:android",
            "--v4-signing-enabled",
            "false",
            "--out",
            "signed.apk",
            "aligned.apk",
        ]),
    )?;
    run(dir, signer("verify").arg("signed.apk"))?;
    fs::rename(dir.join("signed.apk"), root.join(apk))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_kit_requires_both_abis_and_only_stages_trusted_libraries_on_request() -> Result<()> {
        let stage = Stage::new(&env::temp_dir())?;
        let kit = &stage.0;
        assert!(project::BuildTarget::Android.supports_jsc());
        assert_eq!(libraries(ScriptVm::Wasm), &["libwhatever_mobile.so"]);
        for abi in ABIS {
            fs::create_dir(kit.join(abi))?;
            fs::write(kit.join(abi).join("libwhatever_mobile.so"), "player")?;
        }
        check_runtime(kit, ScriptVm::Wasm)?;
        assert!(check_runtime(kit, ScriptVm::JscTrusted).is_err());
        fs::write(kit.join("NOTICE.toolchain"), "notice")?;
        for abi in ABIS {
            fs::write(kit.join(abi).join("libjsc.so"), "vm")?;
            assert!(check_runtime(kit, ScriptVm::JscTrusted).is_err());
            fs::write(kit.join(abi).join("libc++_shared.so"), "runtime")?;
        }
        check_runtime(kit, ScriptVm::JscTrusted)
    }
}
