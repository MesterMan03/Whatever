# `Window`

In [web builds](../WEB.md), the host page controls the canvas dimensions, fullscreen and refresh rate. Use a second pause key alongside Escape for embedded play. The player updates the page title and supports input mode, FPS cap and presentation scale requests.

## `Window.editText(text, maxLength = 4096)`

Opens an Xbox system text box with the supplied draft. The promise resolves to the edited string on confirmation (including an empty string) or `null` on cancellation. Only the requesting mod receives the result. The Xbox player routes input to the editor while it is open. The simulation keeps running, so pause your own scene if appropriate and ignore replies to a stale document. The limit is 1 to 16,384 UTF-16 code units including the original text. Handle rejection if a dialog is already open, the input is invalid or the client has no system editor. Desktop and web clients can use text input mode.

## `Window.setTitle(title)`

Change the title of the active window.

```ts
Window.setTitle("My Game — Level 1");
```

## `Window.setSize(width, height)`

On desktop this requests a new inner window size in physical pixels. It has no effect in a fullscreen mode.

On Xbox the panel and screen UI always fill the TV at the title's output resolution. This request fits the 3D image to the supplied dimensions at the panel aspect ratio, bounded to 50–100% of each output dimension. A zero width or height leaves the current size in place. Use `Window.setPresentation` for uniform internal scaling across platforms.

```ts
Window.setSize(1280, 720);
```

## `Window.setPresentation(options?: PresentationOptions)`

Select scene rendering and presentation independently of the size of the window or TV.
The 3D camera, MSAA and light tiles use the internal image size.
Screen panels, text and the developer console are drawn at output resolution.
Calling this method replaces the full configuration. Passing no argument restores
native rendering. Repeating an unchanged configuration preserves history.

```ts
import { RenderScale, Window } from "@whatever-engine/api";

Window.setPresentation({ upscaler: "auto", renderScale: RenderScale.Quality });
```

- `upscaler` defaults to `"auto"`. On supported Macs and iPhones, scaled rendering
  tries `"metalFxTemporal"` first, then `"metalFxSpatial"`. Temporal uses depth,
  camera jitter and motion vectors. Camera effects run at display resolution after
  Temporal so grain and dithering stay out of its history. Spatial runs after the
  camera effect and also handles generated frames, which lack their own depth.
  Choose Spatial directly to avoid temporal accumulation.
- On Windows DX12, Auto chooses `"nis"` (NVIDIA Image Scaling) on NVIDIA and
  `"fsr1"` (AMD FidelityFX Super Resolution 1) elsewhere. On Windows x64 DX12,
  `"fsr3"` requests AMD FSR 3.1 temporal scaling or Native AA at full resolution.
  Scaled FSR 3.1 requests fall back to FSR 1 on DX12.
- `"bilinear"` is the portable filter and the fallback if no native scaler is
  available. Check the active method in F3 or `Profiler.latest()?.frame?.upscaler`.
- `renderScale` sets the fraction of each dimension from 0.5 to 1 (default 1).
  The `RenderScale` presets are `Native` (1), `UltraQuality` (0.77), `Quality` (0.67),
  `Balanced` (0.59) and `Performance` (0.5). At native size MetalFX is bypassed.
- `sharpness` controls NIS and FSR detail recovery, 0 to 1 (default 0.35).
- `frameGeneration` optionally inserts a motion-compensated midpoint between two
  scene frames (default false). The Windows x64 DX12 build uses the bundled
  AMD FSR 3.1 optical flow and frame interpolation provider independently
  of scaling. Software DX12 adapters such as WARP use FSR 1 for scaled FSR 3
  requests and portable motion interpolation for frame generation.
  The UI is drawn at display resolution after each image. Generating frames
  needs a history frame, GPU time and display
  headroom. It adds presentation latency. Very fast object motion, transparency
  and newly visible areas may show artifacts. The simulation rate and the
  rendered frame limit are unchanged. VSync limits the total presentation rate.

## `Window.resetPresentation()`

Call this on a cut, teleport or timeline rewind to discard temporal history. The next view renders
without interpolation. A resize, lost surface or inactive camera also invalidates history.

## `Window.setMode(mode)`

Set the window display mode.

```ts
Window.setMode("windowed");    // normal window
Window.setMode("borderless");  // borderless fullscreen (windowed fullscreen)
Window.setMode("fullscreen");  // exclusive fullscreen; falls back to borderless if unavailable
```

| Value | Description |
|---|---|
| `"windowed"` | Normal windowed mode |
| `"borderless"` | Borderless fullscreen using the current monitor |
| `"fullscreen"` | Exclusive fullscreen using the monitor's preferred video mode |

## Window pointer and text

`Window.setInputMode("pointer" | "text" | "game" | "default")` sends
`SetInputMode { mode }` to the desktop player. Pointer and text release
capture and keep clicks out of captured mouse input. Game requests capture
when focused. Default restores click-to-capture. Escape and focus loss
release capture. `Window.close()` requests normal desktop exit or finishes the Android
activity. iOS ignores the request and lets the system manage app lifetime.
Window commands are client-only.

Tick fields `focused` and `console_open` provide `Input.focused` and
`Input.consoleOpen`. Focus tracks the native game window. F2 temporarily
releases gameplay controls while focus remains with the window. Closing
the console restores capture in game mode. Mouse capture alone cannot
indicate whether a game should pause.

Tick may carry `pointer`. `Input.pointer` is null outside active pointer
or text input, otherwise a read-only `PointerInput`. Coordinates x, y and
width share the 720-unit screen panel viewport. Check inside for hover.
The primary button has down, pressed and released. Scroll uses line units.
Text holds printable characters committed this tick in text mode. Use
key edges separately for backspace, return and navigation. The pointer
edges, scroll and text are consumed once per simulation tick.
Desktop pointer mode also reports held right and middle buttons as `secondary`
and `middle`. Use `pixelHeight / 720` to convert logical units to window pixels.
These fields are optional on other platforms.
