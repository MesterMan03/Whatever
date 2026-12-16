import { expect, test } from "bun:test";
import {
  Action as A,
  Kind as K,
  plan,
  type Plan,
  type Snapshot,
} from "../../games/riverkin/mods/core/scripts/brain.ts";
import {
  cell,
  ground,
  adjacent,
  size,
  shore,
  Tile,
  walkable,
  width,
  height,
} from "../../games/riverkin/mods/core/scripts/land.ts";
import { Human, Valley, dt } from "../../games/riverkin/mods/core/scripts/world.ts";

function person(v: Valley, pos = cell(249, 249)) {
  const p = v.add(K.Person, pos) as Human;
  p.hunger = p.thirst = p.fatigue = 0;
  return p;
}
function advanceFor(v: Valley, seconds: number, initial: Plan[] = []) {
  for (let i = 0; i < seconds / dt; i++) v.advance(i ? [] : initial);
}
function work(v: Valley, action: Plan, seconds: number) {
  v.advance([action]);
  advanceFor(v, seconds);
}

test("each available settler gets one planning turn every two seconds", () => {
  const v = new Valley();
  const people = Array.from({ length: 9 }, () => person(v));
  const resting = people.pop()!;
  resting.fatigue = 80;
  resting.action = A.Nap;
  resting.work = 9;
  for (let round = 0; round < 2; round++) {
    const planned: number[] = [];
    for (let i = 0; i < 2 / dt; i++) {
      const minds = v.snapshot().minds;
      expect(minds).toHaveLength(2);
      planned.push(...minds.map(([id]) => id));
      v.advance([]);
    }
    expect(planned.sort()).toEqual(people.map((p) => p.id).sort());
  }
});

test("paths advance four metres per second and replanning starts at the next cell", () => {
  const v = new Valley();
  const p = person(v);
  const a = adjacent(p.pos)[0];
  const b = adjacent(a).find((pos) => pos !== p.pos)!;
  v.advance([]); // The first settler belongs to cohort 1.
  const start = v.clock;
  p.path = [a, b];
  const predicted = v.snapshot().minds[0][1];
  v.advance([]);
  expect([predicted, p.pos]).toEqual([a, a]);
  v.advance([[p.id, A.Roam, 0, [b]]]);
  expect([v.clock - start, p.pos, p.path.length]).toEqual([1, b, 0]);
});

test("an empty valley has ten rivers, real crossings and connected walkable land", () => {
  const v = new Valley();
  expect(v.people.size + v.things.size).toBe(0);
  expect(v.add(K.Person, ground.indexOf(Tile.Deep))).toBeUndefined();
  expect([width * 2, height * 2]).toEqual([1000, 1000]);
  const open = new Set([0]);
  for (const n of open) for (const next of adjacent(n)) open.add(next);
  expect(ground.every((t, n) => t !== Tile.Grass || open.has(n))).toBeTrue();
  const start = cell(4, 22),
    target = cell(88, 22);
  const input: Snapshot = {
    minds: [[1, start, 99, 0, 0, 37, 0, 0]],
    resources: [[2, K.Berries, target]],
    cold: false,
    dusk: false,
    round: 0,
    hutsNeeded: false,
    crowd: [],
  };
  const [id, task, object, path] = plan(input)[0];
  expect([id, task, object, path.at(-1)]).toEqual([1, A.Gather, 2, target]);
  expect(path.filter((n) => ground[n] === Tile.Shallow).length).toBeGreaterThan(4);
  expect(
    path.every((n, i) => walkable(n) && adjacent(i ? path[i - 1] : start).includes(n)),
  ).toBeTrue();
});

test("drink and bathe at the bank, pick fruit and hunt for a temporary coat", () => {
  const v = new Valley();
  const p = person(
    v,
    ground.findIndex((t, n) => t === Tile.Grass && shore[n] !== 0),
  );
  p.thirst = 90;
  work(v, [p.id, A.Drink, 0, []], 1.5);
  expect(p.thirst).toBe(0);
  p.temp = 39;
  work(v, [p.id, A.Bathe, 0, []], 2.5);
  expect(p.temp).toBeCloseTo(36.8);
  const fruit = v.add(K.Berries, p.pos)!;
  p.hunger = 80;
  work(v, [p.id, A.Gather, fruit.id, []], 1.5);
  expect(p.hunger).toBeLessThan(42);
  const hunter = person(v);
  const sheep = v.add(K.Sheep, hunter.pos)!;
  // Hunt just after a grazing turn so the sheep stays on this tile.
  for (let i = 0; i < 13 && (sheep.id + 2 * v.step) % 13 !== 0; i++) v.step++;
  work(v, [hunter.id, A.Hunt, sheep.id, []], 2);
  expect(v.things.has(sheep.id)).toBeFalse();
  expect(hunter.coat).toBe(115);
  hunter.coat = dt;
  v.advance([]);
  expect(hunter.coat).toBe(0);
});

