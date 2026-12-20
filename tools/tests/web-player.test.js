import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { controls } from "../../player/web/site/input.js";
import { pathToFileURL } from "node:url";

const target = resolve(import.meta.dir, "../..", process.env.CARGO_TARGET_DIR ?? "target");
const site = resolve(target, "web-player");
const { guestFactory } = await import(pathToFileURL(resolve(site, "guest.js")).href);
const encode = value => new TextEncoder().encode(JSON.stringify({ value }));
const decode = bytes => JSON.parse(new TextDecoder().decode(bytes));
const entry = "scripts/index.ts";
const load = JSON.stringify({ mode: "client", entry, definitions: [] });
function moduleWith(run) {
  return System => System.register(["@whatever-engine/api"], () => {
    let api;
    return { setters: [value => api = value], execute() { return run(api); } };
  });
}
function guest(run, host = {}, resume) {
  return guestFactory({ game: { [entry]: moduleWith(run) } }, host, resume)("game");
}

test("browser modules use independent SDK instances, static imports and live bindings", () => {
  const values = [];
  const apis = [];
  const scripts = {
    [entry]: System => System.register(["./dep", "@whatever-engine/api"], () => {
      let dep;
      return {
        setters: [value => dep = value, api => apis.push(api)],
        execute() {
          dep.bump();
          values.push(dep.count);
        },
      };
    }),
    "scripts/dep.ts": System => System.register([], publish => {
      let count = 0;
      return { setters: [], execute() { publish("bump", () => publish("count", ++count)); } };
    }),
  };
  const make = guestFactory({ a: scripts, b: scripts }, {});
  for (const id of ["a", "b"]) make(id)("load_package", load, 5);
  expect(values).toEqual([1, 1]);
  expect(apis[0]).not.toBe(apis[1]);
  expect(() => make("a")("evaluate", "arbitrary()", 10)).toThrow("Unknown browser");
  expect(readFileSync(resolve(site, "player.js"), "utf8")).not.toContain("guest.wasm");
});

test("top-level await delays message delivery and preserves the mod's SDK", async () => {
  const seen = [];
  let release;
  const gate = new Promise(resolve => { release = resolve; });
  const run = guest(async ({ Engine }) => {
    await gate;
    Engine.on("modMessage", msg => seen.push(msg.message));
  }, {}, (_, call) => call());
  run("load_package", load, 8);
  const send = payload => run("deliver", JSON.stringify({
    type: "ModMessageReceived", request_id: null, payload,
  }), 8);
  send(1);
  expect(seen).toEqual([]);
  release();
  await new Promise(resolve => setTimeout(resolve, 0));
  send(2);
  expect(seen).toEqual([1, 2]);
});

test("graphics sends only the selected typed array bytes", () => {
  const calls = [];
  const run = guest(({ Graphics }) => {
    const data = new Uint8Array([99, 10, 11, 12, 13, 99]);
    Graphics.createBuffer({size: 8}).write(data.subarray(1, 5), 4);
  }, {
    webHostJson(bytes) { calls.push(decode(bytes)); return encode(7); },
    webHostData(kind, meta, bytes) {
      calls.push([kind, decode(meta), [...bytes]]);
      return new Uint8Array();
    },
  });
  run("load_package", load, 8);
  expect(calls).toEqual([
    { op: "graphics", action: "create", descriptor: { kind: "buffer", size: 8 } },
    [4, { id: 7, offset: 4 }, [10, 11, 12, 13]],
  ]);
});

test("browser SDK routes deliveries, resets budgets and scopes promise continuations", async () => {
  const calls = [];
  const resumed = [];
  const run = guest(({ Engine, Orchestra, Discord }) => {
    expect(Orchestra.available).toBe(false);
    Engine.on("modMessage", () => {
      calls.push(Discord.available);
      Promise.resolve().then(() => calls.push(Discord.connected));
    });
  }, {
    webHostJson(bytes) {
      const row = decode(bytes);
      if (row.op === "orchestra") return encode({ available: false, musicians: 0 });
      expect(row.op).toBe("discord");
      return encode(false);
    },
  }, (id, op) => { resumed.push(id); return op(); });
  run("load_package", load, 8);
  for (let i = 0; i < 2; i++) {
    run("deliver", JSON.stringify({type:"ModMessageReceived", request_id:null}), 2);
    await Promise.resolve();
  }
  expect(calls).toEqual([false,false,false,false]);
  expect(resumed).toEqual(["game","game"]);
  expect(() => guest(({ Discord }) => Discord.available)("load_package", load, 0)).toThrow("budget");
});

