# Building for another device

Choose **Project & build settings → Build → Platform**, a player kit and an output folder.
Use a separate folder per platform. Desktop platforms offer **Standalone** and **Steam**.
Windows x64 also offers **Microsoft Store** and macOS ARM64 offers **App Store**. The sub-platform control disappears when only one format is available.
Studio remembers the choice locally in `.whatever/`. It also remembers a separate output
folder for each project, platform and sub-platform in your local editor settings.
Use **Browse** to change the folder for the current selection. CLI builds can specify
`--target windows --sub-platform steam` or `--target macos --sub-platform app-store`.
Use `--sub-platform standalone` to leave a configured Steam App ID out of the export.

In `whatever.wproject`, iOS and Mac App Store share `[platform.apple]` for their bundle ID,
encryption declaration, Game Center switch and [store mappings](scripting/game-services.md).
Steam uses `[platform.steam]`. Mac Standalone and Steam use the bundle ID and omit the store settings.
Older `[platform.ios]` settings migrate on save. A distinct `[platform.macos].bundle_id`
is preserved as a Mac override. Clear it to use the shared ID.
Exporting keeps all settings in the source project and includes only the selected platform's
settings and supported services in the native game's `packs/manifest.json`.
Native games discover installed mods under `mods/` and do not ship or read `whatever.wproject`.

The release version comes from `[mod].version` in `mods/core/mod.toml`.
Each successful export updates one counter under `[build.numbers]` in `whatever.wproject`.
Commit these counters with the project. Each OS and architecture has its own sequence,
starting at 1. Sub-platforms share the same sequence. Play and failed exports consume no number.
The native game catalog records a fixed `runtime.build_number` for the console command `version` and
the `buildNumber` property of the script init event. iOS uses `ios-aarch64` in `[build.numbers]`.
Older iOS build numbers move there on save or export, keeping the higher value.
Android continues above any existing explicit version code. For a previously published app
with an automatically derived code, seed the counter with the last shipped code before exporting.

## Player kits

