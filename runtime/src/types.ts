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
  loadOrder: { after: string[]; before: string[] };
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
  init: {
    modId: string;
    engineVersion: string;
    /** Project build version. Absent for loose mods launched without a game project. */
    gameVersion?: string;
    /** Platform build number, absent in loose mod runs. */
    buildNumber?: number;
    mode: RuntimeMode;
  };
  /** Fired when the game is shutting down. The process exits after all handlers return. */
  exit: { exitCode: number };
  /**
   * Fired on game ticks. A still-running async handler is not called again.
   * Native calls apply immediately. Elapsed time accumulates across skipped ticks.
   * Subscribe by calling `Engine.on("tick", handler)`.
   */
  tick: {
    tickNumber: number;
    /** Elapsed time since this handler last ran; Time.deltaSeconds is one current tick. */
    deltaSeconds: number;
    /** Immutable held-key snapshot, also available globally as Input.keysPressed. */
    keysPressed: import("./input.ts").PressedKeys;
    /** Relative mouse motion since the last delivered tick; zero while uncaptured. */
    mouseDelta: [number, number];
    /** False while the console or editor owns the pointer. */
    mouseCaptured: boolean;
    mouseButtons: readonly import("./input.ts").MouseButtonCode[];
    mouseButtonsPressed: readonly import("./input.ts").MouseButtonCode[];
    mouseButtonsReleased: readonly import("./input.ts").MouseButtonCode[];
  };
  /**
   * Fired for incoming notifications and requests from other mods.
   * Use Message.onRequest to reply. This raw event only observes deliveries.
   * Replies go directly to the requesting promise.
   */
  modMessage: { sourceModId: string; message: JsonValue; requestId?: string };
};

export type EventName = keyof EventPayloads;

/** One row returned by `Scene.query`. */
export type QueryResult<E, Fields = Record<string, unknown>> = { entity: E; components: Fields };
