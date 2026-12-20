import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { checkVersions } from "./check-versions.ts";

const root = resolve(import.meta.dirname, "..");
const target = resolve(process.env.CARGO_TARGET_DIR ?? join(root, "target"));
const output = join(target, "web-player");
const environment = { ...process.env };
const version = checkVersions();
const siteFiles = ["index.html", "player.js", "input.js", "audio.js", "guest.js"];
const kitFiles = [...siteFiles, "whatever.js", "whatever_bg.wasm", "browser.js", "LICENSE.txt"];
const stamp = join(output, "sources.sha256");

function sourceFingerprint(): string {
  const files = [
    ".cargo/config.toml", "Cargo.toml", "Cargo.lock", "LICENSE", "package.json", "bun.lock", "tsconfig.json",
    "runtime/package.json", "runtime/tsconfig.dts.json", "runtime/tsconfig.json",
    "runtime/guest/polyfills.js",
    "tools/build-web.ts", "tools/build-script-assets.ts",
    "tools/check-versions.ts",
  ];
  // Cover the browser SDK, module loader and local Rust dependencies. Generated files are outputs.
  function addTree(directory: string) {
    for (const entry of readdirSync(join(root, directory), { withFileTypes: true })) {
      const path = directory + "/" + entry.name;
      if (entry.isDirectory()) addTree(path);
      else files.push(path);
    }
  }
  for (const directory of [
    "runtime/src", "runtime/compiler", "runtime/embedded",
    "player/web", "engine", "platform", "script-vm", "orchestra",
  ]) addTree(directory);
  const hash = createHash("sha256");
  for (const file of files.sort()) {
    hash.update(file).update("\0").update(createHash("sha256").update(readFileSync(join(root, file))).digest());
  }
  return hash.digest("hex");
}

const fingerprint = sourceFingerprint();
if (process.argv.includes("--if-needed") &&
    existsSync(stamp) && readFileSync(stamp, "utf8").trim() === fingerprint &&
    kitFiles.every(name => statSync(join(output, name), { throwIfNoEntry: false })?.isFile()) &&
    existsSync(join(output, "version.txt")) &&
    readFileSync(join(output, "version.txt"), "utf8").trim() === version) {
  console.error(`Using current Whatever Web ${version} runtime`);
  process.exit(0);
}

function run(command: string, args: string[], capture = false): string {
  const child = spawnSync(command, args, {
    cwd: root,
    env: environment,
    encoding: "utf8",
    windowsHide: true,
    stdio: ["ignore", capture ? "pipe" : "inherit", "inherit"],
  });
  if (child.status !== 0) throw Error(`${command} failed`, { cause: child.error });
  return child.stdout ?? "";
}

const localTool = join(root, "target/web-tools", process.platform === "win32" ? "wasm-bindgen.exe" : "wasm-bindgen");
const bindgen = environment.WASM_BINDGEN ?? (existsSync(localTool) ? localTool : "wasm-bindgen");
const expected = readFileSync(join(root, "Cargo.lock"), "utf8").match(/name = "wasm-bindgen"\s+version = "([^"]+)"/)?.[1];
if (!expected) throw Error("Missing wasm-bindgen version in Cargo.lock");
const tool = spawnSync(bindgen, ["--version"], { encoding: "utf8", windowsHide: true });
if (tool.status !== 0 || tool.stdout.trim() !== `wasm-bindgen ${expected}`) {
  throw Error(`Install the matching CLI with cargo install wasm-bindgen-cli --version ${expected} --locked`);
}
if (process.platform === "win32") {
  const tools = join(root, "target/build-tools");
  const llvm = existsSync(tools) && readdirSync(tools).find(name => name.startsWith("clang+llvm-"));
  if (llvm) {
    environment.CC_wasm32_unknown_unknown ??= join(tools, llvm, "bin/clang.exe");
    environment.AR_wasm32_unknown_unknown ??= join(tools, llvm, "bin/llvm-ar.exe");
  }
}

console.error(`Building Whatever Web ${version} runtime…`);
run(process.execPath, ["run", "build:runtime"]);

run("cargo", ["build", "--locked", "--release", "--target", "wasm32-unknown-unknown", "-p", "whatever-web-player"]);
if (sourceFingerprint() !== fingerprint) throw Error("Web runtime sources changed during the build. Retry the export.");
mkdirSync(output, { recursive: true });
rmSync(stamp, { force: true });
run(bindgen, [
  "--target", "web", "--out-dir", output, "--out-name", "whatever", "--no-typescript",
  join(target, "wasm32-unknown-unknown/release/whatever_web_player.wasm"),
]);
for (const name of siteFiles) {
  copyFileSync(join(root, "player/web/site", name), join(output, name));
}
// Give each mod a private SDK closure. The browser compiles these functions
// once, and the page's actual globals and built-in codecs stay untouched.
const read = (file: string) => readFileSync(join(root, file), "utf8");
writeFileSync(join(output, "browser.js"), `export function createRuntime(native) {
  const globalThis = {};
  ${read("runtime/guest/polyfills.js")}
  const { Buffer, setTimeout, clearTimeout, setInterval, clearInterval } = globalThis;
  const sdk = () => {
    const module = { exports: {} };
    ${read("runtime/guest/generated/api-jsc.js")}
    return module.exports;
  };
  ${read("script-vm/src/runtime/shared.js")}
  return { api, Buffer, createLoader };
}
`);
writeFileSync(join(output, "LICENSE.txt"), [
  readFileSync(join(root, "LICENSE"), "utf8"),
  readFileSync(join(root, "engine/resources/RUNTIME-LICENSES.md"), "utf8"),
].join("\n\n"));
writeFileSync(join(output, "version.txt"), version + "\n");
if (sourceFingerprint() !== fingerprint) throw Error("Web runtime sources changed during staging. Retry the export.");
writeFileSync(stamp, fingerprint + "\n");
console.log(`Built Whatever Web ${version} in ${output}`);
