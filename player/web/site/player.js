import init, * as engine from "./whatever.js";
import { scripts } from "./scripts.js";
import { guestFactory } from "./guest.js";
import { createAudio } from "./audio.js";
import { controls, rumble } from "./input.js";

const canvas = document.querySelector("canvas");
const overlay = document.querySelector("main");
const button = document.querySelector("button");
const sound = createAudio();
const input = controls(canvas, document.querySelector("#hint"), sound.unlock);
let player;
let playing = false;

// Match the desktop splash before Wasm or the game's fonts are available.
// CSS rotates the arc even during synchronous shader and script compilation.
// The nine vertices and sinusoidal sweep follow egui's 21-point Spinner.
const spinner = document.querySelector("#spinner");
const arc = spinner.querySelector("polyline");
const label = document.querySelector("[role=status]");
const detail = document.querySelector("#detail");
const track = document.querySelector("#track");
const bar = document.querySelector("#bar");
const started = performance.now();
let stageTime = started;
let stageDetail = "";
function animate(now) {
  if (overlay.hidden || spinner.hidden) return;
  const sweep = Math.sin((now - started) / 1000) * (4 * Math.PI / 3);
  const points = [];
  for (let i = 0; i < 9; i++) {
    const angle = sweep * i / 9;
    points.push((10.5 + 8.5 * Math.cos(angle)) + "," + (10.5 + 8.5 * Math.sin(angle)));
  }
  arc.setAttribute("points", points.join(" "));
  const elapsed = (now - stageTime) / 1000;
  const text = [stageDetail, elapsed >= 1 ? elapsed.toFixed(1) + " s" : ""].filter(Boolean).join("    ");
  if (detail.textContent !== text) detail.textContent = text;
  requestAnimationFrame(animate);
}
requestAnimationFrame(animate);

function stage(name, info = "", done = 0, total = 0) {
  if (label.textContent !== name) {
    label.textContent = name;
    stageTime = performance.now();
  }
  stageDetail = info;
  track.hidden = !total;
  if (total) bar.style.transform = "scaleX(" + Math.min(1, done / total) + ")";
}
function loading(name, item, index, count) {
  const info = count ? item + "    " + index + " / " + count : item;
  stage(name, info, index - 1, count);
  // Let the browser paint between chunks of synchronous asset/VM work.
  return new Promise(resolve => requestAnimationFrame(() => setTimeout(resolve, 0)));
}

function createStorage() {
  let store;
  try {
    store = window.localStorage;
  } catch {
    document.querySelector("#storage").hidden = false;
  }
  const memory = new Map();
  return (op, key, data) => {
    if (op === "list") {
      const prefix = key.endsWith("/") ? key : key + "/";
      const names = store ? Object.keys(store) : [...memory.keys()];
      if (data === "directories") {
        const folders = names.filter(name => name.startsWith(prefix))
          .map(name => name.slice(prefix.length)).filter(name => name.includes("/"))
          .map(name => name.split("/")[0]);
        return JSON.stringify([...new Set(folders)]);
      }
      return JSON.stringify(names.filter(name => name.startsWith(prefix))
        .map(name => name.slice(prefix.length)).filter(name => name && !name.includes("/")));
    }
    if (op === "write") {
      // One setItem replaces the whole value. Quota errors go back to File.write.
      if (store) store.setItem(key, data);
      else memory.set(key, data);
      return "";
    }
    const value = store ? store.getItem(key) : memory.get(key);
    if (value == null) throw Error("File not found");
    if (op === "read") return value;
    if (op !== "delete") throw Error("Unknown storage operation");
    if (store) store.removeItem(key);
    else memory.delete(key);
    return "";
  };
}

function resize() {
  const scale = Math.min(window.devicePixelRatio || 1, 1920 / innerWidth, 1080 / innerHeight);
  const width = Math.max(1, Math.round(innerWidth * scale));
  const height = Math.max(1, Math.round(innerHeight * scale));
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
}
function stop(error) {
  playing = false;
  input.setMode(0);
  sound.close();
  overlay.hidden = false;
  spinner.hidden = track.hidden = detail.hidden = true;
  label.textContent = error ? "Unable to play" : "Game closed";
  document.querySelector("#error").textContent = error ? String(error.message || error) : "";
  if (error) console.error(error);
  button.hidden = false;
  button.textContent = error ? "Retry" : "Play again";
  button.onclick = () => location.reload();
}
function frame(time) {
  if (!playing) return;
  try {
    resize();
    const mode = player.frame(canvas.width, canvas.height, time / 1000, input.sample());
    if (!mode) {
      player.shutdown();
      stop();
      return;
    }
    input.setMode(mode);
    const title = player.title;
    if (document.title !== title) document.title = title;
    requestAnimationFrame(frame);
  } catch (error) { stop(error); }
}

async function start() {
  if (!window.isSecureContext || !navigator.gpu) {
    throw Error("WebGPU is required. Open this game over HTTPS or localhost in a WebGPU browser with hardware acceleration enabled.");
  }
  const load = async name => {
    const response = await fetch("./" + name);
    if (!response.ok) throw Error("Unable to load " + name + " (HTTP " + response.status + ")");
    return response;
  };
  async function download() {
    const response = await load("game.bundle");
    const length = Number(response.headers.get("content-length"));
    // A compressed response's Content-Length is not a decoded byte count.
    if (!response.body || response.headers.has("content-encoding") || !Number.isSafeInteger(length) || length <= 0) {
      return new Uint8Array(await response.arrayBuffer());
    }
    if (length > 512 * 1024 * 1024) throw Error("Web package too large");
    const bytes = new Uint8Array(length);
    const reader = response.body.getReader();
    let offset = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      bytes.set(value, offset);
      offset += value.length;
      const mib = n => (n / 1048576).toFixed(1);
      stage("Downloading game content", mib(offset) + " / " + mib(length) + " MiB", offset, length);
    }
    if (offset !== length) throw Error("Game download incomplete");
    stage("Starting the engine");
    return bytes;
  }
  stage("Downloading game content");
  const [game] = await Promise.all([
    download(),
    load("whatever_bg.wasm").then(response => init({ module_or_path: response })),
  ]);
  globalThis.WhateverWeb = {
    createGuest: guestFactory(scripts, engine, (id, run) => player.withScript(id, run)),
    decodeAudio: sound.decodeAudio,
    audio: sound.audio,
    storage: createStorage(),
    rumble, loading,
  };
  resize();
  stage("Preparing graphics");
  player = await engine.openPlayer(canvas, game);
  document.title = player.title;
  stage("Decoding audio");
  await sound.ready();
  await loading("Preparing the opening scene", "");
  // itch.io already has a Run game button. Go straight to the game's own
  // menu. Browsers that require a gesture for sound resume on first input.
  playing = true;
  player.start();
  frame(performance.now());
  if (!playing) return;
  overlay.hidden = true;
  if (document.hasFocus()) canvas.focus({ preventScroll: true });
  function focus() {
    if (!playing) return;
    try {
      player.focus(document.hasFocus(), document.hidden);
      sound.suspend(document.hidden);
    } catch (error) { stop(error); }
  }
  window.addEventListener("focus", focus);
  window.addEventListener("blur", focus);
  document.addEventListener("visibilitychange", focus);
  window.addEventListener("pagehide", event => {
    if (playing && !event.persisted) player.shutdown();
  });
}
start().catch(stop);
