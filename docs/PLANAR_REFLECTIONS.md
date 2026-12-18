# Planar glass

Use a planar material on flat transparent geometry that should pick up the
surrounding room at close range. Whatever reuses the main scene and the same
off-axis projection as [mirror cameras](scripting/cameras.md#live-camera-textures).
A material can still sample its own texture. It needs no camera entity,
target name, duplicate scene or screen-space trace.

## Making a window

1. Put each flat pane on a separate mesh entity. Keep the frame on an opaque
   mesh. Use the local XY, XZ or YZ plane. The thinnest local dimension
   identifies the normal, and must be at most 5% of the smaller side.
   The pivot can be offset. Rotate, translate and scale the entity normally.
2. Add `// whatever:planar-reflection` within the first eight lines of the
   material shader. Keep the instancing directive first if present.
3. Pass the original straight-alpha colour, world position, world normal,
   camera position, roughness and strength to `wePlanarGlass`. Return its
   result. Render glass after opaque surfaces so the depth test can reject
   hidden panes. For two-sided glass, ensure each viewing direction blends
   one surface.

```wgsl
// whatever:instanced
// whatever:frustum-cull
// whatever:planar-reflection

// The ordinary material provides the camera, vertex types and mesh_vertex.
@fragment
fn fs_main(v: VertexOutput) -> @location(0) vec4f {
    let tint = vec4f(.09, .12, .17, .08);
    return wePlanarGlass(tint, v.p, v.n, camera.position, .25, 1.);
}
```

Group 3 is engine-owned for marked materials. Groups 0–2 keep their normal
camera, surface and lighting bindings. The helper projects onto the stored
image, so it also works across adjacent panes with unrelated local UVs.
Do not flip U. A Schlick Fresnel term starts at 4% at normal incidence.
Roughness from 0 to 1 broadens the sample footprint and reduces grazing
glare. Strength scales the reflection. The material retains its existing
highlights and transmission. At the distance limit, on a cache miss, or
with quality off, the original material is returned unchanged.

## Camera settings

Assign `reflections` on the **main** camera. All visible glass spends one
budget each rendered frame. Named camera outputs retain their own limits.
The editor exposes the preset. The SDK also accepts overrides.

```ts
const camera = eye.getComponent("core:camera")!;
camera.reflections = {
  quality: "balanced",
  maxPixels: 65536,
  maxTriangles: 48000,
  maxPasses: 1,
  maxDraws: 240,
  maxHz: 24,
  maxDistance: 3,
  sceneDistance: 12,
};
```

| Preset | Reach | Scene range | Idle Hz | Long edge | Cached planes | Passes | Pixels | Triangles | Draws before batching |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Low | 2.4 | 9 | 3 | 128 | 2 | 1 | 16,384 | 24,000 | 128 |
| Balanced | 3 | 13 | 6 | 256 | 3 | 1 | 65,536 | 64,000 | 320 |
| High | 4 | 18 | 8 | 384 | 4 | 2 | 196,608 | 140,000 | 640 |

Moving views request an update on each rendered frame, subject to the
shared budget. Set `maxHz` explicitly to limit them. The idle rates above
apply to a stationary scene and camera and fall with visible coverage.

Use `{ quality: "off" }` to disable updates and release the cache. Use
`null` to restore Balanced. Zero in a limit also disables the system.
Positive overrides are bounded by 12 world units of reach, 64 of scene
range, 120 Hz, the preset's slot count, 589,824 pixels, 1,000,000 triangles
and 4,096 draws. The smallest target is 32 × 32. The budgets limit work,
not elapsed time. Misbehaving custom shaders can still be expensive.

## What gets drawn

- The camera clips the aperture to the screen, including cases where every
  corner is outside the viewport. It rejects distant or tiny apertures
  below 0.1% screen coverage. Native players also use asynchronous occlusion
  queries on the glass draws to skip hidden panes. Results can lag by a few
  frames. The WebGPU player uses geometric visibility and the same camera
  budget because wgpu 25 skips occlusion queries in the browser. A nearby
  pane behind a wall can still use part of that budget.
- Coplanar apertures share an off-axis view through their visible bounds.
  The near plane clips at the glass. Reuse preserves the projection paired
  with the cached pixels. The scheduler favors screen coverage, proximity,
  motion and elapsed time since the last update.
- The reflection pass uses the same scene, skinned vertices, transforms,
  visibility rules and batching as a named camera. It culls reflected meshes
  by distance, projected size and frustum. Two simplified index streams
  reference original vertices. Large static meshes are subdivided spatially.
  Material boundaries and dominant skin joints constrain vertex clustering.
- Ordinary geometry uses vertex paint, the base-colour texture and one
  directional term. An atlas or special paint can declare
  `// whatever:reflection-fragment` in the first eight lines and add a
  cheap `@fragment fn fs_reflection(v: VertexOutput) -> @location(0) vec4f`.
  It uses the original vertex entry point. Return opaque colour for covered
  pixels, and discard holes. Avoid light-list traversal and shadow lookups.
- Use `// whatever:reflection-skip` for effects or displaced geometry
  without meaningful mesh bounds. Depth-read-only decals are skipped by
  default. A `visibility: "camera"` mesh can supply a first-person body's
  reflection. A `visibility: "main"` mesh stays out of camera views.
- Screen meshes, other planar receivers, sprites, text, UI, camera effects,
  depth prepasses, MSAA and additional shadow or light-cluster passes are
  excluded. A named feed sees the original glass tint. Reflection targets
  clear to transparent black, so areas outside the selected scene reveal
  the normal transmitted view.

## Measuring cost

Read `Profiler.latest()?.frame?.reflections` to compare candidates with
visible panes, shared planes, updates, cache hits, budget deferrals,
triangles and draw counts. `sourceTriangles` counts original geometry
for selected meshes. `triangles` counts submitted triangles including
instances. `dropped` counts meshes affected by a draw or triangle limit.
`prepareMs` and `encodeMs` are CPU measurements. GPU query results are
optional, asynchronous and labelled with `gpuFrame`.

Set `WHATEVER_FRAME_TRACE` to a CSV path on desktop to record these rows.
Join by frame number. Idle screens without a nearby pane omit the first row.

```text
reflections,frame,candidates,occluded,visible,planes,cached,deferred,passes,pixels,draws,triangles,sourceTriangles,meshes,culledMeshes,lodMeshes,dropped,prepareMs,encodeMs
reflection_gpu,frame,milliseconds
```

The GPU interval brackets the reflection camera passes. Glass compositing
is in the normal scene draw. Compare complete frames from the same camera
path with quality off and on to include compositing and first-use costs.
