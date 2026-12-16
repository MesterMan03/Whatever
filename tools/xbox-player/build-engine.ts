import { stageShaderCache } from "./shaders";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";

const root = resolve(import.meta.dir, "../..");
if (!process.argv.includes("--player")) throw Error("Expected --player");
const trusted = process.argv.includes("--trusted-jsc");
const stage = join(root, trusted ? "target/xbox-jsc/cargo" : "target/xbox-player/cargo");
const target = "x86_64-uwp-windows-msvc";
const cargo = ["cargo", "+nightly-2026-09-15"];
const quote = (p: string) => JSON.stringify(p.replaceAll("\\", "/"));
const read = (p: string) => readFileSync(p, "utf8");
function write(path: string, value: string) {
  mkdirSync(dirname(path), { recursive: true });
  if (Bun.file(path).size === Buffer.byteLength(value) && read(path) === value) return;
  writeFileSync(path, value);
}
function metadata(cwd: string, lock: string[]) {
  const proc = Bun.spawnSync([...cargo, "metadata", "--format-version", "1", "--filter-platform", target, ...lock], {
    cwd, stderr: "inherit", maxBuffer: 64 * 1024 * 1024,
  });
  if (proc.exitCode) throw Error("Cargo metadata failed");
  return JSON.parse(proc.stdout.toString());
}
const project = metadata(root, ["--locked"]);
mkdirSync(stage, { recursive: true });
// MSBuild's UWP library search path also reaches Cargo host tools. Select
// desktop CRT paths for the host linker. The UWP target links windowsapp itself.
const hostEnv = { ...process.env };
for (const name of ["LIB", "LIBPATH"]) {
  const key = Object.keys(hostEnv).find(k => k.toUpperCase() === name);
  if (!key || !hostEnv[key]) continue;
  hostEnv[key] = hostEnv[key]!.split(";")
    .map(path => path.replace(/([\\/]lib[\\/]x64)[\\/](store|onecore)(?=[\\/]|$)/ig, "$1"))
    .join(";");
}

// Isolate the precompiler's DLLs from the running editor or wmod.
const bakeArgs = ["compile-xbox-vm", "--", join(stage, "engine-guest.bin")];
const bake = Bun.spawnSync(["cargo", "run", "--release", "--locked", "--target-dir",
  join(root, "target/xbox-player/cargo/host"), "-p", "whatever-script-vm", "--example", ...bakeArgs],
  {cwd: root, env: hostEnv, stdout: "inherit", stderr: "inherit"});
if (bake.exitCode) throw Error(`Xbox build step failed: ${bakeArgs[0]}`);

