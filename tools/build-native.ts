import { windowsFxc } from "./windows-fxc";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const release = process.argv.includes("--release");
const profile = release ? "release" : "debug";
const target = resolve(process.env.CARGO_TARGET_DIR ?? join(root, "target"));
// A player-only Cargo build resolves a different feature set and relinks
// shared DLLs. Keep the workspace feature set when building into an existing
// editor/CLI directory: Windows locks those DLLs while exporting or playing.
const sharedTools = process.platform === "win32" &&
  ["whatever-editor.exe", "wmod.exe"].some(name => existsSync(join(target, profile, name)));
const runtimeOnly = process.argv.includes("--runtime-only") && !sharedTools;
function run(command: string, args: string[], capture = false, env = process.env): string {
  const result = spawnSync(command, args, {
    cwd: root,
    env,
    stdio: ["ignore", capture ? "pipe" : "inherit", "inherit"],
    encoding: "utf8",
    windowsHide: true,
  });
  if (result.status !== 0) throw Error(`${command} failed`, { cause: result.error });
  return result.stdout ?? "";
}

const runtime = run("rustc", ["--print", "target-libdir"], true).trim();
const loaderPath =
  process.platform === "darwin"
    ? "DYLD_LIBRARY_PATH"
    : process.platform === "win32"
      ? "PATH"
      : "LD_LIBRARY_PATH";
process.env[loaderPath] =
  runtime + (process.platform === "win32" ? ";" : ":") + (process.env[loaderPath] ?? "");
const options = release ? ["--release"] : [];
// Cargo tests also relink the shared engine DLL. Keep the same wgpu backend
// or a successful test run can leave wmod and the player unable to start.
const backend = process.platform === "win32" && process.arch === "x64" ? windowsFxc(target) : [];
function testNative(args: string[]) {
  // Keep the Explorer-only windows-rs COM features out of the engine DLLs.
  // Cargo otherwise relinks them differently from the already staged executables.
  if (process.platform === "win32" && args.includes("--workspace")) {
    run("cargo", ["test", "-p", "whatever-explorer", "--locked", ...options]);
    args = ["--exclude", "whatever-explorer", ...args];
  }
  run("cargo", ["test", ...backend, ...args]);
}
// CI tests an already staged build. Forward its profile, filters and harness flags unchanged.
if (process.argv[2] === "--cargo-test") {
  testNative(process.argv.slice(3));
  process.exit(0);
}
run("cargo", [
  "build",
  ...backend,
  "--locked",
  ...(runtimeOnly ? ["-p", "Whatever", "-p", "whatever-steam"] :
    ["--workspace", "--exclude", "whatever-launcher", "--exclude", "whatever-explorer"]),
  ...options,
]);
// Cargo's configured rustflags follow `cargo rustc -- ...` arguments. Override the
// configuration for this dependency-free launcher so it never imports private Rust DLLs.
const launcherEnvironment = { ...process.env };
const launcherFlags = [
  "-C",
  "prefer-dynamic=no",
  ...(process.platform === "win32" ? ["-C", "target-feature=+crt-static"] : []),
];
if (launcherEnvironment.CARGO_ENCODED_RUSTFLAGS !== undefined) {
  launcherEnvironment.CARGO_ENCODED_RUSTFLAGS = [
    launcherEnvironment.CARGO_ENCODED_RUSTFLAGS,
    ...launcherFlags,
  ]
    .filter(Boolean)
    .join("\x1f");
} else {
  launcherEnvironment.RUSTFLAGS = [launcherEnvironment.RUSTFLAGS, ...launcherFlags]
    .filter(Boolean)
    .join(" ");
}
run(
  "cargo",
  ["build", "--locked", "-p", "whatever-launcher", ...options],
  false,
  launcherEnvironment,
);
if (process.platform === "win32" && !runtimeOnly) {
  // Explorer can't depend on our private Rust or VC runtime DLLs. An explicit
  // target keeps the static CRT flags off host build scripts and proc macros.
  const host = run("rustc", ["-vV"], true).match(/^host: (\S+)/m)?.[1];
  if (!host) throw Error("Could not identify Windows host");
  run("cargo", ["build", "--locked", "--target", host, "-p", "whatever-explorer", ...options],
    false, launcherEnvironment);
  copyFileSync(join(target, host, profile, "whatever_explorer.dll"),
    join(target, profile, "whatever-explorer.dll"));
}
const outputs = [join(target, profile), join(target, profile, "deps")];
for (const directory of outputs) mkdirSync(directory, { recursive: true });
// Optional, explicitly loaded backend. Keep the signed file byte-for-byte
// intact and stage it beside executables, including GPU integration tests.
if (process.platform === "win32" && process.arch === "x64") {
  const file = "amd_fidelityfx_dx12.dll";
  const original = join(root, "engine/vendor/fsr3", file);
  for (const directory of outputs) {
    const destination = join(directory, file);
    if (existsSync(destination) && readFileSync(destination).equals(readFileSync(original))) continue;
    const temporary = `${destination}.${process.pid}.tmp`;
    copyFileSync(original, temporary);
    renameSync(temporary, destination);
  }
}
for (const file of readdirSync(runtime)) {
  if (/^(?:lib)?std-[\w-]+\.(?:dll|so|dylib)$/.test(file)) {
    for (const directory of outputs) {
      // Restored Cargo outputs can contain links to a previous runner's toolchain.
      const destination = join(directory, file);
      if (process.platform === "win32" && existsSync(destination) &&
          readFileSync(destination).equals(readFileSync(join(runtime, file)))) continue;
      const temporary = `${destination}.${process.pid}.tmp`;
      copyFileSync(join(runtime, file), temporary);
      renameSync(temporary, destination);
    }
  }
}
if (process.argv.includes("--test")) {
  testNative(["--workspace", "--locked", ...options, "--", "--include-ignored"]);
}
if (process.argv.includes("--test-vm")) {
  run("cargo", ["test", ...backend, "-p", "whatever-script-vm", "--locked", ...options]);
}
