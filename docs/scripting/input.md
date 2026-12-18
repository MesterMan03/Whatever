# `Input`

Import `Input` from `@whatever-engine/api` to read the latest tick's keyboard and
mouse state from any function, including component lifecycle hooks. No
`Engine.on("tick")` subscription is required. The runtime updates input before
component synchronization, `onEnable`, `start`, component ticks and public tick
handlers. The object and all exposed snapshots are read-only at runtime and in
TypeScript.

| Member | Result |
|---|---|
| `Input.keysPressed` | Immutable `PressedKeys` snapshot for the current tick |
| `Input.isKeyDown(key: KeyCode)` | Whether the physical key is held |
| `Input.isAnyPressed(...keys: KeyCode[])` | Whether any supplied key is held |
| `Input.areAllPressed(...keys: KeyCode[])` | Whether every supplied key is held |
| `Input.isShiftPressed()` / `Input.isControlPressed()` | Whether either side of the modifier is held |
| `Input.isAltPressed()` / `Input.isSuperPressed()` | Whether either side of the modifier is held |
| `Input.mouseDelta` | Frozen `readonly [number, number]` for this tick's relative motion |
| `Input.mouseCaptured` | Whether the player owns mouse capture |
| `Input.mouseButtons` | Frozen held `MouseButtonCode[]` (`Left`, `Right`, `Middle`, `Back`, `Forward`, `Other${number}`) |
| `Input.mouseButtonsPressed` | Frozen press edges collected since the preceding tick, including quick clicks |
| `Input.isMouseButtonDown(button)` | Whether the button is held |
| `Input.wasMouseButtonPressed(button)` | Whether a press occurred during this tick |

Mouse buttons are empty while uncaptured, on a headless server, or while the console is open. Capture loss clears held buttons and pending presses. Retain an array snapshot before awaiting; press edges last one tick, so component hooks can consume them synchronously.

The key queries share `PressedKeys`' typed key names and held-state semantics.
Before the first tick, keys are empty, mouse motion is `[0, 0]`, and capture is
false. Headless server input stays empty and uncaptured. Uncaptured ticks always
report zero mouse motion.

`Input` is a shared live view. After an `await`, it reports the latest received
tick. To retain the original input, save `const keys = Input.keysPressed` and
`const mouse = Input.mouseDelta` before awaiting; those snapshots never change.
Mouse deltas in this object cover one tick, while a busy tick handler's existing
`mouseDelta` argument still accumulates motion from skipped ticks.

## Tick keyboard input: `PressedKeys` and `KeyCode`

`Input.keysPressed` (also `tick.keysPressed`) is an immutable `PressedKeys` snapshot. Its query methods accept
the exported `KeyCode` string union, so TypeScript suggests supported names and
rejects typos. The union covers all 194 physical key codes emitted by the engine's
current winit version: letters (`KeyA`–`KeyZ`), digits (`Digit0`–`Digit9`), arrows,
punctuation, left/right modifiers, navigation keys, numpad, `F1`–`F35`, international,
media and system keys. Codes describe physical positions, independent of the
active keyboard layout; `KeyW` is the key at the QWERTY W position.

```ts
Engine.on("tick", () => {
  const forward = Input.isAnyPressed("KeyW", "ArrowUp");
  const sprinting = forward && Input.isShiftPressed();
  const controlS = Input.isControlPressed() && Input.isKeyDown("KeyS");
  const leftControlS = Input.areAllPressed("ControlLeft", "KeyS");
});
```

