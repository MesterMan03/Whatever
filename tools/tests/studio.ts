// Windowless integration proof. The editor test owns every authoring step.
// This runner only prepares the installed game and inspects the result.
import { strict as assert } from "node:assert";
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  writeFileSync,
} from "node:fs";
import { join, resolve, dirname } from "node:path";
import { createHash } from "node:crypto";
import { text } from "node:stream/consumers";
import { stripVTControlCharacters } from "node:util";
import { setTimeout as sleep } from "node:timers/promises";
import ts from "typescript";
import { spawnCaptured } from "../process.ts";
import { nativeBinary } from "./native.ts";
import { writeReport } from "./studio-report.ts";

const repo = resolve(import.meta.dirname, "../..");
function run(args: string[], env: NodeJS.ProcessEnv = process.env) {
  const result = Bun.spawnSync(args, { cwd: repo, env, windowsHide: true });
  if (result.exitCode !== 0) throw Error(args.join(" ") + "\n" + result.stderr + result.stdout);
  return result.stdout.toString();
}
function digest(file: string) {
  return createHash("sha256").update(readFileSync(file)).digest("hex");
}
function fingerprint(path: string) {
  return readdirSync(path, { recursive: true, withFileTypes: true })
    .filter((i) => i.isFile())
    .map((item) => {
      const file = join(item.parentPath, item.name);
      return file.slice(path.length) + " " + digest(file);
    })
    .sort();
}

async function play(
  game: string,
  workspace?: string,
  sdk = false,
  vm = process.env.WHATEVER_SCRIPT_VM ?? "wasm",
) {
  const args = [nativeBinary("Whatever"), "--mode", "server", "--project", game];
  if (workspace) args.push("--user-mod", workspace);
  const player = spawnCaptured(args, {
    cwd: dirname(game),
    env: {
      ...process.env,
      WHATEVER_BACKGROUND_TEST: "1",
      WHATEVER_TEST_STORAGE: join(dirname(game), "profile"),
      WHATEVER_SCRIPT_VM: vm,
      RUST_LOG: "whatever_engine=info",
      NO_COLOR: "1",
    },
    timeout: 60000,
  });
  let output = "";
  const consume = (async () => {
    for await (const chunk of player.stdout) output += chunk.toString();
  })();
  const errors = text(player.stderr);
  const results: string[] = [];
  async function waitFor(match: string, command?: string) {
    const start = command ? output.length : 0;
    if (command) player.stdin.write(command + "\n");
    for (let i = 0; i < 1000; i++) {
      const part = output.slice(start);
      if (part.includes(match)) {
        results.push((command ?? "startup") + " → " + match);
        return part;
      }
      if (player.exitCode !== null) break;
      await sleep(20);
    }
    throw Error(
      "Missing " +
        match +
        " after " +
        (command ?? "startup") +
        "\n" +
        output.slice(-2200) +
        (player.exitCode === null ? "" : await errors),
    );
  }
  try {
    await waitFor("COINWATCH_READY");
    if (sdk) await waitFor("BEACON_READY true");
    await waitFor("Spawning false", "coinwatch spawning false");
    await waitFor("hitscan", "prism");
    await waitFor("Teleported", "coinwatch teleport 0 9");
    await waitFor("Spawned", "coinwatch enemy 0 0");
    await sleep(230);
    await waitFor("Fired", "coinwatch shoot 0 1 0");
    await sleep(240);
    const hit = await waitFor('"kills":1', "coinwatch status");
    assert.ok(hit.includes('"projectiles":0'), hit);
    await waitFor("projectile", "prism");
    await waitFor("Fired", "coinwatch shoot 0 1000 9");
    await waitFor('"projectiles":1', "coinwatch status");
    player.stdin.write("quit\n");
    const code = await player.exited;
    await consume;
    assert.equal(code, 0, await errors);
    output = stripVTControlCharacters(output);
    assert.doesNotMatch(output, /Tick handler failed|Unhandled promise rejection/);
    assert.ok(
      output.includes('script_vm="' + vm + '"'),
      `Expected ${vm} in server log\n${output.slice(0, 1200)}`,
    );
    return { results, output };
  } finally {
    if (player.exitCode === null) player.kill();
    await Promise.all([player.exited, consume, errors]);
  }
}

