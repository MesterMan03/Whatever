# `Scene`

Entity and component management. Entities are identified by opaque string IDs of
the form `"index:generation"`. Built-in components use the `core:` namespace.

Most callers should work with `Entity` objects returned by `Scene.createEntity`,
`Scene.listEntities`, `Scene.spawnSprite`, and `Scene.query` rather than calling
component helpers with raw IDs.

## Startup scenes

`Scene.initialScene(): LoadedScene | null` returns the scene preloaded before Init
by the core mod's top-level `initial_scene = "my_game://main"` setting in mod.toml.
`LoadedScene.path` identifies its source. Mods can attach behavior to those IDs
instead of instantiating the scene again. Startup chooses its first enabled camera;
scripts can select another camera normally. Init now includes optional initial_scene
metadata.

## `Prefab.spawn(path)`

`Prefab.spawn(path): PrefabInstance` creates an independent hierarchy immediately,
with `root`, `get(scriptId)`, `entities()`, `entityCount`, `path` and `loadTime`.
Creation is atomic and enforces direct mod dependencies. See [assets](../ASSETS.md).

## `Scene.loadScene(path)` → `LoadedScene`

Use `loaded.get(scriptId)` for required named entities. Use `loaded.find(scriptId)` for optional names, which return null when absent. Prefab instances support the same lookups.

The calling mod may load its own scenes or scenes from directly declared dependencies.
Authored assets and custom component types are validated against the scene-owning
mod's direct dependencies before anything is instantiated. Native component IDs
remain available without a mod dependency. Typed asset fields, including nested
custom component fields, must resolve to existing VFS assets. Ordinary text fields
are not interpreted as asset references.

Instantiate a versioned JSON `.wscene` from a loaded mod. `my_mod://level` and
`my_mod://scenes/level.wscene` both load `my_mod/scenes/level.wscene`. Nested
paths such as `my_mod://levels/intro` are supported. Scene files are ordinary
mod resources, available in both client and server modes.

```json
{
  "version": 1,
  "entities": [
    {
      "name": "Root",
      "script_id": "root",
      "components": {
        "core:transform": {
          "position": [0, 0, 0],
          "rotation": [0, 0, 0, 1],
          "scale": [1, 1, 1]
        }
      },
      "children": [
        {
          "name": "Child",
          "script_id": "child",
          "components": {
            "my_mod:target": {"entity": {"$entity": "root"}}
          }
        }
      ]
    }
  ]
}
```

`children` encodes parentage; transforms are local to the parent. `name` is an
optional editor label. `script_id` is an optional, nonempty name unique within
the file. There are no predefined runtime entity IDs. Components use their
registered data schemas and may belong to any loaded mod. An optional `tags` array stores up to 32 unique tags. Explicit `{"$entity":"name"}`
references are resolved against this scene's script IDs, including forward
references. Ordinary strings are preserved. Native derived state such as
`core:rigid_body_state` cannot be authored.

Authored physics components use the same native validation and defaults as script
commands. A scene rigid body must explicitly reference a scene entity with
`core:physics_world`, for example `"world":{"$entity":"world"}`. Standalone
colliders (`"body":null`) must also name that world. An omitted collider body
attaches to its own entity; explicit body references support compound colliders.
Scene loading never creates a hidden default world outside the scene instance.

```ts
const scene = Scene.loadScene("my_mod://level");
const root: Entity = scene.get("root");
const all: Entity[] = scene.entities();
Engine.log("info", `${scene.entityCount} entities loaded in ${scene.loadTime} ms`);
```

`LoadedScene` is exported from `@whatever-engine/api`. `get(scriptId)` throws
if the name does not exist in this instance. `entities()` returns a new array
of entity wrappers in parent-first file order; `entityCount` is its original
size and `loadTime` measures native reading, parsing and instantiation in
milliseconds. These describe the instance at load time; destroying an entity
later does not remove it from this metadata.

The load executes synchronously before returning. Each call creates an independent instance with fresh
generational IDs. Duplicate names, unresolved references, invalid built-in
components, unknown document fields/versions, excessive hierarchy depth or
missing files throw an error. Failed instances are fully rolled back;
existing entities remain alive. The native hierarchy limit is 64 levels and
the entity limit is 100,000, in addition to the JSON parser's nesting limits.

Loading does not replace the world or select a main camera. Scripts control
those actions, for example `Engine.setMainCamera(scene.get("camera").id)`.
Render resources are invalidated for the new hierarchy and authored physics
components join the normal native simulation phase. See [editor and project
workflows](../EDITOR.md).

The VFS preserves existing asset paths such as `core://shaders/sprite.wgsl`.
It also mounts a mod's `scenes/` folder at `mod_id://scenes/`. Additional
contained folders can be declared with `[mounts]` in `mod.toml`, for example
`data = "data"`; this exposes `mod_id://data/...`. `scenes = "levels"` changes
the physical scene folder while retaining the virtual `scenes/` prefix.
Mounts share VFS override resolution and cannot escape the mod root.

## `Scene.createEntity()` → `Entity`

Create a new entity and return it.

```ts
const entity = Scene.createEntity();
```

## `Scene.listEntities()` → `readonly Entity[]`

