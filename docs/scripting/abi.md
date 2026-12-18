# Internal scripting ABI reference

The private `orchestra` operation uses `available`, `submit`, `poll` and `cancel` on the calling mod's host. See [Orchestra requests](../IPC.md#orchestra-requests).

The [internal ABI](../IPC.md) documents source loading, scoped native capabilities,
ordering and limits. The generated catalogue follows Rust's `ScriptMessage` and
`EngineMessage` DTOs. These are internal in-process operations, not stdin/stdout
messages. Mods should use the public SDK. `command` executes an operation and
returns immediate replies; asynchronous network/mod events use later deliveries.

## Engine → Script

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

## Script → Engine

| Message | Key fields |
|---|---|
| `graphics` (synchronous) | `action` is `available`, `create` with a typed `descriptor`, `draws` with `id, draws`, `enable` with `id, enabled`, `invalidate` or `destroy` with `id`. The engine supplies the calling mod. |
| `graphics_write` (typed) | JSON metadata with `id` and optional byte `offset` or pixel `region`, followed by the raw byte view. |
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
