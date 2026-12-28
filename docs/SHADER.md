# Custom Shaders

See [Runtime asset cooking](COOKING.md) for two optional shader contracts. Use `// whatever:sprite-atlas` for sprites that use local UVs and `// whatever:materials` for a layered mesh material. Keep an instancing directive on line one. The atlas and material declarations belong within the first eight lines.

The engine owns the rendering *frame structure* — camera uniform, texture bindings,
vertex layout, and render pass setup.  Mods supply the WGSL shaders that decide
what pixels look like.  As long as a shader satisfies the contract below, the
engine can load and run it without any Rust changes.

---

Xbox exports can include [precompiled Direct3D shader stages](XBOX_UWP.md#precompiled-shader-stages). Keep WGSL in the packs so the renderer can prepare the same source and handle new or modified stages.

## Standard Shader Contract

This section describes material shaders. [Camera shaders](LIGHTING.md#camera-effects)
use a single function after scene rendering. [Clustered lighting](LIGHTING.md#custom-materials)
adds a shared WGSL library to materials with a `// whatever:clustered` marker.
It reserves group 2 bindings 1–3 for the grid, lights and baked field, plus
4–6 for a depth array, comparison sampler and light matrices. For each
local light multiply direct diffuse and specular terms by
`weShadow(lamp, worldPosition, unitWorldNormal)`. This returns 1 for lights
without a live map. See [live shadows](LIGHTING.md#live-shadows).

### Bind groups

```wgsl
// Group 0 — provided by the engine every frame (camera).
struct CameraUniform {
    view_proj: mat4x4<f32>,  // bytes 0–63
    position:  vec3<f32>,    // bytes 64–75 — world-space camera position (for specular)
    _pad:      f32,          // bytes 76–79
    params:    array<vec4f, 2>, // bytes 80–111, optional camera.postParams
}
@group(0) @binding(0) var<uniform> camera: CameraUniform;

// Group 1 — provided by the engine per draw call (texture).
// Always bound; may be a 1×1 opaque-white fallback when no texture is set.
@group(1) @binding(0) var t_diffuse: texture_2d<f32>;
@group(1) @binding(1) var s_diffuse: sampler;

// Group 2 — lighting uniform, provided every frame.
// Always bound; shaders that don't need lighting may declare it but ignore it,
// or omit the declaration entirely (the binding still exists on the GPU side).
struct DirectionalLight {
    direction: vec3<f32>, _pad0: f32,
    color:     vec3<f32>, intensity: f32,
}
struct PointLight {
    position: vec3<f32>, range: f32,
    color:    vec3<f32>, intensity: f32,
}
struct LightingUniform {
    ambient_color:     vec3<f32>, ambient_intensity: f32,
    dir_light_count:   u32, point_light_count: u32, _pad: vec2<u32>,
    dir_lights:        array<DirectionalLight, 4>,   // max 4 directional lights
    point_lights:      array<PointLight, 8>,         // max 8 point lights
}
@group(2) @binding(0) var<uniform> lighting: LightingUniform;
```

The camera buffer is 112 bytes. Shaders may keep the 64-byte matrix or the 80-byte
matrix and position prefix. The two optional vectors share the values of
`camera.postParams` with the camera effect. For example, a game can send elapsed
simulation time for water and pause it while the menu is open.

These optional markers may appear within the first eight lines of a material.

- `// whatever:prewarm-msaa` compiles 1× and 4× variants during scene opening.
  Materials added later by scripts prepare both on first use.
  Use this when the player can change sample count during play.
- `// whatever:prewarm-msaa-desktop` prepares both variants on desktop.
  UWP builds prepare the selected count only. Use this for a fixed Xbox display preset.
- `// whatever:depth-read-only` keeps depth testing and disables writes, including
  the depth prepass. Use it for blended overlays such as contact shadows. Draw
  them after opaque receivers and disable shadow casting on the mesh.

### Vertex attributes

```wgsl
struct VertexInput {
    @location(0) position:   vec3<f32>,  // world-space at vs_main or mesh_vertex
    @location(1) tex_coords: vec2<f32>,
    @location(2) normal:     vec3<f32>,  // world-space normal
    @location(3) color:      vec4<f32>,  // linear vertex color, white by default
}
```

The engine supplies all four attributes. Shaders can declare the ones they use.

### Required entry points

The vertex entry point must be `vs_main`; the fragment entry point must be `fs_main`.

### Output

The fragment shader must write to `@location(0)` as `vec4<f32>` (RGBA).
Alpha blending is always enabled — the alpha channel is respected.

---

## Mesh visibility

Put `// whatever:frustum-cull` within the first eight lines of a mesh or sprite shader to
reject instances entirely outside the view before drawing. Keep an instancing
marker on line one if present. The renderer caches local mesh bounds, updates
their world extents with the interpolated transform and keeps any box touching
a clip plane. This works with both CPU and instanced transforms.

Use the marker only if the shader projects geometry within its local bounds.
Leave it off for billboards, displaced vertices and screen-space effects that
can move beyond those bounds. The feature has no effect on simulation, physics,
shadows in the baker, or the enabled state of the entity. Use
`WHATEVER_DISABLE_FRUSTUM_CULLING=1` for a comparison run.

## Mesh instancing

The starter mesh shaders opt in to GPU instancing. Give multiple entities the
same mesh, scene, shader and texture override to let the renderer share geometry
and combine compatible primitives automatically. No script changes are needed.
Older shaders and existing copies of starter assets keep their original behavior
until you opt them in. Text retains its own draw path.

Choose one directive on the **first line** of a mesh or sprite shader.

| First line | Behavior |
|---|---|
| `// whatever:instanced` | Merge adjacent compatible items in the pipeline's draw list. Use when order matters. |
| `// whatever:instanced-opaque` | Also group matching geometry and materials within the pipeline. Use only if reordering is safe, including equal-depth fragments. |
| Neither | Bake vertices on the CPU and draw each primitive separately. |

If expensive opaque geometry frequently hides more geometry, try adding
`// whatever:depth-prepass` within the first eight lines of an
`instanced-opaque` shader. The renderer first draws just the depths, then
runs the material on matching samples with blending disabled. Both draws
use the same vertex entry point, transform, viewport and sample count.
On iPhone and Android, the same tag schedules a single opaque draw ahead of transparency.
The mobile renderer writes depth and color together so the GPU processes the vertices once.
Only opt in for solid materials with deterministic positions, full coverage
and no fragment depth changes. Keep foliage cutouts, contact shadows, alpha
blending and other partial coverage on a separate material. Measure before
and after since the extra vertex and index work can outweigh the saving.

For per-instance values, optionally declare `@location(7) params: vec4f`
inside `VertexInput`. The renderer supplies `MeshRenderer.instanceData` or
zeroes. Geometry, material and pipeline batching are unaffected. This input
requires the instanced path. A shader that must also support CPU mode can
use a separate input struct without location 7 for its fallback.

Keep `vs_main` as a fallback and move its body into `mesh_vertex`. Both paths
hand that function world-space positions and normals. The following complete
shader colors an opaque mesh by its world-space normal.

```wgsl
// whatever:instanced-opaque
struct Camera { view_proj: mat4x4f }
@group(0) @binding(0) var<uniform> camera: Camera;

struct VertexInput {
    @location(0) position: vec3f,
    @location(2) normal: vec3f,
}
struct VertexOutput {
    @builtin(position) clip: vec4f,
    @location(0) normal: vec3f,
}
fn mesh_vertex(input: VertexInput) -> VertexOutput {
    return VertexOutput(camera.view_proj * vec4f(input.position, 1), input.normal);
}
@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    return mesh_vertex(input);
}
@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4f {
    return vec4f(input.normal * 0.5 + 0.5, 1.0);
}
```

The names `VertexInput`, `VertexOutput`, `position`, `normal` and `mesh_vertex`
are part of this optional contract. Inputs can also carry the standard UV and
color attributes. The engine appends `vs_instanced` and `whatever_rotate` to
the module and reserves input locations 4–6 for a quaternion (xyzw), position
and scale. Each instance costs 40 bytes per submitted primitive. Normals use
the inverse transpose, with zero normals for singular scales. Mirrored meshes
use reversed winding and batch separately. Different material bindings, index
ranges, geometry buffers or culling modes split batches. Sharing a texture path
allows matching overrides to share a binding.

Set `WHATEVER_DISABLE_INSTANCING=1` before launch to force the CPU path,
then unset it to restore automatic batching. Compare
`Profiler.latest()?.frame?.unbatched_draw_calls` and `draw_calls` or run
`bun run markbench standard` with and without `--no-instancing`.
Instancing saves CPU work but shifts vertex transforms to the GPU. Measure
both time and submission counts on the target hardware.

## Sprite instancing

Sprites can use the same directives and `mesh_vertex` contract. The local
quad lies in the XZ plane and measures one unit on each side. The renderer
streams the visible transforms once per camera. Matching shader and resolved
texture bindings can share a draw, including when a panel or camera feed
overrides the texture. A different binding starts a new batch.

See [Riverkin's cutout shader](../games/riverkin/mods/core/assets/settler.wgsl)
for an opaque example. It discards transparent texels and writes solid color
for the rest. Use the ordered directive for blended sprites. Keep unmarked
shaders for custom vertex inputs or effects that need the legacy vertex data.
They still share the upload but receive four world-space vertices per sprite.
The instanced shader transforms the local +Z normal by the inverse transpose.
Legacy sprites rotate +Z directly, so check the normal if you light a mirrored
sprite. The frustum marker assumes all vertices stay within the rotated quad.

## Minimal working example

This is the built-in sprite shader (`core://shaders/sprite.wgsl`).
Copy it as a starting point:

```wgsl
struct CameraUniform { view_proj: mat4x4<f32>, position: vec3<f32>, _pad: f32 }
@group(0) @binding(0) var<uniform> camera: CameraUniform;

struct VertexInput {
    @location(0) position:   vec3<f32>,
    @location(1) tex_coords: vec2<f32>,
    @location(2) normal:     vec3<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0)       tex_coords:    vec2<f32>,
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_position = camera.view_proj * vec4<f32>(in.position, 1.0);
    out.tex_coords    = in.tex_coords;
    return out;
}

@group(1) @binding(0) var t_diffuse: texture_2d<f32>;
@group(1) @binding(1) var s_diffuse: sampler;

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(t_diffuse, s_diffuse, in.tex_coords);
}
```

---

## Using a custom shader with `core:sprite_renderer`

Set the `shader` field when creating or updating a `SpriteRenderer`:

```typescript
import { BuiltInComponents, Scene } from "@whatever-engine/api";

const entity = Scene.spawnSprite(
  "my_mod://textures/player.png",
  [0, 0, 0],
  [1, 1, 1],
);
// Switch to a custom shader at any time:
entity.setComponent(new BuiltInComponents.SpriteRenderer({
  texture: "my_mod://textures/player.png",
  shader:  "my_mod://shaders/outline.wgsl",
}));
```

When `shader` is omitted it defaults to `"core://shaders/sprite.wgsl"`.

---

## Using `core:mesh_renderer`

`MeshRenderer` renders arbitrary triangle geometry instead of a quad.

```typescript
import { Scene } from "@whatever-engine/api";

const entity = Scene.spawnMesh(
  "my_mod://meshes/triangle.glb",      // mesh file path
  "my_mod://shaders/solid.wgsl",   // shader path
  [0, 0, -5],                      // world position
  { texture: "my_mod://textures/crate.png" },
);
```

Or via the low-level component API:

```typescript
import { BuiltInComponents } from "@whatever-engine/api";

entity.setComponent(new BuiltInComponents.MeshRenderer({
  mesh:    "my_mod://meshes/cube.obj",
  shader:  "core://shaders/sprite.wgsl",
  texture: "my_mod://textures/crate.png",  // optional
}));
```

---

## Mesh file formats

The format is detected automatically from the file extension.

### `.json` — custom simple format

```json
{
  "vertices": [
    [x, y, z, u, v],
    [x, y, z, u, v, nx, ny, nz],
    ...
  ],
  "indices": [0, 1, 2, ...]
}
```

- `vertices` — each entry is `[x, y, z, tex_u, tex_v]` (5 values) or `[x, y, z, tex_u, tex_v, nx, ny, nz]` (8 values with normals). Normals default to `[0, 0, 1]` when omitted.
- `indices`  — triangle list; every three indices form one triangle
- Mesh indices use unsigned 32-bit integers.

### `.obj` — Wavefront OBJ

- Standard triangulated OBJ geometry
- Materials (`.mtl` references) are silently ignored — geometry only
- UV coordinates are read from `vt` entries; if absent they default to `[0, 0]`
- Multiple objects/groups are merged into a single draw call

### `.glb` / `.gltf` — glTF 2.0

- Keep GLB models self-contained. A `.gltf` can also reference [relative .bin buffers and PNG or JPEG base-color images](COOKING.md#model-dependencies) in the same mod.
- The importer traverses the default scene (or the first scene if none is designated). Set the mesh renderer's `scene` field to select a glTF scene by name.
- Node matrices compose through the hierarchy. Mesh instances preserve their placement, including reflections. Triangle lists, strips and fans support indexed and non-indexed geometry.
- Each primitive retains its material. The starter shaders combine the embedded base-color texture, linear base-color factor and `COLOR_0`. The importer uses the material's UV set and wrap modes, respects double-sided materials and generates flat normals where needed.
- An explicit mesh renderer `texture` overrides the base-color texture and factor on all primitives. Clear the override to restore the model materials.

---

## Common patterns

### Solid colour (ignore texture)

```wgsl
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.0, 0.5, 1.0); // hot pink
}
```

### Tint the texture

```wgsl
const TINT: vec4<f32> = vec4<f32>(1.0, 0.4, 0.0, 1.0); // orange

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(t_diffuse, s_diffuse, in.tex_coords) * TINT;
}
```

### Blinn-Phong lighting (mesh shader)

The starter library's `mesh_lit.wgsl` implements Blinn-Phong lighting with
clustered local lights and baked diffuse irradiance.
Copy it as a starting point for any lit mesh shader:

```wgsl
// Key fragment shader logic:
let N = normalize(in.world_normal);
let V = normalize(camera.position - in.world_pos);
var color = lighting.ambient_color * lighting.ambient_intensity * base.rgb;

for (var i = 0u; i < lighting.dir_light_count; i++) {
    let L = normalize(lighting.dir_lights[i].direction);
    let H = normalize(L + V);
    let light = lighting.dir_lights[i].color * lighting.dir_lights[i].intensity;
    color += light * (max(dot(N, L), 0.0) * base.rgb
                    + pow(max(dot(N, H), 0.0), 32.0) * 0.3);
}
// ...similar loop for point lights with quadratic attenuation...
```

`world_pos` and `world_normal` come from `in.position` / `in.normal` directly —
the engine already bakes the entity's `core:transform` into the vertex data on the CPU.

### UV offset (scroll effect)

```wgsl
// Scroll offset must be baked in by the engine in v1 (no time uniform yet).
// As a static example, shift UVs by half:
@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let uv = fract(in.tex_coords + vec2<f32>(0.5, 0.0));
    return textureSample(t_diffuse, s_diffuse, uv);
}
```

### Vertex displacement (wave effect)

```wgsl
// Displace Y by a sine wave based on X position.
// Without a time uniform the wave is static.
@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var pos = in.position;
    pos.y += sin(pos.x * 3.14159) * 0.1;
    var out: VertexOutput;
    out.clip_position = camera.view_proj * vec4<f32>(pos, 1.0);
    out.tex_coords    = in.tex_coords;
    return out;
}
```

---

## Limitations

- **No custom bind groups** beyond group 2. There are no per-entity uniforms or
  time uniform. [Layered materials](COOKING.md#layered-materials) provide one
  `vec4f` of parameters per surface through `weMaterials`.
- The legacy uniform provides four directional and eight point lights. The
  [clustered iterator](LIGHTING.md#custom-materials) considers up to 1,024
  visible point and spot lights per view. Overflow is visible in the profiler.
- **CPU mesh fallback** — changing an unmarked mesh's transform re-uploads
  its vertices. Opt into [mesh instancing](#mesh-instancing) to share geometry.
- **Pipeline compiled on first use** — a shader is compiled when the first entity
  with that shader path is registered. This may cause a brief stall. Use the test
  mod's `spawnmesh` command to trigger compilation before gameplay starts.
- Studio refreshes WGSL in the scene preview after disk changes. Restart a running player to load new shader source.
- **glTF** — transforms, base color and compatible four-influence skins are imported. Drive the named joints from script. Embedded animation clips, morph weights and additional PBR texture channels are unsupported.

---

## Live camera parameters

Use `camera.postParams` to update eight floats without switching pipelines.
A camera shader reads them as `wePost.params[0]` and `wePost.params[1]`.
The colours passed to and returned from `camera_main` are linear. Convert
to display codes before reducing a colour palette, then convert back before
returning. Screen panels render after this pass. See [camera settings](scripting/cameras.md).

## Future extensions (planned)

- Time and frame-number uniforms for animated shaders
- Live shader source reload during Play
- Multi-texture support (group 1 slots 2–N)
