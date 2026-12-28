# Xbox UWP

Export on a Windows PC and run the game on an Xbox in Developer Mode. The editor and `wmod` use the same x64 player and packaging pipeline.

## Export a game

Install the Windows SDK for MakeAppx. In the editor, open **Project & Build Settings**, select **Xbox x64** under **Build → Platform**, then choose **Build Game** and an empty output folder. The editor remembers the target locally for this checkout.

To select Xbox for a single command-line export, run the following from the repository root. Create the parent output directory first.

```powershell
wmod package games/physics_demo --target xbox --output builds/physics-xbox
```

The output includes an unsigned development MSIX, its unpacked `Layout/`, and the x64 Visual C++ framework in `Dependencies/`. The project ID determines the package identity and save-data namespace. Unencrypted exports include PC-prepared script caches. Password-protected exports compile scripts after the player unlocks the packs.

### Precompiled shader stages

On Windows the exporter checks for `fxc_archive = 1` in the Xbox kit metadata. For an unencrypted export it reads WGSL from the finished packs, prepares the same material, camera and built-in sources as the renderer, translates the stages with Naga and compiles the HLSL with FXC. Kits with `egui.wgsl` also supply the interface renderer’s own shader. The kit stages this file from its pinned egui-wgpu dependency for offline compilation of both output formats. Only the compiled stages go into `Layout/Game/xbox-fxc.bin`. The exporter reports the number of unique compiled stages. Password-protected exports omit the archive to keep compiled versions of protected shaders out of the clear. Older kits still work without it.

The Xbox build tools apply the lookup to the kit’s own staged copy of wgpu-hal. The player reads the archive from the installed Game directory before it creates the renderer. It checks bounds and the archive checksum. A stage is reusable only when the generated HLSL, entry point, target profile and compiler flags all match. Missing or invalid data, changed sources and additional stages take the normal compilation path. No per-user shader store is required.

The player still validates and translates the WGSL, constructs pipeline descriptions and asks the GPU driver to create the pipelines. For a fixed display preset, [material warmup](SHADER.md) can also skip sample counts the player cannot select.

Use `LocalState/logs/latest.log` to check `installed Xbox shader bytecode` at startup and cumulative `Xbox shader bytecode` hits and misses at frames 1, 120 and 1800. A stage may serve several pipelines. `compute_misses` gives the number of misses for internal compute stages. It is included in `misses`. For a load-time comparison, use the same scene, display mode and log markers and report the pipeline count alongside the elapsed time.

## Deploy to the console

