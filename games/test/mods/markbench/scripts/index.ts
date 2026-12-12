import {
  BuiltInComponents as C,
  Console,
  Engine,
  File,
  Network,
  Physics,
  Profiler,
  Scene,
  type Entity,
  type TickTimings,
} from "@whatever-engine/api";
import { scenes } from "./scenes.ts";
import { Counter, Payload } from "./components.ts";
import { distribution, geometricMean, score } from "./scoring.ts";

type Stage = {
  id: string;
  count: number;
  setup: (part: number) => void;
  setupParts?: number;
  step: (tick: number) => void;
  graphics?: boolean;
  draws?: number;
};
type Sample = {
  native: TickTimings;
  interval_ms: number;
  runtime: ReturnType<typeof Profiler.runtime>;
  workload_ms: number;
};
type Run = {
  preset: string;
  warmup: number;
  measured: number;
  stages: Stage[];
  index: number;
  frame: number;
  setupPart: number;
  samples: Sample[][];
  scheduled: Map<number, { stage: number; workload_ms: number }>;
  roots: Entity[];
  entities: Entity[];
  root: Entity | null;
  previousCamera: Entity | null;
  previous: ReturnType<typeof Profiler.latest>;
  baseline: number;
  memory: ReturnType<typeof Profiler.memory>;
  started: number;
  lastFrame: number;
  lastTick: number;
  frames: TickTimings["frame"][][];
  pending: number;
  codecs: number;
  failure: string | null;
};
let run: Run | null = null;
let report: any = null;
let checksum = 0;
const packet = Network.Packet({
  sequence: Network.Type.I32,
  points: Network.Type.Array(Network.Type.F64, { maxLength: 64 }),
});
const specification = Network.Specification("markbench:codec", {
  sample: { serverbound: { data: packet }, clientbound: { data: packet } },
});
let endpoint: {
  encodePacket(
    path: "sample.data",
    data: { sequence: number; points: number[] },
  ): Promise<Uint8Array>;
  decodePacket(bytes: Uint8Array): Promise<any>;
} | null = null;
Engine.on("init", async () => {
  endpoint =
    Engine.mode === "client"
      ? await Network.registerClient(specification)
      : await Network.registerServer(specification, {
          clientData: Network.Struct({}),
          initialClientData: {},
        });
  Engine.log("info", "Markbench ready: markbench run " + presets().join(" | "));
});
function entity(): Entity {
  const r = run!;
  const e = Scene.createEntity();
  if (r.root) e.setParent(r.root);
  else r.roots.push(e);
  return e;
}
function transforms(count: number, component = false, offset = 0): void {
  const r = run!;
  for (let i = offset; i < offset + count; i++) {
    const e = entity()
      .setComponent(new C.Transform({ position: [i % 64, Math.floor(i / 64), 0] }))
      .addTag("markbench:entity");
    if (component) e.setComponent(new Payload());
    r.entities.push(e);
  }
}
// Keep the regular quick and standard scores comparable across releases.
function scriptingStages(): Stage[] {
  const count = 128;
  const payloads = () => transforms(count, true);
  const items = Array.from({ length: 144 }, (_, i) => ({ x: 3 * Math.sin(i), z: 3 * Math.cos(i) }));
  const result: Stage[] = [
    { id: "passive", count, setup: payloads, step: () => {} },
    {
      id: "field_reads",
      count,
      setup: payloads,
      step: () => {
        for (const e of run!.entities) checksum += e.getComponent(Payload)!.value;
      },
    },
    ...[1, 8, count].map(
      (writes): Stage => ({
        id: "field_writes_" + writes,
        count: writes,
        setup: payloads,
        step: (tick) => {
          const es = run!.entities;
          for (let i = 0; i < writes; i++) es[i]!.getComponent(Payload)!.value = tick;
        },
      }),
    ),
    {
      id: "draft_writes",
      count: 8,
      setup: payloads,
      step: (tick) => {
        for (let i = 0; i < 8; i++)
          run!.entities[i]!.editComponent(Payload, (d) => {
            d.value = tick;
          });
      },
    },
    {
      id: "counter_ticks",
      count,
      setup: () => {
        transforms(count);
        for (const e of run!.entities) e.setComponent(new Counter());
      },
      step: () => {},
    },
    {
      id: "replace_eight",
      count: 8,
      setup: payloads,
      step: () => {
        const es = run!.entities;
        for (let i = 0; i < 8; i++) {
          es[i]!.destroy();
          es[i] = entity().setComponent(new Payload());
        }
      },
    },
    {
      id: "move_then_read",
      count,
      setup: payloads,
      step: (tick) => {
        for (const e of run!.entities) {
          e.move([tick, 0, 0]);
          checksum += e.getComponent(Payload)!.value;
        }
      },
    },
  ];
  for (const batched of [false, true]) {
    let batch: ReturnType<typeof Scene.positionBatch> | undefined;
    result.push({
      id: batched ? "positions_batched" : "positions_individual",
      count: items.length,
      setup: () => {
        transforms(items.length);
        if (batched) batch = Scene.positionBatch(run!.entities);
      },
      step: (tick) => {
        const es = run!.entities;
        for (let i = 0; i < items.length; i++) {
          const item = items[i]!;
          const y = 0.42 + 0.23 * Math.sin(tick / 15 + i * 0.8);
          if (batch) batch.set(i, item.x, y, item.z);
          else es[i]!.move([item.x, y, item.z]);
        }
        batch?.commit();
      },
    });
  }
  return result;
}
// Keep all 16,384 pairs of live field reads in one simulation tick. Looking up
// both handles and validating the tag on each repetition exhausts the VM budget.
function readHeldFields(count: number): void {
  const tagged = Scene.findByTag("markbench:entity");
  if (tagged.length !== count) throw new Error("Tag index mismatch");
  const ids = new Set(tagged.map((e) => e.id));
  const rows = Scene.query([Payload, "core:transform"]);
  if (rows.length !== count) throw new Error("Component index mismatch");
  let sum = 0;
  for (const { entity, components } of rows) {
    if (!entity.exists || !ids.delete(entity.id)) throw new Error("Entity index mismatch");
    const data = components[Payload.type];
    const position = components["core:transform"].position;
    for (let repeat = 0; repeat < 8; repeat++) sum += data.value + position[0];
  }
  // Each complete row of the staging grid contains x = 0..63 and value = 0.
  if (sum !== count * 31.5 * 8) throw new Error("Live field checksum mismatch");
  checksum += sum;
}
function columnStages(): Stage[] {
  const count = 2048;
  const setup = { setupParts: 8, setup: (part: number) => transforms(256, true, part * 256) };
  const query = Scene.createQuery({ x: ["core:transform", "x"], value: [Payload, "value"] });
  return [
    { ...setup, id: "held_field_reads", count: count * 8, step: () => readHeldFields(count) },
    {
      ...setup,
      id: "column_reads",
      count: count * 8,
      step: () => {
        const batch = query.read();
        if (batch.count !== count) throw new Error("Column membership mismatch");
        const { x, value } = batch.columns;
        let sum = 0;
        for (let i = 0; i < count; i++)
          for (let repeat = 0; repeat < 8; repeat++) sum += value[i]! + x[i]!;
        if (sum !== count * 31.5 * 8) throw new Error("Column checksum mismatch");
        checksum += sum;
      },
    },
    {
      ...setup,
      id: "column_writes",
      count: count * 2,
      step: (tick) => {
        const batch = query.read();
        if (batch.count !== count) throw new Error("Column membership mismatch");
        const { x, value } = batch.columns;
        let sum = 0;
        for (let i = 0; i < count; i++) {
          if (value[i] !== tick) throw new Error("Column value mismatch");
          sum += x[i]!;
          value[i] = tick + 1;
          x[i] = (i % 64) + tick + 1;
        }
        if (sum !== count * (31.5 + tick)) throw new Error("Position checksum mismatch");
        batch.commit();
        checksum += sum;
      },
    },
  ];
}
function stages(quick: boolean): Stage[] {
  if (Engine.mode === "client") return scenes(entity, quick);
  const n = quick ? 64 : 2048;
  // Spread large setup bursts across turns. Every measured tick still runs the full workload.
  const setupParts = quick ? 1 : 8;
  const perPart = n / setupParts;
  const result: Stage[] = [
    {
      id: quick ? "snapshot_reads" : "held_field_reads",
      count: n * 8,
      setupParts,
      setup: (part) => transforms(perPart, true, part * perPart),
      step: () => {
        if (!quick) return readHeldFields(n);
        const r = run!;
        for (let repeat = 0; repeat < 8; repeat++)
          for (const e of r.entities) {
            const data = e.getComponent(Payload);
            const transform = e.getComponent("core:transform");
            if (!e.exists || !data || !transform || !e.hasTag("markbench:entity"))
              throw new Error("Snapshot read failed");
            checksum += data.value + transform.position[0];
          }
        if (Scene.findByTag("markbench:entity").length !== n) throw new Error("Tag index mismatch");
        if (Scene.query([Payload, "core:transform"]).length !== n)
          throw new Error("Component index mismatch");
      },
    },
    {
      id: "sparse_deltas",
      count: Math.max(1, n / 16),
      setupParts,
      setup: (part) => transforms(perPart, true, part * perPart),
      step: (tick) => {
        const r = run!;
        for (let i = 0; i < r.entities.length; i += 16)
          r.entities[i]!.editComponent(Payload, (draft) => {
            draft.value = tick;
          });
      },
    },
    {
      id: "transform_writes",
      count: n,
      setupParts,
      setup: (part) => transforms(perPart, false, part * perPart),
      step: (tick) => {
        for (const e of run!.entities) e.setEulerDegrees(0, tick % 360, 0);
      },
    },
    {
      id: "hierarchy",
      count: n,
      setupParts,
      setup: (part) => {
        const r = run!;
        const parents = 16 / setupParts;
        for (let i = part * parents; i < (part + 1) * parents; i++) {
          const parent = entity().setComponent(new C.Transform());
          r.entities.push(parent);
          for (let j = 0; j < n / 16; j++)
            entity()
              .setParent(parent)
              .setComponent(new C.Transform({ position: [j, i, 0] }));
        }
      },
      step: (tick) => {
        for (const e of run!.entities) e.move([Math.sin(tick * 0.01), 0, 0]);
      },
    },
    {
      id: "component_lifecycle",
      count: n,
      setupParts,
      setup: (part) => {
        const start = part * perPart;
        transforms(perPart, false, start);
        for (const e of run!.entities.slice(start)) e.setComponent(new Counter());
      },
      step: () => {
        for (const e of run!.entities)
          if (!e.getComponent(Counter)) throw new Error("Lifecycle snapshot missing");
      },
    },
    {
      id: "entity_churn",
      count: quick ? 8 : 128,
      setup: () => {},
      step: (tick) => {
        const r = run!;
        for (const e of r.entities) e.destroy();
        r.entities = [];
        transforms(quick ? 8 : 128, true);
        for (const e of r.entities) e.move([tick % 10, 1, 0]);
      },
    },
    {
      id: "physics_contacts",
      count: quick ? 16 : 256,
      setup: () => {
        const r = run!;
        const world = entity().setComponent(new Physics.World({ substeps: 2 }));
        entity()
          .setComponent(new C.Transform({ position: [0, -1, 0] }))
          .setComponent(Physics.RigidBody.fixed({ world }))
          .setComponent(new Physics.Collider({ shape: Physics.Shape.box({ size: [40, 1, 40] }) }));
        for (let i = 0; i < (quick ? 16 : 256); i++)
          r.entities.push(
            entity()
              .setComponent(
                new C.Transform({
                  position: [i % 8, 0.6 + Math.floor(i / 64) * 1.1, Math.floor(i / 8) % 8],
                }),
              )
              .setComponent(Physics.RigidBody.dynamic({ world, canSleep: false }))
              .setComponent(
                new Physics.Collider({ shape: Physics.Shape.box({ size: [0.9, 0.9, 0.9] }) }),
              ),
          );
      },
      step: () => {
        for (const e of run!.entities)
          checksum += e.getComponent("core:rigid_body_state")?.position[1] ?? 0;
      },
    },
    {
      id: "native_codecs",
      count: quick ? 4 : 64,
      setup: () => {
        if (!endpoint) throw new Error("Codec endpoint has not initialized");
      },
      step: (tick) => {
        const r = run!;
        const count = quick ? 4 : 64;
        if (r.pending > count * 4)
          throw new Error("Native codecs failed to drain their bounded pipeline");
        for (let i = 0; i < count; i++) {
          r.pending++;
          const sequence = (tick * count + i) >>> 0;
          void endpoint!
            .encodePacket("sample.data", {
              sequence,
              points: Array.from({ length: 32 }, (_, i) => i * 0.25),
            })
            .then((bytes) => endpoint!.decodePacket(bytes))
            .then((decoded) => {
              if (decoded.data.sequence !== sequence || decoded.data.points.length !== 32)
                throw new Error("Codec round trip mismatch");
              r.codecs++;
            })
            .catch((error) => {
              r.failure = String(error);
            })
            .finally(() => {
              r.pending--;
            });
        }
      },
    },
  ];
  return result;
}
function cleanup(r: Run): void {
  for (const root of r.roots) root.destroy();
  r.root = null;
  r.roots = [];
  r.entities = [];
}
function restore(r: Run): void {
  if (Engine.mode === "client") {
    Engine.setMainCamera(r.previousCamera ?? "");
    if (r.previous?.frame) {
      Engine.setVsync(r.previous.frame.vsync);
      Engine.setFpsCap(r.previous.frame.fps_cap);
    }
  }
}
function beginStage(r: Run): void {
  cleanup(r);
  if (r.index >= r.stages.length) {
    finish(r);
    return;
  }
  r.root = entity();
  const stage = r.stages[r.index]!;
  r.setupPart = 0;
  if ((stage.setupParts ?? 1) === 1) stage.setup(r.setupPart++);
  r.frame = -3;
  r.lastFrame = Profiler.latest()?.frame?.frame_number ?? 0;
  Engine.log("info", `Markbench stage ${stage.id} (${stage.count} work units/tick)`);
}
function summarize(r: Run) {
  const results = r.stages.map((stage, i) => {
    const samples = r.samples[i]!;
    const metric = (
      key:
        | "total_ms"
        | "scripts_ms"
        | "commands_ms"
        | "physics_ms"
        | "snapshot_ms"
        | "presentation_ms"
        | "snapshot_bytes",
    ) => distribution(samples.map((sample) => sample.native[key]));
    const native = {
      total_ms: metric("total_ms"),
      scripts_ms: metric("scripts_ms"),
      commands_ms: metric("commands_ms"),
      physics_ms: metric("physics_ms"),
      snapshot_ms: metric("snapshot_ms"),
      presentation_ms: metric("presentation_ms"),
      snapshot_bytes: metric("snapshot_bytes"),
    };
    const frames = r.frames[i]!.filter(
      (frame): frame is NonNullable<typeof frame> => frame !== null,
    );
    const frame_ms = distribution(frames.map((frame) => frame.frame_ms));
    return {
      id: stage.id,
      units_per_tick: stage.count,
      expected_draws: stage.draws,
      samples: samples.length,
      first_tick: samples[0]?.native.tick_number ?? null,
      last_tick: samples[samples.length - 1]?.native.tick_number ?? null,
      interval_ms: distribution(samples.map((sample) => sample.interval_ms)),
      valid:
        samples.length === r.measured &&
        (!stage.graphics ||
          (frames.length >= 2 &&
            frames.every(
              (frame) =>
                (frame.unbatched_draw_calls ?? frame.draw_calls) >= (stage.draws ?? stage.count) &&
                frame.draw_calls > 0 &&
                !frame.vsync &&
                frame.fps_cap === null,
            ))),
      native,
      workload_ms: distribution(samples.map((sample) => sample.workload_ms)),
      runtime_script_ms: distribution(samples.map((sample) => sample.runtime.script_ms)),
      runtime_snapshot_ms: distribution(samples.map((sample) => sample.runtime.snapshot_ms)),
      frame_ms,
      encode_ms: distribution(frames.map((frame) => frame.encode_ms)),
      submit_ms: distribution(frames.map((frame) => frame.submit_ms)),
      present_ms: distribution(frames.map((frame) => frame.present_ms)),
      render_cpu_ms: distribution(frames.map((frame) => frame.cpu_ms)),
      surface_wait_ms: distribution(frames.map((frame) => frame.acquire_ms)),
      unbatched_draw_calls: distribution(
        frames.map((frame) => frame.unbatched_draw_calls ?? frame.draw_calls),
      ),
      draw_calls: distribution(frames.map((frame) => frame.draw_calls)),
      score: score(native.total_ms.p95),
      presentation_score: stage.graphics ? score(frame_ms.p95) : null,
    };
  });
  const complete = results.every((stage) => stage.valid) && r.pending === 0 && !r.failure;
  return {
    schema: 2,
    suite:
      Engine.mode === "client"
        ? "markbench-2-desktop"
        : r.preset === "columns"
          ? "markbench-2-columns"
          : r.preset === "standard"
            ? "markbench-2-micro-held"
            : "markbench-2-micro",
    preset: r.preset,
    mode: Engine.mode,
    complete,
    failure: r.failure,
    elapsed_ms: Profiler.now() - r.started,
    warmup_ticks: r.warmup,
    measured_ticks: r.measured,
    baseline_entities: r.baseline,
    environment: Profiler.latest(),
    memory_before: r.memory,
    memory_after: Profiler.memory(),
    codec_round_trips: r.codecs,
    checksum,
    results,
    score: complete ? geometricMean(results.map((stage) => stage.score)) : null,
    presentation_score: complete
      ? geometricMean(results.map((stage) => stage.presentation_score))
      : null,
    score_note:
      "1000 = p95 within a 60 Hz budget. Compare the same preset, mode, build, resolution and mod set. In-game frame statistics sample the latest frame per tick. Use the desktop trace for all frames and GPU pass timings.",
  };
}
function finish(r: Run): void {
  restore(r);
  // Codec continuations drain before publishing a complete report.
  if (r.pending) {
    r.index = r.stages.length;
    return;
  }
  report = summarize(r);
  run = null;
  Engine.log("info", `MARKBENCH_RESULT ${JSON.stringify(report)}`);
  void File.write("markbench-latest.json", JSON.stringify(report, null, 2)).catch((error) =>
    Engine.log("error", "Markbench report write failed: " + error),
  );
}
function cancel(reason: string): string {
  if (!run) return "Markbench is idle";
  const r = run;
  r.failure = reason;
  cleanup(r);
  restore(r);
  report = summarize(r);
  run = null;
  return `Markbench stopped: ${reason}`;
}
function presets(): string[] {
  return Engine.mode === "client"
    ? ["quick", "standard"]
    : ["quick", "standard", "scripting", "columns"];
}
function start(name: string) {
  if (run) throw new Error("Markbench is already running");

  if (!presets().includes(name)) throw new Error("Choose a preset from " + presets().join(", "));
  if (!Profiler.latest() || !endpoint || (Engine.mode === "client" && !Profiler.latest()?.frame))
    throw new Error("Wait for Markbench ready before running");
  const quick = name === "quick";
  const scripting = name === "scripting" || name === "columns";
  const list = name === "columns" ? columnStages() : scripting ? scriptingStages() : stages(quick);
  const r: Run = {
    preset: name,
    warmup: scripting ? 8 : quick ? (Engine.mode === "client" ? 16 : 4) : 60,
    measured: scripting ? 32 : quick ? (Engine.mode === "client" ? 36 : 12) : 240,
    stages: list,
    index: 0,
    frame: 0,
    setupPart: 0,
    samples: list.map(() => []),
    frames: list.map(() => []),
    scheduled: new Map(),
    roots: [],
    entities: [],
    root: null,
    previousCamera: Engine.mode === "client" ? Engine.getMainCamera() : null,
    previous: Profiler.latest(),
    baseline: Scene.listEntities().length,
    memory: Profiler.memory(),
    started: Profiler.now(),
    lastFrame: 0,
    lastTick: Profiler.now(),
    pending: 0,
    codecs: 0,
    failure: null,
  };
  checksum = 0;
  run = r;
  try {
    if (Engine.mode === "client") {
      Engine.setVsync(false);
      Engine.setFpsCap(null);
    }
    beginStage(r);
  } catch (error) {
    throw new Error(cancel(String(error)));
  }
  return `Markbench ${name} started; ${list.length} stages. Use markbench status or cancel.`;
}
Console.register({
  name: "markbench",
  description: "Deterministic engine stress suite",
  subcommands: [
    {
      name: "run",
      args: [{ name: "preset", type: "string", suggest: presets }],
      handler: ({ preset }) => {
        return start(String(preset ?? "standard"));
      },
    },
    {
      name: "status",
      handler: () =>
        run
          ? `${run.preset}: ${run.stages[run.index]?.id ?? "draining"}, tick ${Math.max(0, run.frame)}/${run.warmup + run.measured}`
          : "Markbench idle",
    },
    { name: "cancel", handler: () => cancel("cancelled") },
    { name: "report", handler: () => (report ? JSON.stringify(report) : "No completed report") },
  ],
});
Engine.on("tick", ({ tick_number }) => {
  const r = run;
  if (!r) return;
  try {
    const now = Profiler.now();
    const interval_ms = now - r.lastTick;
    r.lastTick = now;
    const sample = Profiler.latest();
    if (sample) {
      const scheduled = r.scheduled.get(sample.tick_number);
      if (scheduled) {
        r.samples[scheduled.stage]!.push({
          native: sample as TickTimings,
          interval_ms,
          runtime: Profiler.runtime(),
          workload_ms: scheduled.workload_ms,
        });
        r.scheduled.delete(sample.tick_number);
        if (sample.frame && sample.frame.frame_number !== r.lastFrame) {
          r.frames[scheduled.stage]!.push(sample.frame as NonNullable<TickTimings["frame"]>);
          r.lastFrame = sample.frame.frame_number;
        }
      }
    }
    if (r.failure) {
      Engine.log("error", cancel(r.failure));
      return;
    }
    if (r.index >= r.stages.length) {
      finish(r);
      return;
    }
    const stage = r.stages[r.index]!;
    if (r.setupPart < (stage.setupParts ?? 1)) {
      stage.setup(r.setupPart++);
      return;
    }
    if (r.frame >= r.warmup + r.measured) {
      r.index++;
      beginStage(r);
      return;
    }
    if (r.frame >= 0) {
      const started = Profiler.now();
      stage.step(r.frame);
      if (r.frame >= r.warmup)
        r.scheduled.set(tick_number, { stage: r.index, workload_ms: Profiler.now() - started });
    }
    r.frame++;
  } catch (error) {
    Engine.log("error", cancel(String(error)));
  }
});
