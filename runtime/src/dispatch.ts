import { scriptFields } from "./host-fields.ts";
import { _textCallbacks } from "./components/window.ts";
import { _performance, _runtimePerformance, type HostTimings } from "./profiler.ts";
import { _now, _beginTurn } from "./transport.ts";
import { _syncSceneComponents, _tickComponents, _shutdownComponents } from "./component.ts";
import {
  handleResponse as handleNetworkResponse,
  handleEvent as handleNetworkEvent,
  type HostNetworkEvent as NetworkEvent,
} from "./network/registration.ts";
import "./components/physics.ts";
import { hydrateReferences } from "./components/ecs.ts";
import type { JsonValue, EventName, EventPayloads } from "./types.ts";
import {
  _startupScene,
  _handlers,
  _ticks as tickStates,
  _fileCallbacks,
  _msgCallbacks,
  _EVENT_SUBSCRIBE,
  _send,
} from "./shared.ts";
import { _handleCommandInvoke, _handleArgSuggestRequest } from "./components/console.ts";
import {
  _audioLoadCallbacks,
  _audioStateCallbacks,
  _audioHandles,
  LoadedAudio,
  type AudioMetadata,
} from "./components/audio.ts";

import { _installDispatcher } from "./transport.ts";
import { Input, _updateInput, _updateViewport, type KeyCode } from "./input.ts";
import { _updateTime } from "./time.ts";
import { _advanceOrchestra, _stopOrchestra } from "./orchestra.ts";

// Internal delivery types — match Rust serde tags exactly, not part of the public API.
type _EngineMsg =
  | { type: "Performance"; sample: HostTimings }
  | { type: "PhysicsEvent"; event: unknown }
  | ({ type: "NetworkEvent" } & NetworkEvent)
  | { type: "NetworkResponse"; request_id: string; result: unknown; error: string | null }
  | { type: "CommandInvoke"; request_id: string; command_path: string[]; args: JsonValue[] }
  | {
      type: "ArgSuggestRequest";
      request_id: string;
      command_path: string[];
      arg_index: number;
      current: string;
    }
  | {
      type: "Init";
      viewport?: import("./input.ts").ViewportInput;
      initial_scene?: {
        path?: string;
        entity_ids: string[];
        script_ids: Record<string, string>;
        load_time: number;
      } | null;
      mod_id: string;
      engine_version: string;
      game_version?: string;
      build_number?: number;
      mode: import("./types.ts").RuntimeMode;
    }
  | {
      type: "Tick";
      tick_number: number;
      delta_seconds: number;
      keys_pressed: KeyCode[];
      mouse_delta: [number, number];
      mouse_captured: boolean;
      focused?: boolean;
      console_open?: boolean;
      pointer?: import("./input.ts").PointerInput;
      touches?: readonly import("./input.ts").TouchPoint[];
      viewport?: import("./input.ts").ViewportInput;
      mouse_buttons?: import("./input.ts").MouseButtonCode[];
      mouse_buttons_released?: import("./input.ts").MouseButtonCode[];
      controllers?: import("./controllers.ts").ControllerFrame;
      mouse_buttons_pressed?: import("./input.ts").MouseButtonCode[];
    }
  | { type: "TextResponse"; request_id: string; text: string | null; error: string | null }
  | { type: "FileResponse"; request_id: string; data_base64: string | null; error: string | null }
  | {
      type: "ModMessageReceived";
      source_mod_id: string;
      request_id: string | null;
      payload: JsonValue;
    }
  | {
      type: "ModMessageReplyDelivered";
      error?: string | null;
      request_id: string;
      payload: JsonValue;
    }
  | {
      type: "AudioLoaded";
      request_id: string;
      audio_id: string;
      duration_ms: number | null;
      sample_rate: number;
      channels: number;
      error: string | null;
    }
  | {
      type: "AudioState";
      request_id: string;
      audio_id: string;
      position_ms: number;
      volume: number;
      speed: number;
      is_playing: boolean;
      is_looping: boolean;
      error: string | null;
    }
  | { type: "AudioClose"; audio_id: string }
  | { type: "Suspending" | "Resumed" }
  | { type: "Shutdown"; exit_code: number };

