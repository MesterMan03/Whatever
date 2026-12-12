/** The runtime side selected before mods are evaluated. */
export type RuntimeMode = "client" | "server";

/** Base interface for all components. */
export interface NativeComponentData {
  id: string;
}

/** Arbitrary JSON-serializable value used for inter-mod messages and components. */
export type JsonValue =
  | string
  | number
  | boolean
  | null
  | JsonValue[]
  | { [key: string]: JsonValue };

/** Metadata about a loaded mod, mirroring mod.toml. */
export type ModManifest = {
  id: string;
  sides: RuntimeMode[];
  name: string;
  version: string;
  description: string;
  authors: string[];
  license: string;
  dependencies: Record<string, string>;
  load_order: { after: string[]; before: string[] };
  script?: {
    entry: string | null;
    client: string | null;
    server: string | null;
    /** Public module available to direct dependencies as `@mods/<id>`. */
    sdk: string | null;
    runtime: string;
  };
};

/** Payload types for each public event name. */
export type EventPayloads = {
  suspending: {};
  resumed: {};
  /** Collision and force events, delivered after the native physics phase. */
  physics: { event: import("./physics-options.ts").PhysicsEventData };
  /** Fired once after the runtime is ready; client mode also waits for its window. */
  init: { mod_id: string; engine_version: string; mode: RuntimeMode };
  /** Fired when the game is shutting down. The process exits after all handlers return. */
  exit: { exit_code: number };
  /**
   * Fired on game ticks. A still-running async handler is not called again.
   * Commands flush once per tick, independently of async handler completion.
   * Subscribe by calling `Engine.on("tick", handler)`.
   */
  tick: {
    tick_number: number;
    /** Elapsed time since this handler last ran; Time.deltaSeconds is one current tick. */
    delta_seconds: number;
    /** Immutable held-key snapshot, also available globally as Input.keysPressed. */
    keys_pressed: import("./input.ts").PressedKeys;
    /** Relative mouse motion since the last delivered tick; zero while uncaptured. */
    mouse_delta: [number, number];
    /** False while the console or editor owns the pointer. */
    mouse_captured: boolean;
  };
  /**
   * Fired when another mod sends this mod a message via `Message.send`.
   * If `request_id` is present the sender is awaiting a reply — call `Message.reply(request_id, data)`.
   * Not fired for replies that arrive via the `Message.send(id, msg, timeout)` overload.
   */
  mod_message: { source_mod_id: string; message: JsonValue; request_id?: string };
};

export type EventName = keyof EventPayloads;

/** One row returned by `Scene.query`. */
export type QueryResult<E> = { entity: E; components: Record<string, JsonValue> };
