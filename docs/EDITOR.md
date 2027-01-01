# Editor, projects and deployment

Pick a `.wmat` or an image under **Material or texture** on a mesh renderer. Studio opens material recipes as text and refreshes the preview after disk changes. **Build → Include cooked assets** adds a reusable native cache to unencrypted exports. See [Runtime asset cooking](COOKING.md).

Use **Hide UI** in the viewport toolbar to hide game screen panels while
inspecting a scene. Click again to restore them. This setting belongs to
the editor session and leaves the scene, player window and gizmos intact.

Custom component fields may reference a component directly, for example
`session: RunSession | null = null`. The field picker lists only scene entities
containing that component type. The reference preserves the entity's authored ID
and required component type when saving, duplicating or instantiating a prefab.

Whatever has a shared Rust engine crate (`engine/`), an ordinary player application
(`player/`) and a separate native editor (`editor/`). The editor authors mod files
without evaluating scripts. Play starts the normal sandboxed player. `wmod/` is
the CLI companion; both tools use the same project, scene and build code. Native
applications dynamically share `whatever_engine`, `whatever_script_vm` and
`whatever_render_deps`. The VM/compiler payload appears once in the scripting
library. These Rust libraries must ship with executables from the same build.

## Projects are mod collections

A game's identity and launch settings live in `mods/core/mod.toml`. A minimal game can run directly with `Whatever --mods ./mods` or from the `mods/` directory beside the player.

```toml
[mod]
id = "core"
name = "My Game"
version = "1.0.0"

[game]
id = "my_game"
company = "My Studio"
default_mode = "client"
tick_rate = 60
```

The company and game ID identify the local profile. Keep both stable across releases.
The ID also identifies game-specific mod targets. Keep the mod ID
`core` for dependencies and `core://` paths. Core's version is also the game's
release version. Omitting `default_mode` and `tick_rate` selects client mode and
60 Hz. The display name determines the window title and launcher name.

The optional `whatever.wproject` selects mod directories and stores build and
platform settings. Paths are relative to the project file. External directories
are supported.

```toml
schema_version = 2
mods = ["mods/core", "mods/my_game", "../shared_mod"]

[build]
icon = "branding/game-icon.png"
```

A preview needs the dependencies of mods active in the selected mode. A build
checks all modes declared by core. With no custom branding, builds use the
Whatever icon and an empty company name.

Use **Open a project…** to edit a game or an existing `mod.wproject`. Use **Create a mod…**
to work on a separate [mod workspace](MODDING.md) targeting an installed game.
The player also uses an adjacent manifest and
`--project <file-or-directory>` selects another and cannot be combined with `--mods`.

## Replay the Studio walkthrough

After building the guest and native binaries, run `bun run test:studio`.
The runner packs Coinwatch into a fresh directory, records its file hashes
and drives the native editor's egui frames with in-memory pointer, keyboard,
paste and scroll events. It uses labels visible on screen, records each
action, and renders the UI to PNGs on the CPU. The run leaves the OS
clipboard, pointer and desktop alone. It never writes authoring files on
behalf of Studio.

- Create Pulse Lab, explore the built-in guide and game, author five changes,
  review the diffs, remove and restore an edit, check both sides and build.
  The walkthrough opens the bundled examples from `docs/MODDING.md`,
  clicks **Copy code** and pastes the editor's own output into file tabs.
  Its clipboard stays entirely inside the test.
- Choose Console → Test server → Start in Wasm and enter `prism` twice.
  Verify both mode names in the running game's output, then stop the server.
- Publish Beacon's message helper, install its package in a private game
  copy, then create Receiver and select Beacon in Dependencies. Start
  Receiver's test server and verify the provider's reply in Console.
- Verify resolved client and server assets, package contents, unchanged
  installation hashes, TypeScript completion and signature, and real server
  behavior from the workspace and installed packages. A separate client
  simulation uses silent audio and synthetic keyboard, mouse and gamepad
  input to check actual HUD text and projectile entities. It leaves physical
  devices, native file dialogs and 3D rendering to a desktop playtest.

Open `index.html` in the printed evidence directory. Each replay uses a
new directory under `target/studio-proof-*`. It contains editable workspaces,
their packages, screen captures, the interaction trace and player logs.

## Editor workspace

```sh
cargo run -p whatever-editor -- games/test
```

The Studio toolbar contains the project menus, panel toggles, Play and Build.
The blue W returns to Welcome. Opening projects, mod workspaces,
scenes, assets, icons and build destinations uses native dialogs. Paths shown in
the workspace omit Windows' internal verbatim prefix. Drop a project or scene
file onto the window to open it.

