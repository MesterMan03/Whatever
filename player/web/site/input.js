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

export function controls(canvas, hint, unlock) {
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
    keys.clear();
    buttons.clear();
    pointer.down = false;
    resetEdges();
  }
  clear();
  function showHint() {
    hint.hidden = !mode || pointing() || captured() || lockPending;
  }
  function lock() {
    if (pointing() || !mode || captured() || lockPending) return;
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
  canvas.addEventListener("contextmenu", event => event.preventDefault());
  canvas.addEventListener("mousemove", event => {
    if (captured()) {
      motion[0] += event.movementX;
      motion[1] += event.movementY;
    } else point(event);
  });
  canvas.addEventListener("mouseleave", () => { pointer.inside = false; });
  canvas.addEventListener("mousedown", event => {
    canvas.focus({ preventScroll: true });
    unlock();
    if (pointing()) {
      point(event);
      if (event.button === 0) pointer.pressed = pointer.down = true;
    } else if (captured()) {
      const button = mouseNames[event.button] ?? "Other" + event.button;
      if (!buttons.has(button)) down.push(button);
      buttons.add(button);
    } else lock();
  });
  window.addEventListener("mouseup", event => {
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
      mode = next;
      pointer.down = false;
      buttons.clear();
      if (pointing() || !mode) {
        if (captured()) document.exitPointerLock();
      } else if (navigator.userActivation?.isActive) lock();
      showHint();
    },
    sample() {
      const focused = document.hasFocus() && !document.hidden;
      pointer.width = 720 * canvas.width / Math.max(1, canvas.height);
      const data = JSON.stringify({
        keys: [...keys], pressed, released, buttons: [...buttons], down, up,
        motion, captured: captured(), focused, pointer, pad: focused ? samplePad() : null,
      });
      resetEdges();
      return data;
    },
  };
}
