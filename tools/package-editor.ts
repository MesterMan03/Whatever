import { spawnSync } from "node:child_process";
import {
  cpSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  renameSync,
  writeFileSync,
  mkdtempSync,
  rmSync,
} from "node:fs";
import { join, resolve, dirname, basename, sep } from "node:path";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { text } from "node:stream/consumers";
import { checkVersions } from "./check-versions.ts";
import { webRuntimeFiles } from "./web-files.ts";
import { spawnCaptured } from "./process.ts";
import { collectNativeLibraries } from "./native-libraries.ts";
const releaseVersion = checkVersions();
const repository = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const option = (name: string, fallback?: string) => {
  const i = process.argv.indexOf(name);
  if (i < 0) return fallback;
  const value = process.argv[i + 1];
  if (!value || value.startsWith("--")) throw Error(name + " needs a value");
  return value;
};
const profile = option("--profile", "release")!;
if (!["debug", "release"].includes(profile)) throw Error("--profile must be release or debug");
const platform =
  process.platform === "win32" ? "windows" : process.platform === "darwin" ? "macos" : "linux";
const architecture = process.arch === "x64" ? "x86_64" : process.arch;
const output = resolve(
  option("--output", join(repository, "dist", `WhateverEditor-${platform}-${architecture}`))!,
);
if (existsSync(output)) throw Error("Output already exists; choose a new distribution directory.");
const extension = process.platform === "win32" ? ".exe" : "";
const binaries = join(repository, "target", profile);
const webPlayer = join(repository, "target", "web-player");
if (!existsSync(join(webPlayer, "version.txt")) ||
    readFileSync(join(webPlayer, "version.txt"), "utf8").trim() !== releaseVersion) {
  throw Error("Build the matching web player first with bun run build:web");
}
function run([command, ...args]: string[], cwd = repository, env = process.env) {
  if (!command) throw Error("Missing package command");
  const result = spawnSync(command, args, {
    cwd,
    env,
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
    timeout: 120000,
    windowsHide: true,
  });
  if (result.status !== 0)
    throw Error(`${command}: ${result.stdout ?? ""}${result.stderr ?? ""}`, {
      cause: result.error,
    });
  return result.stdout;
}
const wmod = join(binaries, "wmod" + extension);
const macApp = process.platform === "darwin" ? join(output, "Whatever Editor.app") : undefined;
const payload = macApp ? join(macApp, "Contents/Resources") : output;
const packageBinaries = macApp ? join(macApp, "Contents/MacOS") : join(payload, "bin");
for (const name of ["wmod", "Whatever", "whatever-launcher", "whatever-editor"]) {
  if (!existsSync(join(binaries, name + extension)))
    throw Error("Build the workspace first: missing " + name);
}
if (run([wmod, "--version"]).trim() !== `wmod ${releaseVersion}`)
  throw Error("wmod binary does not match the release version; rebuild the workspace.");