function typecheck(root: string, entry: string) {
  const config = ts.readConfigFile(join(root, "tsconfig.json"), ts.sys.readFile).config;
  const parsed = ts.parseJsonConfigFileContent(config, ts.sys, root);
  assert.ok(
    parsed.fileNames.some((name) => name.endsWith(entry)),
    "Missing " + entry,
  );
  const program = ts.createProgram(parsed.fileNames, parsed.options);
  const diagnostics = [...parsed.errors, ...ts.getPreEmitDiagnostics(program)];
  if (diagnostics.length) {
    throw Error(
      ts.formatDiagnostics(diagnostics, {
        getCanonicalFileName: (f) => f,
        getCurrentDirectory: () => root,
        getNewLine: () => "\n",
      }),
    );
  }
  return parsed;
}

function sdkTypes(out: string) {
  typecheck(join(out, "beacon"), "scripts/sdk.ts");
  const receiver = join(out, "receiver"),
    file = join(receiver, "scripts/index.ts");
  const original = readFileSync(join(out, "beacon/scripts/sdk.ts"));
  const linked = readFileSync(join(receiver, ".whatever/sdks/node_modules/@mods/beacon/index.ts"));
  assert.deepEqual(
    linked,
    original,
    "Studio must preserve the exported file from the provider's .wmod",
  );
  const config = typecheck(receiver, "scripts/index.ts");
  const language = ts.createLanguageService({
    ...ts.sys,
    useCaseSensitiveFileNames: () => ts.sys.useCaseSensitiveFileNames,
    getCompilationSettings: () => config.options,
    getScriptFileNames: () => config.fileNames,
    getScriptVersion: () => "0",
    getScriptSnapshot: (name) => {
      const source = ts.sys.readFile(name);
      return source === undefined ? undefined : ts.ScriptSnapshot.fromString(source);
    },
    getDefaultLibFileName: ts.getDefaultLibFilePath,
  });
  try {
    const pos = readFileSync(file, "utf8").indexOf("api.status()") + 4;
    const completion = language
      .getCompletionsAtPosition(file, pos, {})
      ?.entries.find((c) => c.name === "status");
    assert.ok(completion, "Missing a completion for api.status");
    const signature = ts.displayPartsToString(
      language.getQuickInfoAtPosition(file, pos + 1)?.displayParts,
    );
    assert.match(signature, /Promise<(api\.)?Status>/);
    return {
      sourceSha256: digest(join(out, "beacon/scripts/sdk.ts")),
      completion: completion.name,
      signature,
    };
  } finally {
    language.dispose();
  }
}

