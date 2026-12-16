// A controlled desktop run. Replay the same keys in new release players,
// change one mode toggle and sample the engine's completed tick metrics.
import { cpSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { resolve, join } from "node:path";
import { text } from "node:stream/consumers";
import { nativeBinary } from "./tests/native.ts";
import { spawnCaptured } from "./process.ts";
import { dt } from "../games/riverkin/mods/core/scripts/world.ts";

const base = resolve("target", "riverkin");
mkdirSync(base, { recursive: true });
const run = mkdtempSync(join(base, "client-"));
console.log("Replays", run);
const output = [];
const meta = Bun.TOML.parse(readFileSync("games/riverkin/mods/core/meta.toml", "utf8")) as {
  game: { tick_rate: number };
};
const hz = meta.game.tick_rate;
const interval = hz * dt;
if (!Number.isInteger(interval)) throw Error("Replay requires whole ticks per world step");
const steps = 40;
const ticks = steps * interval;
const groups = 8;
const setup = 2 + groups * 2 + 140;
for (const mode of ["parallel", "inline"]) {
  const dir = join(run, mode);
  const project = join(dir, "game");
  mkdirSync(project, { recursive: true });
  for (const file of ["mods", "branding", "whatever.wproject"])
    cpSync(resolve("games/riverkin", file), join(project, file), { recursive: true });
  const script = join(project, "mods/core/scripts/client.ts");
  const source = readFileSync(script, "utf8");
  const marker = /view\.ui\(world,\s*ui,\s*cell\);/;
  if (!marker.test(source)) throw Error("Missing UI hook");
  writeFileSync(
    script,
    source.replace(
      marker,
      `$&
    const elapsed=(prior?.tickNumber??0)+1-${setup};
    if(elapsed>0 && elapsed<=${ticks} && world.step!==Math.floor(elapsed/${interval}))
      throw Error("Simulation step missed its replay tick "+elapsed);
    if(prior?.tickNumber===${setup + ticks}){
      let digest=0;
      for(const p of world.people.values()){
        digest=(Math.imul(digest,31)+p.id+p.pos*17+p.action+Math.round(p.health))>>>0;
      }
      Engine.log("info","RIVER_END "+[ui.mode,world.people.size,world.things.size,world.step,digest].join(" "));
    }
  `,
    ) +
      `
  const samples:number[]=[];
  Engine.on("tick",()=>{
    const sample=Profiler.latest();
    if(sample&&sample.tickNumber>${setup}&&sample.tickNumber<=${setup + ticks}){
      samples.push(sample.totalMs);
      if(samples.length===100||sample.tickNumber===${setup + ticks}){
        Engine.log("info","RIVER_TICKS "+JSON.stringify(samples));
        samples.length=0;
      }
    }
  });`,
  );
  const child = spawnCaptured(
    [nativeBinary("Whatever"), "--mode", "client", "--project", project],
    {
      cwd: dir,
      env: {
        ...process.env,
        WHATEVER_BACKGROUND_TEST: "1",
        WHATEVER_STEP_INPUT: "1",
        RUST_LOG: "whatever_engine=info,Whatever=info",
        WHATEVER_TEST_STORAGE: dir,
        LOCALAPPDATA: dir,
        APPDATA: dir,
      },
      timeout: 150000,
    },
  );
  const err = text(child.stderr);
  let log = "",
    stage = 0;
  const step = (ticks: number, keys: string[] = [], done?: number) =>
    child.stdin.write(JSON.stringify({ ticks, keys, done }) + "\n");
  for await (const data of child.stdout) {
    log += data.toString().replace(/\x1b\[[0-9;]*m/g, "");
    if (stage === 0 && log.includes("STEP_RATE")) {
      stage = 1;
      step(1, mode === "inline" ? ["Space", "KeyO"] : ["Space"]);
      step(1);
      for (let i = 0; i < groups; i++) {
        step(1, ["KeyG"]);
        step(1);
      }
      step(140, [], 1);
    }
    if (stage === 1 && log.includes("STEP_FINISHED 1")) {
      stage = 2;
      await Bun.sleep(800);
      // Input stepping runs faster than real time. Allow workers to finish
      // between quanta in both modes. These gaps are outside tick timing.
      step(1, ["Space"]);
      // Each planning batch starts one tick after the corresponding world step.
      step(interval, [], 100);
    }
    if (stage >= 2 && stage < 2 + steps && log.includes("STEP_FINISHED " + (98 + stage))) {
      stage++;
      await Bun.sleep(180);
      if (stage === 2 + steps) step(1, [], 200);
      else step(interval, [], 98 + stage);
    }
    if (stage === 2 + steps && log.includes("STEP_FINISHED 200")) {
      stage = 1000;
      step(1, ["KeyO"]);
      step(60, [], 3);
    }
    if (stage === 1000 && log.includes("STEP_FINISHED 3")) {
      stage = 1001;
      child.stdin.end();
    }
  }
  const code = await child.exited;
  log += await err;
  writeFileSync(join(dir, "client.log"), log);
  const samples: number[] = [...log.matchAll(/RIVER_TICKS (\[[^\]]+\])/g)].flatMap((m) =>
    JSON.parse(m[1]!),
  );
  const result = log.match(/RIVER_END (\w+) (\d+ \d+ \d+ \d+)/);
  if (
    code !== 0 ||
    result?.[1] !== mode ||
    samples.length !== ticks ||
    Number(result[2].split(" ")[2]) !== steps ||
    /ERROR|fallback/.test(log) ||
    !log.includes(
      "RIVER_MODE " + (mode === "parallel" ? "inline" : "parallel") + " people=" + groups * 100,
    )
  )
    throw Error(log.slice(-1600));
  const sorted = samples.slice().sort((a, b) => a - b);
  const updates = samples.filter((_, i) => i % interval === interval - 1).sort((a, b) => a - b);
  const stats = {
    mode,
    end: result[2],
    ticks,
    hz,
    seconds: ticks / hz,
    over: sorted.filter((n) => n > 1000 / hz).length,
    median: (sorted[ticks / 2] + sorted[ticks / 2 - 1]) / 2,
    worldTickMs: (updates[steps / 2 - 1] + updates[steps / 2]) / 2,
    p95: sorted[ticks * 0.95 - 1],
    max: sorted.at(-1),
    simulationMs: sorted.reduce((a, b) => a + b, 0),
  };
  console.log(stats);
  output.push({ ...stats, samples });
}
writeFileSync(join(run, "summary.json"), JSON.stringify(output, null, 2));
if (output[0]!.end !== output[1]!.end)
  throw Error("Different final state. Check for late decisions in the stepped replay.");
