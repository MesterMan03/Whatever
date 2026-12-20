# SDK migration guides

Start with the version you are upgrading to. If you skipped releases, check the intervening versions for changes that affect your scripts.

## Upgrading to 0.17.1

Refresh your SDK binding and regenerate macOS Xcode exports with a matching 0.17.1 player kit. For scaled rendering use [Window.setPresentation](window.md#windowsetpresentationoptions-presentationoptions) with `upscaler: "auto"` to prefer MetalFX on Apple devices. Use `"bilinear"` for the portable filter.

All macOS sub-platforms generate Xcode projects. Replace `--sub-platform xcode` with `--sub-platform app-store` in build scripts. Studio recognizes the previous selection and output folder.

iOS and Mac App Store share `[platform.apple]` for the bundle ID, encryption declaration and [Game Center mappings](game-services.md). Existing `[platform.ios]` sections are accepted on load. Use a single section in new projects.

## Upgrading to 0.17.0

Refresh the SDK binding with Studio or `wmod project bind-sdk .` and rebuild exports with matching libraries and the new script guest. [Graphics](graphics.md) adds retained rendering and compute on clients. Existing material, UI and camera scripts keep their APIs.

## Upgrading to 0.16.1

Refresh project bindings and rebuild WebGPU exports with the matching player. [Touch input, display and platform](input.md#touch-input-display-and-platform) are available through the existing API package. Games choose their own control layout.

## Upgrading to 0.16.0

Refresh the SDK binding with Studio or `wmod project bind-sdk .` and rebuild exports with matching player libraries. Existing scripts keep their tick and scene access behavior. [Orchestra](orchestra.md) adds optional native computation workers. Keep a local implementation for web exports.

## Upgrading to 0.14.0

Open the project in Studio or run `wmod project bind-sdk .` to refresh TypeScript bindings. Rebuild exports with the 0.14.0 player. For [web exports](../WEB.md), disable pack password protection and keep private data out of client scripts and assets.

The first enabled camera without a texture target supplies the initial view. Keep one such camera when adding [live camera textures](cameras.md#live-camera-textures). Volumetric lighting stays off until you enable it. Games that lower the render scale now use automatic upscaler selection by default.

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
