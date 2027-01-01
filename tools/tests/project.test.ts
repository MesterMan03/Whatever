import { text } from "node:stream/consumers";
import { spawnCaptured } from "../process.ts";
import { collectNativeLibraries } from "../native-libraries.ts";
import { nativeBinary } from "./native.ts";
import { expect, test } from "bun:test";
import { cpSync, existsSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repository = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const extension = process.platform === "win32" ? ".exe" : "";
const binary = nativeBinary;
for (const name of ["wmod", "Whatever", "whatever-launcher"]) {
  if (!existsSync(binary(name))) throw new Error("Run bun run build:native before test:project");
}
async function wmod(args: string[], success = true, executable=binary("wmod"), password?: string) {
  const child = spawnCaptured([executable, ...args]);
  if (password !== undefined) child.stdin.end(password + "\n");
  const [stdout, stderr, code] = await Promise.all([text(child.stdout), text(child.stderr), child.exited]);
  if (success && code !== 0) throw new Error(stdout + stderr);
  return { stdout, stderr, code };
}

// The source editor shares a DLL directory with the player. A player-only
// Cargo feature change used to try to replace the running editor's VM DLL.
test.skipIf(process.platform !== "win32" || process.env.WHATEVER_TEST_PROFILE !== "release")(
  "Windows source editor can export JSC while its own VM DLL is loaded",
  async () => {
    const directory = mkdtempSync(join(tmpdir(), "whatever-source-jsc-"));
    try {
      const project = join(directory, "source");
      const output = join(directory, "game");
      await wmod(["project", "create", project, "--id", "jsc_export", "--name", "JSC Export"]);
      const file = join(project, "whatever.wproject");
      writeFileSync(file, readFileSync(file, "utf8").replace("[build]", '[build]\nscript_vm = "jsc-trusted"'));
      const child = spawnCaptured([binary("whatever-editor"), project, "--export", output], {
        env: { ...process.env, RUST_LOG: "info" },
      });
      const [stdout, stderr, status] = await Promise.all([text(child.stdout), text(child.stderr), child.exited]);
      if (status !== 0) throw Error(stdout + stderr);
      expect(existsSync(join(output, "bin/jsc/JavaScriptCore.dll"))).toBe(true);
      expect(JSON.parse(readFileSync(join(output, "build.json"), "utf8")).script_vm).toBe("jsc-trusted");
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  },
  180_000,
);

test("CLI scaffolding, editor validation, branded deployment and relocated scene runtime share one project format", async () => {
  const directory = mkdtempSync(join(tmpdir(), "whatever-deployment-"));
  let player: ReturnType<typeof spawnCaptured> | undefined;
  try {
    const gameEnv = { ...process.env, WHATEVER_BACKGROUND_TEST: "1", WHATEVER_TEST_STORAGE: join(directory, "storage") };
    const kit = join(directory, "kit");
    await wmod(["runtime-kit", "--player", binary("Whatever"), "--launcher", binary("whatever-launcher"), "--source",repository,"--output",kit]);
    const kitLibraries = JSON.parse(readFileSync(join(kit, "bin/native-libraries.json"), "utf8"));
    collectNativeLibraries(dirname(binary("Whatever")), join(kit, "bin"), ["wmod", "whatever-editor", "Whatever", "whatever-launcher"].map(name => name + extension));
    const installedWmod=join(kit,"bin/wmod"+extension);
    const project = join(directory, "source");
    await wmod(["project", "create", project, "--id", "packaged_fixture", "--name", "Branded Fixture"],true,installedWmod);
    await wmod(["mod","create",join(project,"mods/dev_tools"),"--id","dev_tools","--project",project,"--no-scripts"],true,installedWmod);
    writeFileSync(join(project,"whatever.wproject"),readFileSync(join(project,"whatever.wproject"),"utf8").replace("exclude_mods = []",'exclude_mods = ["dev_tools"]'));
    const mod = join(project, "mods/core");
    expect(existsSync(join(mod, "scenes/main.wscene"))).toBe(true);
    expect(existsSync(join(project, "tsconfig.json"))).toBe(true);
    expect(existsSync(join(project, ".whatever/tsconfig.sdk.json"))).toBe(true);
    expect(existsSync(join(mod, "types/whatever-engine.d.ts"))).toBe(false);
    const source = `import { Component, Engine, Scene } from "@whatever-engine/api";
export class GameCounter extends Component { static readonly type = "core:GameCounter"; value = 0; }
Engine.on("init", ({buildNumber}) => {
  if (typeof buildNumber !== "number") throw Error("missing build number");
  const scene = Scene.loadScene("core://main");
  if (Engine.mode !== "server" || scene.entityCount !== 2 || !scene.get("camera").id) throw Error("packaged scene mismatch");
  Engine.log("info", "PACKAGED_SCENE_READY");
});`;
    writeFileSync(join(mod, "scripts/index.ts"), source);
    mkdirSync(join(mod,"node_modules")); writeFileSync(join(mod,"node_modules/private.txt"), "development only");
    await wmod(["project", "check", project],true,installedWmod);
    const before = readFileSync(join(project,"whatever.wproject"),"utf8");
    expect((await wmod(["project","add",project,mod],false,installedWmod)).code).not.toBe(0);
    expect(readFileSync(join(project,"whatever.wproject"),"utf8")).toBe(before);
    const output = join(directory,"game");
    mkdirSync(output);
    // An installed editor/CLI locates its own support payload; no runtime directory is supplied.
    const invalidVm = await wmod(["package", project, "--script-vm", "unknown", "--output", output], false, installedWmod);
    expect(invalidVm.code).not.toBe(0);
    expect(invalidVm.stderr + invalidVm.stdout).toContain("unknown script VM");
    await wmod(["package", project, "--output", output],true,installedWmod);
    expect(JSON.parse(readFileSync(join(output, "build.json"), "utf8")).script_vm).toBe("wasm");
    expect(existsSync(join(output, "bin/jsc"))).toBe(false);
    expect(existsSync(join(output,"Branded Fixture"+extension))).toBe(true);
    expect(existsSync(join(output,"bin/Whatever"+extension))).toBe(true);
    expect(existsSync(join(output,"bin/native-libraries.json"))).toBe(true);
    if (process.platform === "win32") {
      expect(existsSync(join(kit, "bin/whatever-explorer.dll"))).toBe(true);
      expect(kitLibraries.player).not.toContain("whatever-explorer.dll");
    }
    for (const name of ["whatever-explorer.dll", "whatever_steam.dll", "steam_api64.dll", "libwhatever_steam.so", "libsteam_api.so"]) {
      expect(existsSync(join(output, "bin", name))).toBe(false);
    }
    if (process.arch === "x64" && ["win32", "linux"].includes(process.platform)) {
      const windows = process.platform === "win32";
      const plugin = windows ? "whatever_steam.dll" : "libwhatever_steam.so";
      const library = windows ? "steam_api64.dll" : "libsteam_api.so";
      const editorLibraries = JSON.parse(readFileSync(join(kit, "bin/native-libraries.json"), "utf8"));
      for (const manifest of [kitLibraries, editorLibraries]) {
        expect(manifest.extensions).toContain(plugin);
        expect(manifest.player).not.toContain(plugin);
      }
      const sdk = join(directory, "sdk");
      const libs = join(sdk, "redistributable_bin", windows ? "win64" : "linux64");
      mkdirSync(libs, { recursive: true });
      writeFileSync(join(libs, library), "test redistributable");
      writeFileSync(join(libs, "steam_appid.txt"), "480");
      const steam = join(directory, "steam-game");
      writeFileSync(join(project, "whatever.wproject"), before +
        `
[platform.steam]
app_id = 480
[platform.steam.achievements]
win = "ACH_WIN"
[platform.ios]
game_center = true
[platform.ios.achievements]
win = "runner.win"
`);
      const child = spawnCaptured([installedWmod, "package", project, "--output", steam], {
        env: { ...process.env, STEAM_SDK_LOCATION: sdk, WHATEVER_STEAM_SDK_ZIP: undefined },
      });
      const [logs, errors, result] = await Promise.all([text(child.stdout), text(child.stderr), child.exited]);
      if (result !== 0) throw Error(logs + errors);
      const closure = JSON.parse(readFileSync(join(steam, "bin/native-libraries.json"), "utf8")).player;
      expect(closure).toContain(plugin);
      expect(closure).toContain(library);
      expect(readFileSync(join(steam, "bin", library), "utf8")).toBe("test redistributable");
      expect(readFileSync(join(steam,"steam_appid.txt"),"utf8").trim()).toBe("480");
      expect(existsSync(join(steam, "bin/steam_appid.txt"))).toBe(false);
      const steamProject = readFileSync(join(steam, "packs/manifest.json"), "utf8");
      expect(JSON.parse(steamProject).runtime.platform.steam.achievements).toBeDefined();
      expect(steamProject).toContain("ACH_WIN");
      expect(JSON.parse(steamProject).runtime.platform.apple).toBeUndefined();
      expect(steamProject).not.toContain("runner.win");
      writeFileSync(join(project, "whatever.wproject"), before);
    }
    expect(existsSync(join(output,"mods/packaged_fixture/node_modules"))).toBe(false);
    expect(existsSync(join(output, "packs/scripts.wpak"))).toBe(true);
    expect(existsSync(join(output, "packs/scenes.wpak"))).toBe(true);
    expect(existsSync(join(output, "mods/core/scripts/index.ts"))).toBe(false);
    expect(existsSync(join(output, "mods/core/scenes/main.wscene"))).toBe(false);
    expect(existsSync(join(output,"branding/icon.png"))).toBe(true);
    expect(existsSync(join(output,"mods/dev_tools"))).toBe(false);
    expect(existsSync(join(output, "mods/core/meta.toml"))).toBe(false);
    expect(readFileSync(join(output, "mods/core/mod.toml"), "utf8")).toBe(readFileSync(join(mod, "mod.toml"), "utf8"));
    expect(existsSync(join(output, "whatever.wproject"))).toBe(false);
    const exported = JSON.parse(readFileSync(join(output, "packs/manifest.json"), "utf8"));
    expect(exported.runtime.build_number).toBe(JSON.parse(readFileSync(join(output, "build.json"), "utf8")).build_number);
    expect(exported.runtime.mods).toBeUndefined();
    if(process.platform==="win32") {
      const executable=join(output,"Branded Fixture.exe").replaceAll("'","''");
      const info=spawnCaptured(["powershell","-NoProfile","-Command",`[System.Diagnostics.FileVersionInfo]::GetVersionInfo('${executable}').FileDescription`]);
      expect((await text(info.stdout)).trim()).toBe("Branded Fixture");
      expect(await info.exited).toBe(0);
    }
    const unrelated=join(directory,"other-files");mkdirSync(unrelated);writeFileSync(join(unrelated,"keep.txt"),"keep");
    expect((await wmod(["package",project,"--output",unrelated],false,installedWmod)).code).not.toBe(0);
    expect(readFileSync(join(unrelated,"keep.txt"),"utf8")).toBe("keep");
    // Rebuilding a managed output replaces the previous build safely.
    writeFileSync(join(project, "whatever.wproject"), before.replace("[build]", '[build]\nscript_vm = "jsc-trusted"'));
    await wmod(["package", project, "--script-vm", "wasm", "--output", output], true, installedWmod);
    expect(readFileSync(join(project, "whatever.wproject"), "utf8")).toContain('script_vm = "jsc-trusted"');
    expect(JSON.parse(readFileSync(join(output, "bin/native-libraries.json"), "utf8")).script_vm).toBe("wasm");
    writeFileSync(join(project, "whatever.wproject"), before);
    await wmod(["project","check",output],true,installedWmod);
    const editor = spawnCaptured([join(kit,"bin/whatever-editor"+extension), output, "--check"]);
    const [editorOutput, editorError, editorCode] = await Promise.all([
      text(editor.stdout), text(editor.stderr), editor.exited,
    ]);
    if (editorCode !== 0) throw Error(editorOutput + editorError);
    writeFileSync(join(mod,"scripts/index.ts"),'throw Error("source must not run after packaging")');
    // A stray or damaged editor file cannot override game startup.
    writeFileSync(join(output, "whatever.wproject"), "broken [");
    const launcher = join(output,"Branded Fixture"+extension);
    player = spawnCaptured([launcher,"--mode","server"], {cwd:directory,env:{...gameEnv,PATH:"",LD_LIBRARY_PATH:"",DYLD_LIBRARY_PATH:"",WHATEVER_SCRIPT_VM:"jsc-trusted",RUST_LOG:"whatever_engine=info"},timeout:15000});
    const active = player;
    let stdout = ""; let stopped = false;
    const read = (async () => {
      for await (const bytes of active.stdout) {
        stdout += new TextDecoder().decode(bytes);
        if (!stopped && stdout.includes("PACKAGED_SCENE_READY")) { stopped = true; active.stdin.write("quit\n"); }
      }
    })();
    const [stderr,code] = await Promise.all([text(active.stderr),active.exited,read]);
    if (code !== 0) throw Error(stdout+stderr);
    expect(stdout).toContain("PACKAGED_SCENE_READY");
    expect(stdout).toContain("Script runtime: QuickJS (Wasm)");
    expect(stdout).not.toContain("source must not run");
    const invalid = spawnCaptured([launcher,"--mode","bad"],{cwd:directory});
    await Promise.all([text(invalid.stdout),text(invalid.stderr)]);
    expect(await invalid.exited).not.toBe(0);
    // Rebuild using the same tooling the installed editor uses. The password only travels via stdin.
    writeFileSync(join(mod, "scripts/index.ts"), source);
    const pass = "test-only spaced passphrase";
    const protectedDir = join(directory, "private-game");
    await wmod(["package", project, "--output", protectedDir, "--encrypt", "--password-stdin"], true, installedWmod, pass);
    const archive = join(protectedDir, "packs/scripts.wpak");
    const bytes = readFileSync(archive);
    expect(bytes.readUInt32LE(4)).toBe(2);
    expect(bytes.includes(Buffer.from("scripts/index.ts"))).toBe(false);
    expect(existsSync(join(protectedDir, "whatever.wproject"))).toBe(false);
    expect(readFileSync(join(protectedDir, "packs/manifest.json"), "utf8")).not.toContain(pass);
    for (const guess of ["", "incorrect"]) {
      const wrong = spawnCaptured([join(protectedDir, "Branded Fixture" + extension), "--mode", "server", "--password-stdin"], {env: gameEnv, timeout: 10000});
      wrong.stdin.end(guess + "\n");
      const [out, err, status] = await Promise.all([text(wrong.stdout), text(wrong.stderr), wrong.exited]);
      expect(status).not.toBe(0);
      expect(out + err).not.toContain("PACKAGED_SCENE_READY");
      expect(err).toContain("password");
    }
    player = spawnCaptured([join(protectedDir, "Branded Fixture" + extension), "--mode", "server", "--password-stdin"], {
      cwd: directory, timeout: 15000, env: {...gameEnv, RUST_LOG:"whatever_engine=info"}
    });
    const unlocked = player;
    unlocked.stdin.write(pass + "\n");
    let ready = "";
    const running = (async () => {
      for await (const chunk of unlocked.stdout) {
        ready += chunk.toString();
        if (ready.includes("PACKAGED_SCENE_READY") && !unlocked.stdin.writableEnded) unlocked.stdin.end("quit\n");
      }
    })();
    const [err, status] = await Promise.all([text(unlocked.stderr), unlocked.exited, running]);
    if (status !== 0) throw Error(err + ready);
    expect(ready).toContain("PACKAGED_SCENE_READY");
    expect(err + ready).not.toContain(pass);

  } finally {
    if (player?.exitCode === null) { player.kill(); await player.exited; }
    rmSync(directory,{recursive:true,force:true});
  }
}, 180000);

test("WPAK routes files by owner, keeps overrides loose, and reconstructs an editable game", async () => {
  const directory = mkdtempSync(join(tmpdir(), "whatever-wpak-"));
  try {
    const source = join(directory, "source");
    const put = (path: string, value: string) => {
      const file = join(source, path);
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, value);
    };
    cpSync(join(repository, "games/physics_demo/mods/core"), join(source, "mods/core"), { recursive: true });
    put("whatever.wproject", 'schema_version=2\nmods=["mods/core","mods/cars","mods/loose"]');
    put("mods/cars/mod.toml", `[mod]
id="cars"
name="Cars"
version="1.0.0"
[packing]
[[packing.rules]]
include=["assets/garage/**"]
pack="garage"
[[packing.rules]]
include=["assets/editable/**"]
pack=false
`);
    put("mods/loose/mod.toml", '[mod]\nid="loose"\nname="Loose"\nversion="1.0.0"\n[packing]\nmode="none"');
    const inputs = [
      "mods/core/assets/shared.obj",
      "mods/cars/assets/shared.obj",
      "mods/cars/assets/garage/car.PNG",
      "mods/cars/assets/horn.ogg",
      "mods/cars/assets/editable/live.png",
      "mods/cars/assets/unknown.bin",
      "mods/loose/assets/free.obj",
    ];
    for (const file of inputs) put(file, file);
    const plan = (await wmod(["pak", "plan", source])).stdout;
    expect(plan).toContain("cars/assets/garage/car.PNG\tgarage.wpak");
    expect(plan).toContain("cars/assets/editable/live.png\tloose");
    const built = join(source, "build");
    await wmod(["pak", "pack", source, "--output", built]);
    const archive = join(built, "packs/models.wpak");
    for (const pack of ["scripts", "audio", "models", "scenes", "misc", "garage"]) {
      expect(existsSync(join(built, "packs", pack + ".wpak"))).toBe(true);
    }
    expect((await wmod(["pak", "mods", archive])).stdout.trim().split(/\r?\n/)).toEqual(["cars", "core"]);
    expect((await wmod(["pak", "info", archive])).stdout).toContain("WPAK v1");
    expect((await wmod(["pak", "list", archive, "--mod", "cars"])).stdout.trim()).toBe("cars/assets/shared.obj\t" + inputs[1].length);
    await wmod(["pak", "verify", archive]);
    const extracted = join(directory, "extracted");
    await wmod(["pak", "extract", archive, "--mod", "cars", "--output", extracted]);
    expect(readFileSync(join(extracted, "cars/assets/shared.obj"), "utf8")).toBe(inputs[1]);
    expect(existsSync(join(extracted, "core"))).toBe(false);
    const editable = join(directory, "editable");
    await wmod(["pak", "unpack", built, "--output", editable]);
    await wmod(["project", "check", editable]);
    for (const file of inputs) {
      expect(readFileSync(join(editable, file), "utf8")).toBe(file);
      expect(readFileSync(join(source, file), "utf8")).toBe(file);
      expect(existsSync(join(built, file))).toBe(file.includes("/editable/") || file.startsWith("mods/loose/"));
    }
    const locked = join(directory, "protected-content");
    const pass = "fixture for protected content";
    await wmod(["pak", "pack", source, "--encrypt", "--password-stdin", "--output", locked], true, binary("wmod"), pass);
    for (const file of inputs) expect(existsSync(join(locked, file))).toBe(false);
    const lockedArchive = join(locked, "packs/models.wpak");
    expect((await wmod(["pak", "info", lockedArchive, "--password-stdin"], true, binary("wmod"), pass)).stdout).toContain("v2 (encrypted)");
    const recovered = join(directory, "unlocked");
    expect((await wmod(["pak", "unpack", locked, "--output", recovered, "--password-stdin"], false, binary("wmod"), "wrong")).code).not.toBe(0);
    expect(existsSync(recovered)).toBe(false);
    await wmod(["pak", "unpack", locked, "--output", recovered, "--password-stdin"], true, binary("wmod"), pass);
    for (const file of inputs) expect(readFileSync(join(recovered, file), "utf8")).toBe(file);
    // A mixed catalog still detects protected archives without a project protection flag.
    const projectPath = join(locked, "whatever.wproject");
    writeFileSync(projectPath, readFileSync(projectPath, "utf8").replace("encrypt_packs = true", "encrypt_packs = false"));
    const manifestPath = join(locked, "packs/manifest.json");
    const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
    manifest.packs.audio = JSON.parse(readFileSync(join(built, "packs/manifest.json"), "utf8")).packs.audio;
    cpSync(join(built, "packs/audio.wpak"), join(locked, "packs/audio.wpak"));
    writeFileSync(manifestPath, JSON.stringify(manifest));
    await wmod(["project", "check", locked, "--password-stdin"], true, binary("wmod"), pass);

    rmSync(archive);
    const missing = await wmod(["project", "check", built], false);
    expect(missing.code).not.toBe(0);
    expect(missing.stderr).toContain("models.wpak");
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}, 60000);

test("macOS standalone, Steam and App Store generate Xcode projects with one shared counter", async () => {
  const temp = mkdtempSync(join(tmpdir(), "whatever-mac-"));
  try {
    const project = join(temp, "project");
    const kit = join(temp, "kit");
    await wmod(["project", "create", project, "--id", "mac_fixture", "--name", "Mac Fixture"]);
    const file = join(project, "whatever.wproject");
    // Keep this fixture in the legacy format to cover projects saved before 0.16.4.
    writeFileSync(file, "# Keep my notes\n" + readFileSync(file, "utf8") +
      '\n[platform]\nsteam_app_id = 480\nmacos_bundle_id = "org.example.game"\ngame_center = true\nios_uses_non_exempt_encryption = false\n[platform.achievements.win]\ngame_center = "mac.win"\n');
    mkdirSync(join(kit, "bin"), { recursive: true });
    for (const name of ["bin/Whatever", "bin/whatever-launcher", "bin/libwhatever_steam.dylib", "LICENSE"]) {
      writeFileSync(join(kit, name), "fixture");
    }
    writeFileSync(join(kit, "bin/native-libraries.json"), '{"format":1,"player":[]}');
    const version = JSON.parse(readFileSync(join(repository, "package.json"), "utf8")).version;
    writeFileSync(join(kit, "distribution.json"), JSON.stringify({
      format: 2, version, platform: "macos", architecture: "arm64",
    }));
    const sdk = join(temp, "sdk");
    const redist = join(sdk, "redistributable_bin/osx");
    mkdirSync(redist, { recursive: true });
    writeFileSync(join(redist, "libsteam_api.dylib"), "redistributable");
    let number = 0;
    for (const sub of ["standalone", "steam", "app-store"]) {
      const out = join(temp, sub);
      const vm = sub === "steam" ? "wasm" : "jsc-trusted";
      const child = spawnCaptured([binary("wmod"), "package", project, "--target", "macos", "--script-vm", vm,
        "--sub-platform", sub, "--runtime", kit, "--output", out], {
        env: { ...process.env, WHATEVER_STEAM_SDK_ZIP: sdk },
      });
      const [stdout, stderr, status] = await Promise.all([text(child.stdout), text(child.stderr), child.exited]);
      if (status !== 0) throw Error(stdout + stderr);
      const metadata = JSON.parse(readFileSync(join(out, "build.json"), "utf8"));
      expect(metadata.build_number).toBe(++number);
      expect(metadata.sub_platform).toBe(sub);
      const game = readFileSync(join(out, "packs/manifest.json"), "utf8");
      const store = sub === "app-store";
      const xcode = readFileSync(join(out, "Game.xcodeproj/project.pbxproj"), "utf8");
      const entitlements = readFileSync(join(out, "Game.entitlements"), "utf8");
      const plist = readFileSync(join(out, "Info.plist"), "utf8");
      expect(xcode).toContain("org.example.game");
      expect(xcode).toContain("ENABLE_HARDENED_RUNTIME = YES");
      expect(xcode).not.toContain("--timestamp=none");
      expect(xcode.includes("GameKit")).toBe(store);
      expect(xcode.includes("libWhateverGameCenter")).toBe(store);
      expect(entitlements.includes("com.apple.security.app-sandbox")).toBe(store);
      for (const flag of ["disable-library-validation", "allow-dyld-environment-variables"]) {
        const key = `com.apple.security.cs.${flag}`;
        if (sub === "steam") expect(entitlements).toContain(`<key>${key}</key><true/>`);
        else expect(entitlements).not.toContain(key);
      }
      expect(entitlements.includes("com.apple.developer.game-center")).toBe(store);
      expect(plist).toContain(`<key>CFBundleVersion</key><string>${number}</string>`);
      expect(plist.includes("ITSAppUsesNonExemptEncryption")).toBe(store);
      expect(Boolean(JSON.parse(game).runtime.platform.apple)).toBe(store);
      expect(game.includes("game_center")).toBe(store);
      expect(game.includes("mac.win")).toBe(store);
      expect(Boolean(JSON.parse(game).runtime.platform.steam)).toBe(sub === "steam");
      expect(existsSync(join(out, "GameCenter.swift"))).toBe(store);
      if (store) {
        expect(plist).toContain("<key>ITSAppUsesNonExemptEncryption</key><false/>");
        expect(readFileSync(join(out, "GameCenter.swift"), "utf8")).toContain("public func startGameCenter");
      }
      expect(existsSync(join(out, "steam_appid.txt"))).toBe(sub === "steam");
      const manifest = JSON.parse(readFileSync(join(out, "bin/native-libraries.json"), "utf8"));
      expect(metadata.script_vm).toBe(vm);
      expect(manifest.script_vm).toBe(vm);
      expect(manifest.jsc).toBeUndefined();
      expect(existsSync(join(out, "bin/jsc"))).toBe(false);
      expect(existsSync(join(out, "bin/libsteam_api.dylib"))).toBe(sub === "steam");
      expect(existsSync(join(out, "bin/libwhatever_steam.dylib"))).toBe(sub === "steam");
    }
    expect(readFileSync(file, "utf8")).toContain("# Keep my notes");
    expect(readFileSync(file, "utf8")).toContain("macos-aarch64 = 3");
    const old = await wmod(["package", project, "--target", "macos", "--sub-platform", "xcode",
      "--runtime", kit, "--output", join(temp, "obsolete")], false);
    expect(old.code).not.toBe(0);
    expect(old.stdout + old.stderr).toContain("Unsupported sub-platform");
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}, 60000);

test("saving a legacy project splits platform IDs and preserves build numbers", async () => {
  const temp = mkdtempSync(join(tmpdir(), "whatever-platforms-"));
  try {
    const project = join(temp, "project");
    await wmod(["project", "create", project, "--id", "legacy", "--name", "Legacy"]);
    const file = join(project, "whatever.wproject");
    writeFileSync(file, readFileSync(file, "utf8") + `
[platform]
steam_app_id = 480
game_center = true
ios_bundle_id = "com.example.runner"
ios_build_number = 3
ios_uses_non_exempt_encryption = false
macos_bundle_id = "com.example.mac"
[platform.achievements.win]
steam = "ACH_WIN"
game_center = "runner.win"
[platform.android]
label = "Run"
[build.numbers]
ios-aarch64 = 6
windows-x86_64 = 1
`);
    await wmod(["mod", "create", join(project, "mods", "bonus"), "--id", "bonus", "--project", project]);
    const saved = Bun.TOML.parse(readFileSync(file, "utf8"));
    expect(saved.platform).toEqual({
      steam: { app_id: 480, achievements: { win: "ACH_WIN" } },
      apple: {
        bundle_id: "com.example.runner",
        uses_non_exempt_encryption: false,
        game_center: true,
        achievements: { win: "runner.win" },
      },
      macos: { bundle_id: "com.example.mac" },
      android: { label: "Run" },
    });
    expect(saved.build).toMatchObject({ numbers: { "ios-aarch64": 6, "windows-x86_64": 1 } });
    await wmod(["project", "check", project]);
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}, 60000);

test("iPhone export requires an exact local kit and keeps resources separate from the app executable", async () => {
  const temp = mkdtempSync(join(tmpdir(), "whatever-iphone-"));
  try {
    const project = join(temp, "project");
    const kit = join(temp, "kit");
    const output = join(temp, "export");
    const args = ["package", project, "--target", "ios", "--runtime", kit, "--output", output];
    await wmod(["project", "create", project, "--id", "ios_fixture", "--name", "A & B"]);
    mkdirSync(kit);
    const version = JSON.parse(readFileSync(join(repository, "package.json"), "utf8")).version;
    const metadata = (v: string) => writeFileSync(join(kit, "distribution.json"),
      JSON.stringify({ format: 2, version: v, platform: "ios", architecture: "arm64" }));
    writeFileSync(join(kit, "libwhatever_mobile.a"), "fixture");
    metadata("0.0.0");
    const mismatch = await wmod(args, false);
    expect(mismatch.code).not.toBe(0);
    expect(mismatch.stderr + mismatch.stdout).toContain("player kit version mismatch");
    expect(existsSync(output)).toBe(false);
    metadata(version);
    await wmod(args);
    expect(readFileSync(join(output, "libwhatever_mobile.a"), "utf8")).toBe("fixture");
    const plist = readFileSync(join(output, "Info.plist"), "utf8");
    const xcode = readFileSync(join(output, "Game.xcodeproj/project.pbxproj"), "utf8");
    const host = readFileSync(join(output, "Game.swift"), "utf8");
    expect(plist).toContain("A &amp; B");
    expect(plist).toContain("<key>UIApplicationSceneManifest</key>");
    expect(plist).toContain("<key>UIApplicationSupportsMultipleScenes</key><false/>");
    expect(plist).toContain("<key>UIWindowSceneSessionRoleApplication</key>");
    expect(plist).toContain("<key>UISceneClassName</key><string>UIWindowScene</string>");
    expect(plist).toContain("<key>UISceneDelegateClassName</key><string>GameSceneDelegate</string>");
    expect(plist).not.toContain("UIRequiresFullScreen");
    expect(xcode).toContain("path = GameData;");
    expect(xcode.match(/IPHONEOS_DEPLOYMENT_TARGET = 27\.0;/g)).toHaveLength(2);
    expect(host).toContain('"GameData"');
    expect(host).toContain("@objc(GameSceneDelegate)");
    expect(host).toContain("UIWindow(windowScene: scene)");
    expect(host).toContain("whatever_ios_attach(");
    expect(host).toContain("CADisplayLink");
    expect(plist).toContain("NSLocalNetworkUsageDescription");
    expect(plist).not.toContain("ITSAppUsesNonExemptEncryption");
    expect(plist).toContain("<key>CFBundleVersion</key><string>1</string>");
    for (const framework of ["Network", "Security", "CryptoKit", "AVFAudio"]) {
      expect(xcode).toContain("-framework " + framework);
    }
    for (const symbol of ["AVAudioSourceNode", "whatever_ios_mix", "GameAudio.shared.resume()",
      "GameAudio.shared.pause()", "NWMultiplexGroup", "options.isDatagram = true",
      "group.setReceiveHandler", "SecTrustEvaluateWithError",
      "whatever_quic_verify", "whatever_sha_finish"]) {
      expect(host).toContain(symbol);
    }
    expect(xcode).toContain("SWIFT_OBJC_BRIDGING_HEADER = GameBridge.h");
    expect(plist).toContain("<key>LSSupportsGameMode</key><true/>");
    expect(JSON.parse(readFileSync(join(output, "native-libraries.json"),"utf8")).script_vm).toBe("wasm");
    expect(host).not.toContain("sharedApplication.keyWindow");
    expect(existsSync(join(output, "GameData/packs/scripts.wpak"))).toBe(true);
    expect(existsSync(join(output, "Game"))).toBe(false);
    expect(existsSync(join(output, "build-player.sh"))).toBe(false);
    expect(xcode).not.toContain("-framework GameKit");
    expect(host).not.toContain("GKLocalPlayer");
    expect(existsSync(join(output, "Game.entitlements"))).toBe(false);
    const manifest = join(project, "whatever.wproject");
    writeFileSync(manifest, readFileSync(manifest, "utf8") + `
[platform.ios]
build_number = 3
game_center = true
bundle_id = "com.example.runner"
label = "Test & Go"
uses_non_exempt_encryption = false
[platform.ios.achievements]
win = "runner.win"
[platform.ios.leaderboards]
lap = "runner.lap"
[platform.steam]
app_id = 480
[platform.steam.achievements]
win = "ACH_WIN"
`);
    await wmod([...args, "--script-vm", "jsc-trusted"]);
    const enabled = readFileSync(join(output, "Game.xcodeproj/project.pbxproj"), "utf8");
    expect(enabled).toContain("com.example.runner");
    expect(readFileSync(join(output, "Info.plist"),"utf8")).toContain("Test &amp; Go");
    expect(readFileSync(join(output, "Info.plist"), "utf8"))
      .toContain("<key>CFBundleVersion</key><string>4</string>");
    const updated = readFileSync(manifest, "utf8");
    expect(updated).toContain("ios-aarch64 = 4");
    expect(updated).not.toContain("build_number");
    expect(readFileSync(join(output, "Info.plist"), "utf8"))
      .toContain("<key>ITSAppUsesNonExemptEncryption</key><false/>");
    expect(enabled).toContain("-framework GameKit");
    expect(enabled.match(/CODE_SIGN_ENTITLEMENTS = Game.entitlements;/g)).toHaveLength(2);
    expect(readFileSync(join(output, "Game.entitlements"), "utf8")).toContain("com.apple.developer.game-center");
    const swift = readFileSync(join(output, "Game.swift"), "utf8");
    expect(swift).toContain("GameCenterHost.shared.frame");
    expect(swift).toContain("GKLocalPlayer.local.authenticateHandler");
    expect(swift).toContain("GKAchievement.report");
    expect(swift).toContain("GKLeaderboard.submitScore");
    expect(existsSync(join(output, "GameData/whatever.wproject"))).toBe(false);
    const iosProject = readFileSync(join(output, "GameData/packs/manifest.json"), "utf8");
    const { runtime } = JSON.parse(iosProject);
    expect(runtime.platform.apple.leaderboards).toBeDefined();
    expect(runtime.build_number).toBe(4);
    expect(iosProject).toContain("runner.lap");
    expect(runtime.platform.steam).toBeUndefined();
    expect(iosProject).not.toContain("ACH_WIN");
    for (const file of ["build.json", "native-libraries.json"]) {
      expect(JSON.parse(readFileSync(join(output, file),"utf8")).script_vm).toBe("jsc-trusted");
    }
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}, 120000);
