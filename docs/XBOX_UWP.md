# Xbox Series X in Developer Mode

The 0.10.0 Xbox target packages a Whatever project for sideloading in Developer Mode. Each game uses the shared x64 UWP player and the same WPAK format as a desktop build. The editor and `wmod` stay on the development PC. Microsoft says the Xbox Store no longer accepts new UWP games. Retail distribution would be a separate project through [ID@Xbox](https://learn.microsoft.com/en-us/windows/uwp/xbox-apps/frequently-asked-questions).

## Build and run the probe

Open [XboxProbe.vcxproj](../tools/xbox-probe/XboxProbe.vcxproj) in Visual Studio. Use **Release | x64**. Select [Remote Machine](https://learn.microsoft.com/en-us/previous-versions/windows/uwp/xbox-apps/development-environment-setup), the Xbox address shown in Dev Home and the Universal authentication option. Deploy, then start **Whatever Xbox Probe** from Dev Home for a run without the debugger. Local Machine runs the same package on a Windows PC for comparison.

The project builds the Rust DLLs with Bun, Cargo nightly and the Windows SDK. On a fresh checkout, build the embedded guest first with the repository's normal `bun run build:runtime` and `bun run build:guest` steps. From a Visual Studio Developer PowerShell, the following also generates the unsigned MSIX under `target/xbox-probe/packages/`. Development deployments use the loose layout and need no new signing certificate.

```powershell
msbuild tools/xbox-probe/XboxProbe.vcxproj /p:Platform=x64 /p:Configuration=Release
```

| What to look for | What it exercises |
|---|---|
| A green strip and “Native D3D12 clear presented” | Native device creation, command submission and presentation to a XAML panel independently of Rust. |
| A blue triangle and a named DX12 adapter | The project's pinned wgpu renders WGSL into a second panel. A software adapter is rejected. |
| Hold A on the first connected controller, then release it | The input label changes and the triangle turns orange while held, then blue. Disconnecting should update the label. |
| “Xbox mod returned 42” and three timings | The production VM loads the [test mod](../tools/xbox-probe/mods/xbox_probe/scripts/index.ts) and receives its `Engine.log` call. The label reports VM startup, source preparation (including which cache was used) and total script startup. |

The probe writes the latest results to its own `LocalState/native.txt`, `probe.txt` and `mod.txt` and to Visual Studio's Debug output. A missing triangle alongside a green strip narrows a failure to the wgpu path. A VM failure has its own diagnostic. This probe hardcodes the test mod entry and exercises no WPAK loading, simulation, audio or lifecycle integration.

## What the first build established

wgpu 23.0.1 exposes `SurfaceTargetUnsafe::SwapChainPanel`. Its DX12 backend requests feature level 11.0, which matches [Microsoft's documented Series X|S UWP support](https://learn.microsoft.com/en-us/previous-versions/windows/uwp/xbox-apps/system-resource-allocation). Selecting DX12 at runtime still left a hard dependency on desktop OpenGL in the original DLL. The [probe build](../tools/xbox-probe/build-gpu.ts) omits wgpu's Windows GL, Vulkan and RenderDoc Cargo feature edges in an isolated manifest under `target/`. It uses the upstream sources and versions from the workspace lockfile. The desktop dependency graph and Cargo registry stay unchanged.

Both the green strip and the wgpu triangle presented on the Series X (`SraKmd_arden`, DX12) and on the development PC (GTX 1660 Ti). The VM selects [Pulley](https://docs.wasmtime.dev/examples-pulley.html) only for the UWP probe feature, preserving the engine guest, import validation, isolation, memory limits and fuel.

The PC build now transpiles the fixture and packages a cache containing ordinary JS and compiler metadata. The VM checks the compiler/SDK/guest fingerprint, mod ID, source paths and contents, and the payload checksum before using it. Changed sources fall back to console compilation and an atomic entry in the app's local cache folder. Missing or damaged entries are disposable. Neither cache contains serialized Wasmtime machine code. The unencrypted player can bundle a source cache for each scripted mod.

| Series X launch, same mod | VM setup | Source preparation | Total script startup |
|---|---:|---:|---:|
| Before caching | 2,424 ms | 73,256 ms | 76,175 ms |
| First launch of cached package | 2,428 ms | 3 ms | 2,818 ms |

These are individual measurements of the script worker. Frame time and steady-state simulation performance remain unmeasured. To repeat the invalidation test on a development PC, run [test-cache.ps1](../tools/xbox-probe/test-cache.ps1) with `-Package <msix-path>`. It registers a disposable unpacked copy, verifies the bundled result of 42, edits only that copy, and verifies both the recompiled result of 48 and its subsequent local cache hit.

## Export a game

On Windows, open **Project & Build Settings**, choose **Xbox (UWP x64)** under **Build target**, then choose **Build Game** and an empty output folder. The choice is saved as `target = "xbox"` in the project's `[build]` section. Projects without this field use the desktop target. From the command line, an explicit target applies to that export only.

```powershell
wmod package games/physics_demo --target xbox --output builds/physics-xbox
```

Create the parent folder first. The Windows editor distribution supplies a prebuilt player. Install the Windows SDK for MakeAppx. From a source checkout, the first export builds the player with Visual Studio C++ UWP tools, Windows SDK 10.0.26100.0, Bun, the built embedded guest and Rust nightly-2026-09-15 with rust-src. Subsequent game exports reuse the kit. To prepare it separately, run `bun tools/xbox-player/build-kit.ts`. To supply a matching kit explicitly, pass `--runtime <kit-folder>` to `wmod package`.

The export contains an unsigned development MSIX, its unpacked `Layout/`, and the matching signed x64 Visual C++ framework in `Dependencies/`. The project ID determines a stable package identity and save-data namespace. The name, company and icon come from project settings. The numeric game version maps to `major.minor.patch.0` (prerelease and build metadata are omitted). Excluded mods stay out of the game. Unencrypted exports include precompiled script-source caches. Protected exports omit these plaintext caches and prompt for the build password at launch.

Use the SDK's [WinAppDeployCmd](https://learn.microsoft.com/en-us/windows/uwp/packaging/install-universal-windows-apps-with-the-winappdeploycmd-tool) on a PC paired with the console. Install the included framework if the device does not already have a compatible version. Give each game its own remote folder. Run these commands from the output directory.

```powershell
WinAppDeployCmd deployfiles -file "$PWD\Layout\AppxManifest.xml" -remotedeploydir PhysicsPlayground -ip <xbox-ip>
WinAppDeployCmd registerfiles -remotedeploydir PhysicsPlayground -ip <xbox-ip>
```

Start the game from Dev Home. The player supplies the installed Game folder, local app data, swap chain panel, controller readings and suspend/resume events. The Rust engine loads mods and runs the normal simulation.

The probe and exported game manifests request the restricted [expandedResources capability](https://learn.microsoft.com/windows/apps/package-and-deploy/app-capability-declarations). Coinwatch records the result of `HasExpandedResources` in `LocalState/player.txt`. For an existing installation, Dev Home also offers a per-title override under **View → View details → App type → Game**. Relaunch the title after changing it. The capability is intended here for sideloading in Developer Mode.

## Player behavior and limits

Coinwatch uses the engine's normal DX12 renderer, physics, mod loader and script dispatch. The host fits the entire 3840 × 2160 picture on Series X (1280 × 720 on other devices) to the TV while retaining the authored camera field of view. Logs and mod data go under the app's local folder. The UWP path resolver accepts the host's two application roots and checks descendants for reparse points without opening directory handles for canonicalization.

The player links an ahead-of-time compiled copy of the bundled engine VM. In shared resource mode, the same opening arena (274 entities) measured 2.6 simulation ticks/s under Pulley and 60.0 ticks/s with the linked VM. During a longer run with 299–304 entities, samples measured 48.5–50.0 ticks/s and 29–30 rendered frames/s. These are measurements on one Series X. Both rates are recorded separately in `LocalState/player.txt`.

A physical keyboard feeds the same mod key names and transition events as the desktop player. F1 shows the performance overlay and F2 opens the shared developer console. Use the keyboard to enter commands, navigate history and complete arguments. Opening the console clears held gameplay keys. Focus loss and suspend also clear held keys. Coinwatch supports WASD or arrow movement without requiring mouse capture. Mouse look and mouse buttons are currently desktop features.

On Series X the host selects a 3840 × 2160 swap chain from the hardware model. It records the active HDMI mode separately from rendered FPS and simulation ticks. On the tested Series X, HDMI reported 3840 × 2160 at 119.88 Hz. At the same 4K render resolution the XAML timer delivered 30 FPS. Scheduling one pending draw through the UI dispatcher instead measured 59.9 FPS with 279 entities, 59.8 simulation ticks/s, and shared resources. Rendered FPS measures completed player frames and does not count HDMI scanouts. The Xbox graphics team's [discussion of 120 Hz presentation](https://github.com/libsdl-org/SDL/issues/6765) points to the GDK with Xbox extensions for high-refresh game output.

This development host reads the first controller. Multiplayer controller assignment and rumble remain open. Audio output, disconnect and suspend/resume need hands-on verification.

## Reproducing the host checks

The development PC has Visual Studio Community with the C++ UWP component, Windows SDK 10.0.26100.0 with MakeAppx, and Rust nightly with `rust-src`. Rust's [x64 UWP target is Tier 3](https://doc.rust-lang.org/stable/rustc/platform-support/uwp-windows-msvc.html) and has no prebuilt standard library. Run these checks in a fresh PowerShell in the repository. The flags below apply only to that shell and override the desktop workspace preference for dynamic Rust libraries.

```powershell
$env:RUSTFLAGS = '-C panic=abort'
cargo +nightly-2026-09-15 check --locked '-Zbuild-std=std,panic_abort' --target x86_64-uwp-windows-msvc -p whatever-script-vm
cargo +nightly-2026-09-15 check --locked '-Zbuild-std=std,panic_abort' --target x86_64-uwp-windows-msvc -p wgpu@23.0.1
```

Both checks passed on this PC. Cargo reported future Rust compatibility warnings in wgpu 23 and Naga. Neither check links a player, validates package imports, or exercises the Xbox GPU or VM.
