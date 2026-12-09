// Inspect the resolved native player and editor graphs, including transitive features.
import { spawnSync } from "node:child_process";

const host = spawnSync("rustc", ["-vV"], { encoding: "utf8" }).stdout
  ?.match(/^host: (.+)$/m)?.[1]?.trim();
const target = process.argv[2] ?? host;
if (!target) throw Error("Could not determine Rust host target");

const targets = { windows: "dx12", darwin: "metal", linux: "vulkan" };
const expected = Object.entries(targets).find(([os]) => target.split("-").includes(os))?.[1];
if (!expected) throw Error(`Unsupported graphics target ${target}`);

const packages = target.includes("uwp") ? ["whatever-xbox-player"] : ["Whatever", "whatever-editor"];
const result = spawnSync(
  "cargo",
  [
    "tree", "--locked", "--target", target, ...packages.flatMap(name => ["-p", name]),
    "-e", "normal", "--prefix", "none", "--format", "{p} {f}",
  ],
  { encoding: "utf8", maxBuffer: 8 * 1024 * 1024 },
);
if (result.status !== 0) throw Error(result.stderr || "cargo tree failed", { cause: result.error });
const backends = new Set(["dx12", "metal", "vulkan", "gles", "noop"]);
for (const name of ["wgpu-core", "wgpu-hal"]) {
  const rows = result.stdout.split(/\r?\n/).filter(line => line.startsWith(name + " "));
  if (!rows.length) throw Error(`Missing ${name} in the ${target} dependency graph`);
  for (const row of rows) {
    const active = row.trim().split(/\s+/)[2]?.split(",").filter(feature => backends.has(feature));
    if (active?.length !== 1 || active[0] !== expected) {
      throw Error(`Unexpected backends for ${target}: ${row}`);
    }
  }
}
console.log(`${target}: ${expected}`);