Click a local file in **Files** to open a tab beside the scene. Select the scene
tab to return to the viewport. Switch between tabs without losing edits and use
the × or middle-click to close a file. **Tabs** lists open files by workspace
and game, including tabs outside the visible strip. Ctrl+Tab and Ctrl+Shift+Tab
cycle through them. Ctrl+W closes the active file. **Guide** opens the bundled
modding and API reference. **Game Assets** opens read-only tabs.
Use **Modify** there to make a local working copy. Studio supports highlighted
quick edits in UTF-8 files up to 1 MiB. **Save** (Ctrl+S) writes the active file.
Play and Build save pending file edits. **Open externally** opens the on-disk
version. Use **Reload** to pick up external edits. Studio refuses to overwrite a
file that has changed on disk since you opened it.

The Studio workspace has a hierarchy, central scene preview, resizable file browser
and right-hand Inspector, Game Assets and Changes tabs. Opening a project selects the core mod's initial scene when
configured. Select a mod in Files and double-click a scene to open it. Use
**Refresh** to update files and component types after external changes; returning
focus to the editor also refreshes both. Drag in the viewport to orbit, middle-drag to pan, scroll to
zoom, and press F over the viewport to frame the selected entity. The scene has no default grid. Transform handles and camera frustums are clipped editor overlays, not authored game entities.

Drag hierarchy rows to reorder or reparent entities. Dropping near a row's top or
bottom inserts a sibling; dropping in its middle makes a child. Blank hierarchy
space moves an entity to the scene root. Drop indicators distinguish insertion,
parenting and invalid cycles. Reparenting preserves the existing world transform
when the moved entity has a Transform; a zero-scale parent is rejected. Undo and
Redo include hierarchy changes.

The Inspector provides forms for Transform (including Euler rotation), cameras,
mesh/sprite/text rendering, all lights, physics worlds, rigid bodies, colliders
and joints. Asset fields offer VFS choices and a Browse dialog; selecting an asset
outside the collection imports it into the scene-owning mod. Adding a rigid body uses
an authored physics world, creating one if necessary. Exported custom Component classes appear in Add Component with schema-generated fields, class defaults, ranges, enum choices and entity/asset selectors. Metadata refreshes when scripts change on disk or through Reload component types. Restart Play after source changes. The editor inspects sources without evaluating mod code. Each entity has an editable set of up to 32 tags, including live edits and undo/redo. Missing component data is preserved for repair; unknown or invalid components block saving and execution. Advanced native fields retain explicit JSON editing.

