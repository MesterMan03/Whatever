// The site contains the browser runtime plus a single resolved game.
// Staging can contain development tools and debug files. Ship only these names.
export const webRuntimeFiles = [
  "index.html",
  "player.js",
  "input.js",
  "audio.js",
  "guest.js",
  "whatever.js",
  "whatever_bg.wasm",
  "browser.js",
  "LICENSE.txt",
] as const;
