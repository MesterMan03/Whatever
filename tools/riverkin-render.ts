// Record the actual desktop renderer with an identical initial population.
// Override WHATEVER_TEST_PLAYER to compare release builds.
import { cpSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync, readdirSync } from "node:fs";
import { resolve, join } from "node:path";
import { text } from "node:stream/consumers";
import { nativeBinary } from "./tests/native.ts";
import { spawnCaptured } from "./process.ts";

const base = resolve("target", "riverkin");
mkdirSync(base, { recursive: true });
const run = mkdtempSync(join(base, "render-"));
console.log("Captures", run);
const baseline = process.env.WHATEVER_RIVERKIN_BASELINE;
const sourceGame = resolve(process.env.WHATEVER_RIVERKIN_PROJECT ?? "games/riverkin");
const meta = Bun.TOML.parse(readFileSync(join(sourceGame, "mods/core/meta.toml"), "utf8")) as {
  game: { tick_rate: number };
};
const hz = meta.game.tick_rate;
const seconds = 6;
const pools = process.argv.includes("--pools");
const full = process.argv.includes("--full");
const stress = full || pools || process.argv.includes("--stress");
const camps = full ? 600 : 240;
// Staging is per tick. Time warm-up and the moving sample in seconds so
// changing the game's tick rate does not change the measured duration.
const unpause = full ? 840 : stress ? 355 : 180;
const start = unpause + 2 * hz + 1;
const stop = start + seconds * hz;
const cases = pools
  ? ["6", "12", "20", "auto"]
  : stress
    ? ["auto"]
    : baseline
      ? ["original", "individual", "instanced"]
      : ["individual", "instanced"];
