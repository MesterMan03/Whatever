import {
  Scene,
  Engine,
  BuiltInComponents as B,
  type Entity,
  type PositionBatch,
} from "@whatever-engine/api";
import { cx, cy, width, height, at } from "./land.ts";
import { Kind as K, Action, verbs, goals } from "./brain.ts";
import { day, dt, Human, Valley, type Body } from "./world.ts";

export const buttons = [-429, -342, -255, -168, -81, 9, 114, 222, 319, 417];
export const toolKeys = ["Digit1", "Digit2", "Digit3", "Digit4", "Digit5"] as const;
const px = (n: number) => cx(n) * 2 + 1 - width;
const py = (n: number) => cy(n) * 2 + 1 - height;
export const clamp = (n: number, lo: number, hi: number) => Math.max(lo, Math.min(n, hi));
const color: [number, number, number, number] = [1, 0.9, 0.61, 1];
const mint: [number, number, number, number] = [0.47, 0.94, 0.62, 1];
function text(x: number, y: number, w: number, size: number, tint = color) {
  const e = Scene.addScreenPanel({
    size: [w, size * 1.6],
    anchor: [0.5, 0],
    offset: [x, y - size * 0.66],
    fontSize: size,
    padding: 0,
    align: "center",
    color: tint,
    order: 1,
  });
  let value = "";
  return (s: string) => {
    if (s === value) return;
    value = s;
    e.getComponent(B.ScreenPanel)!.text = s;
  };
}
class Sprite {
  entity: Entity;
  shown = true;
  constructor(
    public name: string,
    w: number,
    h: number,
    x = 0,
    z = 0,
    y = 0,
    shader = "sprite",
  ) {
    this.entity = Scene.spawnSprite(
      "core://" + name + ".png",
      "core://" + shader + ".wgsl",
      [x, y, z],
      [w, 1, -h],
    );
  }
  show(on: boolean) {
    if (this.shown === on) return;
    this.shown = on;
    this.entity.setEnabled(on);
  }
  art(n: string) {
    if (n === this.name) return;
    this.name = n;
    this.entity.getComponent(B.SpriteRenderer)!.texture = "core://" + n + ".png";
  }
}
class Icon extends Sprite {
  private key = "";
  constructor(
    name: string,
    private w: number,
    private h: number,
    layer = "sprite",
  ) {
    super(name, w, h, 0, 0, 0, layer);
  }
  place(view: View, x: number, y: number, layer = 2, w = this.w) {
    const key = [view.version, x, y, layer, w].join("/");
    if (this.key === key) return;
    this.key = key;
    const k = (1 - layer / view.altitude) / view.scale;
    this.entity.move([view.x + x * k, layer, view.y + (y - 360) * k]);
    this.entity.getComponent(B.Transform)!.scale = [w * k, 1, -this.h * k];
  }
}
function outfit(b: Body) {
  if (b instanceof Human) return "folk" + ((b.id % 4) + (b.coat > 0 ? 4 : 0));
  switch (b.kind) {
    case K.Tree:
      return b.id % 3 === 0 ? "oak" : "tree";
    case K.Berries:
      return b.stock ? "fruit" : "shrub";
    case K.Hut:
      return b.occupant ? "occupied" : "hut";
    case K.Fire:
      return "fire";
    default:
      return "sheep";
  }
}
const lift = [0.18, 0.05, 0.11, 0.03, 0.075, 0.09];
const sizes = [2.6, 4.35, 2.65, 2.85, 4, 3.2];
class Piece extends Sprite {
  glow?: Sprite;
  slot = -1;
  walking = false;
  x: number;
  y: number;
  toX: number;
  toY: number;
  constructor(readonly body: Body) {
    const n = sizes[body.kind];
    const x = px(body.pos),
      y = py(body.pos) - n * 0.31;
    super(outfit(body), n, n * 1.11, x, y, lift[body.kind], "settler");
    this.x = this.toX = x;
    this.y = this.toY = y;
    if (body.kind === K.Fire)
      this.glow = new Sprite("warmth", 13, 13, x, py(body.pos), 1.32, "warmth");
  }
  update() {
    const b = this.body;
    this.x = this.toX;
    this.y = this.toY;
    this.toX = px(b.pos);
    this.toY = py(b.pos) - sizes[b.kind] * 0.31;
    if (b instanceof Human) {
      this.walking = this.x !== this.toX || Math.abs(this.y - this.toY) > 1;
      if (b.work > 0 && (b.action === Action.Sleep || b.action === Action.Nap)) this.toY += 0.55;
    }
  }
  remove() {
    this.glow?.entity.destroy();
    this.entity.destroy();
  }
}