| Member | Result |
|---|---|
| `isPressed(key: KeyCode)` | Whether the key is held |
| `isAnyPressed(...keys: KeyCode[])` | Whether at least one key is held; false with no arguments |
| `areAllPressed(...keys: KeyCode[])` | Whether every key is held; true with no arguments |
| `isShiftPressed()` | Either `ShiftLeft` or `ShiftRight` |
| `isControlPressed()` | Either `ControlLeft` or `ControlRight` |
| `isAltPressed()` | Either `AltLeft` or `AltRight`, including the physical AltGr position |
| `isSuperPressed()` | Either `SuperLeft` or `SuperRight` (Windows / Command) |
| `includes(key: KeyCode)` | Compatibility alias for `isPressed(key)` |
| `size` | Number of distinct held keys |
| `toArray()` | Frozen `readonly KeyCode[]` |
| `[Symbol.iterator]()` | Iterate held codes with `for...of` or `[...keys]` |
| `toJSON()` | Serialize as an array of key codes |

These methods report held state, so they stay true on successive ticks while a
key remains down. They do not detect a new press or release. Each snapshot stays
unchanged across awaits; a busy async handler receives the latest held keys on
its next invocation. Server ticks contain an empty snapshot.

Existing `keysPressed.includes("KeyW")` checks keep working and gain autocomplete.
The payload is no longer an array: use `keys.size` for its count,
`keys.toArray()` for read-only array operations, or `[...keys]` for a mutable copy.
`new PressedKeys(codes)` also creates an independent snapshot from a
`readonly KeyCode[]` (default: empty). The internal `Tick` delivery contains a
`keys_pressed` array. The SDK wraps it as `keysPressed` for tick handlers.

## Mouse capture

Mouse motion is relative and only delivered while the player owns mouse capture.
`mouseCaptured` is false and `mouseDelta` is `[0, 0]` while uncaptured, while the
console is open, or while the editor owns input. Release also clears accumulated
motion for busy async tick handlers; it cannot be replayed after console/editor
interaction. Held keys retain their normal focus/console behavior.

## Controllers and actions

Use one action per intent. Here the same action works with a key, a mouse button or an analog trigger.

```ts
import { Input } from "@whatever-engine/api"
const controls = Input.defineActions({
  confirm: Input.button(Input.key("Enter"), Input.mouseButton("Left"), Input.triggerButton("right", 0.6))
})
```

- `wasPressed` and `wasReleased` report individual binding edges, including mouse taps completed between ticks. `becameDown` and `becameUp` compare the combined held state at consecutive ticks. Pressing a second binding while holding the first keeps the action down.
- `Input.triggerButton(side, threshold)` is down at or above the threshold, which defaults to 0.5 and must be greater than zero and at most one. For an analog value use `Input.axis(Input.trigger(side))`.
- `Input.isKeyDown` is the held-key query. `Input.isPressed` is the legacy spelling. `Input.wasMouseButtonReleased(button)` and `Input.mouseButtonsReleased` complement the press edges. Losing capture clears the mouse state.

Each client tick includes a `controllers` snapshot. `Input.gamepads` contains connected devices with
opaque connection IDs. `connectedGamepads` and `disconnectedGamepads` list IDs since the last tick.
Snapshots can be retained across awaits. Keyboard `wasKeyPressed/wasKeyReleased` and pad
`wasPressed/wasReleased` report edges once per tick, including a press followed by a release.
Readers do not consume them. `Input.isKeyDown(key)` and `pad.isDown(button)` query held state.
Mouse capture does not gate controllers. A headless server has no local controllers.
On iOS the player samples connected extended gamepads. On Android the first joystick or
gamepad input registers the device. Both mobile players clear controller state on suspension.

```ts
const controls = Input.defineActions({
  move: Input.vector2(Input.keys2D({up:"KeyW", down:"KeyS", left:"KeyA", right:"KeyD"}), Input.stick("left")),
  jump: Input.button(Input.key("Space"), Input.padButton("south")),
  brake: Input.axis(Input.trigger("left")),
});
```

