import { actionBindings } from "./actions.ts";
import * as controllers from "./controllers.ts";
import { _command } from "./transport.ts";
import { _requireClient } from "./environment.ts";
/**
 * Physical keyboard codes emitted by the engine (winit 0.30 KeyCode names).
 * These describe key positions, independent of the active keyboard layout.
 */
export type KeyCode =
  | "Backquote"
  | "Backslash"
  | "BracketLeft"
  | "BracketRight"
  | "Comma"
  | "Digit0"
  | "Digit1"
  | "Digit2"
  | "Digit3"
  | "Digit4"
  | "Digit5"
  | "Digit6"
  | "Digit7"
  | "Digit8"
  | "Digit9"
  | "Equal"
  | "IntlBackslash"
  | "IntlRo"
  | "IntlYen"
  | "KeyA"
  | "KeyB"
  | "KeyC"
  | "KeyD"
  | "KeyE"
  | "KeyF"
  | "KeyG"
  | "KeyH"
  | "KeyI"
  | "KeyJ"
  | "KeyK"
  | "KeyL"
  | "KeyM"
  | "KeyN"
  | "KeyO"
  | "KeyP"
  | "KeyQ"
  | "KeyR"
  | "KeyS"
  | "KeyT"
  | "KeyU"
  | "KeyV"
  | "KeyW"
  | "KeyX"
  | "KeyY"
  | "KeyZ"
  | "Minus"
  | "Period"
  | "Quote"
  | "Semicolon"
  | "Slash"
  | "AltLeft"
  | "AltRight"
  | "Backspace"
  | "CapsLock"
  | "ContextMenu"
  | "ControlLeft"
  | "ControlRight"
  | "Enter"
  | "SuperLeft"
  | "SuperRight"
  | "ShiftLeft"
  | "ShiftRight"
  | "Space"
  | "Tab"
  | "Convert"
  | "KanaMode"
  | "Lang1"
  | "Lang2"
  | "Lang3"
  | "Lang4"
  | "Lang5"
  | "NonConvert"
  | "Delete"
  | "End"
  | "Help"
  | "Home"
  | "Insert"
  | "PageDown"
  | "PageUp"
  | "ArrowDown"
  | "ArrowLeft"
  | "ArrowRight"
  | "ArrowUp"
  | "NumLock"
  | "Numpad0"
  | "Numpad1"
  | "Numpad2"
  | "Numpad3"
  | "Numpad4"
  | "Numpad5"
  | "Numpad6"
  | "Numpad7"
  | "Numpad8"
  | "Numpad9"
  | "NumpadAdd"
  | "NumpadBackspace"
  | "NumpadClear"
  | "NumpadClearEntry"
  | "NumpadComma"
  | "NumpadDecimal"
  | "NumpadDivide"
  | "NumpadEnter"
  | "NumpadEqual"
  | "NumpadHash"
  | "NumpadMemoryAdd"
  | "NumpadMemoryClear"
  | "NumpadMemoryRecall"
  | "NumpadMemoryStore"
  | "NumpadMemorySubtract"
  | "NumpadMultiply"
  | "NumpadParenLeft"
  | "NumpadParenRight"
  | "NumpadStar"
  | "NumpadSubtract"
  | "Escape"
  | "Fn"
  | "FnLock"
  | "PrintScreen"
  | "ScrollLock"
  | "Pause"
  | "BrowserBack"
  | "BrowserFavorites"
  | "BrowserForward"
  | "BrowserHome"
  | "BrowserRefresh"
  | "BrowserSearch"
  | "BrowserStop"
  | "Eject"
  | "LaunchApp1"
  | "LaunchApp2"
  | "LaunchMail"
  | "MediaPlayPause"
  | "MediaSelect"
  | "MediaStop"
  | "MediaTrackNext"
  | "MediaTrackPrevious"
  | "Power"
  | "Sleep"
  | "AudioVolumeDown"
  | "AudioVolumeMute"
  | "AudioVolumeUp"
  | "WakeUp"
  | "Meta"
  | "Hyper"
  | "Turbo"
  | "Abort"
  | "Resume"
  | "Suspend"
  | "Again"
  | "Copy"
  | "Cut"
  | "Find"
  | "Open"
  | "Paste"
  | "Props"
  | "Select"
  | "Undo"
  | "Hiragana"
  | "Katakana"
  | "F1"
  | "F2"
  | "F3"
  | "F4"
  | "F5"
  | "F6"
  | "F7"
  | "F8"
  | "F9"
  | "F10"
  | "F11"
  | "F12"
  | "F13"
  | "F14"
  | "F15"
  | "F16"
  | "F17"
  | "F18"
  | "F19"
  | "F20"
  | "F21"
  | "F22"
  | "F23"
  | "F24"
  | "F25"
  | "F26"
  | "F27"
  | "F28"
  | "F29"
  | "F30"
  | "F31"
  | "F32"
  | "F33"
  | "F34"
  | "F35";

