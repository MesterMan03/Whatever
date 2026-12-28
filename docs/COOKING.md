# Runtime asset cooking in Whatever 0.19.1

Keep the source PNGs and models in the mod. Refer to them by their ordinary VFS paths.
The player resolves installed mods, replacements and patches first. It then builds a
plan from the resulting files. The opening scene loads through that plan. A recipe
can also request work on the loading screen with `preload = true`. Everything else
is prepared when first used.

There is no required project migration for cooking. Existing meshes and textures
gain a decoded cache automatically. Opt in to packing, mips and vertex optimization
where the shader and content support them. The cooker never writes into a mod.
Ordinary asset reads still return the authored bytes.

## Replace one asset

For a game with `mods/core/assets/paint/pine.png`, the developer edits that file.
A user mod puts a replacement in `changes/replace/core/paint/pine.png`. Use the
same rule for `changes/replace/core/models/chair.glb`. Keep the original paths,
coordinate conventions, material names and any required joint names.

1. [Create a game-specific workspace](MODDING.md#create-a-workspace) and declare the target mod as a dependency.
2. Run `wmod cook path/to/game --mod path/to/workspace --verify --explain`.
3. Launch `Whatever --project path/to/game --user-mod path/to/workspace`.
4. Build the workspace with `wmod mod build path/to/workspace --output repaint.wmod`.
   Install the package in the game's local mods directory and restart.

The same recipe sees a loose change, a compiled `.wmod` or an edit on top of a WPAK.
Removing the package restores the earlier sources and reuses matching cache entries.
A mod that needs to change material parameters can edit the `.wmat` as text.
Dependencies in the resulting document must be legal for its owning mod.

## Pick the right representation

| Content | Authoring choice | Example |
| --- | --- | --- |
| Ordinary images and models | Keep their paths. Decoding and CPU model import are cached. | [Physics Demo](../games/physics_demo/mods/core/assets/cook.toml) |
| One repeating texture or several named glTF slots | Put a 2D `.wmat` in a mesh renderer’s `texture` field. | [Coinwatch](../games/coinwatch/mods/core/assets/grass.wmat) |
| Many sprites with local UVs | Set `strategy = "atlas"` and mark the sprite shader. | [Riverkin](../games/riverkin/mods/core/assets/cook.toml), [Lane Duel](../games/lane_duel/mods/core/assets/cook.toml) |
| Tile maps, thumbnails or animation frames with fixed indices | Declare a `[grid]` with an ordered list of source images. | [Fixed grid](#fixed-grids) |
| Tiled surfaces, terrain, foliage or game-specific per-layer data | Use a layered `.wmat` and an array shader or `Graphics.Texture.loadAsset`. | [Array example](#layered-materials) |

## Rules for a mod

Put the optional `cook.toml` at the root configured by `[assets].root`, normally
`mods/core/assets/cook.toml`. Recipe version 1 is independent of `whatever.wproject`
schema 2. There is no separate `meta.toml`. Game settings live in `mods/core/mod.toml`.

```toml
version = 1
preload_scenes = ["scenes/main.wscene"]

[[textures]]
include = ["sprites/background.png"]

[[textures]]
include = ["sprites/**/*.png"]
strategy = "atlas"
padding = 2
page_size = 2048
preload = true
settings = { filter = "nearest" }

[[textures]]
include = ["tiles/*.png", "tiles/*.jpg"]
settings = { mipmaps = true, wrap = "repeat", filter = "anisotropic" }

[[meshes]]
include = ["models/stage.glb"]
scenes = ["Hall", "Balcony"]
preload = true
optimize = true

[[meshes]]
include = ["models/**/*.obj", "models/**/*.glb"]
optimize = true
```

Patterns match case-sensitive, mod-relative VFS names. `*` stays within a folder
and `**` can cross folders. The first matching rule wins. Put exceptions first.
Include the extension so a pattern selects one kind of input. Each atlas rule
forms its own group. Empty matches add no work.

- `preload_scenes` is an optional list of exact scene paths in the same mod.
  The loading screen parses these files and validates native
  asset bindings before a script calls `Scene.loadScene`. A later call can reuse
  the immutable document. Each call creates fresh entities in the current world
  and checks asset fields declared by script components. Put large scenes that
  open immediately here. Include their mesh or texture rules separately if
  you also want decoded render data ready. Studio keeps reading current files.
  The project may list up to 64 scenes. The game retains up to an estimated
  64 MiB of parsed scenes on desktop or 24 MiB on mobile, Web and UWP, loading the
  remainder on demand.
- Single images retain their source dimensions by default. PNG, JPEG and ICO
  are eligible. An asset can be used both by a material and directly. The
  settings on the material govern its own inputs.
- GLB, glTF and OBJ models are discovered automatically. Use an explicit mesh
  rule for script-only JSON geometry. A full cook also follows mesh references
  and selected scenes in scene and prefab documents. OBJ imports triangles.
  Pair the model with a texture or material for surface colour.
- `scenes` chooses named glTF scenes for preloading and offline cooking. Omit
  it for the default scene. The renderer still honours each entity's `scene`.
- `optimize = true` removes unused vertices and welds byte-identical attributes
  within each primitive in first-use order. Triangle order, material boundaries
  and joint bindings stay intact. Skinned models retain their vertex numbering.
  Physics and inspection still see original topology. Inline procedural geometry
  and per-instance poses stay outside the persistent cache.

## Model dependencies

Keep a GLB self-contained. A `.gltf` may also reference relative `.bin` buffers
and PNG or JPEG base-colour images. For example, `props/lamp.gltf` can use
`data.bin` and `../paint/Green%20glass.png`. Both files resolve through the same
mod's VFS after replacements. To repaint that lamp, replace
`changes/replace/core/paint/Green glass.png` in a mod targeting `core`.
Changing either dependency invalidates the imported model. Unrelated models
retain their cache entries.

External paths must stay inside the mod. Absolute paths, network URLs, cross-mod
URIs, fragment identifiers and queries are rejected. There can be up to 1,024
external inputs totalling 256 MiB. For shared materials in a direct dependency,
use a `.wmat` with named slots instead.

## Sprite pages

Add `// whatever:sprite-atlas` within the first eight lines of a sprite shader.
If the shader opts into instancing, keep its instancing directive on line one.
An instanced atlas uses location 7 for the UV rectangle and expects
`VertexInput.tex_coords`. The engine adjusts UVs before `mesh_vertex`. CPU
sprites get adjusted quad vertices. The fragment shader can keep sampling its
ordinary `texture_2d<f32>`. Camera and panel outputs retain the whole UV range.

Only opt in for sprites that sample local 0–1 UVs directly. A shader that wraps,
warps coordinates, uses texel offsets or looks up individual image dimensions
should use a standalone texture. Unmarked shaders continue to use individual images.
The packer sorts by height and width with stable URI order for ties, fills shelves,
extrudes edge pixels into gutters and adds pages as needed. Ordered draws retain
their ordering. Opaque shaders permit batching across compatible instances.

Use clamp and no mipmaps for an atlas. Padding defaults to 2 pixels (1–16 allowed).
Page size defaults to 4096 and must be a power of two from 16 to 8192. A padded
image must fit. Split a group if it exceeds 8,192 sprites, 256 pages or 192 MiB
of page data. Replacing a sprite rebuilds the affected group and reuses unchanged
decoded images.

## 2D materials

Save the following as `mods/core/assets/chair.wmat` and set the mesh renderer's
`texture` to `core://chair.wmat`. The optional `shader` field checks that the
entity uses the intended shader. Studio's **Material or texture** picker lists
both material files and ordinary images.

```toml
version = 1
shader = "core://shaders/wood.wgsl"
texture = "core://paint/pine.png"

[settings]
wrap = "repeat"
filter = "anisotropic"
mipmaps = true

[slots]
Seat = "core://paint/linen.png"
"Metal frame" = "core://paint/brass.png"
```

The slot keys are exact glTF material names. A matching slot takes precedence.
Other primitives use `texture`, or their imported base colour if it was omitted.
Ordinary 2D shaders need no new bindings. All referenced files must exist.
Nested materials are unsupported.

## Fixed grids

For a shader that already indexes a sheet, set its texture to a grid material.
The following file assembles a 256×200 image. The three inputs occupy the top
left, top right and bottom left cells. The remaining cell is transparent black.

```toml
version = 1
preload = true
settings = { filter = "nearest" }

[grid]
columns = 2
cell = [128, 100]
tiles = [
  "core://icons/boots.png",
  "core://icons/coat.png",
  "core://icons/scarf.png",
]
```

Cells are filled in row order, resizing each source to `cell`. Replace a file
without moving its entry to keep the indices stable. Mesh and sprite shaders
sample one ordinary 2D texture. Keep UVs inside each cell because a grid has
no gutters. Use clamp wrapping, no mips and no `settings.size`. A grid takes
1–8,192 tiles and columns. The sheet may be up to 8,192 pixels on each side and
192 MiB in total. A grid occupies its own material without slots or layers.

## Layered materials

Use a texture array for independently repeating surfaces. Every layer gets
its own mip chain. A new source for one layer leaves the others reusable.
The order of `[[layers]]` defines the indices seen by shaders and scripts.

```toml
version = 1
preload = true
layer_channel = 2
auxiliary = "core://lighting/room.png"

[settings]
size = [512, 512]
mipmaps = true
wrap = "repeat"
filter = "linear"

[[layers]]
name = "Pine"
texture = "core://paint/pine.png"
parameters = [0.4, 0.0, 0.0, 1.0]

[[layers]]
name = "Brass"
texture = "core://paint/brass.png"
parameters = [0.8, 1.0, 0.0, 1.0]
```

Arrays require a target size and 1–256 uniquely named layers. They cannot also
declare `texture` or `[slots]`. The level-zero limit is 256 MiB. Check the target
device's texture dimensions and layer count too. `auxiliary` is an optional,
separately sized sRGB image without mips. Its default is one white pixel.

A mesh can already carry layer IDs in its vertex attributes. Alternatively set
`layer_channel` to 0, 1, 2 or 3 for R, G, B or A. The renderer writes each named
glTF primitive's matching layer index divided by 255 into that channel. Unnamed
primitives keep in-range IDs. Out-of-range values in the reserved channel,
including default white for arrays shorter than 256 layers, select layer zero.
Missing named layers report a model binding error. Give every triangle a constant, in-range layer index. Compatible adjacent
primitives can share a draw. Changing the layer order changes the meaning of
numeric IDs. Append new entries when existing models encode them directly.

Add `// whatever:materials` in the first eight shader lines and omit your usual
group 1 declarations. The engine provides the following bindings.

| Binding | WGSL name | Type |
| --- | --- | --- |
| 0 | `weSurfaces` | `texture_2d_array<f32>` |
| 1 | `weSurfaceSampler` | `sampler` |
| 2 | `weAuxiliary` | `texture_2d<f32>` |
| 3 | `weMaterials` | uniform `array<vec4f, 256>` |

For example, pass `weLayer(v.color.b)` through a flat `u32` vertex output.
A fragment can sample the layer and read its four parameters.

```wgsl
let albedo = textureSample(weSurfaces, weSurfaceSampler, input.uv, i32(input.layer));
let roughness = weMaterials[input.layer].x;
```

The basic reflection pass samples layer zero. Provide a custom reflection
fragment when it needs the full material. A live camera feed or a panel printed
on a model needs a 2D shader. When switching shaders dynamically, clear the mesh
renderer’s `texture` or set a matching 2D material in the same update.

## Texture settings

| Setting | Default | Effect |
| --- | --- | --- |
| `size` | Source size | Resize each image to `[width, height]`. Each dimension is 1–8192 with a 32-megapixel cap. |
| `color` | `"srgb"` | `"linear"` keeps four independent data channels for normal and packed maps. |
| `filter` | `"legacy"` | Legacy uses nearest magnification and linear minification. Choose `"nearest"`, `"linear"` or `"anisotropic"` (4×, requires mips). Resizing uses nearest or Lanczos in linear light with opacity weighting for sRGB. |
| `wrap` | `"clamp"` | Also accepts `"repeat"` or `"mirror"`. |
| `mipmaps` | `false` | Build down to 1×1. sRGB mips normally average linear-light values weighted by opacity. |
| `independent_alpha` | `false` | Keep a packed alpha value such as roughness from weighting RGB. |
| `mip_filter` | `"standard"` | `"rms"` uses root mean square on sRGB bytes for content authored against that convention. |
| `alpha_coverage` | Omitted | Integer opacity threshold 1–255 for cutout mips. Requires mipmaps and opacity alpha. |

## Custom Graphics uploads

A retained texture can load an array or grid directly. For a grid, request the
full sheet dimensions with one layer and one mip. Every source image and the
material must belong to the calling mod. The shader, sampler and bindings remain
under the script's control. For the two-layer example above, a 512×512
texture has ten levels including the base.

```ts
const wood = Graphics.createTexture({
  width: 512, height: 512, layers: 2, mipLevels: 10, format: "rgba8unorm-srgb",
})
wood.loadAsset("core://surfaces.wmat")
```

Use `rgba8unorm` for linear data. A smaller texture may request a suffix of the
mip chain by supplying its matching dimensions and remaining level count.
The ordinary Graphics resource limits still apply. The uploaded layout is RGBA8,
all layers in order for each mip, largest mip first. `loadAsset` still accepts
same-owner raw `.bin` files. Buffers only accept raw files.

## Verification and distribution

Run the commands from a game folder with the matching `wmod` on PATH.

```sh
wmod project check .
wmod cook . --verify --explain
wmod cook . --preload-only
wmod cook . --output ../fresh-cache
wmod cook . --material core://surfaces.wmat --output ../surfaces.bin
wmod pak pack . --pre-cook --output ../packed-game
wmod package . --pre-cook --output ../desktop-game
```

- `project check` validates references and material contracts. `cook` exercises
  every discovered model and image recipe by default, including optional content.
  It also checks named layer bindings in authored scenes and prefabs. Dynamic
  script bindings are checked when the renderer receives them.
  `--preload-only` limits it to startup jobs. `--verify` reads back new objects.
  `--explain` prints per-product results and a short content key. The summary
  reports hits, cooks, invalid entries, transient work, bytes written and evictions.
- `--output` needs a fresh directory, or a new file for `--material`. Use the raw
  material form for offline analysis and platform staging. It accepts a layered
  material or grid. Both modes also support `--mod`.
- Enable **Include cooked assets** in Studio or set `pre_cook = true` in
  `[build]` for a reusable native export cache. Export writes portable
  `packs/cooked/*.wcook` beside WPAKs and keeps the source entries. This can
  increase package size substantially. Leave it off to cook locally on first use.
- The player looks in the game profile's `cache/assets` directory, then in the
  shipped cache. On Windows the profile is under
  `%LOCALAPPDATA%\<company>\<game-id>`. The cache is separate from saves and
  private mod files. Keys include the importer revision, relevant settings and
  content digests from the resolved VFS. Loose and packed copies of the same
  bytes share keys. A packed hit can use the archive chunk digests without
  decompressing the source.
- Reads check the key, size, checksum and type-specific structure. Invalid
  products are discarded and rebuilt. Writes use temporary files and rename.
  A read-only profile can continue in memory. Native clients trim old products
  to a 2 GiB budget on a later load. `wmod cook . --clean` evicts local products
  before rebuilding. Shipped objects and source files stay intact.
- Loading workers hand off up to 128 MiB of ready data for first use (32 MiB
  on mobile, Web and UWP). Larger jobs are serialized. Encrypted projects and
  Web still honor preloads in memory without a persistent cache. Web imports
  run serially and yield to the loading screen between jobs. Headless servers skip the
  presentation plan. Gameplay that requests mesh geometry still has the source.

## Troubleshooting

If a material looks wrong, run `wmod cook . --explain --verify` with the same
workspace as the player. Check the shader marker, the model's material names and
the recipe's colour space. If a standalone image looks right but its atlas version
doesn't, check for custom UV math. If a model changes shape, compare its selected
scene, skeleton and original pivot. Cooking does not generate UVs, rig a model,
bake world lighting or infer a game's material semantics.
