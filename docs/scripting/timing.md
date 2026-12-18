# `Time`

Import `Time` from `@whatever-engine/api` to read simulation timing anywhere.
It updates alongside `Input` before component hooks and tick handlers, even
without a tick listener. Both properties are read-only.

| Member | Result |
|---|---|
| `Time.tickNumber` | Latest engine tick number; zero before the first tick |
| `Time.deltaSeconds` | Simulation interval for this tick in seconds; zero before the first tick |

Timing advances on clients and headless servers. `deltaSeconds` uses the current
tick's configured interval; a tick-rate change appears with the next tick. It
does not measure wall-clock time and does not accumulate skipped async ticks.
Existing `tick.deltaSeconds` and `Component.tick(deltaSeconds)` arguments retain
their accumulated-time behavior. Save timing values before an `await` when they
must stay associated with that invocation.

```ts
import { Component, Input, Time } from "@whatever-engine/api";

export class Movement extends Component {
  override tick() {
    if (!Input.isKeyDown("KeyW")) return;
    const speed = Input.isShiftPressed() ? 6 : 3;
    this.entity.editComponent("core:transform", (transform) => {
      transform.position[2] -= speed * Time.deltaSeconds;
    });
  }
}
```

## Tick order and direct calls

1. Sample input and gather queued console/network/audio events.
2. Execute initialized mods in dependency/load order (core first, alphabetical
   tie-breaking). Refresh Input/Time, reconcile lifecycle membership, run component
   hooks, then global tick handlers. Native calls commit immediately in call order.
3. Apply queued editor commands, reconcile native physics, step worlds in stable
   entity order using this tick's sampled delta, and write poses/state back to ECS.
4. Publish native presentation/editor state and queue physics events/performance
   samples for later delivery. Rendering never advances simulation time.

Queries observe all preceding successful writes, including earlier mods' changes.
Native physics queries reconcile mutations without advancing integration time.
Changing the tick rate affects the next tick; this tick keeps its sampled delta.
The scheduler preserves fixed-size steps when a tick runs late. It can catch up
after a short overrun and discards excess backlog after a long stall.
An exception does not roll back earlier commands. Async hooks may span ticks and
are not invoked again while pending; elapsed simulation time accumulates. Promise
jobs drain within the VM's execution budget. No command batch or submission barrier
is involved. Input/network timing still requires controlled inputs for replay.

## Rendering between ticks

Rendering interpolates local poses for the camera, objects and lights on a shared
fixed tick schedule. Expect roughly one tick of visual delay plus an allowance
for producing the snapshot. An early publication lets the previous transition
finish. During a stall the view holds the latest known pose. A tick rate change
resets interpolation. ECS queries, physics and script timing are unchanged.
FPS caps set a maximum presentation rate. VSync, display refresh, GPU load and
OS scheduling can keep measured FPS below that limit.

## Live scene access and retained snapshots

Entity lookup, components, tags, hierarchy and Scene queries are synchronous native
reads. `getComponent(Type)` returns the owning mod's live class instance, including
its methods; native component IDs return live field handles with class helpers.
Declared field writes and nested array/object edits validate and commit before
returning. Retained handles read current native data and reject removed/replaced
components or stale entity generations. Lifecycle reconciliation reuses the
component rows fetched for the current turn. Component patches invalidate the
affected reads, and structural changes and new deliveries clear the cache.
The native handle cache also expires each turn, so entity churn cannot retain
unreferenced handles indefinitely.

```ts
import { BuiltInComponents, Scene } from "@whatever-engine/api";
import { Health } from "./Health.ts";

const entity = Scene.createEntity()
  .setComponent(new BuiltInComponents.Transform())
  .setComponent(new Health());
const health = entity.getComponent(Health);
if (health) health.value = 80;
const transform = entity.getComponent("core:transform");
if (transform) transform.position[0] += 1;
```

`editComponent` gives the callback a synchronous detached draft. It patches only the changed fields.
Native drafts keep linked entities as references. For example, changing a rigid body's
type preserves its physics world and the callback can read `draft.world?.id`.
`core:entity`, `core:world_transform` and derived
physics state remain read-only. `Scene.snapshot()` explicitly copies an immutable
retained view with `revision`, `has(id)`, `get(id)` and `entities()`. Ordinary live
handles change with the world; explicit snapshots retain old values/generations.
`Scene.revision` reports the current simulation tick. Private fields stay in the VM.

Custom components get typed access automatically for top-level `i32`, `varint`,
`f64` and `bool` fields. A direct field assignment or single-field draft edit
can update that slot without sending the rest of the component. Keep frequently
updated numbers at the top level to use this path. Nested data and references
retain their existing API. Mods still ship ordinary script sources.
