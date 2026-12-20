# Web builds

The Web target creates a static HTML game. The player runs the Rust simulation, WebGPU renderer, UI, physics and client scripts in the browser. It works in a page or an iframe with no game server, extension or shared memory requirement. Use a WebGPU-capable browser with hardware acceleration enabled over HTTPS or loopback HTTP. This version has no WebGL fallback.

**Only export trusted client mods and dependencies.** Their scripts run as ordinary JavaScript in the hosting page. They can use the DOM, origin storage, network APIs and other capabilities available to the page. A script can block the main thread. Each mod has its own SDK instance and module graph, but they share the page and its heap. Host the game on a dedicated origin if the main site has sensitive data.

## Export and test

In the editor, open **Project & Build Settings → Build**, select **Web (WebGPU)**, turn off pack password protection, then use **Build Game**. The installed editor supplies a matching web player. To keep the default target for desktop, override it for one export with the CLI.

```sh
wmod package path/to/game --target web --output path/to/build
```

Choose a separate output directory under an existing parent. Export replaces a previous web build of the same game at that location. Keep original assets and any hosting customizations elsewhere.

| Output | Use |
| --- | --- |
| `site/index.html` and its siblings | Serve the entire contents of `site/` together. Relative URLs work under a subdirectory. |
| `<game-id>-web.zip` | Ready to upload to itch.io. Its root contains `index.html`. |
| `build.json` | Local build summary, including game ID, version, runtime and archive name. |

