# Markbench 2

Run this from the repository root with a desktop GPU and a visible window.

```sh
bun run build:native --release --runtime-only
bun run markbench quick
bun run markbench standard
bun run markbench standard --no-instancing
```

The runner launches an isolated copy of the test game's core and Markbench
mods, waits for a 1280 × 720 surface, disables vsync and the FPS cap and starts
the real desktop player. The simulation runs at 60 Hz. Keep the window visible
and avoid resizing it. Each run writes `frames.csv`, `player.log` and
`report.json` under `target/markbench/<UTC timestamp>/`. The runner ends its
own player process after receiving the complete result. Set `WHATEVER_TEST_PLAYER`
to compare other instrumented builds, or `WHATEVER_TEST_PROFILE=debug` for debugging.

## Workloads

| Scene | Standard | Quick | Work per tick |
|---|---:|---:|---|
| Orrery | 728 items | 248 items | Six rotating rings with 96 or 32 links each, independent jewel motion, orbiting lights, procedural solar bands and a traveling camera |
| Cascade | 626 items | 194 items | 480 or 48 awake rigid spheres, four physics substeps, 27 staggered pegs, timed relaunches, eight point lights and a camera sweep |

The stages use ordinary mod components, core geometry and custom WGSL materials.
Motion uses the stage tick, independent of how long startup took. After setup
and three settling ticks, standard warms up for 60 ticks and measures 240 per
scene. Quick uses 16 and 36. Standard is the comparison preset. Run at least
three times with the same machine, power settings, player profile, viewport,
adapter, backend and scene revision. Compare the median of each run's p95.
The report includes player, engine and script VM hashes when the files are available.

## Reading a run

