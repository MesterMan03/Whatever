# Mod runtime policy

Installing a mod allows it to modify other mods in the game. A script replacement,
patch or [mixin](MODDING.md) runs with the targeted script's identity and access
to its game state. Treat all installed mods as mutually trusted for gameplay.
The host API and import restrictions still apply. The optional trusted JavaScriptCore
backend lacks the Wasmtime memory and instruction limits.

This policy describes the default QuickJS Wasm backend hosted by Wasmtime.

**[Web builds](WEB.md) run trusted scripts as page JavaScript.** Client mods share the page's DOM, storage and browser permissions. They have no per-mod heap or instruction limits. Treat every included script as part of the site.

**The optional JavaScriptCore runtime runs all loaded mods in native code.
Use it only with trusted projects,
including dependencies and user mods.** Separate context groups, the module
allowlist, native call budgets and validation still apply. The execution watchdog
does not enforce Wasm fuel or a hard per-mod memory ceiling. Memory exhaustion
or a native VM failure can bring down the process. Choose QuickJS for
untrusted mods. This applies to editor Play, exported games and development
players started with `WHATEVER_SCRIPT_VM=jsc-trusted`.
See [trusted desktop development](EMBEDDED_SCRIPTING.md#trusted-desktop-development).
The same trust requirement applies to the dedicated [Xbox JSC build](XBOX_UWP.md#trusted-javascriptcore-development).
Only that player requests code generation and loads the packaged JavaScriptCore library.
Mods cannot select the backend. The standard Xbox export keeps the Wasm limits.
The [macOS](EXPORTS.md#macos-xcode) and [iPhone](EXPORTS.md#iphone) JSC exports also require trusted mods. Each signed app bundle fixes the VM selection. The public Apple framework has no per-turn execution deadline or per-context heap limit. A hung script can stall the entire simulation.

On [Android](EXPORTS.md#android), the signed APK selects the VM before opening game files. Only trusted JSC builds include the native JavaScriptCore library. They fall back to QuickJS on devices without 4 KB memory pages. Scripts running in JavaScriptCore have no hard heap, time or instruction limit. Keep the default QuickJS runtime for untrusted mods.
The engine owns the VM, SDK and TypeScript compiler. Source compilation and
metadata inspection happen on the destination machine without evaluating mod code
or loading project plugins. See [embedded scripting](EMBEDDED_SCRIPTING.md).

## Graphics resources

[Graphics](scripting/graphics.md) runs on clients. The simulation resolves resource
IDs against the calling mod and accepts WGSL assets from that mod's VFS prefix.
Published surfaces let scene materials sample a named color image. A material
cannot use the name to edit the producer's resources.

The host checks buffer ranges, attachment dependencies, shader declarations and
per-mod allocation limits. Binary uploads allow up to 1 KiB of metadata and
32 MiB of data, charged one call plus one per full KiB of data. VM fuel measures
script work only. Draw and dispatch limits cap submitted counts, while shader
cost and GPU memory overhead depend on the program and graphics driver.

## Orchestra isolation

Only compiled exports in the submitting mod's package can be selected as [worker jobs](scripting/orchestra.md). Each Musician uses an isolated context with the same import policy. Its host callback rejects live engine services, including scene access, file operations and nested submissions. A worker can retain module state across jobs from the same package and entry. Jobs must communicate through arguments and results.

The simulation enforces queue and encoded payload limits and validates dependency indices before dispatch. QuickJS workers have a 96 MiB linear memory ceiling per VM and use the normal execution fuel budget. The trusted JavaScriptCore caveats above also apply to workers. Cancelling a performance prevents late delivery. Execution limits still apply to a job already in progress.

## Imports and globals

Scripts can resolve `@whatever-engine/api`, local JS/TS/JSON and `@mods/<id>`
for direct dependencies with a published TypeScript SDK. The SDK runs in the
consumer's VM with the consumer's identity. It can import the engine API and
its own declared SDK dependencies. Private provider files stay outside this
module graph. The engine enumerates bounded source files. Symlinks, node_modules,
assets, logs and development metadata are excluded. Canonical paths must stay in
the mod root. The guest's module resolver rejects traversal, absolute mod imports,
backslashes, unrelated bare packages, built-ins, native addons and URL
imports. Static/dynamic ESM and literal CommonJS helper imports share this policy.
Project package/TypeScript configuration cannot widen it.

QuickJS supplies ordinary JavaScript language globals. The engine explicitly adds
restricted logging, UTF-8 TextEncoder/TextDecoder, Buffer UTF-8/base64 operations,
microtasks and simulation-driven timers. Date reads the host wall clock;
`Profiler.now()` is monotonic. Mods have no process, fetch, WebSocket, Worker,
filesystem, environment, raw socket, native extension or WASI access. Features
are added explicitly; there is no unrestricted resolver or permission grant.

## Execution limits

Each VM has a 256 MiB QuickJS heap limit within a 384 MiB Wasm memory limit, a
256 KiB JavaScript stack and 1 MiB Wasm stack. Ordinary evaluations have 2 billion
Wasm fuel units and at most 100,000 host calls, shared with promise-job draining.
Typed imports share this budget. Each position batch consumes one call per row,
with a maximum of 65,536 rows. The host checks guest memory ranges, row lengths,
entity generations and finite positions before moving any entity. Scalar writes
are restricted to the active mod's declared fields and live component instances.
Numeric queries accept up to 64 fields and 100,000 cells. Each commit is
charged by cell. Rust derives the row IDs from the current world, verifies
revision tokens and validates all field permissions and values before writes.
Package initialization has a larger finite fuel allowance; static TypeScript
compilation has its own bounded instance and allowance. Recursively scheduled
microtasks and infinite loops exhaust fuel. Unhandled rejections and traps fault
the affected mod; remaining mods and engine shutdown continue. Reaping releases
its VM and native network registrations.

ABI source/results are at most 64 MiB. Scripts and JSON share one budget per mod.
A single module can use the full 32 MiB. The file count is capped at 10,000.
Traversal has depth and entry limits. Assets are outside this source budget.
Pending per-mod delivery queues have at most 4,096 messages. Native operations
also validate schemas, references, scene limits, ownership and subsystem bounds.
Wasm fuel does not meter Rust host work, and guest memory limits do not cap native
ECS allocations. This is an in-process sandbox, not a separate kernel security
boundary against vulnerabilities in Wasmtime or engine capability implementations.

## Files and assets

`File` uses the Rust broker under the OS local-data directory
`<company>/<game_id>/files/<mod_id>/`. Installed user mods live separately in
`<company>/<game_id>/mods/`. Storage IDs allow only lowercase ASCII letters,
digits, underscores and hyphens. Relative paths reject traversal, absolute paths,
drive prefixes, backslashes and alternate-stream syntax. Existing ancestors are
canonicalized to reject symlink escapes, including dangling links. VFS reads apply
containment to asset roots and recursive listings skip links. VM code receives
neither native paths nor file descriptors.

## Networking and editor control

Networking goes through the engine-owned QUIC service. Native registration checks
runtime side and mod namespace; later calls check registration/peer ownership.
Binary decoding, frame limits, bounded per-peer queues, callback acknowledgements,
TLS and strict/TOFU trust remain native. Certificate paths, keys, trust records and
trust-reset controls are unavailable to scripts. Mod messages route between
isolated instances rather than sharing JavaScript objects.

Editor live control is a separate authenticated loopback connection. Its random
token and endpoint are read by the native player and are never exported into a VM.
Scene edits run on the simulation worker. No mod receives an editor socket or OS
permission through this connection.

## Build and verification

The maintainer build needs Cargo, the wasm32-unknown-unknown target and Clang/LLVM.
Installed games/editor builds need none of these. Build and test instructions are
in [embedded scripting](EMBEDDED_SCRIPTING.md#maintainer-build). The portable suite
runs a copied player with an empty PATH and raw TS/JS/JSON mods, checks cache
invalidation and immediate mutation, rejects external imports, and verifies fuel
faults do not prevent engine shutdown. Native tests cover memory, calls, promise
jobs, VM isolation and compilation without source evaluation. Broker containment
and native network tests remain part of the workspace suite.
