import { _requireClient } from "../environment.ts";
import { _send as _sendIpc, nextReqId } from "../shared.ts";
const _send = (message: unknown): void => {
  _requireClient("Audio");
  _sendIpc(message);
};

export type AudioMetadata = {
  durationMs: number | null;
  sampleRate: number;
  channels: number;
};

export type CloseStrategy = "Auto" | "Manual";

type Cb<T> = { resolve: (v: T) => void; reject: (e: Error) => void };

/** Maps request_id → pending AudioLoad promise resolver. */
export const _audioLoadCallbacks = new Map<string, Cb<AudioHandle>>();
/** Maps request_id → pending AudioState promise resolver. */
export const _audioStateCallbacks = new Map<string, Cb<_AudioStatePayload>>();
/** Maps audio_id → live AudioHandle. */
export const _audioHandles = new Map<string, LoadedAudio>();

export type _AudioStatePayload = {
  positionMs: number;
  volume: number;
  speed: number;
  isPlaying: boolean;
  isLooping: boolean;
};

export type AudioState = Readonly<_AudioStatePayload>;
/** A handle returned by Audio.load. Positions and offsets are milliseconds. */
export interface AudioHandle {
  readonly audioId: string;
  readonly info: Readonly<AudioMetadata>;
  state(): Promise<AudioState>;
  on(event: "close", fn: () => void): () => void;
  isStopped(): boolean;
  stop(): void;
  loop(enabled: boolean): void;
  play(opts?: { volume?: number; speed?: number }): Promise<number>;
  pause(): Promise<number>;
  /** Returns the previous position in milliseconds. */
  seekTo(ms: number): Promise<number>;
  /** Returns the new position in milliseconds. */
  seek(offsetMs: number): Promise<number>;
  /** @deprecated Use info. */
  metadata(): Promise<AudioMetadata>;
  /** @deprecated Use state(). */
  position(): Promise<number>;
  /** @deprecated Use state(). */
  isPlaying(): Promise<boolean>;
  /** @deprecated Use state(). */
  volume(): Promise<number>;
  /** @deprecated Use state(). */
  speed(): Promise<number>;
  /** @deprecated Use state(). */
  isLooping(): Promise<boolean>;
}
export class LoadedAudio implements AudioHandle {
  readonly audioId: string;
  private _isStopped = false;
  readonly info: Readonly<AudioMetadata>;
  private _closeHandlers: Set<() => void> = new Set();

  constructor(audio_id: string, metadata: AudioMetadata) {
    this.audioId = audio_id;
    this.info = Object.freeze(metadata);
    _audioHandles.set(audio_id, this);
  }

  isStopped(): boolean {
    return this._isStopped;
  }

  on(event: "close", fn: () => void): () => void {
    if (!this._isStopped) this._closeHandlers.add(fn);
    return () => {
      this._closeHandlers.delete(fn);
    };
  }

  _handleClose(): void {
    if (this._isStopped) return;
    this._isStopped = true;
    _audioHandles.delete(this.audioId);
    const handlers = [...this._closeHandlers];
    this._closeHandlers.clear();
    for (const fn of handlers) fn();
  }

  stop(): void {
    if (this._isStopped) return;
    _send({ type: "AudioStop", audio_id: this.audioId });
    this._handleClose();
  }

  loop(enabled: boolean): void {
    if (this._isStopped) throw new Error("AudioHandle is stopped");
    _send({ type: "AudioSetLoop", audio_id: this.audioId, loop_: enabled });
  }

  async play(opts?: { volume?: number; speed?: number }): Promise<number> {
    if (this._isStopped) throw new Error("AudioHandle is stopped");
    _requireClient("Audio");
    return new Promise((resolve, reject) => {
      const request_id = nextReqId();
      _audioStateCallbacks.set(request_id, {
        resolve: (s) => resolve(s.positionMs),
        reject,
      });
      _send({
        type: "AudioPlay",
        request_id,
        audio_id: this.audioId,
        volume: opts?.volume,
        speed: opts?.speed,
      });
    });
  }

  async pause(): Promise<number> {
    if (this._isStopped) throw new Error("AudioHandle is stopped");
    _requireClient("Audio");
    return new Promise((resolve, reject) => {
      const request_id = nextReqId();
      _audioStateCallbacks.set(request_id, {
        resolve: (s) => resolve(s.positionMs),
        reject,
      });
      _send({ type: "AudioPause", request_id, audio_id: this.audioId });
    });
  }

  async position(): Promise<number> {
    return (await this._query()).positionMs;
  }

  async isPlaying(): Promise<boolean> {
    return (await this._query()).isPlaying;
  }

  async volume(): Promise<number> {
    return (await this._query()).volume;
  }

  async speed(): Promise<number> {
    return (await this._query()).speed;
  }

  async isLooping(): Promise<boolean> {
    return (await this._query()).isLooping;
  }

  async metadata(): Promise<AudioMetadata> {
    return this.info;
  }
  async state(): Promise<AudioState> {
    return Object.freeze(await this._query());
  }

