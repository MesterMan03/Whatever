import { adjacent, directions, width, shore, size, ground, Tile } from "./land.ts";

export enum Kind {
  Person,
  Tree,
  Sheep,
  Berries,
  Hut,
  Fire,
}
export enum Action {
  Roam,
  Drink,
  Bathe,
  Gather,
  Hunt,
  Chop,
  Build,
  Light,
  Warm,
  Sleep,
  Nap,
}
export const verbs = [
  "Exploring",
  "Drinking",
  "Bathing",
  "Picking fruit",
  "Hunting",
  "Chopping wood",
  "Building",
  "Lighting a fire",
  "Warming up",
  "In a shelter",
  "Sleeping outside",
];
export const goals = [
  "Exploring",
  "Looking for water",
  "Going for a swim",
  "Foraging",
  "Tracking a sheep",
  "Heading for a tree",
  "Finding a site",
  "Gathering kindling",
  "Heading to a fire",
  "Seeking shelter",
  "Finding a bed",
];
export type Mind = [
  id: number,
  start: number,
  hunger: number,
  thirst: number,
  fatigue: number,
  temp: number,
  wood: number,
  coat: number,
];
export type Resource = [id: number, kind: Kind, pos: number];
export type Snapshot = {
  minds: Mind[];
  resources: Resource[];
  crowd: number[];
  cold: boolean;
  dusk: boolean;
  round: number;
  hutsNeeded: boolean;
};
export type Plan = [id: number, action: Action, target: number, path: number[]];

// Each Musician reuses its own queue and visited stamps. A forward search
// can compare food, warmth, shelter and water in actual steps around obstacles.
// Dial's algorithm with a circular queue. Entry costs depend only on the
// destination, so first discovery from a settled cell is already optimal.
const seen = new Int32Array(size),
  prev = new Int32Array(size),
  crowd = new Uint16Array(size);
