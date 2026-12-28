# Riverkin

The ground samples a standalone valley image. Other sprites share padded pages built from individual PNGs. See [the recipe](mods/core/assets/cook.toml) and [instanced settler shader](mods/core/assets/settler.wgsl).

Start with an empty square kilometre of grassland and ten rivers. Try to get a settlement through its first freezing night. You control what appears in the valley. The settlers decide where to go and what to do.

Build and run from the repository root on Windows.

```powershell
bun run build:native --release
target/release/Whatever.exe --project games/riverkin --mode client
```

## Playing

Press **G** once and **F** to follow a settler's needs. Try a second settlement on the far bank. Watch the route dots change as people compete for fruit and pay extra to cross cold shallows. Press **T** for night. If the camp is freezing, add trees and sheep.

| Control | Action |
|---|---|
| 1–4, click or drag | Place people, trees, sheep or fruit bushes |
| B | Cycle between 1, 10 and 40 placements |
| 5, then click | Inspect a nearby person and their route. Escape closes the panel |
| F | Center on the first living person and open their journal |
| G | Add 100 people, trees, fruit and sheep near the camera |
| Auto / Stop or P | Seed random camps around the map until switched off |
| Map or M | Toggle between the full map and a closer view of the center |
| WASD, wheel or +/−, Home | Pan, zoom toward the pointer or return to the overview |
| Space, X, T | Pause or resume, cycle speed, or skip to night or morning |
| Orchestra / Naive or O | Switch the planner for the next batch without resetting the world |
| R twice | Stop Auto and clear the valley |
| F3 | Inspect render stages, draw counts, tick cost and worker activity |

Auto tries 32 placements near a new random patch of grass every tenth of a second of unpaused engine time. It keeps filling vacancies up to 6,000 people and 12,000 other objects. Another 6,000 object slots are available for construction or manual placement. Large additions and resets stream across ticks. Pause stops the clock and Auto while you paint.

A tree yields three logs. A hut costs two logs and sleeps one person at a time. Sleeping outdoors is slower. A fire burns one log for 35 simulation seconds and heats a six-metre radius. Sheep yield food and a coat that wears out after 115 seconds. Berry bushes grow back. People drink at the bank and cool off in hot weather. Drinking and picking fruit each take 1.5 seconds. Each day lasts 144 simulation seconds.

## Where Orchestra runs

