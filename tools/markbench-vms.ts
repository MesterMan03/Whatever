// Run sequentially. Both players write latest.log, and concurrent runs skew tick measurements.
import { spawnSync } from "node:child_process";
import { copyFileSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const output = join(root, "target", "markbench-qa");
const profile = process.env.WHATEVER_TEST_PROFILE ?? "release";
const requested = process.argv.slice(2);
const presets = requested.length ? requested : ["standard", "columns", "scripting"];
if (process.platform !== "darwin" && (process.platform !== "win32" || process.arch !== "x64"))
  throw Error("The JavaScriptCore comparison needs a macOS or Windows x64 player.");
if (presets.some((name) => !["standard", "columns", "scripting"].includes(name)))
  throw Error("Use standard, columns or scripting.");

interface Stage {
  id: string;
  samples: number;
  units_per_tick: number;
  interval_ms: { mean: number };
  native: { scripts_ms: { mean: number }; total_ms: { p95: number } };
}
interface Result {
  suite: string;
  preset: string;
  checksum: number;
  results: Stage[];
}

function run(vm: "wasm" | "jsc-trusted", preset: string): Result {
  console.log(`Running ${preset} on ${vm} (${profile})`);
  const test = spawnSync(process.execPath, ["test", "./tools/tests/markbench.test.ts", "--timeout", "180000"], {
    cwd: root,
    encoding: "utf8",
    env: {
      ...process.env,
      WHATEVER_SCRIPT_VM: vm,
      WHATEVER_TEST_PROFILE: profile,
      WHATEVER_MARKBENCH_PRESET: preset,
    },
  });
  if (test.error) throw test.error;
  if (test.status !== 0) throw Error(test.stdout + test.stderr);
  const latest = join(output, "latest.log");
  const log = readFileSync(latest, "utf8");
  if (log.includes("JavaScriptCore enabled for trusted mods") !== (vm === "jsc-trusted"))
    throw Error(`Unexpected backend for ${vm}`);
  const result = /MARKBENCH_RESULT (.+)/.exec(log);
  if (!result) throw Error("Missing Markbench report");
  const report: Result = JSON.parse(result[1]!);
  if (report.preset !== preset) throw Error("Stale Markbench report");
  copyFileSync(latest, join(output, `compare-${vm}-${preset}.log`));
  return report;
}

const fmt = (n: number) => n.toFixed(2);
const lines = [
  "# Whatever desktop VM comparison",
  "",
  `${process.platform === "darwin" ? "macOS" : "Windows"} ${process.arch}, ${profile}, headless. One run per VM per preset. Times in milliseconds.`,
  "Script time is the mean over measured ticks. Tick p95 includes all simulation work.",
  "TPS uses measured intervals and is capped by the simulation clock.",
  "",
];
for (const preset of presets) {
  const wasm = run("wasm", preset);
  const jsc = run("jsc-trusted", preset);
  if (wasm.suite !== jsc.suite || wasm.checksum !== jsc.checksum || wasm.results.length !== jsc.results.length)
    throw Error(`Unequal workloads or checksums in ${preset}`);
  lines.push(`## ${preset}`, "", `Both runs reported checksum ${wasm.checksum}.`, "",
    "| Stage | Wasm script | JSC script | Speedup | Wasm tick p95 | JSC tick p95 | Wasm TPS | JSC TPS |",
    "|---|---:|---:|---:|---:|---:|---:|---:|");
  const table = wasm.results.map((w, index) => {
    const j = jsc.results[index]!;
    if (w.id !== j.id || w.samples !== j.samples || w.units_per_tick !== j.units_per_tick)
      throw Error(`Unequal stage ${w.id}`);
    const a = w.native.scripts_ms.mean, b = j.native.scripts_ms.mean;
    const gain = b > 0 ? fmt(a / b) + "×" : "n/a";
    const tw = fmt(1000 / w.interval_ms.mean), tj = fmt(1000 / j.interval_ms.mean);
    lines.push(`| ${w.id} | ${fmt(a)} | ${fmt(b)} | ${gain} | ${fmt(w.native.total_ms.p95)} | ${fmt(j.native.total_ms.p95)} | ${tw} | ${tj} |`);
    return { stage: w.id, wasm_ms: fmt(a), jsc_ms: fmt(b), speedup: gain, wasm_tps: tw, jsc_tps: tj };
  });
  console.table(table);
  lines.push("");
}
const file = join(output, "vm-comparison.md");
writeFileSync(file, lines.join("\n"));
console.log(`Saved ${file}`);
