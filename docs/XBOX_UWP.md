# Xbox UWP

Export on a Windows PC and run the game on an Xbox in Developer Mode. The editor and `wmod` use the same x64 player and packaging pipeline.

## Export a game

Install the Windows SDK for MakeAppx. In the editor, open **Project & Build Settings**, set **Build target** to **Xbox (UWP x64)**, then choose **Build Game** and an empty output folder. The editor saves the target in the project.

To select Xbox for a single command-line export, run the following from the repository root. Create the parent output directory first.

```powershell
wmod package games/physics_demo --target xbox --output builds/physics-xbox
```

The output includes an unsigned development MSIX, its unpacked `Layout/`, and the x64 Visual C++ framework in `Dependencies/`. The project ID determines the package identity and save-data namespace. Unencrypted exports include PC-prepared script caches. Password-protected exports compile scripts after the player unlocks the packs.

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

| Source | Responsibility |
|---|---|
| [player/uwp/Host.cpp](../player/uwp/Host.cpp) | XAML window, swap chain panel, input, frame scheduling and suspend/resume |
| [player/uwp/src/lib.rs](../player/uwp/src/lib.rs) | Rust entry points connecting the host to the renderer and simulation |
| [platform/src/xbox.rs](../platform/src/xbox.rs) | D3D12 surface, package paths and writable storage |
| [script-vm/src/linked_guest.rs](../script-vm/src/linked_guest.rs) | Loading the engine VM embedded in the player DLL |
| [project-build/src/xbox.rs](../project-build/src/xbox.rs) | Game branding, manifest generation and MSIX export |
