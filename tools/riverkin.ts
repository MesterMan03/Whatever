import { nativeBinary } from "./tests/native.ts";
import { spawnCaptured } from "./process.ts";
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { text } from "node:stream/consumers";

const dir = resolve("target", "riverkin");
mkdirSync(dir, { recursive: true });
const child = spawnCaptured(
  [nativeBinary("Whatever"), "--mode", "server", "--project", resolve("games/riverkin")],
  {
    cwd: dir,
    env: { ...process.env, RUST_LOG: "whatever_engine=info" },
    timeout: 120000,
  },
);
let output = "",
  stop = false;
const errors = text(child.stderr);
for await (const chunk of child.stdout) {
  output += chunk.toString().replace(/\x1b\[[0-9;]*m/g, "");
  if (
    !stop &&
    /RIVER_(COMPLETE|FAILED)|mod execution failed|ERROR|Tick handler failed/.test(output)
  ) {
    stop = true;
    child.stdin.write("quit\n");
  }
}
const code = await child.exited;
const log = output + (await errors);
writeFileSync(resolve(dir, "benchmark.log"), log);
if (code !== 0 || !output.includes("RIVER_COMPLETE")) throw Error(log.slice(-1600));
const rows = [...output.matchAll(/RIVER_PAIR (\{[^\n]*?\})/g)].map((m) => JSON.parse(m[1]!));
for (const people of [100, 400, 800]) {
  const group = rows.filter((r) => r.people === people);
  if (group.length !== 24) throw Error("Short benchmark");
  const median = (key: string) => {
    const v = group.map((r) => r[key]).sort((a, b) => a - b);
    return (v[11] + v[12]) / 2;
  };
  console.log(
    people,
    "people · 24 identical pairs · median ms",
    Object.fromEntries(
      ["agents", "inline", "main", "graph", "wall", "peak"].map((key) => [key, median(key)]),
    ),
  );
}
writeFileSync(resolve(dir, "pairs.json"), JSON.stringify(rows, null, 2));
