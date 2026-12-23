import { _native } from "../transport.ts";

/** Spatial voice for the mod that owns the current desktop Steam lobby. */
export namespace Voice {
  export interface Seat {
    /** Unique within the scene, 1..255. Use the same numbers on all machines. */
    seat: number;
    /** On the host, associate an admitted remote seat with Network.Client.id. */
    peer?: string;
    position: readonly [number, number, number];
    /** Local playback multiplier, 0..2. Zero mutes the speaker. */
    volume: number;
    muffled: boolean;
  }
  export interface Scene {
    local: number;
    seats: readonly Seat[];
    right: readonly [number, number, number];
    volume: number;
    near: number;
    range: number;
    maxRange: number;
    transmit: boolean;
    /** Local microphone test, always takes precedence over transmit. */
    monitor: boolean;
  }
  export interface Status {
    available: boolean;
    granted: boolean | null;
    pending: boolean;
    failed: boolean;
    transmitting: boolean;
    monitoring: boolean;
    levels: Partial<Record<number, number>>;
  }
  /** Ask during a pointer or controller press. Approval lasts for this lobby. */
  export function requestMicrophone(): void {
    _native("steam_voice", { action: "request" });
  }
  /** Submit the complete listener and speaker snapshot every tick. */
  export function update(scene: Scene): Status {
    return _native("steam_voice", { action: "update", scene });
  }
}