- Riverkin runs at 30 ticks per second. Rendering runs independently. At normal speed, [world.ts](mods/core/scripts/world.ts) updates survival, movement and resource claims every half second. A person walks one two-metre cell per step. The view interpolates movement between cells and reuses stationary positions.
- One of four groups replans per step. Each free person gets a turn every two simulation seconds. People already working finish their action first. The client captures the decision inputs at the start of the step and starts planning on the next engine tick to spread the work.
- [scheduler.ts](mods/core/scripts/scheduler.ts) shares one snapshot via `Orchestra.harmony`. [jobs.ts](mods/core/scripts/jobs.ts) declares the composition. Each job gets a range of minds. The Conductor schedules them on isolated Musicians. The HUD shows the latest batch’s peak overlap and available capacity. Small cohorts use fewer jobs to avoid copying the same snapshot into unnecessary VMs.
- [brain.ts](mods/core/scripts/brain.ts) scores needs against reachable destinations in a weighted search over a 500 × 500 grid. Crowding and cold crossings change the route cost. Each VM reuses typed arrays for occupancy, visited cells and predecessors.
- The client joins results in input order and applies them one step later. Only the simulation worker mutates the world. Naive runs the same search locally and yields between minds on long batches to stay within the script budget. A pending batch can slow the clock. Switching mode leaves the current batch intact.
- [view.ts](mods/core/scripts/view.ts) sends moving positions in reusable blocks. The [cutout shader](mods/core/assets/settler.wgsl) opts into [sprite instancing](../../docs/SHADER.md#sprite-instancing) and frustum culling. Rendering is identical in both planning modes.

**AI on main** shows the last batch's planning work on the simulation thread. It counts inline work or submission, delivery and decoding. It excludes snapshot construction and time spent waiting for workers. **Max tick** includes all simulation work in the slowest tick over the last second. In F3, check **Scripts** for concurrency and **CPU stages** for the separate render costs.

## Reproducing the comparison

Run these commands from the repository root after building the release player. Logs, JSON results and captures go to `target/riverkin`. Set `WHATEVER_TEST_PLAYER` to select another executable.

| Command | Measurement |
|---|---|
| `bun run test:riverkin` | Planning frequency, walking speed, navigation, survival, Auto distribution and partition consistency |
| `bun run bench:riverkin` | 24 paired snapshots per population after two warm-ups. Alternates execution order and compares every decision and path |
| `bun run bench:riverkin:client` | Two 20-second desktop replays with 800 people, 600 ticks, 40 world steps and a matching end checksum. Input stepping includes equal gaps outside measured ticks |
| `bun run bench:riverkin:render` | Real-time desktop profiles of individual draws and GPU instances. Set `WHATEVER_RIVERKIN_BASELINE` to include an older release player |
| `bun run bench:riverkin:render --stress` | Seed 240 Auto camps while paused, then profile the running simulation with the entire map visible |
| `bun run bench:riverkin:render --full` | Seed 600 camps to reach the 6,000-person cap and compare simulated time with wall time |
| `bun run bench:riverkin:render --pools` | Repeat the 240-camp workload with process limits of 6, 12, 20 and the automatic Musician capacity |

### Local Windows measurements

The Windows x64 release player used QuickJS Wasm and a GTX 1660 Ti with DX12. The render runs used 1280 × 720, VSync off and a 120 FPS cap. The profiler starts two seconds after unpausing and samples six seconds of scheduled ticks. Set `WHATEVER_RIVERKIN_PROJECT` to a second Riverkin source directory to measure an earlier simulation with the same player. Times vary with other system activity.

### Simulation frequency

Both full-map runs started with 2,602 people and 4,281 objects. Both used the automatic pool of 30 Musicians and advanced six game seconds in six real seconds.

| Metric | Previous | Optimized |
|---|---:|---:|
| Game tick rate | 60 Hz | 30 Hz |
| World updates per second | 4 | 2 |
| Planning batches delivered | 24 | 12 |
| Simulation thread time per second | 759 ms | 316 ms |
| Combined worker busy time per second | 5,679 ms | 2,433 ms |
| Simulation tick p95 | 37.60 ms | 26.66 ms |
| Ticks over their own budget | 67 of 360 | 0 of 180 |
| Frame interval p95 | 12.39 ms | 10.70 ms |

Simulation thread time fell 58% with the lower rates, deferred dispatch and reuse of stationary positions. The tick budget also changed from 16.67 to 33.33 ms. Worker time adds overlapping jobs together and can exceed one second per second.

At the cap, both runs started with 6,000 people and 10,699 other objects. The optimized run kept up on average, with occasional stalls still visible. The high cost of individual world updates is the remaining constraint.

| Full map, six simulation seconds | Previous | Optimized |
|---|---:|---:|
| Real time elapsed | 11.39 s | 5.99 s |
| Simulation thread time per game second | 1,897 ms | 826 ms |
| Simulation tick p95 | 89.67 ms | 61.40 ms |
| Ticks over their own budget | 360 of 360 | 47 of 180 |
| Median draw calls | 22 | 21 |

### Planner comparison at 30 Hz

| 800 people, matched desktop replay | Naive | Orchestra |
|---|---:|---:|
| Median simulation tick | 2.03 ms | 2.06 ms |
| 95th percentile simulation tick | 31.78 ms | 8.89 ms |
| Ticks over 33.33 ms | 25 of 600 | 0 of 600 |
| Total simulation thread time | 2,974 ms | 1,729 ms |

Both replays ended at step 40 with 800 people, 1,174 objects and checksum 3093419652. The checksum covers IDs, positions, actions and rounded health. The separate headless comparison checked all plans across 72 matched pairs. At 800 people it measured 38.51 ms median inline planning, 2.53 ms of Orchestra work on the simulation thread and 34.68 ms from submission through delivery. The median peak was 20 overlapping jobs. Small batches can take longer to return because of serialization, setup and delivery on a later tick.

### Earlier renderer measurements

The renderer and Musician scaling tables below were captured at 60 Hz over 315 ticks, before changing the simulation frequency. The renderer comparison kept the six-Musician pool fixed to separate GPU submission changes from scheduling.

| 800 people, median | Original renderer | Shared uploads, individual draws | Shared uploads and instancing |
|---|---:|---:|---:|
| Draw calls | 2,171 | 2,171 | 19 |
| Entity poses | 15.14 ms | 0.45 ms | 0.43 ms |
| Main view | 5.04 ms | 1.19 ms | 0.37 ms |
| Render CPU | 25.45 ms | 2.81 ms | 1.95 ms |
| Frame interval | 25.67 ms | 8.30 ms | 8.37 ms |

### Earlier Musician scaling measurements

On a 32-logical-CPU machine, the Conductor leaves two logical CPUs for other engine work and can use 30 Musicians. A wider pool permits more overlap but each active Musician needs its own VM and local navigation data. After 20 idle seconds the native thread releases that context. Set `WHATEVER_ORCHESTRA_LIMIT` before launch to lower the ceiling for a comparison.

The full-map run started with 2,602 people and 4,281 objects. Each setting ran in a separate process. The profiler recorded 21 delivered batches per run. Graph time measures the interval from scheduling to the last worker finishing. Resident memory covers the whole player. The game also ran in a separate window during this comparison, so small differences can reflect system load.

| Pool limit | Peak overlap | Median graph | Median resident memory | Tick p95 |
|---|---:|---:|---:|---:|
| 6 | 6 | 101.91 ms | 414 MiB | 35.30 ms |
| 12 | 12 | 63.28 ms | 426 MiB | 36.08 ms |
| 20 | 20 | 64.93 ms | 509 MiB | 37.66 ms |
| Automatic | 30 | 63.41 ms | 618 MiB | 39.83 ms |

The 12- and 30-Musician settings returned plans in about the same time here. Wider execution did little for the synchronous work of gathering snapshots, updating needs, resolving claims and publishing motion. At automatic capacity, render CPU cost 7.71 ms at p95 and the median frame used 21 draws.