For local testing from the engine checkout, run `bun run serve:web path/to/build 8140` and open [the preview](http://127.0.0.1:8140/). The server binds to loopback and only serves the exported files. Opening `index.html` from disk will fail to load the modules. A static server should serve `.wasm` as `application/wasm` and `.js` as JavaScript. Keep the player files and game bundle at the same version when replacing a cached site.

## Embed

On [itch.io](https://itch.io/docs/creators/html5), choose HTML, upload the ZIP and check **This file will be played in the browser**. For a 16∶9 game, try 1280 × 720, with the host's fullscreen button enabled. The game's own start screen appears after loading. The first click or keypress enables sound if autoplay is blocked.

For a page you control, place the export under a directory such as `/games/my-game/`.

```html
<iframe
  src="/games/my-game/index.html"
  title="My game"
  width="1280" height="720"
  style="display:block;width:100%;height:auto;aspect-ratio:16/9;border:0;-webkit-user-select:none;user-select:none"
  allow="fullscreen; autoplay; gamepad"
  allowfullscreen
></iframe>
```

If you sandbox an iframe, it needs script execution, a usable origin for module loads and saves, and `allow-pointer-lock` for relative mouse control. An isolated origin is preferable for content you did not author.

For edge-to-edge mobile play, open the export directly over HTTPS or set `viewport-fit=cover` on the **outer** page and size the fullscreen iframe to fill that page. Keep safe-area padding on the game controls. The export already fills its viewport and disables selection and long-press callouts on the canvas. A child page cannot paint over margins outside its frame or disable selection of the iframe element in the parent.

- Touch or drag on the canvas to use [touch and pen input](scripting/input.md#touch-input-display-and-platform). Browser scrolling and zoom gestures are disabled on the game canvas. In pointer and text modes the first contact can operate existing menus. In game mode the mod supplies movement, aiming and action controls. Handle touch cancellation and keep controls inside the safe insets. Test rotation, two fingers, focus loss and embeds on real devices.
- Click the canvas to focus it or to recapture the pointer. The player forwards keyboard, mouse and a standard gamepad when permitted by the host. **F1** toggles the performance overlay. **F2** opens the command console. **F11** and **Alt+Enter** request fullscreen where the browser delivers those keys.
- Reserve a second pause/back control for web players. **Esc** can release pointer lock or exit fullscreen at the host level. An embedded game cannot [lock Escape on the parent page](https://developer.mozilla.org/en-US/docs/Web/API/Keyboard/lock). Until No One Dies accepts **M** outside text entry.
- For [Discord community invite links](scripting/discord.md#community-invites), a sandboxed iframe needs `allow-popups` to open a new tab. Prefer a visible invite address as a fallback.
- The canvas follows its container and device pixel ratio, preserving aspect ratio with the backing buffer bounded to 1920 × 1080. The host owns window size and fullscreen. Background tabs suspend simulation and audio. Keep work per tick small because simulation and rendering share one browser thread.

## Runtime contents

| File | Purpose |
| --- | --- |
| `whatever_bg.wasm` | Web build of the Rust engine and player, including the renderer, UI and simulation. |
| `whatever.js` | Generated wasm-bindgen bindings. |
| `browser.js` | Scripting API and module loader. |
| `scripts.js` | Client modules compiled to JavaScript functions at export time. |
| `game.bundle` | A DEFLATE ZIP containing `web.json` and the read-only files under `assets/<mod-id>/`. |
| `index.html`, `player.js`, `input.js`, `audio.js`, `guest.js` | Loading UI, frame loop, browser events, sound, storage and SDK host adapters. |
| `LICENSE.txt` | Engine and bundled runtime notices. |

The exporter resolves client mods and project build exclusions, applies script edits and links SDKs at build time. `web.json` contains game metadata, manifests, module names and component definitions. `scripts.js` contains the corresponding code. Deploy these files together. Treat all included assets, scripts and configuration as public, including shared code in client mods. Keep private data outside the export.

The browser compiles the exported functions directly without a QuickJS guest, TypeScript compiler or JavaScript source evaluation. Script runtime preferences for other targets are preserved. There is no native executable, launcher or loose-mod discovery in a web export. Protected packs, runtime mod installation, headless servers, native multiplayer transports, microphones and Discord desktop IPC are unavailable.

The browser downloads the bundle and expands assets into a read-only in-memory file system. The exporter and loader cap expanded content at 512 MiB. Allow additional memory for the download, decoded textures, audio, scripts and GPU buffers. Check the [host's current upload limits](https://itch.io/docs/creators/html5) before distributing a large game.

`File` writes use a separate browser store. Each file occupies one Base64-encoded `localStorage` item under `whatever/<game-id>/<mod-id>/<path>`. The host supplies both IDs. A single write replaces the previous item, including for `File.writeAtomic`. Quota failures reject the write. When the browser blocks storage access at startup, the session falls back to memory and displays a warning. A refresh then discards those changes. Saves follow browser storage boundaries, so a localhost preview and an itch.io embed do not share progress. Keep IDs stable across releases.

## On-device timing

A diagnostic page can call `JSON.parse(player.profileSample())` after `player.frame(...)` on its own WebGPU player instance. Ordinary exports skip this serialization. Compare the returned `frame` counter before recording a new interval. The browser may call the player without rendering. Use a monotonic wall clock between completed frames and start a new interval after resize or visibility changes. Keep long stalls in the data.

The sample includes the latest simulation tick, script and physics milliseconds, render CPU, encoding and submission milliseconds, draw calls, reflection passes, canvas and render dimensions. Tick costs describe the last completed tick even if several ran. Some timings overlap. A null `gpuMs` means GPU timestamps are unavailable. A null `fpsCap` means the player has no requested frame limit. Compare browser animation callbacks per second with completed frames to distinguish browser pacing from skipped renders. Submission intervals do not directly measure display scanout.

For a controlled comparison, a diagnostic page can call `player.profileView(singleSample, skipVolumetrics, skipPost, skipScene)` before rendering. These four booleans apply to subsequent frames. They select one sample per pixel, omit volumetric lighting, omit the camera post shader, or omit the 3D camera while keeping simulation and screen panels active. Pass four `false` values to restore the mod's requested view. The overrides leave the mod's camera and preferences unchanged. Allow the pipeline and queued work to settle after each switch. Compare the same camera pose and canvas size. The sample reports `shadowDraws` and `visibleLights` separately from `draws`.

## Build the web player from source

Follow the [source setup](../README.md) for the native toolchain, Bun and Wasm-capable Clang. Use the wasm-bindgen CLI version pinned by `Cargo.lock`. The build checks the version of `WASM_BINDGEN`, the local `target/web-tools/wasm-bindgen` executable or the CLI on PATH, in that order.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.121 --locked
bun install --frozen-lockfile
bun run build:runtime
bun run build:guest
bun run build:native --release
bun run build:web
bun run test:web
mkdir -p dist
target/release/wmod package games/coinwatch --target web --output dist/Coinwatch-Web
bun run serve:web dist/Coinwatch-Web 8140
```

On Web export, source builds of Studio and `wmod` check the local Web runtime against the checkout.
They rebuild missing or incomplete kits and refresh the runtime when the engine, scripting API,
or other Web build inputs change, including edits made within the same engine version.
Installed and manually selected kits must already match the editor version.

`build:web` rebuilds the API and browser loader, compiles the player for `wasm32-unknown-unknown`, generates bindings and stages the runtime at `target/web-player/`. It leaves the native script guest in place. After building, `bun run test:web` checks the staged browser SDK, static imports, promise continuations, host call budgets, keyboard shortcuts, focus and UI coordinates. Also exercise the exported site in a WebGPU browser to check graphics and host permissions. Pass `--runtime <web-player-directory>` to `wmod package` for a different matching kit. Host and kit versions must match.
