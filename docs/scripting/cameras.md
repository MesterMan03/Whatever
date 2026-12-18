# Cameras and live textures

Choose the main view with [Engine.setMainCamera](engine.md#enginesetmaincameraentityorid).

## `BuiltInComponents.Camera`

Set `msaa` to `4` to multisample geometry or `1` for the default. Set
`postShader` to a mod asset path such as `core://shaders/grade.wgsl` or to
`null` to disable the pass. In a scene the field is `post_shader`. The engine
resolves multisampling before running the camera shader and draws UI afterwards.
Supply `fn camera_main(uv: vec2f, color: vec3f) -> vec3f`. Coordinates run from
the top left to the bottom right of the active viewport. The colour is linear RGB.
`weSample(uv)` samples the scene, clipped to that viewport. `wePixel()` gives
one pixel in viewport UVs.

For a static main view, put `// whatever:cache-static` on its own line in
the first eight lines of the camera shader. This opts into reuse of the
resolved scene across frames. Camera matrices, parameters, viewport,
resize, mesh identity and pose, global lighting and retained graphics
writes invalidate the result. A changed screen panel can redraw over that
resolution without rerendering the geometry. On the desktop queued path
an identical native UI mesh list and unchanged textures also allow reusing
the finished frame. These frames have a presentation copy and no new
world GPU sample. Profiling reports **Reuse queued frame** on the CPU.

Only use the directive when the scene depends on those inputs. Animated
meshes, local lights, camera feeds, reflection panes, volumetrics, sprites,
world text, compute and continuously updated offscreen passes bypass reuse.
The usual dynamic camera path remains the default.

Assign `camera.postParams = [1, 0, 0, 0, 0, 0, 0, 0]` to pass eight floats
to the current shader. The first four appear in WGSL as `wePost.params[0]`
and the last four as `wePost.params[1]`, both `vec4f`. They default to zero.
Assign the whole tuple to update it without recompiling the shader. The
scene field is `post_params`. The shader defines the meaning of each value.

Live components and mutable drafts for `editComponent("core:camera")`.  Makes the entity usable as a scene
camera.  Combine with `core:transform` to control position and orientation, then
activate the camera with `Engine.setMainCamera(entity.id)`.

The camera looks in the **−Z** direction of its local frame.  Rotating the
entity via `core:transform` orbits/tilts the camera accordingly.

| Field | Type | Default | Description |
|---|---|---|---|
| `fovyDegrees` | `number` | `45` | Vertical field-of-view in degrees |
| `znear` | `number` | `0.1` | Near clip plane distance |
| `zfar` | `number` | `1000` | Far clip plane distance |
| `target` | `BuiltInComponents.CameraTarget \| null` | `null` | [Live texture output](#live-camera-textures) |
| `reflections` | `BuiltInComponents.ReflectionSettings \| null` | `null` | Shared budget for planar glass in the main camera |
| `volumetrics` | `BuiltInComponents.VolumetricQuality` | `"off"` | Local light scattering and mist quality |
| `mist` | `BuiltInComponents.MistVolume[]` | `[]` | Feathered world-space banks of mist |

| Method | Returns | Description |
|---|---|---|
| `getFov()` | `number` | Current vertical FOV in degrees |
| `setFov(degrees)` | `this` | Change the vertical FOV |
| `getZNear()` | `number` | Current near clip distance |
| `setZNear(v)` | `this` | Change the near clip distance |
| `getZFar()` | `number` | Current far clip distance |
| `setZFar(v)` | `this` | Change the far clip distance |

Set `camera.reflections = { quality: "balanced", maxPixels: 65536, maxPasses: 1 }`
to cap all planar materials together. `quality` accepts `"off"`, `"low"`,
`"balanced"` or `"high"`. Optional overrides are `maxDistance` (eye to
finite glass), `sceneDistance` (reflected scene range), `maxHz` (per plane)
and whole-frame integer limits `maxPasses`, `maxPixels`, `maxTriangles`
and `maxDraws` (before batching). Named camera outputs have independent limits.
Assign `null` to restore the balanced defaults. Only materials that request
planar reflections participate. See [Planar glass](../PLANAR_REFLECTIONS.md)
for the shader contract, budget table, culling rules and frame traces.

`Profiler.latest()?.frame?.reflections` includes `candidates`, `occluded`,
`visible`, `planes`, `cached`, `deferred`, `passes`, `pixels`, `draws`,
`triangles`, `sourceTriangles`, `meshes`, `culledMeshes`, `lodMeshes`, `dropped`,
`prepareMs` and `encodeMs`. The latter two measure CPU work. Optional
`gpuMs` and `gpuFrame` identify a completed hardware sample, which can arrive
several frames later. Both are null without a completed timing query.

```ts
import { BuiltInComponents, Engine, Scene } from "@whatever-engine/api"
Engine.on("init", () => {
  if (Engine.mode !== "client") return
  const camera = Scene.createEntity()
    .setComponent(new BuiltInComponents.Transform({ position: [0, 5, 10] }))
    .setComponent(new BuiltInComponents.Camera({ fovyDegrees: 60 }))
  Engine.setMainCamera(camera)
  Engine.on("tick", ({ deltaSeconds }) => {
    camera.getComponent(BuiltInComponents.Transform)?.addZ(-5 * deltaSeconds)
  })
})
```

## Live camera textures

A camera can send a live view to one or more mesh or sprite materials. Give
the camera a `target` and use the same name as the receiving object's
`cameraFeed`. Each name should be unique within the scene. The material
samples the image from its usual diffuse texture binding in group 1.
The opening screen camera is the first active camera without a target.
You can still select any camera explicitly with `Engine.setMainCamera`.

```ts
const lens = Scene.createEntity()
  .setComponent(new BuiltInComponents.Transform({ position: [1, 2, 4] }))
  .setComponent(new BuiltInComponents.Camera({
    fovyDegrees: 54, znear: 0.05, zfar: 80,
    target: { name: "hall", size: [640, 360] }
  }));
const screen = Scene.spawnMesh("demo://screen.glb", "demo://display.wgsl", [3, 1, 0],
  { cameraFeed: "hall" });
```

`target.size` is the render resolution in pixels. An ordinary camera looks
along local −Z and uses the target's aspect ratio. For a planar mirror, add
`mirror: [width, height]` in **world units** to the target. Centre the
camera transform on the glass. Local +Z points into the room and +Y points up.
The mirror reflects the active eye through the plane and uses the four edges
of the glass as the viewing window. Geometry behind the glass is clipped.
The virtual camera faces back into the room. Sample its texture at
`vec2f(1.0 - uv.x, uv.y)` for a surface with UV origin at the top left as
seen from the room. The mirror dimensions are independent of transform scale.

`visibility` on a mesh or sprite accepts `"both"` (default), `"main"`
(screen only) or `"camera"` (texture cameras only). The last setting can
show a full character in a mirror while a main-only mesh holds the
first-person props. Shared shadow maps omit view-specific geometry. Camera
screens stay out of secondary passes to prevent feedback. When a feed is
unavailable, the object keeps its ordinary material. Disable the camera
entity or set `target` to `null` to stop rendering a view.
For flat mesh screens whose shader preserves their geometry, include
`// whatever:frustum-cull` at the top of the shader so the renderer can
skip an output when its screens are outside the main frustum. Sprites
with a feed have automatic bounds and may omit the fallback texture.

The editor inspector exposes **Render to texture** on a camera, along
with its name, resolution and optional **Planar mirror** dimensions.
Enter that name in **Camera feed** on a mesh or sprite. The **Visible in**
selector controls which view types draw the object.

The renderer draws up to four visible feeds per frame, with a combined
limit of 4,194,304 pixels and a maximum edge of 2,048 pixels per feed.
Keep small monitors at low resolution. Texture cameras use one sample
per pixel, scene lighting and world geometry. Screen UI and camera effects
run only for the main view.