{
  stageShaderCache(project.packages, stage, write);
  // CPAL 0.15.3 passes a thread ID as a HANDLE to SetThreadPriority on its
  // WASAPI worker. UWP can terminate the process with STATUS_INVALID_HANDLE.
  const cpal = project.packages.find((p: {name: string; version: string}) => p.name === "cpal" && p.version === "0.15.3");
  if (!cpal) throw Error("Recheck the Xbox WASAPI thread handle fix for the new CPAL version");
  const cpalRoot = dirname(cpal.manifest_path);
  const stream = "src/host/wasapi/stream.rs";
  for (const file of ["Cargo.toml", "README.md", "LICENSE", ...new Bun.Glob("**/*.rs").scanSync({cwd: cpalRoot, onlyFiles: true})]) {
    let source = read(join(cpalRoot, file));
    if (file.replaceAll("\\", "/") === stream) {
      const handle = "HANDLE(thread_id as isize)";
      const id = "let thread_id = Threading::GetCurrentThreadId();";
      if (!source.includes(id) || !source.includes(handle)) throw Error("CPAL WASAPI priority code changed");
      source = source.replace("use windows::Win32::Foundation::HANDLE;", "")
        .replace(id, "let thread = Threading::GetCurrentThread();").replace(handle, "thread");
    }
    write(join(stage, "cpal", file), source);
  }
  const version = project.packages.find((p: {name: string}) => p.name === "whatever-engine").version;
  function local(dir: string, type: string) {
    const source = read(join(root, dir, "Cargo.toml")).replace("version.workspace = true", `version = "${version}"`);
    const lib = `[lib]\npath = ${quote(join(root, dir, "src/lib.rs"))}`;
    return (source.includes("[lib]") ? source.replace("[lib]", lib) : source + "\n" + lib + "\n")
      .replace(/crate-type = \[.*?\]/, `crate-type = ["${type}"]`);
  }
  write(join(stage, "Cargo.toml"), '[workspace]\nmembers=["engine","orchestra","script-vm","platform","xbox-player"]\ndefault-members=["xbox-player"]\nexclude=["cpal","wgpu-hal"]\nresolver="2"\n[patch.crates-io]\ncpal={path="cpal"}\nwgpu-hal={path="wgpu-hal"}\n');
  write(join(stage, "orchestra/Cargo.toml"), local("orchestra","rlib"));
  write(join(stage, "platform/Cargo.toml"), local("platform","rlib"));
  write(join(stage, "xbox-player/Cargo.toml"), local("player/uwp","cdylib").replaceAll('path = "../../', 'path = "../'));
  write(join(stage, "script-vm/Cargo.toml"), local("script-vm","rlib").replace(/\[\[example\]\][\s\S]*?\[dependencies\]/,"[dependencies]"));
  write(join(stage, "engine/Cargo.toml"), local("engine","rlib")
    .replace(/^whatever-render-deps.*$/m,"")
    .replace('["dep:whatever-render-deps"]', '[]')
    .replace('path = "../script-vm"', trusted
      ? 'path = "../script-vm", features = ["xbox-jsc-trusted"]'
      : 'path = "../script-vm", features = ["xbox-player"]'));
}
const lock = read(join(root, "Cargo.lock"));
write(join(stage, "Cargo.lock"), lock);
metadata(stage, ["--offline"]); // Prune unused desktop dependencies from the copy.
type Pkg = { name: string; version: string; checksum?: string };
const packages = (input: string) => (Bun.TOML.parse(input) as { package: Pkg[] }).package;
const pins = new Set(packages(lock).map(p => [p.name, p.version, p.checksum].join("/")));
for (const p of packages(read(join(stage, "Cargo.lock")))) {
  if (p.checksum && !pins.has([p.name, p.version, p.checksum].join("/"))) throw Error(`Unpinned package ${p.name}`);
}
// The nightly flag enables the content fingerprint method, but Cargo
// defaults to mtime unless we select it. CI shares dependency intermediates
// across the two VM feature sets while keeping their final DLLs separate.
const buildDir = process.env.WHATEVER_XBOX_BUILD_DIR;
const build = Bun.spawnSync([...cargo, "build", "--locked", "--release", "-Zbuild-std=std,panic_abort", "-Zchecksum-freshness", "--target", target], {
  cwd: stage, stdout: "inherit", stderr: "inherit",
  env: {
    ...hostEnv,
    RUSTFLAGS: "-C panic=abort",
    CARGO_TARGET_DIR: join(stage, "target"),
    ...(buildDir && { CARGO_BUILD_BUILD_DIR: buildDir, CARGO_BUILD_FINGERPRINT: "content" }),
    WHATEVER_LINKED_GUEST: join(stage, "engine-guest.bin"),
  },
});
if (build.exitCode === 0) {
  // Verify the final linker output, including section permissions. An ordinary
  // read-only data section would fail when Wasmtime calls the compiled guest.
  const dll = readFileSync(join(stage, "target", target, "release", "whatever_xbox_player.dll"));
  if (dll.includes("WhateverJSCInstalledTierCount") !== trusted) throw Error("Unexpected Xbox script runtime");
  const image = readFileSync(join(stage, "engine-guest.bin"));
  const offset = dll.indexOf(image);
  const pe = dll.readUInt32LE(0x3c);
  if (dll.readUInt32LE(pe) !== 0x4550) throw Error("Invalid player PE header");
  const count = dll.readUInt16LE(pe + 6);
  const sections = pe + 24 + dll.readUInt16LE(pe + 20);
  let valid = false;
  for (let i = 0; i < count; i++) {
    const header = sections + i * 40;
    const rva = dll.readUInt32LE(header + 12);
    const size = dll.readUInt32LE(header + 16);
    const start = dll.readUInt32LE(header + 20);
    const flags = dll.readUInt32LE(header + 36);
    if (offset >= start && offset + image.length <= start + size
        && (rva + offset - start) % 4096 === 0
        && (flags & 0x60000000) === 0x60000000 && !(flags & 0x80000000)) valid = true;
  }
  if (!valid) throw Error("Linked engine VM must be page-aligned in a read/execute PE section");
}
process.exit(build.exitCode);