Use **`trace.stages` for desktop frame comparisons**. Each successful present
is tagged with the latest consumed simulation publication, including repeated
frames between ticks. Interpolation also uses the preceding publication.
The trace excludes the interval crossing warmup and the final tick, which can
remain on screen while the next scene loads. It rejects missing frame numbers,
unexpected draw item counts, changes of resolution and active frame limits.
`unbatched_draw_calls` counts logical scene items, `draw_calls` counts actual
GPU scene draw calls and `saved_draws` is the difference. The runner checks that
both scenes save draws when instancing is enabled and save none when disabled.
Use `--no-instancing` to isolate the effect of [GPU mesh instancing](../../../../docs/SHADER.md#mesh-instancing)
on the same build.

- `frame_ms` measures wall time between presentations. FPS is 1000 divided by
  its mean. `over_budget_frames` counts intervals longer than 16.67 ms.
- `acquire_ms` covers surface acquisition. `cpu_ms` covers work after acquisition.
  `receive_ms` handles pending simulation updates. `motion_ms` includes pose
  interpolation and camera calculation. `sync_ms` updates renderables and lights.
  `encode_ms` includes `mesh_upload_ms` (mesh preparation, sorting and uploads) and `other_encode_ms`. Then come
  `submit_ms` and `present_ms`. The remaining wall time (`other_ms`) includes
  UI, event-loop work, scheduling, and trace overhead.
- `gpu_ms` is elapsed GPU time for the main scene pass only. It excludes mesh
  copies and the UI pass. The player joins delayed results by frame number.
  Its count can be smaller than the frame count. Unsupported devices give zero
  samples and null statistics. GPU, render thread and simulation times overlap.
- `interval_ms` measures time between script tick callbacks, including pacing.
  TPS is 1000 divided by its mean. `native.total_ms` measures active simulation
  work. Inspect `scripts_ms` (including synchronous engine calls), `commands_ms`
  (editor edits), `physics_ms` and `presentation_ms` (publishing the world).
  Do not sum percentiles. Use means to compare time shares.

The player writes a trace only when `WHATEVER_FRAME_TRACE` names a new file.
CSV rows are `frame,number,tick,ms,acquire,receive,motion,sync,encode,submit,present,draws,width,height,vsync,cap,cpu,upload,items`
or `gpu,number,ms`. Zero cap means uncapped. The runner sets this variable for
the child only. Timestamps use a bounded pool of asynchronous readback buffers.

With an active trace, setting `WHATEVER_TRACE_CAMERA=1` also emits
`view,number,sample_ms,x,y,z` for frames with an active camera. This records
the rendered eye position and monotonic sample time. It captures no images.
Use it to compare distance travelled against elapsed time during steady motion.
For an A/B run, `WHATEVER_DISABLE_FIXED_PRESENTATION=1` selects interpolation
using publication arrival times. By default the player samples on the fixed
simulation schedule with a small allowance for callback and publication time.
The simulation, networking and authoritative pose queries are unchanged.

## Manual and headless runs

Use F2 or server stdin with `markbench run standard` or `markbench run quick`.
`markbench status`, `markbench cancel` and `markbench report` control a run.
The mod stays idle on load. It owns a root per stage and restores the camera
and display settings on finish or cancellation. Other mods keep running.
The in-game report samples at most one frame per tick. Its `results` and
top-level presentation score can differ from the complete trace. It logs
`MARKBENCH_RESULT` and requests a brokered write to `markbench-latest.json`.

`bun run test:markbench` exercises trace validation and the eight headless
workloads. Select the release player with `WHATEVER_TEST_PROFILE=release`.
The headless preset defaults to quick (4 warmup ticks and 12 measured).
`WHATEVER_MARKBENCH_PRESET=standard` selects 60 warmup and 240 measured ticks.

| Headless stage | Standard workload |
|---|---|
| held_field_reads | 2048 tagged entities, eight reads of both the custom value and transform x per entity |
| sparse_deltas | 128 of 2048 components patched |
| transform_writes | 2048 rotations |
| hierarchy | 16 moving parents and 2048 descendants |
| component_lifecycle | 2048 scripted instances |
| entity_churn | 128 creates and previous generation removals |
| physics_contacts | 256 dynamic boxes and two substeps |
| native_codecs | 64 verified encode/decode requests with bounded outstanding work |

The headless standard suite (`markbench-2-micro-held`) spreads large scene
setup over eight unmeasured ticks before settling and warmup. Its first stage
checks both indexes, holds each pair of live handles for eight reads and verifies
the sum every tick. Quick retains `snapshot_reads`, which repeats component
lookups and tag checks on each pass. The original standard workload exhausted
the script fuel budget. Keep its scores separate from this revised suite.

Scores are geometric means of per-stage `1000 × (1000 / 60) / p95_ms`.
The simulation score uses active tick cost. The presentation score uses wall
frame intervals and is null on the server. Compare only matching suites and
presets. The two desktop scenes replace the old static sprite and text tests.

## Scripting comparison

Run `bun run test:markbench:scripting` with `WHATEVER_TEST_PROFILE=release`
or use `markbench run scripting` on a headless server. This separate preset
uses 8 warmup and 32 measured ticks per stage. The test prints script timings
and saves the full result in `target/markbench-qa/latest.log`.

The first six stages isolate idle, read, direct write and draft edit costs on
128 components with a number and a 32-element array. The next three exercise
128 incrementing components, replacing eight components per tick and reading
a custom field immediately after moving each entity. The last two move 144
entities through identical trajectories with individual calls or a reusable
position batch. Compare `native.scripts_ms` across runs. `workload_ms` measures
only the stage callback, so it excludes lifecycle callbacks and reconciliation.
Compare individual stages against the same stage on the other build. A 60 Hz
score can stay flat while script CPU cost falls.

Run `bun run test:markbench:columns` in the same environment or use
`markbench run columns` on a server. It compares 2,048 live rows with
a packed query using the same eight reads per row and checksum. The live
stage also checks tag membership and entity existence. The packed write
stage edits 4,096 fields per tick and verifies the previous tick's values
and position checksum. Compare these stages separately from the standard score.

## First desktop comparison before GPU instancing

Measured on Windows x64, GeForce GTX 1660 Ti, DX12, release, 1280 × 720.
The reference is 11944a1 with the same timing instrumentation. Each value
is the median of three standard runs, with recording disabled. These
numbers describe this machine and are not CI thresholds.

| Scene | Build | FPS | Frame p95 (ms) | Tick work p95 (ms) | Scene GPU p95 (ms) |
|---|---|---:|---:|---:|---:|
| Orrery | Reference | 168.0 | 8.30 | 3.71 | 0.100 |
| Orrery | First optimization | 392.1 | 3.11 | 3.44 | 0.098 |
| Cascade | Reference | 87.8 | 14.29 | 3.47 | 0.709 |
| Cascade | First optimization | 317.5 | 3.73 | 3.15 | 0.187 |

Both builds sustained 60 TPS. The desktop player now defers active renderer
updates until after interpolation. It reuses index buffers and writes transformed
vertices directly into staging memory. That shifts vertex math from sync into
the upload phase. Compare the whole frame across builds. Mesh baking and
upload still cost 1.12 ms per frame in Orrery and 1.84 ms in Cascade on average.
The largest simulation costs were scripted work in Orrery (2.84 ms per tick)
and physics in Cascade (1.79 ms per tick). Console performance remains unmeasured.

## GPU instancing comparison

The same desktop ran the final release build six times, alternating the order
of the two modes between pairs. Recording was disabled. The table shows the
median of three standard runs per mode. Both modes held 60 TPS.

| Scene | Instancing | Draws | FPS | Frame p95 (ms) | Tick work p95 (ms) | Scene GPU p95 (ms) |
|---|---|---:|---:|---:|---:|---:|
| Orrery | Off | 728 | 389.6 | 3.04 | 3.31 | 0.097 |
| Orrery | On | 7 | 1089.0 | 1.18 | 3.34 | 0.099 |
| Cascade | Off | 626 | 295.7 | 4.25 | 3.29 | 0.586 |
| Cascade | On | 6 | 1206.2 | 1.06 | 3.12 | 0.228 |

Mean CPU mesh preparation and upload fell from 1.136 to 0.067 ms per frame in
Orrery and from 1.898 to 0.059 ms in Cascade. The rest of CPU encoding fell
from about 0.52 to 0.10 ms in both scenes. Orrery's GPU and tick p95 rose
slightly. These scenes reuse geometry heavily, so measure other workloads
before extrapolating. The largest remaining simulation costs are scripts in
Orrery (2.76 ms per tick) and physics in Cascade (1.74 ms per tick).