export async function verify(game: string, out: string) {
  const workspace = join(out, "pulse_lab"),
    mod = workspace + ".wmod";
  typecheck(workspace, "changes/mixin/core/scripts/ProjectileWeapon.ts");
  const sdk = sdkTypes(out);
  const list = run([nativeBinary("wmod"), "pak", "list", mod]);
  for (const entry of [
    "changes/built/core/textures/coin.png",
    "changes/built/core/prefabs/sentinel.wprefab",
    "changes/built/core/prefabs/pulse.wprefab",
    "changes/built/core/libraries/whatever_starter/textures/orange.png",
    "changes/mixin/core/scripts/ProjectileWeapon.ts",
    "mod.toml",
    "mod.wproject",
  ])
    assert.ok(list.includes(entry), list);
  assert.doesNotMatch(
    list,
    /changes\/(original|binary|replace|text|json)\/|tsconfig\.json|\.whatever\//,
  );
  writeFileSync(join(out, "package.txt"), list);
  // Never install into a user's game. Both runs use fresh, private copies.
  const sandbox = mkdtempSync(join(dirname(out), "studio-runtime-"));
  const clean = join(sandbox, "game");
  cpSync(game, clean, { recursive: true });
  const loose = await play(clean, workspace);
  writeFileSync(join(out, "workspace-player.log"), loose.output);
  const installed = join(sandbox, "profile/Gedanken Versichert/coinwatch/mods");
  mkdirSync(installed, { recursive: true });
  copyFileSync(mod, join(installed, "pulse_lab.wmod"));
  const packaged = await play(clean);
  writeFileSync(join(out, "package-player.log"), packaged.output);
  for (const id of ["beacon", "receiver"]) {
    copyFileSync(join(out, id + ".wmod"), join(installed, id + ".wmod"));
  }
  const combined = await play(clean, undefined, true);
  writeFileSync(join(out, "sdk-player.log"), combined.output);
  const vm = process.env.WHATEVER_SCRIPT_VM ?? "wasm";
  const vms = [vm];
  if (process.env.WHATEVER_STUDIO_JSC === "1" && vm !== "jsc-trusted") {
    const jsc = await play(clean, undefined, true, "jsc-trusted");
    writeFileSync(join(out, "jsc-player.log"), jsc.output);
    vms.push("jsc-trusted");
  }
  const report = {
    sha256: digest(mod),
    typescript: "passed",
    vms,
    workspace: loose.results,
    installed: packaged.results,
    sdk: { ...sdk, combined: combined.results },
  };
  writeFileSync(join(out, "runtime.json"), JSON.stringify(report, null, 2) + "\n");
  console.log(report);
  return report;
}

if (import.meta.main) {
  const target = resolve(repo, process.env.CARGO_TARGET_DIR ?? "target");
  if (!existsSync(nativeBinary("wmod"))) throw Error("Run bun run build:native first.");
  const root = mkdtempSync(join(target, "studio-proof-"));
  const game = join(root, "coinwatch"),
    out = join(root, "studio");
  console.log("Evidence folder", root);
  run([nativeBinary("wmod"), "pak", "pack", join(repo, "games/coinwatch"), "--output", game]);
  const before = fingerprint(game);
  const libdir = run(["rustc", "--print", "target-libdir"]).trim();
  const env = {
    ...process.env,
    WHATEVER_BACKGROUND_TEST: "1",
    WHATEVER_TEST_STORAGE: join(root, "profile"),
    WHATEVER_STUDIO_GAME: game,
    WHATEVER_STUDIO_EDITOR: nativeBinary("whatever-editor"),
    WHATEVER_STUDIO_EVIDENCE: out,
    CARGO_BUILD_JOBS: process.env.CARGO_BUILD_JOBS ?? "2",
    RAYON_NUM_THREADS: "2",
    WHATEVER_SCRIPT_VM: process.env.WHATEVER_SCRIPT_VM ?? "wasm",
    PATH: libdir + (process.platform === "win32" ? ";" : ":") + process.env.PATH,
  };
  const cargo = [
    "cargo",
    "test",
    "--workspace",
    "--locked",
    ...(process.env.WHATEVER_TEST_PROFILE === "release" ? ["--release"] : []),
  ];
  const result = run([...cargo, "studio_first_time_modder"], env);
  assert.match(result, /studio_first_time_modder \.\.\. ok/);
  const client = run([...cargo, "studio_client_controls", "--", "--ignored"], env);
  assert.match(client, /studio_client_controls \.\.\. ok/);
  const report = await verify(game, out);
  const after = fingerprint(game);
  assert.deepEqual(after, before, "Studio must leave installed files unchanged");
  writeFileSync(join(out, "installation.json"), JSON.stringify({ before, after }, null, 2) + "\n");
  writeReport(out, report, before.length);
  console.log("Studio walkthrough passed", out);
}