export interface Status {
  auto: boolean;
  tool: number;
  brush: number;
  speed: number;
  paused: boolean;
  mode: string;
  hover: number;
  selected?: Human;
  tip: string;
  cost: string;
  worst: string;
}
export class View {
  x = 0;
  y = 0;
  scale = 5;
  version = 0;
  get altitude() {
    return 360 / Math.tan(Math.PI / 8) / this.scale;
  }
  project(x: number, y: number) {
    return at(
      Math.floor((this.x + x / this.scale + width) / 2),
      Math.floor((this.y + (y - 360) / this.scale + height) / 2),
    );
  }
  private camera = Scene.createEntity()
    .setComponent(
      new B.Transform({ position: [0, this.altitude, 0] }).setEulerRadians(-Math.PI / 2, 0, 0),
    )
    .setComponent(new B.Camera({ znear: 20, zfar: 2200 }));
  private terrain = new Sprite("valley", 3600, 3600, 0, 0, 0, "ground");
  private shade = new Sprite("shade", 3600, 3600, 0, 0, 0.4, "twilight");
  private info = new Icon("day", 294, 62);
  private seeder = new Icon("auto", 292, 48);
  private total = text(-316, 91, 84, 14, mint);
  private ledger = new Icon("ledger", 232, 62);
  private modes = new Icon("parallel", 414, 62);
  private tray = new Icon("tray", 956, 80);
  private tipBase = new Icon("tip", 590, 38);
  private selectedTool = new Icon("selected", 84, 62, "twilight");
  private hovered = new Icon("hover", 84, 62, "twilight");
  private cursor = new Sprite("ring", 3.6, 2.5);
  private journal = new Icon("journal", 234, 326);
  private bars = ["mint", "orange", "blue", "lilac"].map((n) => new Icon(n, 198, 7));
  private ring = new Sprite("ring", 3.5, 2.2);
  private trail = Array.from({ length: 28 }, () => new Sprite("dot", 0.49, 0.49));
  private day = text(-232, 26, 92, 16);
  private weather = text(-232, 47, 94, 14, mint);
  private counters = [0, 1, 2].map((i) => text(-122 + i * 75, 36, 43, 17));
  private cost = text(133, 46, 130, 17, mint);
  private tick = text(260, 46, 104, 17);
  private amount = text(9, 650, 80, 19);
  private speed = text(222, 650, 85, 18);
  private caption = text(0, 594, 558, 15);
  private book = [
    text(351, 190, 174, 20),
    text(351, 215, 205, 15, mint),
    ...[0, 1, 2, 3].map((i) => text(417, 245 + i * 35, 70, 15)),
    text(351, 403, 203, 16),
    text(351, 433, 202, 15),
    text(351, 461, 202, 14, mint),
  ];
  private sprites = new Map<number, Piece>();
  private moving: Piece[] = [];
  private batches: (PositionBatch | undefined)[] = [];
  private lastStep = -1;
  private lastAlpha = -1;
  private static readonly block = 128;
  // Only actor motion is continuous. Resource changes arrive individually,
  // without repeatedly diffing two maps of the entire valley.
  private pending: Body[] = [];
  private spawnIndex = 0;
  private retired: Piece[] = [];
  get clearing() {
    return this.retired.length > 0;
  }
  get loading() {
    return this.spawnIndex < this.pending.length;
  }
  added(body: Body) {
    this.pending.push(body);
  }
  removed(body: Body) {
    const piece = this.sprites.get(body.id);
    if (!piece) return;
    this.sprites.delete(body.id);
    piece.remove();
    if (piece.slot >= 0) {
      const last = this.moving.pop()!;
      this.batches[Math.floor(last.slot / View.block)] = undefined;
      if (last !== piece) {
        last.slot = piece.slot;
        this.moving[last.slot] = last;
        this.batches[Math.floor(last.slot / View.block)] = undefined;
      }
    }
  }
  appearance(body: Body) {
    this.sprites.get(body.id)?.art(outfit(body));
  }
  private lastLight = -1;
  constructor() {
    Engine.setMainCamera(this.camera);
  }
  pan(dx: number, dy: number, zoom: number, mouseX: number, mouseY: number) {
    const old = this.scale;
    this.scale = clamp(old * zoom, 0.53, 21);
    this.x = clamp(
      this.x + dx + mouseX * (1 / old - 1 / this.scale),
      -Math.max(0, width - 385 / this.scale),
      Math.max(0, width - 385 / this.scale),
    );
    this.y = clamp(
      this.y + dy + (mouseY - 360) * (1 / old - 1 / this.scale),
      -Math.max(0, height - 265 / this.scale),
      Math.max(0, height - 265 / this.scale),
    );
    this.version++;
    this.camera.move([this.x, this.altitude, this.y]);
  }
  focus(p: Human) {
    this.x = px(p.pos);
    this.y = py(p.pos);
    this.pan(0, 0, Math.max(1, 9 / this.scale), 0, 360);
  }
  overview() {
    this.x = this.y = 0;
    this.pan(0, 0, (this.scale < 0.6 ? 5 : 0.53) / this.scale, 0, 360);
  }
  reset() {
    for (const s of this.sprites.values()) this.retired.push(s);
    this.sprites.clear();
    this.batches = [];
    this.moving = [];
    this.lastStep = -1;
    this.x = 0;
    this.y = 0;
    this.scale = 5;
    this.pan(0, 0, 1, 0, 360);
    this.pending = [];
    this.spawnIndex = 0;
  }
  sync(world: Valley, alpha: number) {
    // Destroying a whole populated map in one turn can exceed a VM budget.
    for (let i = 0; i < 96 && this.retired.length; i++) this.retired.pop()!.remove();
    // Smooth out bursts from the population button by staging sprite creation.
    let left = 22;
    while (this.loading && left-- > 0) {
      const b = this.pending[this.spawnIndex++];
      if (!world.people.has(b.id) && !world.things.has(b.id)) continue;
      const piece = new Piece(b);
      this.sprites.set(b.id, piece);
      if (b instanceof Human || b.kind === K.Sheep) {
        piece.slot = this.moving.length;
        this.moving.push(piece);
        this.batches[Math.floor(piece.slot / View.block)] = undefined;
      }
    }
    if (!this.loading && this.spawnIndex) {
      this.pending = [];
      this.spawnIndex = 0;
    }
    // Membership changes rebuild only the affected blocks, even when Auto is running.
    const stepped = world.step !== this.lastStep;
    const stationary = !stepped && alpha === this.lastAlpha;
    const bob = 0.32 * Math.min(alpha, 1 - alpha);
    this.lastAlpha = alpha;
    this.lastStep = world.step;
    for (let base = 0, index = 0; base < this.moving.length; base += View.block, index++) {
      const cached = this.batches[index];
      if (stationary && cached) continue;
      const batch = (this.batches[index] ??= Scene.positionBatch(
        this.moving.slice(base, base + View.block).map((s) => s.entity),
      ));
      for (let i = 0; i < batch.length; i++) {
        const s = this.moving[base + i];
        if (stepped) s.update();
        // A fresh block needs all rows. Settled rows already hold the final pose.
        else if (cached && s.x === s.toX && s.y === s.toY) continue;
        batch.set(
          i,
          s.x + (s.toX - s.x) * alpha,
          lift[s.body.kind],
          s.y + (s.toY - s.y) * alpha - (s.walking ? bob : 0),
        );
      }
      batch.commit();
    }
    this.terrain.entity.move([0, -(((world.step + alpha) * dt * 0.76) % (Math.PI * 2)), 0]);
    const night = clamp((0.26 - Math.cos(((world.hour - 12) * Math.PI) / 12)) * 0.7, 0, 0.77);
    if (Math.abs(this.lastLight - night) > 0.008) {
      this.lastLight = night;
      this.shade.entity.move([0, 0.4 + night, 0]);
    }
  }
  ui(world: Valley, status: Status, cell: number) {
    const { tool, brush, speed, paused, mode, hover, selected: p } = status;
    this.seeder.art(status.auto ? "stop" : "auto");
    this.seeder.place(this, -331, 91);
    this.total(String(world.people.size + world.things.size) + " total");
    this.info.art(world.night ? "night" : "day");
    this.info.place(this, -331, 36);
    this.ledger.place(this, -62, 36);
    this.modes.art(mode);
    this.modes.place(this, 268, 36);
    this.tray.place(this, 0, 661);
    this.selectedTool.place(this, buttons[tool], 660, 2.1);
    this.hovered.show(hover >= 0 && tool !== hover);
    if (hover >= 0)
      this.hovered.place(this, buttons[hover], 660, 2.11, hover === 6 ? 110 : hover >= 7 ? 91 : 84);
    this.day("Day " + (Math.floor(world.clock / day) + 1));
    this.weather(
      Math.floor(world.hour).toString().padStart(2, "0") +
        ":" +
        Math.floor((world.hour % 1) * 60)
          .toString()
          .padStart(2, "0") +
        "  " +
        Math.round(world.ambient) +
        "°",
    );
    this.counters[0](String(world.people.size));
    this.counters[1](String(world.counts[K.Hut]));
    this.counters[2](String(world.counts[K.Fire]));
    this.cost(status.cost);
    this.tick(status.worst);
    this.amount("× " + brush);
    this.speed(paused ? "Paused" : speed + "×");
    this.caption(status.tip);
    this.tipBase.show(!!status.tip);
    this.tipBase.place(this, 0, 594);
    this.cursor.show(cell >= 0);
    if (cell >= 0) this.cursor.entity.move([px(cell), 1.38, py(cell)]);
    this.journal.show(!!p);
    this.ring.show(!!p);
    const values = p ? [p.health, p.hunger, p.thirst, p.fatigue] : [];
    const lines = p
      ? [
          p.name,
          (p.work ? verbs : goals)[p.action],
          ...values.map((n) => Math.ceil(n) + "%"),
          "Body   " +
            p.temp.toFixed(1) +
            " °C    " +
            (p.temp < 35 ? "Freezing" : p.temp > 39 ? "Overheating" : ""),
          "Logs   " + p.wood + "      Coat   " + (p.coat ? Math.ceil(p.coat) + "s" : "none"),
          world.heat[p.pos]
            ? "By a campfire"
            : p.action === Action.Sleep && p.work
              ? "Under cover"
              : "Out in the open",
        ]
      : [];
    for (let i = 0; i < this.book.length; i++) this.book[i](lines[i] ?? "");
    this.bars.forEach((s, i) => {
      s.show(!!p && values[i] > 0);
      if (p) {
        const length = values[i] * 1.98;
        s.place(this, 252 + length / 2, 261 + i * 35, 2.16, length);
      }
    });
    this.trail.forEach((s, i) => {
      const n = p?.path[i];
      s.show(n !== undefined);
      if (n !== undefined) s.entity.move([px(n), 1.37, py(n)]);
    });
    if (p) {
      this.journal.place(this, 351, 325, 2.13);
      const piece = this.sprites.get(p.id);
      this.ring.entity.move([
        piece ? piece.x + (piece.toX - piece.x) * this.lastAlpha : px(p.pos),
        1.39,
        piece ? piece.y + (piece.toY - piece.y) * this.lastAlpha + 0.6 : py(p.pos),
      ]);
    }
  }
}