test("pointer mode retains auxiliary drags without creating brush clicks", () => {
  withCanvas(({ input, sample, canvas, win }) => {
    input.setMode(3);
    const mouse = (target, type, button) => target.dispatchEvent(
      Object.assign(new Event(type, { cancelable: true }), { button, clientX: 588, clientY: 344 }));
    mouse(canvas, "mousedown", 2);
    expect(sample().pointer).toMatchObject({secondary:true, middle:false, pressed:false, down:false});
    expect(mouse(canvas, "mousedown", 1)).toBe(false);
    mouse(win, "mouseup", 2);
    expect(sample().pointer).toMatchObject({secondary:false, middle:true, x:640, pixelHeight:1080});
    expect(sample().pointer.middle).toBe(true);
    win.dispatchEvent(new Event("blur"));
    expect(sample().pointer.middle).toBe(false);
    mouse(canvas, "mousedown", 2);
    input.setMode(1);
    expect(sample().pointer.secondary).toBe(false);
  });
});

// Model only the events used by the exported input adapter. The browser owns
// fullscreen, so this fixture deliberately allows Escape's default action.
function withCanvas(run, navigator = {}) {
  const canvas = Object.assign(new EventTarget(), {
    width: 1920, height: 1080, focus() {},
    getBoundingClientRect: () => ({ left: 12, top: 20, width: 1152, height: 648 }),
  });
  const doc = Object.assign(new EventTarget(), {
    hidden: false, hasFocus: () => true,
    documentElement: { requestFullscreen() { doc.fullscreenElement = this; } },
    exitFullscreen() { doc.fullscreenElement = null; },
    exitPointerLock() { doc.pointerLockElement = null; },
  });
  const win = new EventTarget();
  const scope = { document: doc, window: win, navigator };
  const old = Object.keys(scope).map(key => [key, Object.getOwnPropertyDescriptor(globalThis, key)]);
  try {
    for (const [key, value] of Object.entries(scope)) {
      Object.defineProperty(globalThis, key, { configurable: true, value });
    }
    const input = controls(canvas, {}, () => {});
    const key = (code, options = {}, type = "keydown") => {
      const event = Object.assign(new Event(type, { cancelable: true }), { code, key: code }, options);
      win.dispatchEvent(event);
      return event;
    };
    run({ doc, win, canvas, key, input, sample: () => JSON.parse(input.sample()) });
  } finally {
    for (const [key, property] of old) {
      if (property) Object.defineProperty(globalThis, key, property);
      else delete globalThis[key];
    }
  }
}

function touch(canvas, type, id, x, y, pointerType = "touch") {
  const e = Object.assign(new Event(type, { cancelable: true }), {
    pointerId: id,
    clientX: x,
    clientY: y,
    pressure: 0.6,
    pointerType,
  });
  canvas.dispatchEvent(e);
  return e;
}

test("long presses cannot select the iOS canvas or block copying a report outside it", () => {
  withCanvas(({ input, sample, canvas, doc }) => {
    input.setMode(3);
    for (const type of ["touchstart", "selectstart", "dragstart", "contextmenu"]) {
      expect(canvas.dispatchEvent(new Event(type, { cancelable: true }))).toBe(false);
      expect(doc.dispatchEvent(new Event(type, { cancelable: true }))).toBe(true);
    }
    touch(canvas, "pointerdown", 1, 150, 240);
    touch(canvas, "pointerup", 1, 150, 240);
    expect(sample().pointer).toMatchObject({ pressed: true, released: true, down: false });
  }, { userAgent: "Mozilla/5.0 (iPhone)", maxTouchPoints: 5 });
});

test("independent game touches never request mouse capture or lose fast taps", () => {
  withCanvas(({ input, canvas, sample, win }) => {
    let locks = 0;
    canvas.requestPointerLock = () => {
      locks++;
    };
    input.setMode(2);
    expect(touch(canvas, "pointerdown", 4, 12, 20).defaultPrevented).toBe(true);
    input.lock();
    expect(locks).toBe(0);
    touch(canvas, "pointerdown", 7, 588, 344, "pen");
    touch(canvas, "pointermove", 4, 21, 29);
    touch(canvas, "pointermove", 4, 30, 38);
    touch(canvas, "pointerup", 7, 588, 344, "pen");
    const data = sample();
    expect(data.viewport).toMatchObject({ web: true, touch: true, width: 1280 });
    expect(data.touches.map((t) => [t.id, t.phase])).toEqual([
      [4, "began"],
      [7, "began"],
      [4, "moved"],
      [7, "ended"],
    ]);
    expect(data.touches[1]).toMatchObject({ position: [640, 360], pressure: 0.6, pen: true });
    expect(data.touches[2].delta).toEqual([20, 20]);
    expect(data.pointer.pressed).toBe(false);
    expect(sample().touches).toEqual([]);
    win.dispatchEvent(new Event("blur"));
    expect(sample().touches.map((t) => t.phase)).toEqual(["cancelled"]);
    expect(sample().touches).toEqual([]);
  });
});

