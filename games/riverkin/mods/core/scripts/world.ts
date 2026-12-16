import { Action as A, Kind as K, type Snapshot, type Plan } from "./brain.ts";
import { at, cx, cy, adjacent, width, height, ground, shore, Tile, size } from "./land.ts";

// Two world updates per game second. Stagger route searches over two seconds.
export const dt = 0.5,
  day = 144;
const cohorts = 4;
export const maxPeople = 6000;
export const maxThings = 18000;
export interface Thing {
  id: number;
  kind: K;
  pos: number;
  stock: number;
  occupant: number;
  timer: number;
}
export class Human {
  kind = K.Person;
  hunger = 0;
  thirst = 0;
  fatigue = 0;
  temp = 37;
  health = 100;
  wood = 0;
  coat = 0;
  action = A.Roam;
  target = 0;
  work = 0;
  path: number[] = [];
  constructor(
    readonly id: number,
    public pos: number,
  ) {}
  get name() {
    const n = [
      "Ada",
      "Pip",
      "Sol",
      "Mara",
      "Rue",
      "Kit",
      "Noa",
      "Ivy",
      "Bo",
      "Emil",
      "Fenn",
      "May",
      "Tova",
      "Kai",
      "Uma",
      "Nel",
    ];
    return n[this.id % n.length] + " #" + this.id;
  }
}
export type Body = Thing | Human;
export interface Changes {
  added(body: Body): void;
  removed(body: Body): void;
  appearance(body: Body): void;
}
export class Valley {
  constructor(private changes?: Changes) {}
  people = new Map<number, Human>();
  things = new Map<number, Thing>();
  fixed = new Int32Array(size);
  heat = new Uint16Array(size);
  counts = [0, 0, 0, 0, 0, 0];
  deaths = 0;
  lastDeath = "";
  // Age and day-night clock are separate so a manual time change cannot
  // alter cohort order, fire lifetime or clothing wear.
  step = 0;
  clock = day / 3;
  private serial = 0;
  private seed = 78231;
  private roll() {
    this.seed = (Math.imul(this.seed, 1664525) + 1013904223) >>> 0;
    return this.seed / 4294967296;
  }
  get hour() {
    return ((this.clock % day) * 24) / day;
  }
  get ambient() {
    return 15 + 17 * Math.cos(((this.hour - 14) * Math.PI) / 12);
  }
  get night() {
    return this.hour < 6 || this.hour >= 18;
  }
  skip() {
    this.clock =
      (Math.floor(this.clock / day) + (this.hour >= 18 ? 1 : 0)) * day +
      (day * (this.night ? 8 : 21)) / 24;
  }
  add(kind: K, pos: number): Body | undefined {
    if (ground[pos] !== Tile.Grass) return;
    if (kind === K.Person) {
      if (this.people.size >= maxPeople) return;
      const p = new Human(++this.serial, pos);
      p.hunger = 10 + this.roll() * 44;
      p.thirst = 12 + this.roll() * 42;
      p.fatigue = 8 + this.roll() * 44;
      this.people.set(p.id, p);
      this.changes?.added(p);
      return p;
    }
    if (this.things.size >= maxThings || this.fixed[pos]) return;
    const t = {
      id: ++this.serial,
      kind,
      pos,
      stock: kind === K.Berries ? 4 : 1,
      occupant: 0,
      timer: kind === K.Fire ? 35 : 0,
    };
    if (kind !== K.Sheep) this.fixed[pos] = t.id;
    this.things.set(t.id, t);
    this.counts[kind]++;
    this.changes?.added(t);
    if (kind === K.Fire) this.warmZone(pos, 1);
    return t;
  }
  scatter(kind: K, count: number, center?: number) {
    let made = 0;
    const reach = Math.ceil(Math.sqrt(count) * 0.8);
    for (let i = 0; i < count * 8 && made < count; i++) {
      const n =
        center === undefined
          ? Math.floor(this.roll() * size)
          : i === 0
            ? center
            : at(
                cx(center) + Math.round((this.roll() * 2 - 1) * reach),
                cy(center) + Math.round((this.roll() * 2 - 1) * reach),
              );
      if (this.add(kind, n)) made++;
      if (count === 1) break;
    }
    return made;
  }
  // A hand-placed settlement stays near the camera. Auto seeds small camps
  // anywhere in the valley, leaving room for huts and fires at saturation.
  populate(x = 0, z = 0) {
    if (this.people.size >= maxPeople) return;
    const left = Math.max(0, Math.min(width - 96, Math.floor((x + width) / 2) - 48));
    const top = Math.max(0, Math.min(height - 50, Math.floor((z + height) / 2) - 25));
    for (const [kind, count] of [
      [K.Tree, 82],
      [K.Berries, 44],
      [K.Sheep, 46],
      [K.Person, 100],
    ]) {
      for (let i = 0, made = 0; i < count * 8 && made < count; i++) {
        const pos = at(left + Math.floor(this.roll() * 96), top + Math.floor(this.roll() * 50));
        if (this.add(kind, pos)) made++;
      }
    }
  }
  seedCamp() {
    let center = Math.floor(this.roll() * size);
    while (ground[center] !== Tile.Grass) center = Math.floor(this.roll() * size);
    const before = this.people.size + this.things.size;
    for (let i = 0; i < 32; i++) {
      const n = this.roll();
      const kind = n < 0.37 ? K.Person : n < 0.67 ? K.Tree : n < 0.83 ? K.Sheep : K.Berries;
      if (kind !== K.Person && this.things.size >= maxThings - maxPeople) continue;
      const pos = at(
        cx(center) + Math.floor(this.roll() * 23) - 11,
        cy(center) + Math.floor(this.roll() * 23) - 11,
      );
      this.add(kind, pos);
    }
    return this.people.size + this.things.size - before;
  }
  private warmZone(pos: number, delta: number) {
    for (let y = -3; y <= 3; y++)
      for (let x = -3; x <= 3; x++) {
        const n = at(cx(pos) + x, cy(pos) + y);
        if (n >= 0 && x * x + y * y <= 9) this.heat[n] += delta;
      }
  }
  private consume(t: Thing) {
    if (t.kind === K.Fire) this.warmZone(t.pos, -1);
    if (this.fixed[t.pos] === t.id) this.fixed[t.pos] = 0;
    this.things.delete(t.id);
    this.counts[t.kind]--;
    this.changes?.removed(t);
  }
  snapshot(): Snapshot {
    const snap: Snapshot = {
      minds: [],
      resources: [],
      crowd: [],
      cold: this.ambient < 10,
      dusk: this.hour >= 16 && this.hour < 20,
      round: this.step,
      hutsNeeded: this.counts[K.Hut] < Math.ceil(this.people.size * 0.6),
    };
    const cohort = this.step % cohorts;
    for (const p of this.people.values()) {
      // The next step moves one full cell before a new route can be applied.
      const start = p.path[0] ?? p.pos;
      snap.crowd.push(start);
      if (p.id % cohorts !== cohort || p.work > 0) continue;
      snap.minds.push([
        p.id,
        start,
        Math.round(p.hunger),
        Math.round(p.thirst),
        Math.round(p.fatigue),
        Math.round(p.temp * 10) / 10,
        p.wood,
        Math.ceil(p.coat),
      ]);
    }
    if (snap.minds.length)
      for (const t of this.things.values()) {
        if (t.stock && !t.occupant) snap.resources.push([t.id, t.kind, t.pos]);
      }
    return snap;
  }
  private release(p: Human) {
    const t = this.things.get(p.target);
    if (t?.occupant === p.id) {
      t.occupant = 0;
      this.changes?.appearance(t);
    }
    p.work = 0;
    p.target = 0;
    p.action = A.Roam;
    p.path = [];
  }
  private arrive(p: Human) {
    const t = this.things.get(p.target);
    if (p.target && (!t || t.pos !== p.pos || !t.stock || t.occupant)) {
      this.release(p);
      return;
    }
    if (t && p.action === A.Sleep) {
      t.occupant = p.id;
      this.changes?.appearance(t);
    }
    p.work = [0, 1.5, 2.5, 1.5, 2, 2.5, 3, 1, 3.5, 7, 9][p.action];
  }
  private finish(p: Human) {
    const t = this.things.get(p.target);
    switch (p.action) {
      case A.Drink:
        if (shore[p.pos]) p.thirst = 0;
        break;
      case A.Bathe:
        if (shore[p.pos]) {
          p.temp = 36.8;
          p.thirst = 0;
        }
        break;
      case A.Gather:
        if (t?.kind === K.Berries && t.stock) {
          p.hunger = Math.max(0, p.hunger - 42);
          t.stock--;
          if (!t.stock) this.changes?.appearance(t);
        }
        break;
      case A.Hunt:
        if (t?.kind === K.Sheep && t.pos === p.pos) {
          this.consume(t);
          p.hunger = 0;
          p.coat = 115;
          this.changes?.appearance(p);
        }
        break;
      case A.Chop:
        if (t?.kind === K.Tree) {
          this.consume(t);
          p.wood += 3;
        }
        break;
      case A.Build:
        if (p.wood >= 2 && this.add(K.Hut, p.pos)) p.wood -= 2;
        break;
      case A.Light:
        if (p.wood && !this.heat[p.pos] && this.add(K.Fire, p.pos)) p.wood--;
        break;
    }
    this.release(p);
  }
  advance(plans: Plan[]) {
    for (const [id, task, target, path] of plans) {
      const p = this.people.get(id);
      if (!p || p.work > 0) continue;
      p.action = task;
      p.target = target;
      p.path = path;
    }
    this.clock += dt;
    this.step++;
    for (const t of this.things.values()) {
      if (t.kind === K.Fire) {
        t.timer -= dt;
        if (t.timer <= 0) this.consume(t);
      } else if (t.kind === K.Berries && t.stock < 4) {
        t.timer += dt;
        if (t.timer >= 14) {
          t.stock++;
          if (t.stock === 1) this.changes?.appearance(t);
          t.timer = 0;
        }
      } else if (t.kind === K.Sheep && (t.id + 2 * this.step) % 13 < 2) {
        // Two turns per 6.5 seconds preserves their original grazing speed.
        const adj = adjacent(t.pos),
          next = adj[Math.floor(this.roll() * adj.length)];
        if (ground[next] === Tile.Grass && !this.fixed[next]) t.pos = next;
      }
    }
    const ambient = this.ambient;
    for (const p of this.people.values()) {
      const bed = p.work > 0 && p.action === A.Sleep;
      const asleep = bed || (p.work > 0 && p.action === A.Nap);
      const exert = p.path.length > 0 || p.action === A.Build || p.action === A.Chop;
      p.hunger = Math.min(100, p.hunger + dt * (exert ? 1.14 : 0.86));
      p.thirst = Math.min(100, p.thirst + dt * ((exert ? 1.55 : 1.16) + (ambient > 26 ? 0.45 : 0)));
      p.fatigue = Math.max(
        0,
        Math.min(100, p.fatigue + dt * (bed ? -12 : asleep ? -3.2 : exert ? 1.3 : 0.76)),
      );
      if (p.coat > 0) {
        p.coat = Math.max(0, p.coat - dt);
        if (!p.coat) this.changes?.appearance(p);
      }
      const sheltered = bed ? 7 : 0;
      const felt =
        ambient +
        sheltered +
        (p.coat ? 13 : 0) +
        (this.heat[p.pos] ? 24 : 0) -
        (ground[p.pos] === Tile.Shallow ? 5 : 0);
      // A coat buffers cold. Fire and sunshine warm a chilled person faster.
      const ideal = 37 + Math.min(0, (felt - 15) * 0.47) + Math.max(0, (ambient - 25) * 0.37);
      p.temp += (ideal - p.temp) * dt * (this.heat[p.pos] ? 0.32 : 0.095);
      const hurt =
        (p.hunger >= 100 ? 3 : 0) +
        (p.thirst >= 100 ? 5 : 0) +
        (p.fatigue >= 100 ? 1 : 0) +
        Math.max(0, 35 - p.temp) * 1.15 +
        Math.max(0, p.temp - 39) * 2;
      p.health = Math.min(100, p.health + dt * (hurt ? -hurt : 0.5));
      if (p.health <= 0) {
        this.lastDeath =
          p.name +
          " · " +
          (p.temp < 35
            ? "Hypothermia"
            : p.thirst >= 100
              ? "Dehydration"
              : p.hunger >= 100
                ? "Starvation"
                : p.temp > 39
                  ? "Heatstroke"
                  : "Exhaustion");
        this.deaths++;
        this.release(p);
        this.people.delete(p.id);
        this.changes?.removed(p);
        continue;
      }
      if (p.work > 0) {
        p.work -= dt;
        if (
          p.work <= 0 ||
          (asleep &&
            (p.thirst > 86 || p.hunger > 86 || p.temp < 34 || (p.fatigue === 0 && p.temp >= 36)))
        )
          this.finish(p);
      } else if (p.path.length) p.pos = p.path.shift()!;
      else if (p.action !== A.Roam) this.arrive(p);
    }
  }
}