  /** Seek to an absolute position in ms. Returns the previous position. */
  async seekTo(ms: number): Promise<number> {
    if (this._isStopped) throw new Error("AudioHandle is stopped");
    _requireClient("Audio");
    return new Promise((resolve, reject) => {
      const request_id = nextReqId();
      _audioStateCallbacks.set(request_id, {
        resolve: (s) => resolve(s.positionMs),
        reject,
      });
      _send({ type: "AudioSeekTo", request_id, audio_id: this.audioId, position_ms: ms });
    });
  }

  /** Seek forward (positive) or backward (negative) by ms. Returns the new position. */
  async seek(offsetMs: number): Promise<number> {
    if (this._isStopped) throw new Error("AudioHandle is stopped");
    _requireClient("Audio");
    return new Promise((resolve, reject) => {
      const request_id = nextReqId();
      _audioStateCallbacks.set(request_id, {
        resolve: (s) => resolve(s.positionMs),
        reject,
      });
      _send({ type: "AudioSeek", request_id, audio_id: this.audioId, offset_ms: offsetMs });
    });
  }

  private _query(): Promise<_AudioStatePayload> {
    if (this._isStopped) return Promise.reject(new Error("AudioHandle is stopped"));
    _requireClient("Audio");
    return new Promise((resolve, reject) => {
      const request_id = nextReqId();
      _audioStateCallbacks.set(request_id, { resolve, reject });
      _send({ type: "AudioQuery", request_id, audio_id: this.audioId });
    });
  }
}

/** A VFS audio asset with an optional crossfaded sustain region. */
export type AudioClip = {
  path: string;
  sustainMs?: readonly [startMs: number, endMs: number, crossfadeMs: number];
};
export type ClipEvent = readonly [
  startMs: number,
  gateMs: number,
  clip: number,
  rate: number,
  gain: number,
  pan: number,
  releaseMs: number,
];
export type SequenceOptions = {
  clips: readonly AudioClip[];
  events: readonly ClipEvent[];
  durationMs: number;
  wet?: number;
  speed?: number;
  volume?: number;
  loop?: boolean;
  play?: boolean;
  closeStrategy?: CloseStrategy;
};

export const Audio = {
  /** Schedule recorded clips on the native audio clock. Speed scales time independently of pitch. */
  sequence(opts: SequenceOptions): Promise<AudioHandle> {
    _requireClient("Audio");
    const request_id = nextReqId();
    const audio_id = request_id;
    return new Promise((resolve, reject) => {
      _audioLoadCallbacks.set(request_id, { resolve, reject });
      try {
        _send({
          type: "AudioSequence",
          request_id,
          audio_id,
          program: {
            clips: opts.clips,
            events: opts.events,
            durationMs: opts.durationMs,
            wet: opts.wet ?? 0,
          },
          play: opts.play ?? false,
          close_strategy: opts.closeStrategy ?? "Auto",
          speed: opts.speed ?? 1,
          volume: opts.volume ?? 1,
          loop_: opts.loop ?? false,
        });
      } catch (error) {
        _audioLoadCallbacks.delete(request_id);
        reject(error);
      }
    });
  },
  /**
   * Fire-and-forget playback. The engine loads and plays the audio automatically,
   * freeing the handle when playback ends. No AudioHandle is returned.
   */
  play(opts: {
    path: string;
    seekMs?: number;
    /** @deprecated Use seekMs. */
    seek?: number;
    speed?: number;
    volume?: number;
  }): void {
    const seek_ms = opts.seekMs ?? opts.seek ?? 0;
    if (!Number.isSafeInteger(seek_ms) || seek_ms < 0)
      throw new RangeError("Expected a non-negative integer seekMs");
    const audio_id = nextReqId();
    _send({
      type: "AudioLoad",
      request_id: audio_id,
      audio_id,
      seek_ms,
      path: opts.path,
      play: true,
      volume: opts.volume ?? 1.0,
      speed: opts.speed ?? 1.0,
      loop_: false,
      close_strategy: "Auto",
    });
    // Dispatch logs load failures for one-shot playback.
  },

  /**
   * Load an audio file and return a controllable handle.
   * @param opts.play - Whether to start playback immediately (default: false).
   * @param opts.closeStrategy - "Auto" frees the handle when playback ends (default); "Manual" requires stop().
   */
  load(opts: {
    path: string;
    play?: boolean;
    closeStrategy?: CloseStrategy;
    volume?: number;
    speed?: number;
    loop?: boolean;
  }): Promise<AudioHandle> {
    _requireClient("Audio");
    return new Promise((resolve, reject) => {
      const request_id = nextReqId();
      const audio_id = request_id;
      _audioLoadCallbacks.set(request_id, { resolve, reject });
      _send({
        type: "AudioLoad",
        request_id,
        audio_id,
        path: opts.path,
        play: opts.play ?? false,
        volume: opts.volume ?? 1.0,
        speed: opts.speed ?? 1.0,
        loop_: opts.loop ?? false,
        close_strategy: opts.closeStrategy ?? "Auto",
      });
    });
  },
};