/**
 * Immutable snapshot of the keys held at a delivered tick, not key-down edges.
 * Safe to retain across awaits; later ticks never change this snapshot.
 */
export class PressedKeys implements Iterable<KeyCode> {
  readonly #held: Set<KeyCode>;
  readonly #codes: readonly KeyCode[];

  constructor(keys: readonly KeyCode[] = []) {
    this.#held = new Set(keys);
    this.#codes = Object.freeze([...this.#held]);
    Object.freeze(this);
  }

  /** Number of distinct held keys. */
  get size(): number {
    return this.#held.size;
  }

  /** Whether this physical key is held. Key names support editor autocomplete. */
  isPressed(key: KeyCode): boolean {
    return this.#held.has(key);
  }

  /** @deprecated Use isPressed for `keysPressed.includes(key)` checks. */
  includes(key: KeyCode): boolean {
    return this.isPressed(key);
  }

  /** Whether at least one supplied key is held; false with no arguments. */
  isAnyPressed(...keys: KeyCode[]): boolean {
    return keys.some((key) => this.isPressed(key));
  }

  /** Whether every supplied key is held; true with no arguments. */
  areAllPressed(...keys: KeyCode[]): boolean {
    return keys.every((key) => this.isPressed(key));
  }

  /** Whether either Shift key is held. */
  isShiftPressed(): boolean {
    return this.isAnyPressed("ShiftLeft", "ShiftRight");
  }

  /** Whether either Control key is held. */
  isControlPressed(): boolean {
    return this.isAnyPressed("ControlLeft", "ControlRight");
  }

  /** Whether either Alt key is held (including the physical AltGr position). */
  isAltPressed(): boolean {
    return this.isAnyPressed("AltLeft", "AltRight");
  }

  /** Whether either Super key (Windows / Command) is held. */
  isSuperPressed(): boolean {
    return this.isAnyPressed("SuperLeft", "SuperRight");
  }

  /** Read-only array of held key codes; use a spread to make a mutable copy. */
  toArray(): readonly KeyCode[] {
    return this.#codes;
  }

  /** Serialize as an array of key codes. */
  toJSON(): readonly KeyCode[] {
    return this.#codes;
  }

  [Symbol.iterator](): IterableIterator<KeyCode> {
    return this.#codes[Symbol.iterator]();
  }
}

/** Physical mouse buttons, independent of keyboard key codes. */
export type MouseButtonCode = "Left" | "Right" | "Middle" | "Back" | "Forward" | `Other${number}`;
let currentKeys = new PressedKeys();
let currentMouseButtons: readonly MouseButtonCode[] = Object.freeze([]);
export let previousKeys = currentKeys;
export let previousMouseButtons = currentMouseButtons;
let currentMouseButtonsReleased: readonly MouseButtonCode[] = Object.freeze([]);
let currentMouseButtonsPressed: readonly MouseButtonCode[] = Object.freeze([]);
let currentMouseDelta: readonly [number, number] = Object.freeze([0, 0]);
let currentMouseCaptured = false;
let windowFocused = true;
let nativeConsoleOpen = false;
export interface PointerInput {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly pixelHeight?: number;
  readonly secondary?: boolean;
  readonly middle?: boolean;
  readonly inside: boolean;
  readonly down: boolean;
  readonly pressed: boolean;
  readonly released: boolean;
  readonly scroll: number;
  readonly text: string;
}
let pointer: PointerInput | null = null;

