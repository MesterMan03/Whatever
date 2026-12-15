import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { checkVersions } from "./check-versions.ts";

const root = resolve(import.meta.dirname, "..");
const target = resolve(process.env.CARGO_TARGET_DIR ?? join(root, "target"));
const output = join(target, "web-player");
const environment = { ...process.env };
const version = checkVersions();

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

run(process.execPath, ["run", "build:runtime"]);
run(process.execPath, ["tools/build-script-guest.ts", "--browser"]);
run("cargo", ["build", "--locked", "--release", "--target", "wasm32-unknown-unknown", "-p", "whatever-web-player"]);
mkdirSync(output, { recursive: true });
run(bindgen, [
  "--target", "web", "--out-dir", output, "--out-name", "whatever", "--no-typescript",
  join(target, "wasm32-unknown-unknown/release/whatever_web_player.wasm"),
]);
for (const name of ["index.html", "player.js", "input.js", "audio.js", "guest.js"]) {
  copyFileSync(join(root, "player/web/site", name), join(output, name));
}
copyFileSync(join(root, "target/web-guest/guest.wasm"), join(output, "guest.wasm"));
writeFileSync(join(output, "LICENSE.txt"), [
  readFileSync(join(root, "LICENSE"), "utf8"),
  readFileSync(join(root, "engine/resources/RUNTIME-LICENSES.md"), "utf8"),
].join("\n\n"));
writeFileSync(join(output, "version.txt"), version + "\n");
console.log(`Built Whatever Web ${version} in ${output}`);