Pair the PC with the Xbox using the address shown in Dev Home. Install the included framework if the console needs it. From the export directory, copy and register the loose layout with the Windows SDK deployment tool. Use a separate remote directory for each game. [WinAppDeployCmd reference](https://learn.microsoft.com/en-us/windows/uwp/packaging/install-universal-windows-apps-with-the-winappdeploycmd-tool)

```powershell
WinAppDeployCmd deployfiles -file "$PWD\Layout\AppxManifest.xml" -remotedeploydir PhysicsPlayground -ip <xbox-ip>
WinAppDeployCmd registerfiles -remotedeploydir PhysicsPlayground -ip <xbox-ip>
```

Launch the game from Dev Home. The player reads the first connected controller. On a physical keyboard, F1 opens the performance overlay and F2 opens the developer console. The engine log is in the app’s `LocalState/logs/latest.log`.

## Build the player from source

The installed Windows editor includes the Xbox player kit. For a source build, install the Visual Studio C++ UWP tools, Windows SDK 10.0.26100.0, Bun, and Rust nightly-2026-09-15 with `rust-src`. Build the embedded runtime and guest first. A source export builds the kit on demand, or you can build it directly.

```powershell
bun run build:runtime
bun run build:guest
bun tools/xbox-player/build-kit.ts
```

The kit is written to `target/xbox-player/kit/`. Pass `--runtime <kit-folder>` to `wmod package` to select a matching kit explicitly.

## Trusted JavaScriptCore development

QuickJS Wasm is the default. For trusted projects, choose
**Project & Build Settings → Script runtime → JavaScriptCore (trusted mods only)**
with **Xbox (UWP x64)** as the target, then select **Build Game**.
For a single export, use the installed CLI from the repository root.

```powershell
wmod package games/coinwatch --target xbox --script-vm jsc-trusted --output builds/coinwatch-xbox
```

The Windows editor ships both `resources/xbox-x64` and `resources/xbox-x64-jsc`.
An explicit `--runtime` kit must match the selected VM. The JSC export uses
a dedicated x64 player and adds the
[`codeGeneration` capability](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/app-capability-declarations).
The choice is compiled into the player and applies to every loaded mod.
Read [the sandbox limits](SANDBOX.md) before running it. Use a separate project
ID and deployment directory when keeping both builds on a console.

For source builds, use the prerequisites above plus PowerShell 7, Git, curl and a Windows
x64 Python 3.12 installation with pip. Run from the repository root. The first
build fetches the pinned WebKit sources and local compiler tools into
`target/xbox-jsc`. The source exporter prepares the kit automatically.
To prepare it in advance, set the Python path if needed and run the helper.

```powershell
bun run build:runtime
bun run build:guest
bun run build:native --release
$env:WHATEVER_JSC_PYTHON = (Get-Command python.exe).Source
bun tools/xbox-player/package-jsc.ts --kit-only
```

Deploy the resulting `Layout` as above. The package uses the locally built
standalone JavaScriptCore DLL. The desktop setup supplies ICU and Visual C++
dependencies. The helper keeps a separate trusted kit in `target/xbox-jsc/kit`.
QuickJS builds keep their player, Cargo output and kit under `target/xbox-player`.
Windows CI caches the standalone DLL, its two license files and a checksum in
`target/xbox-jsc/runtime`. The cache survives engine version changes. Editing
`build-jsc.ps1` (including its pinned WebKit revision or toolchain) or
`jsc-uwp.patch` selects a new cache. The helper verifies the files before
packaging. A clean runner rebuilds missing or damaged files from source.
The WebKit checkout and CMake tree stay local. The desktop WebKit archive
used for ICU and CRT libraries has a separate cache. `setup-jsc.ps1` checks
its pinned SHA-256 on each use. Cargo caches the VM compiler,
the two Xbox player builds and WebGPU build outputs separately from this DLL.
Windows CI selects content fingerprints on the pinned Xbox nightly. It
restores the matching `rust-src` files alongside the dependencies because
Cargo still checks build script inputs by timestamp. The two Xbox builds
share Cargo intermediates via `WHATEVER_XBOX_BUILD_DIR`, keep separate DLLs
and check the VM and linked guest in each one. The editor still assembles
and checks both kits for the current engine.

Check for `"script_vm": "xbox-jsc-trusted"` in `build.json` and
`Layout/JavaScriptCore.dll`. Press F1 on a keyboard to see the running VM.

The PC uses the existing engine compiler to prepare System.register modules
for JSC. The cache key distinguishes the module format from QuickJS, even if a
cache file is renamed. The player still checks the compiler, sources, payload
and component definitions. A cache miss or encrypted pack uses the console's
precompiled compiler guest. JSC generates native code locally during gameplay.

The port uses WebKit's generic event loop. Compilation and script execution
share the simulation thread. The Xbox build limits the size of DFG and FTL
compilation candidates and their inlining budgets to reduce long ticks.
Generated pages switch from writable to executable
through [VirtualProtectFromApp](https://learn.microsoft.com/en-us/windows/win32/api/memoryapi/nf-memoryapi-virtualprotectfromapp)
when the last writer finishes. WebKit's compiler uses Wasm types internally,
but the native backend disables the WebAssembly API for scripts.

All JavaScriptCore contexts in the Xbox player share an executable memory pool.
While a worker patches code, its whole page loses execute permission. A simulation
thread executing a different stub on that page can then fault. The player
serializes JavaScriptCore calls across the simulation and Orchestra workers,
including worker startup and idle teardown. Long compositions can delay a tick.
Keep jobs small and measure cold starts on the console.

To check this on hardware, warm up gameplay, submit three independent route
searches together while the simulation keeps running, and check that all three
finish. Repeat with warm workers and after more than 20 seconds of inactivity
to exercise context recreation. Check the game log for continued ticks and
the Dev Home crash reports for the package.

Check `LocalState/logs/latest.log` for `JSC installed code blocks`. The process
reports cumulative baseline, DFG and FTL code installations at tick 1 and every
600 ticks. Counts can include SDK and game functions, recompilations and
multiple mods. A zero count for a tier means the run has not demonstrated it.
The `baseline_peak_us`, `dfg_peak_us` and `ftl_peak_us` fields measure the
longest successful compile phase in each tier since launch, in microseconds.
These peaks can occur on different ticks and exclude final code installation.
Compare the same scene and input with QuickJS and report active tick time,
script time and the slowest ticks alongside TPS.

## Source reference

| Source | Responsibility |
|---|---|
| [player/uwp/Host.cpp](../player/uwp/Host.cpp) | XAML window, swap chain panel, input, frame scheduling and suspend/resume |
| [player/uwp/src/lib.rs](../player/uwp/src/lib.rs) | Rust entry points connecting the host to the renderer and simulation |
| [engine/src/renderer/xbox_shaders.rs](../engine/src/renderer/xbox_shaders.rs) | Offline FXC compilation during Xbox export |
| [tools/xbox-player/shaders.ts](../tools/xbox-player/shaders.ts) | DX12 backend staging and runtime lookup |
| [platform/src/xbox.rs](../platform/src/xbox.rs) | D3D12 surface, package paths and writable storage |
| [script-vm/src/linked_guest.rs](../script-vm/src/linked_guest.rs) | Loading the engine VM embedded in the player DLL |
| [project-build/src/xbox.rs](../project-build/src/xbox.rs) | Game branding, manifest generation and MSIX export |