const results = [];
for (const name of cases) {
  const dir = join(run, name);
  const project = join(dir, "game");
  mkdirSync(project, { recursive: true });
  for (const file of ["mods", "branding", "whatever.wproject"])
    cpSync(join(sourceGame, file), join(project, file), { recursive: true });
  const script = join(project, "mods/core/scripts/client.ts");
  const source = readFileSync(script, "utf8");
  const marker = /view\.ui\(world,\s*ui,\s*cell\);/;
  if (!marker.test(source)) throw Error("Missing UI hook");
  writeFileSync(
    script,
    source.replace(
      marker,
      `$&
    if(prior?.tickNumber===2){
      Engine.setVsync(false);Engine.setFpsCap(120);
      ui.paused=true;
      if(${stress})view.overview();
      else for(let i=0;i<8;i++)button(6);
    }
    const n=prior?.tickNumber??0;
    if(${stress}&&n>2&&n<=${camps + 2}){world.seedCamp();changed=true;}
    if(n===${unpause}){
      if (view.loading) throw Error("Sprite staging incomplete");
      ui.paused=false;
      Engine.log("info","RIVER_POPULATION "+world.people.size+" "+world.things.size);
    }
    if(n===${start - 1}||n===${stop - 1}) Engine.log("info","RIVER_CLOCK "+world.clock+" "+Profiler.now());
    if(n===${stop + Math.ceil(hz / 2)})Window.close();
  `,
    ),
  );
  const env: NodeJS.ProcessEnv = {
    ...process.env,
    WHATEVER_BACKGROUND_TEST: "1",
    WHATEVER_PROFILE_DIR: join(dir, "capture"),
    WHATEVER_PROFILE_FRAMES: "1800",
    RUST_LOG: "whatever_engine=info,Whatever=info",
    WHATEVER_TEST_STORAGE: dir,
    LOCALAPPDATA: dir,
    APPDATA: dir,
  };
  if (pools) {
    if (name === "auto") delete env.WHATEVER_ORCHESTRA_LIMIT;
    else env.WHATEVER_ORCHESTRA_LIMIT = name;
  }
  if (name === "individual") env.WHATEVER_DISABLE_INSTANCING = "1";
  else delete env.WHATEVER_DISABLE_INSTANCING;
  const child = spawnCaptured(
    [
      name === "original" ? resolve(baseline!) : nativeBinary("Whatever"),
      "--mode",
      "client",
      "--project",
      project,
    ],
    { cwd: dir, env, timeout: 85000 },
  );
  const [code, log, err] = await Promise.all([
    child.exited,
    text(child.stdout),
    text(child.stderr),
  ]);
  writeFileSync(join(dir, "client.log"), log + err);
  if (code !== 0 || /ERROR|fallback/.test(log + err)) throw Error((log + err).slice(-1600));
  const file = readdirSync(env.WHATEVER_PROFILE_DIR!, { recursive: true }).find(
    (f): f is string => typeof f === "string" && f.endsWith("capture.json"),
  );
  if (!file) throw Error("Missing frame capture");
  const data = JSON.parse(readFileSync(join(env.WHATEVER_PROFILE_DIR!, file), "utf8"));
  // Measure moving, fully spawned agents. Initialization and paused frames
  // would otherwise dominate the fast end of the distribution.
  const frames = data.frames.filter((f: { tick: number }) => f.tick >= start && f.tick < stop);
  const ticks = data.ticks.filter((t: { number: number }) => t.number >= start && t.number < stop);
  const clock = [...log.matchAll(/RIVER_CLOCK ([\d.]+) ([\d.]+)/g)].map((m) => ({
    simulation: Number(m[1]),
    wall: Number(m[2]),
  }));
  if (
    ticks.length !== seconds * hz ||
    clock.length !== 2 ||
    ticks.some((t: { rate: number }) => Math.round(t.rate) !== hz)
  )
    throw Error("Incomplete simulation interval");
  function stats(series: number[]) {
    if (series.length < 60 || !series.every(Number.isFinite))
      throw Error("Missing frame or timing data");
    series.sort((a, b) => a - b);
    return [0.5, 0.95].map((p) => Number(series[Math.ceil(series.length * p) - 1].toFixed(3)));
  }
  const time = (key: string) =>
    stats(frames.map((f: { timing: Record<string, number> }) => f.timing[key]));
  const span = (key: string) =>
    stats(
      frames.map(
        (f: { spans: { name: string; ms: number }[] }) => f.spans.find((s) => s.name === key)?.ms,
      ),
    );
  type Report = { musicians: number; peak: number; busyMs: number; elapsedMs: number };
  const reports: Report[] = ticks.flatMap((t: { scripts: { orchestra?: Report[] }[] }) =>
    t.scripts.flatMap((s) => s.orchestra ?? []),
  );
  if (!reports.length) throw Error("Missing Orchestra samples");
  const elapsed = reports.map((r) => r.elapsedMs).sort((a, b) => a - b);
  const result = {
    name,
    hz,
    seconds,
    simulatedSeconds: clock[1].simulation - clock[0].simulation,
    wallSeconds: Number(((clock[1].wall - clock[0].wall) / 1000).toFixed(3)),
    tickCpuMsPerSecond: Math.round(
      ticks.reduce((sum: number, t: { ms: number }) => sum + t.ms, 0) / seconds,
    ),
    workerBusyMsPerSecond: Math.round(reports.reduce((sum, r) => sum + r.busyMs, 0) / seconds),
    missedTickBudgets: ticks.filter((t: { ms: number }) => t.ms > 1000 / hz).length,
    population: log.match(/RIVER_POPULATION (\d+ \d+)/)?.[1],
    frames: frames.length,
    musicians: reports[0].musicians,
    peak: Math.max(...reports.map((r) => r.peak)),
    batches: reports.length,
    medianGraphMs: Number(elapsed[Math.floor((elapsed.length - 1) / 2)].toFixed(2)),
    residentMiB: stats(
      frames.map(
        (f: { counters: { memory: { resident: number } } }) => f.counters.memory.resident / 1048576,
      ),
    ),
    draws: time("draw_calls"),
    unbatched: time("unbatched_draw_calls"),
    poses: span("Entity poses"),
    main: span("Main view"),
    render: time("cpu_ms"),
    frame: time("frame_ms"),
    tick: stats(ticks.map((t: { ms: number }) => t.ms)),
  };
  console.log("Median and p95", result);
  if (
    result.unbatched[0] < (full ? 14000 : stress ? 5000 : 1800) ||
    (full && !result.population?.startsWith("6000 ")) ||
    ((stress || name === "instanced") && result.draws[0] > 50)
  )
    throw Error("Unexpected sprite counts");
  results.push(result);
}
writeFileSync(join(run, "summary.json"), JSON.stringify(results, null, 2));
