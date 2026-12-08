# Xbox Series X in Developer Mode

The proposed 0.10.0 target is a sideloaded x64 UWP player on a Series X. The first playable milestone is the existing physics demo running from WPAKs with its existing controller bindings. The editor and `wmod` stay on the development PC. Microsoft says the Xbox Store no longer accepts new UWP games. Retail distribution would be a separate project through [ID@Xbox](https://learn.microsoft.com/en-us/windows/uwp/xbox-apps/frequently-asked-questions).

## First frame on the console

Start with a small Visual Studio UWP app containing a XAML `SwapChainPanel` and a diagnostic text label. Keep the label usable even if graphics initialization fails. Link a small Rust library exposing a C interface, select only the wgpu DX12 backend, and give it the panel's `ISwapChainPanelNative` interface on the UI thread. The pinned wgpu 23.0.1 already exposes `SurfaceTargetUnsafe::SwapChainPanel`. Its DX12 backend requests a device at feature level 11.0, which matches [Microsoft's documented Series X|S UWP support](https://learn.microsoft.com/en-us/previous-versions/windows/uwp/xbox-apps/system-resource-allocation).

Deploy x64 to the signed-in Series X with Visual Studio's [Remote Machine target](https://learn.microsoft.com/en-us/previous-versions/windows/uwp/xbox-apps/development-environment-setup). Draw a triangle with a WGSL shader and change its color on a controller button press. Record the adapter, backend and first failing initialization step on screen. Run it once from Dev Home with the debugger detached. A successful hardware-presented frame exercises activation, Rust linkage, the shader compiler, the surface and controller input together. If the panel opens but the frame fails, use a native D3D12 clear in the same package to distinguish a device or swap-chain failure from a wgpu failure.

## First mod on the console

Run the engine-owned QuickJS Wasm guest with a tiny packaged TypeScript mod. Have the mod call an existing engine API and show the result in the diagnostic label. The current [VM](../script-vm/src/runtime.rs) compiles its guest with Wasmtime and Cranelift at startup. Successful Rust type checking says nothing about whether the resulting machine code can run in the app container.

Test Wasmtime's [Pulley interpreter](https://docs.wasmtime.dev/examples-pulley.html) as the first console candidate. Enable the `pulley` feature and select `pulley64` specifically for this test. Keep raw mod sources, guest import checks, per-mod isolation, memory limits and fuel. Measure cold script load and simulation tick time with the debugger detached before adopting it. If compilation dominates startup, evaluate building the engine-owned guest into version-matched Pulley bytecode on the PC. Never accept precompiled Wasmtime artifacts from mods.

## Integrating the player

| Area | Work to do once the experiments pass |
|---|---|
| Window and presentation | Let the UWP host own activation, panel lifetime, size and redraw. Split surface creation and the redraw callback out of [WgpuContext](../engine/src/renderer/context.rs), which currently holds a winit window even on the frame-acquisition worker. Reuse scene rendering and the startup progress messages. |
| Input and lifecycle | Map Windows.Gaming.Input controller readings into the existing button, axis and action state. Forward suspend and resume to the simulation. Test disconnection, held buttons across resume and a cold launch after termination. |
| Content and saves | Read the project, loose mod metadata and pack catalog from the package's installed location. Put logs, saves and optional user content in the app's local folder. Keep the [WPAK format and VFS paths](PACKING.md). The [install directory is read-only](https://learn.microsoft.com/en-us/windows/apps/develop/files/file-access-permissions). |
| Deployment | Activate the player directly from the package manifest. Keep the desktop launcher, editor and CLI off the console. Audit the UWP executable and native library imports before packaging. Add the target to the shared exporter behind the editor and `wmod package` once the player works. |
| Remaining platform services | Verify audio output and network capabilities independently. Use a controller-accessible masked password field and the system keyboard for encrypted packs. Start with an unencrypted test export so password entry cannot hide a renderer or VM failure. |

Keep platform decisions at the player boundary. Rust sets `target_os = "windows"` for UWP too, so Windows-only code that uses HWNDs, credential dialogs or desktop loading paths needs a narrower condition. Mod authors should not need Xbox-specific source changes to run the physics demo.

## Reproducing the host checks

The development PC has Visual Studio Community with the C++ UWP component, Windows SDK 10.0.26100.0 with MakeAppx, and Rust nightly with `rust-src`. Rust's [x64 UWP target is Tier 3](https://doc.rust-lang.org/stable/rustc/platform-support/uwp-windows-msvc.html) and has no prebuilt standard library. Run these checks in a fresh PowerShell in the repository. The flags below apply only to that shell and override the desktop workspace preference for dynamic Rust libraries.

```powershell
$env:RUSTFLAGS = '-C panic=abort'
cargo +nightly-2026-09-15 check --locked '-Zbuild-std=std,panic_abort' --target x86_64-uwp-windows-msvc -p whatever-script-vm
cargo +nightly-2026-09-15 check --locked '-Zbuild-std=std,panic_abort' --target x86_64-uwp-windows-msvc -p wgpu@23.0.1
```

Both checks passed on this PC. Cargo reported future Rust compatibility warnings in wgpu 23 and Naga. Neither check links a player, validates package imports, or exercises the Xbox GPU or VM.