export interface TouchPoint {
  readonly id: number;
  readonly phase: "began" | "moved" | "stationary" | "ended" | "cancelled";
  readonly position: readonly [number, number];
  readonly delta: readonly [number, number];
  readonly pressure: number;
  readonly pen: boolean;
}
export interface PlatformCapabilities {
  readonly touch: boolean;
  readonly mouse: boolean;
  readonly keyboard: boolean;
  readonly gamepad: boolean;
  readonly haptics: boolean;
  readonly microphone: boolean;
}
export type PlatformOS = "android" | "ios" | "windows" | "linux" | "macos" | "xbox" | "unknown";
export interface SafeArea {
  readonly top: number;
  readonly right: number;
  readonly bottom: number;
  readonly left: number;
}
export interface ViewportInput extends PlatformCapabilities {
  readonly os: PlatformOS;
  readonly web: boolean;
  readonly pixelRatio: number;
  readonly width: number;
  readonly refreshRate: number | null;
  readonly insets: readonly [number, number, number, number];
}
const noTouches: readonly TouchPoint[] = Object.freeze([]);
let touches = noTouches;
let screen: ViewportInput | undefined;
let safeArea = Object.freeze<SafeArea>({ top: 0, right: 0, bottom: 0, left: 0 });
let capabilities = Object.freeze<PlatformCapabilities>({
  touch: false,
  mouse: false,
  keyboard: false,
  gamepad: false,
  haptics: false,
  microphone: false,
});

/** Logical canvas coordinates match Input.pointer and Input.touches. */
export const Display = Object.freeze({
  get width() {
    return screen?.width ?? pointer?.width ?? 1280;
  },
  height: 720,
  get pixelRatio() {
    return screen?.pixelRatio ?? 1;
  },
  get refreshRate() {
    return screen?.refreshRate ?? null;
  },
  get safeArea() {
    return safeArea;
  },
  get orientation(): "portrait" | "landscape" {
    return Display.width < 720 ? "portrait" : "landscape";
  },
});
export const Platform = Object.freeze({
  get os(): PlatformOS {
    return screen?.os ?? "unknown";
  },
  get runtime(): "native" | "web" {
    return screen?.web ? "web" : "native";
  },
  get capabilities() {
    return capabilities;
  },
});

/** @internal Initialize once per mod, then update only when the viewport changes. */
export function _updateViewport(value?: ViewportInput) {
  const [top, right, bottom, left] = value?.insets ?? [0, 0, 0, 0];
  if (
    top !== safeArea.top ||
    right !== safeArea.right ||
    bottom !== safeArea.bottom ||
    left !== safeArea.left
  )
    safeArea = Object.freeze({ top, right, bottom, left });
  if (
    value?.touch !== screen?.touch ||
    value?.mouse !== screen?.mouse ||
    value?.keyboard !== screen?.keyboard ||
    value?.gamepad !== screen?.gamepad ||
    value?.haptics !== screen?.haptics ||
    value?.microphone !== screen?.microphone
  )
    capabilities = Object.freeze({
      touch: !!value?.touch,
      mouse: !!value?.mouse,
      keyboard: !!value?.keyboard,
      gamepad: !!value?.gamepad,
      haptics: !!value?.haptics,
      microphone: !!value?.microphone,
    });
  screen = value;
}

/** @internal Refresh before any component lifecycle hooks or public tick handlers. */
export function _updateInput(
  keys: readonly KeyCode[],
  mouseDelta: readonly [number, number],
  mouseCaptured: boolean,
  mouseButtons: readonly MouseButtonCode[] = [],
  mouseButtonsPressed: readonly MouseButtonCode[] = [],
  frame?: controllers.ControllerFrame,
  mouseButtonsReleased: readonly MouseButtonCode[] = [],
  cursor?: PointerInput,
  focused = true,
  consoleOpen = false,
  contacts?: readonly TouchPoint[],
  viewport?: ViewportInput,
): void {
  if (viewport) _updateViewport(viewport);
  touches =
    contacts?.length && !consoleOpen
      ? Object.freeze(
          contacts.map((t) =>
            Object.freeze({
              ...t,
              position: Object.freeze([...t.position] as [number, number]),
              delta: Object.freeze([...t.delta] as [number, number]),
            }),
          ),
        )
      : noTouches;
  windowFocused = focused;
  nativeConsoleOpen = consoleOpen;
  pointer = cursor ? Object.freeze({ ...cursor }) : null;
  controllers.refresh(
    frame,
    mouseCaptured && (mouseButtonsPressed.length > 0 || Math.hypot(...mouseDelta) > 1),
  );
  previousKeys = currentKeys;
  previousMouseButtons = mouseCaptured ? currentMouseButtons : [];
  currentMouseButtonsReleased = Object.freeze(
    mouseCaptured ? [...new Set(mouseButtonsReleased)] : [],
  );
  currentKeys = new PressedKeys(keys);
  currentMouseDelta = Object.freeze(mouseCaptured ? [mouseDelta[0], mouseDelta[1]] : [0, 0]);
  currentMouseCaptured = mouseCaptured;
  currentMouseButtons = Object.freeze(mouseCaptured ? [...new Set(mouseButtons)] : []);
  currentMouseButtonsPressed = Object.freeze(
    mouseCaptured ? [...new Set(mouseButtonsPressed)] : [],
  );
}

