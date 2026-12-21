# `Entity`

Entities use opaque generational IDs, `"index:generation"`. Built-in component
lookups accept registered classes or `core:` IDs. Use the class for custom components.

## Typed references in component data

`Entity`, `Scene.ref(entityOrId)`, and `new EntityRef(entityOrId)`
implement `EntityReference`. Scene instantiation and cloning remap references.
Reads hydrate references to entities. Ordinary strings remain data; `$entity` is
reserved for the private wire representation.

## `entity.id`

The opaque generation-aware ID is available immediately.

## `entity.destroy()`

Destroy this entity and its descendants immediately.

## `entity.setComponent(component)` → `this`

Attach or replace a registered component class instance. Both native instances and
custom `Component` subclasses are accepted. The raw `(name, data)` overload and
`Scene.setComponent` have been removed; plain objects cannot spoof registration.

```ts
import { BuiltInComponents, Scene } from "@whatever-engine/api";
import { Health } from "./Health.ts";

const entity = Scene.createEntity()
  .setComponent(new BuiltInComponents.Transform({ position: [1, 2, 3] }))
  .setComponent(new Health());
const health = entity.getComponent(Health);
if (health) entity.editComponent(Health, draft => { draft.value = 80; });
entity.editComponent("core:transform", draft => { draft.addX(1); });
```

## `entity.removeComponent(componentIdOrClass)` → `this`

Remove a known native component by ID or a custom component by class.

## `entity.getComponent(componentIdOrClass)` → `T | null`

Read live typed fields and mutate them directly. Native handles provide their
class helpers; custom classes provide their owning lifecycle instance and methods.
Pass a built-in constructor, its ID, or a registered custom class. Live arrays support ordinary JavaScript iteration and validated mutations. A stale component handle throws after removal.

- `entity.copyComponent(kind)` returns detached fields or null. Built-in copies retain helpers. Custom copies contain persisted data without lifecycle methods. Entity and component links continue to reference their original targets. Serializing a live component yields a reference, so use the copy when saving its fields.
- `entity.editComponent(kind, draft => { ... })` commits the changed fields together. The callback must finish synchronously. Access the owning entity outside the draft.
- Use `target: Entity | null = null` for simple persisted references. Check `target?.exists` or call `Scene.find(ref)` to resolve a reference or ID. A class named `Player` in `core` defaults to `core:Player`. Keep an explicit static type for stable IDs across class renames.

## Entity tags

- `entity.addTag(tag)` / `entity.removeTag(tag)` → `this`
- `entity.getTags()` → `readonly string[]`
- `entity.hasTag(tag)` → `boolean`
- `Scene.findByTag(tag, { includeDisabled? })` → `readonly Entity[]`
- `Scene.findByTags({ all?, any?, none?, includeDisabled? })` → `readonly Entity[]`

Each entity holds at most 32 unique, case-sensitive strings. A tag must contain
1–128 UTF-8 bytes, have nonblank text, and contain no control characters. Duplicate
additions and removing an absent tag are harmless. A 33rd unique tag is rejected
without changing membership. Filters accept at most 32 unique strings per group.
All `all` tags must match, at least one `any` tag must match when supplied, and no
`none` tags may match. An empty filter returns all active entities. Disabled
entities/descendants are excluded unless `includeDisabled: true`. Results use
stable entity allocation order.

Tags persist in `.wscene` entity `tags` arrays and follow deep cloning, editor
undo/redo and live editing. Destruction clears membership before an ID is reused.
Use tags for categories instead of empty custom component objects.

```ts
const enemy = Scene.createEntity().addTag("enemy").addTag("flying");
const enemies = Scene.findByTags({ all: ["enemy"], none: ["dead"] });
```

## `entity.move(position)` → `this`

Convenience: update the `position` field of this entity's `core:transform` while
preserving existing rotation and scale. Initialises rotation/scale to identity/`[1,1,1]`
if the component is not yet set.

```ts
const entity = Scene.createEntity();
entity.move([1, 2, 3]);
```

## `entity.setRotation([x, y, z, w])` → `this`

Set the local quaternion on an existing transform. This writes just the rotation,
so animation code that already has the desired orientation can skip a transform
read. The current position and scale are preserved. For angles in degrees,
`entity.setEulerDegrees(x, y, z)` converts to a quaternion before the same write.

## `entity.setParent(parent)` → `this`

Attach this entity to a parent. `parent` can be an `Entity`, a raw entity ID
string, or `null` to detach.

Once parented, `core:transform` values are **local** — relative to the parent's
world-space transform. Without a parent the local transform equals the world
transform.

```ts
entity.setParent(parentEntity);    // attach
entity.setParent("5:0");           // attach by raw ID
entity.setParent(null);            // detach
```
## `entity.getParent()` → `Entity | null`

Return the parent `Entity`, or `null` if this entity has no parent.

```ts
const parent = entity.getParent();
if (parent) Engine.log("info", `parent: ${parent.id}`);
```

## `entity.getChildren()` → `readonly Entity[]`

Return all direct children of this entity.

```ts
const kids = entity.getChildren();
```

## Entity lifecycle

`Entity.clone(options?: { enabled?: boolean; recursive?: boolean }): Entity`
copies authored components and descendants with fresh IDs, remapping internal entity
references. Native physics state is rebuilt. The original enabled state is preserved
unless overridden. `Entity.setEnabled(enabled: boolean): this` changes local enabled
state; `Entity.getEnabled(): boolean` reads it. `core:entity` is read-only
metadata containing `enabled` and inherited `active` flags. Disabled ancestors make
their descendants inactive: no rendering, lighting, camera or physics simulation.
Mod tick callbacks are global; they continue running, so scripts can enable entities.

Local transforms normally interpolate between simulation updates. Call
`entity.setInterpolation(false)` for a camera or mesh that must match script
graphics buffers written on the latest tick. Each ancestor keeps its own
policy. The setting is transient, applies only to presentation and resets
for new entities. Call `setInterpolation(true)` to resume smoothing.

Component queries omit inactive entities. Direct component reads and scene-local lookups still access disabled templates.

For bulk movement see [position batches](queries.md).
