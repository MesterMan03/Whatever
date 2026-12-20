// Browser KeyboardEvent.code follows the same physical key naming as winit.
const mouseNames = ["Left", "Middle", "Right", "Back", "Forward"];
const padButtons = [9, 8, 0, 1, 2, 3, 12, 13, 14, 15, 4, 5, 10, 11];

function gamepad() {
  try {
    return Array.from(navigator.getGamepads?.() ?? []).find(pad => pad?.mapping === "standard");
  } catch {
    return null; // An embedding site's permissions policy may disable gamepads.
  }
}
function samplePad() {
  const pad = gamepad();
  if (!pad) return null;
  const bits = padButtons.reduce((mask, index, bit) =>
    pad.buttons[index]?.pressed ? mask | (1 << bit) : mask, 0);
  const [x = 0, y = 0, u = 0, v = 0] = pad.axes;
  return [bits, [x, -y, u, -v, pad.buttons[6]?.value ?? 0, pad.buttons[7]?.value ?? 0]];
}
export function rumble(low, high, duration) {
  if (!document.hasFocus()) return;
  gamepad()?.vibrationActuator?.playEffect?.("dual-rumble", {
    duration, strongMagnitude: low, weakMagnitude: high,
  })?.catch(() => {});
}

// Keep browser identification best-effort. The input policy uses observed
// capabilities, including touch on a desktop and a mouse on a tablet.
function viewport(canvas) {
  const agent = navigator.userAgent || "";
  const os = /Android/.test(agent) ? "android"
    : /iPad|iPhone|iPod/.test(agent) || (/Macintosh/.test(agent) && navigator.maxTouchPoints > 1) ? "ios"
    : /Windows/.test(agent) ? "windows" : /Macintosh/.test(agent) ? "macos"
    : /Linux/.test(agent) ? "linux" : "unknown";
  const mouse = !!window.matchMedia?.("(any-pointer: fine)").matches;
  const touch = navigator.maxTouchPoints > 0;
  const info = {
    os, web: true, touch, mouse, keyboard: !touch || mouse, gamepad: !!navigator.getGamepads,
    microphone: false, haptics: false, refreshRate: null,
    pixelRatio: 1, width: 1280, insets: [0, 0, 0, 0],
  };
  function measure() {
    info.pixelRatio = window.devicePixelRatio || 1;
    const probe = document.getElementById?.("insets");
    if (!probe) return;
    const style = getComputedStyle(probe);
    const scale = 720 / Math.max(1, canvas.getBoundingClientRect().height);
    info.insets = ["Top", "Right", "Bottom", "Left"].map(side =>
      (parseFloat(style["padding" + side]) || 0) * scale);
  }
  measure();
  window.addEventListener("resize", measure);
  window.visualViewport?.addEventListener("resize", measure);
  return info;
}