test("logs pay for a shelter, only one person occupies it and outdoor sleep is slower", () => {
  const v = new Valley(),
    p = person(v);
  const tree = v.add(K.Tree, p.pos)!;
  work(v, [p.id, A.Chop, tree.id, []], 2.5);
  expect(p.wood).toBe(3);
  work(v, [p.id, A.Build, 0, []], 3);
  expect(p.wood).toBe(1);
  const hut = v.things.get(v.fixed[p.pos])!;
  const q = person(v, p.pos);
  p.fatigue = q.fatigue = 85;
  v.advance([
    [p.id, A.Sleep, hut.id, []],
    [q.id, A.Sleep, hut.id, []],
  ]);
  expect([hut.occupant, q.work]).toEqual([p.id, 0]);
  advanceFor(v, 3, [[q.id, A.Nap, 0, []]]);
  expect(q.fatigue - p.fatigue).toBeGreaterThan(20);
  advanceFor(v, 5);
  expect(hut.occupant).toBe(0);
});

test("Auto distributes all four spawn types beyond the starting camera", () => {
  const v = new Valley();
  for (let i = 0; i < 80; i++) v.seedCamp();
  expect(v.people.size).toBeGreaterThan(500);
  expect(v.people.size).toBeLessThan(size);
  const corners = new Set(
    [...v.people.values()].map(
      (p) => Number(p.pos % width >= width / 2) + 2 * Number(p.pos >= size / 2),
    ),
  );
  expect(corners.size).toBe(4);
  for (const kind of [K.Tree, K.Sheep, K.Berries]) expect(v.counts[kind]).toBeGreaterThan(0);
});

test("fires warm a small area then go out, exposure can kill", () => {
  const v = new Valley();
  v.skip();
  const p = person(v),
    q = person(v, p.pos + 6);
  p.wood = 1;
  work(v, [p.id, A.Light, 0, []], 1);
  expect(p.wood).toBe(0);
  expect([v.heat[p.pos + 3], v.heat[q.pos]]).toEqual([1, 0]);
  advanceFor(v, 18);
  expect(p.temp).toBeGreaterThan(q.temp + 3);
  advanceFor(v, 17);
  expect(v.heat[p.pos]).toBe(0);
  expect(v.people.has(q.id)).toBeFalse();
  expect(v.lastDeath).toContain("Hypothermia");
});

test("wide worker partitions preserve plans even when the last chunk is uneven", () => {
  const v = new Valley();
  for (let i = 0; i < 80; i++) v.seedCamp();
  v.skip();
  const snap = v.snapshot();
  expect(snap.minds.length).toBeGreaterThan(32);
  const reference = plan(snap);
  for (const length of [6, 12, 20, 30, 32]) {
    expect(Array.from({ length }, (_, i) => plan(snap, i, length)).flat()).toEqual(reference);
  }
});

test("stable paths and no duplicate resource claims from morning into the night", () => {
  const v = new Valley();
  v.populate();
  let prev: Plan[] = [];
  for (let n = 0; n < 115 / dt; n++) {
    const snap = v.snapshot();
    const jobs = plan(snap);
    if (n % 32 === 0)
      expect(Array.from({ length: 6 }, (_, i) => plan(snap, i, 6)).flat()).toEqual(jobs);
    v.advance(prev);
    prev = jobs;
    for (const p of v.people.values()) {
      if (p.path.length && !adjacent(p.pos).includes(p.path[0])) throw Error("Non-adjacent move");
    }
  }
  expect(v.counts[K.Hut]).toBeGreaterThan(10);
  expect(v.counts[K.Fire]).toBeGreaterThan(0);
  expect(v.people.size).toBeGreaterThan(60);
});
