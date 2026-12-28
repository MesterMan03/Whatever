# `Audio`

Play audio files loaded from the VFS. Supported formats: WAV, OGG/Vorbis, MP3.

```ts
import { Audio, type CloseStrategy, type AudioHandle, type AudioMetadata } from "@whatever-engine/api";
```

## `Audio.play(opts)`

Fire-and-forget playback. The engine loads the file and plays it once; the handle is freed automatically when done. No `AudioHandle` is returned.

```ts
Audio.play({ path: "mymod://sounds/explosion.wav" });
Audio.play({ path: "mymod://music/theme.ogg", volume: 0.5, speed: 1.2 });
```

| Option | Type | Default | Description |
|---|---|---|---|
| `path` | `string` | — | VFS path to the audio file |
| `volume` | `number` | `1.0` | Playback volume (`0.0`–`1.0+`) |
| `speed` | `number` | `1.0` | Playback speed multiplier |

The optional `Audio.play` field `seekMs` sets the initial offset in whole nonnegative milliseconds. The old `seek` spelling uses the same unit. One-shot failures are logged. Use `Audio.load` when the caller must handle errors.

## `Audio.load(opts)` → `Promise<AudioHandle>`

Load an audio file and return a controllable `AudioHandle`. Rejects if the path is invalid or the file cannot be decoded.

```ts
const handle = await Audio.load({ path: "mymod://music/loop.ogg", loop: true, play: true, closeStrategy: "Manual" });
```

| Option | Type | Default | Description |
|---|---|---|---|
| `path` | `string` | — | VFS path to the audio file |
| `play` | `boolean` | `false` | Start playback immediately |
| `volume` | `number` | `1.0` | Initial volume |
| `speed` | `number` | `1.0` | Initial speed |
| `loop` | `boolean` | `false` | Loop playback |
| `closeStrategy` | `CloseStrategy` | `"Auto"` | When to free the handle (see below) |

**`CloseStrategy`**

- `"Auto"` — engine frees the handle and fires the `close` event when playback naturally ends.
- `"Manual"` — mod must call `handle.stop()` to free the resource; useful for sound effects replayed multiple times without reloading.

---

## `AudioHandle`

### `handle.isStopped()` → `boolean` (sync)

Returns `true` immediately after `stop()` is called, or after the engine fires a `close` event. Safe to call at any time. Use as a guard before any async method:

```ts
if (!handle.isStopped()) {
  await handle.pause();
}
```

### `handle.play(opts?)` → `Promise<number>`

Resume (or start) playback. Returns the position in ms at the time playback resumed. If already playing, updates `volume`/`speed` and returns the current position.

```ts
const pos = await handle.play({ volume: 0.9, speed: 1.5 });
```

### `handle.pause()` → `Promise<number>`

Pause playback. Returns the position in ms at the time of pausing.

### `handle.stop()` → `void` (sync)

Stop playback and free the handle. Fires all `close` handlers immediately. Playback controls and state queries reject after stop. Cached metadata remains available.

Use `handle.info` for cached metadata and `await handle.state()` for one read of `positionMs`, `isPlaying`, `isLooping`, `volume` and `speed`. `handle.on("close", fn)` returns an unsubscribe function. The following individual getters remain available for compatibility.

### `handle.position()` → `Promise<number>`

Current playback position in ms.

### `handle.isPlaying()` → `Promise<boolean>`

### `handle.volume()` → `Promise<number>`

### `handle.speed()` → `Promise<number>`

### `handle.isLooping()` → `Promise<boolean>`

### `handle.metadata()` → `Promise<AudioMetadata>`

Returns `{ durationMs: number | null, sampleRate: number, channels: number }`. The result is cached locally after the first call; subsequent calls return immediately.

### `handle.seekTo(ms)` → `Promise<number>`

Jump to an absolute position in ms. Returns the **previous** position.

### `handle.seek(offsetMs)` → `Promise<number>`

Move forward (positive) or backward (negative) by `offsetMs` ms. Returns the **new** position. Clamped to `[0, duration-1]`; seeking past the end pauses at the last ms without closing the handle.

### `handle.loop(enabled)` → `void` (sync)

Enable or disable looping. Changing this resets the playback position to 0.

### `handle.on("close", fn)` → `void`

Register a callback fired when the handle closes — either from `stop()` or when the engine auto-closes it (playback ended + `closeStrategy: "Auto"`).

```ts
const sfx = await Audio.load({ path: "mymod://sounds/hit.wav", closeStrategy: "Manual" });
sfx.on("close", () => console.log("sfx freed"));

await sfx.play();
// later...
sfx.stop();
```

## `Audio.sequence(options)` → `Promise<AudioHandle>`

Schedule overlapping clips on the native playback clock. This supports interactive
sound effects, dialogue and music. The mod controls the mapping from game data
to clips. Native workers read and decode each handle's VFS files once before playback.
The promise resolves after the simulation attaches the decoded source. Up to eight
sequence loads may be in flight. A ninth concurrent request is rejected.

```ts
const sounds = await Audio.sequence({
  clips: [{ path: "core://bell.ogg" }],
  events: [
    [0, 300, 0, 1, 0.6, -0.5, 120],
    [400, 300, 0, 1.25, 0.6, 0.5, 120],
  ],
  durationMs: 1200,
  play: true,
});
```

- Each `AudioClip` has a `path` and optional `sustainMs` tuple of start, end and crossfade duration in integer milliseconds. The region must fit inside the decoded clip. The crossfade must span at least two frames and at most half the region. Playback repeats this region after the attack. Clips without a region play once.
- Each `ClipEvent` contains start and gate in integer ms, zero-based clip index, source playback rate (0.125–4), gain (0–4), pan (−1 to 1) and release in integer ms (1–5000). Gates last 1–120000 ms. Sort events by start time.
- `durationMs` (1–86400000) includes silence and tails. All gates must end inside it. The transport stops or loops at that point. Set `wet` (0–1) for room reverb. The default is dry. Output is 48 kHz stereo.
- `speed` (0.125–4) scales event timing while each clip retains its rate and pitch. Release uses real time. Seeking restores held events at the current speed and clears room history. The other options are `play`, `volume`, `loop` and `closeStrategy` as for `Audio.load`.
- One call accepts 1–1024 mono or stereo clips at 8–192 kHz with up to 33,554,432 decoded frames total and 1–200,000 events. Schedule at most 128 starts per 10 ms. At 192 concurrent voices a new voice replaces the one furthest into release.
- The SDK sends `AudioSequence` and receives `AudioLoaded`. Available on native clients only.
