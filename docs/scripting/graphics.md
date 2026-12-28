# `Graphics`

A client mod can keep data on the GPU and register work to run each frame. Create the resources once. Change bytes with `write`, replace draw lists with `setDraws`, or refresh a cached result with `invalidate`. The renderer owns the device, queues and command submission. No script callback runs per draw.

`Graphics.available()` checks client mode. Servers return false and reject resource operations. A main pass needs an active [camera](engine.md#enginesetmaincameraentityorid). Graphics resources belong to the calling mod and world. They are transient and stay out of scene files and replication.

## Ordered dispatch and readback

Use disabled compute passes for explicit work. A call to `Graphics.submitCompute(steps, buffer, byteOffset = 0, byteLength = buffer.size - byteOffset)` schedules one transaction on the next rendered world snapshot. Each step is `{ pass, groups: [x, y, z] }`. It is legal to reuse a pass in multiple steps and change its dimensions each time. The engine executes up to 64 steps in array order with a real compute pass boundary between steps, copies the requested range, then runs the regular retained passes. An empty array just reads a buffer. The usual binding, per-dispatch and resource limits apply. Keep inputs stable until completion because snapshots can be skipped.

Poll `Graphics.pollCompute()` on later ticks. Pending returns `undefined`. Completion transfers a private Uint8Array and releases the reservation. An invalid request, absent request or failed mapping throws. Allow one outstanding request per mod. Offsets and nonzero lengths must be four-byte aligned. Staging counts against the owner allocation limit, up to 64 KiB in sandboxed scripts and 8 MiB in trusted native scripts. Disabled passes and the result buffer must remain alive through completion. Polling never waits for GPU execution. A paused or headless renderer cannot service requests.

With native profiling enabled, `pass.timing()` returns the latest completed `{ frame, ms }` for that pass, or null until a timestamp is available. If dispatched repeatedly in one frame it returns the last occurrence.

## Example with compute, instancing and cached depth

Put this shader in the core mod at `assets/shaders/tiles.wgsl`. It generates two instance records on the GPU. Each record places a square in clip space. The last stage shows the nearer square in a lighter shade where the two overlap.

```wgsl
@group(0) @binding(0) var<storage, read_write> tiles: array<vec4f, 2>;
@compute @workgroup_size(2)
fn cs_main(@builtin(local_invocation_index) i: u32) {
    let t = f32(i);
    tiles[i] = vec4f(t * 0.4 - 0.2, t * 0.3 - 0.15, 0.6 - 0.4 * t, 0.35);
}

fn corner(i: u32) -> vec2f {
    return vec2f(f32(i & 1u), f32(i >> 1u)) * 2.0 - 1.0;
}

@vertex fn vs_main(@builtin(vertex_index) i: u32, @location(0) tile: vec4f)
    -> @builtin(position) vec4f {
    return vec4f(tile.xy + tile.w * corner(i), tile.z, 1.0);
}

struct Quad {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}
@vertex fn present(@builtin(vertex_index) i: u32) -> Quad {
    let p = corner(i);
    return Quad(vec4f(p, 0.0, 1.0), p * vec2f(0.5, -0.5) + 0.5);
}
@group(1) @binding(0) var depth: texture_depth_2d;
@fragment fn show(q: Quad) -> @location(0) vec4f {
    let pixel = vec2i(q.uv * vec2f(textureDimensions(depth)));
    let z = textureLoad(depth, pixel, 0);
    if (z >= 1.0) { discard; }
    return vec4f(vec3f(0.3, 0.75, 1.0) * (1.0 - z), 1.0);
}
```

Register the three passes from the client entry. This example uses a fixed resolution for the cache. Resizing the window only changes the final quad.

```ts
import { Graphics } from "@whatever-engine/api";

if (Graphics.available()) {
  const shader = "core://shaders/tiles.wgsl";
  const tiles = Graphics.createBuffer({ size: 32 });
  const kernel = Graphics.createComputePipeline({ shader, bindings: ["writeStorage"] });
  const generate = Graphics.createComputePass({
    pipeline: kernel, bindings: [tiles], groups: [1, 1, 1], update: "manual",
  });
  const depth = Graphics.createRenderTarget({ width: 512, height: 512, format: "depth32float" });
  const squares = Graphics.createPipeline({
    shader, topology: "triangle-strip",
    buffers: [{
      stride: 16, stepMode: "instance",
      attributes: [{ location: 0, offset: 0, format: "float32x4" }],
    }],
  });
  const cache = Graphics.createRenderPass({
    depth, update: "manual",
    draws: [{ pipeline: squares, buffers: [tiles], vertexCount: 4, instanceCount: 2 }],
  });
  const display = Graphics.createPipeline({
    shader, vertex: "present", fragment: "show", bindings: ["depth"],
    topology: "triangle-strip", depthWrite: false, depthCompare: "always",
  });
  const main = Graphics.createRenderPass({
    draws: [{ pipeline: display, bindings: [depth], vertexCount: 4 }],
  });

  // When the inputs change, call generate.invalidate() and cache.invalidate().
  // To hide the overlay, call main.setEnabled(false).
}
```

## Data and lifetime

On native desktop, `Graphics.exportPng(target, "images/preview.png")` queues one
RGBA8 target for export into the calling mod's private storage. The next rendered
frame saves the resolved bytes as encoded RGB. This explicit readback stalls that
frame. Keep the target alive until `Graphics.pngStatus()` returns `"saved"`.
Status starts at `"idle"`, stays `"pending"` during export and throws on failure.

| Constructor | Behavior |
|---|---|
| `createBuffer({ size, data? })` | `size` and `write(data, byteOffset = 0)` use bytes. Sizes, offsets and writes must be positive multiples of four, except offsets can be zero. The same buffer can supply vertices, instances, indices, uniforms and storage. |
| `createTexture({ width, height, format?, mipLevels?, layers?, data? })` | `write(data)` or `loadAsset("core://surface.bin")` replaces the complete image from memory, a raw `.bin` file or a layered or grid `.wmat` owned by the mod. Supply tightly packed rows, all layers in order per mip, largest mip first. Both counts default to 1. Only a single level and layer supports `writeRegion({ x, y, width, height }, data)` in pixels from the top left. Arrays (2–256 layers) require a `textureArray` binding and WGSL `texture_2d_array<f32>`. Each image may use up to 192 MiB within the mod budget. |
| `createSurface({ name, texture, sampler })` | Publish a color texture or color render target for [meshes and sprites](cameras.md#live-camera-textures). Use a unique name prefixed by your mod ID, such as `core:monitor`. Set `cameraFeed` to `surface.name`. A live camera with the same name takes priority. Destroy the surface to detach it. |
| `createSampler({ filter?, address?, anisotropy? }?)` | Choose nearest (default) or linear filtering including mip levels, and clamp (default), repeat or mirror addressing. Anisotropy is an integer from 1 (default) to 16. Values above 1 require linear filtering. |
| `createRenderTarget({ width, height, format?, history? })` | A single-sample color or depth attachment. A depth target uses `depth32float`. Set `history` to `true` to let earlier passes sample its previous contents. |

Color formats are `r8unorm`, `rg8unorm`, `rgba8unorm` (default), `rgba8unorm-srgb` and `rgba16float`, at 1, 2, 4, 4 and 8 bytes per pixel respectively. Use linear unorm and integer `textureLoad` coordinates for exact lookup tables. Use sRGB for automatic decoding of encoded colors. Uploads accept an ArrayBuffer or view and copy only its selected byte range. The engine can combine partial edits into a full upload when the accumulated edits fill the resource or reach 256 writes.

Every handle has `kind`, `destroyed` and an idempotent `destroy()`. Destroy passes and surfaces before their inputs and attachments. A resource referenced by a disabled pass is still in use. Replacing a resource requires updating the dependent draws. To resize a target, recreate its writer and reconnect its readers in producer order.

## Pipelines, bindings and draws

Use `texture.loadAsset("core://terrain.wmat")` for [editable texture arrays](../COOKING.md#custom-graphics-uploads). A [grid](../COOKING.md#fixed-grids) loads as one layer and one mip at the full sheet dimensions. The material and its input images must belong to the calling mod. Match the declared size, layer count, mip count and RGBA8 colour space. You can also request a smaller complete chain starting at a lower mip. The normal resource budget applies.

Call `buffer.loadAsset("core://meshes/vertices.bin")` to load a complete raw binary buffer directly from the calling mod VFS without passing the bytes through JavaScript. Use a .bin file with exactly the allocated byte count. The same buffer ownership and upload rules apply.

Large buffer streams can retain 64 KiB pages between snapshots. Rewriting the same
area then uploads only touched pages. A full replacement drops all page overrides.

Use `createPipeline({ shader, ...options })` with a UTF-8 WGSL asset from the caller or a declared direct dependency. Vertex and fragment entry names default to `vs_main` and `fs_main`. A depth-only draw skips the fragment stage. For render pipelines, group 0 binding 0 supplies the [camera uniform](../SHADER.md#bind-groups). Supply a separate light or projection matrix in group 1 when drawing from a different viewpoint. Main-pass vertex and fragment shaders can read the standard [lighting uniform](../SHADER.md#bind-groups) at group 2 binding 0. Offscreen passes must supply their own light data in group 1. For compute, use `createComputePipeline({ shader, entry?, bindings })` with entry `cs_main` by default and user bindings in group 0.

Each pipeline's `bindings` array assigns slots in order starting at zero. Pass actual handles in that same order. `uniform` and `storage` accept buffers, `texture` accepts a color texture or target, `depth` accepts a depth target and `sampler` accepts a sampler. Compute also accepts `writeStorage` for read-write buffers. A writable buffer can occur only once in a dispatch. CPU writes to compute output must replace the entire buffer, including the first replacement after destroying its last writer.

To sample [scene lights and live shadows](../LIGHTING.md#live-shadows) in a main-pass fragment shader, put `// whatever:clustered` on its own line within the first eight lines of the WGSL file. The engine supplies the clustered lighting helpers and reserves group 2 bindings 1–6 for them.

### Sharing WGSL between graphics pipelines

In a render or compute shader loaded by `Graphics`, put each include on its own line. Keep any engine opt-ins before the first include.

```wgsl
// whatever:include "common/frame.wgsl"
// whatever:include "lighting.wgsl"
```

The player reads these assets directly from the virtual file system in source and packaged games. Paths are relative to the file containing the directive. Use ASCII letters, digits, underscores, dots, hyphens and forward slashes. Files must end in `.wgsl` and stay in the same mod and folder or a subfolder. Absolute paths, other mod IDs and parent paths are rejected. Each file contributes its contents once per pipeline, in depth-first order. Cycles are errors. The combined source budget is 256 KiB, with up to 64 distinct files and 16 levels including the root. Shader diagnostics report the original file and line when a source location is available. These directives apply to `Graphics.createPipeline` and `Graphics.createComputePipeline`.

| Render option | Values, default first |
|---|---|
| `topology` | `triangle-list`, `triangle-strip`, `line-list`, `line-strip`, `point-list` |
| `cull` | `none`, `front`, `back` |
| `blend` | `opaque`, `alpha`, `add` |
| `depthWrite`, `depthCompare` | Writes default to true. Compare with `less`, `less-equal`, `greater` or `always`. Both require a depth attachment to take effect. |
| `buffers` | Ordered layouts with byte `stride`, optional `stepMode` (`vertex` or `instance`) and `attributes` with a shader `location`, byte `offset` and `format`. Use `float32` or `uint32` with optional `x2`, `x3`, `x4` suffix, or `unorm8x4`. |

A draw supplies `pipeline`, optional `bindings` and `buffers`, and either `vertexCount` with optional `firstVertex`, or `indices: { buffer, count, first?, baseVertex?, format? }`. Index format defaults to `uint32` and also supports `uint16`. Index ranges count elements. Pad odd-length 16-bit uploads to four bytes. `instanceCount` defaults to one. All starts and the base vertex default to zero. A procedural shader can use just the vertex and instance IDs.

## Scheduling and limits

`Graphics.capturePng("photos/take.png")` queues a complete player frame, including game UI, to private mod storage. It shares the pending job and `Graphics.pngStatus()` with `exportPng`. Hide controls before requesting a clean photo. Frame capture requires a trusted native script VM, a standalone player and a copyable RGBA8 or BGRA8 presentation surface. The explicit readback stalls rendering and is intended for individual stills.

For an antialiased cache, pass `samples: 4` and a color target to `createRenderPass`.
The renderer resolves into that single-sample color image and discards private
multisampled depth after the pass. Omit `depth`. Both temporary attachments count
toward the allocation limit. Use a single-sample pass for a reusable depth map.

- `createComputePass({ pipeline, bindings, groups: [x, y, z] })` dispatches workgroups. `createRenderPass({ draws, color?, depth?, clearColor?, clearDepth? })` clears the supplied attachments to transparent black and depth 1 by default. Combined attachments must match in size. Each target has at most one writer. Avoid sampling an attachment in its own pass.
- Each mod's compute and offscreen passes run in creation order before scene rendering. Create writers before readers. Omitting both attachments adds draws to the scene after meshes and before world text. They share its depth, viewport, clears and multisampling.
- A render target with `history: true` also permits readers before its writer. Such a reader sees the last completed contents. Use a validity flag on the first frame and after recreating a target. Readers after the writer see the new contents. There is still only one writer, and a pass can never sample its own attachment. For temporal filtering, write the filtered image into a separate target and copy it to the history target in a later pass.
- Scene passes accept `visibility`. The default `"main"` draws only on screen. Use `"camera"` for named camera feeds only or `"both"` for both views. This includes [mirror targets](cameras.md#live-camera-textures). Each feed uses its own group 0 camera, scene lights and single-sample depth, even with 4× screen MSAA. Compute and offscreen work is shared. Budget draws for every visible feed and use world-space inputs for view-dependent effects. Budgeted planar glass skips these passes. Supplying visibility with a color or depth attachment is an error.
- Both pass types accept `enabled` (default true) and `update` (default `"always"`). `"manual"` runs a compute or offscreen pass once and again on `invalidate()`. Multiple invalidations before a frame coalesce. Changing input data leaves a manual cache intact. `setEnabled(boolean)` pauses or resumes a pass. Render passes accept `setDraws(draws)`, which replaces the draw list and refreshes the cache.
- Each mod shares a logical allocation budget across buffers, images and shader sources. Wasm mods can use up to 512 resources. Both runtimes allow up to 64 passes. The limit is 128 MiB for Wasm and 768 MiB for trusted JavaScriptCore. Use `Graphics.memoryUsage()` to inspect `bytes`, `limit` and `resources` for the calling mod. These counters track allocations made through the graphics API and exclude driver overhead. Buffer and upload size are each capped at 32 MiB. Larger textures can be written in regions. Each image dimension is 1–4096. Shader source is limited to 256 KiB. Device and VM budgets still apply.
- A pipeline accepts 16 bindings, up to 8 storage and 11 uniform buffers. Uniform buffers are limited to 64 KiB. Use up to 8 vertex streams and 16 distinct locations (0–15). Align attribute offsets and strides to four bytes. Maximum stride is 2048 bytes.
- A Wasm render pass accepts up to 256 draws and 33,554,432 vertices or indices including instances, with 16,777,216 per draw. Trusted JavaScriptCore skips these draw count and vertex quotas. Both runtimes validate bindings, attachments and buffer ranges. Compute allows up to 16,777,216 invocations, 65,535 groups per axis and 256 threads per group (maximum Z of 64).
- The GPU profiler labels draws and compute passes with the mod name and pass ID. Cached passes appear only on frames that execute them. Triangle counts for indexed strips assume no restart markers.
- Script calls validate ownership, ranges, WGSL and declared bindings synchronously. Final pipeline creation happens on the render thread. Check the client log for native device validation failures.
