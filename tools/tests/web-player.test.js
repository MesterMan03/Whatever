import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { controls } from "../../player/web/site/input.js";
import { guestFactory } from "../../player/web/site/guest.js";

// Test the exact JS bridge and compiler-free QuickJS guest staged by build:web.
const target = resolve(import.meta.dir, "../..", process.env.CARGO_TARGET_DIR ?? "target");
const guestModule = new WebAssembly.Module(readFileSync(resolve(target, "web-player/guest.wasm")));

test("web mods have separate globals and no ambient browser or server APIs", () => {
  const create = guestFactory(guestModule, {});
  const first = create();
  const second = create();
  first("evaluate", "globalThis.privateValue = 7", 10);
  const capabilities = second("evaluate", `[
    typeof privateValue, typeof document, typeof localStorage, typeof navigator,
    typeof fetch, typeof WebSocket, typeof process, typeof require
  ]`, 10);
  expect(JSON.parse(capabilities)).toEqual(Array(8).fill("undefined"));
  expect(first("evaluate", "privateValue", 10)).toBe("7");
  expect(() => first("compile", "", 10)).toThrow("Unknown VM command");
});

test("graphics sends only the selected bytes through the browser guest", () => {
  const calls = [];
  const guest = guestFactory(guestModule, {
    webHostJson(bytes) {
      calls.push(JSON.parse(new TextDecoder().decode(bytes)));
      return new TextEncoder().encode('{"value":7}');
    },
    webHostData(kind, meta, bytes) {
      calls.push([kind, JSON.parse(new TextDecoder().decode(meta)), [...bytes]]);
      return new Uint8Array();
    },
  })();
  const entry = "scripts/index.js";
  const source = `
    import { Graphics } from "@whatever-engine/api";
    const data = new Uint8Array([99, 10, 11, 12, 13, 99]);
    Graphics.createBuffer({size: 8}).write(data.subarray(1, 5), 4);`;
  guest("load_package", JSON.stringify({
    mode: "client", entry, modules: { [entry]: source }, definitions: [],
  }), 8);
  expect(calls).toEqual([
    { op: "graphics", action: "create", descriptor: { kind: "buffer", size: 8 } },
    [4, { id: 7, offset: 4 }, [10, 11, 12, 13]],
  ]);
});

test("the browser SDK can choose a local fallback without submitting worker jobs", () => {
  const requests = [];
  const guest = guestFactory(guestModule, {
    webHostJson(bytes) {
      requests.push(JSON.parse(new TextDecoder().decode(bytes)));
      return new TextEncoder().encode('{"value":{"available":false,"musicians":0}}');
    },
  })();
  const entry = "scripts/index.js";
  const source = `
    import { Orchestra } from "@whatever-engine/api";
    const local = x => x * x;
    const job = Orchestra.composition("scripts/index.js", "local");
    globalThis.plan = x => Orchestra.available ? job.play(x) : local(x);
    globalThis.capacity = Orchestra.musicians;`;
  guest("load_package", JSON.stringify({
    mode: "client", entry, modules: { [entry]: source }, definitions: [],
  }), 8);
  expect(guest("evaluate", "plan(6)", 1)).toBe("36");
  expect(guest("evaluate", "capacity", 1)).toBe("0");
  expect(requests).toEqual(Array(2).fill({ op: "orchestra", action: "available" }));
});

test("the web SDK routes Discord through the host and enforces a fresh call budget per turn", () => {
  const requests = [];
  const create = guestFactory(guestModule, {
    webHostJson(bytes) {
      requests.push(JSON.parse(new TextDecoder().decode(bytes)));
      return new TextEncoder().encode('{"value":false}');
    },
  });
  const guest = create();
  const entry = "scripts/index.js";
  const source = `
    import { Discord } from "@whatever-engine/api";
    globalThis.invite = () => Discord.openInvite("sample");
    globalThis.activity = () => [
      Discord.available, Discord.connected,
      Discord.setActivity({details:"Visiting", buttons:[
        {label:"Game",url:"https://example.com/game"},
        {label:"Community",url:"https://example.org/forum"}
      ]}), Discord.clearActivity()
    ];`;
  guest("load_package", JSON.stringify({
    mode: "client", entry, modules: { [entry]: source }, definitions: [],
  }), 8);
  expect(guest("evaluate", "globalThis.__ready", 1)).toBe("true");
  expect(guest("evaluate", "invite()", 1)).toBe("false");
  expect(requests.pop()).toEqual({ op: "discord", action: "invite", code: "sample" });
  for (let turn = 0; turn < 2; turn++) {
    requests.length = 0;
    expect(JSON.parse(guest("evaluate", "activity()", 4))).toEqual([false, false, false, false]);
    expect(requests).toEqual([
      { op: "discord", action: "available" },
      { op: "discord", action: "connected" },
      { op: "discord", action: "set", activity: { details: "Visiting", buttons: [
        {label:"Game",url:"https://example.com/game"},
        {label:"Community",url:"https://example.org/forum"}
      ] } },
      { op: "discord", action: "clear" },
    ]);
  }
  expect(() => guest("evaluate", "activity()", 3)).toThrow("call budget exhausted");
  expect(create()("evaluate", "2 + 2", 1)).toBe("4");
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