For a live monitor, enable **Render to texture** on a second camera, give its
output a unique name and set the pixel resolution. Enter the same name under
**Camera feed** on the display mesh or sprite. **Visible in** can limit a mesh
or sprite to the main view or to camera feeds. To reflect the viewer, enable
**Planar mirror** and enter the physical width and height in world units.
Centre the camera on the glass with local +Z facing into the room. See
[camera feeds](scripting/cameras.md#live-camera-textures) for material orientation and limits.

Scene drafts validate before applying. Invalid drafts stay editable and block
saving. Saves replace the scene through a temporary file; leaving an unsaved scene
offers Save, Discard or Cancel. Ctrl+S saves, Ctrl+Z/Ctrl+Y undo/redo, Ctrl+O opens
a project, and Ctrl+B builds. Use Command on macOS. Ctrl+N creates a project.
Ctrl+Shift+N and Ctrl+Shift+O create and open scenes. Ctrl+Shift+S saves as,
Ctrl+Shift+Z redoes, and Ctrl+, opens preferences. In the hierarchy, use
F2 to rename, Ctrl+D to duplicate, Ctrl+X/C/V to cut, copy and paste, and
Delete to remove. Text fields keep their editing shortcuts. Play saves the scene and project before launching
the player. Scripts remain ordinary files for a code editor.

Component metadata reloads run on a background worker so the editor keeps
responding after script changes. The bottom status bar shows a spinner, the
current mod and overall mod progress. Repeated reload requests are coalesced;
results from a closed or replaced project are discarded. Existing component
types and unsaved edits stay available until a complete reload succeeds. Failures
keep the previous types and open **Console** for details. Saving, Play and Build
wait for component types to finish loading successfully; scene saves reuse those
loaded types instead of launching another inspection. Play, Build and Mod Settings
validation also run in background jobs with status-bar progress. A host self-check
times out after 10 seconds, and an individual mod's source inspection times out
after 30 seconds, terminating and reaping a stalled host.

Use **Lighting** in the viewport to fit a light volume, preview a bake or bake
the current scene at final quality. Select the volume to see its bounds and a
subset of its probes. **Light density** visualizes the live lights considered
by participating shaders. See [Lighting](LIGHTING.md) for mode selection,
static shadow casters, saved output and the matching command line workflow.

For dynamic shadows, enable **Live shadows** on a real-time or mixed point
or spot light. Check **Cast live shadows** on the opaque mesh renderers that
can block the beam. A door can cast live shadows with **Cast baked shadows**
off. Use a clustered receiver such as the starter lit material.

Create a **Screen Panel** in the hierarchy for passive text, fills and borders.
Its inspector controls layout in a viewport 720 units high. Set both anchor
coordinates to 0.5 for a centered panel, then drag the offset values to position
it. Parent one panel directly to another to clip the child and position it
relative to the parent. Select through the hierarchy to edit a panel without
interrupting camera controls or mesh picking.

For a physical display, add a Screen Panel to the mesh or sprite entity.
Set **Surface pixels per unit** to 1 or 2, give the panel the aspect ratio
of the display, and choose a shader that samples its texture. Child panels
inherit this surface. The viewport shows the artwork moving with the object.
Return the value to zero for screen or parent layout. See
[panels on a moving surface](scripting/panels.md#panels-on-a-moving-surface).
See the [screen panel scripting examples](scripting/panels.md).

Choose **Fly (F6)** on the scene toolbar, or hover over the viewport and
press **F6**. Mouse motion turns the view in place. Move with WASD, descend
with Q and rise with E. Scroll to adjust the speed. Hold Shift to speed up or
Ctrl for fine movement. Esc, F6 and focus loss release the pointer. The
editor keeps the new viewpoint. Authored camera transforms stay unchanged.

Scenes over 96 entities start collapsed. Picking an object reveals its path.
Use **F** on a group to frame the meshes inside it. Open a specific scene
with `whatever-editor path/to/whatever.wproject --scene mymod://main`.
Add `--view-at 0 2 10 0 0` for an initial eye position followed by yaw
and pitch in degrees. Zero faces down the negative Z axis. Positive angles
turn right and up. The **Origins** toggle shows every entity pivot. In
large scenes only the selected pivot is visible by default.

Studio monitors the open game's mod folders and project file, or the open
mod workspace. A worker checks file times and lengths about every 650 ms.
Studio applies a batch after a quiet scan. It refreshes the browser and
open clean files, rebuilds changed scene previews and invalidates affected
render caches. Changes queue during Play, dialogs and drag operations.
On a scene reload, selection follows the entity's script ID when available.

If you have pending inspector or scene edits, Studio keeps them and reports
the conflict. Save As to a separate file to retain your version, or reopen
the original to take the external version. A malformed or missing scene
leaves the last loaded copy open. Source edits in the running player still
require restarting Play.

The viewport supports mesh-surface picking and Move/Rotate/Scale handles (Q/W/E/R).
All three tools follow the selected object's world rotation, including parents. Rotate uses three rings perpendicular to the local axes and applies signed, snapped rotation. Cameras show their oriented frustums; Look through camera previews a selected camera without changing the game's active camera. Every overlay is clipped to the scene rectangle.
Right-drag or Alt-left-drag orbits, and middle-drag pans. Drag colored handles to
transform a selected entity; the white center moves in the view plane or scales
uniformly. Each gesture is one undo step. Docking and live script reload
remain future work.

## Build Game

**Project & build settings → Build** shows the selected OS and architecture under **Platform**.
For desktop builds choose **Standalone** or **Steam** under **Sub-platform**.
Windows x64 also offers [**Microsoft Store**](EXPORTS.md#microsoft-store-for-windows-pc) for PC packages through the GDK. macOS also offers **App Store**. All three [Mac exports](EXPORTS.md#macos-xcode) create `Game.xcodeproj` and use the Apple bundle ID. Select **App Store** to edit the encryption declaration and Game Center settings shared with iOS.
The next build number is shared across sub-platforms for that platform.
See [export settings and counters](EXPORTS.md). On Windows, **Xbox (UWP x64)** produces an unsigned Developer Mode MSIX, its loose layout and its Visual C++ dependency. The installed Windows editor includes the Xbox player and uses MakeAppx from the Windows SDK. To override the saved target for one export, use `wmod package <project> --target xbox --output <folder>`. See [Xbox export and deployment](XBOX_UWP.md).

**Web WebAssembly** creates a static site and an itch.io ZIP. The browser runs client JavaScript with access to the page, a read-only asset bundle and browser-local saves. Include only trusted mods. Password protection is unavailable. See [Web builds](WEB.md) for previewing, embedding and deployment.

**Build → Discord** accepts a public Discord application ID for [Rich Presence](scripting/discord.md). The core mod controls the activity on desktop clients. Leave it empty to disable the connection.

**Build → Script runtime** applies to Play and to desktop or Xbox exports.
QuickJS (Wasm) is the default. macOS and Windows x64 developers can choose
**JavaScriptCore (trusted mods only)** for desktop games. Windows also supports Xbox builds. Every loaded
mod then runs without the Wasm memory and instruction limits. Press **F1** in
the player to check the active VM. See [runtime selection](EMBEDDED_SCRIPTING.md#trusted-desktop-development).

Choose **Build Game** in the toolbar or Build menu, select an output folder, and
wait for the build log to report completion. Studio remembers a separate output folder
for each project, platform and sub-platform across sessions. Use **Browse** to change it.
The editor packages the player with
its embedded VM, native libraries and selected mods, then generates
the named launcher with its icon and Windows product/version metadata. Core supplies the
name, version and company. Project Settings controls the custom icon. A default
Whatever icon is supplied automatically. Builds run in the background.
On Windows the launcher delegates foreground activation to its player. The player
shows and focuses its standalone window after GPU initialization.

Installed editor distributions include their engine support payload. They require
no development toolchain or manually assembled runtime directory for
game builds. From a source checkout, Build automatically compiles the release
player and launcher with the already-built embedded guest; the normal engine
development prerequisites apply. Play reuses the development player beside
the editor when available. On Windows, if that player is missing or older than
the shared libraries, Play builds it under `target/editor-play` to keep running
editor libraries available.
The following example shows a Windows desktop export.

```text
My Game.exe                    Small launcher with the game's name and icon
bin/
  Whatever.exe                 Native player
  whatever_engine.dll          Shared engine services
  whatever_script_vm.dll       Embedded VM, SDK and compiler
  whatever_render_deps.dll     Graphics dependencies
  native-libraries.json        Required private libraries and selected script runtime
  jsc/                         Private libraries for Windows JSC exports only
  ...                          Matching Rust/MSVC support libraries
branding/
  icon.png                     Icon used by the player window
mods/
  core/
  my_game/
packs/
  manifest.json                Pack digests and runtime settings
  *.wpak                       Packed mod files
build.json                     Format, engine version, target and mod versions
LICENSE
RUNTIME-LICENSES.md
```

Linux uses the same layout without `.exe`; PE icon/version resources apply to
Windows launchers. The launcher resolves the engine beside itself, forwards
arguments and returns its exit status. The player finds game data beside its
installation, independently of the working directory. It discovers installed mods from
their manifests and ignores any stray `whatever.wproject`. Its embedded compiler
loads distributed JS/TS/JSON sources without external build tools.

The launcher filename sanitizes invalid filename characters and Windows reserved
device names. Game window titles, modes and tick rates remain ordinary
`core/mod.toml` metadata. Game-specific installers and code signing remain the
game publisher's responsibility; the installers below distribute the editor.

Packaging remaps external mods to `mods/<id>`, preserves their sources, scenes,
assets and relative imports, and omits `.git`, `node_modules` and logs. It validates
the declared runtime modes and scene documents, rejects symlinks and overlapping source
paths, and stages output before publishing it. Choose a new or empty directory,
or an existing Whatever build to rebuild. Unrelated nonempty directories are
rejected. A previous build is backed up during publication and restored if the
final rename fails.

## CLI companion

Installed releases include `wmod`. From source, use `cargo run -p wmod --`:

```sh
wmod project create ./my-game --id my_game --name "My Game"
wmod project check ./my-game
wmod mod create ./my-game/mods/weather --id weather --project ./my-game
wmod project add ./my-game ../shared_mod
wmod package ./my-game --output ./My-Game-build
```

`project create` uses the installed core template; `--core <directory>` overrides
it. `mod create` accepts `--name` and `--no-scripts`. `wmod create <directory>`
retains interactive mod creation. Scripted templates include a scene, entry
script, `package.json` and `tsconfig.json`. New games contain one scripted `mods/core` with their main scene and game assets. Additional mods do not automatically depend on core; declare dependencies when referencing its assets or custom components. Existing multi-mod projects remain supported and are not merged automatically.

Autocomplete references the editor's `sdk/index.d.ts` through a small git-ignored `.whatever/tsconfig.sdk.json`. Opening a project repairs this local binding after relocating the editor. `wmod project bind-sdk <project>` provides terminal setup. Legacy copied types are preserved until explicitly migrated. Game builds exclude local bindings and trash. The engine embeds matching API metadata for its VM.

Opening a user mod refreshes the same SDK binding. Studio generates local
declarations for its mixin targets under `.whatever/targets` when the target
sources are available and unencrypted. Use `import type` from
`@game/core/scripts/Example` for a type exported by `core://scripts/Example.ts`.
Studio refreshes these declarations when you reopen the workspace or accept
a game update.

Release maintainers use `wmod runtime-kit` to assemble the support payload from
the player and launcher binaries. CI adds the editor and CLI to that distribution.
`package --runtime <distribution>` remains an advanced override.

Run `bun run test:native`, `bun run test:server` and `bun run test:project`
after changing this workflow. The project integration test checks automatic
installed-payload discovery, launcher metadata, safe rebuilding and a relocated
game running with an empty PATH. The physics demo loads its authored playground
through the same scene API tested on the headless server.

## Project identity, startup and build selection

Open **Project & build settings → Project → Edit game details in core…** to
edit the game ID, company, display name and version. The editor saves them in the core
mod's `mod.toml`. Core can still define custom components such as `core:ClassName`.
Exact native IDs such as `core:transform` remain reserved.

For an older project, copy its intended name and release into core's `[mod]`.
Move `id`, `company`, `default_mode` and `tick_rate` into `[game]` in the same file.
Use a single portable folder name for the company.
Keep the game ID used for existing saves. Remove `core/meta.toml` after the move.
Replace the project header with `schema_version = 2` and remove its old `name`,
`id`, `[build].company` and `[build].version`. Keep the mod list, counters and platform identifiers.
The loader accepts version 1 project files but ignores their identity fields.
Only older cores missing `[game]` read launch settings from `meta.toml`.

`[build] exclude_mods = ["debug", "network_example"]` removes development mods only
from exports. The editor and Play retain them. Core cannot be excluded; missing
dependencies and a startup scene removed by an exclusion reject the build.

The core mod may set a top-level `initial_scene = "my_game://main"` in mod.toml,
before `[mod]`. It is instantiated before script Init. Its first enabled camera
without a texture target supplies the main view. A scene owned by a mod excluded
on the current runtime side is skipped on that side. An unknown namespace or
missing scene is an error. Mods may adopt
`Scene.initialScene()` to attach behavior without making another instance.

**Play client** (F5) checks the client and starts a separate player window.
**Server** in the toolbar opens the same launch choices as **Console → Test server**.
The server checks only its own side and uses the editor console. Shift+F5 stops either preview.
Both launch commands select the mode explicitly, regardless of the game's default.
Set `sides = ["client"]` or `sides = ["server"]` under `[mod]` in the core manifest
to ship a single-mode project. Full project checks and builds cover all declared modes.
Omitting `sides` enables both. To run the same check without launching a player,
use `whatever-editor whatever.wproject --check --mode client` or
`whatever-editor whatever.wproject --check --mode server`.
The player retains its console (F2), input, audio and sandboxed hosts.
The Scene view stays editable during Play. Live changes and their undo history
last until Stop, which restores the authored scene.

Select a GLB, glTF, OBJ or prefab to inspect it in the viewport. Orbit, zoom
and frame the preview, then return to your previous scene. Prefabs also have a
JSON view. Open a mod's own scene to edit it directly. For a scene owned by
another mod, use **Game Assets → Patch scene** and save normally. See
[visual scene patches](MODDING.md#working-on-an-asset).

The **Console** tab next to **Files** shows preparation, build and player
messages in both game and mod projects. You can reopen it from the status
bar and use **Copy log** to copy diagnostics. Failed Play and Build jobs open
the tab automatically.

The creation menu offers Empty Entity, Prefab, cameras and lights;
object templates come from `.wprefab` documents. Scene > Instantiate Prefab opens
the searchable project/official catalog. Choosing an official template imports
its editable `.wasset` library into the scene-owning mod's `libraries` folder.
Identical imports are reused; conflicts get a separate coherent bundle. Scene >
Save Selected as Prefab saves a self-contained subtree. Instances are independent
copies. See [Asset libraries and prefabs](ASSETS.md) for formats and tooling.
The asset browser has folder navigation,
breadcrumbs, search, compact tiles and portable type icons for meshes, shaders,
fonts, text, JSON, images and scenes. It does not depend on platform icon fonts.

Entities expose Enabled in the Inspector. Disabled parents also deactivate their
descendants. Joint components belong on the first body and expose Connected Body,
with a scene entity picker and hierarchy drag-and-drop.


## Welcome, scripts and editing controls

Welcome lets you create a game, create a mod, open a project or resume a
recent workspace. File → Welcome / Close
Project returns here after checking unsaved changes. An explicit project argument
still opens it directly.

Edit â†’ Editor Settings selects Visual Studio Code, Notepad, Notepad++, VSCodium,
Sublime Text or a custom text-editor executable. Preferences and ten recent
projects persist in the user's Whatever/editor.json configuration. The Assets browser lists
mod source files; double-click opens a source in that editor. Project â†’ New
Script creates a source file inside the active mod. Project â†’ Edit Active Mod
edits its manifest and script entry points, with full TOML available for advanced
settings. The mod namespace remains stable because references use that ID.

Click the hierarchy to target entity shortcuts: Ctrl+C/X/V copy, cut and paste a
subtree, Ctrl+D duplicates it, Delete removes it, and F2 focuses its name. Copies
receive fresh script IDs and remap references within the copied subtree. Text
fields retain normal text editing shortcuts. Undo and redo retain the selected
entity when it exists, including across hierarchy changes.

Move/Rotate/Scale support these temporary snapping steps; no modifier means free
movement unless the toolbar Snap checkbox enables the adjacent manual value:

| Held keys | Move (world units) | Rotate (degrees) | Scale (ratio increment) |
|---|---:|---:|---:|
| Shift | 1 | 45 | 0.5 |
| Ctrl | 0.5 | 15 | 0.1 |
| Shift+Ctrl | 0.25 | 10 | 0.05 |
| Alt | 0.1 | 5 | 0.025 |
| Shift+Alt | 0.05 | 1 | 0.01 |
| Ctrl+Alt | 0.01 | 0.5 | 0.005 |
| Shift+Ctrl+Alt | 0.001 | 0.1 | 0.001 |

Hover highlights and enlarges the active axis. Right-drag orbits and middle-drag
pans, leaving Alt available for snapping. Collider cards offer Edit in Scene;
joints offer owner/connected anchor handles. These temporary visual handles use
the normal tools to edit local component data while leaving the entity transform
alone. Collider scale edits shape dimensions; rotating a revolute/prismatic joint handle edits its
axis; other joint handles edit their frame rotation. Done or Escape returns to the entity. F frames the active handle.

Settings dialogs block workspace clicks, raw viewport gestures and shortcuts.
Embedded Windows Play confines the captured cursor to the child viewport and
releases it on console opening, focus loss or window destruction. Child cursor
messages explicitly restore visibility when capture ends.

The native player embeds the SDK, TypeScript compiler and QuickJS Wasm VM. Source
maintainers rebuild these with `bun run build:runtime` and `bun run build:guest`
before compiling engine binaries. Distributed editor and game builds compile mods
internally.

## Live Play editing

Play launches the normal player in a separate process and connects a private,
authenticated loopback editor channel. The hierarchy switches to the running
world, including entities created by scripts, disabled templates and children.
Runtime IDs include their generation, so a deleted entity's replacement is never
mistaken for the original. Names remain editable; runtime IDs are read-only.

The Scene tab uses the editor camera to pick, frame, move, rotate and scale live
entities or component handles. The Play tab shows the actual embedded player on
Windows. Shift-Play keeps its window separate; other platforms use that separate
window and show its camera in the editor's Play preview. Click the embedded player
to capture input; Escape releases it. Scene view and dialogs release player input
without stopping simulation. Runtime state panels expose physics status and body
state as read-only values.

Inspector edits, enable toggles, component changes, hierarchy moves, creation,
duplication and deletion target the running world. Changes are atomic at a tick
boundary before physics; leaf patches preserve fields that scripts or physics
updated after the last snapshot. Undo/redo applies only session edits. Source
scene saves and scene-file switching are blocked during Play. Stop restores the
original document, selection and authored history, discarding runtime edits.

The control token is generated per Play session and never reaches sandboxed mod
hosts. Snapshots use a bounded latest-state mailbox; socket reads/writes run on
background threads. Normal games without editor connection variables open no
editor listener or control endpoint.

### Measuring Play frame times on Windows

The automated CPU test exercises Studio with 2,000 sprites. To measure a running player
and confirm a live inspector edit, use a Windows desktop with a graphics device. Set
`WHATEVER_FRAME_PROJECT` to a disposable project with an entity in its initial scene,
`WHATEVER_TEST_PLAYER` to the matching player executable and `WHATEVER_BACKGROUND_TEST=1`.
Run `cargo test --workspace --release --locked --features whatever-editor/native-play-probe native_play_frame_times -- --ignored --nocapture`.
The probe opens Studio and the player, discards warm-up frames and reports 300 frame intervals.

## Editor distributions and installers

`.github/workflows/editor.yml` builds, tests and packages native editor
archives for Windows/Linux x86_64 and macOS arm64, plus installers for Windows and Linux. It runs for pull requests, main pushes and
manual dispatch. Version releases promote its exact artifacts only after all three
platforms pass on the tagged commit on `main`. For v0.14.0 only, the release
requires and ships the verified Windows and Linux builds. Missing or expired
artifacts for a required platform block publication. The release workflow also supports retrying an existing tag through
manual dispatch. The Wasm guest is built before native engine checks. Optimized Rust outputs
are cached by platform, compiler and Cargo configuration after the release
build. When a version bump changes the manifests, Cargo can recheck outputs
from the previous build with the same compiler and platform.

On Windows, the native editor and the Xbox and WebGPU players build in
parallel. The runtime suites and installer checks use the same native binaries.
The packaging job takes the two Xbox kits from that run with `--prebuilt-xbox`
and tests both by exporting games from a relocated editor. Local packaging
still builds the kits by default. All Windows jobs must pass for publication.

Each editor includes `whatever-editor`, `wmod`, `Whatever`, `whatever-launcher` and their
native libraries. The support files include the `mods/core` template, `sdk/index.d.ts`,
`resources/starter` assets, Web player, licenses and `native-libraries.json`.

Windows and Linux place executables and libraries in `bin/` and data at the archive root.
On Mac, `Whatever Editor.app/Contents/MacOS` holds the executables and libraries,
and `Contents/Resources` holds the support files. The app launches `whatever-editor` directly.
Linux bundles non-system linked libraries with relative loader paths and targets
Ubuntu 24.04's glibc baseline. Display and GPU drivers remain system components.
Windows follows PE imports to include required MSVC redistributables. Every private library has one copy beside
the executables. The dependency collector rejects basename collisions and writes
`native-libraries.json`; game exports copy only the player's required closure.
The branded game launcher is self-contained and remains at each exported game's root.

Packaging copies the distribution to a temporary directory, creates a project
using its installed core and SDK, and validates it through the installed editor.
The test also builds a game and runs its branded launcher and player headlessly with an empty PATH. On Mac the test runs on a freshly extracted copy of the ZIP.
The result is a self-contained editor distribution.
`bun run package:editor` packages a release build. For a local smoke test, run
`bun run package:editor -- --profile debug --output ./dist/editor-smoke`.

Build native binaries with `bun run build:native -- --release` and the matching [Web player](WEB.md) with `bun run build:web` before packaging.
The helper configures the dynamic Rust library path for build tools and stages
the standard library for direct executable launches. Linux/macOS source builds
also embed library search paths. The branded launcher is built with static Rust
runtime linkage independently of the shared engine libraries. Native libraries and
executables form a single versioned distribution; replace them together.
Distribution CI builds and tests the release profile throughout, including native
unit tests and game integrations, so it does not also compile the dev profile.
Set `WHATEVER_TEST_PROFILE=release` to run the integration scripts against a local
release build. Source executables in the checkout's Cargo output directory can use
the checkout SDK/core/starter resources in either profile; relocated executables
must use their installed payload.

On Windows and Linux, generate an installer from the validated portable build.

```sh
bun run package:editor
bun run package:installers -- --source dist/WhateverEditor-windows-x86_64
```

Use the matching platform and architecture directory. Windows uses WiX 5.0.2 with
`WixToolset.UI.wixext/5.0.2`. Linux uses `dpkg-deb`. On macOS, `bun run package:editor`
creates the app and ZIP directly.

| Platform | Package and install location | Terminal registration |
|---|---|---|
| Windows | `.msi`, per-machine under `Program Files/Whatever Editor` | Adds `bin/` to the system PATH, creates a Start menu shortcut and registers Whatever Editor for `.wproject` files. |
| Ubuntu/Debian | `.deb`, `/opt/whatever-editor` | Package-owned `/usr/bin/whatever-editor` and `/usr/bin/wmod` symlinks; removal deletes them. |
| macOS | Unzip `WhateverEditor-macos-arm64.zip` and drag **Whatever Editor.app** into Applications. | Optional. Add `export PATH="/Applications/Whatever Editor.app/Contents/MacOS:$PATH"` to `~/.zprofile`. |

On Mac, replace the app to update and move it to the Trash to uninstall.
The app leaves the system PATH alone. An existing `/etc/paths.d/whatever-engine` entry
from an older installer still works when the app is in the same location.
Windows and Linux CI upgrade the previous installer and open an existing project.
The Windows MSI supports repair and same-version rebuilds, preserves custom install
folders and rejects downgrades.

### Mac editor signing and notarization

Local builds and pull requests use ad hoc signatures for testing. The **Release** workflow
downloads the tested Mac ZIP for the tag's exact commit on `main`. It signs the nested
libraries, helpers and app with Developer ID, hardened runtime and secure timestamps.
The editor, CLI and player run JavaScriptCore and Wasmtime. They receive `allow-jit`
and `allow-unsigned-executable-memory` because Wasmtime 50 publishes code using
`mprotect` outside `MAP_JIT`. The launcher and libraries receive neither entitlement.
Apple notarization runs via [Xcode's command-line tools](https://developer.apple.com/documentation/Security/customizing-the-notarization-workflow).
The workflow staples the ticket to the app, creates a fresh ZIP, then extracts it for
signature, ticket, Gatekeeper, project export and player checks before publication.

#### One-time configuration

1. Obtain a [Developer ID Application certificate](https://developer.apple.com/help/account/certificates/create-developer-id-certificates)
   for the team. In Keychain Access → My Certificates, export the identity with its
   private key to a password-protected `.p12`. Use a locally generated key you can export.
2. In [App Store Connect](https://developer.apple.com/help/app-store-connect/get-started/app-store-connect-api),
   open Users and Access → Integrations → App Store Connect API → Team Keys. Create a
   dedicated team key for notarization, record its Key ID and Issuer ID and save the
   `.p8` private key securely. Apple provides the download once.
3. In [GitHub Settings → Environments](https://github.com/MesterMan03/Whatever/settings/environments),
   create `macos-signing`. Under deployment branches and tags select **Selected branches
   and tags** and allow release tags matching `v*.*.*`. Limit who may create those tags.
   Add these five **environment secrets**. Keep signing keys out of the repo and chat.

| Secret | Value |
|---|---|
| `MACOS_CERTIFICATE_P12_BASE64` | Base64 of the Developer ID Application .p12 with its private key |
| `MACOS_CERTIFICATE_PASSWORD` | Password chosen during export |
| `APPLE_API_KEY_P8_BASE64` | Base64 of the App Store Connect team .p8 file |
| `APPLE_API_KEY_ID` | Key ID of that .p8 |
| `APPLE_API_ISSUER_ID` | Team API issuer UUID |

On a Mac, copy each file's encoded value directly to the clipboard. Paste it into the
corresponding secret before running the next command. Clear the clipboard afterward.

```sh
base64 -i /path/to/DeveloperID.p12 | pbcopy
base64 -i /path/to/AuthKey_KEYID.p8 | pbcopy
```

Only the signing step receives those secrets. It uses a temporary keychain and removes
the credentials on exit. The separate player kit is unchanged. The Mac editor ZIP
is hashed after stapling. Missing credentials or a failed notarization block publication.
After fixing a configuration issue, retry the failed job on the original release tag.
For manual dispatch, select that tag as the workflow ref and enter the same tag as input.

Packaged applications write logs under the OS local-data directory in
`Whatever/logs/<process-id>/`, so installed directories need no write access.

The repository's test project lives in `games/test`; `cargo run` selects it by
default in source builds. Open it with `cargo run -p whatever-editor -- games/test`.
The engine's project-independent minimal core template lives in `engine/resources/core`; its editor starter asset library lives in `engine/resources/starter`.

Assets and Log share one resizable panel height and padded headers. Assets displays scenes, scripts, ordinary assets and mod configuration in one folder browser, including empty folders. Create adds folders/scripts/scenes; the context menu moves, renames or deletes files and folders. Operations stay within their owning mod and run in the background. Moves update authored scene and prefab references, manifest entry points, material inputs and relative glTF buffers and images. A file or folder rename also updates matching literal paths and directory prefixes in `cook.toml`. Check glob patterns after moving a file between folders. Studio preserves unrelated material comments and rejects collisions. JS/TS imports and string literals need manual updates. Deletion moves items into ignored local `.whatever/trash`; managed root folders and mod configuration are protected.

Mod Settings exposes sides, direct dependencies and semver requirements, initial scene, script entries, asset root and load order. Asset/custom-component selectors respect the scene-owning mod's dependencies. Shared validation checks authored scene references on save, runtime load and packaging, including schema-defined nested asset fields. Build exclusions cannot remove a dependency of any included mod; the settings UI explains which mods require it. Raw TOML remains available for advanced configuration.

Embedded Play avoids synchronizing or drawing a second scene behind the native player
window. Returning to Scene rebuilds the deferred GPU scene from the latest world.
Live inspection snapshots are limited to roughly 30 Hz with latest-state mailboxes;
inspecting-state changes are coalesced. The editor frame loop is paced at 60 Hz,
and uses an unsynchronized parent swapchain while hosting the player. Child
visibility uses `ShowWindowAsync`, and repeated focus/layout calls are avoided.
Live document cloning/diffing runs only on editing input and actual dirty changes.
See [Microsoft's ShowWindowAsync documentation](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-showwindowasync).

Enable **Password-protect game packs** in **Project & Build Settings** to create a private test build. **Build Game** asks you to enter and confirm the password. Share it separately with testers. The editor saves only the checkbox setting. Both prompts are graphical. macOS uses AppleScript dialogs with hidden text, and Linux tries Zenity, then KDialog if Zenity is missing. A Linux editor build needs one of these helpers for protected exports.

Game exports keep bootstrap manifests loose and route mod content into shared WPAK archives. See [asset packing](PACKING.md) for per-mod routing, build inspection and recovery of editable files.
