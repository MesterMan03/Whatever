# Scripting API

## Upgrading to 0.16.1

Refresh project bindings and rebuild WebGPU exports with the matching player. [Touch input, display and platform](#touch-input-display-and-platform) are available through the existing API package. Games choose their own control layout.

## Upgrading to 0.16.0

Refresh the SDK binding with Studio or `wmod project bind-sdk .` and rebuild exports with matching player libraries. Existing scripts keep their tick and scene access behavior. [Orchestra](#orchestra) adds optional native computation workers. Keep a local implementation for web exports.

## Upgrading to 0.14.0

Open the project in Studio or run `wmod project bind-sdk .` to refresh TypeScript bindings. Rebuild exports with the 0.14.0 player. For [web exports](WEB.md), disable pack password protection and keep private data out of client scripts and assets.

The first enabled camera without a texture target supplies the initial view. Keep one such camera when adding [live camera textures](SCRIPTING.md#live-camera-textures). Volumetric lighting stays off until you enable it. Games that lower the render scale now use automatic upscaler selection by default. Set `upscaler: "catmullRom"` in `Window.setPresentation()` to explicitly select the portable filter.

## Upgrading to 0.13.2

Upgrade directly from 0.12.0. Open the project in Studio or run `wmod project bind-sdk .` to refresh TypeScript bindings. Rebuild the game with the 0.13.2 player and matching native libraries. Rebuild any baked lighting that depends on a changed scene.

Screen panels stay on the display by default. Give the root panel a positive `surfaceScale` and a mesh or sprite to move that group into the world. Enable pointer and text input only while the UI needs them. If a mod needs the microphone, declare its request and handle refusal and unsupported platforms.

## Upgrading to 0.12.0

Open the workspace in Studio to refresh the SDK used by TypeScript. Rebuild the game so the player and its embedded runtime match. Existing assets, component IDs and saved data need no conversion for these API changes.

**Breaking changes.** The SDK no longer exports `Pending<T>` or `PendingEntity`. Entity creation, hierarchy lookups and component queries run synchronously. Remove `isPending()` checks. File access, audio loading and message requests still return promises.

Use camelCase for SDK fields, options and event names. Keep the existing spelling of component IDs, VFS paths, TOML keys, saved scene fields and your own data. For example, a camera uses `fovyDegrees` in TypeScript and `fovy_degrees` in a scene file.

| Previous script | 0.12.0 equivalent |
|---|---|
| `await Scene.createEntity().get()` or `await entity.clone().get()` | Use the returned entity directly. Removing an `await` also removes a scheduling break, so check the order of dependent work. |
| `requestComponent(...).get()` | `entity.getComponent(...)` for live edits or `entity.copyComponent(...)` to retain detached data. Custom copies contain fields. Linked entities and components remain references. |
| `requestParent()`, `requestChildren()`, `Scene.requestQuery(...)`, `Engine.requestMainCamera()` | Call `entity.getParent()`, `entity.getChildren()`, `Scene.query(...)` or `Engine.getMainCamera()` directly. |
| `Physics.defaultWorld.get()`, `body.get()` | Use `Physics.defaultWorld.resolve()` for the entity. Body commands apply immediately. Read `body.state()` for current state. |
| `mod_id`, `tick_number`, `delta_seconds`, `mod_message` | `modId`, `tickNumber`, `deltaSeconds`, `modMessage`. The same rule applies to event payloads, profiler samples, audio metadata, network schemas, console argument types and Rapier options. |
| Component getters such as `getX()` and `setText(s)` | Read `pose.position[0]` or assign `label.text = s`. Vector copy helpers and conversions remain useful. |
| Indexed query results | `Scene.query({ pose: BuiltInComponents.Transform, health: Health })` infers the named fields and includes `entity` on every row. |
| `Input.isPressed(key)` and hand-written edge tracking | `Input.isKeyDown(key)` for held keys. Use actions for keyboard, mouse and controller bindings. |
| `Message.send` and `registerMessageHandler` | `Message.request` with a reply parser and `Message.onRequest`. Return `undefined` to ignore a request. A `null` reply is now valid with these methods. |
| `Mods.list()` and `Mods.get(id)` | `Mods.all()` and `Mods.find(id)` return immediately. Missing IDs yield `null` from `find`. |

Stricter types flag invalid selectors, asynchronous draft edits, unsupported network fields and joints without a target. If a previously inferred internal type import fails, use the public namespace, for example `Physics.Vec3` or `Network.PacketInfo`. Import `AudioHandle` with `import type` and obtain one with `Audio.load`.

## Script mixins

Preview a script in [Game Assets](MODDING.md) and choose **Modify → Add
script mixin**. Studio reads the syntax tree without executing the script.
Pick a class method or top-level function. Choose **Before** (HEAD), **At the
end** (TAIL), **Every return** (RETURN) or **Wrap call**. **Create mixin**
opens a new tab with the matching selectors. When a declaration is available,
the template uses `@game` types for the selected call. Save your changes and
use **Check changes** to catch invalid selectors.

The compiler reads these decorators from exported, named classes in
`changes/mixin/<owner>/<script path>`. Use the marker names as written,
literal selectors and static handler methods. An empty class name targets
a named function declaration.

```ts
import { At, Inject, Mixin, type MixinContext } from "@whatever-engine/api";

@Mixin("Inventory")
export class StackLimit {
  @Inject("capacity", At.RETURN)
  static expand(ctx: MixinContext<unknown, { slot: number }, number>) {
    if (ctx.args.slot === 0) ctx.returnValue *= 2;
  }
}
```

`HeadContext<Self, Args, Result>` starts with an undefined return value. Wrappers and redirects expose `next()` and `original()`. Only cancellable boundary injections may cancel. Use `RedirectContext<Self, Args, Result>` for a call replacement.

`MixinContext<Self, Args, Result>` exposes `self`, live named parameters
in `args` and a writable `returnValue`. Use `{ cancellable: true }` on a
method boundary to enable `ctx.cancel(value?)`. Inject handlers run synchronously.

| Marker | Behavior |
|---|---|
| `@Inject(method, At.HEAD)` | Runs before the body, including before early returns. |
| `At.RETURN` | Runs at explicit returns and normal fallthrough. |
| `At.TAIL` | Runs at the final top-level return or final fallthrough. Early exits skip it. |
| `At.BEFORE_INVOKE`, `At.AFTER_INVOKE` | Select a call with `{ invoke: "this.compute" }`. The after hook can change its result. |
| `At.FIELD_READ`, `At.FIELD_WRITE` | Use `{ field: "this.speed" }` for a property read or the right-hand value of a simple assignment. |
| `At.CONSTANT` | Use `{ constant: 42 }` or a string literal to intercept a value. |
| `@Wrap(method)` | Return a replacement result or call `ctx.next()` to continue the wrapper chain. `ctx.original()` skips other wrappers and runs the instrumented body. |
| `@Redirect(method, { invoke: "this.compute" })` | Replace a call. `ctx.original()` evaluates the selected call with its original expressions. |

Use `WrapContext<Self, Args, Result>` for wrappers and `RedirectContext` for
redirects. Expression selectors and return hooks accept a zero-based `ordinal`.
Missing or ambiguous targets, overlapping edits and competing redirects fail
compilation. Generators and destructured parameters are unsupported. For
asynchronous logic use an async wrapper and return the promise from `next()`.

Hooks run in the target VM and use the target module's relative import directory.
Use `import type` with `@game/<owner>/<module>` for editor declarations.
Runtime imports follow the same rules as the target script. See the
[Prism example](../games/coinwatch_prism/changes/mixin/core/scripts/ProjectileWeapon.ts).

## Components and runtime

Component fields may reference a concrete component directly: `session: RunSession | null = null`.
The inspector selects entities containing that component; script code receives a lazy reference
to its mod-local instance and can call its methods (`this.session?.award(10)`).
`Type.Component(RunSession)` provides the corresponding explicit descriptor. Serialized links
contain both `$entity` and `$component`; scenes, prefabs and clones remap the entity while preserving
the required component type. Missing targets throw on access; forward/cyclic scene links are
validated atomically after instantiation. References cannot call behavior in another mod's runtime
and are not supported in network schemas. See [embedded scripting](EMBEDDED_SCRIPTING.md).

By default, each scripted mod runs in an isolated QuickJS Wasm instance.
Trusted Windows x64 and Xbox builds can use JavaScriptCore instead.
Both backends use the same SDK. The embedded TypeScript compiler transforms distributed JS/TS/JSON source
on the destination machine without a development toolchain. Native SDK calls execute
synchronously against authoritative engine state.

`Prefab.spawn(path): PrefabInstance` creates an independent hierarchy immediately,
with `root`, `get(scriptId)`, `entities()`, `entityCount`, `path` and `loadTime`.
Creation is atomic and enforces direct mod dependencies. See [assets](ASSETS.md).

```ts
import { Engine, Input, Time, Window, File, Scene, EntityRef, Physics, Mods, Message, Console, Audio } from "@whatever-engine/api";
```

The engine embeds the API and resolves `@whatever-engine/api` before mod code.
Leave this import external in mod bundles; npm installation is only for editor
types. Local JS/TS/JSON modules must remain inside the current mod. Package imports,
host built-ins and external URLs are denied. See [runtime policy](SANDBOX.md).

---

## `Engine`

### `Engine.mode`

Read-only `"client" | "server"`, available during top-level mod evaluation as well as event handlers. The VM bootstrap sets it before importing the mod. `init` includes the same `mode` alongside `modId` and `engineVersion`. When a project is loaded, `gameVersion` gives the project’s `[build].version` on desktop, server and Xbox. The numeric `buildNumber` (wire field `build_number`) is fixed in an export. Studio and source runs report the latest successful host build, or 0 before the first build. Loose `--mods` runs omit both fields. The console command `version` reports these values alongside the engine version.

Simulation ticks run on a separate engine worker. Mods execute directly in dependency order; native calls take effect before returning. The server runs this worker without a window, GPU or audio output device. FPS and vsync affect presentation only. Invalid tick rates (nonpositive, nonfinite or unrepresentable) are logged and ignored.

Window and audio methods, `Engine.setFpsCap`, `setVsync`, `setMainCamera`, `getMainCamera` and `clearCamera` reject use in server mode. ECS component data, native physics and entity operations remain available there, including components a client may later render.

### `Engine.on(event, handler)` → `() => void`

Call the returned function to unsubscribe. Components can keep it in a private field and call it in `destroy()`. Tick handlers serialize their own async work. Other events deliver immediately and log rejected promises. Finish essential saves before exit because shutdown does not wait for future ticks.

The first handler for each event also sends a `Subscribe`
message to the engine automatically (except `modMessage`, which is routed
unconditionally). Every mod receives ticks for component lifecycle scheduling, even without
a public tick listener. Async tick handlers may span ticks; a still-running handler
is skipped until it finishes. Its next invocation accumulates simulation time and
mouse deltas from skipped ticks, with the latest held keys and global tick number.

```ts
Engine.on("init", ({ modId, gameVersion, engineVersion, mode }) => {
  Engine.log("info", `loaded as ${modId}, game ${gameVersion ?? "dev"}, engine v${engineVersion}`);
});

Engine.on("exit", ({ exitCode }) => {
  Engine.log("info", `shutting down (code ${exitCode})`);
});

Engine.on("tick", () => {
  // Input and Time are available in any function, including component hooks.
  // Engine data queries and mutations take effect immediately.
});
```

The engine loads discovered component classes and the entry module before sending
`Init`, after native runtime readiness (including the client window). Module
initialization must complete; use `init` for work waiting on later events/timers.

### Events

| Event | Payload | Description |
|---|---|---|
| `init` | `{ modId, engineVersion, gameVersion?, buildNumber?, mode }` | Fired once after engine initialization; server has no window |
| `exit` | `{ exitCode }` | Fired on shutdown; VM is released after exit delivery |
| `suspending` / `resumed` | `{}` | Host lifecycle notifications before suspension and after resuming |
| `tick` | `{ tickNumber, deltaSeconds, keysPressed, mouseDelta, mouseCaptured, mouseButtons, mouseButtonsPressed, mouseButtonsReleased }` | Runs on ticks when this handler is free; no overlapping invocations |
| `modMessage` | `{ sourceModId, message, requestId? }` | Message from another mod (see `Message`) |
| `physics` | `{ event: Physics.Event }` | Native collision/contact-force event after physics |

### Tick keyboard input: `PressedKeys` and `KeyCode`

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

### `Engine.log(level, message)`

Send a log message through the engine's logger. Output includes timestamp and mod ID.

```ts
Engine.log("info",  "everything is fine");
Engine.log("warn",  "something looks off");
Engine.log("error", "something broke");
```

| Parameter | Type | Values |
|---|---|---|
| `level` | `string` | `"info"` \| `"warn"` \| `"error"` |
| `message` | `string` | Arbitrary log text |

The embedded SDK receives native performance samples; there is no separate host protocol.
Mouse motion is relative and only delivered while the player owns mouse capture.
`mouseCaptured` is false and `mouseDelta` is `[0, 0]` while uncaptured, while the
console is open, or while the editor owns input. Release also clears accumulated
motion for busy async tick handlers; it cannot be replayed after console/editor
interaction. Held keys retain their normal focus/console behavior.

Rendering interpolates local poses for the camera, objects and lights on a shared
fixed tick schedule. Expect roughly one tick of visual delay plus an allowance
for producing the snapshot. An early publication lets the previous transition
finish. During a stall the view holds the latest known pose. A tick rate change
resets interpolation. ECS queries, physics and script timing are unchanged.
FPS caps set a maximum presentation rate. VSync, display refresh, GPU load and
OS scheduling can keep measured FPS below that limit.

### `Engine.setTickRate(ticksPerSecond)`

Override the game tick rate at runtime. Takes effect on the next tick.

```ts
Engine.setTickRate(60); // 60 ticks per second
```

The default tick rate is set by `tick_rate` in `core/meta.toml` (default: 60).

### `Engine.setFpsCap(fps)`

Set a maximum frames-per-second limit. Pass `null` to remove the cap (uncapped).
When a cap is set the engine uses `ControlFlow::WaitUntil` for precise frame pacing;
without a cap the GPU present (vsync) is the only pacing mechanism.

```ts
Engine.setFpsCap(60);   // cap at 60 FPS
Engine.setFpsCap(null); // uncapped
```

### `Engine.setVsync(enabled)`

Enable or disable vertical sync. Takes effect immediately by reconfiguring the wgpu
surface present mode (`AutoVsync` / `AutoNoVsync`).

```ts
Engine.setVsync(true);  // on (default)
Engine.setVsync(false); // off
```

### `Engine.setMainCamera(entityOrId)`

Designate an entity as the scene's active camera.  The entity must have both
`core:camera` and `core:transform` components attached; the engine reads them
every frame to produce the view-projection matrix.

Only this camera drives the screen. Additional cameras can render to
[material textures](SCRIPTING.md#live-camera-textures) without changing the active camera.
Accepts `Entity`, `EntityRef`, or an opaque ID string. Cameras
can be created, configured and selected in the same synchronous callback.

```ts
const cam = Scene.createEntity();
cam.setComponent(new BuiltInComponents.Transform({ position: [0, 5, 10] }));
cam.setComponent(new BuiltInComponents.Camera({ fovyDegrees: 60 }));
Engine.setMainCamera(cam);
```

Multiple camera entities can coexist in the scene; only the designated one is
rendered.  If no camera is set, or if the entity dies, the screen clears to
black and a warning overlay is displayed.

### `Engine.getMainCamera()` → `Entity | null`

Read the current camera from the committed revision plus local camera commands. Useful for restoring the
previous view after a mod temporarily installs a camera. Available on the client only.

### `Engine.clearCamera()`

Remove the active camera.  The screen clears to black and shows a "no active
camera" warning until `Engine.setMainCamera` is called again.

```ts
Engine.clearCamera();
```

---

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

## Application lifecycle and saves

`Engine.on("suspending", callback)` runs on a host suspend notification before the simulation
stops ticking. `Engine.on("resumed", callback)` runs on return before the next tick.
Merely switching focus is separate. A host without suspend notifications may never deliver either
event. Input is reset and the tick deadline is restarted. Suspended time does not advance physics
or tick-based timers. Save during play as well; the OS can terminate the process without a callback.
`File.writeAtomic(path, data)` uses the ordinary per-game, per-mod sandbox and resolves after
replacement. The native `FileWrite` command accepts `atomic: true` to stage the UTF-8 data beside
the destination and rename it after writing. This protects the last complete file on write failure.

## `Input`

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

## Touch input, display and platform

WebGPU players collect touch and pen contacts in game, default, pointer and text modes. Read `Input.touches` before awaiting. It is an immutable list of `TouchPoint` samples for this simulation tick. Other players currently return an empty list. A contact may begin and end in the same tick, so process samples in order. Retain ownership by ID until the contact ends or is cancelled. Release any controls when the console opens or the game loses focus or suspends.

| TouchPoint member | Meaning |
| --- | --- |
| `id` | Numeric browser pointer ID for this contact. It can be reused after release. |
| `phase` | `began`, `moved`, `stationary`, `ended` or `cancelled`. Movement between ticks can be combined with the final sample. |
| `position`, `delta` | Read-only pairs in logical screen units. The origin is at the top left. Right and down are positive. A captured finger can travel beyond the canvas. |
| `pressure`, `pen` | Normalized browser pressure from 0 to 1 and whether the device reports a pen. Pressure may be constant. |

In pointer and text modes the first finger also operates `Input.pointer`. Use one source per control to avoid double activation. In game mode touches never press a mouse button or request pointer lock. A second finger can control a camera while the first moves a character.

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

## `Orchestra`

Use Orchestra for CPU work that can finish on a later tick. Good candidates include evaluating navigation routes, generating chunks and scoring possible AI moves. Keep input, scene changes and physics queries in the mod's owning VM. A **Conductor** schedules ready jobs on a bounded pool of **Musicians**. A **Composition** identifies a synchronous calculation in a module. A **Performance** is one run you can await or cancel.

### Compute independent results and combine them

Put the following code in a side-effect-free module such as `scripts/paths.ts`. Import `Orchestra` by name from the SDK and declare each composition as a top-level exported constant. The embedded compiler records the module and export. Each worker loads that module and its imports independently. Keep the module pure because a Musician may reuse it across calls.

```ts
import { Orchestra } from "@whatever-engine/api";

type Paths = { left: number[]; right: number[] };
export const cost = Orchestra.compose((paths: Paths, side: keyof Paths) =>
  paths[side].reduce((sum, step) => sum + step * step, 0)
);
export const choose = Orchestra.compose((left: number, right: number) =>
  left <= right ? "left" : "right"
);
export const route = Orchestra.score<Paths, string>((s, input) => {
  const left = s.add(cost, input, "left");
  const right = s.add(cost, input, "right");
  return s.add(choose, left, right);
});
```

Call `const run = route.play(paths)` from the client or server. Keep using the current path until `await run` returns the chosen side. The two costs can overlap. The choice runs on a worker once both have finished, with arguments in declaration order. The reusable `Score<I, R>` snapshots its input once and returns only the final value to the mod. Return the last node and use every node in the graph. Use `score.play(input, scope?, options?)` to attach the run to a lifetime.

For a one-off graph, return `scope.play(choose, a, b)` from an `Orchestra.ensemble(scope => …)` block where `a` and `b` are the results of calling `scope.play(cost, paths, side)` for each side. Pass the performances directly so the scheduler sees the dependencies before any await. The SDK batches calls made in the same scope before its next microtask flush. Inputs from other batches resolve first. A batch delivers its results together.

- `Orchestra.compose(fn)` creates a `Composition<Args, Result>`. For a plain exported function use `Orchestra.composition<[number], number>("scripts/math.ts", "square")`. Paths start at the mod root and must name a compiled module in that mod.
- `task.play(...args)`, `Orchestra.play(task, ...args)` and `Orchestra.perform(task, ...args)` schedule a composition. `task.schedule(...args)` describes work for `Orchestra.chord({ a: first.schedule(x), b: second.schedule(y) }).finale(combine).play()`. The finale receives one object with the named results.
- `Orchestra.map(items, task, ...extra)` splits the input into up to 32 chunks and preserves item order. `Orchestra.reduce(items, task, initial)` combines chunks in a tree. Use an associative operation and allow for floating point rounding. An empty input returns the initial value.
- `Orchestra.available` is false in a web player. Run the same pure functions locally there. For small inputs, measure serialization, worker startup and tick delivery before choosing the parallel path.

### Scope and cancellation

`Orchestra.play(block, options?)` and `Orchestra.ensemble(block, options?)` run the block on the owning VM with a child `Ensemble`. The async block coordinates work. Only compositions run on Musicians. A scope waits for its children and cancels outstanding siblings when a child failure is delivered. Use `Orchestra.supervise(block)` to let independent children finish, and handle each error when awaiting the child. Use the supplied scope's methods to attach work to it. Calls on `Orchestra` itself belong to the mod root.

- `Component.orchestra` owns work until component disposal. An ensemble exposes `active`, `cancel()`, `join()`, `play`, `perform`, `ensemble`, `supervise`, `map`, `reduce`, `rest` and `refrain`.
- `scope.rest(ms)` uses simulation time. `scope.refrain(hz, block)` starts immediately and waits for both the interval and the preceding iteration's children before repeating. Cancel its performance to stop.
- `PerformanceOptions.supersede` cancels the previous run with that key in the same scope. `urgency` accepts `"urgent"`, `"normal"` or `"background"`. `deadlineMs` can shorten the scheduling delay hint. Neither guarantees completion by a particular time. The Conductor considers waiting time and estimates the longest remaining dependency path using measured costs.
- `await performance` returns a value or throws. `await performance.join()` waits for settlement, including failure or cancellation. Read `result` only when `completed` is true. `status` is `queued`, `running`, `completed`, `cancelled` or `failed`. Running covers the submitted batch, including dependency waits.
- `cancel()` rejects the performance with `Cancelled`. The engine skips pending work and discards late results. A calculation already executing can finish. Check `scope.active` after awaiting unrelated promises before changing game state.

### Data and limits

Pass plain objects, arrays, strings, booleans, finite numbers, null, undefined or numeric typed arrays (8/16/32-bit integers, Uint8ClampedArray, Float32Array and Float64Array). Avoid cycles, class instances, functions and promises. Worker returns obey the same rules. Send identifiers or selected fields in place of live entities. A worker cannot access the world or other native services.

`Orchestra.harmony(value)` takes a reusable snapshot. Passing the same `Harmony<T>` multiple times within a batch shares one encoded input. Each worker gets its own decoded data. Call `release()` to discard the stored snapshot. `Orchestra.pass(value)` creates a single-use `Baton<T>` that releases its snapshot on consumption. The original buffer stays attached. Both operations copy data.

`Orchestra.musicians` reports the automatic worker capacity without starting the pool. Native players use the available logical CPU count minus two, bounded to 1–32. A 32-thread machine can use 30 Musicians. Web players report zero. A process can set `WHATEVER_ORCHESTRA_LIMIT` to a positive integer before launch to lower the ceiling for profiling. Mods submit jobs and never assign threads. The actual overlap depends on the number, cost and dependencies of ready jobs.

The native player starts the pool on demand. A Musician creates its isolated VM on first use and releases it after 20 seconds without work. Keep reusable state in worker modules only as a cache.

One batch allows 256 jobs, 256 arguments per job, 4,096 encoded inputs and 4 MiB total encoded inputs plus results, including intermediate values. The queue holds up to eight batches per mod and 32 per simulation. Oversized or excess work fails. The SDK polls up to four completed batches per mod per tick without waiting. Submit chunks sized for your tick budget.

### Measuring worker time

`Orchestra.latest()` and `performance.stats` on a submitted job expose `OrchestraStats` after delivery. `jobs`, `musicians` and `peak` describe graph size, pool width and maximum overlapping job intervals. `elapsedMs` measures graph time and `busyMs` sums job durations, which can overlap. `startMs`, `jobMs` and `lanes` are in node order, with a null lane for a skipped node. `deliveryMs` measures the successful poll and SDK processing. Measure from submission to await separately for end-to-end latency including the wait for a tick. The desktop [F3 profiler](PROFILING.md) also shows the most recent jobs under Scripts.

See [Riverkin](../games/riverkin/README.md) for a live comparison of worker and inline planning, including a desktop replay and a check of every computed route.

## `Time`

Import `Time` from `@whatever-engine/api` to read simulation timing anywhere.
It updates alongside `Input` before component hooks and tick handlers, even
without a tick listener. Both properties are read-only.

| Member | Result |
|---|---|
| `Time.tickNumber` | Latest engine tick number; zero before the first tick |
| `Time.deltaSeconds` | Simulation interval for this tick in seconds; zero before the first tick |

Timing advances on clients and headless servers. `deltaSeconds` uses the current
tick's configured interval; a tick-rate change appears with the next tick. It
does not measure wall-clock time and does not accumulate skipped async ticks.
Existing `tick.deltaSeconds` and `Component.tick(deltaSeconds)` arguments retain
their accumulated-time behavior. Save timing values before an `await` when they
must stay associated with that invocation.

```ts
import { Component, Input, Time } from "@whatever-engine/api";

export class Movement extends Component {
  override tick() {
    if (!Input.isKeyDown("KeyW")) return;
    const speed = Input.isShiftPressed() ? 6 : 3;
    this.entity.editComponent("core:transform", (transform) => {
      transform.position[2] -= speed * Time.deltaSeconds;
    });
  }
}
```

## `Window`

In [web builds](WEB.md), the host page controls the canvas dimensions, fullscreen and refresh rate. Use a second pause key alongside Escape for embedded play. The player updates the page title and supports input mode, FPS cap and presentation scale requests.

### `Window.editText(text, maxLength = 4096)`

Opens an Xbox system text box with the supplied draft. The promise resolves to the edited string on confirmation (including an empty string) or `null` on cancellation. Only the requesting mod receives the result. The Xbox player routes input to the editor while it is open. The simulation keeps running, so pause your own scene if appropriate and ignore replies to a stale document. The limit is 1 to 16,384 UTF-16 code units including the original text. Handle rejection if a dialog is already open, the input is invalid or the client has no system editor. Desktop and web clients can use text input mode.

### `Window.setTitle(title)`

Change the title of the active window.

```ts
Window.setTitle("My Game — Level 1");
```

### `Window.setSize(width, height)`

On desktop this requests a new inner window size in physical pixels. It has no effect in a fullscreen mode.

On Xbox the panel and screen UI always fill the TV at the title's output resolution. This request fits the 3D image to the supplied dimensions at the panel aspect ratio, bounded to 50–100% of each output dimension. A zero width or height leaves the current size in place. Use `Window.setPresentation` for uniform internal scaling across platforms.

```ts
Window.setSize(1280, 720);
```

### `Window.setPresentation(options?: PresentationOptions)`

Select scene rendering and presentation independently of the size of the window or TV.
The 3D camera, MSAA, light tiles and camera effects use the internal image size.
Screen panels, text and the developer console are drawn at output resolution.
Calling this method replaces the full configuration. Passing no argument restores
native rendering. Repeating an unchanged configuration preserves history.

```ts
Window.setPresentation({ upscaler: "auto", renderScale: 2 / 3, sharpness: 0.35, frameGeneration: false });
```

- `upscaler` selects `"auto"` (default), `"nis"` (NVIDIA Image Scaling),
  `"fsr1"` (AMD FidelityFX Super Resolution 1), `"fsr3"` (AMD FSR 3.1 temporal)
  or `"catmullRom"`.
  On DX12 desktop Windows Auto chooses NIS on NVIDIA and FSR 1 elsewhere.
  At full resolution only FSR 3.1 requests temporal Native AA. On Windows x64
  DX12 hardware, FSR 3.1 uses current depth, camera and mesh motion, a reactive mask
  and a subpixel sample sequence. If unavailable, scaled output falls back
  to FSR 1 on DX12, then portable Catmull-Rom.
- `renderScale` sets the fraction of each dimension from 0.5 to 1 (default 1).
  A 3840 × 2160 panel at two thirds renders the scene at 2560 × 1440.
- `sharpness` controls detail recovery during enlargement, 0 to 1 (default 0.35).
- `frameGeneration` optionally inserts a motion-compensated midpoint between two
  scene frames (default false). The Windows x64 DX12 build uses the bundled
  AMD FSR 3.1 optical flow and frame interpolation provider independently
  of scaling. Software DX12 adapters such as WARP use FSR 1 for scaled FSR 3
  requests and portable motion interpolation for frame generation.
  The UI is drawn at display resolution after each image. Generating frames
  needs a history frame, GPU time and display
  headroom. It adds presentation latency. Very fast object motion, transparency
  and newly visible areas may show artifacts. The simulation rate and the
  rendered frame limit are unchanged. VSync limits the total presentation rate.

### `Window.resetPresentation()`

Discard the previous view at a cut, teleport or jump in time. The next view renders
without interpolation. A resize, lost surface or inactive camera also invalidates history.

### `Window.setMode(mode)`

Set the window display mode.

```ts
Window.setMode("windowed");    // normal window
Window.setMode("borderless");  // borderless fullscreen (windowed fullscreen)
Window.setMode("fullscreen");  // exclusive fullscreen; falls back to borderless if unavailable
```

| Value | Description |
|---|---|
| `"windowed"` | Normal windowed mode |
| `"borderless"` | Borderless fullscreen using the current monitor |
| `"fullscreen"` | Exclusive fullscreen using the monitor's preferred video mode |

---

## Game services

Put store identifiers in `whatever.wproject` once. The client entry for `core` can then award an achievement or post a score with the same code on Steam and Game Center. This example uses a lower-is-better board measured in milliseconds. Configure both stores with that scoring rule.

```toml
[platform.steam]
app_id = 123456

[platform.steam.achievements]
first_win = "ACH_WIN"

[platform.steam.leaderboards]
fastest = "FAST"

[platform.ios]
bundle_id = "com.example.runner"
game_center = true

[platform.ios.achievements]
first_win = "runner.firstWin"

[platform.ios.leaderboards]
fastest = "runner.fastest"
```

```ts
import { Achievements, GameServices, Leaderboards } from "@whatever-engine/api";

// Call once after saving a completed run locally.
export function wonRace(elapsedMs: number) {
  if (!GameServices.ready) return;
  Achievements.unlock("first_win");
  Leaderboards.submit("fastest", Math.round(elapsedMs));
}

// A results screen can read these again on a later tick.
export function results() {
  return {
    medal: Achievements.status("first_win"),
    upload: Leaderboards.status("fastest"),
  };
}
```

Only a client’s `core` can use the native `game_services` operation. The engine resolves keys against the active store and pumps callbacks. Scripts never handle login credentials, raw account identifiers or SDK handles. A key can be exclusive to one store. Missing mappings, other mods, servers, unsupported targets and clients without a provider get `"unavailable"` for state and `false` for actions. Gameplay and local saves can continue offline. There is no disk queue or automatic replay after sign-in. Keep retries tied to the same player.

| API | Meaning |
|---|---|
| `GameServices.provider` | `GameProvider` is `"steam"`, `"gameCenter"` or `"none"`. |
| `GameServices.status`, `GameServices.ready` | `GameServiceStatus` is `"unavailable"`, `"loading"`, `"signedOut"` or `"ready"`. The boolean checks for `"ready"`. Reread it when opening a menu or returning from the background. |
| `Achievements.status(key)` | `AchievementStatus` is `"unavailable"`, `"loading"`, `"locked"`, `"pending"`, `"unlocked"` or `"failed"`. Game Center may still be loading achievements after login. |
| `Achievements.unlock(key)` | Returns true for an accepted, pending or already earned unlock. Wait for `"unlocked"` before showing a confirmed store reward. |
| `Achievements.show()` | Requests the current store’s achievements panel. |
| `Leaderboards.submit(key, score)` | Accepts a signed 32-bit integer and returns true if queued. Only one upload can be in flight across all boards. Steam uses KeepBest and allows ten uploads per ten minutes. Submit on results, never each tick. |
| `Leaderboards.status(key)` | `SubmissionStatus` is `"unavailable"`, `"idle"`, `"pending"`, `"submitted"` or `"failed"` for this session. A successful upload can leave the personal best unchanged. |

Use the shared panel for the achievements button. Use a provider-specific call for features that belong to one store. Calls for an inactive provider return false. Opening a panel needs a fresh, focused player press. One press can request only one panel or external link.

```ts
import { Achievements, GameCenter, GameServices, Steam } from "@whatever-engine/api";

export function onMedalsPressed() {
  return Achievements.show();
}

export function onSocialPressed() {
  if (GameServices.provider === "steam") {
    return Steam.overlayEnabled && Steam.openOverlay("friends");
  }
  return GameCenter.showDashboard();
}

export function menuChanged(visible: boolean) {
  if (GameServices.ready) GameCenter.setAccessPointVisible(visible);
  return Steam.isSteamDeck;
}
```

`Steam.openOverlay` accepts `"friends"` or `"community"`. `Steam.overlayEnabled` and `Steam.isSteamDeck` are live booleans. `GameCenter.setAccessPointVisible` controls the system shortcut independently of the dashboard. For example, show it while paused and hide it during a race. Game Center clears pending requests and cached results on account change.

Use 1–96 ASCII letters, digits, dots, underscores or hyphens per key. Quote TOML keys containing dots. Store IDs must fit 127 UTF-8 bytes and be unique within a store and category. See [setting up the stores](EXPORTS.md#steamworks-and-game-center).

## `Discord`

The core mod can set the game's playing activity through the [Discord desktop RPC protocol](https://docs.discord.com/developers/topics/rpc). This integration uses local IPC. It has no SDK, browser login, token, overlay or friends list.

### Community invites

`Discord.openInvite(code: string): boolean` asks the browser to open a server invitation. Pass only the case-sensitive invite code, with 2–64 ASCII letters, digits, hyphens or underscores. The engine builds the fixed `https://discord.gg/` destination. For example, call `Discord.openInvite("mycommunity")` from a menu button's activation handler. Opening the link leaves joining up to the player.

This works independently of Rich Presence on desktop and web. Only the core mod can make one request during a focused tick with a new pointer, key or gamepad button press. It returns false for unsupported platforms including Xbox, servers, background input, scripted steps, invalid codes and calls without a fresh press. A true result indicates a browser request. An embed may still block it, so display the invite address too.

### Rich Presence

In **Project & build settings → Build → Discord**, enter the application's public ID. To edit `whatever.wproject` directly, add this optional table with your own quoted decimal ID.

```toml
[platform.discord]
application_id = "123456789012345678"
```

Leave the field empty to disable it. Only a configured desktop client running the core mod can publish. Servers, web builds, Xbox, unconfigured games and other mods return `false` for all four Rich Presence operations. The game launches and runs with Discord closed.

When several desktop clients are open, the engine connects to the first local Discord socket it can open, starting with `discord-ipc-0`. It publishes to one client at a time. If the activity appears on the wrong account, exit the competing client and leave the desired client running. The engine reconnects and sends the current activity again. Also check that the target account allows activity sharing.

```ts
import { Discord, Engine } from "@whatever-engine/api";

Engine.on("init", () => {
  if (Discord.available) {
    Discord.setActivity({
      details: "Exploring the observatory",
      state: "Chapter one",
      largeImage: "observatory",
      largeText: "Observatory",
      buttons: [
        { label: "Game page", url: "https://example.org/game" },
        { label: "Community", url: "https://example.org/community" },
      ],
      startTimestamp: Date.now(),
    });
  }
});
```

- `Discord.available: boolean` indicates that the caller can queue a presence update.
- `Discord.connected: boolean` indicates that the desktop app has completed its local handshake. A disconnected client can still queue an update.
- `Discord.setActivity(activity: DiscordActivity): boolean` replaces the desired activity. A true result means the request was accepted locally. Visibility depends on Discord and the player's privacy settings.
- `Discord.clearActivity(): boolean` discards pending updates and clears the displayed activity. The engine also clears it on shutdown or core termination.

Every `DiscordActivity` field is optional. Provide at least one field. An invalid activity throws for an enabled caller.

| Fields | Type | Meaning |
| --- | --- | --- |
| `details`, `state` | `string` | Each has 1–128 printable characters. Keep private information out of public activity text. |
| `largeImage`, `smallImage` | `string` | Image keys uploaded to this Discord application. Use 1–128 ASCII letters, digits, hyphens or underscores. Keys are lowercased. |
| `largeText`, `smallText` | `string` | Tooltip for the corresponding image key, with the same limits as details. |
| `startTimestamp`, `endTimestamp` | `number` | Absolute Unix time in milliseconds, converted to whole seconds for RPC. The end must follow the start. |
| `buttons` | `readonly DiscordButton[]` | Up to two public links in display order. Each has a printable `label` of 1–32 characters and an absolute HTTP(S) `url` of up to 512 characters without credentials. |

Each update replaces the full activity. Include the buttons on each update that should show them. Omit the field or pass an empty list to remove the links. Anyone who can see the activity may see the links, so leave private invite tokens and draft access keys out of URLs. The [Discord activity button format](https://docs.discord.com/developers/events/gateway-events#activity-object-activity-buttons) uses label and URL objects.

Publish on changes. A background worker combines updates, sends at most one new activity every four seconds and restores the latest value on reconnect. Clearing bypasses the update delay. Scripts cannot choose the IPC endpoint, application ID, process ID or arbitrary RPC commands. The synchronous host operation `discord` accepts `available`, `connected`, `set` (with `activity`) and `clear` actions.

## `Microphone`

Desktop mods that use a microphone declare the permission in their own `mod.toml`.

```toml
[permissions]
microphone = true
```

Before any mod code runs, the desktop player asks separately for each requesting
client script. The host records Allow and Deny outside script storage, under
`Whatever/.permissions/<game-id>/<mod-id>.microphone.json` in the user's local
data directory. Delete that file with the game closed to reconsider a decision.
A changed SHA-256 prompts again. The checksum covers the entry point, mod ID,
sorted mod paths and bytes (including metadata), and the executable modules
after SDK linking and script edits. Repacking identical content retains consent.
An unavailable prompt or unreadable mod fails closed. Servers and Xbox have no
access. Operating system privacy controls still apply.

`Microphone.granted` reports the engine decision. Other calls throw when access
is denied. The native host identifies the calling VM. This API never opens a
device at startup. Call `Microphone.devices()` for an array of input names.
Use `Microphone.start(name)` to select an input or `Microphone.start()` for the
system default. Only one owner can record at a time. Show a recording indicator
and provide a stop control. Handle device errors and focus loss in the mod.

`Microphone.read()` drains the input. `Microphone.stop()` drains it and releases
the device. Both return a `MicrophoneChunk` with `sampleRate` (Hz) and
`pcm16Base64` (base64 of signed, mono, little-endian 16-bit samples). Empty
blocks are valid. Poll at least once per second. The host drops the stream
after two seconds without a read, on focus loss, suspension, owner exit or
shutdown. A new recording requires another start call. The API uses the
synchronous native `microphone` operation with actions `granted`, `devices`,
`start`, `read` and `stop`. The engine never persists or broadcasts the samples.

## `File`

Sandboxed per-mod file I/O. Paths must not contain `..`. Files are stored in a
mod-specific directory managed by the engine.

[Web builds](WEB.md#runtime-contents) use one Base64-encoded `localStorage` key per file, scoped to the game and mod on that origin. Both write methods replace a single item. A full store rejects the write. When storage access is blocked at startup, files last only for the current page session. Assets come from the separate read-only bundle.

### `File.write(path, data)` → `Promise<void>`

Write a UTF-8 string to a sandboxed file.

```ts
await File.write("save.json", JSON.stringify(state));
```

### `File.read(path)` → `Promise<string>`

Read a sandboxed file and return its contents as a UTF-8 string. Rejects if the
file does not exist.

```ts
const data = await File.read("save.json");
```

### `File.list(directory)` → `Promise<string[]>`

List regular files directly under a relative directory in the mod's private storage.
Names are sorted, omit the directory prefix and skip links, subdirectories and
non-portable names. A missing directory gives an empty array. Invalid paths
and other I/O errors reject the promise.

```ts
const files = await File.list("saves");
for (const name of files) {
  if (name.endsWith(".json")) await File.read("saves/" + name);
}
```

### `File.delete(path)` → `Promise<void>`

Delete a sandboxed file.

---

## Tick order and direct calls

1. Sample input and gather queued console/network/audio events.
2. Execute initialized mods in dependency/load order (core first, alphabetical
   tie-breaking). Refresh Input/Time, reconcile lifecycle membership, run component
   hooks, then global tick handlers. Native calls commit immediately in call order.
3. Apply queued editor commands, reconcile native physics, step worlds in stable
   entity order using this tick's sampled delta, and write poses/state back to ECS.
4. Publish native presentation/editor state and queue physics events/performance
   samples for later delivery. Rendering never advances simulation time.

Queries observe all preceding successful writes, including earlier mods' changes.
Native physics queries reconcile mutations without advancing integration time.
Changing the tick rate affects the next tick; this tick keeps its sampled delta.
The scheduler preserves fixed-size steps when a tick runs late. It can catch up
after a short overrun and discards excess backlog after a long stall.
An exception does not roll back earlier commands. Async hooks may span ticks and
are not invoked again while pending; elapsed simulation time accumulates. Promise
jobs drain within the VM's execution budget. No command batch or submission barrier
is involved. Input/network timing still requires controlled inputs for replay.

## Live scene access and retained snapshots

Entity lookup, components, tags, hierarchy and Scene queries are synchronous native
reads. `getComponent(Type)` returns the owning mod's live class instance, including
its methods; native component IDs return live field handles with class helpers.
Declared field writes and nested array/object edits validate and commit before
returning. Retained handles read current native data and reject removed/replaced
components or stale entity generations. Lifecycle reconciliation reuses the
component rows fetched for the current turn. Component patches invalidate the
affected reads, and structural changes and new deliveries clear the cache.
The native handle cache also expires each turn, so entity churn cannot retain
unreferenced handles indefinitely.

```ts
import { BuiltInComponents, Scene } from "@whatever-engine/api";
import { Health } from "./Health.ts";

const entity = Scene.createEntity()
  .setComponent(new BuiltInComponents.Transform())
  .setComponent(new Health());
const health = entity.getComponent(Health);
if (health) health.value = 80;
const transform = entity.getComponent("core:transform");
if (transform) transform.position[0] += 1;
```

`editComponent` gives the callback a synchronous detached draft. It patches only the changed fields.
Native drafts keep linked entities as references. For example, changing a rigid body's
type preserves its physics world and the callback can read `draft.world?.id`.
`core:entity`, `core:world_transform` and derived
physics state remain read-only. `Scene.snapshot()` explicitly copies an immutable
retained view with `revision`, `has(id)`, `get(id)` and `entities()`. Ordinary live
handles change with the world; explicit snapshots retain old values/generations.
`Scene.revision` reports the current simulation tick. Private fields stay in the VM.

Custom components get typed access automatically for top-level `i32`, `varint`,
`f64` and `bool` fields. A direct field assignment or single-field draft edit
can update that slot without sending the rest of the component. Keep frequently
updated numbers at the top level to use this path. Nested data and references
retain their existing API. Mods still ship ordinary script sources.

`Scene.find(idOrReference)` checks the entity index and generation. It returns an `Entity` for a live handle, including a disabled entity, and `null` for a stale one.

## `Profiler`

- `Profiler.now(): number` — monotonic milliseconds from the native engine clock.
- `Profiler.recording` reports whether the host is collecting detailed measurements.
- `Profiler.measure<T>(name: string, work: () => T): T` records a named, synchronous
  region for the current mod. It returns the callback result and propagates errors.
  Async work ends at the return of its promise. Use stable labels and avoid private data.
  The player records up to 128 labels per delivery, 12 levels deep and 96 characters
  per label. When idle the callback runs directly without a host call.
- `Profiler.latest(): DeepReadonly<TickTimings> | null` — previous completed native tick.
- `Profiler.latest()?.frame?.lighting` reports `active` local lights, `visible` candidates in the camera budget, `overflow` beyond that budget, `maxTileLights` before depth rejection, `uploadBytes` for the light buffers and `prepareMs` for CPU selection and mask construction.
- The same object reports `shadowFaces` for selected light views, `shadowDraws` for actual caster draws after cache reuse and `shadowOverflow` for requests outside the eight-face budget.
- `Profiler.runtime()` — this VM's previous tick number and synchronous script work in milliseconds; scene-replication metrics remain zero.
- `Profiler.memory()` — backend-tagged memory measurements. `wasm` reports `linearMemoryBytes`. `jsc` reports `heapUsedBytes` and `heapCapacityBytes`. Other measurements are null. Legacy `heapUsed` and `rss` are deprecated estimates. Process RSS is unavailable.

`TickTimings` contains `profiling`, `tickNumber`, `tickRate`, `totalMs`, `scriptsMs`
(time spent executing embedded mods and their synchronous engine calls),
`commandsMs`, `physicsMs`, `presentationMs`, command,
entity and host counts, `build`, `platform`, and optional `frame`.
`totalMs` includes scene publication/result overhead and excludes scheduled idle time
and the telemetry message's own encoding;
individual phases may not sum exactly to it. Initialization is excluded by benchmark warmup.
`FrameTimings` carries `frameNumber` (rendered frames), `presentedFrames` (all successful presents),
`generatedFrames` (interpolated presents), `renderWidth` and `renderHeight` (3D image),
`requestedUpscaler` (the setting) and `upscaler` (the active method or `"native"`),
`frameGenerator` (active `"fsr3"`, `"motion"` or `"off"`),
`frameMs` (wall interval between rendered frame submissions to the display), `cpuMs`,
`acquireMs`, `encodeMs`, `submitMs`, `presentMs`, `drawCalls` (scene submissions after batching),
`unbatchedDrawCalls` (scene items before batching),
resolution, adapter/backend, vsync and FPS cap. The most recent frame may repeat
across several simulation ticks; consumers must deduplicate by frame number.
In the player, `cpuMs` measures the frame work after acquiring a surface buffer.
Time spent acquiring the buffer, including any wait for VSync, is in `acquireMs`.
While profiling or tracing, `gpuMs` is the sum of measured top-level ranges in
the latest completed world submission. Use `gpuFrame` to match this delayed
hardware result to its original frame. Both are null when no complete sample
arrived. Additional endpoint and presentation-copy submissions have their
own records in the [desktop profiler](PROFILING.md).
CPU submit time measures the host call. Server `frame` is null.
Trusted clock/memory captures expose no process, file descriptor, or built-in module.
Subtract `drawCalls` from `unbatchedDrawCalls` to count the draws saved by
[mesh instancing](SHADER.md#mesh-instancing). A mesh with multiple primitives
contributes a draw item per primitive. The counts also include sprites and text.
See [Markbench](../games/test/mods/markbench/README.md) for workload and score definitions.

## `Type`, `Struct`, and custom `Component` classes

The common schema system is shared by components and networking. `Network.Type` and
`Network.Struct` remain aliases. Numeric descriptors are `Type.I32`, `Type.F64`, and
`Type.VarInt`; `.with({ min?, max? })` returns an immutable constrained descriptor.
Other descriptors are `Type.Bool`, `Type.String.with({ maxLength? })`,
`Type.Array(element, { maxLength? })`, `Type.Optional(inner)`, and `Struct(fields)`.
`Infer<typeof descriptor>` obtains the TypeScript value type.

Components also support `Type.Nullable(inner)`, `Type.Enum(["a", "b"])`,
`Type.Tuple(...elements)`, `Type.Entity`, and `Type.Asset`. Entity values are explicit
references; asset values are VFS strings (an empty string represents no asset).
Network packets and client-data definitions accept the original codec-supported
subset; component-only types are rejected during network registration. Existing
packet bytes, field order, and fingerprints are unchanged.

Optional fields use `undefined` in JavaScript and the private ABI null marker;
nullable fields use an explicit `null`. Optional and nullable wrappers cannot be
combined. Bounds, lengths, tuples, enum choices and undeclared struct keys are
validated in both the SDK and native engine.

```ts
import { Component, Entity, Type, field } from "@whatever-engine/api";

export class Health extends Component {
  static readonly type = "game:health";
  value = field(Type.I32.with({ min: 0, max: 100 }), 100, {
    label: "Health", tooltip: "Current hit points.",
  });
  target: Entity | null = null;
  private elapsed = 0;

  override start() { /* this.entity is available here */ }
  override tick(deltaSeconds: number) { this.elapsed += deltaSeconds; }
  override onEnable() {}
  override onDisable() {}
  override destroy() {}
}
```

Exported named class declarations are discovered in the owning mod's local JS/TS source files, excluding assets and node_modules.
A stable `static readonly type = "mod_id:name"` is recommended; otherwise the ID is
`mod_id:ClassName`. Component IDs belong to their mod and must be unique. The
engine/editor run the embedded TypeScript compiler to extract schemas without
evaluating mod code or running project configuration.
The VM loads discovered class modules through its contained resolver before
the script entry. Keep component modules free of top-level scene mutations;
initialize game state in `start()` or an `init` event.

Public writable instance fields are persisted and exposed in the inspector. The
extractor supports inherited fields, numbers, booleans, strings, string-literal
choices, arrays, fixed tuples, plain nested objects, optional fields, and nullable
entity references. `field(type, default, { label?, tooltip? })` overrides an inferred
schema and supplies inspector hints; it returns the normal typed field value.
Static, readonly, private/protected and `#private` fields, methods and getters are
excluded. Defaults must be literals or supported literal constants; arbitrary
calls and recursive data are diagnosed with a source location. Constructors must
work without arguments. `id`, `entity`, and lifecycle names are reserved.

Rust validates schemas before scene loading and validates every component write,
including editor edits and class field updates. Missing fields receive class
defaults; unknown fields and unregistered component names are rejected. Scene
loading rolls back invalid instances atomically. Class instances stay in their
owning mod VM; other mods exchange validated data, not methods.

Each entity/component pair has one persistent instance. Native membership is
reconciled before each tick and after removals; fields read and write authoritative data immediately. An active instance receives
`onEnable()`, then `start()` once before its first `tick(deltaSeconds)`. Inactive
entities (including disabled ancestors) pause ticking and receive `onDisable()`;
reenabling calls `onEnable()` without repeating `start()`. Removal/re-attachment also creates a fresh instance when both happen in one synchronous turn. Removal, recursive
entity destruction and orderly shutdown dispose the instance once with
`destroy()` (after `onDisable()` when active). Crashes cannot guarantee cleanup.

`start()` and `tick()` may return promises. A busy instance is skipped without
overlapping calls, and elapsed tick time accumulates. Native operations complete before returning. Hook failures log the component and entity
and stop that instance's ticking. Declared field changes, including nested arrays,
are validated and applied synchronously. Private
state stays local. Component hooks run before global `Engine.on("tick")` handlers.
`Input` and `Time` already describe the current tick when these hooks run; a
parameterless `tick()` can use `Input.isKeyDown("KeyW")` and `Time.deltaSeconds`
directly. Its optional use of the existing `deltaSeconds` argument remains useful
when elapsed time should include skipped async ticks.
Native component handles also support direct field edits and their class helpers.

The editor lists registered classes under Add Component, renders schema-based
fields with defaults/reset controls, ranges, dropdowns and entity/asset selectors,
and refreshes metadata in the background on regaining focus or Reload component
types. The bottom bar reports mod progress and errors; previous types and unsaved
edits remain available until the new types are ready. Restart Play
to load source/schema changes; code hot reload is not provided.

## `Entity`

Entities use opaque generational IDs, `"index:generation"`. Built-in component
lookups accept registered classes or `core:` IDs. Use the class for custom components.

### Typed references in component data

`Entity`, `Scene.ref(entityOrId)`, and `new EntityRef(entityOrId)`
implement `EntityReference`. Scene instantiation and cloning remap references.
Reads hydrate references to entities. Ordinary strings remain data; `$entity` is
reserved for the private wire representation.

### `entity.id`

The opaque generation-aware ID is available immediately.

### `entity.destroy()`

Destroy this entity and its descendants immediately.

### `entity.setComponent(component)` → `this`

Attach or replace a registered component class instance. Both native instances and
custom `Component` subclasses are accepted. The raw `(name, data)` overload and
`Scene.setComponent` have been removed; plain objects cannot spoof registration.

```ts
import { BuiltInComponents, Scene } from "@whatever-engine/api";
import { Health } from "./Health.ts";

const entity = Scene.createEntity()
  .setComponent(new BuiltInComponents.Transform({ position: [1, 2, 3] }))
  .setComponent(new Health());
const health = entity.getComponent(Health);
if (health) entity.editComponent(Health, draft => { draft.value = 80; });
entity.editComponent("core:transform", draft => { draft.addX(1); });
```

### `entity.removeComponent(componentIdOrClass)` → `this`

Remove a known native component by ID or a custom component by class.

### `entity.getComponent(componentIdOrClass)` → `T | null`

Read live typed fields and mutate them directly. Native handles provide their
class helpers; custom classes provide their owning lifecycle instance and methods.
Pass a built-in constructor, its ID, or a registered custom class. Live arrays support ordinary JavaScript iteration and validated mutations. A stale component handle throws after removal.

- `entity.copyComponent(kind)` returns detached fields or null. Built-in copies retain helpers. Custom copies contain persisted data without lifecycle methods. Entity and component links continue to reference their original targets. Serializing a live component yields a reference, so use the copy when saving its fields.
- `entity.editComponent(kind, draft => { ... })` commits the changed fields together. The callback must finish synchronously. Access the owning entity outside the draft.
- Use `target: Entity | null = null` for simple persisted references. Check `target?.exists` or call `Scene.find(ref)` to resolve a reference or ID. A class named `Player` in `core` defaults to `core:Player`. Keep an explicit static type for stable IDs across class renames.

### Entity tags

- `entity.addTag(tag)` / `entity.removeTag(tag)` → `this`
- `entity.getTags()` → `readonly string[]`
- `entity.hasTag(tag)` → `boolean`
- `Scene.findByTag(tag, { includeDisabled? })` → `readonly Entity[]`
- `Scene.findByTags({ all?, any?, none?, includeDisabled? })` → `readonly Entity[]`

Each entity holds at most 32 unique, case-sensitive strings. A tag must contain
1–128 UTF-8 bytes, have nonblank text, and contain no control characters. Duplicate
additions and removing an absent tag are harmless. A 33rd unique tag is rejected
without changing membership. Filters accept at most 32 unique strings per group.
All `all` tags must match, at least one `any` tag must match when supplied, and no
`none` tags may match. An empty filter returns all active entities. Disabled
entities/descendants are excluded unless `includeDisabled: true`. Results use
stable entity allocation order.

Tags persist in `.wscene` entity `tags` arrays and follow deep cloning, editor
undo/redo and live editing. Destruction clears membership before an ID is reused.
Use tags for categories instead of empty custom component objects.

```ts
const enemy = Scene.createEntity().addTag("enemy").addTag("flying");
const enemies = Scene.findByTags({ all: ["enemy"], none: ["dead"] });
```

### `entity.move(position)` → `this`

Convenience: update the `position` field of this entity's `core:transform` while
preserving existing rotation and scale. Initialises rotation/scale to identity/`[1,1,1]`
if the component is not yet set.

```ts
const entity = Scene.createEntity();
entity.move([1, 2, 3]);
```

### `entity.setRotation([x, y, z, w])` → `this`

Set the local quaternion on an existing transform. This writes just the rotation,
so animation code that already has the desired orientation can skip a transform
read. The current position and scale are preserved. For angles in degrees,
`entity.setEulerDegrees(x, y, z)` converts to a quaternion before the same write.

### `Scene.positionBatch(entities)` → `PositionBatch`

Use a batch when many entities move together. Create it once for a fixed list of
up to 65,536 resolved entities. Each row stores a local position as three 32-bit
floats. Rotation and scale behave like `entity.move()`.

```ts
const positions = Scene.positionBatch(entities);

function animate(time: number) {
  for (let i = 0; i < positions.length; i++) {
    positions.set(i, i * 2, Math.sin(time + i), 0);
  }
  positions.commit();
}
```

`set(index, x, y, z)` updates the buffer and returns the batch. Fill every row
before the first commit. A later `commit()` resubmits **all** rows, including
unchanged values. Rebuild the batch if membership changes. Use `entity.move()`
when other code needs to observe each move as it happens.

`commit()` checks every handle and coordinate before applying moves. An unset
row, a destroyed or recycled entity, or a coordinate that is non-finite after
conversion rejects the batch before anything moves. Valid rows apply in order,
so the last row wins for repeated entities. Writes are visible when the call
returns. Each row counts against the mod's host call budget.

### `entity.setParent(parent)` → `this`

Attach this entity to a parent. `parent` can be an `Entity`, a raw entity ID
string, or `null` to detach.

Once parented, `core:transform` values are **local** — relative to the parent's
world-space transform. Without a parent the local transform equals the world
transform.

```ts
entity.setParent(parentEntity);    // attach
entity.setParent("5:0");           // attach by raw ID
entity.setParent(null);            // detach
```
### `entity.getParent()` → `Entity | null`

Return the parent `Entity`, or `null` if this entity has no parent.

```ts
const parent = entity.getParent();
if (parent) Engine.log("info", `parent: ${parent.id}`);
```

### `entity.getChildren()` → `readonly Entity[]`

Return all direct children of this entity.

```ts
const kids = entity.getChildren();
```

---

## `Scene`

Entity and component management. Entities are identified by opaque string IDs of
the form `"index:generation"`. Built-in components use the `core:` namespace.

Most callers should work with `Entity` objects returned by `Scene.createEntity`,
`Scene.listEntities`, `Scene.spawnSprite`, and `Scene.query` rather than calling
component helpers with raw IDs.

### `Scene.loadScene(path)` → `LoadedScene`

Use `loaded.get(scriptId)` for required named entities. Use `loaded.find(scriptId)` for optional names, which return null when absent. Prefab instances support the same lookups.

The calling mod may load its own scenes or scenes from directly declared dependencies.
Authored assets and custom component types are validated against the scene-owning
mod's direct dependencies before anything is instantiated. Native component IDs
remain available without a mod dependency. Typed asset fields, including nested
custom component fields, must resolve to existing VFS assets. Ordinary text fields
are not interpreted as asset references.

Instantiate a versioned JSON `.wscene` from a loaded mod. `my_mod://level` and
`my_mod://scenes/level.wscene` both load `my_mod/scenes/level.wscene`. Nested
paths such as `my_mod://levels/intro` are supported. Scene files are ordinary
mod resources, available in both client and server modes.

```json
{
  "version": 1,
  "entities": [
    {
      "name": "Root",
      "script_id": "root",
      "components": {
        "core:transform": {
          "position": [0, 0, 0],
          "rotation": [0, 0, 0, 1],
          "scale": [1, 1, 1]
        }
      },
      "children": [
        {
          "name": "Child",
          "script_id": "child",
          "components": {
            "my_mod:target": {"entity": {"$entity": "root"}}
          }
        }
      ]
    }
  ]
}
```

`children` encodes parentage; transforms are local to the parent. `name` is an
optional editor label. `script_id` is an optional, nonempty name unique within
the file. There are no predefined runtime entity IDs. Components use their
registered data schemas and may belong to any loaded mod. An optional `tags` array stores up to 32 unique tags. Explicit `{"$entity":"name"}`
references are resolved against this scene's script IDs, including forward
references. Ordinary strings are preserved. Native derived state such as
`core:rigid_body_state` cannot be authored.

Authored physics components use the same native validation and defaults as script
commands. A scene rigid body must explicitly reference a scene entity with
`core:physics_world`, for example `"world":{"$entity":"world"}`. Standalone
colliders (`"body":null`) must also name that world. An omitted collider body
attaches to its own entity; explicit body references support compound colliders.
Scene loading never creates a hidden default world outside the scene instance.

```ts
const scene = Scene.loadScene("my_mod://level");
const root: Entity = scene.get("root");
const all: Entity[] = scene.entities();
Engine.log("info", `${scene.entityCount} entities loaded in ${scene.loadTime} ms`);
```

`LoadedScene` is exported from `@whatever-engine/api`. `get(scriptId)` throws
if the name does not exist in this instance. `entities()` returns a new array
of entity wrappers in parent-first file order; `entityCount` is its original
size and `loadTime` measures native reading, parsing and instantiation in
milliseconds. These describe the instance at load time; destroying an entity
later does not remove it from this metadata.

The load executes synchronously before returning. Each call creates an independent instance with fresh
generational IDs. Duplicate names, unresolved references, invalid built-in
components, unknown document fields/versions, excessive hierarchy depth or
missing files throw an error. Failed instances are fully rolled back;
existing entities remain alive. The native hierarchy limit is 64 levels and
the entity limit is 100,000, in addition to the JSON parser's nesting limits.

Loading does not replace the world or select a main camera. Scripts control
those actions, for example `Engine.setMainCamera(scene.get("camera").id)`.
Render resources are invalidated for the new hierarchy and authored physics
components join the normal native simulation phase. See [editor and project
workflows](EDITOR.md).

The VFS preserves existing asset paths such as `core://shaders/sprite.wgsl`.
It also mounts a mod's `scenes/` folder at `mod_id://scenes/`. Additional
contained folders can be declared with `[mounts]` in `mod.toml`, for example
`data = "data"`; this exposes `mod_id://data/...`. `scenes = "levels"` changes
the physical scene folder while retaining the virtual `scenes/` prefix.
Mounts share VFS override resolution and cannot escape the mod root.

### `Scene.createEntity()` → `Entity`

Create a new entity and return it.

```ts
const entity = Scene.createEntity();
```

### `Scene.listEntities()` → `readonly Entity[]`

Returns all living entities. Use the methods on each entity to read components, change a parent, move or destroy it. The raw ID helpers remain for compatibility.

### `Scene.query(selectors)`

Name selectors for typed rows. The name `entity` is reserved for the owning handle. A query captures active membership at the time of the call. Its ordinary component handles stay live. Read-only derived values such as `core:world_transform` describe the original read. Query again after adding or removing entities.

```ts
import { BuiltInComponents, Scene } from "@whatever-engine/api"
for (const { pose, sprite } of Scene.query({
  pose: BuiltInComponents.Transform,
  sprite: "core:sprite_renderer"
})) {
  if (sprite.texture) pose.position[0] += 1
}
```

The list form `Scene.query(["core:transform"])` returns rows with `entity` and `components["core:transform"]`. Named selectors also infer custom classes without requiring a serialized ID. To retain data across edits, use `row.entity.copyComponent(kind)`.

### `Scene.createQuery(fields)` → `ColumnQuery`

Custom selectors check scalar field names against the class. Transform selectors use `x`, `y` and `z`.

Use an ordinary `Scene.query` for live reads or immediate edits. For a loop that
only needs a few numbers, create a reusable query and call `read()` once per
update. This example moves active entities that have both components.

```ts
import { Component, Engine, Scene } from "@whatever-engine/api";

export class Drift extends Component {
  speed = 2;
}

let motion: ReturnType<typeof makeMotion>;
function makeMotion() {
  return Scene.createQuery({
    x: ["core:transform", "x"],
    speed: [Drift, "speed"],
  });
}
Engine.on("init", () => { motion = makeMotion(); });
Engine.on("tick", ({ deltaSeconds }) => {
  const batch = motion.read();
  const { x, speed } = batch.columns;
  for (let i = 0; i < batch.count; i++) x[i] = x[i]! + speed[i]! * deltaSeconds;
  batch.commit();
});
```

- A key names a column. Each selector pairs a local custom component class and
  top-level numeric or boolean field, or `"core:transform"` and local position
  axis `"x"`, `"y"` or `"z"`. Select 1–64 distinct fields and up to 100,000
  total cells. Booleans use 0 and 1.
- `read()` returns detached `Float64Array` columns, a row `count` and frozen
  entity `ids` in entity index order. Skip `commit()` for read-only work.
- `commit()` validates the whole batch and synchronously applies changed cells.
  Positions round to finite f32 values. Each cell consumes one host call from
  the turn budget. Leave room for other calls.
- A successful commit consumes that batch. Read again after structural changes,
  including activation or parenting, or a conflicting write. The revision
  checks are conservative. Changes elsewhere to custom data or transforms
  can invalidate batches selecting the corresponding category.

### `Scene.spawnText(text, position, options)` → `Entity`

Convenience: create an entity with `core:transform` and `core:text_renderer` pre-attached. Returns the entity.

```ts
const label = Scene.spawnText("Hello, world!", [0, 0, 0], {
  font: "core://fonts/default.ttf", shader: "core://shaders/sprite.wgsl",
});

// With options:
const label = Scene.spawnText("Score: 0", [0, 0, 2], {
  font: "my_mod://fonts/custom.ttf",
  shader: "core://shaders/sprite.wgsl",
  fontSize: 32,                        // optional, defaults to 24
  color: [1, 0.8, 0, 1],               // optional RGBA, defaults to [1, 1, 1, 1]
});
```

### `Scene.spawnSprite(texture, shader, position, scale?, options?)` → `Entity`

Convenience: create an entity with `core:transform` and `core:sprite_renderer`
pre-attached. Pass the shader's VFS path explicitly.

```ts
const entity = Scene.spawnSprite(
  "my_mod://textures/player.png",
  "core://shaders/sprite.wgsl",
  [0, 0, 0],
  [1, 1, 1],   // optional, defaults to [1, 1, 1]
);
```

### `Scene.spawnMesh(mesh, shader, position, options?)` → `Entity`

Convenience: create an entity with `core:transform` and `core:mesh_renderer` pre-attached.

```ts
const entity = Scene.spawnMesh(
  "my_mod://meshes/triangle.glb",       // mesh path
  "my_mod://shaders/tint.wgsl",     // shader path
  [0, 0, -5],                       // world position
  {
    texture: "my_mod://textures/crate.png",  // optional
    scene:   "Crate",                       // optional named glTF scene
    scale:   [2, 2, 2],                      // optional, defaults to [1, 1, 1]
  },
);
```

### `Scene.addAmbientLight(color?, intensity?)` → `Entity`

Convenience: create an entity and attach `core:ambient_light`. Multiple ambient lights are additive.

```ts
Scene.addAmbientLight([1, 0.9, 0.7], 0.15);
```

### `Scene.addDirectionalLight(direction, color?, intensity?)` → `Entity`

Convenience: create an entity and attach `core:directional_light`.

```ts
Scene.addDirectionalLight([0, -1, -0.3], [1, 1, 1], 1.0);
```

### `Scene.addPointLight(position, color?, intensity?, range?)` → `Entity`

Convenience: create an entity with `core:transform` + `core:point_light`. The light is emitted from `position` in all directions.

```ts
Scene.addPointLight([0, 3, 0], [1, 0.5, 0.1], 2.0, 15);
```

### Legacy scene helpers

The ID-based `Scene.moveEntity`, `destroyEntity`, `removeComponent`, `getComponent`, `setParent`, `getParent` and `getChildren` methods remain available for existing scripts. In new code, resolve an ID with `Scene.find(id)` and call the entity method. The legacy hierarchy methods return IDs, while the entity methods return handles.

### Built-in component shapes and classes

Live `getComponent` handles, detached `copyComponent` results and `editComponent` drafts provide the native helpers below. Prefer direct fields for simple reads and writes. The individual channel, path, text, camera and intensity getters and setters are compatibility methods.

#### `BuiltInComponents.Transform`

Edit `position`, `rotation` and `scale` directly, or update multiple fields together with `editComponent("core:transform", edit)`. Setters return `this` for chaining.

| Field | Type | Description |
|---|---|---|
| `position` | `[x, y, z]` | Local-space position (world-space when the entity has no parent) |
| `rotation` | `[x, y, z, w]` | Local-space unit quaternion (xyzw), identity = `[0, 0, 0, 1]` |
| `scale` | `[x, y, z]` | Local-space per-axis scale, uniform = `[1, 1, 1]` |

**Position helpers**

| Method | Returns | Description |
|---|---|---|
| `getX()` / `getY()` / `getZ()` | `number` | Individual position components |
| `setX(x)` / `setY(y)` / `setZ(z)` | `this` | Set one position component |
| `addX(x) / addY(y) / addZ(z)` | `this` | Add to one position component |
| `getPosition()` | `[number, number, number]` | Copy of the position tuple |
| `setPosition(x, y, z)` | `this` | Set all three position components |

**Scale helpers**

| Method | Returns | Description |
|---|---|---|
| `getScaleX()` / `getScaleY()` / `getScaleZ()` | `number` | Individual scale components |
| `setScaleX(x)` / `setScaleY(y)` / `setScaleZ(z)` | `this` | Set one scale component |
| `getScale()` | `[number, number, number]` | Copy of the scale tuple |
| `setScale(x, y, z)` | `this` | Set all three scale components |
| `setScaleUniform(s)` | `this` | Set all three scale components to the same value |

**Distance**

| Method | Returns | Description |
|---|---|---|
| `distance(other)` | `number` | Euclidean distance between two transform positions |

**Rotation — raw quaternion**

| Method | Returns | Description |
|---|---|---|
| `getRotation()` | `[x, y, z, w]` | Copy of the quaternion |
| `setRotation(x, y, z, w)` | `this` | Set the quaternion directly |

**Rotation — Euler angles (intrinsic XYZ)**

Angles are applied in order: first around X, then around the new Y, then around the new Z. Near gimbal-lock (pitch ≈ ±90°) the decomposed X and Z values may be unstable.

| Method | Returns | Description |
|---|---|---|
| `getEulerRadians()` | `[rx, ry, rz]` | Decompose quaternion to radians |
| `setEulerRadians(rx, ry, rz)` | `this` | Build quaternion from radians |
| `getEulerDegrees()` | `[rx, ry, rz]` | Decompose quaternion to degrees |
| `setEulerDegrees(x, y, z)` | `this` | Build quaternion from degrees |

**Rotation — incremental world-space rotation**

Left-multiplies an axis rotation onto the current quaternion (world-space composition).

| Method | Returns | Description |
|---|---|---|
| `rotateX(degrees)` | `this` | Rotate by degrees around the world X axis |
| `rotateY(degrees)` | `this` | Rotate by degrees around the world Y axis |
| `rotateZ(degrees)` | `this` | Rotate by degrees around the world Z axis |

```ts
Engine.on("tick", () => {
  entity.editComponent("core:transform", pose => {
    pose.rotateY(45)
    pose.position[0] += 0.1
  })
})
```

The constructor `new BuiltInComponents.Transform({ position?, rotation?, scale? })` creates a fresh instance with identity defaults.

#### `BuiltInComponents.SpriteRenderer`

Both renderers accept [view options](#live-camera-textures) on the component
or in the final options argument to their respective spawn functions.

Live components and mutable drafts for `editComponent("core:sprite_renderer")`.

| Field | Type | Default | Description |
|---|---|---|---|
| `texture` | `string` | — | VFS path `mod_id://path/to/texture` |
| `shader` | `string` | `"core://shaders/sprite.wgsl"` | VFS path to a WGSL shader; see `docs/SHADER.md` |

| Method | Returns | Description |
|---|---|---|
| `getTexture()` | `string` | Current texture path |
| `setTexture(path)` | `this` | Change the texture |
| `getShader()` | `string` | Current shader VFS path |
| `setShader(path)` | `this` | Change the shader |

Sprites are rendered on the XZ plane; the Y axis is up. A sprite becomes visible as soon as the entity has **both** `core:transform` and `core:sprite_renderer` set.

#### `BuiltInComponents.MeshRenderer`

Set `castShadows` to true for an opaque mesh that should cast live shadows.
It defaults to false. The mesh can move or be reparented. Mark the relevant
point or spot light with `shadows: true` and use a clustered material that
samples `weShadow` on the receiver. Both `castShadows` and `bakeOccluder`
are available in the options passed to `Scene.spawnMesh`.

Set `bakeOccluder` on permanent geometry that should block light and receive a
first diffuse bounce during an offline bake. The field defaults to `false`.
Moving an occluder in a script leaves its precomputed shadows in place until the
next bake. Any mesh using a compatible shader can sample the results as it moves.

Live components and mutable drafts for `editComponent("core:mesh_renderer")`. Renders arbitrary triangle geometry from a mesh file.

| Field | Type | Default | Description |
|---|---|---|---|
| `mesh` | `string` | — | VFS path to mesh file (`.json`, `.obj`, `.glb`, `.gltf`) |
| `shader` | `string` | `"core://shaders/mesh_lit.wgsl"` | VFS path to a WGSL shader |
| `texture` | `string \| null` | `null` | Optional base-color override for every primitive. Clear to use the model's materials. |
| `scene` | `string \| null` | `null` | Named glTF scene. The default loads the asset's default scene, or its first scene. |

| Method | Returns | Description |
|---|---|---|
| `getMesh()` | `string` | Current mesh VFS path |
| `getScene()` | `string \| null` | Current glTF scene selection |
| `setScene(name)` | `this` | Select a named glTF scene or pass `null` to restore the default |
| `setMesh(path)` | `this` | Change the mesh |
| `getShader()` | `string` | Current shader VFS path |
| `setShader(path)` | `this` | Change the shader |
| `getTexture()` | `string \| null` | Current texture path or `null` |
| `setTexture(path)` | `this` | Change the texture |

A mesh entity becomes visible as soon as it has **both** `core:transform` and `core:mesh_renderer` set. The engine applies the transform (position, rotation, scale) to the mesh vertices on the CPU at upload time. See `docs/SHADER.md` for the supported mesh formats and shader contract.

#### `BuiltInComponents.TextRenderer`

Live components and mutable drafts for `editComponent("core:text_renderer")`. Renders a UTF-8 string at the entity's world-space Transform position, projected to screen coordinates.

| Field | Type | Default | Description |
|---|---|---|---|
| `text` | `string` | `""` | The string to render |
| `font` | `string` | `"core://fonts/default.ttf"` | VFS path to a TTF or OTF font |
| `fontSize` | `number` | `24` | Font size in logical pixels |
| `color` | `[r, g, b, a]` | `[1, 1, 1, 1]` | RGBA colour, each channel in `[0.0, 1.0]` |

| Method | Returns | Description |
|---|---|---|
| `getText()` | `string` | Current text string |
| `setText(text)` | `this` | Change the displayed text |
| `getFont()` | `string` | Current font VFS path |
| `setFont(path)` | `this` | Change the font |
| `getFontSize()` | `number` | Current font size |
| `setFontSize(size)` | `this` | Change the font size |
| `getColor()` | `[r, g, b, a]` | Copy of the colour tuple |
| `setColor(r, g, b, a)` | `this` | Change the colour |

Text is rendered on top of sprites. The official starter library includes Noto Sans;
after import its path is `<mod>://libraries/whatever_starter/fonts/default.ttf`.
Mods may supply other TTF/OTF fonts and pass their VFS path in the `font` field.

```ts
import { Engine, Scene } from "@whatever-engine/api"
const assets = "core://libraries/whatever_starter/"
const label = Scene.spawnText("Hello!", [0, 0, 0], {
  font: assets + "fonts/default.ttf",
  shader: assets + "shaders/sprite.wgsl",
  fontSize: 36,
})
Engine.on("tick", ({ tickNumber }) => {
  const renderer = label.getComponent("core:text_renderer")
  if (renderer) renderer.text = "Tick " + tickNumber
})
```

#### Live camera textures

A camera can send a live view to one or more mesh or sprite materials. Give
the camera a `target` and use the same name as the receiving object's
`cameraFeed`. Each name should be unique within the scene. The material
samples the image from its usual diffuse texture binding in group 1.
The opening screen camera is the first active camera without a target.
You can still select any camera explicitly with `Engine.setMainCamera`.

```ts
const lens = Scene.createEntity()
  .setComponent(new BuiltInComponents.Transform({ position: [1, 2, 4] }))
  .setComponent(new BuiltInComponents.Camera({
    fovyDegrees: 54, znear: 0.05, zfar: 80,
    target: { name: "hall", size: [640, 360] }
  }));
const screen = Scene.spawnMesh("demo://screen.glb", "demo://display.wgsl", [3, 1, 0],
  { cameraFeed: "hall" });
```

`target.size` is the render resolution in pixels. An ordinary camera looks
along local −Z and uses the target's aspect ratio. For a planar mirror, add
`mirror: [width, height]` in **world units** to the target. Centre the
camera transform on the glass. Local +Z points into the room and +Y points up.
The mirror reflects the active eye through the plane and uses the four edges
of the glass as the viewing window. Geometry behind the glass is clipped.
The virtual camera faces back into the room. Sample its texture at
`vec2f(1.0 - uv.x, uv.y)` for a surface with UV origin at the top left as
seen from the room. The mirror dimensions are independent of transform scale.

`visibility` on a mesh or sprite accepts `"both"` (default), `"main"`
(screen only) or `"camera"` (texture cameras only). The last setting can
show a full character in a mirror while a main-only mesh holds the
first-person props. Shared shadow maps omit view-specific geometry. Camera
screens stay out of secondary passes to prevent feedback. When a feed is
unavailable, the object keeps its ordinary material. Disable the camera
entity or set `target` to `null` to stop rendering a view.
For flat mesh screens whose shader preserves their geometry, include
`// whatever:frustum-cull` at the top of the shader so the renderer can
skip an output when its screens are outside the main frustum. Sprites
with a feed have automatic bounds and may omit the fallback texture.

The editor inspector exposes **Render to texture** on a camera, along
with its name, resolution and optional **Planar mirror** dimensions.
Enter that name in **Camera feed** on a mesh or sprite. The **Visible in**
selector controls which view types draw the object.

The renderer draws up to four visible feeds per frame, with a combined
limit of 4,194,304 pixels and a maximum edge of 2,048 pixels per feed.
Keep small monitors at low resolution. Texture cameras use one sample
per pixel, scene lighting and world geometry. Screen UI and camera effects
run only for the main view.

#### `BuiltInComponents.Camera`

Set `msaa` to `4` to multisample geometry or `1` for the default. Set
`postShader` to a mod asset path such as `core://shaders/grade.wgsl` or to
`null` to disable the pass. In a scene the field is `post_shader`. The engine
resolves multisampling before running the camera shader and draws UI afterwards.
Supply `fn camera_main(uv: vec2f, color: vec3f) -> vec3f`. Coordinates run from
the top left to the bottom right of the active viewport. The colour is linear RGB.
`weSample(uv)` samples the scene, clipped to that viewport. `wePixel()` gives
one pixel in viewport UVs.

Assign `camera.postParams = [1, 0, 0, 0, 0, 0, 0, 0]` to pass eight floats
to the current shader. The first four appear in WGSL as `wePost.params[0]`
and the last four as `wePost.params[1]`, both `vec4f`. They default to zero.
Assign the whole tuple to update it without recompiling the shader. The
scene field is `post_params`. The shader defines the meaning of each value.

Live components and mutable drafts for `editComponent("core:camera")`.  Makes the entity usable as a scene
camera.  Combine with `core:transform` to control position and orientation, then
activate the camera with `Engine.setMainCamera(entity.id)`.

The camera looks in the **−Z** direction of its local frame.  Rotating the
entity via `core:transform` orbits/tilts the camera accordingly.

| Field | Type | Default | Description |
|---|---|---|---|
| `fovyDegrees` | `number` | `45` | Vertical field-of-view in degrees |
| `znear` | `number` | `0.1` | Near clip plane distance |
| `zfar` | `number` | `1000` | Far clip plane distance |
| `target` | `BuiltInComponents.CameraTarget \| null` | `null` | [Live texture output](#live-camera-textures) |
| `reflections` | `BuiltInComponents.ReflectionSettings \| null` | `null` | Shared budget for planar glass in the main camera |
| `volumetrics` | `BuiltInComponents.VolumetricQuality` | `"off"` | Local light scattering and mist quality |
| `mist` | `BuiltInComponents.MistVolume[]` | `[]` | Feathered world-space banks of mist |

| Method | Returns | Description |
|---|---|---|
| `getFov()` | `number` | Current vertical FOV in degrees |
| `setFov(degrees)` | `this` | Change the vertical FOV |
| `getZNear()` | `number` | Current near clip distance |
| `setZNear(v)` | `this` | Change the near clip distance |
| `getZFar()` | `number` | Current far clip distance |
| `setZFar(v)` | `this` | Change the far clip distance |

Set `camera.reflections = { quality: "balanced", maxPixels: 65536, maxPasses: 1 }`
to cap all planar materials together. `quality` accepts `"off"`, `"low"`,
`"balanced"` or `"high"`. Optional overrides are `maxDistance` (eye to
finite glass), `sceneDistance` (reflected scene range), `maxHz` (per plane)
and whole-frame integer limits `maxPasses`, `maxPixels`, `maxTriangles`
and `maxDraws` (before batching). Named camera outputs have independent limits.
Assign `null` to restore the balanced defaults. Only materials that request
planar reflections participate. See [Planar glass](PLANAR_REFLECTIONS.md)
for the shader contract, budget table, culling rules and frame traces.

`Profiler.latest()?.frame?.reflections` includes `candidates`, `occluded`,
`visible`, `planes`, `cached`, `deferred`, `passes`, `pixels`, `draws`,
`triangles`, `sourceTriangles`, `meshes`, `culledMeshes`, `lodMeshes`, `dropped`,
`prepareMs` and `encodeMs`. The latter two measure CPU work. Optional
`gpuMs` and `gpuFrame` identify a completed hardware sample, which can arrive
several frames later. Both are null without a completed timing query.

```ts
import { BuiltInComponents, Engine, Scene } from "@whatever-engine/api"
Engine.on("init", () => {
  if (Engine.mode !== "client") return
  const camera = Scene.createEntity()
    .setComponent(new BuiltInComponents.Transform({ position: [0, 5, 10] }))
    .setComponent(new BuiltInComponents.Camera({ fovyDegrees: 60 }))
  Engine.setMainCamera(camera)
  Engine.on("tick", ({ deltaSeconds }) => {
    camera.getComponent(BuiltInComponents.Transform)?.addZ(-5 * deltaSeconds)
  })
})
```

#### `BuiltInComponents.AmbientLight`

Live components and mutable drafts for `editComponent("core:ambient_light")`. Contributes a uniform fill light to the scene. Multiple ambient lights are **additive**.

| Field | Type | Default | Description |
|---|---|---|---|
| `color` | `[r, g, b]` | `[1, 1, 1]` | RGB colour, each channel in `[0.0, 1.0]` |
| `intensity` | `number` | `0.1` | Multiplier for the colour |

| Method | Returns | Description |
|---|---|---|
| `getColor()` | `[r, g, b]` | Copy of the colour tuple |
| `setColor(r, g, b)` | `this` | Change the colour |
| `getIntensity()` | `number` | Current intensity |
| `setIntensity(v)` | `this` | Change the intensity |

```ts
// Soft warm ambient fill
Scene.addAmbientLight([1, 0.9, 0.7], 0.15);
```

#### `BuiltInComponents.DirectionalLight`

Live components and mutable drafts for `editComponent("core:directional_light")`. Simulates an infinitely distant light source (e.g. the sun). Up to **4** directional lights are active simultaneously; extras are silently ignored.

| Field | Type | Default | Description |
|---|---|---|---|
| `direction` | `[x, y, z]` | `[0, -1, 0]` | Normalised direction the light travels **towards** (world space) |
| `color` | `[r, g, b]` | `[1, 1, 1]` | RGB colour, each channel in `[0.0, 1.0]` |
| `intensity` | `number` | `1.0` | Multiplier for the colour |

| Method | Returns | Description |
|---|---|---|
| `getDirection()` | `[x, y, z]` | Copy of the direction tuple |
| `setDirection(x, y, z)` | `this` | Change the direction |
| `getColor()` | `[r, g, b]` | Copy of the colour tuple |
| `setColor(r, g, b)` | `this` | Change the colour |
| `getIntensity()` | `number` | Current intensity |
| `setIntensity(v)` | `this` | Change the intensity |

```ts
// Sun shining down and slightly forward
Scene.addDirectionalLight([0, -1, -0.3], [1, 0.95, 0.8], 1.2);
```

#### `BuiltInComponents.LightVolume`

`Scene.addLightVolume(position, options?)` creates a transform and a
`core:light_volume`. A volume references a precomputed directional grid in
world space. Author one active volume per scene with an `asset` URI such as
`core://lighting/foyer.wlight`. The offline baker reads the saved or open
document without executing scripts. The world position centres an axis-aligned
box. Rotation and scale do not change the box.

| Field | Default | Meaning |
|---|---|---|
| `asset` | `""` | Mod-local output for baking and VFS input for rendering |
| `size` | `[16, 8, 16]` | Full extent in world units on each axis |
| `spacing` | `0.5` | Maximum distance between probes, with a limit of 1,048,576 probes |
| `indirect` | `0.35` | Diffuse reflectance for one bounce, between 0 and 1 |
| `gain` | `1` | Runtime multiplier applied to the baked contribution |

Use Studio's Lighting menu or run
`wmod project bake-lighting . core://foyer --quality final`. Rebuild after
changing static transforms, source settings or volume bounds. A realtime source
is evaluated each frame. A baked source contributes shadowed diffuse light and
a bounce to the file. A mixed source retains live direct light and bakes only
its bounce. A missing or invalid volume falls back to live lighting. If multiple
volumes are loaded at runtime, the first active nonempty asset by entity index
wins. Unload the previous level when switching volumes.

Shaders with `// whatever:clustered` can add
`weBakedIrradiance(worldPosition, unitWorldNormal) * baseColor` to their
linear output. The function returns zero outside the grid. `weHasBake()`
reports whether an asset is resident. The frame profiler reports `lighting.probes`
and `lighting.baked` alongside the live light counts. See [Lighting](LIGHTING.md).

#### `BuiltInComponents.ScreenPanel`

`Scene.addScreenPanel(options?)` creates a `core:screen_panel` entity. Like
other native components it supports live edits, snapshots, cloning and
activation through the scene hierarchy. No camera or transform is required.
Studio and the players draw panels after camera effects, before diagnostics.
Panels are passive and leave input, focus and cursor capture to the game.

```ts
const bar = Scene.addScreenPanel({
  anchor: [0.5, 1], offset: [0, -32], size: [360, 48],
  background: [0.01, 0.01, 0.02, 0.9], padding: 10, text: "West wing",
});
const counter = Scene.addScreenPanel({
  size: [96, 48], anchor: [1, 0], align: "right", monospace: true,
}).setParent(bar);
const panel = counter.getComponent(BuiltInComponents.ScreenPanel);
if (panel) panel.text = "02 / 08";
```

Coordinates increase to the right and down. The viewport is 720 virtual
units high, with width determined by its aspect ratio. A direct panel parent
supplies local bounds and clips its descendants. Other entities only affect
activation. The anchor selects the same relative point on the child and its
container, then adds the offset. A half anchor centers that axis.

| ScreenPanelOptions | Default | Meaning |
|---|---|---|
| `anchor`, `offset` | `[0,0]`, `[0,0]` | Normalized pair clamped to 0–1, then displacement in virtual units |
| `size` | `[240,44]` | Outer width and height. Nonpositive dimensions hide the subtree |
| `text`, `fontSize`, `monospace` | empty, 18, false | Top-aligned, word-wrapped plain text. The painter handles up to 8192 characters and 512 rows |
| `align` | `"left"` | Horizontal alignment of each line, also `"center"` or `"right"` |
| `color`, `background`, `border` | white, transparent, white | Linear RGBA arrays in 0–1 with unpremultiplied alpha |
| `circle` | `false` | Draw the solid background and border as a centered circle using the shorter side as diameter. Ignores `backgroundEnd`. Text, child layout and clipping keep the rectangular bounds. |
| `borderWidth`, `padding` | 0, 8 | Inside border and additional text inset. Children use the full outer rectangle |
| `order` | 0 | Signed 32-bit integer. Higher values draw later among siblings, ties use entity index. All children draw above their parent inside its group |
| `surfaceScale` | 0 | Positive pixels per logical unit start a material surface on this entity |

##### Panels on a moving surface

Attach a panel to a mesh or sprite and give its root a positive
`surfaceScale`. The whole panel subtree becomes the entity's texture at
group 1, binding 0, with a linear sampler at binding 1. UV (0, 0) is top left.
Use the shader's UV mapping to wrap the UI onto a curved or animated mesh.
A mesh with several materials receives the same texture on every primitive.
Use a separate child mesh for a page or a display inset. Sprites still require
a valid original texture. Removing the panel restores the original material.

```ts
const page = Scene.spawnMesh("demo://page.glb", "demo://ink.wgsl", [0, 1, 0]);
page.setComponent(new BuiltInComponents.ScreenPanel({
  size: [400, 600], surfaceScale: 2, background: [0.9, 0.8, 0.6, 1],
}));
const date = Scene.addScreenPanel({
  offset: [24, 32], size: [352, 48], text: "Monday", color: [0.1, 0.1, 0.1, 1],
}).setParent(page);
date.getComponent(BuiltInComponents.ScreenPanel)!.text = "Tuesday";
```

The root fills its own logical size, independent of screen dimensions and
root offset or anchor. Child layout, clipping, fonts and sibling order work
as on screen. Nested surface roots start their own layers. The surface only
appears in the scene, with normal depth, camera effects and entity transforms.
Input and picking remain game-owned. The texture is cleared to transparent,
with egui's premultiplied gamma colour read through an sRGB view. Use an opaque
background for printed pages. Content changes repaint the target. Moving the
mesh reuses its existing texture. The renderer scales the longest edge to at
most 4096 pixels and admits up to 32 active surfaces and 12 megapixels per
scene in entity index order. Oversize or unavailable targets fall back to the
mesh or sprite material and never leak onto the HUD.

#### `BuiltInComponents.SpotLight`

`Scene.addSpotLight(position, options?)` creates a transform and a `core:spot_light`.
Set `shadows: true` in the options to request a single live shadow face.
The beam follows the entity's local negative Z axis, including rotations of its parents.
Supply `color`, `intensity`, `range` and `mode` as for point lights. Both angles are
measured in degrees from the centre of the beam. The inner cone has full strength
and falls off smoothly to the outer cone. Set `innerDegrees` (default 18) between
zero and `outerDegrees` (default 28, below 90). Scale does not affect range.

```ts
const beam = Scene.addSpotLight([0, 3, 0], { range: 24, innerDegrees: 12, outerDegrees: 22 });
beam.getComponent("core:spot_light")!.setColor(1, 0.8, 0.6);
```

#### Volumetric lighting

```ts
const camera = Engine.getMainCamera()!.getComponent("core:camera")!;
camera.volumetrics = "balanced";
camera.mist = [{ min: [-12, -0.3, -20], max: [12, 2.4, 8],
  color: [0.07, 0.1, 0.17], density: 0.018 }];
Scene.addPointLight([1, 2.9, -5], { color: [1, 0.55, 0.2], range: 5, intensity: 6, scattering: 0.01 });
```

Set `scattering` on point or spot lights, including baked and mixed lights.
It scales the contribution of the light's actual intensity, range and cone.
Zero disables it. The screen camera integrates up to 56 metres against the
first visible depth. Up to eight visible mist boxes contribute independently
using linear tint, extinction per metre and drifting 3D noise. Assign the
whole array when changing the boxes. This effect does not affect gameplay
visibility or emit new shadow maps. Geometry stops the view ray but does
not cast volumetric shadows into the beam. Keep ranges inside the room.

| Quality | Pixels per axis relative to scene | Maximum lights | Maximum samples per segment |
| --- | ---: | ---: | ---: |
| Low | 1/4 | 12 | 8 |
| Balanced | 1/3 | 20 | 13 |
| High | 1/2 | 24 | 20 |

Use F3 → GPU to measure integration and the depth-aware composite. Both
run before camera grading and UI. Disabled, empty and out-of-view volumes
require no draw calls. Secondary cameras and glass passes skip these effects.

#### `BuiltInComponents.PointLight`

Edit a live component or use a mutable draft with `editComponent("core:point_light")`.
Light spreads in all directions from the entity's world position. Clustered shaders
share a per-view budget of 1,024 visible point and spot lights. Older shaders
continue to see up to eight point lights through the original uniform.

| Field | Type | Default | Description |
|---|---|---|---|
| `color` | `[r, g, b]` | `[1, 1, 1]` | RGB colour, each channel in `[0.0, 1.0]` |
| `intensity` | `number` | `1.0` | Multiplier for the colour |
| `range` | `number` | `10` | Distance (world units) at which the light reaches zero |
| `mode` | `"realtime" \| "mixed" \| "baked"` | `"realtime"` | How the light contributes to a lighting build |
| `shadows` | `boolean` | `false` | Request six live shadow faces for a point light. Only applies to live direct lighting. |

| Method | Returns | Description |
|---|---|---|
| `getColor()` | `[r, g, b]` | Copy of the colour tuple |
| `setColor(r, g, b)` | `this` | Change the colour |
| `getIntensity()` | `number` | Current intensity |
| `setIntensity(v)` | `this` | Change the intensity |
| `getRange()` | `number` | Current range |
| `setRange(v)` | `this` | Change the range |

Requires a `core:transform` on the same entity to provide the position.

```ts
// Orange glow above the origin
Scene.addPointLight([0, 3, 0], [1, 0.5, 0.1], 2.0, 15);
```

---

## `Physics`

Native Rapier 3D 0.36.1 runs on the simulation worker. Configure it with ordinary ECS
components; `Physics.body(reference)` binds operations without implicitly adding a body.
See [the full physics reference](PHYSICS.md) for shapes, compound bodies, joint frames,
lifecycle, timing, all native option names and supported compile-time capabilities.

```ts
const ball = Scene.createEntity().move([0, 5, 0])
  .setComponent(Physics.RigidBody.dynamic({ ccd: true }))
  .setComponent(new Physics.Collider({ shape: Physics.Shape.sphere(0.5), mass: 2 }));
Physics.body(ball).applyImpulse([0, 3, 0]);
const state = Physics.body(ball).state();
```

Component constructors/factories:

- `new Physics.World(WorldOptions?)`: `core:physics_world`. `defaultWorld` is a lazy
  symbolic entity reference; `Physics.defaultWorld.resolve()` returns its real entity.
- `new Physics.RigidBody({ type?, ...BodyOptions })`, or factories `dynamic`, `fixed`,
  `kinematicPosition`, `kinematicVelocity`: `core:rigid_body`.
- `new Physics.Collider(ColliderOptions)`: `core:collider`. Omitted `body` means same
  entity; explicit body references create compound objects; `body: null` is standalone.
- `new Physics.Joint({ type?, ...JointOptions })`, or factories `fixed`, `revolute`,
  `prismatic`, `spherical`, `generic`: `core:joint` on an independent joint entity.
- Read-only views: `core:rigid_body_state` (`BodyState`) and `core:physics_status` (`Status`).
- `Physics.Shape`: `sphere`, `box`, `capsule`, `cylinder`, `cone`, `plane`, `convexHull`,
  `triMesh`, `compound`. All sizes are full dimensions; capsule height includes its caps.

`Physics.BodyHandle` operations return `this`: `applyImpulse`, `applyTorqueImpulse`,
`addForce`, `addTorque`, `resetForces`, `resetTorques`, `setLinearVelocity`,
`setAngularVelocity`, `teleport`, `setKinematicTarget`, `sleep`, `wake`.
Mutations execute immediately.
`body.state(): BodyState` selects state. Force/impulse options include world-space
`point` and `wake`. `setLinearVelocity` accepts selected axes to preserve the others.

`Physics.world(reference?)` returns a `WorldHandle` with
`castRay(origin, direction, RayOptions): RayHit | null`. Directions normalize;
options include distance, solidity, groups, native filter flags and body/collider exclusions.
`nonFixedBodies(): readonly Entity[]` lists the enabled dynamic and kinematic
bodies in this world, including sleeping bodies. Membership reflects prior
commands. The query returns entity references in ID order without fetching
component data for static bodies.

`intersectShape(position, shape, options?): ShapeHit | null` tests the full
shape at a world-space position and returns a single overlapping collider
and its body (or null for a standalone collider). A clear shape returns null.
`ShapeQueryOptions` supports an optional quaternion `rotation` and the same
query filters as a ray. See [physics queries](PHYSICS.md).
Torque, reset and angular velocity commands accept `{ wake: false }` as well as a legacy boolean. Joints require `connectedBody`. Old `bodyB` inputs remain accepted.

`Physics.onEvent(handler)` returns an unsubscribe function and observes collision/force events after physics. The same events
are available through `Engine.on("physics", ({ event }) => ...)`. Enable events on colliders.

Public types under `Physics`: `Vec3`, `Quat`, `EntityInput`, `WorldOptions`, `BodyOptions`,
`ColliderOptions`, `JointOptions`, `IntegrationOptions`, `BodyRapierOptions`,
`ColliderRapierOptions`, `JointRapierOptions`, `ShapeData`, `BodyState`, `Status`, `Event`,
`RayHit`, `RayOptions`, `QueryFilter`, `ShapeHit`, `ShapeQueryOptions`, `Groups`, `MassProperties`, `Motor`, `Limits`, `JointAxis`,
`LockedAxis`, `CombineRule`, `MotorModel`. Runtime constants include `capabilities`,
`QueryFilterFlag`, `CollisionType`, `TriMeshFlag`, and the six component ID constants.

This build exposes 3D rigid-body physics with enhanced determinism and serial execution.
Compile-time limitations are explicit in `capabilities`; there are no soft-body ECS
components or synchronous JavaScript physics hooks. Collision/solver groups are native.

## `Audio`

Play audio files loaded from the VFS. Supported formats: WAV, OGG/Vorbis, MP3.

```ts
import { Audio, type CloseStrategy, type AudioHandle, type AudioMetadata } from "@whatever-engine/api";
```

### `Audio.play(opts)`

Fire-and-forget playback. The engine loads the file and plays it once; the handle is freed automatically when done. No `AudioHandle` is returned.

```ts
Audio.play({ path: "mymod://sounds/explosion.wav" });
Audio.play({ path: "mymod://music/theme.ogg", volume: 0.5, speed: 1.2 });
```

| Option | Type | Default | Description |
|---|---|---|---|
| `path` | `string` | — | VFS path to the audio file |
| `volume` | `number` | `1.0` | Playback volume (`0.0`–`1.0+`) |
| `speed` | `number` | `1.0` | Playback speed multiplier |

The optional `Audio.play` field `seekMs` sets the initial offset in whole nonnegative milliseconds. The old `seek` spelling uses the same unit. One-shot failures are logged. Use `Audio.load` when the caller must handle errors.

### `Audio.load(opts)` → `Promise<AudioHandle>`

Load an audio file and return a controllable `AudioHandle`. Rejects if the path is invalid or the file cannot be decoded.

```ts
const handle = await Audio.load({ path: "mymod://music/loop.ogg", loop: true, play: true, closeStrategy: "Manual" });
```

| Option | Type | Default | Description |
|---|---|---|---|
| `path` | `string` | — | VFS path to the audio file |
| `play` | `boolean` | `false` | Start playback immediately |
| `volume` | `number` | `1.0` | Initial volume |
| `speed` | `number` | `1.0` | Initial speed |
| `loop` | `boolean` | `false` | Loop playback |
| `closeStrategy` | `CloseStrategy` | `"Auto"` | When to free the handle (see below) |

**`CloseStrategy`**

- `"Auto"` — engine frees the handle and fires the `close` event when playback naturally ends.
- `"Manual"` — mod must call `handle.stop()` to free the resource; useful for sound effects replayed multiple times without reloading.

---

### `AudioHandle`

#### `handle.isStopped()` → `boolean` (sync)

Returns `true` immediately after `stop()` is called, or after the engine fires a `close` event. Safe to call at any time. Use as a guard before any async method:

```ts
if (!handle.isStopped()) {
  await handle.pause();
}
```

#### `handle.play(opts?)` → `Promise<number>`

Resume (or start) playback. Returns the position in ms at the time playback resumed. If already playing, updates `volume`/`speed` and returns the current position.

```ts
const pos = await handle.play({ volume: 0.9, speed: 1.5 });
```

#### `handle.pause()` → `Promise<number>`

Pause playback. Returns the position in ms at the time of pausing.

#### `handle.stop()` → `void` (sync)

Stop playback and free the handle. Fires all `close` handlers immediately. Playback controls and state queries reject after stop. Cached metadata remains available.

Use `handle.info` for cached metadata and `await handle.state()` for one read of `positionMs`, `isPlaying`, `isLooping`, `volume` and `speed`. `handle.on("close", fn)` returns an unsubscribe function. The following individual getters remain available for compatibility.

#### `handle.position()` → `Promise<number>`

Current playback position in ms.

#### `handle.isPlaying()` → `Promise<boolean>`

#### `handle.volume()` → `Promise<number>`

#### `handle.speed()` → `Promise<number>`

#### `handle.isLooping()` → `Promise<boolean>`

#### `handle.metadata()` → `Promise<AudioMetadata>`

Returns `{ durationMs: number | null, sampleRate: number, channels: number }`. The result is cached locally after the first call; subsequent calls return immediately.

#### `handle.seekTo(ms)` → `Promise<number>`

Jump to an absolute position in ms. Returns the **previous** position.

#### `handle.seek(offsetMs)` → `Promise<number>`

Move forward (positive) or backward (negative) by `offsetMs` ms. Returns the **new** position. Clamped to `[0, duration-1]`; seeking past the end pauses at the last ms without closing the handle.

#### `handle.loop(enabled)` → `void` (sync)

Enable or disable looping. Changing this resets the playback position to 0.

#### `handle.on("close", fn)` → `void`

Register a callback fired when the handle closes — either from `stop()` or when the engine auto-closes it (playback ended + `closeStrategy: "Auto"`).

```ts
const sfx = await Audio.load({ path: "mymod://sounds/hit.wav", closeStrategy: "Manual" });
sfx.on("close", () => console.log("sfx freed"));

await sfx.play();
// later...
sfx.stop();
```

---

## `Mods`

### Public mod SDKs

A mod publishes one executable TypeScript file by setting `sdk = "scripts/sdk.ts"`
under `[script]` in `mod.toml`. The provider can omit its startup entry. Consumers
declare the provider in `[dependencies]` and import from `@mods/<id>`. See
[the complete example](MODDING.md#publish-a-mod-sdk). `Mods.all()` and `Mods.find(id)` expose the mod-relative path as `manifest.script?.sdk`. The SDK executes in its importing VM. Use messages to read state owned by its provider.

### Manifest access

`Mods.all()` returns `ModManifest[]` in load order. `Mods.find(id)` returns a manifest or null synchronously. Legacy `Mods.list()` and `Mods.get(id)` return promises. The latter rejects for an absent ID.

```ts
type ModManifest = {
  id: string
  sides: ("client" | "server")[]
  name: string
  version: string
  description: string
  authors: string[]
  license: string
  dependencies: Record<string, string>
  loadOrder: { after: string[], before: string[] }
  script?: {
    entry: string | null
    client: string | null
    server: string | null
    sdk: string | null
    runtime: string
  }
}
```

## `Message`

Messages carry JSON. Use `Message.notify(id, message)` for one-way delivery and `Message.onNotification(handler)` for notifications. Use one request handler for each supported message. Return `undefined` to ignore a request or any JSON value, including null, to reply. Async handlers are supported. Both registration methods return unsubscribe functions.

```ts
import { Message } from "@whatever-engine/api"
const unsubscribe = Message.onRequest(({ message }) =>
  message === "score" ? 42 : undefined
)
```

```ts
import { Engine, Message } from "@whatever-engine/api"
Engine.on("init", async () => {
  const score = await Message.request("scores", "score", {
    timeoutMs: 3000,
    parse(value) {
      if (typeof value !== "number") throw Error("Expected a numeric score")
      return value
    },
  })
  Engine.log("info", String(score))
})
```

Start requests in `init` or later so the receiving mod can process them. Without a parser the result is `Promise<JsonValue>`. Requests to unavailable peers reject immediately. The timeout defaults to 5000 simulation milliseconds and pauses when simulation ticks stop. Expiration cancels the native reply route. Treat the raw event token as opaque. Legacy `sendAndForget`, `send` and `registerMessageHandler` remain available. Legacy handlers ignore null.

---

## `Console`

`Console.register` infers inline argument names and types. Optional arguments may be undefined. Wrap nested declarations in `Console.command({...})` to infer their argument names before inserting them into `subcommands`.

Register developer console commands that users can invoke at runtime.

### `Console.register(spec)`

```ts
Console.register({
  name: "mymod",           // must match [a-z_]+
  description: "My mod commands",
  subcommands: [
    {
      name: "greet",
      description: "Print a greeting",
      args: [
        { name: "name", type: "string", required: true, description: "Name to greet" },
      ],
      handler: ({ name }) => `Hello, ${name}!`,
    },
    {
      name: "count",
      description: "Print a number",
      args: [
        { name: "n", type: "int", required: false, description: "Number (default 42)" },
      ],
      handler: ({ n }) => `Count: ${n ?? 42}`,
    },
  ],
});
```

**`CommandSpec` fields:**

| Field | Type | Description |
|---|---|---|
| `name` | `string` | Command name, must match `[a-z_]+` |
| `description` | `string?` | Shown in `help` |
| `subcommands` | `CommandSpec[]?` | Nested subcommands |
| `args` | `ArgSpec[]?` | Positional arguments |
| `handler` | `(args) => string \| string[] \| Promise<...>` | Called on invocation; return one or more output lines. A node may have both `subcommands` and a `handler` — the handler runs when the node itself is invoked with no matching subcommand token. |

**`ArgSpec` fields:**

| Field | Type | Description |
|---|---|---|
| `name` | `string` | Argument name — used as the key in the handler's `args` object |
| `type` | `"string" \| "int" \| "float" \| "bool" \| "modId" \| "entityId"` | Parsed and validated argument type |
| `required` | `boolean?` | Defaults to `false` |
| `description` | `string?` | Shown in `help <command>` |
| `suggest` | `(current: string) => string[] \| Promise<string[]>` | Optional. Called by the engine to provide autocomplete suggestions as the user types this argument. Receives the current raw text (empty string if nothing typed yet). Return a list of candidate strings; the engine sends the request via IPC and updates the completion dropdown when the promise resolves. Ignored for `modId` and `entityId`, which are completed by the engine. |

Engine-provided argument types work for both built-in and mod commands:

| Type | Completion and validation | Handler value |
|---|---|---|
| `modId` | Prefix matches from the mods loaded on the current runtime side; rejects IDs that are not loaded | `string` |
| `entityId` | Prefix matches from living entities in the current world snapshot; rejects malformed, dead or stale-generation IDs | `string` in `index:generation` format |
| `bool` | Suggests `false` and `true` when no custom suggester is provided; also accepts `1/0` and `yes/no` | `boolean` |

```ts
Console.register({
  name: "target_mod",
  args: [{ name: "target", type: "modId", required: true }],
  handler: ({ target }) => `Selected loaded mod: ${target}`,
});
```

The engine validates arguments before invoking either an engine handler or a mod handler. Invalid IDs produce a console error; no command invocation is sent to the mod. Engine-provided suggestions use current engine state without a mod-side callback or suggestion IPC. Entities can still change after validation, so an entity command should handle an entity disappearing before an asynchronous operation finishes.

The console opens with **F2**. Suggestions are alphabetically sorted, and Up/Down cycles through the entire list. The selected suffix appears as dim preview text; Tab or clicking accepts it, while Enter runs the entered text. Help renders signatures and descriptions on separate, wrapping lines.

The handler receives a `Record<string, string | number | boolean>` where keys are
the `name` fields from the `ArgSpec` list. Missing optional args are absent from
the record (check with `arg in args` or `args.arg ?? default`).

Handlers may return a plain string, a string array (multiple output lines), or a
`Promise` resolving to either. The console shows a "waiting" indicator while a
promise is pending.

Unique root commands use their plain name. When multiple sources register the same
root name, **every** participant is renamed to `<namespace>:<name>`; the plain name
becomes ambiguous and is rejected. Built-ins use `core`, and mod commands use the
mod ID. For example, a mod named `tools` registering `scene` produces `core:scene`
and `tools:scene`, independent of registration order. Subcommand paths stay intact,
and mod handlers/suggesters continue using their original, unqualified paths.
Registering the same root twice within one namespace is a fatal registration error.
In particular, a core mod command that clashes with a built-in prevents the game
from continuing to load, since both would be `core:<name>`.

The built-in `scene load <path>` instantiates any loaded mod's scene using the same
atomic loader as `Scene.loadScene`, without replacing existing entities. For example,
`scene load debug://editor` and `scene load debug://scenes/editor.wscene` load the same
file. It runs on the simulation worker before physics and publishes render updates;
invalid loads report a console error without leaving partial entities. If another
mod registers `scene`, use `core:scene load <path>` instead. The debug mod no longer
registers its own scene loader.

---

## `Network`

Prefer the shared `Type`, `Struct` and `Infer` exports. The `Network` aliases remain supported. Unsupported nested types are checked for packets and client data. After a client-data write fails, `flushData()` continues to report that failure for that client.

The engine owns QUIC transport, TLS, schema validation and binary codecs. Registration validates a specification without opening sockets; explicit `listen` or `connect` starts transport. Mod code uses the bundled API broker and receives no raw sockets or direct network globals.

```ts
// protocol.ts
import { Network, Type, type Infer } from "@whatever-engine/api";

const Hello = Network.Packet({name: Type.String.with({maxLength: 64})});
export const Game = Network.Specification("my_mod:game", {
  login: {
    serverbound: {hello: Hello},
    clientbound: {welcome: Network.Packet({playerId: Type.I32})},
  },
});
type HelloData = Infer<typeof Hello>;
```

The client entry registers that specification.

```ts
import { Game } from "./protocol.ts";
import { Network } from "@whatever-engine/api";

const client = await Network.registerClient(Game);
const bytes = await client.encodePacket("login.hello", {name: "Alex"});
const decoded = await client.decodePacket(bytes); // discriminated union: packet, direction, state, data
```

Definitions are immutable snapshots. Structs and packets use ordered, named fields; arrays accept any descriptor, including structs and optional values. States/packet names are ASCII identifiers, without dots; unsafe property names are rejected. A specification ID must use the registering mod's namespace. Define shared schemas in a local module imported by both side entries, as in `games/test/mods/network_example/scripts/network.ts`.

| Descriptor | JavaScript value | Wire representation |
|---|---|---|
| `Type.I32` | integer number, signed 32-bit | Four bytes, big endian |
| `Type.F64` | finite number | Eight IEEE-754 bytes, big endian |
| `Type.VarInt` | integer number, signed 32-bit | ZigZag followed by ULEB128 |
| `Type.Bool` | boolean | One byte; decoding treats nonzero as true |
| `Type.String` | string | Unsigned ULEB128 UTF-8 byte length, then UTF-8 |
| `Type.Array(type, {maxLength?})` | array | Unsigned ULEB128 element count, then elements |
| `Type.Optional(type)` | value or undefined | Presence byte, then value when present |
| `Struct(fields)` | object | Field values in declared order |

Optional object fields can be omitted. Undefined is represented as null only inside private JSON IPC; it is restored to undefined by the SDK. Public values do not accept null as a substitute. Nested optionals, sparse arrays, unknown object fields, out-of-range numbers and malformed UTF-8 are rejected. Numeric `.with({min?, max?})` bounds affect validation and specification metadata, with no extra wire bytes. String `.with({maxLength})` bounds count UTF-8 bytes.

Native limits: 1 MiB per encoded packet including its two-byte ID, up to 65,536 array elements, 32 schema nesting levels, 100,000 schema/value nodes and 1,024 states. A protocol may contain 65,536 packets. IDs increment across states and both directions, in state declaration order, serverbound then clientbound within each state. Mod load order has no effect. States group packets as metadata; no connection state machine is imposed.

Registration checks the runtime side, ownership, names, schema constraints and server defaults before returning an engine handle. Conflicting/repeated registrations fail; `close()` releases the registration, and mod process exit removes its registrations. The fingerprint is SHA-256 of the ordered canonical specification; native conflict checks also compare the full manifest, and QUIC negotiation checks the digest before delivering mod events.

Both registration handles expose `id`, `specificationId`, `fingerprint`, readonly `packets` (ID/path/state/direction), `decodePacket(bytes)` and `close()`. Client `encodePacket/send/on` and server equivalents infer names/payloads from direction. A client sends serverbound and receives clientbound packets; a server does the reverse. `decodePacket` is an offline inspection method for either direction and does not dispatch receive handlers. Its bytes contain `[u16 packet ID][payload]`, independent of stream framing. The fingerprint is SHA-256 of the ordered canonical specification; client-data definitions are excluded.

The server entry imports the same `Game` specification and declares per-client data.

```ts
import { Game } from "./protocol.ts";
import { Network, Struct, Type } from "@whatever-engine/api";

const ClientData = Struct({
  playerId: Type.Optional(Type.I32),
  tags: Type.Array(Type.String),
});
const server = await Network.registerServer(Game, {
  clientData: ClientData,
  initialClientData: {tags: []},
});
server.on("login.hello", async (packet, client) => {
  client.data.playerId = 42;
  client.data.tags.push(packet.name);
  await client.flushData();
  await server.send(client, "login.welcome", {playerId: client.data.playerId});
});
```

Required client-data fields need initial values. Native connection allocation copies defaults independently for each peer; data remains server/mod-local and is excluded from the wire fingerprint. The SDK proxy validates assignments, nested edits and array mutations before submitting ordered snapshots to native storage. `flushData()` awaits outstanding writes and reports rejected updates. Disconnect makes the data view read-only for cleanup; reconnect gets fresh defaults. `server.validateClientData(value)` validates and copies data offline without inventing a connected peer.

`on(packet, handler)` returns unsubscribe; client handlers receive data, server handlers receive data and `Network.Client<D>`. `server.onConnect/onDisconnect` likewise return unsubscribe. `server.clients` and `getClient(id)` return typed handles. Server `send(client, packet, data)` requires a client belonging to that registration. `broadcast(packet, data)` is explicit. Callback failures and asynchronous data-update failures are logged. Server handlers additionally receive a `Network.PacketContext` as their third argument; client packet handlers receive it as their second argument. Its `transport` is `"stream"` or `"datagram"`.

### QUIC connections and delivery

Install handlers before starting transport:

```typescript
// Server entry; both sides have already registered the shared Game specification.
server.onConnect(async client => {
  // Defaults are independent per connection. These callbacks gate incoming packets.
  client.data.playerId = nextPlayerId++;
  await client.flushData();
});
const listener = await server.listen({address: "0.0.0.0:4444", maxClients: 128});

// Client entry. Strict certificate validation is the API default.
// This local development example explicitly enables TOFU fallback:
await client.connect({address: "localhost:4444", trust: "tofu"});
await client.send("login.hello", {name: "Alex"});
```

`listen` requires a numeric IP and port; port zero chooses a free port. It returns `Network.ListenerInfo {address}`; `server.listener` and `server.listening` expose listener state. `maxClients` defaults to 128 and accepts 1–65536, counting pending TLS handshakes as well as connected clients. `server.stop()` stops the listener and disconnects peers while preserving registration. `server.disconnect(client, reason?)` disconnects one owned client.

Calling `listen` again after `stop` waits for the previous listener's tasks and UDP socket to retire before binding, so reopening the same port needs no caller-side delay or retry.

`connect` accepts `host:port` or `[IPv6]:port`, resolves DNS in native code, and completes after TLS and specification negotiation. It returns `Network.ConnectionInfo {address, maxDatagramSize}`; the datagram limit is the initial negotiated limit and is checked again against the current limit on every send. `client.connected` and `client.connection` expose state. `client.disconnect()` permits reconnecting the same registration. Both sides provide `onConnect` and `onDisconnect` subscriptions; the client connect callback receives connection info, the client disconnect callback a reason, and the server disconnect callback receives the peer and reason. Reconnection creates fresh native peer handles/defaults. Old handles fail sends and writes.

`send` and `broadcast` accept optional `Network.SendOptions {transport?: "stream" | "datagram"}`. The default is one reliable, ordered application stream per connection; independent application streams are not yet exposed. Stream frames are `[unsigned ULEB128 length][u16 big-endian packet ID][payload]`, where length counts ID and payload and excludes its own prefix. Datagram frames are just `[u16 packet ID][payload]`. Datagrams are unordered, may be lost, and must fit the current QUIC limit; oversized datagrams fail without automatic fragmentation or fallback. Reliable frames are capped at 1 MiB including the ID. Strings/arrays use unsigned ULEB128 lengths; standalone VarInt remains ZigZag + ULEB128.

Each connection binds one specification. A reserved control stream exchanges `WHATEVER/1\0` plus its 32-byte SHA-256 digest before mod events are emitted. The server opens one application stream with a one-time one-byte kind marker with value `0`; subsequent bytes are the frames above. Protocol states remain metadata, with IDs unique across every state and direction within the specification. Unknown IDs, wrong directions, invalid payloads, noncanonical/oversized framing, and schema mismatches terminate the connection.

Successful sends mean validation and acceptance into a bounded local queue; they do not acknowledge remote application delivery. Each peer has 64 outgoing packet slots and a 4 MiB byte budget. Broadcast reserves capacity for every current peer before enqueueing, or fails without partial enqueue. The service uses bounded command/event queues. Connect callbacks finish before incoming packets are dispatched, and packet callbacks are acknowledged/serialized per peer; other peers continue independently. Awaiting a reply to an incoming packet inside its own handler would hold that peer's receive queue: send the request and return, then handle the reply separately. Callback errors are logged; failed connect callbacks close the peer. Disconnect/close is immediate and does not flush queued messages. Closing registrations, stopping the engine or reaping a mod closes its network resources.

### Certificates and TOFU

`trust: "strict"` validates the certificate chain, validity and server name against native OS roots. `trust: "tofu"` first attempts the same validation. If this is a new untrusted server, it accepts and remembers the server's SHA-256 public-key identity after TLS proves key possession and the specification handshake succeeds. Future connections must match that key. Servers previously CA-validated while using TOFU policy continue requiring valid CA authentication; they never silently downgrade to TOFU. Certificate renewal with the same pinned key works. The first TOFU connection has no independent protection against server impersonation.

The native engine stores server identities and trust records under the OS local-data directory `WhateverNetwork/<game_id>`, outside every mod's broker-accessible directory. Mods cannot choose certificate/key paths or rewrite the trust database. Development servers generate a persistent self-signed identity automatically. Operators can provide `--tls-cert <chain.pem> --tls-key <key.pem>` and optional client `--tls-ca <authority.pem>`. `--network-data <directory>` selects a separate native identity/trust directory. Trust entries are scoped to the normalized server host and port, independent of specification changes. An unexpected key change fails the connection; explicit trust-management UI is a later addition. No certificate fingerprint is required in the ordinary client API or commands.

## Internal scripting ABI reference

The private `orchestra` operation uses `available`, `submit`, `poll` and `cancel` on the calling mod's host. See [Orchestra requests](IPC.md#orchestra-requests).

The [internal ABI](IPC.md) documents source loading, scoped native capabilities,
ordering and limits. The generated catalogue follows Rust's `ScriptMessage` and
`EngineMessage` DTOs. These are internal in-process operations, not stdin/stdout
messages. Mods should use the public SDK. `command` executes an operation and
returns immediate replies; asynchronous network/mod events use later deliveries.

### Engine → Script

| Message | Key fields |
|---|---|
| `NetworkResponse` | `request_id`, `result`, `error` |
| `PhysicsResponse` | `request_id`, `result`, `error` |
| `PhysicsEvent` | `event` (generational references, collision/force data, tick and substep) |
| `NetworkEvent` | `event`, `registration_id`, `client_id`, `event_id` when acknowledged, event-specific data |
| `Init` | `mod_id`, `engine_version`, `mode`, `initial_scene` |
| `Suspending` / `Resumed` | No fields |
| `Frame` / `Input` | Legacy `delta_seconds` and `frame_number` / `keys_pressed` and `mouse_delta` |
| `Tick` | `tick_number`, `delta_seconds`, `keys_pressed` (key-code array on the wire), `mouse_delta`, `mouse_captured`, `mouse_buttons`, `mouse_buttons_pressed`, `mouse_buttons_released`, `controllers` |
| `AssetResponse` | `request_id`, `path`, `data_base64`, `error` |
| `FileResponse` | `request_id`, `data_base64`, `error` |
| `ModListResponse` | `request_id`, `mods` |
| `ModGetResponse` | `request_id`, `manifest`, `error` |
| `ModMessageReceived` | `source_mod_id`, `request_id`, `payload` |
| `ModMessageReplyDelivered` | `request_id`, `payload`, `error` |
| `AudioLoaded` | `request_id`, `audio_id`, `duration_ms`, `sample_rate`, `channels`, `error` |
| `AudioState` | `request_id`, `audio_id`, `position_ms`, `volume`, `speed`, `is_playing`, `is_looping`, `error` |
| `AudioClose` | `audio_id` |
| `EntityCreated` | `request_id`, `entity_id` |
| `SceneLoaded` | `request_id`, `scene` (`entity_ids`, `script_ids`, `load_time`) or null, `error` |
| `Performance` | `sample`: native `TickTimings` after commit |
| `CommandInvoke` | `request_id`, `command_path`, `args` |
| `ArgSuggestRequest` | `request_id`, `command_path`, `arg_index`, `current` |
| `Shutdown` | `exit_code` |

### Script → Engine

| Message | Key fields |
|---|---|
| `NetworkRequest` | `request_id`, `request` (operation DTO) |
| `PhysicsRequest` | `request_id`, `request` (`worldEntity`, `state`, `body`, `castRay`, `intersectShape`, `nonFixedBodies` operation DTO) |
| `Subscribe` | `events` |
| `Log` | `level`, `message` |
| `SetWindowTitle` | `title` |
| `SetWindowSize` | `width`, `height` |
| `SetPresentation` | `upscaler`, `render_scale`, `sharpness`, `frame_generation` |
| `ResetPresentation` | none |
| `SetWindowMode` | `mode` (`"windowed"` \| `"borderless"` \| `"fullscreen"`) |
| `SetTickRate` | `ticks_per_second` |
| `SetFpsCap` | `fps` (`number \| null`) |
| `SetVsync` | `enabled` |
| `SetMainCamera` | `entity_id` (empty string = clear) |
| `AssetRequest` | `request_id`, `path` |
| `Rumble` | `id`, `low`, `high`, `duration_ms` |
| `FileWrite` | `request_id`, `path`, `data_base64`, `atomic` |
| `FileRead` | `request_id`, `path` |
| `FileDelete` | `request_id`, `path` |
| `ModListRequest` | `request_id` |
| `ModGetRequest` | `request_id`, `mod_id` |
| `ModMessageSend` | `target_mod_id`, `request_id`, `payload` |
| `ModMessageCancel` | `request_id` |
| `ModMessageReply` | `request_id`, `payload` |
| `AudioLoad` | `request_id`, `audio_id`, `path`, `seek_ms`, `play`, `volume`, `speed`, `loop_`, `close_strategy` |
| `AudioPlay` | `request_id`, `audio_id`, `volume`, `speed` |
| `AudioPause` / `AudioQuery` | `request_id`, `audio_id` |
| `AudioSeekTo` / `AudioSeek` | `request_id`, `audio_id` and absolute `position_ms` / relative `offset_ms` |
| `AudioStop` | `audio_id` |
| `AudioSetLoop` | `audio_id`, `loop_` |
| `EntityClone` | `request_id`, `entity_id`, `recursive`, `enabled` |
| `EntitySetEnabled` | `entity_id`, `enabled` |
| `PrefabSpawn` | `request_id`, `path` |
| `EntityCreate` | `request_id` |
| `SceneLoad` | `request_id`, `path` (VFS scene path) |
| `EntityDestroy` | `entity_id` |
| `EntityMove` | `entity_id`, `position` (preserves rotation/scale in native code) |
| `EntitySetParent` | `entity_id`, `parent_id` (string or null) |
| `ComponentSet` | `entity_id`, `component_type`, `data` (native or registered custom schema only) |
| `ComponentPatch` | `entity_id`, `component_type`, `data` (changed top-level custom fields) |
| `EntityTagAdd` / `EntityTagRemove` | `entity_id`, `tag` |
| `ComponentRemove` | `entity_id`, `component_type` |
| `RegisterCommand` | `name`, `description`, `subcommands`, `args`, `has_handler` |
| `CommandResponse` | `request_id`, `output`, `error` |
| `ArgSuggestResponse` | `request_id`, `suggestions` |

## Mod sides and script entries

The `[mod].sides` list defaults to both `client` and `server`. Inactive mods are removed before dependency validation. The `[script]` section may contain optional `entry`, `client` and `server` paths: a side entry overrides `entry`; without either, that mod has no script on that side. `Mods.all()` and `Mods.find(id)` expose only active mods, with `sides: RuntimeMode[]` and nullable script entry paths. `RuntimeMode` is exported as a public type.


A synchronous throw, unhandled rejection or budget trap logs a diagnostic and faults the affected VM. Other mods keep running and shutdown releases the remaining instances.

## Entity lifecycle and startup scenes

`Entity.clone(options?: { enabled?: boolean; recursive?: boolean }): Entity`
copies authored components and descendants with fresh IDs, remapping internal entity
references. Native physics state is rebuilt. The original enabled state is preserved
unless overridden. `Entity.setEnabled(enabled: boolean): this` changes local enabled
state; `Entity.getEnabled(): boolean` reads it. `core:entity` is read-only
metadata containing `enabled` and inherited `active` flags. Disabled ancestors make
their descendants inactive: no rendering, lighting, camera or physics simulation.
Mod tick callbacks are global; they continue running, so scripts can enable entities.

`Scene.initialScene(): LoadedScene | null` returns the scene preloaded before Init
by the core mod's top-level `initial_scene = "my_game://main"` setting in mod.toml.
`LoadedScene.path` identifies its source. Mods can attach behavior to those IDs
instead of instantiating the scene again. Startup chooses its first enabled camera;
scripts can select another camera normally. Init now includes optional initial_scene
metadata.

New joints belong on their first rigid body. Construct `Physics.Joint.fixed({
connectedBody: otherBody })` (or revolute/prismatic/spherical/generic) and attach it
to the owning body. Local A anchors describe the owner; B anchors describe the
connected body. Legacy bodyA/bodyB descriptors remain readable for older mods.

Component queries omit inactive entities. Direct component reads and scene-local lookups still access disabled templates.

`Entity.getComponent("core:world_transform"): readonly transform data | null` reads the inherited world transform. This derived component is read-only.

## Animation and pose constraints

`new Skeleton(joints)` takes an ordered array of `RigJoint` records. A joint has
a unique name, an optional parent name earlier in the list, a local position
and optional xyzw unit rotation and scale. The bind pose is `rig.rest`.
`rig.pose(source?)` makes independent writable local transforms. Use
`rig.evaluate(pose, world?)` for all composed transforms or
`rig.socket(pose, name, world?)` for a single attachment. Treat results as
read-only. When world is omitted the result is in model coordinates.

`new AnimationController(rig, clips)` takes a record of named `AnimationClip`
values. Duration, time, fades and deltas are seconds. A clip has positive
`duration`, optional `loop`, `tracks` mapping joint names to ordered keys
with time and optional position, rotation and scale, optional ordered
`markers` with name and time, and an optional `sample(pose, seconds, rig)`
callback. Missing key channels use the bind transform. Translations and
scales interpolate linearly. Rotations use the short arc. A procedural
sample can edit the keyed local pose. Clip data can be shared across instances.

- `play(name, { layer, mask, weight, fade, speed, start, restart }?)` selects
  a clip on the default base layer or a named layer. Layers override in
  creation order on the selected joint names, with weights from zero to one.
  Re-selecting the same clip preserves its time unless restart is true.
- `update(dt)` advances non-negative playheads and returns the composed
  `controller.pose`. This is a fresh writable pose. Procedural edits such as foot
  placement leave the sampled layers, later fades and bind pose intact.
  `controller.markers` contains crossings in the interval
  (previous, current], including loop number and layer. Use times above zero.
  Each layer is bounded to 4096 loops per call. Fading out stops markers.
- `seek(seconds, layer?)` skips events. `update(0)` samples immediately.
  `status(layer?)` returns the clip name, time and finished flag or null.
  `stop(layer?, fade?)` releases a layer. `reset()` clears all state.
- After sampling, `rig.aim(pose, name, localAxis, target, weight?, maxDegrees?)`
  and `rig.twoBone(pose, end, {target, pole, bend?, orientation?, weight?})`
  edit the pose. Use model coordinates for target, pole and desired end
  rotation. The analytic solver rotates the two ancestors of the end joint
  and reports position, residual distance and reached. Bend limits are
  minimum and maximum degrees from straight. Unreachable goals clamp
  without stretching the links. Use uniform chain scales for rigid links.
- `PoseMath` exposes dot, cross, plus, minus, multiply, scale, length,
  unit, lerp, inverse, normalize, combine, euler (degrees), rotate, between,
  slerp, compose and mix for `Point3`, `Rotation4` and `JointPose`.

For rendering, author transforms named for the glTF skin joints under the
mesh renderer, typically as a prefab hierarchy. Copy the sampled local
transforms onto those entities. The ordinary CPU vertex stream supports
JOINTS_0 and WEIGHTS_0 with up to four influences, inverse bind matrices,
normals and shadows. Matching is per drawable, stops at nested mesh roots
and uses the displayed interpolated pose. A missing or ambiguous binding,
an unsupported influence set or a shader requesting GPU instancing retains
static geometry. Bind-pose bounds never cull animated vertices. The runtime
samples mod-supplied tracks. Embedded glTF animation clips are not imported.

## Window pointer and text

`Window.setInputMode("pointer" | "text" | "game" | "default")` sends
`SetInputMode { mode }` to the desktop player. Pointer and text release
capture and keep clicks out of captured mouse input. Game requests capture
when focused. Default restores click-to-capture. Escape and focus loss
release capture. `Window.close()` requests normal desktop exit or finishes the Android
activity. iOS ignores the request and lets the system manage app lifetime.
Window commands are client-only.

Tick fields `focused` and `console_open` provide `Input.focused` and
`Input.consoleOpen`. Focus tracks the native game window. F2 temporarily
releases gameplay controls while focus remains with the window. Closing
the console restores capture in game mode. Mouse capture alone cannot
indicate whether a game should pause.

Tick may carry `pointer`. `Input.pointer` is null outside active pointer
or text input, otherwise a read-only `PointerInput`. Coordinates x, y and
width share the 720-unit screen panel viewport. Check inside for hover.
The primary button has down, pressed and released. Scroll uses line units.
Text holds printable characters committed this tick in text mode. Use
key edges separately for backspace, return and navigation. The pointer
edges, scroll and text are consumed once per simulation tick.

`ScreenPanel` accepts a VFS `font` path to TTF or OTF, `letterSpacing` in
virtual units, and an optional RGBA `backgroundEnd` for a horizontal
gradient from background. Each egui context attempts up to 24 different
font paths, each at most 8 MiB. The usual proportional or monospace
typeface draws while a font loads or when unavailable.