test("resizing cancels live contacts and reports the new display and pixel ratio", () => {
  withCanvas(({ input, canvas, sample, win }) => {
    input.setMode(2);
    touch(canvas, "pointerdown", 1, 150, 240);
    sample();
    canvas.width = 540;
    win.devicePixelRatio = 2;
    win.dispatchEvent(new Event("resize"));
    const next = sample();
    expect(next.viewport).toMatchObject({ width: 360, pixelRatio: 2 });
    expect(next.touches.map((t) => t.phase)).toEqual(["cancelled"]);
    touch(canvas, "pointermove", 1, 160, 240);
    expect(sample().touches).toHaveLength(0);
  });
});

test("touch menus use the first finger only and drop cancelled gestures", () => {
  withCanvas(({ input, canvas, sample }) => {
    input.setMode(3);
    touch(canvas, "pointerdown", 8, 588, 344);
    touch(canvas, "pointerdown", 9, 12, 20);
    touch(canvas, "pointerup", 8, 588, 344);
    touch(canvas, "pointermove", 9, 66, 74);
    expect(sample().pointer).toMatchObject({
      x: 640,
      y: 360,
      pressed: true,
      released: true,
      down: false,
    });
    touch(canvas, "pointercancel", 9, 66, 74);
    touch(canvas, "pointerdown", 10, 588, 344);
    touch(canvas, "lostpointercapture", 10, 0, 0);
    expect(sample().pointer).toMatchObject({ inside: false, down: false, pressed: false });
    expect(sample().touches).toHaveLength(0);
  });
});

test("function keys survive a quick tap, shortcuts and repeated keydown", () => {
  withCanvas(({ input, sample, key, win }) => {
    input.setMode(3);
    for (const code of ["F1", "F2", "F4", "F9", "KeyF"]) {
      expect(key(code).defaultPrevented).toBe(true);
      key(code, { repeat: true });
      key(code, {}, "keyup");
      expect(sample()).toMatchObject({ keys: [], pressed: [code], released: [code] });
      expect(sample()).toMatchObject({ pressed: [], released: [] });
    }
    key("KeyW", { ctrlKey: true });
    expect(sample().keys).toEqual(["KeyW"]);
    win.dispatchEvent(new Event("blur"));
    expect(sample().keys).toEqual([]);
  });
});

test("fullscreen shortcuts toggle once and Escape releases mouse capture", () => {
  withCanvas(({ doc, canvas, input, sample, key }) => {
    input.setMode(1);
    key("F11");
    key("F11", { repeat: true });
    expect(doc.fullscreenElement).toBe(doc.documentElement);
    key("F11", {}, "keyup");
    key("KeyM", { key: "m" });
    expect(sample().pressed).toEqual(["F11", "KeyM"]);
    expect(doc.fullscreenElement).toBe(doc.documentElement);
    doc.pointerLockElement = canvas;
    expect(key("Escape").defaultPrevented).toBe(false);
    expect(doc.pointerLockElement).toBeNull();
    key("Enter", { altKey: true });
    expect(doc.fullscreenElement).toBeNull();
    expect(sample().pressed).toEqual(["Escape"]);
  });
});

test("embedded pointer positions use the 720-line UI and text does not spill into play", () => {
  withCanvas(({ input, canvas, sample, key }) => {
    input.setMode(4);
    canvas.dispatchEvent(Object.assign(new Event("mousemove"), { clientX: 588, clientY: 344 }));
    key("KeyM", { key: "m" });
    const data = sample();
    expect(data.pointer).toMatchObject({ x: 640, y: 360, width: 1280, text: "m", inside: true });
    expect(sample().pointer.text).toBe("");
    input.setMode(5);
    key("KeyA", { key: "a" });
    input.setMode(1);
    expect(sample()).toMatchObject({ keys: [], pressed: [], pointer: { text: "" } });
  });
});
