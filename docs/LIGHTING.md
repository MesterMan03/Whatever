# Lighting

Each view selects local lights from the active entity hierarchy. A point light
radiates in all directions. A spot light follows its transform's local −Z
axis. Rotating a parent also rotates the beam. The inner and outer angles
are half angles measured from the axis, in degrees. Use a short range where
possible. This keeps a lamp local and reduces how many surfaces have to
consider it.

## Choose a mode

| Point or spot mode | During rendering | During a bake | Good fit |
| --- | --- | --- | --- |
| `realtime` (default) | Direct diffuse and material-specific highlights | Skipped | Handheld or moving light |
| `mixed` | Direct light plus stored bounce | One diffuse bounce | Fixed fixture with live direct highlights |
| `baked` | Stored diffuse | Direct visibility and one diffuse bounce | Permanent pools of light |

The volume captures the authored scene, independent of scripts. A fixed
lamp can cast a shadow in a bake. A moving actor can receive that lighting
but cannot change it. Changes to a mixed lamp's intensity or position affect
its direct light immediately. Rebake to update the indirect contribution.
Lights with live direct illumination can also request dynamic shadows.
Ambient and directional sources keep their existing live uniform.

## Live shadows

On an opaque mesh renderer enable **Cast live shadows** (`castShadows`).
On a directional light, point light or spot light enable **Live shadows** (`shadows`).
Both options default to false. The light must contribute live direct
illumination. The receiving surface needs a clustered shader that applies
`weShadow` for local lights and `weSunShadow(sun.pad, worldPosition, worldNormal)` for directional lights. Use the scalar immediately after the direction vector as the shadow handle. The built-in clustered materials do this. A receiver can be
excluded from the caster pass, for example a floor under a chair.

```ts
const beam = Scene.addSpotLight([0, 3, 0], {
  intensity: 3, range: 18, innerDegrees: 15, outerDegrees: 30, shadows: true,
});
const door = Scene.spawnMesh("core://door.glb", "core://lit.wgsl", [0, 0, -4],
  { castShadows: true });
```

The renderer reserves eight 1024 × 1024 depth faces per view on first use
(32 MiB). Each cone uses one face. A point light requires six together.
A directional light uses one orthographic face centered on its transform.
Set `shadowRadius` in world units to the half extent of the volume that
contains both casters and receivers. A smaller radius resolves finer detail.
Directional lights reserve their faces first. Visible local lights compete
in the same ranked order as direct lighting.
If there is insufficient space for a light, it stays lit and unshadowed.
A smaller request can still use the remaining faces. This budget is
independent of the 1,024-light limit. Reuse fixed lamps and select a few
beams where moving shadows communicate something important.

Each face tests against the light's frustum, including objects behind the
viewer. If the light projection and visible caster poses are unchanged,
the previous depth is reused. Both CPU-transformed and instanced opaque
geometry work. The depth pass draws both sides of the base triangles.
Leave transparent cards, cutouts, custom vertex deformation and thin
contact decals out of the caster mesh. A simpler opaque proxy can stand
in for complex geometry. Only the live direct term changes when an object
moves. If a door can open, leave it out of the baked occluders.

Inspect `Profiler.latest()?.frame?.lighting`. The `shadowFaces` value counts
resident projections selected this frame. `shadowDraws` counts geometry
draws actually needed to refresh them. `shadowOverflow` counts visible
requests that did not fit. Set `WHATEVER_DISABLE_LIVE_SHADOWS=1` for a
comparison run without live shadow maps.

## Studio workflow

1. Open a source scene, place point or spot lights, and choose **Baked** or
   **Mixed** on the fixtures you want to include.
2. On permanent mesh renderers, check **Cast baked shadows**. Walls, floors
   and ceilings are good candidates. The baker uses triangles from the
   renderer with their world transforms. It treats both sides as opaque.
   Leave transparent panes, moving doors, characters and staging props out.
3. Choose **Lighting → Fit volume to lights**. This creates a world-aligned
   box covering the selected lighting modes. Select the volume and adjust
   its centre, size and spacing. Rotation and scale do not resize the box.
   The viewport draws its boundary and up to 480 sample positions.
4. Choose **Bake preview**. Studio takes a snapshot of the open document
   including unsaved edits. You can cancel the job while it runs. The
   previous asset stays in place until the replacement finishes. A scene
   edited during the bake needs another pass for those changes.
5. Check receivers near floors, thin walls and the edges of the box. Adjust
   spacing or shift the lattice if samples sit inside walls. **Gain** adjusts
   the whole result live. **Indirect** adjusts the uniform diffuse reflectance
   for the next bake. A value of zero skips bounce rays.
6. Choose **Bake final** and save the scene. When a volume has no asset,
   Studio assigns the owning mod's `lighting/<scene>.wlight` path to the
   unchanged scene after success. Keep the scene and generated asset together
   when packaging the mod. Use a distinct output per scene.

## Command line

The same baker runs without a GPU, a window or game scripts. Add one enabled
volume with an explicit output in the editable scene's own mod. The centre
comes from the entity's world position. In this example the volume spans
a room measuring 16 × 8 × 16 world units.

```json
{
  "name": "Foyer lighting",
  "components": {
    "core:transform": {
      "position": [0.1, 3.9, 0.1],
      "rotation": [0, 0, 0, 1],
      "scale": [1, 1, 1]
    },
    "core:light_volume": {
      "asset": "core://lighting/foyer.wlight",
      "size": [16, 8, 16],
      "spacing": 0.5,
      "indirect": 0.35,
      "gain": 1
    }
  }
}
```

