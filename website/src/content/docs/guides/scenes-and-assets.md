---
title: Scenes and assets
description: Understand VFS paths, authored hierarchy, startup scenes, and immutable component reads.
---

## Use mod-qualified paths

Assets use `mod_id://relative/path`. The path is relative to the mod's configured asset root, normally `assets/`:

```text
core://textures/player.png  → mods/core/assets/textures/player.png
core://libraries/whatever_starter/meshes/cube.obj → mods/core/libraries/whatever_starter/meshes/cube.obj
```

Scenes use their mod's `scenes/` directory. `core://main`, `core://main.wscene`, and `core://scenes/main.wscene` resolve to the same scene file.

The game owns `mods/core`. **Scene > Instantiate Prefab** opens project and official templates. Choosing an official template imports its editable asset library under `libraries/`; empty projects contain no required starter assets. A scene may reference another mod's assets or custom components only when its owning mod declares a direct dependency on that mod. Missing referenced assets and undeclared dependencies reject saving, loading and game packaging.

## Replace a texture or model

For a player texture at `core://textures/player.png`, put your new PNG in
`changes/replace/core/textures/player.png` in a [mod workspace](/reference/modding/#create-a-workspace).
A replacement for `core://models/player.glb` goes in `changes/replace/core/models/player.glb`.
Run the following command against the game and your workspace.

```sh
wmod cook ./hello-game --mod ./repaint --verify --explain
```

The player resolves changes before building the assets. Restart to see your edit.
If the game packs sprites into a page or combines textures into a material, you
can still replace one image. See [runtime asset cooking](/reference/cooking/)
for material names, shader requirements and cache behavior.

## Asset libraries and prefabs

Share authoring content as `.wasset` ZIPs with creator/license metadata. Import them through **Project > Import Asset Library**. Prefabs are `.wprefab` JSON documents with one entity tree; use **Save Selected as Prefab** to author one. Every placed or spawned hierarchy is an independent copy. Imported scripts remain inside the normal mod sandbox. See the [library format and workflows](/reference/assets/) for namespace remapping, export and the official starter catalog.

```ts
import { Prefab } from "@whatever-engine/api";

const instance = Prefab.spawn("core://prefabs/my_object.wprefab");
instance.root.setEulerDegrees(0, 90, 0);
```

## Load and address a scene

```ts
import { Engine, Scene } from "@whatever-engine/api";

Engine.on("init", () => {
  const scene = Scene.loadScene("core://main");
  const camera = scene.get("camera");
  if (Engine.mode === "client") Engine.setMainCamera(camera);
  Engine.log("info", `Loaded ${scene.entityCount} entities in ${scene.loadTime} ms`);
});
```

`script_id` is an authored scene lookup key. It differs from an entity's native runtime ID, which is opaque and generation-aware. Loading a scene creates a new hierarchy; repeated calls create repeated instances.

Scene loading validates and instantiates atomically. An invalid component or reference rejects the load instead of leaving a partly created scene.

## Choose a startup scene

In `mods/core/mod.toml`, add the property **before** `[mod]`, at the TOML root:

```toml title="mods/core/mod.toml"
initial_scene = "core://main"

[mod]
id = "core"
name = "Hello Game"
version = "0.1.0"

[game]
id = "hello_mod"

[assets]
root = "assets"
```

The engine instantiates it before script Init and selects its first enabled camera. Adopt the existing instance instead of loading a second copy:

```ts
Engine.on("init", () => {
  const scene = Scene.initialScene() ?? Scene.loadScene("core://main");
  if (Engine.mode === "client") Engine.setMainCamera(scene.get("camera"));
});
```

This assumes the project's startup scene is `core://main`. When writing a reusable mod for arbitrary projects, check `initial.path` before adopting it, as the scaffolded entry does.

## Edit data explicitly

Access a live handle directly or change several fields in a synchronous draft.

```ts
import { BuiltInComponents, Scene } from "@whatever-engine/api";

const entity = Scene.createEntity()
  .setComponent(new BuiltInComponents.Transform({ position: [0, 2, 0] }));

entity.editComponent("core:transform", (transform) => {
  transform.setScaleUniform(2);
});
```

Use `entity.copyComponent(BuiltInComponents.Transform)` to retain the previous values across edits.

See [scenes](/reference/api/scenes/) for file formats and spawning, and [entities](/reference/api/entities/) for hierarchy, cloning, tags and references. For built-in components, see [transforms](/reference/api/transforms/), [renderers](/reference/api/renderers/), [cameras](/reference/api/cameras/), [lighting](/reference/api/lighting/) and [panels](/reference/api/panels/). Custom WGSL and supported mesh formats are in the [shader reference](/reference/shaders/).
