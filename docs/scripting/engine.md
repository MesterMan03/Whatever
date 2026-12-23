# `Engine`

Use [Input](input.md) for controls, [Time](timing.md) for simulation timing and [Camera](cameras.md) for view settings.

## `Engine.mode`

Read-only `"client" | "server"`, available during top-level mod evaluation as well as event handlers. The VM bootstrap sets it before importing the mod. `init` includes the same `mode` alongside `modId` and `engineVersion`. `gameVersion` gives the core mod’s `[mod].version`, including in loose games. The numeric `buildNumber` (wire field `build_number`) is fixed in an export. Studio and source runs report the latest successful host build, or 0 before the first build. Loose `--mods` runs omit `buildNumber`. Runs without core also omit `gameVersion`. The console command `version` reports these values alongside the engine version.

Simulation ticks run on a separate engine worker. Mods execute directly in dependency order; native calls take effect before returning. The server runs this worker without a window, GPU or audio output device. FPS and vsync affect presentation only. Invalid tick rates (nonpositive, nonfinite or unrepresentable) are logged and ignored.

Window and audio methods, `Engine.setFpsCap`, `setVsync`, `setMainCamera`, `getMainCamera` and `clearCamera` reject use in server mode. ECS component data, native physics and entity operations remain available there, including components a client may later render.

## `Engine.on(event, handler)` → `() => void`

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

## Events

| Event | Payload | Description |
|---|---|---|
| `init` | `{ modId, engineVersion, gameVersion?, buildNumber?, mode }` | Fired once after engine initialization; server has no window |
| `exit` | `{ exitCode }` | Fired on shutdown; VM is released after exit delivery |
| `suspending` / `resumed` | `{}` | Host lifecycle notifications before suspension and after resuming |
| `tick` | `{ tickNumber, deltaSeconds, keysPressed, mouseDelta, mouseCaptured, mouseButtons, mouseButtonsPressed, mouseButtonsReleased }` | Runs on ticks when this handler is free; no overlapping invocations |
| `modMessage` | `{ sourceModId, message, requestId? }` | Message from another mod (see `Message`) |
| `physics` | `{ event: Physics.Event }` | Native collision/contact-force event after physics |

## `Engine.log(level, message)`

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

## `Engine.setTickRate(ticksPerSecond)`

Override the game tick rate at runtime. Takes effect on the next tick.

```ts
Engine.setTickRate(60); // 60 ticks per second
```

The default tick rate is set by `[game].tick_rate` in `core/mod.toml` (default: 60).

## `Engine.setFpsCap(fps)`

Set a maximum frames-per-second limit. Pass `null` to remove the cap (uncapped).
When a cap is set the engine uses `ControlFlow::WaitUntil` for precise frame pacing;
without a cap the GPU present (vsync) is the only pacing mechanism.

```ts
Engine.setFpsCap(60);   // cap at 60 FPS
Engine.setFpsCap(null); // uncapped
```

## `Engine.setVsync(enabled)`

Enable or disable vertical sync. Takes effect immediately by reconfiguring the wgpu
surface present mode (`AutoVsync` / `AutoNoVsync`).

```ts
Engine.setVsync(true);  // on (default)
Engine.setVsync(false); // off
```

## `Engine.setMainCamera(entityOrId)`

Designate an entity as the scene's active camera.  The entity must have both
`core:camera` and `core:transform` components attached; the engine reads them
every frame to produce the view-projection matrix.

Only this camera drives the screen. Additional cameras can render to
[material textures](cameras.md#live-camera-textures) without changing the active camera.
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

## `Engine.getMainCamera()` → `Entity | null`

Read the current camera from the committed revision plus local camera commands. Useful for restoring the
previous view after a mod temporarily installs a camera. Available on the client only.

## `Engine.clearCamera()`

Remove the active camera.  The screen clears to black and shows a "no active
camera" warning until `Engine.setMainCamera` is called again.

```ts
Engine.clearCamera();
```

## Application lifecycle and saves

`Engine.on("suspending", callback)` runs on a host suspend notification before the simulation
stops ticking. `Engine.on("resumed", callback)` runs on return before the next tick.
Merely switching focus is separate. A host without suspend notifications may never deliver either
event. Input is reset and the tick deadline is restarted. Suspended time does not advance physics
or tick-based timers. Save during play as well; the OS can terminate the process without a callback.
`File.writeAtomic(path, data)` uses the ordinary per-game, per-mod sandbox and resolves after
replacement. The native `FileWrite` command accepts `atomic: true` to stage the UTF-8 data beside
the destination and rename it after writing. This protects the last complete file on write failure.
