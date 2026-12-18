# Whatever scripting SDK audit

> **Historical review of 3921c87.** The findings and source line numbers below describe the SDK before the 0.12.0 overhaul. For current code, see the [migration guide](scripting/upgrades.md#upgrading-to-0120) and [release notes](releases/v0.12.0.md).

**Recommendation** — Make the ordinary path synchronous, typed and short. Start with the live array bug, reply cleanup and incorrect type declarations. Move compatibility examples out of the main tutorials before removing any public names.

This is a review of `@whatever-engine/api` at `3921c87`. The repository already has a `v0.11.0` tag and the checkout reports `0.12.0`. Under [runtime/src](../runtime/src), only the mixin exports, their implementation and `ModManifest.script.sdk` changed since the tag. The [section on newer APIs](#additions-after-v0110) covers those additions. The runtime checks used the current player. This audit leaves the SDK unchanged.

[Redundant calls](#what-is-actually-obsolete) · [Data and queries](#live-data-copies-and-queries) · [Components and physics](#components-references-and-physics) · [Input and events](#input-timing-and-lifecycle) · [Mod communication](#messaging-networking-and-storage) · [Audio and diagnostics](#audio-console-and-diagnostics) · [Type declarations](#what-autocomplete-promises) · [Migration](#how-to-migrate-and-verify)

## What should change first

| Priority | Problem a mod author encounters | Decision |
|---|---|---|
| 1 | Ordinary array operations silently skip data or throw on live components | Fix the proxy and test both VMs before recommending direct edits everywhere |
| 1 | An ignored request can outlive its timeout in the host | Expire both ends and clean up on shutdown |
| 1 | TypeScript offers a nonexistent constructor, invalid joint settings and unusable draft operations | Correct the public declarations and add negative type tests |
| 1 | Audio accepts a playback offset and discards it | Implement the offset or reject the option explicitly |
| 2 | Examples teach creation, camera reads, raycasts and component access as async | Migrate examples and retire the redundant wait methods |
| 2 | Query results lose the types that the author just supplied | Infer fields from selectors and describe which values stay live |
| 2 | Event handlers can outlive their component, and actions cannot bind mouse buttons | Standardize cleanup and complete the action API |
| 3 | Many names do the same work, or describe obsolete runtime details | Prefer one spelling, deprecate aliases and measure the remaining uses before removal |

## A shorter path already works

The [text example](https://github.com/MesterMan03/Whatever/blob/3921c873df34bf824149874b597b8c56b28635ab/docs/SCRIPTING.md#L1221-L1231) omits the required font and shader. It also requests a copy every tick, calls a setter and replaces the component. With the starter library imported into `core`, the current SDK supports this simpler version.

```ts
import { Engine, Scene } from "@whatever-engine/api"

const starter = "core://libraries/whatever_starter/"
const label = Scene.spawnText("Hello!", [0, 0, 0], {
  font: starter + "fonts/default.ttf",
  shader: starter + "shaders/sprite.wgsl",
})
Engine.on("tick", ({ tick_number }) => {
  const renderer = label.getComponent("core:text_renderer")
  if (renderer) renderer.text = `Tick: ${tick_number}`
})
```

[Coinwatch](../games/coinwatch/mods/core/scripts/CoinPickup.ts#L5-L11) uses `field(Type.Nullable(Type.Entity), null)` 19 times across its scripts. Its [session helpers](../games/coinwatch/mods/core/scripts/session.ts#L3-L9) reimplement a reference type and reach into `toJSON().$entity`. An inferred field already restores an entity on both VMs.

```ts
import { Component, type Entity } from "@whatever-engine/api"

export class CoinPickup extends Component {
  collector: Entity | null = null

  override tick() {
    if (!this.collector?.exists) return
    const pose = this.collector.getComponent("core:world_transform")
    // Use pose?.position here.
  }
}
```

For generic references, `ref.id` and `Scene.find(ref.id)` already work. Keep the existence check when an entity may have been destroyed. Preserve explicit component IDs when renaming a class or publishing a stable asset format. Twenty Coinwatch classes repeat the [inferred ID](../runtime/compiler/components.ts#L377-L390) exactly. The six imported starter classes deliberately use different IDs.

## What is actually obsolete

| Current path | Preferred path | Migration detail |
|---|---|---|
| `await Scene.createEntity().get()`, `await e.clone().get()`, spawn and light helpers | Use the returned entity directly | [PendingEntity](../runtime/src/components/ecs.ts#L1070-L1089) has its native ID on return. Its promise creates a second wrapper with the same ID. Retire `isPending` and the public subclass after consumers migrate. |
| `await Physics.body(e).wake().get()` | Call the command directly | [BodyHandle.get](../runtime/src/components/physics.ts#L274-L286) returns a resolved promise. An invalid command threw before the chain reached `.get()`. Catch around the command itself. |
| `requestParent()`, `requestChildren()`, `requestMainCamera()` followed by `.get()` | `getParent()`, `getChildren()`, `Engine.getMainCamera()` | Keep the read at the original request site if later code mutates the scene. The direct children array is read-only. |
| `requestComponent()`, `requestQuery()` | Usually `getComponent()` or `Scene.query()` | A retained native copy still has a purpose. Provide an explicit synchronous copy operation before retiring the request variants. Preserve the difference described below. |
| `Pending<T>` and `ComponentSnapshot<T>` | Direct results and the actual component type | [ComponentSnapshot](../runtime/src/scene-store.ts#L25-L26) is exactly `T`. It still appears in the signatures of ordinary mutable getters. Remove it from those signatures first. |
| `Scene.destroyEntity`, `moveEntity`, `removeComponent`, `getComponent`, `setParent`, `getParent`, `getChildren` | Methods on `Entity` | No direct uses of these seven ID-based shortcuts in the game scan. The hierarchy helpers return IDs on `Scene` and objects on `Entity`. Convert IDs explicitly and decide how a missing entity should be handled. |

**Keep the meaningful lookups.** `LoadedScene.get("camera")` resolves a local script ID and throws for an unknown name. `SceneSnapshot.get(id)` reads retained data. `Physics.defaultWorld.get()` resolved `default:physics_world` to a real generational ID in the test. A name like `resolve()` would clarify the latter. Never remove `.get()` by text substitution.

**Internal cleanup.** The [shared maps](../runtime/src/shared.ts) for `_entityCallbacks`, `_entityListCallbacks`, `_tagCallbacks` and `_sceneCallbacks` have [reply branches](../runtime/src/dispatch.ts) and no current SDK registrations. Remove unused imports, `hasSceneRevision()` (always true), and unreferenced dispatch plumbing after testing other producers. The [native dispatcher](../engine/src/script/api.rs#L427-L456) still handles legacy `pending:` aliases. Check those consumers separately before touching the protocol.

## Live data, copies and queries

### Fix ordinary JavaScript first

The following results matched on QuickJS/Wasm and JavaScriptCore with a live local position `p` of `[1, 2, 3]`.

| Expression | Observed |
|---|---|
| `Array.isArray(p)`, `p.length`, `[...p]` | `true`, `3`, `[1, 2, 3]` |
| `0 in p` | `false` |
| `p.map(x => x * 2)`, `p.slice()` | Three empty slots each |
| `p.forEach(fn)` | Zero calls |
| `values.reverse()` on a live custom `number[]` | Unchanged |
| `values.pop()` or `values.sort()` on that array | Throws “Sparse arrays are not supported” |

[The proxy](../runtime/src/live.ts#L5-L63) reads from live data but checks membership against an empty target. Write operations can also send invalid intermediate arrays to validation. Forward membership and property descriptors to the current value. Run mutators on a copy, validate once and commit once. The [network data proxy](../runtime/src/network/data.ts#L15-L79) already demonstrates the approach. Cover fixed tuples, variable arrays, nested values, stale handles and rejected edits. Until then, `[...p].map(fn)` works for numeric vectors.

### Make the choice explicit

| Intent | Current behavior | Recommendation |
|---|---|---|
| Use a live component | `e.getComponent(Health)` returns the owning instance. Local transforms and renderer fields update immediately. | Default for everyday reads and writes. Treat a stale handle as invalid. |
| Read derived state | `core:world_transform` is a frozen value. `core:entity` is read-only in TypeScript. | Keep these distinct from mutable local transforms. Explain that `move(position)` sets an absolute local position. |
| Change several fields together | `editComponent` computes a patch from a detached draft. [Coinwatch resets several fields together](../games/coinwatch/mods/core/scripts/RunSession.ts#L17-L28). | Keep this operation. Give custom drafts a data-only type. TypeScript currently permits `draft.entity` and an async callback. Both threw in the probe. |
| Retain a value | After movement, the live position read `[4,5,6]`. The requested native transform still read `[1,2,3]`. A requested custom component was the identical live instance. | Introduce an explicit data copy for a single component. `JSON.stringify(liveTransform)` produced a reference token. A generic JSON clone would lose the fields. |
| Retain a world | [Scene.snapshot()](../runtime/src/scene-store.ts#L145-L157) enumerates entity IDs and reads every record. | Keep for debugging and history. Type the component data, hide internal instance IDs where possible and document the full-world cost. |

A concrete migration trap is the [physics demo](../games/physics_demo/mods/core/scripts/scene.ts#L33-L53). It stores a requested collider and later [maps its size](../games/physics_demo/mods/core/scripts/scene.ts#L78-L94) to build differently sized copies. Preserve a detached template here.

### Preserve three useful query modes

- [Scene.query](../runtime/src/components/ecs.ts#L1252-L1300) captures membership. A previously returned list stayed at one row after cloning while a fresh call returned two. Ordinary handles inside the old row tracked later movement. The result type `Record<string, any>` accepts `components["core:typo"].missing.field()`. The exported `QueryResult` describes the request variant as JSON even when it contains hydrated instances.
- [Scene.createQuery](../runtime/src/columns.ts#L6-L75) is for detached numeric columns with one commit per read. Keep it. Infer supported scalar keys from the selected class. `[Health, "misspelled"]` currently passes TypeScript.
- [Scene.positionBatch](../runtime/src/components/ecs.ts#L1090-L1129) is a reusable buffer for fixed entities. An uninitialized row rejected the whole update in the probe. Retain the validation and identify the row in the error message.

**Proposed query syntax** — allow named selectors alongside the existing selector-list overload. This example requires an API change. A class selector should infer its instance type without requiring the author to know its serialized ID.

```text
for (const { pose, health } of Scene.query({ pose: "core:transform", health: Health })) {
  if (health.hp > 0) pose.position[1] += 1
}
```

## Components, references and physics

| Area | Finding and recommendation |
|---|---|
| [Built-in classes](../runtime/src/components/ecs.ts#L59-L588) | There are 65 methods beginning with `get` or `set` on the eight built-ins. Only `setEulerRadians` appeared among those names in the game and starter scan. Prefer direct fields over trivial pairs like `getText/setText`, `getIntensity/setIntensity` and `getX/setX`. Keep Euler conversions, rotation, distance, uniform scale, and methods that deliberately copy vectors. Preserve chainable setters during migration. |
| [Selectors and setters](../runtime/src/components/ecs.ts#L591-L715) | Built-ins use strings or ID constants while custom components use classes. Accept registered built-in constructors in the same selector positions. Keep IDs for data-driven code. `ComponentSetRegistry` claims plain objects work, but `setComponent` checks the constructor. The registry also misses `MeshRenderer.scene`. Derive writable selectors from the registered classes. |
| [Component fields](../runtime/src/component.ts#L16-L65) | Teach normal typed properties first. Keep `field`, `Type`, `Struct` and `Infer` for bounds, integer storage, asset pickers, enums, schemas and inspector hints. The compiler ignores private, protected and readonly fields. `ComponentData<T>` can still include public readonly properties or accessors. Avoid promising that it exactly represents persisted state. |
| [Entity references](../runtime/src/references.ts) | Teach `Entity` for gameplay, `EntityReference` for accepting reference-like inputs and `Scene.find` for checked resolution. `Scene.ref` just constructs `EntityRef`. Prefer one documented factory and keep wire encoding out of application helpers. Consider allowing `Scene.find(ref)`. |
| [Authored content](../runtime/src/components/ecs.ts#L1130-L1167) | Keep `initialScene`, `loadScene`, `Prefab.spawn`, `root` and local names. Keep the tag helpers for discovery across authored hierarchies. Add a nullable lookup for optional named children alongside the throwing `get`. Avoid copying all entities just to read `PrefabInstance.root`. Keep sprite, mesh, text and light factories as conveniences for procedural content. |
| [Physics joints](../runtime/src/physics-options.ts#L203-L222) | `Physics.Joint.fixed({})` type-checks. Reading its `connectedBody.id` threw because both possible targets were missing. Require `connectedBody` or a legacy `bodyB` in the input type and fail clearly at construction. Migrate deprecated `bodyA/bodyB` explicitly. Remove the unrelated `delete bodyB` in [World](../runtime/src/components/physics.ts#L133-L144). |
| [Physics operations](../runtime/src/components/physics.ts#L273-L353) | Keep body commands, body state, collision events and filtered raycasts. Distinguish querying current state from advancing the solver. Use `{ wake: false }` consistently across methods where some accept a positional boolean. Move low-level Rapier options, flags and capabilities to an advanced section. The hardcoded version matches the current lockfile but can drift. |

## Input, timing and lifecycle

**Make actions sufficient for common controls.** [Coinwatch](../games/coinwatch/mods/core/scripts/controls.ts) declares restart as a keyboard/gamepad action. [RestartInput](../games/coinwatch/mods/core/scripts/RestartInput.ts) reaches back into raw mouse input for a click allowed only after game over. Add a mouse binding and mouse release events. Keep that game-over rule in the component. Support a trigger threshold when a game wants a digital action from an analog input.

- [Input](../runtime/src/input.ts#L310-L398) uses `isPressed` for held keys, `wasKeyPressed` for edges and `isMouseButtonDown` for held mouse buttons. Gamepads use `isDown`. Prefer `isKeyDown` and preserve `isPressed` as a migration alias. Keep `PressedKeys` for retained snapshots, chords and modifiers. Its `includes` is a compatibility spelling.
- [Button actions](../runtime/src/actions.ts#L126-L166) report edges per binding. In a simulated two-key binding, holding A, pressing B, then releasing B reported a second press followed by a release while `value` stayed true. Document this behavior. Offer aggregate transitions separately if desired. Preserve short taps, rebind behavior, hotplug, prompts and capture loss in tests.
- Keep [Time](../runtime/src/time.ts), component `tick(dt)` and the [tick event](../runtime/src/dispatch.ts#L240-L292). A busy async handler accumulates elapsed time and captured mouse motion across skipped ticks. Global input and time describe the latest tick. They cannot reconstruct the skipped events.
- Return an unsubscribe function from [Engine.on](../runtime/src/components/engine.ts#L22-L33), `Physics.onEvent`, `Message.registerMessageHandler` and `AudioHandle.on`, following [network subscriptions](../runtime/src/network/registration.ts#L166-L175). Remove tick bookkeeping too. This lets a component subscribe in `start` and release in `destroy`. Coinwatch already uses this pattern for [local listeners](../games/coinwatch/mods/core/scripts/SoundEffects.ts).
- Define which hooks await promises. Tick handlers track completion. [Physics](../runtime/src/dispatch.ts#L200-L205), [messages](../runtime/src/dispatch.ts#L332-L343) and [lifecycle broadcasts](../runtime/src/dispatch.ts#L450-L472) currently invoke handlers without tracking returned promises. Handle rejected promises consistently and specify what can finish during exit. Remove the outdated command-flush guidance in [event types](../runtime/src/types.ts#L45-L68).
- Keep logging, runtime mode, tick rate and [Window](../runtime/src/components/window.ts) controls. Keep the distinction between simulation rate, FPS cap and vsync. Prefer `Engine.clearCamera()` over passing an empty string. Group camera and presentation controls together in the client docs.

## Messaging, networking and storage

**Fix reply lifetime before promoting message-based SDKs.** [Message.send](../runtime/src/components/mods.ts#L56-L78) removes its JS callback on timeout. A request to a loaded mod also allocates a [native reply record](../engine/src/script/api.rs#L338-L382). The [host](../engine/src/script/host.rs#L89-L109) removes it on reply. I found no matching expiry or per-mod cleanup for ignored calls. That leaves unanswered requests resident for the host lifetime. This is a source finding. Test by sending requests to a handler that deliberately ignores them and checking the pending count after timeout and shutdown.

1. Add cancellation or expiry to native routing, clean up both sides on termination and reject requests to unavailable targets promptly. [Timers](../runtime/src/dispatch.ts#L225) advance with simulation time. Specify the timeout clock and unit.
2. Keep one-way messages and requests distinct. Prefer names such as `notify`, `request` and `onRequest`. The current `send<T,U>` casts the response to the caller's chosen `U`. Validate replies at the provider SDK boundary. The current convention uses `null` to ignore a request, so a valid JSON null cannot be returned as a reply.
3. [EventPayloads](../runtime/src/types.ts#L60-L68) recommends a nonexistent `Message.reply`. Today the supported reply path is returning a non-null value from `Message.registerMessageHandler`. Document one owner for a request and keep raw event observation distinct.

**Keep typed networking.** Direction-specific packet names, encode/decode, stream and datagram options, client/server registrations, listener cleanup and `flushData()` all carry useful semantics. [Client data writes](../runtime/src/network/registration.ts#L116-L142) track outstanding operations. A failure remains stored for later flushes. Specify whether the failure is permanent or recoverable.

- `Network.Type`, `Network.Struct` and `Network.Infer` reuse the common schema system. The first two still have nine combined references in Lane Duel and the test game. Prefer shared names in examples and keep aliases through migration.
- `Network.Packet({ owner: Network.Type.Entity })` passes TypeScript and fails at construction. Constrain packet and [client-data fields](../engine/src/network/registry.rs#L145-L157) recursively to the [supported subset](../runtime/src/schema.ts#L333-L345). Retain runtime validation. For shared schemas, `Optional` means absence and `Nullable` means explicit null. They should stay distinct.
- [Mods.list/get](../runtime/src/components/mods.ts#L5-L26) query a local registry through promise wrappers. Offer a synchronous lookup returning `null` for an absent optional mod. Preserve the existing rejection behavior for old callers. Keep manifest discovery separate from executing a dependency SDK.
- [File](../runtime/src/components/file.ts) is per-mod UTF-8 save storage. Lead with `writeAtomic` for saves. Preserve the separate plain write operation. The [native file handlers](../engine/src/script/api.rs#L244-L305) run synchronous filesystem calls on the simulation worker. A promise gives no guarantee that a large read will leave the tick responsive. Keep the promise interface if moving work off-thread.

## Audio, console and diagnostics

**Audio.** Keep one-shot playback and controllable handles. I captured the [SDK command](../runtime/src/components/audio.ts#L172-L194) for `Audio.play({ path, seek: 1500 })`. It contained no offset. The [package README](../runtime/README.md#L330-L342) advertises that option. Either support an explicitly millisecond-based offset end to end or remove it from new examples and report unsupported input. For now, load a paused handle, call `seekTo(ms)`, then `play()`.

- [Five getters](../runtime/src/components/audio.ts#L100-L132) query the same playback state separately. Offer one `state()` result for consistent readings and expose the metadata already captured at load. Keep `isStopped` distinct from paused or finished playback.
- Absolute `seekTo` returns the previous position while relative `seek` returns the new one. State this in autocomplete and choose a consistent result for a future replacement. Keep `Auto` and `Manual` lifetime choices. Give one-shot callers a way to observe failures.

**Console.** [CommandSpec](../runtime/src/components/console.ts#L19-L29) reduces declared arguments to a string-keyed union. Under the repository's strict settings a command with an optional float named `speed` accepts `args.speeed.toString()`. Infer literal names, numeric and boolean types, and `undefined` for omitted arguments. Preserve suggestions, subcommands, engine-completed IDs and async handlers.

**Profiler.** Keep `latest()` for engine and frame samples, `runtime()` for local work and `now()` for elapsed milliseconds. Correct the [nanosecond comment](../runtime/src/profiler.ts#L46-L58). Retire or mark unavailable the old scene replication metrics. [Runtime snapshot time](../runtime/src/dispatch.ts#L286-L291) is fixed at zero, and I found no writers for the native snapshot time or byte count. Update [Markbench](../games/test/mods/markbench/scripts/index.ts#L454-L495) alongside them.

`Profiler.memory().rss` is misleading on both backends. [Wasm](../script-vm/src/runtime.rs#L423-L430) reports linear memory size for both fields. [JavaScriptCore](../script-vm/src/runtime/jsc/api.rs#L222-L239) reports heap size and capacity. Neither measures process resident memory. Name the measured quantities, include the backend and use an unavailable value where appropriate.

## What autocomplete promises

The TypeScript checker found **75 named exports** in the [source entry point](../runtime/src/index.ts), including **33 runtime values**. The generated declaration bundle exposes **138 names** and describes **34 values**. The loaded JavaScript bundle exports **33**.

- `AudioHandle` is type-only at the entry point. The generated declaration exports a constructible class, including the internal `_handleClose()` method. Referencing the constructor passed type checking. The value was absent from the JS module. Publish a public handle interface and keep construction inside `Audio.load`.
- The other 63 names are additional types. Some are useful, such as `WindowMode`. Others duplicate namespaced physics or network types or expose implementation details such as `_MessageNamespace`, `Handler` and `RegistrationInfo`. Explicitly export supported types before tightening [declaration generation](../runtime/package.json#L14-L16). Check downstream type imports before dropping aliases.
- Compare public source names, emitted declaration names and executable exports in CI. Add negative tests for query typos, async drafts, unsupported packets, missing joint targets and invalid command arguments. Keep compatibility samples in a separate fixture so current examples teach the preferred path.

## Additions after v0.11.0

- **Mixins.** [WrapContext and RedirectContext](../runtime/src/mixins.ts#L13-L32) advertise `cancel()`. Executing both [generated hook forms](../runtime/compiler/mixins.ts#L177-L241) produced contexts with `next` and `original` but no `cancel`. Separate shared arguments from cancellable hooks. Preserve wrapper chaining and redirect semantics. Give redirects their own generic parameters. Make `returnValue` reflect the hook phase. It starts as `undefined` at HEAD.
- **Selector errors.** Require `invoke`, `field` or `constant` according to the point. `Inject("run", At.BEFORE_INVOKE)` passed TypeScript and failed in the weaver. Reject invalid cancellation and ordinal combinations earlier. Have Studio generate typed argument and result shapes when the target signature is known.
- **Published SDKs.** Keep [direct dependency imports](MODDING.md#publish-a-mod-sdk) and their source types. A helper executes in its importing VM. Use messages to obtain live state owned by the provider. Keep a working request/reply example alongside a pure function. Update the [manifest example](https://github.com/MesterMan03/Whatever/blob/3921c873df34bf824149874b597b8c56b28635ab/docs/SCRIPTING.md#L1552-L1565) from the [actual type](../runtime/src/types.ts#L18-L36). It omits sides, side-specific entries and the SDK path, and assumes a non-null entry.

## How to migrate and verify

1. **Fix incorrect behavior and types.** Add regression cases beside the [embedded tests](../tools/tests/embedded-runtime.test.ts), [type fixtures](../tools/tests/runtime-types.ts) and [mixin tests](../tools/tests/mixins.test.ts). Assert that unsupported code fails at the earliest useful point.
2. **Update the paths authors copy first.** The [camera](https://github.com/MesterMan03/Whatever/blob/3921c873df34bf824149874b597b8c56b28635ab/docs/SCRIPTING.md#L240-L259), [transform](https://github.com/MesterMan03/Whatever/blob/3921c873df34bf824149874b597b8c56b28635ab/docs/SCRIPTING.md#L1140-L1150), [text](https://github.com/MesterMan03/Whatever/blob/3921c873df34bf824149874b597b8c56b28635ab/docs/SCRIPTING.md#L1221-L1231) and [website scene guide](../website/src/content/docs/guides/scenes-and-assets.md#L26-L67) still use old patterns. The [camera movement example](https://github.com/MesterMan03/Whatever/blob/3921c873df34bf824149874b597b8c56b28635ab/docs/SCRIPTING.md#L1257-L1273) also declares `cam` inside `init` and references it from a different callback. Type-check complete snippets against the distributed SDK. Migrate the games and debug examples and keep focused compatibility tests.
3. **Review every removed await for ordering.** Even awaiting an immediate value yields to the microtask queue. In [EnemyNavigation](../games/coinwatch/mods/core/scripts/EnemyNavigation.ts#L40-L50), `checkSight` clears visibility and [awaits a synchronous raycast](../games/coinwatch/mods/core/scripts/EnemyNavigation.ts#L81-L105). The caller advances its state machine before visibility is restored. Decide and test whether the current tick should see the result. Review error handling when converting promise chains to direct calls.
4. **Deprecate with a concrete replacement in editor hover text.** Keep the old spellings through a migration window. Remove them in a deliberately breaking release after game, prefab, mod and packed SDK fixtures pass. Do not silently change save formats, component IDs or data ownership.

### Evidence and limits

I scanned 54 game source files using TypeScript symbol resolution against the generated declarations. They comprised 31 in Coinwatch (including its six imported starter scripts), one in Prism, five in Lane Duel, two in the physics demo and 15 in the test game. I also reviewed the six starter originals separately. Counts below are static references in the game files, excluding the separate originals, generated caches and inline test fixture strings.

| Reference | Count | Interpretation |
|---|---:|---|
| `Entity.getComponent` / `editComponent` / `setComponent` | 33 / 32 / 48 | All three play an active role |
| `PendingEntity.get` | 10 | All in the [debug mod](../games/test/mods/debug/scripts/camera.ts#L27) |
| `LoadedScene.get` | 9 | Real ID lookups in the physics demo |
| `Entity.requestComponent` | 1 | The physics demo retains the collider template |
| Direct awaits of synchronous SDK calls | 11 | Three raycasts, two prefab spawns, one scene load, one camera read and four component reads |
| `Scene.query` / `createQuery` / `positionBatch` | 2 / 1 / 1 | All in Markbench. Low usage alone says little about performance tools. |

I used the [headless test setup](../tools/tests/embedded-runtime.test.ts#L34-L50) to run the same isolated component, entity, reference, query, physics and memory probes under QuickJS/Wasm and JavaScriptCore. Separate TypeScript and JavaScript checks exercised declarations, a captured audio command, synthetic input and generated mixins. The input and mixin suites passed 15 tests, and the runtime and networking type projects passed. No interactive audio playback, third-party mod census, release-binary comparison or long-running memory measurement was performed.
