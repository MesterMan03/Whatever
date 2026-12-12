import {
  cpSync,
  mkdtempSync,
  mkdirSync,
  appendFileSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { text } from "node:stream/consumers";
import { spawnCaptured } from "./process.ts";
import { summarizeTrace } from "./markbench-trace.ts";

const disableInstancing =
  process.argv.includes("--no-instancing") || process.env.WHATEVER_DISABLE_INSTANCING !== undefined;
const preset = process.argv.slice(2).find((arg) => arg !== "--no-instancing") ?? "standard";
if (!["standard", "quick"].includes(preset)) throw Error("Use bun run markbench [quick|standard]");
process.env.WHATEVER_TEST_PROFILE ??= "release";
const { nativeBinary } = await import("./tests/native.ts");
const binary = nativeBinary("Whatever");
if (!(await Bun.file(binary).exists()))
  throw Error("Build the player first with bun run build:native --release --runtime-only");
// Identify the player, engine and embedded VM (including the SDK) in archived runs.
const builds: Record<string, string> = {};
for (const path of [
  binary,
  ...["whatever_engine", "whatever_script_vm"].flatMap((lib) =>
    [`${lib}.dll`, `lib${lib}.so`, `lib${lib}.dylib`].map((name) => join(dirname(binary), name)),
  ),
]) {
  const file = Bun.file(path);
  if (await file.exists())
    builds[basename(path)] = new Bun.CryptoHasher("sha256")
      .update(await file.arrayBuffer())
      .digest("hex");
}
const root = resolve(import.meta.dirname, "..");
const output = join(root, "target", "markbench", new Date().toISOString().replaceAll(":", "-"));
mkdirSync(output, { recursive: true });
console.log("Recording to", output);
const directory = mkdtempSync(join(tmpdir(), "whatever-desktop-"));
const mods = join(directory, "mods");
const trace = join(output, "frames.csv");
try {
  for (const id of ["core", "markbench"]) {
    cpSync(join(root, "games/test/mods", id), join(mods, id), { recursive: true });
  }
  // Start only the isolated copy. Wait for a real surface before saving display settings.
  appendFileSync(
    join(mods, "markbench/scripts/index.ts"),
    `
    import { Window } from "@whatever-engine/api";
    let launched = false;
    Engine.on("init", () => { Window.setSize(1280,720); Window.setTitle("Whatever | Markbench"); });
    Engine.on("tick", () => {
      if (!launched && endpoint && Profiler.latest()?.frame?.width === 1280 && Profiler.latest()?.frame?.height === 720) {
        launched = true;
        start("${preset}");
      }
    });
  `,
  );
  const child = spawnCaptured([binary, "--mode", "client", "--mods", mods], {
    cwd: directory,
    env: {
      ...process.env,
      RUST_LOG: "whatever_engine=info,Whatever=info",
      WHATEVER_FRAME_TRACE: trace,
      ...(disableInstancing ? { WHATEVER_DISABLE_INSTANCING: "1" } : {}),
    },
    timeout: 120000,
  });
  const errors = text(child.stderr);
  let log = "";
  let report;
  try {
    let pending = "";
    child.stdout.setEncoding("utf8");
    for await (const chunk of child.stdout) {
      log += chunk;
      pending += chunk;
      const lines = pending.split(/\r?\n/);
      pending = lines.pop()!;
      for (const line of lines) {
        if (line.includes("Markbench stage")) console.log(line);
        if (
          /Markbench stopped:|mod (execution|initialization) failed|mod init callback failed/.test(
            line,
          )
        )
          throw Error(line);
        const marker = "MARKBENCH_RESULT ";
        const offset = line.indexOf(marker);
        if (offset >= 0) {
          report = JSON.parse(line.slice(offset + marker.length));
          break;
        }
      }
      if (report) {
        // Let the player present the cleanup snapshot and retire in-flight queries.
        // The simulation emits the report before the render thread catches up.
        const end = report.results.at(-1)?.last_tick;
        for (let attempt = 0; attempt < 50 && end; attempt++) {
          await Bun.sleep(20);
          const lines = readFileSync(trace, "utf8").split("\n");
          const latest = lines.findLast((line) => line.startsWith("frame,"));
          if (latest && Number(latest.split(",")[2]) > end) break;
        }
        break;
      }
    }
  } finally {
    if (child.exitCode === null) child.kill();
    await child.exited;
    writeFileSync(join(output, "player.log"), log + (await errors));
  }
  if (
    !report?.complete ||
    report.suite !== "markbench-2-desktop" ||
    report.results.length !== 2 ||
    report.environment.hosts !== 1 ||
    report.baseline_entities !== 0 ||
    report.results.map((s: { id: string }) => s.id).join(",") !== "orrery,cascade"
  )
    throw Error("Incomplete desktop run. See player.log in " + output);
  // Stopping the isolated child can interrupt its final CSV write. Discard only
  // an unterminated tail. The parser still requires complete measurement windows.
  const raw = readFileSync(trace, "utf8");
  const csv = raw.slice(0, raw.lastIndexOf("\n") + 1);
  if (csv.length !== raw.length) writeFileSync(trace, csv);
  const summary = summarizeTrace(csv, report.results);
  if (summary.resolution !== "1280x720") throw Error("Unexpected viewport " + summary.resolution);
  if (report.environment.frame.unbatched_draw_calls !== undefined) {
    for (const stage of summary.stages) {
      if (disableInstancing ? stage.saved_draws.max !== 0 : !(stage.saved_draws.mean! > 0)) {
        throw Error("Unexpected instancing result for " + stage.id);
      }
    }
  }
  writeFileSync(
    join(output, "report.json"),
    JSON.stringify(
      {
        ...report,
        binary_sha256: builds,
        instancing:
          !disableInstancing && report.environment.frame.unbatched_draw_calls !== undefined,
        trace: summary,
      },
      null,
      2,
    ),
  );
  console.log(report.environment.frame.adapter, report.environment.build, preset);
  const ms = (n: number | null) => n?.toFixed(3) ?? "n/a";
  console.table(
    summary.stages.map((s) => ({
      scene: s.id,
      frames: s.frame_ms.count,
      draws: s.draw_calls.mean?.toFixed(0),
      items: s.unbatched_draw_calls.mean,
      fps: s.fps.toFixed(1),
      tps: s.tps?.toFixed(1),
      tick95: ms(s.native.total_ms.p95),
      frame95: ms(s.frame_ms.p95),
      gpu95: ms(s.gpu_ms.p95),
      acquire: ms(s.acquire_ms.mean),
      receive: ms(s.receive_ms.mean),
      motion: ms(s.motion_ms.mean),
      sync: ms(s.sync_ms.mean),
      upload: ms(s.mesh_upload_ms.mean),
      encodeRest: ms(s.other_encode_ms.mean),
      submit: ms(s.submit_ms.mean),
      present: ms(s.present_ms.mean),
    })),
  );
} finally {
  rmSync(directory, { recursive: true, force: true });
}
