# `Profiler`

The embedded SDK receives native performance samples; there is no separate host protocol.

- `Profiler.now(): number` — monotonic milliseconds from the native engine clock.
- `Profiler.recording` reports whether the host is collecting detailed measurements.
- `Profiler.measure<T>(name: string, work: () => T): T` records a named, synchronous
  region for the current mod. It returns the callback result and propagates errors.
  Async work ends at the return of its promise. Use stable labels and avoid private data.
  The player records up to 128 labels per delivery, 12 levels deep and 96 characters
  per label. When idle the callback runs directly without a host call.
- `Profiler.latest(): DeepReadonly<TickTimings> | null` — previous completed native tick.
- `Profiler.latest()?.frame?.lighting` reports `active` local lights, `visible` candidates in the camera budget, `overflow` beyond that budget, `maxTileLights` before depth rejection, `uploadBytes` for the light buffers and `prepareMs` for CPU selection and mask construction.
- The same object reports `shadowFaces` for selected light views, `shadowDraws` for actual caster draws after cache reuse and `shadowOverflow` for requests outside the eight-face budget.
- `Profiler.runtime()` — this VM's previous tick number and synchronous script work in milliseconds; scene-replication metrics remain zero.
- `Profiler.memory()` — backend-tagged memory measurements. `wasm` reports `linearMemoryBytes`. `jsc` reports `heapUsedBytes` and `heapCapacityBytes`. `browser` reports null for all three sizes because the page heap is shared. Other unavailable measurements are null. Legacy `heapUsed` and `rss` are deprecated estimates. Process RSS is unavailable.

`TickTimings` contains `profiling`, `tickNumber`, `tickRate`, `totalMs`, `scriptsMs`
(time spent executing embedded mods and their synchronous engine calls),
`commandsMs`, `physicsMs`, `presentationMs`, command,
entity and host counts, `build`, `platform`, and optional `frame`.
`totalMs` includes scene publication/result overhead and excludes scheduled idle time
and the telemetry message's own encoding;
individual phases may not sum exactly to it. Initialization is excluded by benchmark warmup.
`FrameTimings` carries `frameNumber` (rendered frames), `presentedFrames` (all successful presents),
`generatedFrames` (interpolated presents), `renderWidth` and `renderHeight` (3D image),
`requestedUpscaler` (the setting) and `upscaler` (the active method or `"native"`),
`frameGenerator` (active `"fsr3"`, `"motion"` or `"off"`),
`frameMs` (wall interval between rendered frame submissions to the display), `cpuMs`,
`acquireMs`, `encodeMs`, `submitMs`, `presentMs`, `drawCalls` (scene submissions after batching),
`unbatchedDrawCalls` (scene items before batching),
resolution, adapter/backend, vsync and FPS cap. The most recent frame may repeat
across several simulation ticks; consumers must deduplicate by frame number.
In the player, `cpuMs` measures the frame work after acquiring a surface buffer.
Time spent acquiring the buffer, including any wait for VSync, is in `acquireMs`.
While profiling or tracing, `gpuMs` is the sum of measured top-level ranges in
the latest completed world submission. Use `gpuFrame` to match this delayed
hardware result to its original frame. Both are null when no complete sample
arrived. Additional endpoint and presentation-copy submissions have their
own records in the [desktop profiler](../PROFILING.md).
CPU submit time measures the host call. Server `frame` is null.
Trusted clock/memory captures expose no process, file descriptor, or built-in module.
Subtract `drawCalls` from `unbatchedDrawCalls` to count the draws saved by
[mesh instancing](../SHADER.md#mesh-instancing). A mesh with multiple primitives
contributes a draw item per primitive. The counts also include sprites and text.
See [Markbench](../../games/test/mods/markbench/README.md) for workload and score definitions.
