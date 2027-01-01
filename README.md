![GitHub License](https://img.shields.io/github/license/MesterMan03/Whatever)
[![CI](https://github.com/MesterMan03/Whatever/actions/workflows/ci.yml/badge.svg)](https://github.com/MesterMan03/Whatever/actions/workflows/ci.yml)
![GitHub Release](https://img.shields.io/github/v/release/MesterMan03/Whatever?include_prereleases)
[![NPM Version](https://img.shields.io/npm/v/%40whatever-engine%2Fapi)](https://www.npmjs.com/package/@whatever-engine/api)
![Rust](https://img.shields.io/badge/made%20with-Rust-f74c00)
![TypeScript](https://img.shields.io/badge/made%20with-TypeScript-3178c6)
![GitHub code size in bytes](https://img.shields.io/github/languages/code-size/MesterMan03/Whatever)


# Whatever Engine

A barebones game engine where every game is just a mod. The engine owns the window, GPU renderer, virtual file system, mod loader, ECS, native services such as physics and networking, and embedded TypeScript/JavaScript Wasm runtime. Gameplay lives in mods.

This enables the core philosophy of "you can do whatever": both developers and players are allowed to freely dissect and modify every part of the engine.

## Runtime asset cooking in 0.19.1

Keep sprites, models and surface images editable. The player resolves mods before
building the resources used by each shader. Run `wmod cook . --verify --explain`
inside a project to see what changed. The [cooking guide](docs/COOKING.md) covers
automatic caching, `cook.toml`, named material slots, sprite atlases, mipmapped
texture arrays and optional pre-cooked exports.

## Prerequisites

| Tool | Purpose |
|---|---|
| [Rust + Cargo](https://rustup.rs) | Building the engine |
| [Bun](https://bun.sh/) 1.4.2+ | Development dependencies, builds, tests and documentation |

## Build & Run

```sh
# Build the engine-owned VM (Clang/LLVM with Wasm support required)
bun install --frozen-lockfile
rustup target add wasm32-unknown-unknown
# On macOS, supply llvm-ar for the Wasm guest
rustup component add llvm-tools-preview
bun run build:runtime
bun run build:guest

# Build native executables and stage their shared libraries
bun run build:native

# Run the client (or use core/mod.toml default_mode)
cargo run

# Run a headless server
cargo run -- --mode server

# Run with debug logging
cargo run -- --debug=all
cargo run -- --debug=ipc,modloader

# Load the base mods from a custom directory
cargo run -- --mods /path/to/my/mods

# Run tests
bun run test:native
```

Building the launcher from source for Windows MSVC requires Open Watcom 2.0
configured for DOS development, with `wcl` and `wlink` on PATH. The launcher
build compiles the Snake stub automatically. [Open Watcom downloads](https://github.com/open-watcom/open-watcom-v2/releases)

The native build helper configures the Rust library search path and stages the
matching Rust standard library. Use `bun run build:native -- --release` for an
optimized build. Player, editor and CLI share engine, scripting and graphics
libraries; keep binaries and libraries from the same build together.

Windows and Xbox use Direct3D 12, Linux and Android use Vulkan, and macOS and iOS use Metal. The platform crate selects the wgpu backend at build time. Each player host provides a surface and drives the shared engine.

See [Modding](docs/MODDING.md) to create a mod for an installed game or try Coinwatch Prism.

The Windows editor MSI adds [read-only archive browsing](docs/PACKING.md#windows-file-explorer) to File Explorer. Double-click a `.wmod` or unencrypted `.wpak` to browse folders and open individual files as read-only temporary copies.
After `bun run build:native`, run `bun run test:studio` for the
[windowless Studio walkthrough](docs/EDITOR.md#replay-the-studio-walkthrough).
It builds three user mods through editor controls and produces a local HTML report.

## Platform integrations

[Web builds](docs/WEB.md) run trusted client mods as JavaScript with access to the hosting page in a WebGPU browser. Each export contains a static site and an upload ZIP for itch.io. [Discord Rich Presence](docs/scripting/discord.md) is an opt-in desktop feature configured per project.

### Windows shader cache

Windows x64 builds made with `bun run build:native` stage a private copy of the pinned wgpu-hal source under the build target. The override caches FXC bytecode after WGSL validation and HLSL translation. Standard Cargo builds without the override retain the upstream behaviour.

The player checks `fxc-v1` beside its executable first, then `%LOCALAPPDATA%/Whatever/fxc-v1`. The key covers the translated source, entry point, shader profile and flags. Invalid or missing entries fall back to compilation. The cache holds compiler output only. Each driver creates its own pipeline objects. Set `WHATEVER_TRACE_FXC=1` to print hits and compilations. To warm a distribution, run the renderer with isolated storage, then package the resulting DXBC records in `bin/fxc-v1`.

## Project Layout

```text
Cargo.toml              Workspace; plain cargo run/build selects the player
.cargo/config.toml      Dynamic linking for native targets; Wasm builds stay independent
bun.lock                Reproducible Bun development dependencies
AGENTS.md               Architecture and contributor instructions
.gitattributes          LF rules for SDK and mod sources
.editorconfig           Editor defaults for mod sources
biome.json              Shared mod-source formatter configuration
engine/                 Shared whatever-engine native library (own Cargo.toml)
  build.rs              Bake Windows desktop compute shaders with the SDK compiler
  src/
    lib.rs              Shared engine services and tooling
    uwp.rs              Rust host boundary for Xbox rendering, input and simulation
    discord.rs          Project-scoped Rich Presence capability
    discord/            Activity validation, Discord IPC worker and mock transport tests
    game_services.rs    Project key lookup and client access to store services
    logging_web.rs      Browser log writer for native debug interfaces
    runtime/            Simulation worker, tick clock, modes and headless runner
      component_rows.rs Active script membership, packed fields and revision deltas
      studio_client_tests.rs  Windowless player input and HUD verification
      simulation/web.rs  Browser-driven fixed ticks and borrowed render state
      simulation/web_microphone.rs  Unavailable browser capture capability
      simulation/columns.rs  Bulk field selection and validated commits
      simulation/input_steps.rs  Opt-in background test playback from the parent process
      simulation/orchestra.rs  Per-mod queues, isolated worker VMs and graph results
      simulation/typed.rs  Validated scalar and transform operations on the live world
      simulation/consent.rs  Per-game and per-mod microphone decisions
      simulation/microphone.rs  Foreground audio capture and PCM buffers
      editor.rs         Atomic runtime edits and hierarchy projection
      editor_transport.rs  Private authenticated editor/player connection
      performance.rs    Native CPU phase and frame timings
    scene/              Versioned scene documents and atomic instantiation
      prefab.rs         Named single-root templates and independent runtime spawning
      references.rs     Scene asset ownership and direct mod dependency validation
    cooking/            Runtime asset import and offline preparation
      plan.rs           Rules and material validation against the resolved VFS
      bindings.rs       Shader and renderer contracts
      usage.rs          Static scene and prefab checks for full cooks
      prepare.rs        Startup workers, distribution and verification
      cache.rs          Content keys and atomic artifact storage
      ready.rs          Bounded handoff to the renderer
      image.rs          Texture import, mips and array uploads
      resize.rs         Linear-light resampling with bounded temporary memory
      scenes.rs         Immutable scene documents prepared before script startup
      atlas.rs          Sprite page layout and padding
      grid.rs           Fixed-cell sprite sheets
    packing/            WPAK routing, archives, build catalogs and VFS mounts
      index.rs          Shared archive index reader and path validation
      user.rs           User mod workspaces, compatibility and WMOD packaging
    project/            Mod collections, scaffolding and managed game builds
      macos.rs          macOS Xcode app project and signing resources
      steam_sdk.rs      Local Steamworks SDK selection, Play cache and target library extraction
      platform.rs       Optional platform configuration and public application IDs
      web.rs            Resolved client asset and script packaging
      web/browser.rs    In-memory game bundle and read-only browser VFS
      bake.rs           Editable scene lighting jobs and checked atomic asset writes
      installation.rs   Distribution paths and private native-library manifests
      branding.rs       Game icon selection and launcher branding
      files.rs          Contained file operations, reference updates and local trash
      asset_moves.rs    Material, rule and glTF reference updates for Studio moves
      sdk.rs            Local TypeScript bindings to the installed editor SDK
      starter.rs        On-demand imports from the editor starter asset library
      library.rs        Asset library metadata, atomic imports and namespace remapping
      library_archive.rs Portable ZIP pack/read validation and bounded extraction
      library_tests.rs  Archive, import, prefab and official-content integration checks
      workflow_tests.rs Project, asset, SDK and dependency regression tests
    lighting/           Directional probe baker shared by Studio and wmod
      asset.rs          Grid layout and versioned, checksummed .wlight files
      bake.rs           Direct visibility and single diffuse bounce sampling
      geometry.rs       Transformed mesh collection, BVH and ray intersection
      tests.rs          Occlusion, encoding, mixed and cancelled bakes
    profiler/           Frame history, tick capture and report export (see docs/PROFILING.md)
      clock.rs          CPU spans on a shared monotonic clock
      memory.rs         Process and local video-memory sampling
      tick.rs           Bounded VM measurements and tick hand-off
      history.rs        Frame, tick and GPU correlation plus percentiles
      export.rs         CSV, JSON, HTML and Perfetto writers
      viewer.html       Offline timeline and material inspector
    renderer/           wgpu, mesh inspection, camera feeds, instancing, panel surfaces and GPU timestamp queries
      cooked_mesh.rs    Portable CPU meshes, skin data and render-only vertex optimization
      materials.rs      Mesh texture slots, parameterized arrays and sprite pages
      materials.wgsl    Array shader interface for group 1
      gpu.rs            Shared buffer, image, pipeline and render pass builders
      graphics.rs       Retained graphics API for mods
      graphics/         WGSL and draw validation, snapshot data, GPU residency and pass execution
        benchmark.rs    Offline GPU benchmark for scripted graphics projects
        readback.rs     Explicit PNG exports and test readbacks
      planar/           Apertures, budgets, reflected mesh selection, detail levels and glass shaders
      render/feeds.rs   Named output cameras and full-quality planar mirrors
      render/reflections.rs  Scheduled planar textures shared by nearby glass
      render/occlusion.rs  Non-blocking visibility tests on glass draws
      render/view.rs    Shared scene pass for the main camera, feeds and glass
      render/web.rs     WebGPU command reuse for unchanged mesh batches
      reconstruction.rs Scene scaling, frame interpolation and presentation history
      reconstruction/   MetalFX and DX12 upscalers, shared motion inputs and frame generation
      reconstruction.wgsl  Bilinear scaling, depth reprojection and optical flow
      opening.rs        First scene worker, model and shader loading progress
      xbox_shaders.rs   Windows export of Direct3D shader stages for Xbox
      fxc.rs            In-memory Direct3D shader compiler and diagnostics
      fxc_archive.rs    Shader stage keys and checksummed archive encoding
      clusters.rs       Frustum culling, depth slices and light selection
      clustered.wgsl    Shared fragment iterators and baked diffuse sampling
      cluster_tests.rs  Projection, mask and capacity regressions
      shadows.rs        Bounded live shadows and per-face caster cache
      shadow_depth.wgsl Opaque depth from world and instanced positions
      shadow_tests.rs   Face scheduling, projection and shader checks
      volume.rs         VFS light volume validation and resident GPU storage
      volumetrics.rs    Camera light selection, 3D noise and mist integration
      volumetrics.wgsl  Bounded ray integration and depth-aware compositing
      sprites.rs        Per-view sprite batching and shared quad uploads
      visibility.rs     Conservative frustum tests for opt-in meshes and sprites
      camera_pass.rs    Optional camera effects after multisample resolve
      camera_pass.wgsl  Shared full-screen triangle and camera sampling helpers
      model.rs          glTF geometry, skin and base-color material import
      model_inputs.rs   Loose glTF dependencies resolved inside the mod
      skinning.rs       Joint binding and deformation of skinned meshes
      skinning/         Shared GPU bind poses, per-instance palettes and compute deformation
      surfaces.rs       Cached render targets for panels mapped onto mesh and sprite UVs
      model_tests.rs    Binary glTF fixtures and importer regression checks
      render.rs         Renderer, pipelines and render passes
      world.rs          Shared ECS-to-render updates for player and editor
    schema/             Shared value schemas and native validation
    ecs/                Generational entities, typed components, hierarchy, references and tags
      query.rs          Indexed joins, script revisions and cached world poses
      registry.rs       Registered custom component schemas and defaults
      snapshot.rs       Mutation journals and revisioned scene deltas
      tags.rs           Bounded entity tags and queries
      lifecycle.rs      Inherited enabled state and deep entity cloning
    presentation/       Frame deadlines, measured FPS and render-only pose interpolation
      panels.rs         Viewport-local nested screen panels for players and Studio
      overlay.rs        Shared F1 performance overlay for desktop and Xbox
      frame_clock.rs    Phase-preserving FPS cap and time-weighted frame counter
      motion.rs         Fixed tick presentation, pose history and camera cuts
    physics/            Native Rapier configuration, state and lifecycle
    network/            QUIC, Steam lobbies and P2P, schemas/codecs, TLS and per-client data
      steam_voice.rs    Steam voice consent, capture, spatial routing and playback
      voice_wire.rs     Bounded voice datagram framing and assembly
      apple.rs          iPhone QUIC events and stream adapter
      spki.rs           Certificate public key extraction for saved server pins
    packing/plain_only.rs  iPhone rejection of protected packs
      web.rs            Native multiplayer fallback for web builds
    script/             Source compiler, native capabilities and synchronous dispatch
      storage.rs        Contained desktop file operations
      web_storage.rs    Per-game and per-mod browser storage
      sdk.rs            Public TypeScript modules and direct dependency imports
    sandbox/            Native file/VFS broker containment
    mods/               Manifests, discovery, deterministic ordering and registry
      changes.rs        Working files, patch compilation and script overlays
      delta.rs          Contextual text, structural JSON, binary and pixel edits
      change_tests.rs   Composition, compatibility and packaged Prism regression tests
    vfs/                Layered asset and folder mounts
      types.rs          VFS trait, paths, errors and handle type
    console/            Developer console, parser, completion and command registry
    audio/              Audio playback and handle management
      voice.rs          Streaming positional voice sources
      iphone.rs         Stereo mixer for AVAudioEngine
      types.rs          Shared audio state, metadata and options
      web.rs            Browser Web Audio bridge
    debug.rs            Debug switches and category logging
    logging.rs          Log files, rotation and tracing setup
    watchdog.rs         Slow-tick diagnostics
  vendor/               NVIDIA Image Scaling, AMD FSR 1 shaders and the signed FSR 3.1 runtime
  resources/RUNTIME-LICENSES.md  Embedded scripting and graphics third-party notices
  resources/apple/GameCenter.swift   Shared GameKit host for iOS and Mac App Store exports
  resources/JSC-LICENSES.txt    JavaScriptCore and ICU notices for Windows and Android exports
  resources/core/       Stock core template packaged with the editor
  resources/starter/    Official .wasset source: prefabs, meshes, surfaces, UI, audio and scripts
orchestra/              Native job graphs, Conductor scheduling and Musician threads
script-vm/              Shared script runtime and compiler with an embedded QuickJS Wasm guest
  src/runtime.rs        Wasmtime instances, execution budgets and synchronous turns
  src/runtime/request.rs  Shared capability request and response types
  src/runtime/browser.rs  Browser JavaScript and typed host callbacks
  src/runtime/shared.js   Module linking and SDK bindings shared with JavaScriptCore
  src/runtime/typed.rs  Typed Wasm imports and bounded transfer buffers
  src/runtime/jsc.rs    Trusted JavaScriptCore runtime for macOS, Windows x64, Xbox, Android and iOS
  src/runtime/jsc/      JavaScriptCore C bindings and in-memory module loader
  src/source_cache.rs   Compiler fingerprint and portable transpiled-source cache
  src/apple_hash.rs     iPhone CryptoKit interface
  src/ios_engine.rs     Pulley settings shared by iPhone and the kit builder
  src/xbox_config.rs    Wasmtime configuration shared by the Xbox player and PC VM baker
  src/tests.rs          JavaScript/Wasm isolation and live-call regression tests
platform/               Native surfaces, storage paths, controllers, audio output and OS services
  src/gaming.rs         Provider interface for game services
  src/gaming/           Steam bridge loader, protocol and Game Center queue
  steam/                Optional Steamworks services and Networking Sockets bridge
    src/voice.rs        Steam Voice capture, decompression and block checks
  src/consent.rs        Desktop microphone permission prompts
  src/services.rs       Platform interface implemented by windows.rs, linux.rs, macos.rs and xbox.rs
  src/discord.rs        Native named pipe and Unix socket discovery
  src/mobile.rs         Android and iOS graphics and private data paths
  src/web.rs            WebGPU canvas and browser services
project-build/          Game exporters used by the editor and wmod
  src/kits.rs           Versioned release downloads and local ZIP imports
  src/microsoft_store.rs  Windows PC Store manifest, shell art and GDK packaging
  src/mobile.rs         Shared mobile packs and staging
  src/android.rs        NativeActivity APK assembly and development signing
  src/ios.rs            iPhone project export
  resources/ios/        Xcode project, Swift UIKit host, C bridge and Mac instructions
    AppleServices.swift   AVAudioEngine playback and CryptoKit hashing
    Quic.swift            Apple QUIC transport and system certificate validation
    Game.entitlements     Game Center signing entitlement
  src/web.rs            Static website and itch.io ZIP export
  src/web/tests.rs      Site contents, protected destinations and rebuild checks
  src/build.rs          Runtime kit discovery and desktop export
  src/xbox.rs           Xbox package manifest, branding and MSIX export
  resources/xbox-manifest.xml    Template for exported Developer Mode games
render-deps/            Shared graphics dependencies; keeps Windows DLL exports bounded
player/                 Whatever executable; depends on shared engine crate
  src/main.rs           CLI, game loading, client/server entry point
  src/desktop.rs        Desktop client event loop and presentation
  build.rs              Shared Studio icon for the Windows player
  src/desktop/          Window bootstrap, frame acquisition, keyboard/mouse input and cursor
    profiler.rs         F3 profiler controls, recording and background export
    profiler/           Inspector window, live graphs, HUD and detail views
      window.rs         Detachable monitor-aware UI and secondary swapchain
  web/                  WebAssembly player and browser event loop
    src/                Rust entry point, input and console logging
    site/               Embeddable page, guest bridge, input and audio
  mobile/               Native Android and iPhone player, touch and lifecycle
    src/android.rs      NativeActivity window and event loop
    src/ios.rs          Swift callbacks, Metal surface and frame statistics
  uwp/                  Xbox XAML host, Rust player entry points, manifest and icons
editor/                 Separate native editor application (own Cargo.toml)
  build.rs              Bundle the offline scripting guide and Windows icon
  windows/editor.ico    Windows executable and installer icon
  src/app.rs            Window, renderer, input and background build jobs
  src/lighting.rs       Light volume fitting, viewport preview and bake progress
  src/studio.rs         Mod workspaces, Game Assets and update review
  src/server_preview.rs Windowless server sessions and interactive Studio console
  src/workspace.rs      Game selection, workspace setup and package review
  src/guide.rs          First-use guidance and bundled API reference
  src/mixin_editor.rs   Script method picker and typed hook templates
  src/walkthrough.rs    Windowless Studio workflow test driven by visible controls
  src/studio_render.rs  CPU rendering for the Studio UI test captures
  src/files.rs          Studio file tabs, working copies and external editor handoff
  src/fields.rs         Property edits that keep untouched JSON formatting intact
  src/asset_picker.rs   Mounted file chooser and PNG recoloring
  src/changes.rs        Mod validation, change review and removal with backup
  src/source.rs         Syntax highlighting, line numbers and contextual diffs
  src/actions.rs        Project/scene commands and native file dialogs
  src/menus.rs          Native menus and keyboard shortcuts
  src/preferences.rs    Text editor preferences, recent projects and welcome screen
  src/mod_editor.rs     Mod metadata and script creation
  src/component_fields.rs  Schema-generated custom component inspectors
  src/component_reload.rs  Background metadata inspection and status-bar progress
  src/component_handles.rs  Collider and joint handles in the scene viewer
  src/ui.rs             Workspace panels, browser, viewport and project settings
  src/inspector.rs      Typed core components and custom component editing
  src/entity_picker.rs  Entity references and hierarchy drops
  src/presets.rs        Native component helpers; object templates remain data
  src/libraries.rs      Searchable prefab catalog and background library import/export
  src/browser.rs        Folder navigation and typed asset tiles
  src/asset_actions.rs  Create folder, move, rename and recoverable delete dialogs
  src/viewport.rs       Surface picking and transform handles
  src/freecam.rs        Captured mouse flight in the scene viewport
  src/disk.rs           Background project change detection and safe refresh
  src/viewport_geometry.rs Clipped overlays, rotated rings and camera frustums
  src/player.rs         Windows editor keyboard focus
  src/live.rs           Runtime hierarchy, live edits and temporary undo history
  src/hierarchy.rs      Tree, drag reordering and reparenting
  src/document.rs       Scene editing, undo/redo and safe saves
explorer/               Standalone Windows Shell extension for WMOD and WPAK folders
launcher/               Small branded game launcher; no engine dependencies
  build.rs              Builds and links the Snake stub for Windows MSVC
dosstub/                Standalone DOS Snake source and Watcom linker directives
wmod/                   CLI companion using the same shared project tooling
games/                  Ordinary game mod collections
  test/                 Development/test game; default player project in source builds
    whatever.wproject   Test mod selection and build settings
    mods/               Its own core, debug, markbench and network_example mods
    mods/markbench/     Animated desktop scenes, headless workloads and scores
  lane_duel/            Two-player lane shooter with a headless QUIC server and desktop/Xbox clients
  physics_demo/         Standalone Rapier playground with an authored startup scene
  coinwatch/            Starter-library FPS survival game with script navigation
  riverkin/             God simulator with survival AI and live Orchestra comparison
    whatever.wproject   Editable single-core game project
    mods/core/          Arena, game components and imported Whatever Starter assets
  coinwatch_prism/      Standalone Coinwatch mod demonstrating all edit methods
runtime/                @whatever-engine/api TypeScript package
  guest/                Engine-owned minimal QuickJS Wasm guest (independent Cargo build)
    src/typed.rs        QuickJS bindings for scalar fields, transforms and packed data
    polyfills.js        Explicit text, buffer, timer and microtask services
    src/lib.rs          Guest ABI, JavaScript evaluation and bounded promise-job pump
  compiler/             Embedded TypeScript transformation and static component metadata
    sdks.ts             Dependency SDK bindings for scripts and mixins
    components.ts       Read-only class/field metadata extraction
    mixins.ts           Script hook selection and source transformation
    environment.ts      Contained virtual source filesystem
  embedded/             SDK entry for engine deliveries and class registration
  src/                  Public namespaces, direct calls and entity references
    graphics.ts         GPU resources, typed uploads, render and compute passes
    animation.ts        Layered clips, joint masks, fades, sockets and constraints
    pose.ts             Pose transforms, quaternion math and inverse kinematics
    host-fields.ts      Conversion between SDK and native field names
    components/discord.ts  Core-only desktop Rich Presence
    components/microphone.ts  Mod-scoped microphone API
    dispatch.ts         Engine delivery and component/tick scheduling
    mixins.ts           Public hook markers and context types
    live.ts             Checked nested component field handles
    input.ts            Tick input, touch contacts, display metrics and platform capabilities
    gestures.ts         Optional tap, drag, swipe and two-finger gesture tracking
    actions.ts          Typed button, scalar and vector bindings
    controllers.ts      Immutable gamepad snapshots and device activity
    game-services.ts    Shared achievements and scores, Steam and Game Center APIs
    time.ts             Read-only simulation tick number and interval
    orchestra.ts        Compositions, scores and structured task scopes
    orchestra-wire.ts   Data snapshots and typed array transport
    schema.ts           Shared Type descriptors and value validation
    component.ts        Custom Component classes and lifecycle scheduling
    columns.ts          Live query reuse and detached numeric batches
    scene-store.ts      Native scene reads, packed component data and retained snapshots
    typed.ts            Private SDK bindings to typed guest operations
    profiler.ts         Native tick/frame measurements and monotonic clock
  dist/                 Built API, declarations and embedded Wasm guest (gitignored)
tools/                  VM builds, Windows shader caching, generated assets and integration tests
  riverkin.ts           Paired survival planning and pathfinding benchmark
  riverkin-client.ts    Desktop replay with complete simulation timings
  riverkin-render.ts    Frame, pose and draw comparisons with optional Auto stress run
  tests/riverkin.test.ts  Survival, navigation and deterministic partition tests
  markbench.ts          Isolated desktop benchmark runner
  markbench-trace.ts    Frame and GPU timing analysis
  markbench-vms.ts      Headless release comparisons of both Windows script runtimes
  build-script-assets.ts Embedded SDK/compiler bundle generation
  build-script-guest.ts Reproducible QuickJS Wasm guest build and Windows LLVM support
  setup-jsc.ps1         Verify and stage Windows JavaScriptCore libraries
  build-web.ts          Build and stage the browser player kit
  serve-web.ts          Loopback-only preview of an exported site
  web-files.ts          Browser player file list used by tools
  build-mobile.ts       Android and iOS player kit builds
  build-native.ts       Shared native build, loader setup and standalone game launcher
  compile-ios-vm.rs     Host compiler for the embedded iPhone guest
  xbox-player/          Xbox player kit, VM image and optional trusted JavaScriptCore builds
    standalone-jsc.ts   Prepare and verify the reusable Xbox JavaScriptCore DLL and licenses
    shaders.ts          Stage the matching DX12 renderer and UI shader sources
    shader-cache.rs     Look up packaged shader bytecode with a runtime fallback
  native-libraries.ts   Native dependency closure, deduplication and relative loader paths
  check-versions.ts     Shared release version and lockfile audit
  package-editor.ts     Portable editor assembly, dependency bundling and relocation smoke
  package-installers.ts MSI and DEB assembly with editor command registration
  macos/                Editor entitlements, signing, notarization and signed player smoke test
  test-msi.ps1          Disposable-runner install, repair, upgrade and uninstall checks
  process.ts            Native child-process capture for packaging and tests
  tests/native.ts       Shared debug/release binary selection for integration tests
  tests/xbox-jsc.test.ts  Xbox JavaScriptCore cache reuse and invalidation
  tests/studio.ts       Packed-game Studio workflow and headless player checks
  tests/studio-report.ts  Local walkthrough, screenshots and validation results
  generate-starter.py   Reproducible official library content generation
.github/actions/
  build-embedded-runtime/  Build the SDK, compiler and embedded Wasm guest
  build-editor/         Shared native release build, cache and Rust checks
.github/workflows/
  editor.yml            Build/test portable archives and installers on Windows/Linux/macOS
  release.yml           Publish the same tested distributions on version tags
  docs.yml              Build/check modding docs and deploy main to GitHub Pages
docs/
  releases/             Curated GitHub release notes
  EDITOR.md             Projects, native editor, CLI and branded deployment layout
  MODDING.md            Base and user mods, patches, mixins and packaging
  PACKING.md            Built-game archive format, routing and wmod commands
  XBOX_UWP.md           Xbox Developer Mode export, deployment and player source
  COOKING.md            Runtime asset import, authoring, caching and pre-cooked exports
  ASSETS.md             .wasset libraries, independent prefabs and official starter content
  EXPORTS.md            Desktop player kits, Android APKs and iPhone builds
  WEB.md                Building, hosting and embedding a WebGPU game
  EMBEDDED_SCRIPTING.md Embedded VM/compiler, live calls and component references
  SCRIPTING.md          Scripting API index
  scripting/            One reference page per scripting subsystem
  PHYSICS.md            Native physics configuration and lifecycle
  SHADER.md             Shader contract, mesh formats and patterns
  SANDBOX.md            Wasm isolation, capabilities and broker containment
  IPC.md                Internal scripting ABI, source loading and execution order
website/                Astro Starlight modding documentation site
  src/content/docs/     Authored tutorials and guides; references generated from docs/
  scripts/              Reference generation and built-site link verification
    scripting.mjs       Read and validate the scripting index for docs and examples
  astro.config.mjs      Theme, navigation and configurable deployment base
```

## Modding documentation website

The [Astro Starlight](https://starlight.astro.build/) site includes a first-mod tutorial,
editor and component guides, the full scripting reference, and the native IPC
specification with a message catalogue generated from the Rust definitions.

```sh
bun run docs:install
bun run docs:dev
# Build static HTML, the search index, and verify internal links:
bun run docs:build
```

The existing `docs/*.md` references remain the source of truth. See
[website/README.md](website/README.md) for authoring and GitHub Pages setup.
The docs workflow checks pull requests and deploys `main` after Pages is enabled
with **GitHub Actions** as its source.

## Editor and game builds

Open **Project & build settings → Platforms** for Steamworks and Apple Game Center. Map one game key per achievement or leaderboard, then call `Achievements.unlock("first_win")` or `Leaderboards.submit("fastest", timeMs)` in the core client. For invite-only and friends-only multiplayer, see [Steam lobbies](docs/scripting/network.md#steam-lobbies-and-p2p). See [API examples](docs/scripting/game-services.md) and [store setup](docs/EXPORTS.md#steamworks-and-game-center).

Run `bun run build:native`, then `cargo run -p whatever-editor -- games/test` to open the current mod collection. Core’s `mod.toml` defines the game ID and company in `[game]` and its name and version in `[mod]`. The optional `whatever.wproject` selects mod directories and stores build and platform settings. Native exports discover mods from their shipped manifests and run without a project file. Scenes are versioned JSON `.wscene` files in each mod's `scenes/` folder; scripts instantiate them with `Scene.loadScene("my_mod://main")`.

`wmod` creates projects and mods, validates collections and packages games through the same shared code as the editor. Deployed games contain a branded launcher, a `bin/` directory with the player and shared libraries, and ordinary mod sources. See [the editor and deployment guide](docs/EDITOR.md) for commands and the folder contract.

In **Project & build settings → Build**, choose the host desktop, Windows x64, Linux x64, Apple silicon macOS, Android or iOS. Import a matching kit folder or ZIP, or let Build Game download the exact release from GitHub. On macOS, Standalone, Steam and App Store each generate `Game.xcodeproj`. Only App Store offers Game Center on Mac. See [desktop and mobile exports](docs/EXPORTS.md) for installing the Android APK and signing the Xcode project on a Mac.

Choose **Build Game** and an output folder in the editor, or run `wmod package <project> --output <folder>`. The tools supply the player with its embedded VM and the branded launcher. Core supplies the name, company and version. Project settings control the icon. Installed editor releases include their support binaries. A source checkout builds them when needed. On Windows choose **Xbox (UWP x64)** in project settings or pass `--target xbox` to export a Developer Mode MSIX and deployable layout. See [Xbox export and deployment](docs/XBOX_UWP.md).

## Mod formatting

Biome formats JavaScript, TypeScript and JSON source under `mods/`, `games/` and `runtime/` with **2 spaces**, a **100-column** line width and LF endings. Assets, dependencies and `dist/` output are excluded. The root `biome.json` is the shared configuration; `.editorconfig` provides matching editor indentation. Editors with Biome support can use this configuration for format-on-save.

```sh
bun run format        # Format mod sources
bun run format:check  # Check formatting without writing (also runs in CI)
bun run test:runtime  # Check pending-result API types and shipped debug scripts
```

Biome is a pinned development dependency. Run `bun install --frozen-lockfile` after pulling the setup. Formatting does not enable lint fixes or import organization.

## Mod System

Each game ships its own `mods/`. On Windows, install user packages in `%LOCALAPPDATA%\<company>\<game-id>\mods`. The sibling `files\<mod-id>` directory holds File API data and PNG captures. See [user mods and upgrades](docs/MODDING.md). The source checkout uses `games/test`. Each mod is a directory containing `mod.toml`.

### mod.toml

```toml
[mod]
id          = "my_game"
name        = "My Game"
version     = "0.1.0"
description = "A game built on the Whatever engine"

[script]
entry = "scripts/index.ts"     # optional â€” omit if the mod has no scripts

[assets]
root = "assets"                 # default
```

Mods are loaded in topological dependency order. `core` always loads first.

### Client and server modes

Set `default_mode = "client"` or `"server"` in the `[game]` section of core's `mod.toml`. The CLI `--mode client|server` overrides it. The default is client mode.

The simulation owns ECS and mod VMs on a worker with independent tick deadlines. It samples input/events, executes synchronous mod callbacks in dependency order, applies editor commands, advances native physics, then publishes presentation/editor state. Later calls and mods see preceding writes immediately. Async hooks do not overlap their own pending invocation. See [tick semantics](docs/scripting/timing.md#tick-order-and-direct-calls).

Rendering runs on the window thread. Camera, geometry and lights interpolate local transforms on the fixed tick schedule. The last three samples let an early update arrive while the previous transition finishes. A small allowance for publishing the snapshot changes gradually as the workload varies. Reparenting, entity replacement and camera cuts snap to the new state. A stall holds the latest available pose. Interpolation only affects the rendered view. Physics, script queries and the editor still see the current simulation state.

FPS caps use fixed deadlines and skip missed slots. The simulation runs independently of the display. It catches up after short overruns with fixed steps and drops excess backlog after a long stall. Published snapshots currently copy the world. Pending GPU updates coalesce by entity and renderer type while frames are paused.

The player's F1 overlay shows presented frames and completed simulation ticks per second, both measured against wall time. With VSync on, the player waits for the next buffer on a worker. The window thread keeps processing input and uses the latest simulation snapshot once the buffer is ready.

With VSync, macOS, Windows, iOS and Android request a two-frame queue to reduce missed refreshes while waiting for a drawable. Other platforms request one frame. Set `WHATEVER_VSYNC_QUEUE_FRAMES=1` to favor lower input latency. The backend treats queue depth as a hint. Without VSync the request is always two frames.

To profile a desktop run, set `WHATEVER_FRAME_TRACE` to a new CSV file path. Frame rows include the frame and tick numbers plus CPU stage timings. GPU rows associate asynchronously resolved timings with frame numbers on supported adapters. The companion `passes,frame,scene_ms,camera_ms,reconstruction_ms` rows divide that interval at the ends of the scene, camera effects and reconstruction passes. A skipped pass takes zero. These counters exclude the HUD, swap chain wait, any later real endpoint and display latency. Add `WHATEVER_TRACE_CAMERA=1` to record `view,frame,sample_ms,x,y,z` in the same file. The timestamp is the local time of the interpolation sample in milliseconds since trace setup. Compare distance moved per sample interval on a straight path at steady speed. For a comparison run with the previous arrival-time interpolation, set `WHATEVER_DISABLE_FIXED_PRESENTATION=1`. Remove the variables for normal play.

To profile an Xbox development build, set `WHATEVER_XBOX_TRACE=1` when compiling the kit. The host samples every ninth frame into the game log. `CPU_FRAME` records the frame number, frame interval, world synchronization, acquisition, light preparation, encoding, submission, presentation and draw count. `GPU_FRAME` records the frame number and the three pass intervals above. Times are milliseconds. Remove the variable and rebuild the kit for distribution.

A private test client can set `WHATEVER_BACKGROUND_TEST=1` and `WHATEVER_TEST_STORAGE` to an absolute path for local data, including mod saves. Windows Known Folders can ignore changes to `LOCALAPPDATA`. This override is inactive in normal launches.

For isolated desktop integration tests, launch a private client with both `WHATEVER_BACKGROUND_TEST=1` and `WHATEVER_STEP_INPUT=1`. Its standard input accepts a JSON line per step, for example `{"ticks":3,"keys":["KeyW"],"mouse":[4,-2],"left":false,"done":17}`. Key and mouse button states are held for the specified 1–3600 ticks. Pointer movement and optional `text` apply once. The normal simulation, scripts and physics run for each tick, then wait for the next step. `STEP_RATE` reports the initial tick frequency and `STEP_FINISHED 17` acknowledges simulation completion through logging. Allow the renderer to present before capturing. Closing the pipe stops the test. The mode has no world inspection, console command or focus control interface.

On desktop, **F3** opens the [frame profiler](docs/PROFILING.md).
**Pop out** moves it to a separate window. **Ctrl+Shift+F3** opens that window directly or docks it again.
**Shift+F3** toggles the compact live graph. **F1** keeps the quick debug overlay.

Server mode creates no window, graphics context, egui context or audio output device. It uses the same simulation worker with empty input. Enter built-in or mod console commands on stdin (`help`, `help dev`, `netdemo codec`). Stop it with Ctrl+C, SIGTERM on Unix, or `quit` / `stop`. The executable still links desktop libraries; a smaller server-only build is separate future work.

Mods may set `sides = ["client"]`, `["server"]` or `["client", "server"]` inside `[mod]`. Omission supports both sides. Inactive mods are filtered before dependency checks and load ordering; active dependencies must exist on the selected side.

A script may provide a shared fallback and side overrides:

```toml
[script]
entry = "scripts/shared.ts" # optional fallback
client = "scripts/client.ts" # optional override
server = "scripts/server.ts" # optional override
```

Only one entry executes per mod. A mod with no matching entry still contributes its assets and metadata. `Engine.mode` is available before top-level mod evaluation. Window, audio and presentation settings reject server use; ECS, files and inter-mod messages remain available. The shipped core script and visual demo mods run on the client.

Run `bun run test:server` after building the embedded guest and engine to check headless startup and shutdown. The additional `cargo test --workspace client_ticks_without_redraws -- --ignored` integration case uses the embedded VM and verifies client ticks with a 1 FPS cap and no renderer consuming snapshots.

### Physics

Rapier 3D runs natively on the simulation worker after mod commands and before world
snapshots/results are published. Mods configure ordinary ECS world/body/collider/joint
components, with typed entity references and native tuning options. See the
[physics API](docs/PHYSICS.md).

To try the shipped client playground, open the **F2** console and enter
`physicsdemo start`. Use WASD to walk, Shift to sprint, the mouse to orbit, and R to
respawn. `physicsdemo cubes [count]` adds cubes; `physicsdemo stop` removes the scene
and restores the previous camera. The mod creates nothing until activated.

### VFS paths

Assets are accessed via `mod_id://relative/path`:

```
core://shaders/sprite.wgsl
my_game://textures/player.png
```

### Adding a mod

1. Create a workspace outside the game with Studio or `wmod mod create`.
2. Add assets and scripts, then preview with `--user-mod <workspace>`.
3. Build the package and copy it to the game’s user mods folder. For the test game on Windows, use `%LOCALAPPDATA%\Gedanken Gespielt\bigbullshit\mods`. Restart the game.

## Scripting

[Orchestra](docs/scripting/orchestra.md) runs independent computations in isolated native workers. The engine uses the same scheduler for CPU lighting bakes. Play [Riverkin](games/riverkin/README.md) to compare parallel and inline survival decisions and pathfinding in a live valley.

By default scripted mods run in isolated QuickJS Wasm instances inside Wasmtime. On macOS or Windows x64, choose **Project & Build Settings → Script runtime → JavaScriptCore (trusted mods only)** for [native scripting](docs/EMBEDDED_SCRIPTING.md#trusted-desktop-development) in Play and desktop games. Windows also supports Xbox exports. iPhone exports also support [trusted JavaScriptCore](docs/EXPORTS.md#iphone) using the system framework. The CLI accepts `--script-vm jsc-trusted` or `--script-vm wasm` for a single build. Press F1 in the game to see the active VM. The engine discovers raw JS/TS/JSON sources, extracts metadata and compiles them on the destination machine using its embedded TypeScript compiler. Installed games are self-contained and mods distribute source. Entity/component operations and physics queries execute immediately against native state. See [embedded scripting](docs/EMBEDDED_SCRIPTING.md).

The VM embeds `@whatever-engine/api`. Leave it external in mod bundles. Installing the package is optional for editor types. The VM resolves only this package and contained local sources. See [runtime policy](docs/SANDBOX.md).

Browse the [scripting API by subsystem](docs/SCRIPTING.md).

### Regenerating type declarations

After editing `runtime/src/`, regenerate `index.d.ts`:

```sh
bun run build:runtime
```

## Debug suite and network API example

New games own their main scripts, scenes and assets in `core`. The editor imports editable starter assets from its separate library when needed. The source checkout's test game keeps its own shaders and font. Diagnostic scripts and sample assets live in [`games/test/mods/debug`](games/test/mods/debug/README.md). Open F2 and enter `help dev`; nested help works too, such as `help dev render light`. Tests that delay ticks, log every tick or exercise the sandbox run only when requested. The client debug suite provides the demonstration camera; the server entry imports only headless tools. [Markbench](games/test/mods/markbench/README.md) runs two animated scenes on desktop and eight microbenchmarks on the server. Build the release player with `bun run build:native --release --runtime-only`, then use `bun run markbench standard` for a frame trace or `bun run markbench quick` for a smoke test. Use `--no-instancing` to measure the [GPU mesh batching](docs/SHADER.md#mesh-instancing) savings.

[`games/test/mods/network_example`](games/test/mods/network_example/README.md) is a QUIC messenger with separate client/server entries and a shared typed specification. Start a headless server and run `netdemo host 4444`; in each client (F2), run `netdemo connect localhost:4444`. Clients receive increasing player IDs and can use `netdemo tell 2 "hello"`, `netdemo say "hello everyone"`, `netdemo players` and `netdemo ping` (QUIC datagram). The demo defaults to TOFU; add `strict` after the address to require a trusted certificate. See [Network API](docs/scripting/network.md) for transport, trust and client-data details.

TLS keys and saved trust live in the engine-owned local-data directory `WhateverNetwork/<game_id>`, outside mod file access. Servers generate a persistent development identity automatically, or operators can supply `--tls-cert <chain.pem> --tls-key <key.pem>`. Clients use the OS trust roots, optionally extended with `--tls-ca <authority.pem>`. `--network-data <directory>` selects an isolated identity/trust directory, useful for tests and separate server instances. Players provide only a server address.

The integration demo can run without windows or audio devices after building the embedded guest and engine: `cargo test --workspace --locked network_messenger -- --ignored`. Native QUIC/TLS tests also run under WSL with a separate Linux Cargo target directory.

`bun run test:network` runs schema/proxy tests and compiler checks against the generated public declarations. Native codec and registration tests run with `cargo test --workspace`. `bun run test:server` also exercises native network calls and stdin mod commands through embedded VMs.

## Logging

Every run writes to `logs/latest.log`. On startup the previous file is gzip-archived as `logs/yyyy-mm-dd_hh-mm-ss.log.gz` (timestamp from its creation date). Both paths are gitignored.

Log line format:

```
[HH:MM:SS.mmm] [LEVEL]    message     â€” engine events  (INFO / WARN / ERROR)
[HH:MM:SS.mmm] [category] message     â€” debug category (ipc / modloader / window / vfs)
```

Stdout mirrors the log with ANSI colours (WARN yellow, ERROR red). The in-game developer console (F2) also shows INFO and above in real time.

Suggestions are sorted alphabetically; Up/Down cycles through the full list and previews the selected completion as dim text in the input. Tab or a click accepts it, while Enter runs only the text already entered. Escape dismisses suggestions first, then closes the console. The input stays anchored when suggestions appear. Help lists command usage and descriptions on separate, wrapping lines.

Console command collisions qualify every participant as `<namespace>:<command>`
(engine built-ins use `core`); the ambiguous plain name stops resolving. Duplicate
registrations within a namespace are errors, including a core mod shadowing a built-in.
Use `scene load debug://editor` to instantiate a scene from a loaded mod, or
`core:scene load debug://editor` if another mod also registers `scene`.

By default only events from this crate are captured. Set `RUST_LOG` to override:

```sh
RUST_LOG=debug cargo run                        # all levels from this crate
RUST_LOG=wgpu=warn,whatever_engine=debug cargo run     # also include wgpu warnings
```

## Debug flags

Pass `--debug=<flags>` to enable verbose category logging (comma-separated). 
Lines are written to `logs/latest.log` alongside normal output and appear in the dev console (F2).

| Flag | What it logs |
|---|---|
| `all` | All categories below |
| `ipc` | Script diagnostics (legacy category name retained) |
| `modloader` | Mod discovery, dependency resolution, load order |
| `window` | Window lifecycle events |
| `vfs` | VFS reads, overrides, and cache misses |


Editor CI builds and tests the release profile on Windows, Ubuntu and Apple silicon macOS.
Windows and Linux ship portable archives and installers (MSI and DEB). Mac users unzip
`WhateverEditor-macos-arm64.zip` and drag **Whatever Editor.app** into Applications.
The app includes the command-line tools and leaves PATH unchanged.

Version tags publish the distributions tested on the matching `main` commit. The release
workflow signs and notarizes the tested Mac app before publication. See
[Mac signing setup](docs/EDITOR.md#mac-editor-signing-and-notarization) for the one-time
GitHub configuration. All three platforms must pass and their artifacts must still exist.
The historical v0.14.0 release includes only Windows and Linux.

Rust components inherit `[workspace.package].version`. `bun run check:versions`
checks them, their lockfile entries and the npm workspace/API versions together;
release tags must match too. Game and mod versions are independent.

We skipped releasing `0.5.0` on the way from `0.4.0` to `0.6.0`, so now it's a
tradition: Whatever release versions never contain the digit `5`, including
prerelease and build identifiers. We always go from `4` to `6`: `0.14.0` jumps to
`0.16.0`, `1.4.0` to `1.6.0`, and `0.6.4` to `0.6.6`. The version check enforces
this for the shared engine, tools and scripting API releases.
