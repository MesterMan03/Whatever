# Sprites, meshes and world text

Use [Scene](scenes.md) to spawn a drawable or attach a renderer to an existing entity.

Sprite and mesh renderers accept [view options](cameras.md#live-camera-textures)
on the component or in the final options argument to `Scene.spawnSprite` or `Scene.spawnMesh`.

## `BuiltInComponents.SpriteRenderer`

Live components and mutable drafts for `editComponent("core:sprite_renderer")`.

| Field | Type | Default | Description |
|---|---|---|---|
| `texture` | `string` | — | VFS path `mod_id://path/to/texture` |
| `shader` | `string` | `"core://shaders/sprite.wgsl"` | VFS path to a WGSL shader; see the [shader reference](../SHADER.md) |

| Method | Returns | Description |
|---|---|---|
| `getTexture()` | `string` | Current texture path |
| `setTexture(path)` | `this` | Change the texture |
| `getShader()` | `string` | Current shader VFS path |
| `setShader(path)` | `this` | Change the shader |

Sprites are rendered on the XZ plane; the Y axis is up. A sprite becomes visible as soon as the entity has **both** `core:transform` and `core:sprite_renderer` set.

## `BuiltInComponents.MeshRenderer`

Set `castShadows` to true for an opaque mesh that should cast live shadows.
It defaults to false. The mesh can move or be reparented. Mark the relevant
point or spot light with `shadows: true` and use a clustered material that
samples `weShadow` on the receiver. Both `castShadows` and `bakeOccluder`
are available in the options passed to `Scene.spawnMesh`.

Set `bakeOccluder` on permanent geometry that should block light and receive a
first diffuse bounce during an offline bake. The field defaults to `false`.
Moving an occluder in a script leaves its precomputed shadows in place until the
next bake. Any mesh using a compatible shader can sample the results as it moves.

Live components and mutable drafts for `editComponent("core:mesh_renderer")`. Renders arbitrary triangle geometry from a mesh file.

| Field | Type | Default | Description |
|---|---|---|---|
| `mesh` | `string` | — | VFS path to mesh file (`.json`, `.obj`, `.glb`, `.gltf`) |
| `shader` | `string` | `"core://shaders/mesh_lit.wgsl"` | VFS path to a WGSL shader |
| `texture` | `string \| null` | `null` | Optional base-color override for every primitive. Clear to use the model's materials. |
| `scene` | `string \| null` | `null` | Named glTF scene. The default loads the asset's default scene, or its first scene. |

| Method | Returns | Description |
|---|---|---|
| `getMesh()` | `string` | Current mesh VFS path |
| `getScene()` | `string \| null` | Current glTF scene selection |
| `setScene(name)` | `this` | Select a named glTF scene or pass `null` to restore the default |
| `setMesh(path)` | `this` | Change the mesh |
| `getShader()` | `string` | Current shader VFS path |
| `setShader(path)` | `this` | Change the shader |
| `getTexture()` | `string \| null` | Current texture path or `null` |
| `setTexture(path)` | `this` | Change the texture |

A mesh entity becomes visible as soon as it has **both** `core:transform` and `core:mesh_renderer` set. The engine applies the transform (position, rotation, scale) to the mesh vertices on the CPU at upload time. See `docs/SHADER.md` for the supported mesh formats and shader contract.

## `BuiltInComponents.TextRenderer`

Live components and mutable drafts for `editComponent("core:text_renderer")`. Renders a UTF-8 string at the entity's world-space Transform position, projected to screen coordinates.

| Field | Type | Default | Description |
|---|---|---|---|
| `text` | `string` | `""` | The string to render |
| `font` | `string` | `"core://fonts/default.ttf"` | VFS path to a TTF or OTF font |
| `fontSize` | `number` | `24` | Font size in logical pixels |
| `color` | `[r, g, b, a]` | `[1, 1, 1, 1]` | RGBA colour, each channel in `[0.0, 1.0]` |

| Method | Returns | Description |
|---|---|---|
| `getText()` | `string` | Current text string |
| `setText(text)` | `this` | Change the displayed text |
| `getFont()` | `string` | Current font VFS path |
| `setFont(path)` | `this` | Change the font |
| `getFontSize()` | `number` | Current font size |
| `setFontSize(size)` | `this` | Change the font size |
| `getColor()` | `[r, g, b, a]` | Copy of the colour tuple |
| `setColor(r, g, b, a)` | `this` | Change the colour |

Text is rendered on top of sprites. The official starter library includes Noto Sans;
after import its path is `<mod>://libraries/whatever_starter/fonts/default.ttf`.
Mods may supply other TTF/OTF fonts and pass their VFS path in the `font` field.

```ts
import { Engine, Scene } from "@whatever-engine/api"
const assets = "core://libraries/whatever_starter/"
const label = Scene.spawnText("Hello!", [0, 0, 0], {
  font: assets + "fonts/default.ttf",
  shader: assets + "shaders/sprite.wgsl",
  fontSize: 36,
})
Engine.on("tick", ({ tickNumber }) => {
  const renderer = label.getComponent("core:text_renderer")
  if (renderer) renderer.text = "Tick " + tickNumber
})
```