function broadcast(event: EventName, payload: unknown): void {
  const handlers = _handlers.get(event);
  if (!handlers) return;
  for (const handler of [...handlers]) {
    if (!handlers.has(handler)) continue;
    const result = handler(payload);
    if (result && typeof result.then === "function")
      void Promise.resolve(result).catch((error) => {
        _send({
          type: "Log",
          level: "error",
          message: event + " handler failed: " + String(error),
        });
      });
  }
}
let initialized = false;
let failed = false;

export function _dispatch(msg: _EngineMsg): void {
  _beginTurn();
  if (msg.type === "Performance") {
    _performance(msg.sample);
    return;
  }
  if (msg.type === "PhysicsEvent") {
    broadcast("physics", { event: hydrateReferences(msg.event) });
    return;
  }
  if (msg.type === "NetworkResponse") {
    handleNetworkResponse(msg);
    return;
  }
  if (msg.type === "NetworkEvent") {
    handleNetworkEvent(msg);
    return;
  }
  if (msg.type === "CommandInvoke") {
    _handleCommandInvoke(msg);
    return;
  }

  if (msg.type === "ArgSuggestRequest") {
    _handleArgSuggestRequest(msg);
    return;
  }

  if (msg.type === "Tick") {
    (globalThis as any).__advanceTimers?.(msg.delta_seconds * 1000);
    const scriptStart = _now();
    _updateTime(msg.tick_number, msg.delta_seconds);
    _updateInput(
      msg.keys_pressed,
      msg.mouse_delta,
      msg.mouse_captured,
      msg.mouse_buttons,
      msg.mouse_buttons_pressed,
      msg.controllers,
      msg.mouse_buttons_released,
      msg.pointer,
      msg.focused,
      msg.console_open,
      msg.touches,
      msg.viewport,
    );
    const fail = (error: unknown): void => {
      _send({ type: "Log", level: "error", message: "Tick handler failed: " + String(error) });
      failed = true;
    };
    if (initialized && !failed) {
      _syncSceneComponents();
      _advanceOrchestra(msg.delta_seconds);
      _tickComponents(msg.delta_seconds);
      const ticks = _handlers.get("tick");
      for (const handler of ticks ? [...ticks] : []) {
        if (!ticks?.has(handler)) continue;
        const state = tickStates.get(handler) ?? {
          busy: false,
          delta: 0,
          mouse: [0, 0] as [number, number],
        };
        tickStates.set(handler, state);
        state.delta += msg.delta_seconds;
        if (msg.mouse_captured) {
          state.mouse[0] += msg.mouse_delta[0];
          state.mouse[1] += msg.mouse_delta[1];
        } else {
          state.mouse = [0, 0];
        }
        if (state.busy) continue;
        const payload: EventPayloads["tick"] = {
          tickNumber: msg.tick_number,
          keysPressed: Input.keysPressed,
          deltaSeconds: state.delta,
          mouseDelta: [...state.mouse],
          mouseCaptured: msg.mouse_captured,
          mouseButtons: Input.mouseButtons,
          mouseButtonsPressed: Input.mouseButtonsPressed,
          mouseButtonsReleased: Input.mouseButtonsReleased,
        };
        state.delta = 0;
        state.mouse = [0, 0];
        try {
          const result = handler(payload);
          if (result && typeof result.then === "function") {
            state.busy = true;
            void Promise.resolve(result).then(
              () => {
                state.busy = false;
              },
              (error) => {
                state.busy = false;
                fail(error);
              },
            );
          }
        } catch (error) {
          fail(error);
          break;
        }
      }
    }
    // Hooks run synchronously; only genuinely asynchronous work spans turns.
    _runtimePerformance({
      tickNumber: msg.tick_number,
      snapshotMs: 0,
      scriptMs: _now() - scriptStart,
    });
    if (failed) throw new Error("Mod tick failed");
    return;
  }

  if (msg.type === "TextResponse") {
    const cb = _textCallbacks.get(msg.request_id);
    if (cb) {
      _textCallbacks.delete(msg.request_id);
      msg.error ? cb.reject(new Error(msg.error)) : cb.resolve(msg.text);
    }
    return;
  }

  if (msg.type === "FileResponse") {
    const cb = _fileCallbacks.get(msg.request_id);
    if (cb) {
      _fileCallbacks.delete(msg.request_id);
      msg.error ? cb.reject(new Error(msg.error)) : cb.resolve(msg.data_base64);
    }
    return;
  }

  if (msg.type === "ModMessageReplyDelivered") {
    const cb = _msgCallbacks.get(msg.request_id);
    if (cb) {
      _msgCallbacks.delete(msg.request_id);
      msg.error ? cb.reject(new Error(msg.error)) : cb.resolve(msg.payload);
    }
    return;
  }

  if (msg.type === "ModMessageReceived") {
    const handlers = _handlers.get("modMessage");
    if (handlers) {
      const payload: EventPayloads["modMessage"] = {
        sourceModId: msg.source_mod_id,
        message: msg.payload,
        ...(msg.request_id !== null && { requestId: msg.request_id }),
      };
      broadcast("modMessage", payload);
    }
    return;
  }

  if (msg.type === "AudioLoaded") {
    const cb = _audioLoadCallbacks.get(msg.request_id);
    if (cb) {
      _audioLoadCallbacks.delete(msg.request_id);
      if (msg.error) {
        cb.reject(new Error(msg.error));
      } else {
        const meta: AudioMetadata = {
          durationMs: msg.duration_ms,
          sampleRate: msg.sample_rate,
          channels: msg.channels,
        };
        cb.resolve(new LoadedAudio(msg.audio_id, meta));
      }
    } else if (msg.error) {
      _send({ type: "Log", level: "warn", message: "Audio.play: " + msg.error });
    }
    return;
  }

  if (msg.type === "AudioState") {
    const cb = _audioStateCallbacks.get(msg.request_id);
    if (cb) {
      _audioStateCallbacks.delete(msg.request_id);
      if (msg.error) {
        cb.reject(new Error(msg.error));
      } else {
        cb.resolve({
          positionMs: msg.position_ms,
          volume: msg.volume,
          speed: msg.speed,
          isPlaying: msg.is_playing,
          isLooping: msg.is_looping,
        });
      }
    }
    return;
  }

  if (msg.type === "AudioClose") {
    const handle = _audioHandles.get(msg.audio_id);
    if (handle) handle._handleClose();
    return;
  }

  if (msg.type === "Init") {
    _updateViewport(msg.viewport);
    _startupScene.data = msg.initial_scene ? scriptFields(msg.initial_scene) : null;
    initialized = true;
  }
  if (msg.type === "Suspending" || msg.type === "Resumed") {
    _updateInput([], [0, 0], false);
    for (const state of tickStates.values()) {
      state.delta = 0;
      state.mouse = [0, 0];
    }
  }
  if (msg.type === "Shutdown") {
    _shutdownComponents();
    _stopOrchestra();
  }
  // Init / Shutdown / any future broadcast-style messages.
  for (const [event, msgType] of Object.entries(_EVENT_SUBSCRIBE) as [EventName, string][]) {
    if (msg.type !== msgType) continue;
    if (msg.type === "Init")
      broadcast(event, {
        modId: msg.mod_id,
        engineVersion: msg.engine_version,
        gameVersion: msg.game_version,
        buildNumber: msg.build_number,
        mode: msg.mode,
      });
    else if (msg.type === "Shutdown") broadcast(event, { exitCode: msg.exit_code });
    else broadcast(event, {});
  }
}

_installDispatcher(_dispatch);
