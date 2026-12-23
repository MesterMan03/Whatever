import { text } from "node:stream/consumers";
import { spawnCaptured } from "../process.ts";
import { nativeBinary } from "./native.ts";
import { test, expect } from "bun:test";
import { mkdtempSync, mkdirSync, writeFileSync, cpSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";
import { tmpdir } from "node:os";
const repository = resolve(import.meta.dirname, "../..");
const binary = nativeBinary("Whatever");
test("Markbench runs every headless workload, produces native timings and a complete score", async () => {
  const directory = mkdtempSync(join(tmpdir(), "whatever-markbench-"));
  mkdirSync(join(directory, "mods/core"), { recursive: true });
  writeFileSync(join(directory, "mods/core/mod.toml"), '[game]\nid="markbench"\n[mod]\nid="core"\nname="Core"\nversion="1.0.0"\n');
  cpSync(join(repository, "games/test/mods/markbench"), join(directory, "mods/markbench"), { recursive: true });
  const preset = process.env.WHATEVER_MARKBENCH_PRESET ?? "quick";
  const child = spawnCaptured([binary, "--mode", "server", "--mods", join(directory, "mods")], { cwd: directory, env: { ...process.env, WHATEVER_BACKGROUND_TEST: "1", WHATEVER_TEST_STORAGE: join(directory, "profile"), RUST_LOG: "whatever_engine=info", PATH: "" }, timeout: 180_000 });
  let stdout = "", started = false, stopped = false;
  const read = (async () => {
    for await (const bytes of child.stdout) {
      stdout += new TextDecoder().decode(bytes);
      if (!started && stdout.includes("Markbench ready:")) { started = true; child.stdin.write(`markbench run ${preset}\n`); }
      if (!stopped && (stdout.includes("MARKBENCH_RESULT") || stdout.includes("Markbench stopped:") || stdout.includes("mod execution failed") || stdout.includes("mod initialization failed") || stdout.includes("Wait for Markbench ready"))) { stopped = true; child.stdin.write("quit\n"); }
    }
  })();
  try {
    const [code, stderr] = await Promise.all([child.exited, text(child.stderr), read]);
    if (code !== 0 || !stopped || !stdout.includes("MARKBENCH_RESULT")) throw new Error(`Markbench failed (${code})\n${stdout}\n${stderr}`);
    const line = stdout.split(/\r?\n/).find(line => line.includes("MARKBENCH_RESULT"))!;
    const report = JSON.parse(line.slice(line.indexOf("MARKBENCH_RESULT ") + "MARKBENCH_RESULT ".length));
    expect(report.complete).toBe(true);
    expect(report.preset).toBe(preset);
    const scripting = preset === "scripting" || preset === "columns";
    const samples = scripting ? 32 : preset === "quick" ? 12 : 240;
    if (scripting) {
      expect(report.warmup_ticks).toBe(8);
      expect(report.results.map((s: any) => s.id)).toEqual(preset === "columns" ? [
        "held_field_reads", "column_reads", "column_writes",
      ] : [
        "passive", "field_reads", "field_writes_1", "field_writes_8", "field_writes_128",
        "draft_writes", "counter_ticks", "replace_eight", "move_then_read",
        "positions_individual", "positions_batched",
      ]);
      console.table(report.results.map((s: any) => ({
        stage: s.id, units: s.units_per_tick, mean_ms: s.native.scripts_ms.mean,
        p95_ms: s.native.scripts_ms.p95, workload_ms: s.workload_ms.mean,
      })));
    } else {
      expect(report.results).toHaveLength(8);
      const standard = preset === "standard";
      expect(report.suite).toBe(standard ? "markbench-2-micro-held" : "markbench-2-micro");
      expect(report.results[0].id).toBe(standard ? "held_field_reads" : "snapshot_reads");
      expect(report.results[0].units_per_tick).toBe(8 * (standard ? 2048 : 64));
      expect(report.warmup_ticks).toBe(standard ? 60 : 4);
      expect(report.codec_round_trips).toBeGreaterThan(0);
    }
    expect(report.results.every((stage: any) => stage.valid && stage.samples === samples)).toBe(true);
    expect(report.score).toBeGreaterThan(0);
    expect(report.presentation_score).toBeNull();
    expect(report.environment.hosts).toBe(1);
    expect(report.environment.frame).toBeNull();
    expect(report.results.every((stage: any) => !("snapshot_bytes" in stage.native))).toBe(true);
    expect(stdout).not.toContain("failed:");
    console.log(`Markbench ${preset}: score ${report.score.toFixed(1)}, ${report.results.length} stages, ${report.elapsed_ms.toFixed(0)} ms`);
  } finally {
    mkdirSync(join(repository,"target/markbench-qa"),{recursive:true});
    writeFileSync(join(repository,"target/markbench-qa/latest.log"),stdout);
    if (child.exitCode === null) { child.kill(); await child.exited; }
    rmSync(directory, { recursive: true, force: true });
  }
}, 180_000);