```sh
wmod project bake-lighting . core://foyer --quality preview
wmod project bake-lighting . core://scenes/foyer.wscene --quality final
wmod project check .
```

The default quality is final. Preview uses 12 deterministic directions per
probe and final uses 64 for the single diffuse bounce. Direct shadows and
six axial reach samples use the same grid at both settings. Output goes
under the mod's assets root. A first bake can create its own missing asset.
Other scene references still have to resolve. The writer rejects a foreign
mod, a packed project or an unrelated file at the destination.

### Size and limitations

For each axis the number of probes is `ceil(size / spacing) + 1`. Multiply
the three counts together. The limit is 1,048,576 probes and the file uses
88 bytes plus 24 bytes per probe. Halving spacing in three dimensions costs
roughly eight times as much space and work. A finer grid helps with thin
walls. Increasing quality primarily improves bounce. Mesh import and ray
tracing use a triangle hierarchy with a four million triangle limit.

One active volume is supported. Baking rejects ambiguity. At runtime the
lowest active entity index with a nonempty asset wins. A valid volume
suppresses live direct light from baked lamps throughout the view. Receivers
outside its box receive zero baked light, so cover all the areas those
lamps should affect. A failed runtime load promotes the baked lamps to live
direct lighting. Normal scene validation can catch a missing reference
before a scene is opened. Rebuild stale data after changing fixtures,
casters, volume position, spacing, size or indirect reflectance.

The little-endian `.wlight` file starts with the eight bytes `WLIGHT 00 01`
and a SHA-256 digest of the remaining payload. The payload begins with
three 16-byte vectors for minimum plus gain, inverse cell size, and grid
dimensions plus the enabled flag. Each sample has six packed words in
+X, −X, +Y, −Y, +Z, −Z order. RGB stores square-root encoded irradiance
in [0, 16]. The fourth byte records free space to the nearest surface along
that axis, expressed as a fraction of a cell. Interpolation reduces the
weight of probes across a wall. It is an approximation near corners and
thin or diagonal features.

## Custom materials

The starter lit, toon, grayscale and rim shaders opt in to clustered
lighting. A custom shader can put `// whatever:clustered` within its first
eight lines. Keep the existing instancing marker first if present.
The engine supplies the following helpers and reserves group 2 bindings
1–6. Binding 0 retains the 416-byte ambient, directional and eight-point
compatibility uniform. Count direct light once per source. Skip the old
point-light loop when using the iterator. Pass the unmodified fragment
`@builtin(position)` to `weNearby`. The grid reconstructs reciprocal clip W
from viewport coordinates and depth so native backends agree on distant lights.

```wgsl
// whatever:clustered
fn diffuseLights(fragment: vec4f, p: vec3f, n: vec3f) -> vec3f {
    var sum = weBakedIrradiance(p, n);
    var it = weNearby(fragment);
    loop {
        let id = weNext(&it);
        if (id == WE_END) { break; }
        let lamp = weLights[id];
        let delta = lamp.position - p;
        let d2 = dot(delta, delta);
        if (d2 >= lamp.range * lamp.range) { continue; }
        let L = delta * inverseSqrt(max(d2, 1.e-8));
        let f = saturate(1. - sqrt(d2) / lamp.range);
        sum += lamp.color * lamp.intensity * f * f * weCone(lamp, L)
            * max(dot(n, L), 0.) * weShadow(lamp, p, n);
    }
    return sum;
}
```

Pass the fragment stage's `@builtin(position)`, world position and a unit
world normal. Multiply the result by the diffuse surface colour. Add the
material's ambient, directional and specular terms separately. `weHasBake()`
reports whether a field is loaded. A custom shader that ignores
`weBakedIrradiance` will miss the contributions assigned to the bake.

For the Studio **Light density** view, branch in the fragment function
after any implicit texture derivatives. Return `vec4f(weLightHeatmap(fragment), 1.)`
when `weDebugLights()` is true. Warmer pixels indicate more candidates.

### Performance counters

The renderer intersects a 32 × 18 tile mask with one of 64 logarithmic
depth masks per fragment. A light outside the camera frustum can still be
included if its range reaches into the view. Bounds are conservative. The
fragment shader checks actual distance and cone. The per-view budget is
1,024 visible local sources. When oversubscribed, projected influence and
brightness determine priority with stable entity ordering for ties.

`Profiler.latest()?.frame?.lighting` exposes the live source count (`active`),
admitted count (`visible`), excess (`overflow`), busiest screen tile before
depth rejection (`maxTileLights`), CPU selection cost (`prepareMs`), per-frame
light data (`uploadBytes`), suppressed baked sources (`baked`) and resident
sample count (`probes`). A large number of overlapping wide sources is
expensive even with no overflow. Reduce their ranges or bake static light.

## Camera effects

Set the camera's `postShader` in the SDK or `post_shader` in a scene to a
WGSL asset. The engine provides the fullscreen triangle, input texture,
sampler and viewport. Supply a function with this signature.

```wgsl
fn camera_main(uv: vec2f, color: vec3f) -> vec3f {
    let lightness = dot(color, vec3f(.2126, .7152, .0722));
    return mix(color, vec3f(lightness), .35);
}
```

The origin is at the top left. `wePixel()` returns one pixel in viewport UV
units. `weSample(uv)` samples the resolved colour, clamped to the viewport.
On an sRGB surface the sampled values are linear. This pass runs after
MSAA resolve and before the interface. Return RGB. Omit entry points and
additional bindings. Clear the shader path to avoid the intermediate colour
target and fullscreen draw. A failed shader validation logs the failure and
leaves the scene ungraded.
