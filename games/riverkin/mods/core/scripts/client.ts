import { Engine, Window, Input, Orchestra, Profiler, type KeyCode } from "@whatever-engine/api";
import { buttons, toolKeys, View, clamp, type Status } from "./view.ts";
import { Valley, dt, maxPeople } from "./world.ts";
import { Kind, type Plan } from "./brain.ts";
import { serial, parallel, type Reading } from "./scheduler.ts";
import { distance } from "./land.ts";

const tips = [
  "Place people · They find food, water and shelter themselves",
  "Plant trees · Three logs each for huts and campfires",
  "Add sheep · A meal and wool for a temporary coat",
  "Grow fruit bushes · Each slowly replenishes four servings",
  "Pick a person to see their route and needs",
  "Change brush · One, ten or forty per click",
  "Found a settlement · 100 people, trees, fruit and sheep",
  "Click for 1×, 2×, 4× or pause · Space to pause or resume",
  "Skip to night or morning · Cold can kill",
  "Clear the valley · Click twice to confirm",
];
const pressed = (key: KeyCode) => Input.wasKeyPressed(key);
const down = (key: KeyCode) => Number(Input.isKeyDown(key));
Engine.on("init", () => {
  Window.setTitle("Riverkin");
  Window.setSize(1280, 720);
  Window.setInputMode("pointer");
  const view = new View();
  let world = new Valley(view);
  const available = Orchestra.available;
  const capacity = Orchestra.musicians;
  const ui: Status = {
    auto: false,
    tool: 0,
    brush: 1,
    speed: 1,
    paused: false,
    mode: available ? "parallel" : "local",
    hover: -1,
    tip: "",
    cost: "–",
    worst: "–",
  };
  let seedDelay = 0,
    time = 0,
    waiting = false,
    ready: Plan[] = [],
    epoch = 0;
  let resume: (() => boolean) | undefined;
  let cancel: (() => void) | undefined;
  Engine.on("exit", () => {
    epoch++;
    cancel?.();
  });
  let changed = true,
    confirm = 0,
    until = 0,
    message = "",
    paint = 0,
    lastCell = -1;
  let worst = 0,
    windowTime = 0,
    lastDeaths = 0,
    peak = 0,
    agents = 0,
    painting = false;
  function notify(s: string, seconds = 2.2) {
    message = s;
    until = seconds;
  }
  function switchMode() {
    if (!available) {
      notify("Workers unavailable on this platform");
      return;
    }
    agents = peak = 0;
    ui.mode = ui.mode === "parallel" ? "inline" : "parallel";
    worst = 0;
    windowTime = 0;
    ui.worst = "–";
    ui.cost = "–";
    notify(
      (ui.mode === "parallel" ? "Orchestra" : "Naive") +
        " · Same decisions and routes, different scheduling",
    );
    Engine.log("info", "RIVER_MODE " + ui.mode + " people=" + world.people.size);
  }
  function advance() {
    const snap = world.snapshot(),
      older = ready;
    ready = [];
    if (snap.minds.length) {
      waiting = true;
      const mode = ui.mode,
        token = epoch;
      const done = (paths: Plan[], info: Reading) => {
        if (token !== epoch) return;
        waiting = false;
        ready = paths;
        cancel = undefined;
        if (mode === ui.mode) {
          ui.cost = info.main.toFixed(2) + " ms";
          peak = info.peak;
          agents = info.agents;
        }
      };
      if (mode === "parallel") {
        // Serialize and submit on the next tick, away from needs and movement.
        resume = () => {
          cancel = parallel(snap, done, (error) => {
            if (token !== epoch) return;
            Engine.log("warn", "Local planning fallback " + String(error));
            ui.mode = "inline";
            notify("Worker unavailable · Using naive planning");
            resume = serial(snap, done);
          });
          return true;
        };
      } else resume = serial(snap, done);
    } else if (!world.people.size) {
      ui.cost = "–";
      agents = 0;
      peak = 0;
    }
    // A one-step pipeline lets both modes commit at precisely the same point.
    world.advance(older);
    if (world.deaths !== lastDeaths) {
      lastDeaths = world.deaths;
      notify(world.lastDeath + "     ·     Lost " + lastDeaths, 1.4);
    }
    changed = true;
  }
  function button(i: number) {
    if (i < 5) {
      ui.tool = i;
      if (i !== 4) ui.selected = undefined;
      notify(tips[i]);
    } else if (i === 5) ui.brush = ui.brush === 1 ? 10 : ui.brush === 10 ? 40 : 1;
    else if (i === 6) {
      if (world.people.size >= maxPeople) {
        notify("The valley has reached its population limit");
        return;
      }
      world.populate(view.x, view.y);
      changed = true;
      notify(world.people.size + " people   ·   Press O to compare simulation modes");
    } else if (i === 7) {
      if (ui.paused) {
        ui.speed = 1;
        ui.paused = false;
      } else if (ui.speed === 4) ui.paused = true;
      else ui.speed *= 2;
    } else if (i === 8) {
      world.skip();
      changed = true;
    } else if (i === 9) {
      if (confirm <= 0) {
        confirm = 3;
        notify("Press Reset again to clear the valley", 3);
        return;
      }
      epoch++;
      cancel?.();
      cancel = undefined;
      resume = undefined;
      waiting = false;
      ready = [];
      lastDeaths = 0;
      world = new Valley(view);
      view.reset();
      time = 0;
      confirm = 0;
      ui.selected = undefined;
      ui.paused = false;
      ui.auto = false;
      ui.tool = 0;
      ui.speed = 1;
      ui.cost = "–";
      ui.worst = "–";
      peak = agents = worst = windowTime = 0;
      changed = true;
      notify("A new morning");
    }
  }
  function auto() {
    ui.auto = !ui.auto;
    seedDelay = 0;
    if (ui.auto && view.scale > 0.6) view.overview();
    notify(
      ui.auto
        ? "Auto on   ·   Random camps across 1 km²   ·   P to stop"
        : "Auto off   ·   Existing camps keep living",
    );
  }
  function act(n: number) {
    if (ui.tool === 4) {
      let nearest = 3;
      ui.selected = undefined;
      for (const p of world.people.values()) {
        const d = distance(n, p.pos);
        if (d < nearest) {
          nearest = d;
          ui.selected = p;
        }
      }
      if (!ui.selected) notify("No one here · Click closer to a person");
    } else if (!world.scatter(ui.tool as Kind, ui.brush, n)) {
      notify("Try open grass or a smaller population", 1);
    } else changed = true;
  }
  Engine.on("tick", ({ deltaSeconds: seconds }) => {
    if (Input.consoleOpen) return;
    const cursor = Input.pointer;
    const x = cursor ? cursor.x - cursor.width / 2 : 0,
      y = cursor?.y ?? 360;
    const inside = !!cursor?.inside;
    until -= seconds;
    confirm -= seconds;
    paint -= seconds;
    const prior = Profiler.latest();
    if (prior) worst = Math.max(worst, prior.totalMs);
    windowTime += seconds;
    if (windowTime >= 1) {
      ui.worst = worst.toFixed(1) + " ms";
      windowTime = 0;
      worst = 0;
    }
    const panX = down("KeyD") - down("KeyA"),
      panY = down("KeyS") - down("KeyW");
    const scroll = (cursor?.scroll ?? 0) + (down("Equal") - down("Minus")) * seconds * 9;
    if (panX || panY || scroll)
      view.pan(
        (panX * seconds * 480) / view.scale,
        (panY * seconds * 480) / view.scale,
        1.2 ** clamp(scroll, -4, 4),
        x,
        y,
      );
    if (pressed("Home")) {
      view.x = 0;
      view.y = 0;
      view.pan(0, 0, 0.53 / view.scale, 0, 360);
    }
    const strip = inside && y >= 69 && y <= 113 && x >= -476 && x <= -186;
    const seed = strip && x <= -358;
    const map = strip && x >= -270;
    ui.hover =
      inside && y >= 626 && y <= 695
        ? buttons.findIndex((b, i) => Math.abs(x - b) < (i === 6 ? 55 : i > 6 ? 45 : 42))
        : -1;
    const toggle = inside && x >= 325 && x <= 467 && y >= 12 && y <= 60;
    const book = inside && !!ui.selected && x >= 234 && x <= 468 && y >= 162 && y <= 488;
    const cell = inside && !strip && !book && y > 68 && y < 618 ? view.project(x, y) : -1;
    if (!cursor?.down) painting = false;
    if (cursor?.pressed && inside) {
      if (toggle) switchMode();
      else if (seed) auto();
      else if (map) view.overview();
      else if (book) {
        if (x > 424 && y < 216) ui.selected = undefined;
      } else if (ui.hover >= 0) button(ui.hover);
      else if (cell >= 0) {
        act(cell);
        paint = 0.12;
        lastCell = cell;
        painting = true;
      }
    } else if (
      painting &&
      cursor?.down &&
      cell >= 0 &&
      cell !== lastCell &&
      paint <= 0 &&
      ui.tool !== 4
    ) {
      act(cell);
      paint = 0.095;
      lastCell = cell;
    }
    for (let i = 0; i < 5; i++) if (pressed(toolKeys[i])) button(i);
    if (pressed("KeyB")) button(5);
    if (pressed("KeyG")) button(6);
    if (pressed("KeyP")) auto();
    if (pressed("KeyM")) view.overview();
    if (pressed("KeyX")) button(7);
    if (pressed("KeyT")) button(8);
    if (pressed("KeyR")) button(9);
    if (pressed("KeyO")) switchMode();
    if (pressed("Space")) ui.paused = !ui.paused;
    if (pressed("KeyF")) {
      button(4);
      ui.selected = world.people.values().next().value;
      if (ui.selected) view.focus(ui.selected);
    }
    if (pressed("Escape")) ui.selected = undefined;
    if (!ui.paused) {
      if (ui.auto && (seedDelay -= seconds) <= 0) {
        seedDelay += 0.1;
        if (world.seedCamp()) changed = true;
      }
      time = Math.min(dt * 2, time + seconds * ui.speed);
      if (resume?.()) resume = undefined;
      // The 30 Hz clock rounds to 33,333,333 ns. Don't wait a whole tick
      // when the accumulated interval is a few nanoseconds short.
      if (time + 1e-7 >= dt && !waiting) {
        time = Math.max(0, time - dt);
        advance();
      }
    }
    if (ui.selected && !world.people.has(ui.selected.id)) ui.selected = undefined;
    if (changed || view.loading || view.clearing || !ui.paused)
      view.sync(world, Math.min(time / dt, 1));
    changed = false;
    function hint(): string {
      if (confirm > 0) return "Reset again within three seconds to clear the valley";
      if (view.clearing) return "Clearing the previous valley…";
      if (seed) return "P   ·   Start or stop random camps across the whole valley";
      if (map) return "M   ·   Toggle the 1 km² overview   ·   Scroll to zoom   ·   WASD to pan";
      if (toggle) return "O   ·   Switch between naive and Orchestra planning";
      if (inside && y < 66 && x > 60 && x < 320)
        return "Main thread planning cost   /   Slowest simulation tick in the last second";
      if (inside && y < 66 && x < 53 && x > -178)
        return "Living people   /   Shelters   /   Burning campfires";
      if (ui.hover >= 0) return tips[ui.hover];
      if (until > 0) return message;
      if (ui.paused) return "Paused   ·   Space to resume   ·   You can still shape the valley";
      if (!world.people.size && !ui.auto)
        return "Click grass to place a human     ·     G to settle 100     ·     Scroll to zoom";
      const pool = ui.mode === "parallel" ? `Peak ${peak}/${capacity} musicians` : "Naive · inline";
      const state = ui.auto
        ? world.people.size >= maxPeople
          ? "Auto · at cap"
          : "Auto · P stop"
        : `Lost ${world.deaths}`;
      return `${state}    /    ${agents} planning    /    ${pool}    /    O switch`;
    }
    ui.tip = hint();
    view.ui(world, ui, cell);
  });
});
