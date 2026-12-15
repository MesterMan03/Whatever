# Frame profiler

**F3** opens the inspector in a desktop player, including the native player used for Studio play mode. It releases mouse capture and routes inspector input away from the game. Press F3 or Escape to return. F1 retains its small debug readout and F2 opens the console.

| Control | Action |
| --- | --- |
| Shift + F3 | Toggle a compact graph while playing. From the graph, F3 opens the full inspector. |
| Pop out or Ctrl + Shift + F3 | Open a native profiler window and return input to the game. The shortcut also works directly from play. |
| Dock | Return to the in-game inspector. Closing the separate window or pressing Escape there also docks it. |
| Pause / Resume | Hold or resume the capture. The simulation continues. |
| Click or drag on the graph | Hold a particular rendered frame. Its tick and hardware results stay attached. |
| Prev / Next / Slowest | Inspect adjacent world frames or find the longest interval in view. |
| Frame budget | Change the reference line and missed-frame count. Does not change game pacing. |
| Clear | Start a new capture without resetting the game. |
| Export or Ctrl + F3 | Write a copy of the retained history. Export works during play or while paused. |
| Copy report path | Copy the path of the finished offline viewer. |

## Using another monitor

On desktop, click **Pop out**. When the OS allows window placement, the inspector starts on a different monitor if available. Drag or resize it as usual. Docking and opening it again keeps its most recent reachable position and size for this session. Graph history, the selected frame, filters and pause state stay together. The game retains its own display settings and renders once per world frame. To interact with the inspector during mouse-look, switch to its window with the OS task switcher. Return focus to the game to play.

The separate window only draws the profiler. It shares the game's GPU device and uses its own swapchain and acquisition worker. The live view refreshes at about 30 Hz, with extra updates for interaction. Frame capture still follows every rendered world frame. Inspector rendering is outside the game's GPU timestamp ranges and still competes for system resources. For repeatable measurements use a silent capture. If the GPU or window system cannot open the second surface, the inspector stays in the game. Browser and Xbox players do not open desktop windows.

## Read a hitch

1. Turn on the compact graph before the action. Play through the hitch and open F3. Select **Slowest** or drag over the frame graph.
2. Check the frame interval, CPU time, hardware GPU time and simulation tick separately. At 60 Hz each clock has 16.67 ms. Work on separate threads or the GPU can overlap. Adding these durations gives a misleading result.
3. **CPU stages** separates waiting for a surface, scene synchronization, interpolated poses, joint palettes, screen panels, lighting, skinning, batch preparation, encoding, driver submission and presentation. On copy-capable desktop surfaces the engine submits the scene before requesting a back buffer. This lets the GPU render while the surface worker waits, even with VSync off. `Wait for surface` is elapsed time until the main thread receives the texture. `Acquire` measures the worker call inside that interval. Avoid adding the two. The CPU total excludes this wait and includes driver calls that can still block.
4. **GPU passes** includes uploads where supported, compute skinning, shadow faces, named camera feeds, shared planar reflections, main geometry, post effects, reconstruction and native-size UI. Indented material, depth, sprite and text ranges are already inside the parent. Copy and real endpoint submissions are shown separately. Counters represent submitted geometry, including repeats across passes. Post and UI do not contribute mesh triangles.
5. **Scripts** shows the actual simulation tick, per-mod time, native operation counts, total and peak costs, named regions, and sampled memory. Native calls are inside mod time. JavaScriptCore reports heap use and capacity. Wasm reports linear memory. Neither is process RAM. Click **Heap snapshot** for a one-time reading. It can stall a tick and is labeled separately. The Scene tab samples process memory and, on DX12, the process's local video memory and budget every half second.
6. **Materials** ranks shader groups in the current range by mean GPU time in frames where they drew. Use **Scene** to inspect culling, draws, instancing, uploads, local lights, shadows, camera counts, window budget drops and LODs. **Statistics** shows mean, nearest-rank percentiles and the longest frame.

### Animated geometry

On desktop and WebGPU, large skinned meshes share an immutable bind pose. The CPU resolves joints once per hierarchy and stages their transforms. One compute pass writes ordinary vertex buffers for every view. Unchanged meshes reuse their last deformation. Off-screen meshes stay dirty until a view or shadow needs them. Small meshes, buffers above device limits and Xbox retain the CPU path. Set `WHATEVER_CPU_SKINNING=1` before startup to compare paths on desktop.

The **Scene** tab splits dynamic upload bytes into CPU vertex data and joint palettes. The sum excludes initial mesh creation, UI, materials and textures. Skin dispatches count deformed mesh instances. Skinned vertices include any rigid ranges in those streams. **GPU passes** separates the copy and compute costs when the adapter supports their timestamps.

The four graphs use milliseconds. The summary updates about five times a second. Frame rate is the inverse of the mean world-frame interval. With frame generation enabled, display presents include the extra endpoints. A presented frame is not an extra simulation step. The tick statistics count each simulation step once, including steps skipped between renders.

## Captures

The desktop export defaults to `Whatever/Profiles` under the platform's local application data directory. Each capture gets a separate folder. Open **index.html** directly in a modern browser. It works offline. Click to select, drag to zoom, or use the arrow keys to step. The HTML embeds its data and the two download links point to sibling files.

- `frames.csv` contains one row per world frame. Blank timing cells are unavailable samples.
- `capture.json` contains the retained simulation and render records, timed regions, draw counts and graphics queue submissions with original IDs.
- `trace.json` opens in Perfetto and other Trace Event readers. The GPU clock is aligned once to the first recorded submission for readability. Its absolute offset from the CPU is approximate. Hardware durations are measured independently.

All files stay local. Captures contain adapter and game names, mod names, operation kinds, custom labels, shader paths and measurements. Avoid private information in labels. Mod code cannot initiate an export.

| Environment variable | Purpose |
| --- | --- |
| `WHATEVER_PROFILE` | Start in `hud`, `full`, `window` or silent `capture` mode. |
| `WHATEVER_PROFILE_DIR` | Parent folder. Also starts a silent capture if no mode is set and exports the last history on normal shutdown. |
| `WHATEVER_PROFILE_FRAMES` | Bounded history size, default 1200 world frames, range 60–7200. |
| `WHATEVER_PROFILE_HZ` | Target for diagnostics, default 60. Independent of VSync and frame cap. |
| `WHATEVER_FRAME_TRACE` | Existing low-level CSV writer. The GPU row counts measured top-level work in the world submission. Named feeds and UI are included. |

The desktop player requests supported timestamp capabilities when creating its device. Until collection is enabled there are no profiling queries, readback buffers or per-script call tables. During recording an eight-buffer pool returns hardware samples asynchronously. A full pool drops timing for that submission. No forced GPU synchronization is used. Each submission can hold 256 ranges, reserving room for late full passes. Missing, invalid and partial GPU samples are excluded from frame percentiles. Several final frames can still be waiting for hardware when a capture ends. CPU timings and submission counts work without hardware timestamps. Material timings require timestamps inside a render pass. Use a silent capture for benchmarks because drawing the inspector itself costs time.

For named synchronous script regions see [the scripting reference](SCRIPTING.md#profiler).
