import { _native } from "../transport.ts";

/** Mono signed 16-bit little-endian PCM at the device's sample rate. */
export interface MicrophoneChunk {
  sampleRate: number;
  pcm16Base64: string;
}

/** Desktop input scoped to the calling mod. Declare [permissions] microphone = true. */
export const Microphone = {
  /** True only after launch consent for this mod and checksum. */
  get granted(): boolean {
    return _native("microphone", { action: "granted" });
  },
  /** Available input names, after approval. */
  devices(): string[] {
    return _native("microphone", { action: "devices" });
  },
  /** Open a named input or the system default while the player has focus. */
  start(device?: string): void {
    _native("microphone", { action: "start", device });
  },
  /** Drain buffered samples. Read at least once per second while recording. */
  read(): MicrophoneChunk {
    return _native("microphone", { action: "read" });
  },
  /** Release the input and drain the final samples. */
  stop(): MicrophoneChunk {
    return _native("microphone", { action: "stop" });
  },
};