export function controls(canvas, hint, unlock) {
  const screen = viewport(canvas);
  const contacts = new Map();
  let touches = [];
  let primary = null;
  let usingTouch = screen.touch && !screen.mouse;
  const keys = new Set();
  const buttons = new Set();
  const pointer = { x: 0, y: 0, width: 1280, inside: false, down: false, text: "" };
  let motion, pressed, released, down, up;
  let mode = 0;
  let lockPending = false;
  const captured = () => document.pointerLockElement === canvas;
  const pointing = () => mode >= 3; // pointer, text entry or engine console
  function resetEdges() {
    motion = [0, 0];
    pressed = [];
    released = [];
    down = [];
    up = [];
    pointer.pressed = false;
    pointer.released = false;
    pointer.text = "";
    pointer.scroll = 0;
  }
  function clear() {
    for (const [id, contact] of contacts) {
      touches.push({ ...contact, id, phase: "cancelled", delta: [0, 0], pressure: 0 });
    }
    contacts.clear();
    primary = null;
    keys.clear();
    buttons.clear();
    pointer.down = pointer.middle = pointer.secondary = false;
    resetEdges();
  }
  clear();
  window.addEventListener("resize", () => {
    if (contacts.size) clear();
  });
  function showHint() {
    hint.hidden = usingTouch || !mode || pointing() || captured() || lockPending;
  }
  function lock() {
    if (usingTouch || pointing() || !mode || captured() || lockPending) return;
    if (!canvas.requestPointerLock) {
      hint.textContent = "Mouse capture requires a browser with pointer lock.";
      showHint();
      return;
    }
    lockPending = true;
    const failed = () => { lockPending = false; showHint(); };
    try {
      canvas.requestPointerLock()?.catch(failed);
    } catch { failed(); }
  }
  document.addEventListener("pointerlockerror", () => { lockPending = false; showHint(); });
  document.addEventListener("pointerlockchange", () => {
    lockPending = false;
    buttons.clear();
    motion = [0, 0];
    if (pointing() && captured()) document.exitPointerLock();
    showHint();
  });
  window.addEventListener("blur", clear);
  document.addEventListener("visibilitychange", clear);
  window.addEventListener("keydown", event => {
    screen.keyboard = true;
    if (mode && !event.repeat) unlock();
    if (!mode || event.metaKey || (event.altKey && event.code !== "Enter")) return;
    if ((event.code === "Enter" && event.altKey) || event.code === "F11") {
      event.preventDefault();
      if (!event.repeat) {
        const action = document.fullscreenElement ? document.exitFullscreen() : document.documentElement.requestFullscreen?.();
        action?.catch(console.warn);
      }
      if (event.altKey) return;
    }
    if (event.code === "Escape" && captured()) document.exitPointerLock();
    if ((mode === 4 || mode === 5) && !event.ctrlKey && [...event.key].length === 1 && pointer.text.length < 1024) pointer.text += event.key;
    if (event.code !== "Escape" && event.code !== "F12") event.preventDefault();
    if (!event.repeat && !keys.has(event.code)) pressed.push(event.code);
    keys.add(event.code);
  });
  window.addEventListener("keyup", event => {
    if (keys.delete(event.code)) released.push(event.code);
  });
  function point(event) {
    const rect = canvas.getBoundingClientRect();
    const scale = 720 / Math.max(1, rect.height);
    pointer.x = (event.clientX - rect.left) * scale;
    pointer.y = (event.clientY - rect.top) * scale;
    pointer.inside = true;
  }
  function contact(event, phase) {
    if ((event.pointerType !== "touch" && event.pointerType !== "pen") || !mode) return;
    const id = event.pointerId;
    const old = contacts.get(id);
    if (!old && phase !== "began") return;
    if (event.cancelable) event.preventDefault();
    if (phase === "began") {
      if (old) return;
      canvas.focus({ preventScroll: true });
      usingTouch = screen.touch = true;
      showHint();
      if (captured()) document.exitPointerLock();
      unlock();
      if (!contacts.size && pointing()) primary = id;
      canvas.setPointerCapture?.(id);
    }
    const rect = canvas.getBoundingClientRect();
    const scale = 720 / Math.max(1, rect.height);
    const position = phase === "cancelled" ? old.position :
      [(event.clientX - rect.left) * scale, (event.clientY - rect.top) * scale];
    const delta = old ? [position[0] - old.position[0], position[1] - old.position[1]] : [0, 0];
    const down = phase !== "ended" && phase !== "cancelled";
    const sample = { id, position, delta, phase, pressure: event.pressure ?? 0, pen: event.pointerType === "pen" };
    if (old?.phase === "moved" && touches.includes(old)) {
      old.delta[0] += delta[0];
      old.delta[1] += delta[1];
      old.position = position;
      old.pressure = sample.pressure;
      old.phase = phase;
    } else {
      touches.push(sample);
      if (down) contacts.set(id, sample);
    }
    if (!down) contacts.delete(id);
    // Only the first finger in pointer/text mode emulates UI clicks.
    // Never promote an already-held second finger or synthesize gameplay fire.
    if (id === primary) {
      [pointer.x, pointer.y] = position;
      pointer.down = down;
      pointer.inside = phase !== "cancelled";
      if (phase === "began") pointer.pressed = true;
      if (phase === "ended") pointer.released = true;
      if (phase === "cancelled") pointer.pressed = false;
      if (!down) primary = null;
    }
  }
  for (const [type, phase] of Object.entries({
    pointerdown: "began", pointermove: "moved", pointerup: "ended",
    pointercancel: "cancelled", lostpointercapture: "cancelled",
  })) canvas.addEventListener(type, event => contact(event, phase), { passive: false });
  // A long press can select the canvas itself in WebKit. Pointer events
  // already handle game taps. Leave the loader and copyable reports alone.
  const prevent = event => { if (event.cancelable) event.preventDefault(); };
  for (const type of ["contextmenu", "selectstart", "dragstart", "auxclick"])
    canvas.addEventListener(type, prevent);
  if (screen.os === "ios") canvas.addEventListener("touchstart", prevent, { passive: false });
  canvas.addEventListener("mousemove", event => {
    if (captured()) {
      motion[0] += event.movementX;
      motion[1] += event.movementY;
    } else point(event);
  });
  canvas.addEventListener("mouseleave", () => { pointer.inside = false; });
  canvas.addEventListener("mousedown", event => {
    if (event.sourceCapabilities?.firesTouchEvents) return;
    usingTouch = false;
    screen.mouse = true;
    canvas.focus({ preventScroll: true });
    unlock();
    if (pointing()) {
      point(event);
      if (event.button === 0) pointer.pressed = pointer.down = true;
      if (event.button === 1) {
        prevent(event); // Middle-button autoscroll takes over the drag.
        pointer.middle = true;
      }
      if (event.button === 2) pointer.secondary = true;
    } else if (captured()) {
      const button = mouseNames[event.button] ?? "Other" + event.button;
      if (!buttons.has(button)) down.push(button);
      buttons.add(button);
    } else lock();
  });
  window.addEventListener("mouseup", event => {
    if (event.button === 1) pointer.middle = false;
    if (event.button === 2) pointer.secondary = false;
    if (event.button === 0 && pointer.down) {
      pointer.down = false;
      pointer.released = true;
    }
    const button = mouseNames[event.button] ?? "Other" + event.button;
    if (buttons.delete(button)) up.push(button);
  });
  canvas.addEventListener("wheel", event => {
    event.preventDefault();
    if (pointing()) pointer.scroll -= event.deltaY / (event.deltaMode === 1 ? 1 : 40);
  }, { passive: false });

  return {
    lock,
    setMode(next) {
      if (next === mode) return;
      if (mode === 5 || next === 5 || !next) clear();
      if (next < 3 || mode < 3) primary = null;
      mode = next;
      if (primary === null) pointer.down = false;
      pointer.middle = pointer.secondary = false;
      buttons.clear();
      if (pointing() || !mode) {
        if (captured()) document.exitPointerLock();
      } else if (navigator.userActivation?.isActive) lock();
      showHint();
    },
    sample() {
      const focused = document.hasFocus() && !document.hidden;
      pointer.width = 720 * canvas.width / Math.max(1, canvas.height);
      pointer.pixelHeight = canvas.height;
      screen.width = pointer.width;
      screen.pixelRatio = window.devicePixelRatio || 1;
      const data = JSON.stringify({
        touches, viewport: screen,
        keys: [...keys], pressed, released, buttons: [...buttons], down, up,
        motion, captured: captured(), focused, pointer, pad: focused ? samplePad() : null,
      });
      touches = [];
      resetEdges();
      return data;
    },
  };
}
