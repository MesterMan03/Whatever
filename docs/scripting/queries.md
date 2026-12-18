# Scene queries and batched updates

Use a query to select entities by component. Use a position batch when you already have the entities you want to move.

## `Scene.query(selectors)`

Name selectors for typed rows. The name `entity` is reserved for the owning handle. A query captures active membership at the time of the call. Its ordinary component handles stay live. Read-only derived values such as `core:world_transform` describe the original read. Query again after adding or removing entities.

```ts
import { BuiltInComponents, Scene } from "@whatever-engine/api"
for (const { pose, sprite } of Scene.query({
  pose: BuiltInComponents.Transform,
  sprite: "core:sprite_renderer"
})) {
  if (sprite.texture) pose.position[0] += 1
}
```

The list form `Scene.query(["core:transform"])` returns rows with `entity` and `components["core:transform"]`. Named selectors also infer custom classes without requiring a serialized ID. To retain data across edits, use `row.entity.copyComponent(kind)`.

## `Scene.createQuery(fields)` → `ColumnQuery`

Custom selectors check scalar field names against the class. Transform selectors use `x`, `y` and `z`.

Use an ordinary `Scene.query` for live reads or immediate edits. For a loop that
only needs a few numbers, create a reusable query and call `read()` once per
update. This example moves active entities that have both components.

```ts
import { Component, Engine, Scene } from "@whatever-engine/api";

export class Drift extends Component {
  speed = 2;
}

let motion: ReturnType<typeof makeMotion>;
function makeMotion() {
  return Scene.createQuery({
    x: ["core:transform", "x"],
    speed: [Drift, "speed"],
  });
}
Engine.on("init", () => { motion = makeMotion(); });
Engine.on("tick", ({ deltaSeconds }) => {
  const batch = motion.read();
  const { x, speed } = batch.columns;
  for (let i = 0; i < batch.count; i++) x[i] = x[i]! + speed[i]! * deltaSeconds;
  batch.commit();
});
```

- A key names a column. Each selector pairs a local custom component class and
  top-level numeric or boolean field, or `"core:transform"` and local position
  axis `"x"`, `"y"` or `"z"`. Select 1–64 distinct fields and up to 100,000
  total cells. Booleans use 0 and 1.
- `read()` returns detached `Float64Array` columns, a row `count` and frozen
  entity `ids` in entity index order. Skip `commit()` for read-only work.
- `commit()` validates the whole batch and synchronously applies changed cells.
  Positions round to finite f32 values. Each cell consumes one host call from
  the turn budget. Leave room for other calls.
- A successful commit consumes that batch. Read again after structural changes,
  including activation or parenting, or a conflicting write. The revision
  checks are conservative. Changes elsewhere to custom data or transforms
  can invalidate batches selecting the corresponding category.

## `Scene.positionBatch(entities)` → `PositionBatch`

Use a batch when many entities move together. Create it once for a fixed list of
up to 65,536 resolved entities. Each row stores a local position as three 32-bit
floats. Rotation and scale behave like `entity.move()`.

```ts
const positions = Scene.positionBatch(entities);

function animate(time: number) {
  for (let i = 0; i < positions.length; i++) {
    positions.set(i, i * 2, Math.sin(time + i), 0);
  }
  positions.commit();
}
```

`set(index, x, y, z)` updates the buffer and returns the batch. Fill every row
before the first commit. A later `commit()` resubmits **all** rows, including
unchanged values. Rebuild the batch if membership changes. Use `entity.move()`
when other code needs to observe each move as it happens.

`commit()` checks every handle and coordinate before applying moves. An unset
row, a destroyed or recycled entity, or a coordinate that is non-finite after
conversion rejects the batch before anything moves. Valid rows apply in order,
so the last row wins for repeated entities. Writes are visible when the call
returns. Each row counts against the mod's host call budget.