const buckets = Array.from({ length: 16 }, () => [] as number[]);
let stamp = 0;
// A compact linked list per occupied cell avoids a sparse 250,000-entry
// JS array per batch. Zero is the end marker and resource indices start at 1.
const firstAt = new Int32Array(size);
let nextAt = new Int32Array(0);
function choose(mind: Mind, snap: Snapshot, counts: number[]): Plan {
  const [id, start, hunger, thirst, tired, temp, wood, coat] = mind;
  const cold = Math.max(0, 36.8 - temp);
  const wantsCoat = coat < 12 && (snap.dusk || snap.cold);
  const water = thirst > 29 ? thirst * 1.35 : 0;
  const bath = temp > 37.85 ? 52 + (temp - 37.85) * 45 : 0;
  const food = hunger > 24 ? hunger * 1.24 : 0;
  const hunt = Math.max(food - 3, wantsCoat ? 33 + 7 * cold : 0);
  const rest = tired > 44 ? tired : 0;
  const warmth = cold > 0.55 ? 36 + cold * 30 : 0;
  const lumber =
    wood < 2 && snap.hutsNeeded ? 28 : wood < 1 && (snap.dusk || snap.cold) ? 40 + cold * 23 : 0;
  const available = [
    0,
    counts[Kind.Tree] ? lumber : 0,
    counts[Kind.Sheep] ? hunt : 0,
    counts[Kind.Berries] ? food : 0,
    counts[Kind.Hut] ? Math.max(rest + Number(rest > 0) * 12, warmth * 0.85) : 0,
    counts[Kind.Fire] ? warmth : 0,
  ];
  const max = Math.max(water, bath, ...available);
  let best = 0,
    task = Action.Roam,
    object = 0,
    dest = start;
  if (tired >= 64) {
    task = Action.Nap;
    best = tired - 18;
  }
  if (wood >= 2 && snap.hutsNeeded && best < 30) {
    task = Action.Build;
    best = 30;
  }
  if (wood >= 1 && (cold > 0.9 || (snap.cold && cold > 0.45)) && best < 42 + cold * 27) {
    task = Action.Light;
    best = 42 + cold * 27;
  }
  // An extra metre of walking matters less than a life-threatening need.
  // Stop when even the best remaining resource cannot beat our current choice.
  if (++stamp >= 2147483647) {
    stamp = 1;
    seen.fill(0);
  }
  seen[start] = stamp;
  for (const bucket of buckets) bucket.length = 0;
  buckets[0].push(start);
  let pending = 1;
  const fordCost = temp < 36 || snap.cold ? 6 : 1;
  for (let distance = 0; pending && max - distance * 0.41 > best; distance++) {
    const bucket = buckets[distance & 15];
    for (let i = 0; i < bucket.length; i++) {
      const n = bucket[i],
        cost = distance * 0.41;
      pending--;
      if (shore[n] && Math.max(water, bath) - cost > best) {
        best = Math.max(water, bath) - cost;
        task = water >= bath ? Action.Drink : Action.Bathe;
        dest = n;
        object = 0;
      }
      for (let j = firstAt[n]; j; j = nextAt[j]) {
        const r = snap.resources[j - 1];
        const score = available[r[1]] - cost;
        if (score <= best) continue;
        best = score;
        dest = n;
        object = r[0];
        task =
          r[1] === Kind.Tree
            ? Action.Chop
            : r[1] === Kind.Sheep
              ? Action.Hunt
              : r[1] === Kind.Berries
                ? Action.Gather
                : r[1] === Kind.Hut
                  ? Action.Sleep
                  : Action.Warm;
      }
      if (max - cost <= best) break;
      const x = n % width;
      for (let j = 0; j < 4; j++) {
        if ((j === 0 && x === width - 1) || (j === 2 && x === 0)) continue;
        const next = n + directions[j];
        if (
          next < 0 ||
          next >= size ||
          seen[next] === stamp ||
          ground[next] === Tile.Deep ||
          ground[next] === Tile.Stone
        )
          continue;
        const price =
          2 + Math.min(6, crowd[next] * 2) + (ground[next] === Tile.Shallow ? fordCost : 0);
        seen[next] = stamp;
        prev[next] = n;
        buckets[(distance + price) & 15].push(next);
        pending++;
      }
    }
    bucket.length = 0;
  }
  const path: number[] = [];
  if (
    task === Action.Roam ||
    ((task === Action.Build || task === Action.Light) &&
      (ground[start] !== Tile.Grass || firstAt[start]))
  ) {
    task = Action.Roam;
    const dirs = adjacent(start);
    if (dirs.length)
      path.push(dirs[((Math.imul(id, 31) ^ (snap.round >>> 2)) >>> 0) % dirs.length]);
  } else {
    for (let n = dest; n !== start; n = prev[n]) path.push(n);
    path.reverse();
  }
  return [id, task, object, path];
}
// A VM runs one snapshot at a time. The inline client can yield between
// minds while keeping its spatial index and the same deterministic order.
export function* decisions(snap: Snapshot, part = 0, parts = 1): Generator<Plan> {
  firstAt.fill(0);
  if (snap.resources.length >= nextAt.length)
    nextAt = new Int32Array(snap.resources.length * 2 + 1);
  crowd.fill(0);
  for (const n of snap.crowd) crowd[n]++;
  const counts = [0, 0, 0, 0, 0, 0];
  for (let i = 0; i < snap.resources.length; i++) {
    const r = snap.resources[i];
    nextAt[i + 1] = firstAt[r[2]];
    firstAt[r[2]] = i + 1;
    counts[r[1]]++;
  }
  const first = Math.floor((part * snap.minds.length) / parts);
  const end = Math.floor(((part + 1) * snap.minds.length) / parts);
  for (let i = first; i < end; i++) yield choose(snap.minds[i], snap, counts);
}
export function plan(snap: Snapshot, part = 0, parts = 1): Plan[] {
  return Array.from(decisions(snap, part, parts));
}
