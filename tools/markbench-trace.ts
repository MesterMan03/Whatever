import {
  distribution,
  geometricMean,
  score,
} from "../games/test/mods/markbench/scripts/scoring.ts";

type Stats = ReturnType<typeof distribution>;
type Stage = {
  id: string;
  first_tick: number;
  last_tick: number;
  samples: number;
  units_per_tick: number;
  expected_draws: number;
  interval_ms: Stats;
  native: { total_ms: Stats };
};

// A tick can drive many frames, and merged snapshots can skip a tick entirely.
// Join delayed timestamp results by frame number, never by arrival time.
export function summarizeTrace(csv: string, results: Stage[]) {
  const gpu = new Map<number, number>();
  const columns = [
    "number",
    "tick",
    "ms",
    "acquire",
    "receive",
    "motion",
    "sync",
    "encode",
    "submit",
    "present",
    "draws",
    "width",
    "height",
    "vsync",
    "cap",
    "cpu",
    "upload",
    "items",
  ] as const;
  type Frame = Record<(typeof columns)[number], number>;
  const frames: Frame[] = [];
  for (const line of csv.trim().split(/\r?\n/)) {
    const [kind, ...fields] = line.split(",");
    const values = fields.map(Number);
    if (fields.some((field) => !field.trim()) || !values.every(Number.isFinite))
      throw Error("Invalid trace value");
    if (kind === "gpu" && values.length === 2) {
      gpu.set(values[0]!, values[1]!);
      continue;
    }
    // The total GPU sample above already includes the camera and resolve.
    // These optional diagnostics are associated with the same frame.
    if (kind === "passes" && values.length === 4 && values.every((v) => v >= 0)) continue;
    if (kind === "view" && values.length === 5) continue;
    // Earlier unbatched desktop traces only carry the physical count.
    if (kind === "frame" && values.length === columns.length - 1) values.push(values[10]!);
    if (kind !== "frame" || values.length !== columns.length) throw Error("Invalid frame trace");
    const frame = {} as Frame;
    for (const [i, key] of columns.entries()) frame[key] = values[i]!;
    if (
      frame.number !== (frames.at(-1)?.number ?? frame.number - 1) + 1 ||
      frame.tick < (frames.at(-1)?.tick ?? 0)
    )
      throw Error("Gap or reversal in frame trace");
    frames.push(frame);
  }
  let resolution: string | undefined;
  const stages = results.map((stage) => {
    // End at the start of the final tick, which can stay on screen throughout
    // setup of the next scene. Exclude the first interval crossing warmup too.
    const measured = frames
      .filter((f) => f.tick >= stage.first_tick && f.tick < stage.last_tick)
      .slice(1);
    if (
      measured.length < 2 ||
      stage.last_tick - stage.first_tick + 1 !== stage.samples ||
      frames[0]!.tick > stage.first_tick ||
      frames.at(-1)!.tick < stage.last_tick
    )
      throw Error("Incomplete samples for " + stage.id);
    for (const f of measured) {
      resolution ??= f.width + "x" + f.height;
      if (
        resolution !== f.width + "x" + f.height ||
        f.cap ||
        f.vsync ||
        f.ms <= 0 ||
        f.items !== stage.expected_draws ||
        f.draws <= 0 ||
        f.draws > f.items ||
        f.width <= 0 ||
        f.height <= 0 ||
        f.upload < 0 ||
        f.upload > f.encode
      )
        throw Error("Invalid presentation at frame " + f.number);
    }
    const metric = (key: keyof Frame) => distribution(measured.map((f) => f[key]));
    const frame_ms = metric("ms");
    return {
      id: stage.id,
      fps: 1000 / frame_ms.mean!,
      tps: stage.interval_ms.mean ? 1000 / stage.interval_ms.mean : null,
      native: stage.native,
      interval_ms: stage.interval_ms,
      presentation_score: score(frame_ms.p95),
      displayed_ticks: new Set(measured.map((f) => f.tick)).size,
      frame_ms,
      cpu_ms: metric("cpu"),
      acquire_ms: metric("acquire"),
      receive_ms: metric("receive"),
      motion_ms: metric("motion"),
      sync_ms: metric("sync"),
      encode_ms: metric("encode"),
      mesh_upload_ms: metric("upload"),
      other_encode_ms: distribution(measured.map((f) => f.encode - f.upload)),
      submit_ms: metric("submit"),
      present_ms: metric("present"),
      draw_calls: metric("draws"),
      unbatched_draw_calls: metric("items"),
      saved_draws: distribution(measured.map((f) => f.items - f.draws)),
      gpu_ms: distribution(measured.flatMap((f) => gpu.get(f.number) ?? [])),
      other_ms: distribution(
        measured.map(
          (f) => f.ms - f.acquire - f.receive - f.motion - f.sync - f.encode - f.submit - f.present,
        ),
      ),
      over_budget_frames: measured.filter((f) => f.ms > 1000 / 60).length,
    };
  });
  return {
    resolution,
    stages,
    presentation_score: geometricMean(stages.map((s) => score(s.frame_ms.p95))),
  };
}
