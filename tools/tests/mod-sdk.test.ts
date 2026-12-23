import { expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { text } from "node:stream/consumers";
import ts from "typescript";
import { spawnCaptured } from "../process.ts";
import { nativeBinary } from "./native.ts";

function testEnv(temp: string) {
  return { ...process.env, WHATEVER_BACKGROUND_TEST: "1", WHATEVER_TEST_STORAGE: temp };
}
function cliFor(temp: string) {
  return (...args: string[]) => {
    const result = Bun.spawnSync([nativeBinary("wmod"), ...args], {
      windowsHide: true,
      env: testEnv(temp),
    });
    if (result.exitCode) throw Error(args.join(" ") + "\n" + result.stderr + result.stdout);
    return result.stdout.toString();
  };
}
function put(path: string, source: string) {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, source);
}

// Check actual language service completions, not just generated paths.
function checkTypes(root: string, file: string) {
  const path = join(root, "tsconfig.json");
  const config = ts.readConfigFile(path, ts.sys.readFile).config;
  const { options, fileNames, errors } = ts.parseJsonConfigFileContent(config, ts.sys, root);
  expect(errors.map((d) => d.messageText)).toEqual([]);
  const service = ts.createLanguageService({
    ...ts.sys,
    useCaseSensitiveFileNames: () => ts.sys.useCaseSensitiveFileNames,
    getCompilationSettings: () => options,
    getScriptFileNames: () => fileNames,
    getScriptVersion: () => "0",
    getScriptSnapshot: (name) => {
      const source = ts.sys.readFile(name);
      return source === undefined ? undefined : ts.ScriptSnapshot.fromString(source);
    },
    getDefaultLibFileName: ts.getDefaultLibFilePath,
  });
  try {
    expect(service.getSemanticDiagnostics(file).map((d) => d.messageText)).toEqual([]);
    const source = readFileSync(file, "utf8");
    const pos = source.indexOf("board.score") + "board.".length;
    const names = service.getCompletionsAtPosition(file, pos, {})?.entries.map((c) => c.name);
    expect(names).toContain("score");
    expect(names).toContain("scale");
    const type = service.getQuickInfoAtPosition(file, pos + 1);
    expect(ts.displayPartsToString(type?.displayParts)).toMatch(/Promise<(board\.)?Score>/);
  } finally {
    service.dispose();
  }
}

async function play(root: string, args: string[], expected: string) {
  const child = spawnCaptured(
    [nativeBinary("Whatever"), "--mode", "server", "--project", root, ...args],
    {
      env: { ...testEnv(dirname(root)), RUST_LOG: "whatever_engine=info", NO_COLOR: "1" },
      timeout: 25000,
    },
  );
  let output = "",
    done = false;
  const consume = (async () => {
    for await (const part of child.stdout) {
      output += part.toString();
      if (!done && output.includes(expected) && output.includes("SDK_HOOK")) {
        done = true;
        child.stdin.write("quit\n");
      }
    }
  })();
  const [stderr, code] = await Promise.all([text(child.stderr), child.exited, consume]);
  if (code || !done)
    throw Error("SDK test failed\n" + output.slice(-2500) + "\n" + stderr.slice(-2500));
}

