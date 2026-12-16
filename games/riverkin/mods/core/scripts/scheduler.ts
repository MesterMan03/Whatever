import { Orchestra, Profiler, type Performance } from "@whatever-engine/api";
import { decide } from "./jobs.ts";
import { decisions, plan, type Plan, type Snapshot } from "./brain.ts";

export type Reading = { main: number; graph: number; peak: number; wall: number; agents: number };
export function parallel(
  snap: Snapshot,
  done: (paths: Plan[], info: Reading) => void,
  failed: (reason: unknown) => void,
) {
  const start = Profiler.now();
  const data = Orchestra.harmony(JSON.stringify(snap));
  // These are chunks of people. Orchestra chooses which workers run them.
  const chunks = Math.max(
    Math.ceil(snap.minds.length / 64),
    Math.min(Orchestra.musicians, Math.ceil(snap.minds.length / 8)),
  );
  const jobs: Performance<string>[] = [];
  for (let i = 0; i < chunks; i++) jobs.push(decide.play(data, i, chunks));
  data.release();
  const submit = Profiler.now() - start;
  void Promise.all(jobs)
    .then((results) => {
      const decode = Profiler.now();
      const paths = results.flatMap((r) => JSON.parse(r) as Plan[]);
      const stats = jobs[0].stats!;
      const end = Profiler.now();
      done(paths, {
        main: submit + stats.deliveryMs + (end - decode),
        graph: stats.elapsedMs,
        peak: stats.peak,
        wall: end - start,
        agents: paths.length,
      });
    })
    .catch(failed);
  return () => jobs.forEach((j) => j.cancel());
}
// Use the full synchronous path for headless timing. In a live game the
// naive planner can span several ticks to respect the VM's per-turn limit.
export function serial(snap: Snapshot, done: (paths: Plan[], info: Reading) => void) {
  const paths: Plan[] = [];
  const iterator = decisions(snap);
  const started = Profiler.now();
  let elapsed = 0;
  return () => {
    const start = Profiler.now();
    for (;;) {
      const step = iterator.next();
      if (step.done) {
        const end = Profiler.now();
        elapsed += end - start;
        done(paths, {
          main: elapsed,
          graph: elapsed,
          peak: 1,
          wall: end - started,
          agents: paths.length,
        });
        return true;
      }
      paths.push(step.value);
      if (Profiler.now() - start >= 36) {
        elapsed += Profiler.now() - start;
        return false;
      }
    }
  };
}
export function local(snap: Snapshot, done: (paths: Plan[], info: Reading) => void) {
  const start = Profiler.now();
  const paths = plan(snap),
    ms = Profiler.now() - start;
  done(paths, { main: ms, graph: ms, wall: ms, agents: paths.length, peak: 1 });
}