Returns all living entities. Use the methods on each entity to read components, change a parent, move or destroy it. The raw ID helpers remain for compatibility.

## `Scene.find(idOrReference)`

`Scene.find(idOrReference)` checks the entity index and generation. It returns an `Entity` for a live handle, including a disabled entity, and `null` for a stale one.

See [queries and batches](queries.md) for iterating over components and [entities](entities.md) for working with a single result.

## `Scene.spawnText(text, position, options)` → `Entity`

Convenience: create an entity with `core:transform` and `core:text_renderer` pre-attached. Returns the entity.

```ts
const label = Scene.spawnText("Hello, world!", [0, 0, 0], {
  font: "core://fonts/default.ttf", shader: "core://shaders/sprite.wgsl",
});

// With options:
const label = Scene.spawnText("Score: 0", [0, 0, 2], {
  font: "my_mod://fonts/custom.ttf",
  shader: "core://shaders/sprite.wgsl",
  fontSize: 32,                        // optional, defaults to 24
  color: [1, 0.8, 0, 1],               // optional RGBA, defaults to [1, 1, 1, 1]
});
```

## `Scene.spawnSprite(texture, shader, position, scale?, options?)` → `Entity`

Convenience: create an entity with `core:transform` and `core:sprite_renderer`
pre-attached. Pass the shader's VFS path explicitly.

```ts
const entity = Scene.spawnSprite(
  "my_mod://textures/player.png",
  "core://shaders/sprite.wgsl",
  [0, 0, 0],
  [1, 1, 1],   // optional, defaults to [1, 1, 1]
);
```

## Model assets

`Scene.listMeshes("demo://models")` recursively lists full, sorted VFS paths to
`.glb`, `.gltf`, `.obj` and `.json` candidates under a folder of the calling mod.
For split glTF files, keep [external buffers and base-colour images](../COOKING.md#model-dependencies) in their relative locations.
Listing checks extensions only. A single query is limited to 4,096 names and 512 KiB
of path strings. Use narrower folders for larger libraries.

`Scene.inspectMesh(path, { scene?, collision? }?)` imports the same selected scene as
the renderer, without spawning anything. Cache the returned `MeshInfo` during setup.
It includes indexed `min` and `max` triples in model space after node transforms,
`vertexCount`, `triangleCount` and `materialCount`. Import errors throw, including a
missing named scene. With `collision: true`, the result may also contain

- `geometry.vertices` and `geometry.indices` as arrays of triples for
  `Physics.Shape.triMesh`. Identical positions are welded and degenerate faces
  skipped. Limited to 4,096 source triangles and 4,096 welded positions.
- `hull` as points for `Physics.Shape.convexHull` if a solid hull can be built
  from up to 1,024 positions with up to 256 hull points.

Use a separate low-detail collision asset or a primitive when optional data
is absent. Apply the same local offset and scale to the collision data as to
the rendered mesh. Use triangle meshes for fixed scenery and solid shapes
for moving bodies.

## `Scene.spawnMesh(mesh, shader, position, options?)` → `Entity`

Convenience: create an entity with `core:transform` and `core:mesh_renderer` pre-attached.

```ts
const entity = Scene.spawnMesh(
  "my_mod://meshes/triangle.glb",       // mesh path
  "my_mod://shaders/tint.wgsl",     // shader path
  [0, 0, -5],                       // world position
  {
    texture: "my_mod://textures/crate.png",  // optional
    scene:   "Crate",                       // optional named glTF scene
    scale:   [2, 2, 2],                      // optional, defaults to [1, 1, 1]
  },
);
```

## `Scene.addAmbientLight(color?, intensity?)` → `Entity`

Convenience: create an entity and attach `core:ambient_light`. Multiple ambient lights are additive.

```ts
Scene.addAmbientLight([1, 0.9, 0.7], 0.15);
```

## `Scene.addDirectionalLight(direction, color?, intensity?)` → `Entity`

Convenience: create an entity and attach `core:directional_light`.

```ts
Scene.addDirectionalLight([0, -1, -0.3], [1, 1, 1], 1.0);
```

## `Scene.addPointLight(position, color?, intensity?, range?)` → `Entity`

Convenience: create an entity with `core:transform` + `core:point_light`. The light is emitted from `position` in all directions.

```ts
Scene.addPointLight([0, 3, 0], [1, 0.5, 0.1], 2.0, 15);
```

## Legacy scene helpers

The ID-based `Scene.moveEntity`, `destroyEntity`, `removeComponent`, `getComponent`, `setParent`, `getParent` and `getChildren` methods remain available for existing scripts. In new code, resolve an ID with `Scene.find(id)` and call the entity method. The legacy hierarchy methods return IDs, while the entity methods return handles.

## Built-in component shapes and classes

Live `getComponent` handles, detached `copyComponent` results and `editComponent` drafts provide the native helpers in the linked component guides. Prefer direct fields for simple reads and writes. The individual channel, path, text, camera and intensity getters and setters are compatibility methods.

Browse [transforms](transforms.md), [renderers](renderers.md), [cameras](cameras.md), [lights](lighting.md) and [screen panels](panels.md).
