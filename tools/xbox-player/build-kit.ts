import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { appendFileSync, copyFileSync, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

if (process.platform !== "win32") throw Error("The Xbox player kit must be built on Windows.");
const root = resolve(import.meta.dir, "../..");
const output = join(root, "target/xbox-player");
const kit = join(output, "kit");
const framework = "Microsoft.VCLibs.x64.14.00.appx";
const files = ["XboxPlayer.exe", "whatever_engine.dll", "LICENSE", "RUNTIME-LICENSES.md", framework, "egui.wgsl"];
const inputs = [
  "Cargo.toml", "Cargo.lock", ".cargo/config.toml", "package.json", "LICENSE",
  "platform/Cargo.toml", "platform/src/**/*", "player/uwp/Cargo.toml", "player/uwp/src/**/*",
  "engine/Cargo.toml", "engine/src/**/*", "engine/resources/**/*",
  "orchestra/Cargo.toml", "orchestra/src/**/*",
  "script-vm/Cargo.toml", "script-vm/src/**/*", "runtime/dist/**/*",
  "player/uwp/*.{cpp,vcxproj,appxmanifest}", "player/uwp/Assets/*.png",
  "tools/xbox-player/*.{rs,ts}",
];
const digest = createHash("sha256");
for (const pattern of inputs) {
  for (const path of [...new Bun.Glob(pattern).scanSync({cwd: root, onlyFiles: true})].sort()) {
    digest.update(path).update("\0").update(createHash("sha256").update(readFileSync(join(root, path))).digest());
  }
}
const fingerprint = digest.digest("hex");
const marker = join(kit, "kit.json");
if (existsSync(marker) && JSON.parse(readFileSync(marker, "utf8")).fingerprint === fingerprint &&
    files.every(name => existsSync(join(kit, name)))) process.exit(0);
const vswhere = join(process.env["ProgramFiles(x86)"]!, "Microsoft Visual Studio/Installer/vswhere.exe");
const msbuild = process.env.MSBUILD_EXE_PATH || Bun.which("MSBuild.exe") ||
  spawnSync(vswhere, ["-latest", "-products", "*", "-requires", "Microsoft.Component.MSBuild",
    "-find", "MSBuild\\**\\Bin\\amd64\\MSBuild.exe"], {encoding:"utf8", windowsHide:true}).stdout?.trim().split(/\r?\n/)[0];
if (!msbuild) throw Error("Install Visual Studio with C++ UWP tools and the Windows 10.0.26100 SDK.");
const result = spawnSync(msbuild, [join(root, "player/uwp/XboxPlayer.vcxproj"), "/nologo", "/v:minimal",
  "/p:Platform=x64", "/p:Configuration=Release"], {cwd:root, stdio:"inherit", windowsHide:true});
if (result.status !== 0) throw Error("Xbox player compilation failed.", {cause:result.error});
const manifest = readFileSync(join(output, "bin/AppxManifest.xml"), "utf8");
const minVersion = manifest.match(/<PackageDependency\b[^>]*Name="Microsoft\.VCLibs\.140\.00"[^>]*MinVersion="([\d.]+)"/)?.[1];
const packageVersion = manifest.match(/<Identity\b[^>]*Version="([\d.]+)"/)?.[1];
if (!minVersion || !packageVersion) throw Error("Missing package or C++ framework version in the compiled manifest.");
mkdirSync(kit, {recursive:true});
const sources = [join(output,"bin/XboxPlayer.exe"), join(output,"cargo/target/x86_64-uwp-windows-msvc/release/whatever_xbox_player.dll"),
  join(root,"LICENSE"), join(root,"engine/resources/RUNTIME-LICENSES.md"),
  join(output, "packages", `XboxPlayer_${packageVersion}_x64_Test`, "Dependencies/x64",framework), join(output, "cargo/egui.wgsl")];
for (const [i, name] of files.entries()) copyFileSync(sources[i]!, join(kit, name));
const apache = readFileSync(join(output, "cargo/wgpu-hal/LICENSE.APACHE"), "utf8");
appendFileSync(join(kit, "RUNTIME-LICENSES.md"), `
## Xbox renderer

The kit includes the interface shader from [egui-wgpu](https://github.com/emilk/egui)
by Nils Hasenbanck, embotech and Emil Ernerfeldt. The Xbox player uses a private
copy of [wgpu-hal](https://github.com/gfx-rs/wgpu) with a shader-cache hook.
Both are distributed under the Apache License, Version 2.0.

${apache}
`);
writeFileSync(marker + ".tmp", JSON.stringify({format:1, engine_version:JSON.parse(readFileSync(join(root,"package.json"),"utf8")).version,
  vclibs_min_version:minVersion, fxc_archive:1, fingerprint}, null, 2));
renameSync(marker + ".tmp", marker);