// CI builds both kits on a parallel runner. The relocated exports below
// check the engine version and VM selection in each kit on either path.
if (platform === "windows" && !process.argv.includes("--prebuilt-xbox")) {
  const kitBuild = spawnSync(process.execPath, [join(repository, "tools/xbox-player/package-jsc.ts"), "--kit-only"], {
    cwd: repository, stdio: "inherit", windowsHide: true,
  });
  if (kitBuild.status !== 0) throw Error("Could not prepare the Xbox runtime kit", {cause: kitBuild.error});
}
run([
  wmod,
  "runtime-kit",
  "--player",
  join(binaries, "Whatever" + extension),
  "--launcher",
  join(binaries, "whatever-launcher" + extension),
  "--source",
  repository,
  "--output",
  payload,
]);
if (macApp) renameSync(join(payload, "bin"), packageBinaries);
mkdirSync(join(payload, "web"), { recursive: true });
for (const name of [...webRuntimeFiles, "version.txt"]) {
  copyFileSync(join(webPlayer, name), join(payload, "web", name));
}
if (platform === "windows") {
  cpSync(join(repository, "target/xbox-player/kit"), join(payload, "resources/xbox-x64"), {recursive: true});
  cpSync(join(repository, "target/xbox-jsc/kit"), join(payload, "resources/xbox-x64-jsc"), {recursive: true});
  if (profile !== "release") {
    run(["powershell.exe", "-NoProfile", "-NonInteractive", "-File", "tools/setup-jsc.ps1",
      "-Destination", join(packageBinaries, "jsc")]);
  }
}
collectNativeLibraries(
  binaries,
  packageBinaries,
  ["whatever-editor", "wmod", "Whatever", "whatever-launcher"].map((name) => name + extension),
);
const dependencies = JSON.parse(
  readFileSync(join(packageBinaries, "native-libraries.json"), "utf8"),
);
if (macApp) {
  renameSync(join(packageBinaries, "native-libraries.json"), join(payload, "native-libraries.json"));
}
// Reuse the relocated, signed player closure. runtime-kit ignores editor-only dependencies.
if (process.argv.includes("--player-kit")) {
  run([wmod, "runtime-kit", "--player", join(packageBinaries, "Whatever" + extension),
    "--launcher", join(packageBinaries, "whatever-launcher" + extension), "--source", repository,
    "--output", join(repository, "dist", `WhateverPlayer-${platform}-${architecture}.zip`)]);
}
const launcherLibraries: string[] = dependencies.programs["whatever-launcher" + extension];
if (
  launcherLibraries.some((name) =>
    /^(?:lib)?(?:std-|whatever_)|^(?:vcruntime|msvcp|concrt)/i.test(name),
  )
) {
  throw Error("Build the self-contained game launcher with bun run build:native");
}
const archive = output + (platform === "linux" ? ".tar.gz" : ".zip");
if (macApp) {
  run(["sips", "-s", "format", "icns", "editor/windows/editor.ico", "--out", join(payload, "Editor.icns")]);
  writeFileSync(
    join(macApp, "Contents/Info.plist"),
    `<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>engine.whatever.editor</string><key>CFBundleIconFile</key><string>Editor.icns</string><key>CFBundleName</key><string>Whatever Editor</string><key>CFBundleExecutable</key><string>whatever-editor</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleVersion</key><string>${releaseVersion}</string><key>CFBundleShortVersionString</key><string>${releaseVersion}</string><key>LSMinimumSystemVersion</key><string>13.0</string><key>NSHighResolutionCapable</key><true/></dict></plist>`,
  );
  run(["bash", "tools/macos/sign-editor.sh", macApp, "--local"]);
  // Test the actual Finder download, including executable permissions.
  run(["ditto", "-c", "-k", "--sequesterRsrc", "--keepParent", macApp, archive]);
} else {
  writeFileSync(
    join(output, "README.txt"),
    `Whatever Editor portable distribution\n\nRun bin/whatever-editor${extension}. Keep bin/, mods/, resources/, web/ and sdk/ together.\nThe editor supplies all player, launcher and runtime files when building a game.\nNo JavaScript toolchain, Rust toolchain or source checkout is needed.\nLinux targets the build runner's glibc and uses the system graphics/display drivers.\n`,
  );
  writeFileSync(
    join(output, "distribution.json"),
    JSON.stringify(
      {
        format: 2,
        profile,
        platform,
        architecture,
        version: releaseVersion,
      },
      null,
      2,
    ),
  );
}
// Relocate away from both the source checkout and the build directory, then use only installed files.
const temporary = mkdtempSync(join(tmpdir(), "whatever-portable-"));
try {
  const relocated = join(temporary, "editor");
  if (macApp) {
    run(["ditto", "-x", "-k", archive, relocated]);
    run(["codesign", "--verify", "--deep", "--strict", join(relocated, basename(macApp))]);
  } else {
    cpSync(output, relocated, { recursive: true });
  }
  const installed =
    process.platform === "darwin"
      ? join(relocated, "Whatever Editor.app/Contents/MacOS")
      : join(relocated, "bin");
  const project = join(temporary, "game");
  const installedEnvironment = {
    ...process.env,
    PATH: "",
    WHATEVER_SCRIPT_VM: "",
    LD_LIBRARY_PATH: "",
    DYLD_LIBRARY_PATH: "",
  };
  run(
    [
      join(installed, "wmod" + extension),
      "project",
      "create",
      project,
      "--id",
      "portable_smoke",
      "--name",
      "Portable Smoke",
    ],
    temporary,
    installedEnvironment,
  );
  run(
    [join(installed, "whatever-editor" + extension), project, "--check"],
    temporary,
    installedEnvironment,
  );
  writeFileSync(
    join(project, "mods/core/scripts/index.ts"),
    'import {Engine} from "@whatever-engine/api"; Engine.on("init",()=>Engine.log("info","PORTABLE_EDITOR_SMOKE_READY"));',
  );
  const webBuild = join(temporary, "web-build");
  run([join(installed, "wmod" + extension), "package", project, "--target", "web", "--output", webBuild],
    temporary, installedEnvironment);
  if (!existsSync(join(webBuild, "site/index.html")) || !existsSync(join(webBuild, "site/game.bundle")) ||
      !existsSync(join(webBuild, "portable_smoke-web.zip"))) {
    throw Error("Portable web export did not include both the site and upload archive.");
  }
  const game = join(temporary, "build");
  if (platform === "windows") {
    const xbox = join(temporary, "xbox");
    run([join(installed, "wmod.exe"), "package", project, "--target", "xbox", "--output", xbox],
      temporary, installedEnvironment);
    const projectFile = join(project, "whatever.wproject");
    const original = readFileSync(projectFile, "utf8");
    const exported = join(xbox, "Layout/Game");
    if (original.includes('target = "xbox"') ||
        !readFileSync(join(exported, "mods/core/meta.toml"), "utf8").includes('id = "portable_smoke"') ||
        !existsSync(join(exported, "script-cache/core.wsc")) ||
        !existsSync(join(xbox, "Dependencies/Microsoft.VCLibs.x64.14.00.appx")))
      throw Error("Xbox export lost its project metadata, script cache or framework.");
    // Older projects can still supply the target for a headless editor export.
    writeFileSync(projectFile, original.replace("[build]", '[build]\ntarget = "xbox"\nencrypt_packs = true'));
    const editorBuild = spawnSync(join(installed, "whatever-editor.exe"),
      [project, "--export", xbox, "--password-stdin"], {
        cwd: temporary, env: installedEnvironment, windowsHide: true, encoding: "utf8",
        input: "portable test fixture\n", timeout: 120000,
      });
    if (editorBuild.status !== 0 || existsSync(join(exported, "script-cache")) ||
        !existsSync(join(exported, "packs/scripts.wpak")))
      throw Error("Protected editor export failed: " + editorBuild.stdout + editorBuild.stderr);
    if (existsSync(join(xbox, "Layout/JavaScriptCore.dll")) ||
        readFileSync(join(xbox, "Layout/AppxManifest.xml"), "utf8").includes("codeGeneration"))
      throw Error("QuickJS export unexpectedly requested code generation.");
    writeFileSync(projectFile, original.replace("[build]", '[build]\nscript_vm = "jsc-trusted"'));
    run([join(installed, "wmod.exe"), "package", project, "--target", "xbox", "--output", xbox],
      temporary, installedEnvironment);
    if (!existsSync(join(xbox, "Layout/JavaScriptCore.dll")) ||
        !readFileSync(join(xbox, "Layout/AppxManifest.xml"), "utf8").includes("codeGeneration") ||
        !readFileSync(join(exported, "script-cache/core.wsc")).includes("System.register("))
      throw Error("Xbox JSC export is missing its runtime, capability or System.register cache.");
    run([join(installed, "whatever-editor.exe"), project, "--export", game],
      temporary, installedEnvironment);
    if (!existsSync(join(game, "bin/jsc/JavaScriptCore.dll")) ||
        JSON.parse(readFileSync(join(game,"build.json"),"utf8")).script_vm !== "jsc-trusted")
      throw Error("Editor did not package the selected JavaScriptCore runtime.");
    await smokeGame("JavaScriptCore (native)");
    writeFileSync(projectFile, original);
  }
  run(
    [join(installed, "wmod" + extension), "package", project, "--output", game],
    temporary,
    installedEnvironment,
  );
  if (macApp && !existsSync(join(game, "Game.xcodeproj/project.pbxproj")))
    throw Error("The installed Mac editor failed to export an Xcode project");
  if (process.platform === "win32" && !existsSync(join(game, "bin/vcruntime140.dll")))
    throw Error("Player is missing its bundled MSVC runtime");
  if (existsSync(join(game, "bin/jsc")))
    throw Error("QuickJS rebuild retained the JavaScriptCore payload.");
  await smokeGame("QuickJS (Wasm)");
  async function smokeGame(runtime: string) {
    const child = spawnCaptured([join(game, "Portable Smoke" + extension), "--mode", "server"], {
      cwd: temporary,
      env: {
        ...installedEnvironment,
        DISPLAY: "",
        WAYLAND_DISPLAY: "",
        RUST_LOG: "whatever_engine=info",
      },
    });
    const watchdog = setTimeout(() => {
      if (process.platform === "win32")
        spawnSync("taskkill.exe", ["/PID", String(child.pid), "/T", "/F"], {
          stdio: "ignore",
          windowsHide: true,
        });
      else {
        spawnSync("pkill", ["-TERM", "-P", String(child.pid)], {
          stdio: "ignore",
        });
        child.kill();
      }
    }, 20000);
    let stdout = "";
    let ready = false;
    const read = (async () => {
      for await (const chunk of child.stdout) {
        stdout += new TextDecoder().decode(chunk);
        if (!ready && stdout.includes("PORTABLE_EDITOR_SMOKE_READY")) {
          ready = true;
          child.stdin.write("quit\n");
        }
      }
    })();
    const [code, stderr] = await Promise.all([child.exited, text(child.stderr), read]).finally(() =>
      clearTimeout(watchdog),
    );
    if (code !== 0 || !ready || !stdout.includes("Script runtime: " + runtime))
      throw Error(`Portable ${runtime} smoke failed (${code}): ${stdout}\n${stderr}`);
  }
  console.log(
    "Relocated editor, project creation, validation, game build and branded launcher passed.",
  );
} finally {
  if (!resolve(temporary).startsWith(resolve(tmpdir()) + sep))
    throw Error("Unexpected smoke directory");
  rmSync(temporary, { recursive: true, force: true, maxRetries: 30, retryDelay: 100 });
}
if (!macApp) {
  // Git Bash can put GNU tar ahead of Windows bsdtar. GNU tar interprets a drive
  // letter in an absolute archive path as a remote host.
  const tar =
    process.platform === "win32"
      ? join(process.env.SystemRoot || "C:/Windows", "System32/tar.exe")
      : "tar";
  run(
    process.platform === "win32"
      ? [tar, "-a", "-c", "-f", archive, "-C", dirname(output), basename(output)]
      : [tar, "-czf", archive, "-C", dirname(output), basename(output)],
  );
}
console.log("Packaged " + archive);
