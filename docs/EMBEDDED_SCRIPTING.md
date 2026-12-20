# Embedded scripting

The loader composes script edits before component inspection and compilation.
[Mixin handlers](scripting/mixins.md) run in the target mod's VM and can
interact directly with its objects. An independent script entry still has its own VM.

By default each scripted mod runs inside its own QuickJS Wasm instance hosted
by Wasmtime. Games distribute ordinary JavaScript, TypeScript and JSON sources.

## Orchestra workers

The embedded TypeScript transform tags each exported `Orchestra.compose` declaration with its source path and export name. A Musician loads that worker module and its imports from the owning script package. The worker bootstrap skips component registration and the normal mod entry. Keep initialization and side effects out of the imported module graph.

The Conductor dispatches ready nodes and routes dependencies without waiting for another simulation tick. Each Musician loads its own VM on first use, caches at most one module context and drops that VM after 20 idle seconds. A different package, entry or failed call requires a fresh context. QuickJS workers reuse the compiled Wasm module and have separate stores. The trusted backend uses independent JavaScriptCore contexts. The simulation VM polls completed batches during tick delivery. [Orchestra](scripting/orchestra.md) describes scheduling, limits and the browser fallback.

## Trusted Android exports

The Android exporter pins the requested runtime inside the signed APK. Trusted builds include JavaScriptCore with ES2019 System.register modules and a separate QuickJS cache for devices with non-4 KB pages. The two caches use distinct keys, including on a cache miss followed by local compilation. Use QuickJS for untrusted mods. See [Android runtime selection and profiling](EXPORTS.md#android).

## iPhone interpreter

The iPhone kit builder uses `compile-ios-vm` to precompile the engine-owned QuickJS guest to Pulley bytecode on the host. It checks the image against the same Wasmtime configuration the phone uses. The player embeds that image in its signed library and only deserializes those build-time bytes. Mods still provide ordinary script sources. Neither mod content nor the source cache can supply a compiled VM. Rebuild the kit after a guest, Wasmtime or interpreter configuration change.

## Trusted iPhone exports

The iOS exporter can bake System.register caches for trusted games and pin the VM in the signed app bundle. Apple’s public JavaScriptCore framework runs each mod in a separate context group. This path does not use private watchdog, rejection callback or heap statistics APIs. Long-running code cannot be forcibly interrupted by a VM budget. The engine can still log slow ticks. See [iPhone setup and profiling](EXPORTS.md#iphone).

## Trusted desktop development

On macOS or Windows x64, open **Project & Build Settings → Script runtime** and choose
**JavaScriptCore (trusted mods only)**. This selects native JavaScriptCore for
**Play** and supported desktop exports. Windows also supports [Xbox exports](XBOX_UWP.md#trusted-javascriptcore-development).
The choice applies to **every mod loaded by the process**, including user mods.
Read the [limits](SANDBOX.md) before enabling it. An existing project that
requests JSC prompts for trust before the first Play of the session.

The editor saves `script_vm = "jsc-trusted"` under `[build]` in `whatever.wproject`.
Omitting the setting selects `wasm` (QuickJS), the default on every platform.
Linux supports QuickJS only. Override the setting for one export with
`wmod package games/coinwatch --script-vm jsc-trusted --output builds/coinwatch`.
Use `--script-vm wasm` to export the isolated runtime again.

Press **F1** and check **Script VM**, or look for `Script runtime: JavaScriptCore (native)`
in the startup log. These report the initialized VM. The root `build.json` records
the export choice. A desktop export pins it in `bin/native-libraries.json` or, for a macOS app, `Contents/Resources/native-libraries.json`.

On macOS, the VM calls the system JavaScriptCore framework. No separate JSC
download or library folder is needed. The public API provides no execution
watchdog or private heap counters. For a development player, set
`WHATEVER_SCRIPT_VM=jsc-trusted`. Run `bun run test:jsc` after building the player.

On Windows, only JSC games include `bin/jsc/JavaScriptCore.dll` and its dependencies.
Both backends use `whatever_script_vm.dll` for the host and compiler.
Rebuilding with QuickJS removes the private JSC folder. A missing JSC library
stops startup. The player never silently switches to another VM.

### Windows source development

From the repository root in PowerShell, after installing the normal build prerequisites,
build and test the release player with the following commands.

```powershell
bun run build:runtime
bun run build:guest
bun run build:native --release --runtime-only
./tools/setup-jsc.ps1
$env:WHATEVER_TEST_PROFILE = "release"
bun run test:jsc
```

The setup script verifies the SHA-256 digest of Microsoft Playwright's pinned
Windows WebKit archive, then extracts JavaScriptCore, ICU and the required
Visual C++ runtime DLLs to `target/release/jsc`. Use `-Profile debug` for
a debug player. Source editor builds stage the libraries on demand. The
portable Windows editor includes them for offline Play and exports.
The loader resolves the private directory beside the executable and fails
if the requested runtime is unavailable. No Bun installation, browser process
or package resolver participates in gameplay.

The development player accepts `WHATEVER_SCRIPT_VM`. Opening a project directly
with `Whatever --project` does not grant native execution. An exported game
uses the packaged selection even if this variable is set. Reset it after tests.

```powershell
$env:WHATEVER_TEST_PROFILE = "release"
$env:WHATEVER_SCRIPT_VM = "jsc-trusted"
try {
  bun run test:markbench:columns
  bun run test:markbench:scripting
  bun run test:coinwatch
} finally {
  Remove-Item Env:WHATEVER_SCRIPT_VM
}
```

For a paired comparison, run `bun run markbench:vms` or select presets with
`bun run markbench:vms standard columns`. It runs each VM sequentially,
checks workload sizes and checksums, and writes the comparison and raw logs
to `target/markbench-qa`. Use the default release profile for performance tests.

The existing Wasm TypeScript compiler inspects components and converts
normalized modules into System.register records. The engine stores these
under a distinct cache key. Each mod gets a separate JSC context group,
an embedded SDK, a contained in-memory loader and the same synchronous
host operations including typed columns. Deliveries call a retained JavaScript
function directly. A warm source cache lets this backend skip initializing
the Wasm compiler.

On Windows, the [JavaScriptCore watchdog](https://github.com/WebKit/WebKit/blob/main/Source/JavaScriptCore/API/JSContextRefPrivate.h)
allows 5 seconds for module initialization and 0.5 seconds per ordinary
delivery. Heap metrics use JavaScriptCore heap size and capacity, so the RSS
field is an estimate. This backend depends on private WebKit exports. When
changing WebKit revisions, verify the exports, rerun both VM suites and
repeat the comparison before changing the pinned digest.

## Loading on an end-user machine

The maintainer build embeds one engine-owned Wasm VM, the SDK, TypeScript compiler,
SDK declarations and the compiler's standard library into the shared native
`whatever_script_vm` library. Player, editor and CLI load that same library;
the payload is included once per distribution.
The engine discovers contained mod sources, extracts component schemas without
executing the mod, and transpiles TypeScript inside a compiler Wasm instance.
QuickJS compiles the resulting modules to its internal bytecode when loading them.
Mods distribute source. The installed editor, player and CLI load new mods with
their embedded tooling. Supported systems use their platform's native engine build.

Transforms are cached as bounded JSON in the OS cache directory under
`Whatever/script-cache`. The key includes every source path/content, mod identity,
and the bundled VM/compiler/SDK bytes. Changed sources or engine builds invalidate
the cache. A missing or unwritable cache only requires recompilation. The engine
never deserializes mod-supplied native Wasmtime code caches.

Unencrypted iOS, Android and Xbox exports include transpiled JavaScript and
component metadata in `script-cache/*.wsc`. The exporter and player use a shared
fingerprint of the compiler, SDK and guest sources and locked dependencies.
This keeps a Windows export usable with a player built on another OS even when
their Wasm binaries differ. Each key also covers the mod ID, exact source paths
and contents, linked SDKs and module format (QuickJS, JSC System.register or
Android JSC ES2019). Changed inputs or a damaged cache fall back to compilation.
Encrypted packs skip the plaintext source cache.

The Xbox player precompiles the engine-owned QuickJS Wasm guest with the pinned
Wasmtime on the build PC. The resulting baseline x64 image is linked into the
read-only executable section of the player DLL. Wasmtime loads only that
embedded image. With QuickJS, each mod runs its own Wasm instance with fuel, bounded
memory and the same host imports. Mods cannot supply native images. Changing
the guest requires a new player build. This is separate from baking the mod
source cache, which saves TypeScript compilation time at startup.

Imports resolve to `@whatever-engine/api`, local sources and the single
`[script].sdk` module of each direct dependency via `@mods/<id>`. The compiler
tracks the dependency list of each SDK and injected mixin separately and includes
published sources in the consumer's cache key. See [Mod SDKs](MODDING.md).
ESM supports
relative static/dynamic imports, JSON and top-level await that completes during
module initialization. CommonJS helpers support literal `require()` dependencies;
these use the same contained resolver. Runtime package/config/plugin resolution,
host built-ins and external source URLs are unavailable. Component classes use
named ESM exports. Put asynchronous startup that needs later ticks in `init`.

## Direct engine access

A VM turn runs synchronously on the simulation worker. Scoped host calls borrow
that worker's authoritative engine services; guests never hold Rust pointers.
Entity operations, live component field edits (including nested arrays/objects),
scene/prefab loading and physics queries execute before returning. Later commands
and later mods see those writes immediately. Physics integration remains a separate
phase after scripts. Successful writes are not rolled back by a later exception.

Ordinary component reads return live checked handles. `editComponent` applies changes
from a synchronous draft. `Scene.snapshot()` explicitly requests an immutable retained
copy. Turn-local reads reuse component data from lifecycle reconciliation.
Component patches invalidate affected entries, including world transforms for
local transform patches. Structural writes and message delivery clear the
component cache. The engine remains authoritative.

The SDK uses the registered field order to bind ordinary component properties.
Top-level i32, varint, f64 and bool writes pass a field index and numeric value
through a shared Wasm import. Rust checks the owner, entity generation,
component instance, type and bounds before patching that slot. No mod-specific
native code is compiled. The world still uses its existing component documents
for snapshots, editor operations and scene persistence.

At reconciliation, each owner receives packed f64 values plus bounded JSON
metadata and remaining fields. Membership changes and missed revisions refresh
a whole group. With stable membership the SDK receives only changed numeric
slots and changed non-scalar data. Local writes update the live view immediately
and leave the last synchronized copy intact for reconciliation.

Live component queries intersect native storage indexes. Queries consisting of
local script classes and local transforms can reuse membership and checked
handles across turns. Structural changes refresh the rows. Transform changes
refresh pose data. Derived world poses are invalidated for affected subtrees.
The owner cache stores numeric columns in entity order and uses dirty row
indices to compare updated data. Bulk numeric reads reuse matching columns
and fall back to current world data for partial joins and pending updates.

Transform reads use packed poses. A position batch sends one little-endian
buffer of 20-byte rows (u32 index, u32 generation and three f32 coordinates).
The guest and host copy across the sandbox boundary. Other operations continue
to use bounded JSON.

Each mod has an isolated VM and heap. Native calls derive authority from the
engine's current mod identity, never a caller-supplied identity. Wasm has no WASI,
filesystem, environment, sockets or processes. Fuel covers execution and promise
jobs; stack, memory, source/result buffers and calls are limited. See
[SANDBOX.md](SANDBOX.md) for the limits and broker policy.

## Component references

```ts
export class Pickup extends Component {
  session: RunSession | null = null;
  collect(): void { this.session?.award(10); }
}
```

The annotation selects the exact concrete component type. The explicit descriptor
is `Type.Component(RunSession)`, composable with nullable/array/struct descriptors.
Persisted links contain `{"$entity":"session","$component":"core:RunSession"}`.
The inspector filters eligible entities. Scene, prefab and clone operations remap
the entity part. Atomic scene creation validates links after all components exist,
allowing forward/cyclic references and rejecting missing targets. Runtime access
resolves lazily to the current mod-local instance, preserving methods/private
state; missing targets throw. Handles check entity generation and component
incarnation. Separate mods cannot share JavaScript class instances or call each
other's methods; use mod messaging for that. Network schemas exclude these links.
Coinwatch uses RunSession component links for central callbacks.

## Maintainer build

Install stock Bun 1.4.2+, Rust's `wasm32-unknown-unknown` target and
a Wasm-capable Clang/LLVM toolchain. Windows builds recognize LLVM
under `target/build-tools` and use copied WASI headers to avoid extended-path bugs.

```sh
bun install --frozen-lockfile
rustup target add wasm32-unknown-unknown
bun run build:runtime
bun run build:guest
bun run build:native
bun run test:embedded
bun run test:guest
```

Rebuild the guest after changes to the SDK/compiler or guest sources. CI generates
`runtime/dist/whatever-script-guest.wasm` and the 32-byte `runtime/dist/script-compiler.sha256`
before checking or linking Rust targets. These files are native build inputs.
Portable editor/game packaging ships the runtime in a private native library
beside its executables and includes its notices in `RUNTIME-LICENSES.md`.