Sticks are signed pairs with positive Y up. Analog triggers range from zero to one. Vector bindings
apply a radial deadzone and rescale the remaining range. The strongest vector wins, and diagonal
keyboard movement has unit length. Multiply stick look speed by tick delta. Mouse motion is already
a per-tick delta. An action map belongs to its mod. Pass `{gamepadId: pad.id}` to limit pad bindings
to one connection. Keyboard bindings remain available. Button edges indicate a transition on any
bound input. Use `action.rebind(...bindings)` to replace bindings and `action.prompt()` for a device,
text label and optional glyph key for the last active input type. An unbound action returns null.
`Input.rumble(id, {low, high, durationMs})` sends a client-only `Rumble` command with strengths
from zero to one and duration from zero to 5000 ms. Unsupported and disconnected pads ignore it.

## Touch input, display and platform

WebGPU and desktop players collect touch contacts in game, default, pointer and text modes. Read `Input.touches` before awaiting. It is an immutable list of `TouchPoint` samples for this simulation tick. A contact may begin and end in the same tick, so process samples in order. Retain ownership by ID until the contact ends or is cancelled. Release any controls when the console opens or the game loses focus or suspends.

| TouchPoint member | Meaning |
| --- | --- |
| `id` | Numeric browser pointer ID for this contact. It can be reused after release. |
| `phase` | `began`, `moved`, `stationary`, `ended` or `cancelled`. Movement between ticks can be combined with the final sample. |
| `position`, `delta` | Read-only pairs in logical screen units. The origin is at the top left. Right and down are positive. A captured finger can travel beyond the canvas. |
| `pressure`, `pen` | Normalized pressure from 0 to 1 and whether the device reports a pen. Desktop uses 1 when pressure is unavailable. Desktop contacts currently have `pen: false` because winit supplies no tool classification. |

On the web in pointer and text modes the first finger also operates `Input.pointer`. Desktop systems can synthesize mouse events. Use one source per control to avoid double activation.

```ts
import { Display, Engine, GestureTracker, Input, Platform, Time } from "@whatever-engine/api";

const gestures = new GestureTracker();
Engine.on("tick", () => {
  if (!Input.focused || Input.consoleOpen) {
    gestures.reset();
    return;
  }
  if (Platform.capabilities.touch) {
    for (const gesture of gestures.update(Input.touches, Time.deltaSeconds)) {
      if (gesture.kind === "tap" && gesture.position[1] >= Display.safeArea.top)
        Engine.log("info", "Tapped at " + gesture.position.join(", "));
    }
  }
});
```

A `GestureTracker` is optional. Feed each tracker one complete input tick at a time and reset it when changing screens. The returned `Gesture` list contains `tap`, `doubleTap`, `longPress`, `drag`, `swipe` or `transform`. Two taps finishing within 0.32 s and 32 logical units of each other produce a tap followed by a double tap. Long presses start at 0.45 s. Drag deltas cover a sample and swipe deltas cover the whole stroke (at least 80 units within 0.4 s). Two contacts produce a transform with center, relative pinch scale and signed rotation in radians. A shared contact cannot also trigger a tap.

`Display.width` and `Display.height` are logical dimensions with a fixed height of 720. `Display.safeArea` is a read-only `SafeArea` containing top, right, bottom and left **insets** in that same space. For example, anchor the right edge at `Display.width - Display.safeArea.right`. `Display.orientation` is `portrait` or `landscape`. `Display.pixelRatio` describes device scaling independently of render resolution. `Display.refreshRate` is in Hz or null when unavailable, including in browsers.

Read `Platform.runtime` (`web` or `native`), `Platform.os` (`PlatformOS`) and `Platform.capabilities` (`PlatformCapabilities`) from init or tick. The OS is one of android, ios, windows, macos, linux, xbox or unknown. Browser OS detection is best effort. Use the boolean touch, mouse, keyboard, gamepad, haptics and microphone flags for UI decisions. They describe likely host support. Actual device connections, permission and output availability can differ. The browser uses advertised touch points and fine pointers plus observed input. Native Android and iOS advertise touch and gamepad support together. Without a display the defaults are 1280 × 720, scale 1, no insets, unknown OS and no capabilities.

See [window pointer and text](window.md#window-pointer-and-text) for cursor coordinates, focus and text entry.
