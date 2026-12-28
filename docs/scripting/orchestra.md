# `Orchestra`

Use Orchestra for CPU work that can finish on a later tick. Good candidates include evaluating navigation routes, generating chunks and scoring possible AI moves. Keep input, scene changes and physics queries in the mod's owning VM. A **Conductor** schedules ready jobs on a bounded pool of **Musicians**. A **Composition** identifies a synchronous calculation in a module. A **Performance** is one run you can await or cancel.

## Compute independent results and combine them

Put the following code in a side-effect-free module such as `scripts/paths.ts`. Import `Orchestra` by name from the SDK and declare each composition as a top-level exported constant. The embedded compiler records the module and export. Each worker loads that module and its imports independently. Keep the module pure because a Musician may reuse it across calls.

```ts
import { Orchestra } from "@whatever-engine/api";

type Paths = { left: number[]; right: number[] };
export const cost = Orchestra.compose((paths: Paths, side: keyof Paths) =>
  paths[side].reduce((sum, step) => sum + step * step, 0)
);
export const choose = Orchestra.compose((left: number, right: number) =>
  left <= right ? "left" : "right"
);
export const route = Orchestra.score<Paths, string>((s, input) => {
  const left = s.add(cost, input, "left");
  const right = s.add(cost, input, "right");
  return s.add(choose, left, right);
});
```

Call `const run = route.play(paths)` from the client or server. Keep using the current path until `await run` returns the chosen side. The two costs can overlap. The choice runs on a worker once both have finished, with arguments in declaration order. The reusable `Score<I, R>` snapshots its input once and returns only the final value to the mod. Return the last node and use every node in the graph. Use `score.play(input, scope?, options?)` to attach the run to a lifetime.

For a one-off graph, return `scope.play(choose, a, b)` from an `Orchestra.ensemble(scope => …)` block where `a` and `b` are the results of calling `scope.play(cost, paths, side)` for each side. Pass the performances directly so the scheduler sees the dependencies before any await. The SDK batches calls made in the same scope before its next microtask flush. Inputs from other batches resolve first. A batch delivers its results together.

- `Orchestra.compose(fn)` creates a `Composition<Args, Result>`. For a plain exported function use `Orchestra.composition<[number], number>("scripts/math.ts", "square")`. Paths start at the mod root and must name a compiled module in that mod.
- `task.play(...args)`, `Orchestra.play(task, ...args)` and `Orchestra.perform(task, ...args)` schedule a composition. `task.schedule(...args)` describes work for `Orchestra.chord({ a: first.schedule(x), b: second.schedule(y) }).finale(combine).play()`. The finale receives one object with the named results.
- `Orchestra.map(items, task, ...extra)` splits the input into up to 32 chunks and preserves item order. `Orchestra.reduce(items, task, initial)` combines chunks in a tree. Use an associative operation and allow for floating point rounding. An empty input returns the initial value.
- `Orchestra.available` is false in a web player. Run the same pure functions locally there. For small inputs, measure serialization, worker startup and tick delivery before choosing the parallel path.

## Scope and cancellation

`Orchestra.play(block, options?)` and `Orchestra.ensemble(block, options?)` run the block on the owning VM with a child `Ensemble`. The async block coordinates work. Only compositions run on Musicians. A scope waits for its children and cancels outstanding siblings when a child failure is delivered. Use `Orchestra.supervise(block)` to let independent children finish, and handle each error when awaiting the child. Use the supplied scope's methods to attach work to it. Calls on `Orchestra` itself belong to the mod root.

- `Component.orchestra` owns work until component disposal. An ensemble exposes `active`, `cancel()`, `join()`, `play`, `perform`, `ensemble`, `supervise`, `map`, `reduce`, `rest` and `refrain`.
- `scope.rest(ms)` uses simulation time. `scope.refrain(hz, block)` starts immediately and waits for both the interval and the preceding iteration's children before repeating. Cancel its performance to stop.
- `PerformanceOptions.supersede` cancels the previous run with that key in the same scope. `urgency` accepts `"urgent"`, `"normal"` or `"background"`. `deadlineMs` can shorten the scheduling delay hint. Neither guarantees completion by a particular time. The Conductor considers waiting time and estimates the longest remaining dependency path using measured costs.
- `await performance` returns a value or throws. `await performance.join()` waits for settlement, including failure or cancellation. Read `result` only when `completed` is true. `status` is `queued`, `running`, `completed`, `cancelled` or `failed`. Running covers the submitted batch, including dependency waits.
- `cancel()` rejects the performance with `Cancelled`. The engine skips pending work and discards late results. A calculation already executing can finish. Check `scope.active` after awaiting unrelated promises before changing game state.

## Data and limits

Pass plain objects, arrays, strings, booleans, finite numbers, null, undefined or numeric typed arrays (8/16/32-bit integers, Uint8ClampedArray, Float32Array and Float64Array). Avoid cycles, class instances, functions and promises. Worker returns obey the same rules. Send identifiers or selected fields in place of live entities. A worker cannot access the world or other native services.

`Orchestra.harmony(value)` takes a reusable snapshot. Passing the same `Harmony<T>` multiple times within a batch shares one encoded input. Each worker gets its own decoded data. Call `release()` to discard the stored snapshot. `Orchestra.pass(value)` creates a single-use `Baton<T>` that releases its snapshot on consumption. The original buffer stays attached. Both operations copy data.

`Orchestra.musicians` reports the automatic worker capacity without starting the pool. Native players use the available logical CPU count minus two, bounded to 1–32. A 32-thread machine can use 30 Musicians. Web players report zero. A process can set `WHATEVER_ORCHESTRA_LIMIT` to a positive integer before launch to lower the ceiling for profiling. Mods submit jobs and never assign threads. The actual overlap depends on the number, cost and dependencies of ready jobs.

The native player starts the pool on demand. A Musician creates its isolated VM on first use and releases it after 20 seconds without work. Keep reusable state in worker modules only as a cache.

On Xbox with trusted JavaScriptCore, the simulation and Musicians take turns entering the [shared JavaScriptCore runtime](../XBOX_UWP.md#trusted-javascriptcore-development). Jobs still deliver results asynchronously. A long job can delay the next simulation tick, and a high Musician count does not imply parallel JavaScript execution on this target.

One batch allows 256 jobs, 256 arguments per job, 4,096 encoded inputs and 4 MiB total encoded inputs plus results, including intermediate values. The queue holds up to eight batches per mod and 32 per simulation. Oversized or excess work fails. The SDK polls up to four completed batches per mod per tick without waiting. Submit chunks sized for your tick budget.

## Measuring worker time

`Orchestra.latest()` and `performance.stats` on a submitted job expose `OrchestraStats` after delivery. `jobs`, `musicians` and `peak` describe graph size, pool width and maximum overlapping job intervals. `elapsedMs` measures graph time and `busyMs` sums job durations, which can overlap. `startMs`, `jobMs` and `lanes` are in node order, with a null lane for a skipped node. `deliveryMs` measures the successful poll and SDK processing. Measure from submission to await separately for end-to-end latency including the wait for a tick. The desktop [F3 profiler](../PROFILING.md) also shows the most recent jobs under Scripts.

See [Riverkin](../../games/riverkin/README.md) for a live comparison of worker and inline planning, including a desktop replay and a check of every computed route.