/** Read-only input for the latest engine tick, available throughout the mod. */
export const Input = Object.freeze({
  /** True while the player window is focused, including use of its console. */
  get focused(): boolean {
    return windowFocused;
  },
  get consoleOpen(): boolean {
    return nativeConsoleOpen;
  },
  /** Absolute pointer in 720-height screen units when a window requests pointer or text mode. */
  get pointer(): PointerInput | null {
    return pointer;
  },
  /** Ordered contact samples, including taps that begin and end in one tick. */
  get touches(): readonly TouchPoint[] {
    return touches;
  },
  ...actionBindings,
  get gamepads() {
    return controllers.pads;
  },
  get connectedGamepads() {
    return controllers.connected;
  },
  get disconnectedGamepads() {
    return controllers.disconnected;
  },
  get mouseButtonsReleased() {
    return currentMouseButtonsReleased;
  },
  wasMouseButtonReleased(button: MouseButtonCode): boolean {
    return currentMouseButtonsReleased.includes(button);
  },
  isKeyDown(key: KeyCode): boolean {
    return currentKeys.isPressed(key);
  },
  wasKeyPressed(key: KeyCode): boolean {
    return controllers.keyDown.has(key);
  },
  wasKeyReleased(key: KeyCode): boolean {
    return controllers.keyUp.has(key);
  },
  rumble(
    id: string,
    { low, high, durationMs }: { low: number; high: number; durationMs: number },
  ): void {
    _requireClient("Input.rumble");
    if (
      ![low, high, durationMs].every(Number.isFinite) ||
      low < 0 ||
      low > 1 ||
      high < 0 ||
      high > 1 ||
      durationMs < 0 ||
      durationMs > 5000
    )
      throw new RangeError("Invalid rumble intensity or duration");
    _command({ type: "Rumble", id, low, high, duration_ms: Math.round(durationMs) });
  },
  /** Held physical mouse buttons, empty while uncaptured. */
  get mouseButtons(): readonly MouseButtonCode[] {
    return currentMouseButtons;
  },
  /** Press edges since the last tick, including clicks released between ticks. */
  get mouseButtonsPressed(): readonly MouseButtonCode[] {
    return currentMouseButtonsPressed;
  },
  isMouseButtonDown(button: MouseButtonCode): boolean {
    return currentMouseButtons.includes(button);
  },
  wasMouseButtonPressed(button: MouseButtonCode): boolean {
    return currentMouseButtonsPressed.includes(button);
  },
  /** Immutable held-key snapshot; retain this value to preserve input across awaits. */
  get keysPressed(): PressedKeys {
    return currentKeys;
  },
  /** Relative motion for this tick only, in pixels; zero while uncaptured. */
  get mouseDelta(): readonly [number, number] {
    return currentMouseDelta;
  },
  /** Whether the player owns mouse capture for this tick. */
  get mouseCaptured(): boolean {
    return currentMouseCaptured;
  },
  /** Whether this physical key is held in the latest tick. */
  /** @deprecated Use isKeyDown for held keys or wasKeyPressed for edges. */
  isPressed(key: KeyCode): boolean {
    return currentKeys.isPressed(key);
  },
  /** Whether any supplied key is held; false with no arguments. */
  isAnyPressed(...keys: KeyCode[]): boolean {
    return currentKeys.isAnyPressed(...keys);
  },
  /** Whether every supplied key is held; true with no arguments. */
  areAllPressed(...keys: KeyCode[]): boolean {
    return currentKeys.areAllPressed(...keys);
  },
  /** Whether either Shift key is held. */
  isShiftPressed(): boolean {
    return currentKeys.isShiftPressed();
  },
  /** Whether either Control key is held. */
  isControlPressed(): boolean {
    return currentKeys.isControlPressed();
  },
  /** Whether either Alt key is held (including the physical AltGr position). */
  isAltPressed(): boolean {
    return currentKeys.isAltPressed();
  },
  /** Whether either Super key (Windows / Command) is held. */
  isSuperPressed(): boolean {
    return currentKeys.isSuperPressed();
  },
});