test("SDKs retain executable TypeScript, named completions and direct-dependency scope in loose and packed projects", async () => {
  const temp = mkdtempSync(resolve(import.meta.dirname, "../../target/sdk-test-"));
  const cli = cliFor(temp);
  const game = join(temp, "game"),
    packed = join(temp, "packed"),
    consumer = join(temp, "overlay");
  try {
    cli("project", "create", game, "--id", "sdk_game");
    const core = join(game, "mods/core");
    put(
      join(core, "mod.toml"),
      '[game]\nid="sdk_game"\n[mod]\nid="core"\nname="Game"\nversion="1.0.0"\n[script]\nentry="scripts/index.ts"\nsdk="public.ts"\n',
    );
    put(
      join(core, "public.ts"),
      `import { Message } from "@whatever-engine/api";
export type Score={points:number;caller:string};
export function score():Promise<Score>{return Message.send("core",{type:"score"},5000);}
export function times(n:number){return n*2;}
`,
    );
    put(
      join(core, "scripts/index.ts"),
      `import { Message } from "@whatever-engine/api";
class Provider { start() {Message.registerMessageHandler(({sourceModId})=>({points:21,caller:sourceModId}));} }
new Provider().start();`,
    );
    // An SDK-only provider has no startup entry. Its helper imports a second
    // SDK, which is not an allowed import of its consumers.
    const board = join(temp, "board");
    put(join(board, "mod.wproject"), "version=1\nuniversal=true\n");
    put(
      join(board, "mod.toml"),
      '[mod]\nid="board"\nname="Board"\nversion="1.0.0"\n[script]\nsdk="scripts/public.ts"\n[dependencies]\ncore="^1"\n',
    );
    const api =
      'export {score,type Score} from "@mods/core"; import {times} from "@mods/core"; export const scale=(value:number)=>times(value);';
    put(join(board, "scripts/public.ts"), api);
    put(join(board, "scripts/private.ts"), 'throw Error("private sibling executed");');
    cli("mod", "create", consumer, "--id", "overlay");
    put(join(consumer, "mod.wproject"), "version=1\nuniversal=true\n");
    put(
      join(consumer, "mod.toml"),
      '[mod]\nid="overlay"\nname="Overlay"\nversion="1.0.0"\n[script]\nentry="scripts/index.ts"\n[dependencies]\nboard="^1"\n',
    );
    const script = join(consumer, "scripts/index.ts");
    put(
      script,
      `import * as board from "@mods/board";
import {Engine,Mods} from "@whatever-engine/api";
let done=false;
Engine.on("tick",async()=>{
 if(done)return;
 done=true;
 const result:board.Score=await board.score();
 const sdk=(await Mods.get("board")).script?.sdk;
 const dynamic=await import("@mods/board");
 Engine.log("info","SDK_OK "+dynamic.scale(result.points)+" "+result.caller+" "+sdk);
});`,
    );
    put(
      join(consumer, "changes/mixin/core/scripts/index.ts"),
      `import { Engine, At, Inject, Mixin } from "@whatever-engine/api";
import {scale} from "@mods/board";
@Mixin("Provider") export class Hooks { @Inject("start",At.TAIL) static end(){Engine.log("info","SDK_HOOK "+scale(1));} }`,
    );
    await play(
      game,
      ["--user-mod", board, "--user-mod", consumer],
      "SDK_OK 42 overlay scripts/public.ts",
    );
    // Cached consumers must follow a change to an imported source file.
    put(join(board, "scripts/public.ts"), api.replace("times(value)", "times(value)+1"));
    cli("pak", "pack", game, "--output", packed, "--script-cache");
    const installed = join(temp, "Whatever Games/sdk_game/mods");
    mkdirSync(installed, { recursive: true });
    const wmod = join(installed, "board.wmod");
    cli("mod", "build", board, "--output", wmod);
    expect(cli("pak", "list", wmod)).toContain("scripts/public.ts");
    put(join(consumer, ".whatever/game.path"), join(packed, "whatever.wproject"));
    cli("project", "bind-sdk", consumer);
    const paths = JSON.parse(readFileSync(join(consumer, ".whatever/tsconfig.sdk.json"), "utf8"))
      .compilerOptions.paths;
    expect(paths["@mods/board"]).toBeDefined();
    expect(paths["@mods/core"]).toBeUndefined();
    checkTypes(consumer, script);
    const generated = join(consumer, ".whatever/sdks/node_modules/@mods/board/index.ts");
    expect(readFileSync(generated, "utf8")).toEqual(api.replace("times(value)", "times(value)+1"));
    cli("mod", "build", consumer, "--output", join(installed, "overlay.wmod"));
    await play(packed, [], "SDK_OK 43 overlay scripts/public.ts");
    put(script, readFileSync(script, "utf8").replace("SDK_OK", "EDITED"));
    cli("project", "bind-sdk", consumer);
    await play(packed, ["--user-mod", consumer], "EDITED 43 overlay scripts/public.ts");
    await play(packed, [], "SDK_OK 43 overlay scripts/public.ts");
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}, 120000);

test("SDK publication, dependency scoping and re-binding are checked before running a project", () => {
  const temp = mkdtempSync(resolve(import.meta.dirname, "../../target/sdk-validation-"));
  const cli = cliFor(temp);
  const game = join(temp, "game");
  try {
    cli("project", "create", game, "--id", "sdk_game");
    const core = join(game, "mods/core");
    const manifest = join(core, "mod.toml");
    const meta = readFileSync(manifest, "utf8");
    const publish = (path: string) =>
      put(manifest, meta.replace("[script]", '[script]\nsdk = "' + path + '"'));
    const check = () => cli("project", "check", game);
    for (const bad of [
      "../public.ts",
      "/public.ts",
      "types.d.ts",
      "file.js",
      "changes/replace/sdk.ts",
      "missing.ts",
    ]) {
      publish(bad);
      expect(check).toThrow(/sdk path|SDK file|must point/i);
    }
    publish("public.ts");
    put(join(core, "public.ts"), 'export { foo } from "./scripts/private.ts";');
    put(join(core, "scripts/private.ts"), "export const foo=1;");
    expect(check).toThrow(/single files/);
    put(join(core, "public.ts"), "export interface Item { name: string }\nexport const foo=1;");
    const addon = join(game, "mods/addon");
    cli("mod", "create", addon, "--project", game, "--id", "addon");
    const conf = join(addon, "mod.toml");
    const base =
      '[mod]\nid="addon"\nname="Addon"\nversion="1.0.0"\n[script]\nentry="scripts/index.ts"\n';
    const entry = join(addon, "scripts/index.ts");
    put(conf, base);
    put(entry, 'import type {Item} from "@mods/core"; export type I = Item;');
    expect(check).toThrow(/direct dependency/);
    put(conf, base + '[dependencies]\ncore="*"\n');
    check();
    cli("project", "bind-sdk", game);
    const bound = (path: string) =>
      JSON.parse(readFileSync(join(path, ".whatever/tsconfig.sdk.json"), "utf8")).compilerOptions
        .paths;
    expect(bound(game)["@mods/core"]).toBeDefined();
    expect(bound(addon)["@mods/core"]).toBeDefined();
    put(entry, 'import {foo} from "@mods/core/scripts/private.ts";');
    expect(check).toThrow(/unavailable/);
    put(entry, "export {};");
    put(conf, base);
    cli("project", "bind-sdk", game);
    expect(bound(game)["@mods/core"]).toBeUndefined();
    expect(bound(addon)["@mods/core"]).toBeUndefined();
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}, 120000);
