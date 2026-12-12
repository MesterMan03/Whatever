import type { EventName, JsonValue } from "./types.ts";

import { _command } from "./transport.ts";

// --- Shared engine callback state ---

export const _ticks = new Map<
  (payload: any) => void | Promise<void>,
  { busy: boolean; delta: number; mouse: [number, number] }
>();
export const _handlers = new Map<EventName, Set<(payload: any) => void | Promise<void>>>();
export const _fileCallbacks = new Map<
  string,
  { resolve: (v: string | null) => void; reject: (e: Error) => void }
>();
export const _msgCallbacks = new Map<
  string,
  { resolve: (v: JsonValue) => void; reject: (e: Error) => void }
>();
const _counter = { n: 0 };
export const _startupScene: { data: LoadedSceneData | null } = { data: null };
export interface LoadedSceneData {
  path?: string;
  entityIds: string[];
  scriptIds: Record<string, string>;
  loadTime: number;
}
/** Returns the next unique request ID string. */
export function nextReqId(): string {
  return String(++_counter.n);
}

/** Execute in call order against the authoritative simulation world. */
export function _send(msg: any): void {
  _command(msg);
}

/** Maps public event names to the native delivery type that triggers them.
 *  `modMessage` is absent — it is dispatched specially and needs no Subscribe. */
export const _EVENT_SUBSCRIBE: Partial<Record<EventName, string>> = {
  init: "Init",
  suspending: "Suspending",
  resumed: "Resumed",
  exit: "Shutdown",
  tick: "Tick",
  physics: "PhysicsEvent",
};
