import { test, expect } from "bun:test";
import { summarizeTrace } from "../markbench-trace.ts";
import { distribution } from "../../games/test/mods/markbench/scripts/scoring.ts";

const stats = distribution([4, 5, 6]);
const stage = {
  id: "fixture",
  samples: 3,
  first_tick: 10,
  last_tick: 12,
  units_per_tick: 1,
  expected_draws: 8,
  interval_ms: stats,
  native: { total_ms: stats },
};
const frame = (n: number, tick: number, ms: number) =>
  `frame,${n},${tick},${ms},0,0,0,0,2,0,0,8,1280,720,0,0,3,1.25`;
const csv = [
  frame(1, 9, 500),
  frame(2, 10, 90),
  frame(3, 10, 3),
  frame(4, 10, 4),
  frame(5, 11, 8),
  frame(6, 12, 100),
  frame(7, 13, 300),
].join("\n");

test("desktop trace keeps every interior frame and joins late GPU samples to source frames", () => {
  const result = summarizeTrace(csv + "\ngpu,6,40\ngpu,5,2\ngpu,3,1", [stage]);
  const s = result.stages[0]!;
  expect(s.frame_ms).toEqual(distribution([3, 4, 8]));
  expect(s.gpu_ms).toEqual(distribution([1, 2]));
  expect(s.displayed_ticks).toBe(2);
  expect(s.other_encode_ms.mean).toBe(0.75);
  expect(summarizeTrace(csv, [stage]).stages[0]!.gpu_ms.mean).toBeNull();
});
test("pass boundaries and camera samples never count as additional frames", () => {
  const withStages = csv + "\ngpu,3,2\npasses,3,1,0.75,0.25\nview,3,10,-1,2,3";
  expect(summarizeTrace(withStages, [stage])).toEqual(summarizeTrace(csv + "\ngpu,3,2", [stage]));
  for (const invalid of ["passes,3,1,2", "passes,3,1,-1,2", "passes,3,NaN,1,2"]) {
    expect(() => summarizeTrace(csv + "\n" + invalid, [stage])).toThrow();
  }
});
test("desktop trace rejects missing frames, wrong draws, resizing, capped presentation and bad samples", () => {
  for (const broken of [
    "",
    csv.replace("frame,4,", "frame,7,"),
    csv.replaceAll(",8,1280", ",7,1280"),
    csv.replaceAll("720,0,0", "720,1,0"),
    csv.replaceAll("720,0,0", "720,0,60"),
    csv.replace("frame,4,10,4", "frame,4,10,NaN"),
    csv.replace(frame(5, 11, 8), frame(5, 11, 8).replace("1280", "640")),
  ]) {
    expect(() => summarizeTrace(broken, [stage])).toThrow();
  }
});

test("instancing reduces submissions without reducing the expected draw items", () => {
  const packed = csv
    .split("\n")
    .map((line) => line.replace(",8,1280", ",2,1280") + ",8")
    .join("\n");
  const s = summarizeTrace(packed, [stage]).stages[0]!;
  expect(s.saved_draws.mean).toBe(6);
  expect(s.draw_calls.mean).toBe(2);
  expect(s.unbatched_draw_calls.mean).toBe(8);
  expect(() => summarizeTrace(packed.replaceAll(",2,1280", ",9,1280"), [stage])).toThrow();
});
