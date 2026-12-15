// Opt-in development export for trusted projects only. Standard kits never
// contain a native JavaScript engine or request the codeGeneration capability.
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { prepareJsc, runtimeFiles } from "./standalone-jsc";

const root = resolve(import.meta.dir, "../..");
const [projectArg, outputArg, consent] = process.argv.slice(2);
const kitOnly = projectArg === "--kit-only" && !outputArg;
if (
  process.platform !== "win32" ||
  process.arch !== "x64" ||
  !projectArg ||
  (!kitOnly && (!outputArg || consent !== "--trusted-jsc"))
) {
  throw Error(
    "Usage on Windows x64: bun tools/xbox-player/package-jsc.ts --kit-only | <project> <new output folder> --trusted-jsc",
  );
}
if (outputArg && existsSync(resolve(outputArg))) throw Error("Use a new output directory.");
const work = join(root, "target/xbox-jsc");
const x = join(root, "target/xbox-player");
const release = join(root, "target/release");
const kit = join(work, "kit");
function run(command: string, ...args: string[]) {
  const result = spawnSync(command, args, { cwd: root, windowsHide: true, stdio: "inherit" });
  if (result.status !== 0) throw Error(`${command} failed`, { cause: result.error });
}
const runtime = prepareJsc();
run("powershell.exe", "-NoProfile", "-NonInteractive", "-File", "tools/setup-jsc.ps1");
console.warn(
  "Trusted Xbox development export. Only load mods you trust. No hard Wasm memory or instruction limits.",
);
run(process.execPath, "tools/xbox-player/build-kit.ts");
const engine = join(work, "cargo/target/x86_64-uwp-windows-msvc/release/whatever_xbox_player.dll");
const standard = join(x, "kit");
const metadata = JSON.parse(readFileSync(join(standard, "kit.json"), "utf8"));
// The standard kit fingerprints all player, guest and engine inputs. The JSC
// player uses the same sources under a separate Cargo feature and output tree.
const engineStamp = join(work, "engine-inputs.sha256");
if (
  !existsSync(engine) ||
  !existsSync(engineStamp) ||
  readFileSync(engineStamp, "utf8") !== metadata.fingerprint
) {
  run(process.execPath, "tools/xbox-player/build-engine.ts", "--player", "--trusted-jsc");
  writeFileSync(engineStamp, metadata.fingerprint);
}
if (!readFileSync(engine).includes("WhateverJSCInstalledTierCount"))
  throw Error("The trusted kit must be built with JSC.");
if (readFileSync(join(standard, "whatever_engine.dll")).includes("WhateverJSCInstalledTierCount"))
  throw Error("The standard kit must be built without JSC.");
mkdirSync(kit, { recursive: true });
for (const name of [
  "XboxPlayer.exe",
  "LICENSE",
  "RUNTIME-LICENSES.md",
  "Microsoft.VCLibs.x64.14.00.appx",
  "egui.wgsl",
]) {
  copyFileSync(join(standard, name), join(kit, name));
}
copyFileSync(engine, join(kit, "whatever_engine.dll"));
for (const name of runtimeFiles) copyFileSync(join(runtime, name), join(kit, name));
for (const name of [
  "icudt77.dll",
  "icuin77.dll",
  "icuuc77.dll",
  "msvcp140.dll",
  "msvcp140_2.dll",
  "vcruntime140.dll",
  "vcruntime140_1.dll",
]) {
  copyFileSync(join(release, "jsc", name), join(kit, name));
}
writeFileSync(
  join(kit, "kit.json"),
  JSON.stringify({
    format: 2,
    script_vm: "xbox-jsc-trusted",
    fxc_archive: 1,
    engine_version: metadata.engine_version,
    vclibs_min_version: metadata.vclibs_min_version,
  }),
);
if (kitOnly) process.exit(0);
const project = resolve(projectArg);
const destination = resolve(outputArg!);
mkdirSync(dirname(destination), { recursive: true });
run(
  join(release, "wmod.exe"),
  "package",
  project,
  "--target",
  "xbox",
  "--script-vm",
  "jsc-trusted",
  "--runtime",
  kit,
  "--output",
  destination,
);
const built = JSON.parse(readFileSync(join(destination, "build.json"), "utf8"));
if (built.script_vm !== "xbox-jsc-trusted")
  throw Error("Rebuild release wmod with trusted Xbox kit support.");
console.log("Xbox trusted JavaScriptCore development package", destination);
