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
version = 1
id = "hello_mod"
name = "Hello Game"
mods = ["mods/core"]

[build]
company = "My Studio"
version = "0.1.0"
```

Add optional `icon = "branding/icon.png"` only after adding that file. Build settings also support `exclude_mods` for development-only mods; exclusions must preserve required dependencies and the startup scene.

## Build in the editor

Set the name, company, version, and optional icon in **Project & Build Settings**. Choose **Desktop** for the host platform. On Windows, you can also choose **Xbox (UWP x64)** to create a Developer Mode MSIX and a loose layout.

Under **Script runtime**, keep **QuickJS (Wasm)** for untrusted mods. On Windows x64, **JavaScriptCore (trusted mods only)** enables native scripting for Play and exports. All loaded mods lose the Wasm memory and instruction limits. Review the [sandbox policy](/reference/sandbox/) before switching.

Choose **Build Game**, select an output folder, and wait for the build log to report completion. Press **F1** in the game to check the active VM.

Installed editor distributions contain their build support payload. Source checkouts prepare the required player, launcher, and shared libraries using the normal native development prerequisites.

## Build with the CLI

```sh
wmod package ./hello-game --output ./Hello-Game-build
```

Override the saved runtime for a single build with `--script-vm wasm` or `--script-vm jsc-trusted`. From a source checkout, use `cargo run -p wmod -- package ...`.

## Share the whole output

The output contains a branded launcher at the root, `bin/` with the native player and shared libraries, a project manifest, and mod sources and assets. Keep the whole folder together. Each private library ships once. The game resolves its data beside the installation.

Windows desktop exports using JavaScriptCore include `bin/jsc/JavaScriptCore.dll` and its dependencies. Both backends use `bin/whatever_script_vm.dll` for the host and compiler.

Packaging supports rebuilding a previous Whatever output and rejects unrelated nonempty destinations. It stages output and validates selected mods and scenes before publishing. See the [editor/deployment reference](/reference/editor/#build-game) for the exact layout and rebuild contract.
