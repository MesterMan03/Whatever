# Lighting

Use [Scene](scenes.md) to add lights and [Camera](cameras.md) to configure volumetric effects.

## `BuiltInComponents.AmbientLight`

Live components and mutable drafts for `editComponent("core:ambient_light")`. Contributes a uniform fill light to the scene. Multiple ambient lights are **additive**.

| Field | Type | Default | Description |
|---|---|---|---|
| `color` | `[r, g, b]` | `[1, 1, 1]` | RGB colour, each channel in `[0.0, 1.0]` |
| `intensity` | `number` | `0.1` | Multiplier for the colour |

| Method | Returns | Description |
|---|---|---|
| `getColor()` | `[r, g, b]` | Copy of the colour tuple |
| `setColor(r, g, b)` | `this` | Change the colour |
| `getIntensity()` | `number` | Current intensity |
| `setIntensity(v)` | `this` | Change the intensity |

```ts
// Soft warm ambient fill
Scene.addAmbientLight([1, 0.9, 0.7], 0.15);
```

## `BuiltInComponents.DirectionalLight`

Live components and mutable drafts for `editComponent("core:directional_light")`. Simulates an infinitely distant light source (e.g. the sun). Up to **4** directional lights are active simultaneously; extras are silently ignored.

| Field | Type | Default | Description |
|---|---|---|---|
| `direction` | `[x, y, z]` | `[0, -1, 0]` | Normalised world-space direction towards the light source |
| `color` | `[r, g, b]` | `[1, 1, 1]` | RGB colour, each channel in `[0.0, 1.0]` |
| `intensity` | `number` | `1.0` | Multiplier for the colour |
| `shadows` | `boolean` | `false` | Reserve one orthographic [shadow map](../LIGHTING.md#live-shadows) centred on the light's transform. Enable `castShadows` on the meshes that cast shadows. |
| `shadowRadius` | `number` | `10` | Half-width of the shadow volume in world units. Include both casters and receivers in the volume. |

| Method | Returns | Description |
|---|---|---|
| `getDirection()` | `[x, y, z]` | Copy of the direction tuple |
| `setDirection(x, y, z)` | `this` | Change the direction |
| `getColor()` | `[r, g, b]` | Copy of the colour tuple |
| `setColor(r, g, b)` | `this` | Change the colour |
| `getIntensity()` | `number` | Current intensity |
| `setIntensity(v)` | `this` | Change the intensity |

```ts
// Sun above the scene with a 12-unit-wide shadow volume
const sun = Scene.addDirectionalLight([0, 1, 0.3], [1, 0.95, 0.8], 1.2);
const light = sun.getComponent(BuiltInComponents.DirectionalLight)!;
light.shadowRadius = 6;
light.shadows = true;
```

## `BuiltInComponents.LightVolume`

`Scene.addLightVolume(position, options?)` creates a transform and a
`core:light_volume`. A volume references a precomputed directional grid in
world space. Author one active volume per scene with an `asset` URI such as
`core://lighting/foyer.wlight`. The offline baker reads the saved or open
document without executing scripts. The world position centres an axis-aligned
box. Rotation and scale do not change the box.

| Field | Default | Meaning |
|---|---|---|
| `asset` | `""` | Mod-local output for baking and VFS input for rendering |
| `size` | `[16, 8, 16]` | Full extent in world units on each axis |
| `spacing` | `0.5` | Maximum distance between probes, with a limit of 1,048,576 probes |
| `indirect` | `0.35` | Diffuse reflectance for one bounce, between 0 and 1 |
| `gain` | `1` | Runtime multiplier applied to the baked contribution |

Use Studio's Lighting menu or run
`wmod project bake-lighting . core://foyer --quality final`. Rebuild after
changing static transforms, source settings or volume bounds. A realtime source
is evaluated each frame. A baked source contributes shadowed diffuse light and
a bounce to the file. A mixed source retains live direct light and bakes only
its bounce. A missing or invalid volume falls back to live lighting. If multiple
volumes are loaded at runtime, the first active nonempty asset by entity index
wins. Unload the previous level when switching volumes.

Shaders with `// whatever:clustered` can add
`weBakedIrradiance(worldPosition, unitWorldNormal) * baseColor` to their
linear output. The function returns zero outside the grid. `weHasBake()`
reports whether an asset is resident. The frame profiler reports `lighting.probes`
and `lighting.baked` alongside the live light counts. See [Lighting](../LIGHTING.md).

## `BuiltInComponents.PointLight`

Edit a live component or use a mutable draft with `editComponent("core:point_light")`.
Light spreads in all directions from the entity's world position. Clustered shaders
share a per-view budget of 1,024 visible point and spot lights. Older shaders
continue to see up to eight point lights through the original uniform.

| Field | Type | Default | Description |
|---|---|---|---|
| `color` | `[r, g, b]` | `[1, 1, 1]` | RGB colour, each channel in `[0.0, 1.0]` |
| `intensity` | `number` | `1.0` | Multiplier for the colour |
| `range` | `number` | `10` | Distance (world units) at which the light reaches zero |
| `mode` | `"realtime" \| "mixed" \| "baked"` | `"realtime"` | How the light contributes to a lighting build |
| `shadows` | `boolean` | `false` | Request six live shadow faces for a point light. Only applies to live direct lighting. |

| Method | Returns | Description |
|---|---|---|
| `getColor()` | `[r, g, b]` | Copy of the colour tuple |
| `setColor(r, g, b)` | `this` | Change the colour |
| `getIntensity()` | `number` | Current intensity |
| `setIntensity(v)` | `this` | Change the intensity |
| `getRange()` | `number` | Current range |
| `setRange(v)` | `this` | Change the range |

Requires a `core:transform` on the same entity to provide the position.

```ts
// Orange glow above the origin
Scene.addPointLight([0, 3, 0], [1, 0.5, 0.1], 2.0, 15);
```

## `BuiltInComponents.SpotLight`

`Scene.addSpotLight(position, options?)` creates a transform and a `core:spot_light`.
Set `shadows: true` in the options to request a single live shadow face.
The beam follows the entity's local negative Z axis, including rotations of its parents.
Supply `color`, `intensity`, `range` and `mode` as for point lights. Both angles are
measured in degrees from the centre of the beam. The inner cone has full strength
and falls off smoothly to the outer cone. Set `innerDegrees` (default 18) between
zero and `outerDegrees` (default 28, below 90). Scale does not affect range.

```ts
const beam = Scene.addSpotLight([0, 3, 0], { range: 24, innerDegrees: 12, outerDegrees: 22 });
beam.getComponent("core:spot_light")!.setColor(1, 0.8, 0.6);
```

## Volumetric lighting

```ts
const camera = Engine.getMainCamera()!.getComponent("core:camera")!;
camera.volumetrics = "balanced";
camera.mist = [{ min: [-12, -0.3, -20], max: [12, 2.4, 8],
  color: [0.07, 0.1, 0.17], density: 0.018 }];
Scene.addPointLight([1, 2.9, -5], { color: [1, 0.55, 0.2], range: 5, intensity: 6, scattering: 0.01 });
```

Set `scattering` on point or spot lights, including baked and mixed lights.
It scales the contribution of the light's actual intensity, range and cone.
Zero disables it. The screen camera integrates up to 56 metres against the
first visible depth. Up to eight visible mist boxes contribute independently
using linear tint, extinction per metre and drifting 3D noise. Assign the
whole array when changing the boxes. This effect does not affect gameplay
visibility or emit new shadow maps. Geometry stops the view ray but does
not cast volumetric shadows into the beam. Keep ranges inside the room.

| Quality | Pixels per axis relative to scene | Maximum lights | Maximum samples per segment |
| --- | ---: | ---: | ---: |
| Low | 1/4 | 12 | 8 |
| Balanced | 1/3 | 20 | 13 |
| High | 1/2 | 24 | 20 |

Use F3 → GPU to measure integration and the depth-aware composite. Both
run before camera grading and UI. Disabled, empty and out-of-view volumes
require no draw calls. Secondary cameras and glass passes skip these effects.