- **Automatic** uses the included player on the host. A source build prepares the host player locally. Other targets use the cached player or download `WhateverPlayer-<platform>-<architecture>.zip` from [Whatever releases](https://github.com/MesterMan03/Whatever/releases) at the pinned release version. The macOS-only 0.17.2 patch uses 0.17.1 for Windows, Linux, Android and iOS. Otherwise the kit version matches the editor. The downloader needs curl on PATH and never searches for another release.
- **Import ZIP** and **Folder** use a trusted local kit for the selected target. A folder must have `distribution.json` at its root. The kit selection resets when you change platforms or restart Studio. CLI users can pass `--runtime <folder-or-zip>`.
- The editor checks the declared engine version, OS and CPU. This is a compatibility check. Only import binaries and sources you trust. Downloads live under `Whatever/players/<version>` in the user's cache directory.
- Windows x64 and Android kits can include JavaScriptCore. macOS and iPhone exports use the system framework when you select JavaScriptCore. Targets without it automatically use QuickJS while keeping your desktop preference. An explicit incompatible CLI runtime selection fails. Play always runs locally.
- For a Linux or macOS build exported on Windows, transfer and unpack the ZIP inside the output folder. It preserves the launcher and player execute permissions. Cross-exporting to Windows sets the filename and game icon but embedding PE resources requires a Windows host. Apple desktop builds are ad hoc signed by their build host. Distribution signing and notarization are separate.

```sh
wmod package path/to/game --target linux --output dist/linux
wmod package path/to/game --target macos --runtime WhateverPlayer-macos-arm64.zip --output dist/mac
wmod package path/to/game --target windows --runtime path/to/kit --output dist/windows
```

The output parent directory must exist. Web and Xbox use their own [Web](WEB.md) and [Xbox](XBOX_UWP.md) exporters.

## Steamworks and Game Center

These are opt-in client services. In project settings, enter your Steam App ID or enable Game Center and set the Apple bundle ID. Give each achievement and leaderboard a stable game key and enter its published ID for each supported store. The [game services examples](scripting/game-services.md) show the equivalent `whatever.wproject` tables. A game can ship to both stores from one project. Leave the corresponding provider off for a standalone release.

### Steam on Windows x64, Linux x64 and macOS ARM64

1. Define achievements and boards in Steamworks, publish the definitions and set the board sort order. Use the achievement **API name** and the leaderboard name. Enable client score writes for boards that accept client scores. Never put a publisher key in a project.
2. In **Build → Steam**, follow [Sign in to Steamworks](https://partner.steamgames.com/downloads/list) and download the SDK from Valve. Choose **Choose SDK ZIP…** for the original archive or **Choose sdk folder…** for the extracted folder containing `redistributable_bin`. The editor checks the SDK for the selected platform. It saves the path in your user preferences. The project records only the App ID and published mappings. **Clear path** restores environment-based discovery.

For the CLI or a build agent, set `WHATEVER_STEAM_SDK_ZIP` to an absolute archive path or `STEAM_SDK_LOCATION` to the absolute extracted `sdk` directory. The editor's saved selection takes priority, followed by the ZIP variable and then the folder variable.

```powershell
$env:WHATEVER_STEAM_SDK_ZIP = (Resolve-Path "$HOME/Downloads/steamworks_sdk_165.zip").Path
wmod package ./runner --target windows --sub-platform steam --output ./dist/runner
```

3. Check `bin/native-libraries.json`. A Steam build adds the engine's Steamworks Rust bridge and the target's `steam_api64.dll`, `libsteam_api.so` or `libsteam_api.dylib`. The exporter writes `steam_appid.txt` beside the launcher for local testing. Remove this file from the Steam depot before publishing. Distribute Valve's library only under your SDK agreement.
4. Launch through Steam with an account that owns the app. For editor Play, start Steam and choose either SDK source. Play caches the matching redistributable outside the project and provides the child process with `SteamAppId` and `SteamGameId`. For a manual development launch, set these to the same decimal ID. Initialization checks the active App ID. A missing SDK, inactive Steam client or mismatched ID leaves services unavailable and the game playable.

For a read-only smoke test, choose **Use Spacewar (480)** in a test project. In **Achievements**, add a key named `winner` with the Steam API name `ACH_WIN_ONE_GAME`. Use `Achievements.status("winner")` from the client core. Expect `"locked"` or `"unlocked"` once Steam is ready. Allow a few seconds for the overlay to attach. This is Valve's shared test app. Use your own App ID and published API names for release.

On your own app, verify a fresh unlock, restart and check that the store still reports it. Try a slower time after a personal best and check the ranking in the store. A submitted score may leave the ranking unchanged. See [Steamworks stats and achievements](https://partner.steamgames.com/doc/api/ISteamUserStats).

### Game Center on iOS and Mac App Store

Open **Build → iOS ARM64** or **Build → macOS ARM64 → App Store** to edit the same Apple settings.
Use **Apple encryption declaration** to set `platform.apple.uses_non_exempt_encryption`.
The exporter writes the Boolean to `ITSAppUsesNonExemptEncryption` in both plists.
Leaving the choice unset omits the key. Review the complete app and its dependencies on both platforms before choosing a value.
See [Apple’s export guidance](https://developer.apple.com/documentation/security/complying-with-encryption-export-regulations).
This declaration is independent of pack password protection.

When Game Center is enabled, both exports use the same Swift host. Xcode builds a signed
GameKit library under `Contents/Frameworks` on macOS and links the host into the iPhone app.

In **Build → iOS ARM64**, set **Home screen name** (`platform.apple.label`) to a short title.
Leaving it empty uses the project name. The iOS counter supplies `CFBundleVersion` automatically
and the game version supplies `CFBundleShortVersionString`.

Enable the capability for the matching App ID and configure your achievements and leaderboards in App Store Connect. Sign with a team and provisioning profile that allow Game Center. Each Apple exporter adds GameKit, the Game Center entitlement and the authentication UI only when enabled. The native host handles sign-in. Test with a signed-in sandbox account, cancelled login, a change of account and a launch without connectivity. See [GameKit authentication](https://developer.apple.com/documentation/gamekit/authenticating-a-player).

## Microsoft Store for Windows PC

Select **Windows x64 → Microsoft Store**. On a Windows build machine, install the October 2026
Microsoft GDK or newer. Studio detects `Microsoft GDK\bin\makepkg.exe` under Program Files.
For a custom installation, set `WHATEVER_MAKEPKG` to the absolute path of the executable.
The same exporter is available from the CLI.

```sh
wmod package ./game --target windows --sub-platform microsoft-store --output ./store-build
```

Leave all identity fields empty to build with a stable local test identity derived from the game ID.
For a Store listing, copy the exact values from **Partner Center → Game setup → Identity**.
Studio saves those fields in `whatever.wproject`. The following example uses placeholders.

```toml
[platform.microsoft_store]
package_name = "YOUR_PACKAGE_IDENTITY_NAME"
publisher = "CN=YOUR_PUBLISHER_ID"
publisher_display_name = "YOUR_PUBLISHER_DISPLAY_NAME"
store_id = "YOUR_STORE_ID"
```

**Additional identifiers** accepts the paired `title_id` (eight hex digits) and `msa_app_id`
for games with those identifiers. Set `content_id` if you need to reuse the GUID assigned to a
previous submission. These fields supply packaging metadata. Xbox services require their own integration.

Studio creates the Windows game with its branded launcher, generates `MicrosoftGame.config`,
logos and a splash screen from the project icon, and runs MakePkg in PC MSIXVC2 mode.
The package version is `major.minor.windowsBuild.0`. The third field shares the Windows x64
counter with Standalone and Steam. Each version field must fit in 0–65535.
A failed MakePkg run leaves the previous build and counter intact.

Keep the `.msixvc`, `.ekb` and validator XML together in the output's **Store** folder.
Use the package for local testing or submit that folder separately with a real Partner Center
identity. Follow Microsoft's [PC packaging and sideloading guide](https://learn.microsoft.com/en-us/gaming/gdk/docs/features/common/packaging/overviews/packaging-getting-started-for-pc-msixvc2?view=gdk-2610)
for device setup, installation and submission. For console Developer Mode, use [Xbox x64](XBOX_UWP.md).

## macOS Xcode

All three options under **macOS ARM64** generate `Game.xcodeproj`. Keep each export in its own folder.

| Sub-platform | CLI `--sub-platform` | Mac app configuration |
| --- | --- | --- |
| Standalone | `standalone` | Hardened runtime for direct distribution |
| Steam | `steam` | Hardened runtime, Steamworks libraries and Steam overlay entitlements |
| App Store | `app-store` | App Sandbox, optional Game Center and the Apple encryption declaration |

Only Steam enables `com.apple.security.cs.disable-library-validation` and
`com.apple.security.cs.allow-dyld-environment-variables`. See [Valve’s platform guide](https://partner.steamgames.com/doc/store/application/platforms).
For local Steam testing in Xcode, set `SteamAppId` and `SteamGameId` in the Game scheme’s Run environment.
The exported development file `steam_appid.txt` stays outside the app.

For builds with **only trusted mods**, choose
**JavaScriptCore (trusted mods only)** or pass `--script-vm jsc-trusted`.
macOS provides the framework. Keep the default QuickJS runtime for untrusted mods
that need Wasm memory and instruction limits.

Set the bundle ID and open `Game.xcodeproj`
on a Mac. Choose your signing team for the Game target. The build phase packages
the player and its libraries, game content, app icon and entitlements in the app.
The Xcode project stages the manifest in `bin/native-libraries.json`. The built app reads
its runtime selection from `Contents/Resources/native-libraries.json`. Only the player and
its dynamic libraries go in `Contents/MacOS`. The app also needs `Contents/Resources/build.json`
so the player writes logs outside the signed app. Regenerate older projects with the 0.17.1
exporter and matching player kit to get both changes.
The macOS build counter supplies the bundle version. Select the Game scheme to run or archive.
For Standalone or Steam, archive in Xcode and follow [Apple’s notarization instructions](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)
for Developer ID distribution. For App Store, distribute through App Store Connect. Exporting a project does not submit the app.

## Android

In **Build → Android Universal**, set the package name and launcher label. These overrides also apply to CLI builds. Core’s `[mod].version` supplies the visible version name, and the project icon supplies the launcher icon. To keep existing installations updatable, keep the same package name and signing key. Changing the package name creates a separate app with separate saves.

```toml
[platform.android]
package_name = "com.example.mygame"
label = "My Game"
```

Omit any field to use its default. The exporter derives the package name from `engine.whatever.game.g` and the game ID with hyphens replaced by underscores. The label defaults to the project name. The platform counter supplies the version code up to 2100000000. The generated `build.json` records the effective identifier, label and version code.

Install a JDK and Android SDK Platform 36 with Build Tools 36 or newer in Android Studio's SDK Manager. Set `JAVA_HOME` to the JDK root or put java and keytool on PATH. Set `ANDROID_HOME` for a nonstandard SDK path. The default paths are `%LOCALAPPDATA%/Android/Sdk`, `~/Library/Android/sdk` and `~/Android/Sdk`.

```sh
wmod package path/to/game --target android --output dist/android
adb devices
adb -s emulator-5554 install -r dist/android/game_id.apk
```

Substitute your device serial and game ID. Open the game from the launcher. The exporter builds one APK containing ARM64 and x86-64 players, aligns the libraries and verifies the APK signature. It uses a persistent development key at `Whatever/android/debug.keystore` in your local app data. Keep that key to install updates over earlier builds. The APK is for direct installation. Play Store bundles and production signing are outside this exporter.

Use Android 9 or newer with Vulkan 1.1 and sufficient graphics limits for the scene. Both Android ABIs default to QuickJS running in Wasmtime. For a game where **all mods are trusted**, select **JavaScriptCore (trusted mods only)** or pass `--script-vm jsc-trusted`. The exporter includes the matching cache and native libraries and pins the selection in the signed APK's `assets/script-vm`. JavaScriptCore does not enforce the Wasm memory or instruction limits. Use `--script-vm wasm` to build with isolation again.

The bundled Android JavaScriptCore requires 4 KB memory pages. On devices with other page sizes, including 16 KB, the player selects QuickJS before starting the game. Trusted APKs contain caches for both paths. Check the startup log for the active runtime. Android JavaScriptCore uses ES2019 output and lacks some newer built-ins, including BigInt and Array.prototype.at. Test scripts on both runtimes before shipping.

For emulator testing use hardware graphics and a Vulkan-capable host. A windowless test session can run with `emulator -avd YOUR_AVD -no-window -no-snapshot -read-only -gpu host`. Run `adb devices` in another terminal to find its serial.

For on-device timing, run `adb shell setprop debug.whatever.stats 1` before launching the app. Use `adb logcat -s RustStdoutStderr` for two-second frame and simulation summaries. Level 2 also enables GPU queries where supported and adds profiling overhead. The GPU value is the latest delayed sample. Compare runs with `adb shell setprop debug.whatever.queue 1` or `2` to select the requested Vulkan queue depth. Set both properties to `0` and relaunch to restore defaults.

Android requests two frames in flight by default. When consecutive frames use the same mesh draws, the renderer can reuse the validated commands while still updating camera, light and instance data. To measure this separately, launch once with `adb shell setprop debug.whatever.bundles 0` and again with `adb shell setprop debug.whatever.bundles 1` (the default). Use the same view and graphics settings for both runs.

## iPhone

```sh
wmod package path/to/game --target ios --output dist/iphone
```

1. Copy the entire exported folder to the Mac. Install Xcode 27 or newer with support for the iPhone's installed iOS version, launch it once and install iOS support.
2. A release kit includes `libwhatever_mobile.a`. If you used the development source kit below, install stable Rust using [rustup](https://rustup.rs/), open Terminal in the exported folder and run `bash build-player.sh` first. The first compilation needs network access to Cargo dependencies.
3. Open `Game.xcodeproj`. In **Xcode → Settings → Apple Accounts**, add your Apple Account. Click the project, select the **Game** target and open **Signing & Capabilities**. Enable **Automatically manage signing** and pick your team. Use a unique bundle identifier such as `com.yourname.unod` if Xcode reports a conflict.
4. Connect and unlock your iPhone, accept the trust prompt and select the phone as the run destination. If prompted, enable **Settings → Privacy & Security → Developer Mode** on the phone, restart it and confirm.
5. Press **⌘R**. The project targets an ARM64 iPhone on iOS 27 or newer and uses Xcode's installed iPhoneOS SDK. An Apple silicon simulator needs a different library. Rebuilding the export replaces the folder, including any Xcode signing changes.

The Swift host uses one UIKit window scene, a Metal layer and a display link targeting 60 FPS. The drawable uses up to two pixels per point. Touch and UI coordinates use the full view and receive safe insets separately. On a device, check that the game appears in landscape, that touches line up near both screen edges, and that switching away and returning restores the same session. Xcode should log `Presented first mobile frame` once the first scene renders.

On a fresh launch, look for `using bundled script cache` for each scripted mod.
If you see `Binding types` or `Compiling scripts`, the device is processing sources.
Check that `GameData/script-cache` reached the app bundle, and rebuild the export
with matching editor and player compiler inputs after changing scripts or SDKs.

See Apple's [device setup](https://developer.apple.com/documentation/xcode/running-your-app-on-simulated-or-physical-devices) and [Developer Mode instructions](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device).

Both native mobile players launch the client in landscape, use game packs, private storage and the native graphics backend, and deliver touch, pointer and controller events. Check `Platform.capabilities.touch` to enable touch controls and `Input.gamepads` for current controller state. iOS reads extended gamepads exposed by Apple's Game Controller framework. Some Bluetooth devices have several pairing modes and only appear to games in a compatible mode. Android registers a controller on its first gamepad button or joystick event. Both players clear held inputs when suspended. Mouse capture, vibration, microphone input, desktop presence and password-protected packs are unavailable on mobile. iOS runs the default QuickJS Wasm guest with Pulley.

On iOS, offer a return to the title screen and let the player leave via the system gesture. The player ignores `Window.close()` on iOS. On Android it finishes the activity.

For a game where **all mods are trusted**, select **JavaScriptCore (trusted mods only)** or pass `--script-vm jsc-trusted`. The exporter packages matching module caches and records the selection in the signed app’s `native-libraries.json`. The iOS player calls the public system JavaScriptCore API without requesting JIT privileges. This backend has no hard memory, fuel or time limit for scripts. Use QuickJS for untrusted mods.

To measure a device build, set `WHATEVER_MOBILE_STATS=1` in the Xcode scheme’s Run environment. The console and `Library/Application Support/logs/latest.log` report actual tick and frame rates, 95th percentile tick and frame durations and average stage times in milliseconds every two seconds. Frame counts measure submissions. Use Instruments’ Game Performance template to check display cadence and GPU execution. Compare the same scene and preset without GPU frame capture or Metal validation enabled.

### iPhone audio and multiplayer

The iPhone host activates a playback audio session, mixes with other apps and feeds stereo PCM to AVAudioEngine. Playback continues with the silent switch on. Set `WHATEVER_MOBILE_STATS=1` to log the first non-silent stereo buffer consumed by AVAudioSourceNode. Check the speaker and headphones, switch outputs while playing and resume after an interruption.

The iPhone client uses Network.framework for QUIC and TLS 1.3, Security.framework for server validation and CryptoKit for SHA-256. It connects to the same Whatever servers using the same packet schema. Strict trust uses system roots. Explicit trust on first use remembers the authenticated server key for self-signed servers. An operator-supplied CA file and hosting a listener are unavailable on iPhone. Allow Local Network access when connecting to a LAN server. Test a reliable message, an unreliable datagram, reconnect and rejection of an unexpected key.

The kit builder compiles the embedded QuickJS guest to Pulley bytecode on the build host. The iPhone runs the interpreter and accepts only plain WPAK files.

## Preparing local kits from this checkout

Build the matching SDK and guest first. Use the same checkout for the player, launcher, engine libraries and packaging tools.

```sh
bun install --frozen-lockfile
bun run build:runtime
bun run build:guest

# Current desktop. Substitute .exe on Windows.
bun run build:native --release
bun tools/native-libraries.ts --source target/release --output target/release/runtime-bin
target/release/wmod runtime-kit --player target/release/runtime-bin/Whatever --launcher target/release/runtime-bin/whatever-launcher --source . --output target/player.zip

# Android. Set ANDROID_NDK_HOME to an installed NDK r28 or newer.
rustup target add aarch64-linux-android x86_64-linux-android
bun run build:android

# iPhone on macOS with Xcode
rustup target add aarch64-apple-ios
bun run build:ios

# Optional unpublished iPhone source kit from a desktop checkout
bun run build:ios --source
```

The Android kit builder downloads a pinned JSC Android archive from Maven Central, checks its SHA-256 digest and stages both ABIs with the NDK's C++ runtime. The editor needs only the finished kit. A QuickJS-only APK leaves these extra libraries out.

The builder also stages x86-only Cargo overrides in the build directory. These align compiled code on 16 KB emulator images and supply explicit Vulkan wait values for GFXStream. Review them when updating Wasmtime, Cranelift or wgpu. ARM64 and the Cargo registry stay unchanged.

Import `target/android-player`, `target/ios-player` or `target/ios-source` as a folder. The source kit copies engine sources and the embedded guest into the export. It is intended for local development. Release CI ships the prebuilt iPhone library and checks an unsigned device build with Xcode.
