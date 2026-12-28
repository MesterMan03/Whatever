# @whatever-engine/api

## Graphics

Texture `loadAsset` accepts same-mod [layered and grid materials](../docs/COOKING.md#custom-graphics-uploads) and raw `.bin` data. A buffer accepts raw `.bin` data.

- `Graphics.available()`
- `Graphics.memoryUsage()` → `{ bytes, limit, resources }`
- `Graphics.createBuffer({ size, data? })` → `write(data, byteOffset?)`, `loadAsset(path)`
- `Graphics.createTexture({ width, height, format?, mipLevels?, layers?, data? })` → `loadAsset(path)`, `write(data)`, `writeRegion(region, data)`
- `Graphics.createSampler({ filter?, address?, anisotropy? }?)`
- `Graphics.createRenderTarget({ width, height, format?, history? })`
- `Graphics.createSurface({ name, texture, sampler })`
- `Graphics.createPipeline({ shader, vertex?, fragment?, buffers?, bindings?, topology?, cull?, blend?, depthWrite?, depthCompare? })`
- `Graphics.createRenderPass({ draws, visibility?, color?, depth?, clearColor?, clearDepth?, enabled?, update? })` → `setDraws(draws)`
- `Graphics.createComputePipeline({ shader, entry?, bindings })`
- `Graphics.createComputePass({ pipeline, bindings, groups, enabled?, update? })`
- `Graphics.submitCompute(steps, buffer, byteOffset?, byteLength?)` and `Graphics.pollCompute()` for ordered dispatch and asynchronous range reads
- `pass.timing()` for the latest profiled GPU sample
- `pass.setEnabled(enabled)`, `pass.invalidate()`, `resource.destroy()`

See [Graphics and WGSL examples](../docs/scripting/graphics.md).

## Script mixins

- `@Mixin(className)`
- `@Inject(method, At.HEAD | At.TAIL | At.RETURN | At.BEFORE_INVOKE | At.AFTER_INVOKE | At.FIELD_READ | At.FIELD_WRITE | At.CONSTANT, options?)`
- `@Wrap(method)`
- `@Redirect(method, { invoke, ordinal? })`

See [hook contexts and examples](../docs/scripting/mixins.md).

## Runtime

The engine embeds this SDK, a TypeScript compiler and isolated QuickJS Wasm VMs.
Mods distribute JS/TS/JSON source, compiled on the destination machine by the
embedded compiler. The npm package supplies development types.
Native queries and scene mutations execute synchronously inside the engine.

## Usage

```ts
import { Engine, Input, Time, Window, File, Scene, Entity, Physics, Mods, Message, Console, Audio } from "@whatever-engine/api";

Engine.on("init", ({ modId, gameVersion, engineVersion }) => {
  Engine.log("info", `${modId} on game ${gameVersion ?? "dev"}, engine ${engineVersion}`);
});

Engine.on("tick", () => {
  if (Input.isPressed("KeyW")) {
    // Use Time.deltaSeconds when recording movement commands.
  }
});
```

The engine-owned VM contains this API and resolves `@whatever-engine/api` before loading the mod. No runtime install or workspace ancestry is required. Leave this import external when bundling mods. The npm package remains available for editor types.

Mods may import local JS/TS/JSON source inside their own directory. Use the engine API for file I/O and logging. See [`docs/SANDBOX.md`](../docs/SANDBOX.md) for the import and capability allowlists and build instructions.

## API

### `Orchestra`

- `Orchestra.available`, `Orchestra.musicians`, `Orchestra.latest()`
- `Orchestra.compose(fn)`, `Orchestra.composition(module, name)`
- `Orchestra.play(task, ...args)`, `Orchestra.perform(task, ...args)`
- `Orchestra.play(block, options?)`, `Orchestra.ensemble(block, options?)`, `Orchestra.supervise(block)`
- `Orchestra.map(items, task, ...extra)`, `Orchestra.reduce(items, task, initial)`
- `Orchestra.rest(ms)`, `Orchestra.refrain(hz, block)`
- `Orchestra.harmony(value)`, `Orchestra.pass(value)`, `Harmony.release()`
- `Orchestra.chord(tasks).finale(task).play()`
- `Orchestra.score<I, R>((builder, input) => builder.add(task, input))`
- `Composition.play(...args)`, `Composition.schedule(...args)`, `Score.play(input, scope?, options?)`
- `Component.orchestra`, `Ensemble.active`, `Ensemble.cancel()`, `Ensemble.join()`
- `Performance.status`, `Performance.completed`, `Performance.result`, `Performance.stats`, `Performance.cancel()`, `Performance.join()`

See [workers, scopes, data and profiling](../docs/scripting/orchestra.md).

### Component reference fields

- `session: RunSession | null = null` — infer a reference to a concrete mod-local component; call its methods directly
- `Type.Component(RunSession)` — explicit descriptor, usable with `Nullable`, `Array` and `Struct`

Experimental engine backend and build instructions: [`docs/EMBEDDED_SCRIPTING.md`](../docs/EMBEDDED_SCRIPTING.md).

### `Prefab`

- `Prefab.spawn(path)` — create an independent hierarchy immediately; returns `PrefabInstance`
- `PrefabInstance.root`, `.get(scriptId)`, `.entities()` — access the fresh root and its local named descendants

Prefab JSON and library imports: [`docs/ASSETS.md`](../docs/ASSETS.md).

### `Engine`

- `Engine.mode` — read-only `"client" | "server"`, available before top-level evaluation
- `Engine.on(event, handler)` → `() => void` — subscribe to an engine event (`init`, `exit`, `suspending`, `resumed`, `tick`, `modMessage`, `physics`)
- `Engine.on("init", ({ modId, mode, engineVersion, gameVersion, buildNumber }) => { ... })` — `gameVersion` comes from core, including with `--mods`. Only project launches supply `buildNumber`.
- `Engine.log(level, message)` — log through the engine logger (`"info"`, `"warn"`, `"error"`)
- `Engine.setTickRate(ticksPerSecond)` — override the game tick rate at runtime
- `Engine.setFpsCap(fps | null)` — set FPS cap; `null` = uncapped
- `Engine.setVsync(enabled)` — enable or disable vertical sync
- `Engine.setMainCamera(entityOrId)` — designate a live entity as the active camera
- `Engine.getMainCamera()` → `Entity | null`
- `Engine.clearCamera()` — remove the active camera (screen goes black with a warning)

Tick payloads include `mouseCaptured`; `mouseDelta` is `[0, 0]` while uncaptured.
Pending mouse motion is discarded on release, including for busy async handlers.

### Display and platform

- `Display.width`, `Display.height`, `Display.pixelRatio`, `Display.refreshRate`
- `Display.orientation`, `Display.safeArea: SafeArea`
- `Platform.os: PlatformOS`, `Platform.runtime`, `Platform.capabilities: PlatformCapabilities`

### `Input`

- `Input.touches: readonly TouchPoint[]`
- `const gestures = new GestureTracker()`
- `gestures.update(samples, deltaSeconds): readonly Gesture[]`
- `gestures.reset()`
- [Touch and display conventions](../docs/scripting/input.md#touch-input-display-and-platform)

Read-only input for the current tick, available in component hooks and any other
function without a tick listener.

- `Input.keysPressed` → `PressedKeys`
- `Input.isKeyDown(key: KeyCode)` → `boolean`
- `Input.isAnyPressed(...keys: KeyCode[])` → `boolean`
- `Input.areAllPressed(...keys: KeyCode[])` → `boolean`
- `Input.isShiftPressed()` / `Input.isControlPressed()` → `boolean`
- `Input.isAltPressed()` / `Input.isSuperPressed()` → `boolean`
- `Input.mouseDelta` → `readonly [number, number]`
- `Input.mouseButton(button)` / `Input.triggerButton(side, threshold?)` — digital bindings
- `Input.mouseButtonsReleased` / `Input.wasMouseButtonReleased(button)`
- `action.becameDown` / `action.becameUp` — aggregate held-state transitions
- `Input.mouseCaptured` → `boolean`

- `Input.gamepads`, `Input.connectedGamepads`, `Input.disconnectedGamepads`
- `pad.isDown(button)`, `pad.wasPressed(button)`, `pad.wasReleased(button)`
- `pad.leftStick`, `pad.rightStick`, `pad.leftTrigger`, `pad.rightTrigger`, `pad.id`, `pad.layout`
- `Input.wasKeyPressed(key)`, `Input.wasKeyReleased(key)`
- `Input.rumble(id, { low, high, durationMs })`
- `Input.defineActions(definitions, { gamepadId? }?)`
- `Input.button(...bindings)`, `Input.axis(...bindings)`, `Input.vector2(...bindings)`
- `Input.key(code)`, `Input.padButton(button)`, `Input.trigger(side)`, `Input.keys2D(directions)`, `Input.stick(side, { deadzone? }?)`
- `action.value`, `button.wasPressed`, `button.wasReleased`, `action.rebind(...bindings)`, `action.prompt()`

### `Time`

Read-only timing for the current tick, available throughout the mod.

- `Time.tickNumber` → `number`
- `Time.deltaSeconds` → `number`

### `PressedKeys` / `KeyCode`

`Input.keysPressed` and tick `keysPressed` expose immutable held-key snapshots. `KeyCode`
provides autocomplete for supported key names. Existing `.includes()` checks work.

- `keys.isPressed(key: KeyCode)` → `boolean`
- `keys.isAnyPressed(...keys: KeyCode[])` → `boolean`
- `keys.areAllPressed(...keys: KeyCode[])` → `boolean`
- `keys.isShiftPressed()` / `keys.isControlPressed()` → `boolean`
- `keys.isAltPressed()` / `keys.isSuperPressed()` → `boolean`
- `keys.includes(key: KeyCode)` → `boolean`
- `keys.size` → `number`
- `keys.toArray()` / `keys.toJSON()` → `readonly KeyCode[]`
- `[...keys]` → `KeyCode[]`
- `new PressedKeys(codes?: readonly KeyCode[])` → `PressedKeys`

### `Profiler`

- `Profiler.now()` → monotonic milliseconds
- `Profiler.recording` → whether detailed profiling is active
- `Profiler.measure(name, work)` → result of a synchronous region
- `Profiler.latest()` → `DeepReadonly<TickTimings> | null` (frame counters include `drawCalls`, `unbatchedDrawCalls`, `lighting`, `reflections`, `gpuFrame` and `gpuMs`)
- `Profiler.runtime()` → previous VM tick/script timings (scene-replication fields remain zero)
- `Profiler.memory()` → `Readonly<MemoryUsage>` — backend and available memory metrics. Browser heap sizes are unavailable.
- `SceneSnapshot.revision`, `.has(id)`, `.get(id)`, `.entities()`

### `Window`

- `Window.editText(text: string, maxLength?: number): Promise<string | null>` (Xbox)

- `Window.setTitle(title)` — change the window title
- [`Window.setPresentation(options?: PresentationOptions)`](../docs/scripting/window.md#windowsetpresentationoptions-presentationoptions) selects the render scale, sharpening, frame generation and `upscaler` (`"auto"`, `"metalFxTemporal"`, `"metalFxSpatial"`, `"nis"`, `"fsr1"`, `"fsr3"` or `"bilinear"`). Use `renderScale: RenderScale.Quality` for 67% of each output dimension. Auto prefers MetalFX Temporal on supported Apple devices and uses Spatial with frame generation. On Windows x64 DX12, use `"fsr3"` at scale 1 for Native AA. AMD frame generation works with every upscaler. Read `Profiler.latest()?.frame?.upscaler` and `frameGenerator` for the effective methods.
- `Window.resetPresentation()`
- `Window.setSize(width, height)` — request a new inner size in physical pixels (no-op in fullscreen modes)
- `Window.setMode(mode)` — set display mode: `"windowed"`, `"borderless"`, or `"fullscreen"`

### Game services

- `GameServices.provider` → `GameProvider`
- `GameServices.status` → `GameServiceStatus`
- `GameServices.ready` → `boolean`
- `Achievements.status(key: string)` → `AchievementStatus`
- `Achievements.unlock(key: string)` → `boolean`
- `Achievements.show()` → `boolean`
- `Leaderboards.submit(key: string, score: number)` → `boolean`
- `Leaderboards.status(key: string)` → `SubmissionStatus`
- `Steam.overlayEnabled`, `Steam.isSteamDeck` → `boolean`
- `Steam.openOverlay(panel: "friends" | "community")` → `boolean`
- `GameCenter.showDashboard()` → `boolean`
- `GameCenter.setAccessPointVisible(visible: boolean)` → `boolean`

### `Discord`

Community invites and desktop Rich Presence for the core mod. [Configure a public application ID](../docs/scripting/discord.md) for Rich Presence.

- `Discord.openInvite(code: string)` → `boolean` · desktop and web, on player input
- `Discord.available` → `boolean`
- `Discord.connected` → `boolean`
- `Discord.setActivity(activity: DiscordActivity)` → `boolean`
- `DiscordActivity.buttons?: readonly DiscordButton[]` · up to two `{ label, url }` links
- `Discord.clearActivity()` → `boolean`

### `Voice`

- `Voice.requestMicrophone()` → `void`
- `Voice.update(scene: Voice.Scene)` → `Voice.Status`

See [Steam proximity voice](../docs/scripting/voice.md).

### `Microphone`

Declare `microphone = true` under `[permissions]` in the mod manifest. See the [scripting guide](../docs/scripting/microphone.md) for consent and sample handling.

- `Microphone.granted` → `boolean`
- `Microphone.devices()` → `string[]`
- `Microphone.start(device?: string)` → `void`
- `Microphone.read()` → `MicrophoneChunk`
- `Microphone.stop()` → `MicrophoneChunk`

### `File`

Sandboxed per-mod file I/O. Paths must not contain `..`.

- `File.write(path, data)` → `Promise<void>` sends UTF-8 text directly to the host, as does `writeAtomic`.
- `File.writeAtomic(path, data)` → `Promise<void>`
- `File.read(path)` → `Promise<string>`
- `File.list(directory)` → `Promise<string[]>` returns sorted filenames directly inside a sandboxed directory. A missing directory gives an empty array.
- `File.delete(path)` → `Promise<void>`

### Synchronous access

Use the `Entity` returned by creation or cloning directly. Call `entity.getComponent(type)` for live access, `entity.copyComponent(type)` for detached data, `Scene.query(selectors)` for matching entities and `Physics.defaultWorld.resolve()` for the default world. The pending API was removed in 0.12.0. SDK fields and event names now use camelCase. See [tick timing](../docs/scripting/timing.md#tick-order-and-direct-calls).

### `Component`

- `class MyComponent extends Component` — exported classes define custom components
- `static readonly type = "mod_id:name"` — optional stable identity; defaults to `mod_id:ClassName`
- `component.entity` → `Entity`; `component.id` → component type ID
- `start()` / `tick(deltaSeconds)` → `void | Promise<void>`
- `onEnable()` / `onDisable()` / `destroy()` → `void`
- `field(type, default, { label?, tooltip? })` → inferred field value

### Shared schemas

- `Type.I32/F64/VarInt.with({ min?, max? })`
- `Type.Bool`, `Type.String.with({ maxLength? })`
- `Type.Array(element, { maxLength? })`, `Type.Optional(inner)`, `Struct(fields)`
- `Type.Nullable(inner)`, `Type.Enum(choices)`, `Type.Tuple(...elements)`
- `Type.Entity`, `Type.Asset`
- `Infer<typeof descriptor>`, `DataType<T>`, `ComponentClass<T>`, `ComponentData<T>`, `FieldEditor`

### `Entity`

A live entity in the scene. Returned by `Scene.createEntity`, `Scene.listEntities`, `Scene.query`, and `Scene.spawnSprite`. Native component IDs and custom component classes infer their return types.

- `entity.id` — generation-aware ID available immediately
- `entity.exists`, `entity.name`
- `entity.hasComponent(kind)` → `boolean`
- `entity.getActive()` → `boolean`
- `entity.editComponent(kind, callback)` → `this` (synchronous draft with entity references)
- `entity.setEulerDegrees(x, y, z)` → `this`
- `entity.setRotation([x, y, z, w])` → `this` — set local quaternion, preserve position and scale
- `entity.destroy()` — destroy the hierarchy immediately
- `entity.setComponent(component)` → `this` — registered native/custom class instances only
- `entity.setMeshGeometry(vertices, indices, doubleSided?)` → `this` — client mesh renderer
- `entity.setColliderGeometry(vertices, indices, flags?)` → `this` — live standalone physics collider
- `entity.removeComponent(componentIdOrClass)` → `this`
- `entity.getComponent(componentIdOrClass)` → `T | null` — live handle for editable components
- `entity.move(position)` → `this` — update `core:transform` position, preserve rotation/scale
- `entity.setParent(parent | null)` → `this` — accepts entities, references or IDs
- `entity.getParent()` → `Entity | null` — return the parent entity
- `entity.getChildren()` → `readonly Entity[]` — return all direct children

### `EntityRef` / `EntityReference`

- `new EntityRef(entityOrId)` / `Scene.ref(entityOrId)` — typed references in nested component data
- `reference.id` — opaque ID, available immediately
- `ComponentValue` — component JSON with typed entity references
- `entity.addTag(tag)` / `entity.removeTag(tag)` → `this`
- `entity.getTags()` → `readonly string[]`
- `entity.hasTag(tag)` → `boolean`

### `Scene`

Entity and component management. Methods that accept a raw `entityId` string are provided for cases where only an ID is available; prefer `Entity` methods when possible.

- `Scene.revision` → `number`
- `Scene.positionBatch(entities)` → `PositionBatch` — reusable local positions for up to 65,536 resolved entities
- `batch.length` → `number` — fixed row count
- `batch.set(index, x, y, z)` → `this` — stage one position, filling every row before the first commit
- `batch.commit()` → `void` — validate and submit all rows in order, retaining the positions for reuse
- `Scene.find(idOrReference)` → `Entity | null` (checks whether the entity handle is still live)
- `entity.copyComponent(selector)` → detached native component or custom fields, or null
- `Scene.snapshot()` → `SceneSnapshot`
- `Scene.createEntity()` → `Entity`
- `Scene.loadScene(path)` → `LoadedScene`
- `Scene.ref(entityOrId)` → `EntityRef`
- `Scene.listEntities()` → `readonly Entity[]`
- `Scene.findByTag(tag, { includeDisabled? })` → `readonly Entity[]`
- `Scene.findByTags({ all?, any?, none?, includeDisabled? })` → `readonly Entity[]`
- `Scene.createQuery(fields)` → `ColumnQuery<S>`
- `query.read()` → `ColumnBatch<S>` — detached Float64Array columns with ordered IDs and count
- `batch.commit()` → `void` — validate and submit numeric changes once
- `Scene.query({ pose: BuiltInComponents.Transform })` → rows with `entity` and inferred aliases
- `Scene.query(selectors)` → rows with `entity` and typed `components`
- `Scene.spawnSprite(texture, shader, position, scale?, options?)` → `Entity` — convenience
- `Scene.listMeshes(prefix)` → `string[]` — model paths under a folder of the calling mod
- `Scene.inspectMesh(path, { scene?, collision? }?)` → `MeshInfo` — bounds and optional collision data
- `Scene.spawnMesh(mesh, shader, position, options?)` → `Entity` — convenience
- `Scene.spawnText(text, position, options)` → `Entity` — convenience
- `Scene.addAmbientLight(color?, intensity?)` → `Entity` — convenience
- `Scene.addDirectionalLight(direction, color?, intensity?)` → `Entity` — convenience
- `Scene.addPointLight(position, color?, intensity?, range?)` → `Entity` — convenience
- `Scene.addSpotLight(position, options?)` → `Entity`
- `Scene.addLightVolume(position, options?)` → `Entity`
- `Scene.addScreenPanel(options?)` → `Entity`

Built-in component types include `core:transform`, `core:sprite_renderer`, `core:mesh_renderer`, `core:text_renderer`, `core:camera`, `core:ambient_light`, `core:directional_light`, `core:point_light`, `core:spot_light`, `core:light_volume`, `core:screen_panel`. `getComponent` returns live fields and class helpers. Retained handles stay live across turns. Field assignments, nested edits and component removal cleanup take effect immediately. `editComponent` batches edits to a synchronous draft.

Entity and component reads fetch only the requested data. Repeated reads within
a turn reuse cached data until an engine write affects it.

### `LoadedScene`

- `scene.get(scriptId)` → `Entity`, `scene.find(scriptId)` → `Entity | null`
- `scene.entities()` → `Entity[]`
- `scene.entityCount` → `number`
- `scene.loadTime` → `number` (milliseconds)

### `BuiltInComponents.Transform`

Prefer direct field access on built-in components. Individual scalar, text and asset getters and setters below remain for compatibility. Setters return `this`.

- `getX/Y/Z()`, `setX/Y/Z(v)`, `addX/Y/Z(v)` — individual position components
- `getPosition()` → `[x, y, z]`, `setPosition(x, y, z)` — full position
- `getScaleX/Y/Z()`, `setScaleX/Y/Z(v)` — individual scale components
- `getScale()` → `[x, y, z]`, `setScale(x, y, z)`, `setScaleUniform(s)` — full scale
- `getRotation()` → `[x, y, z, w]`, `setRotation(x, y, z, w)` — raw quaternion
- `getEulerRadians/Degrees()` → `[rx, ry, rz]` — intrinsic XYZ decomposition
- `setEulerRadians/Degrees(rx, ry, rz)` — set from intrinsic XYZ Euler angles
- `rotateX/Y/Z(degrees)` — incremental world-space rotation around axis
- `distance(other)` → `number` — Euclidean distance between positions

### `BuiltInComponents.SpriteRenderer`

- `cameraFeed: string | null`
- `visibility: "both" | "main" | "camera"`
- `getTexture()`, `setTexture(path)` — VFS texture path
- `getShader()`, `setShader(path)` — explicit VFS shader path (see `docs/SHADER.md`)

### `BuiltInComponents.MeshRenderer`

- `instanceData?: [number, number, number, number]` — optional instanced shader input at location 7

- `entity.hasComponent("core:mesh_renderer")` checks presence without reading the mesh

- `geometry?: BuiltInComponents.MeshGeometry` for [inline indexed triangles](../docs/scripting/renderers.md#procedural-meshes)

- `cameraFeed: string | null`
- `visibility: "both" | "main" | "camera"`
- `bakeOccluder: boolean`
- `castShadows: boolean`

- `getMesh()`, `setMesh(path)` — VFS mesh path (`.json`, `.obj`, `.glb`, `.gltf`)
- `getShader()`, `setShader(path)` — explicit VFS shader path (see `docs/SHADER.md`)
- `getTexture()`, `setTexture(path | null)` — optional texture override. Clear to use the mesh materials.
- `getScene()`, `setScene(name | null)` — select a named glTF scene or restore the default. Also available as the `scene` option on `Scene.spawnMesh`.

### `BuiltInComponents.TextRenderer`

- `getText()`, `setText(text)` — displayed string
- `getFont()`, `setFont(path)` — explicit VFS path to a TTF/OTF font
- `getFontSize()`, `setFontSize(size)` — font size in logical pixels (default: `24`)
- `getColor()`, `setColor(r, g, b, a)` — RGBA colour, each channel `[0.0, 1.0]` (default: white)

### `BuiltInComponents.Camera`

- `new BuiltInComponents.Camera({ fovyDegrees?, znear?, zfar?, msaa?, postShader?, postParams?, target?, reflections?, volumetrics?, mist? })`
- `volumetrics` selects `"off"` (default), `"low"`, `"balanced"` or `"high"`. Set `scattering` on a point or spot light to illuminate the air. Assign `mist` an array of world-space boxes with `min`, `max`, `color` and `density`. See [camera settings](../docs/scripting/lighting.md#volumetric-lighting).
- `reflections: BuiltInComponents.ReflectionSettings | null` — shared planar glass quality and frame limits
- `target: { name: string, size: [number, number], mirror?: [number, number] } | null`

Makes an entity usable as a scene camera. Requires `core:transform` on the same entity. Activate with `Engine.setMainCamera(entity.id)`.

- `getFov()`, `setFov(degrees)` — vertical FOV in degrees (default: `45`)
- `getZNear()`, `setZNear(v)` — near clip plane (default: `0.1`)
- `getZFar()`, `setZFar(v)` — far clip plane (default: `1000`)

### `BuiltInComponents.AmbientLight`

Uniform fill light. Multiple ambient lights are additive. No position needed.

- `getColor()`, `setColor(r, g, b)` — RGB colour, channels in `[0.0, 1.0]` (default: white)
- `getIntensity()`, `setIntensity(v)` — multiplier (default: `0.1`)

### `BuiltInComponents.DirectionalLight`

Infinitely distant light (sun-like). Max 4 active simultaneously.

- `new BuiltInComponents.DirectionalLight({ direction?, color?, intensity?, shadows?, shadowRadius? })`
- `getDirection()`, `setDirection(x, y, z)` — normalised world-space direction (default: `[0, -1, 0]`)
- `getColor()`, `setColor(r, g, b)` — RGB colour (default: white)
- `getIntensity()`, `setIntensity(v)` — multiplier (default: `1.0`)

### `BuiltInComponents.PointLight`

Omnidirectional point light. Position comes from `core:transform`.

- `new BuiltInComponents.PointLight({ color?, intensity?, range?, mode?, shadows? })`

- `getColor()`, `setColor(r, g, b)` — RGB colour (default: white)
- `getIntensity()`, `setIntensity(v)` — multiplier (default: `1.0`)
- `getRange()`, `setRange(v)` — attenuation radius in world units (default: `10`)

### `BuiltInComponents.LightVolume`

- `new BuiltInComponents.LightVolume({ asset?, size?, spacing?, indirect?, gain? })`

### `BuiltInComponents.ScreenPanel`

- `new BuiltInComponents.ScreenPanel({ surfaceScale?, anchor?, offset?, size?, text?, color?, background?, border?, borderWidth?, cornerRadius?, circle?, paths?, fillPaths?, strokeWidth?, padding?, fontSize?, monospace?, align?, order? })` for `core:screen_panel`

### `BuiltInComponents.SpotLight`

- `new BuiltInComponents.SpotLight({ color?, intensity?, range?, mode?, shadows?, innerDegrees?, outerDegrees? })` for `core:spot_light`
- `setColor(r, g, b)`

### `Physics`

Native Rapier 3D; see the [full physics reference](../docs/PHYSICS.md).

- `new Physics.World(options?)` — `core:physics_world`
- `Physics.defaultWorld.resolve()` → `Entity`, `Physics.capabilities`
- `Physics.RigidBody.dynamic(options?)`, `.fixed(options?)`, `.kinematicPosition(options?)`, `.kinematicVelocity(options?)` — `core:rigid_body`
- `new Physics.Collider(options)` — `core:collider`
- `Physics.Joint.fixed(options)`, `.revolute(options)`, `.prismatic(options)`, `.spherical(options)`, `.generic(options)` — `core:joint`
- `Physics.Shape.sphere(radius)`, `.box(options)`, `.capsule(options)`, `.cylinder(options)`, `.cone(options)`, `.plane(normal?)`, `.convexHull(points)`, `.triMesh(vertices, indices, flags?)`, `.compound(parts)`
- `Physics.body(entityOrId)` → `BodyHandle`
- `body.applyImpulse(vector, options?)`, `.applyTorqueImpulse(vector, wake?)`, `.addForce(vector, options?)`, `.addTorque(vector, wake?)`
- `body.resetForces(wake?)`, `.resetTorques(wake?)`, `.setLinearVelocity(vector, options?)`, `.setAngularVelocity(vector, wake?)`
- `body.teleport(position, options?)`, `.setKinematicTarget(position, rotation?)`, `.sleep()`, `.wake()`
- `body.state()` → `Physics.BodyState`
- `Physics.world(entityOrId?)` → `WorldHandle`; `world.castRay(origin, direction, options)` → `Physics.RayHit | null`
- `world.nonFixedBodies()` → `readonly Entity[]`
- `world.intersectShape(position, shape, options?)` → `Physics.ShapeHit | null`
- `world.castShape(position, shape, translation, options?)` → `Physics.CastHit | null`
- `world.moveCharacter(position, shape, translation, dt, options?)` → `Physics.CharacterMovement`
- `Physics.onEvent(handler)`; `Physics.QueryFilterFlag`, `Physics.CollisionType`, `Physics.TriMeshFlag`
- Read-only ECS views: `core:rigid_body_state` / `Physics.BodyState`, `core:physics_status` / `Physics.Status`
- Typed expert settings: `Physics.IntegrationOptions`, `BodyRapierOptions`, `ColliderRapierOptions`, `JointRapierOptions`

### `Audio`

- `handle.state()` → `Promise<AudioState>`
- `handle.info` → `Readonly<AudioMetadata>`
- `handle.on("close", fn)` and `Physics.onEvent(fn)` return unsubscribe functions.

Play audio files loaded from the VFS. Supported formats: WAV, OGG/Vorbis, MP3.

- `Audio.play({ path, seekMs?, speed?, volume? })` — fire-and-forget; engine frees the handle automatically when playback ends
- `Audio.sequence({ clips, events, durationMs, wet?, play?, speed?, volume?, loop?, closeStrategy? })` → `Promise<AudioHandle>` on native clients
- `Audio.load({ path, play?, closeStrategy?, volume?, speed?, loop? })` → `Promise<AudioHandle>` — load and optionally start playback; returns a controllable handle

`AudioHandle` methods:
- `handle.isStopped()` — `boolean` (sync): `true` after `stop()` or engine-initiated close
- `handle.play(opts?)` → `Promise<number>` — resume playback; returns position in ms; `opts` can override `volume` and `speed`
- `handle.pause()` → `Promise<number>` — pause; returns position in ms
- `handle.stop()` — void (sync): stop and free the handle; fires `close` handlers immediately
- `handle.position()` → `Promise<number>` — current position in ms
- `handle.isPlaying()` → `Promise<boolean>`
- `handle.volume()` → `Promise<number>`
- `handle.speed()` → `Promise<number>`
- `handle.isLooping()` → `Promise<boolean>`
- `handle.metadata()` → `Promise<AudioMetadata>` — `{ durationMs, sampleRate, channels }`; cached after first call
- `handle.seekTo(ms)` → `Promise<number>` — seek to absolute position; returns previous position
- `handle.seek(offsetMs)` → `Promise<number>` — seek forward/backward; returns new position; clamped to `[0, duration-1]`, pauses if past end
- `handle.loop(enabled)` — void (sync): enable or disable looping; resets position to 0 when changed
- `handle.on("close", fn)` — fired on both manual `stop()` and engine-initiated close

`CloseStrategy`: `"Auto"` (default) — engine frees handle when playback ends; `"Manual"` — mod must call `stop()`.

### `Mods`

Public mod SDKs use `import { helper } from "@mods/<id>"` for a direct dependency.
`Mods.find(id)?.script?.sdk` gives its published TypeScript path or null.
See [Mod SDKs](../docs/MODDING.md#publish-a-mod-sdk).

- `Mods.all()` → `ModManifest[]`
- `Mods.find(id)` → `ModManifest | null`

### `Message`

- `Message.notify(id, message)`
- `Message.request(id, message, { timeoutMs?, parse? }?)` → promise of JSON or the parsed type
- `Message.onRequest(handler)` / `Message.onNotification(handler)` → unsubscribe function
- Return `undefined` to ignore a request. Null is a valid reply.

### `Console`

Unique commands use plain names. Collisions qualify all participants as `mod_id:name` (built-ins use `core:name`). Duplicate commands within one namespace, including a core mod clashing with a built-in, stop loading.

- `Console.command(spec)` — build a nested command with inferred arguments
- `Console.register(spec)` — register developer console commands with typed args and subcommands. Argument types: `string`, `int`, `float`, `bool`, `modId`, `entityId`. The engine completes and validates loaded mod IDs and living entity IDs; handlers receive ID strings. `bool` suggests `false`/`true` by default. Open the console with F2; Up/Down previews suggestions and Tab accepts.

### `Network`

- `Type` (also `Network.Type`) — `I32`, `F64`, signed 32-bit ZigZag `VarInt`, `Bool`, `String`, `Array(type, options?)`, `Optional(type)`
- `Type.I32/F64/VarInt.with({ min?, max? })` — immutable numeric constraints
- `Type.String.with({ maxLength })` — UTF-8 byte limit; array `maxLength` counts elements
- `Struct(fields)` / `Network.Packet(fields)` / `Network.Specification(id, states)` — immutable definitions
- `Infer<typeof descriptor>` — inferred payload/client-data type
- `Network.registerClient(spec)` / `Network.registerServer(spec, { clientData, initialClientData })` — await native validation/registration
- `Network.registerHost(spec, { clientData, initialClientData })` — desktop client listen server with the server API. The core manifest must name the owning mod under `[permissions] listen_servers`. Only `listen()` opens a socket.
- `registration.packets` / `id` / `specificationId` / `fingerprint` — engine-assigned metadata
- `registration.encodePacket(name, payload)` / `decodePacket(bytes)` — native offline codecs; packet ID and payload, no stream length prefix
- `registration.on(name, handler)` — typed receive subscription; returns unsubscribe
- `registration.send(...)` / `server.broadcast(...)` — validated bounded-queue sends; optional `{transport: "stream" | "datagram"}`
- `server.onConnect(handler)` / `onDisconnect(handler)` / `clients` / `getClient(id)` — typed connection lifecycle and owned clients
- `server.validateClientData(data)` — offline native validation/copy
- `client.data` / `client.flushData()` — typed per-peer mutation proxy and native update acknowledgement
- `client.connect({address, trust?: "strict" | "tofu"})` / `disconnect()` / `connected` / `connection` — QUIC lifecycle; strict by default
- `client.onConnect(handler)` / `onDisconnect(handler)` — lifecycle subscriptions
- `server.listen({address, maxClients?})` / `stop()` / `listening` / `listener` — native QUIC listener
- `Network.steamStatus()` / `Network.dismissSteamInvite(lobbyId)` — read availability and pending join requests
- `host.listenSteam({ visibility?, maxClients?, virtualPort? })` / `host.inviteSteam()` / `host.onStopped(handler)` — private and friends-only [Steam lobbies](../docs/scripting/network.md#steam-lobbies-and-p2p)
- `client.connectSteam({lobbyId})` / `client.connection?.steamId` — desktop Steam P2P with string IDs
- `Network.SteamStatus` / `SteamListenOptions` / `SteamListenerInfo` / `SteamConnectOptions`
- `server.disconnect(client, reason?)` — disconnect an owned peer
- `Network.PacketContext` — receive transport metadata (client second argument, server third)
- `Network.ConnectOptions` / `ListenOptions` / `SendOptions` / `TrustPolicy` — public option types
- `registration.close()` — disconnect peers and release native registration

## Development

```sh
# Regenerate type declarations after editing index.ts
bun run build:types
```

Browse the [full scripting API by subsystem](../docs/SCRIPTING.md).

For cached 4× MSAA use `Graphics.createRenderPass({ color, samples: 4, draws })`.
Desktop `Input.pointer` exposes `secondary`, `middle` and `pixelHeight`.
Use `Graphics.exportPng(target, path)`, `Graphics.capturePng(path)` and `Graphics.pngStatus()` for native PNG exports.

The private Wasm boundary exposes checked engine operations. Mods receive no OS handles or process objects.


Init payloads include `mode`. Simulation ticks run independently of rendering. Window/audio operations and presentation settings reject server use. Mod manifests expose supported `sides` and optional shared/client/server script entries; only mods active on the current side appear in `Mods.all()` and `Mods.find(id)`.


Tick failures and budget traps stop the affected VM. Healthy mods and engine shutdown continue.

## Entity lifecycle and startup scenes

- `Entity.clone(options?: CloneOptions): Entity`
- `Entity.setInterpolation(enabled: boolean): this` controls presentation interpolation of the local transform. Defaults to true.
- `Entity.setEnabled(enabled: boolean): this`
- `Entity.getEnabled(): boolean`
- `Scene.initialScene(): LoadedScene | null`
- `LoadedScene.path: string`
- `Physics.Joint.fixed({ connectedBody, ...options }): Physics.Joint`
- `Physics.Joint.revolute({ connectedBody, ...options }): Physics.Joint`
- `Physics.Joint.prismatic({ connectedBody, ...options }): Physics.Joint`
- `Physics.Joint.spherical({ connectedBody, ...options }): Physics.Joint`
- `Physics.Joint.generic({ connectedBody, ...options }): Physics.Joint`

- `Entity.getComponent("core:world_transform"): readonly transform data | null` — read-only inherited transform

## Animation, window input and panel typography

- `new Skeleton(joints)`, `rig.pose(source?)`, `rig.evaluate(pose, world?)`, `rig.socket(pose, name, world?)`
- `rig.aim(pose, name, localAxis, target, weight?, maxDegrees?)`, `rig.twoBone(pose, end, goal)`
- `PoseMath.euler(x, y, z)`, `PoseMath.slerp(a, b, weight)`, `PoseMath.compose(parent, local)`
- `new AnimationController(rig, clips)`, `controller.play(name, options?)`, `controller.update(seconds)` → writable pose
- `controller.status(layer?)`, `controller.seek(seconds, layer?)`, `controller.stop(layer?, fade?)`, `controller.reset()`, `controller.markers`
- `Window.setInputMode(mode)`, `Input.pointer`, `Input.focused`, `Input.consoleOpen`, `Window.close()`
- `Scene.addScreenPanel({ font, letterSpacing, backgroundEnd })`

See [animation](../docs/scripting/animation.md), [pointer input](../docs/scripting/window.md#window-pointer-and-text) and [panel fonts](../docs/scripting/panels.md#fonts-and-gradients).
