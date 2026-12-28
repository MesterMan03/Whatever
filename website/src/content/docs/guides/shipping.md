---
title: Package and share a game
description: Validate a mod collection and export a relocatable game with the editor or CLI.
---

## Check the project

```sh
wmod project check ./hello-game
```

The project manifest selects the mod collection and optional build settings:

```toml title="hello-game/whatever.wproject"
schema_version = 2
mods = ["mods/core"]
```

Add optional `icon = "branding/icon.png"` under `[build]` only after adding that file. Build settings also support `exclude_mods` for development-only mods; exclusions must preserve required dependencies and the startup scene.

## Build in the editor

In **Project & build settings → Project**, set the optional icon. Choose **Edit game details in core…** to change the company, game ID, display name or version in `mods/core/mod.toml`. Choose the OS and architecture under **Build → Platform**. For desktop builds select **Standalone** or **Steam**. Windows x64 also offers **Microsoft Store**. Install the October 2026 GDK or newer to generate a PC package in the output's `Store` folder. Leave identity fields empty for local tests or copy the listing's identity from Partner Center. macOS ARM64 also offers **App Store**. All three Mac options create an Xcode project. Only **App Store** offers Game Center on Mac. On Windows, **Xbox x64** creates a Developer Mode MSIX and a loose layout.

A successful export increments the platform's counter in `[build.numbers]`. Sub-platforms share a counter. The iOS and Android counters supply the bundle version and version code. Use **Home screen name** on iOS to give the icon a shorter caption. Check the game, build and engine versions in the player with the `version` command.

Under **Script runtime**, keep **QuickJS (Wasm)** for untrusted mods. On macOS and Windows x64, **JavaScriptCore (trusted mods only)** enables native scripting for Play and exports. All loaded mods lose the Wasm memory and instruction limits. Review the [sandbox policy](/reference/sandbox/) before switching.

Choose **Build Game**, select an output folder, and wait for the build log to report completion. Press **F1** in the game to check the active VM.

Installed editor distributions contain their build support payload. Source checkouts prepare the required player, launcher, and shared libraries using the normal native development prerequisites.

## Build with the CLI

```sh
wmod package ./hello-game --output ./Hello-Game-build
```

Override the saved runtime for a single build with `--script-vm wasm` or `--script-vm jsc-trusted`. From a source checkout, use `cargo run -p wmod -- package ...`.

## Include prepared assets

Run `wmod cook ./hello-game --verify` to test the source assets before export.
For native games, **Include cooked assets** in Studio or `--pre-cook` on
`wmod package` can reduce first-launch work. The extra files increase download
size. Test the export with a fresh profile and compare startup time and package
size. See [verification and distribution](/reference/cooking/#verification-and-distribution)
and [WPAK content](/reference/packing/) for details.

## Share the whole output

The output contains a branded launcher at the root, `bin/` with the native player and shared libraries, a project manifest, and mod sources and assets. Keep the whole folder together. Each private library ships once. The game resolves its data beside the installation.

macOS uses the system JavaScriptCore framework. Windows desktop exports using JavaScriptCore include `bin/jsc/JavaScriptCore.dll` and its dependencies. Both backends use `bin/whatever_script_vm.dll` for the host and compiler.

Packaging supports rebuilding a previous Whatever output and rejects unrelated nonempty destinations. It stages output and validates selected mods and scenes before publishing. See the [editor/deployment reference](/reference/editor/#build-game) for the exact layout and rebuild contract.
