import { text as readText } from "node:stream/consumers";
import { test, expect } from "bun:test";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { resolve, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { spawnCaptured } from "../process.ts";
import { nativeBinary } from "./native.ts";

test("Prism runs from source and as a WMOD on a packed Coinwatch install", async () => {
  const root = resolve(import.meta.dirname, "../..");
  const game = join(root, "games/coinwatch"),
    mod = join(root, "games/coinwatch_prism");
  const temp = mkdtempSync(join(root, "target/prism-"));
  const packed = join(temp, "game");
  const env = { ...process.env, WHATEVER_BACKGROUND_TEST: "1", WHATEVER_TEST_STORAGE: temp };
  function cli(...args: string[]) {
    const r = Bun.spawnSync([nativeBinary("wmod"), ...args], { env });
    if (r.exitCode !== 0) throw Error(r.stderr.toString() + r.stdout.toString());
    return r.stdout.toString();
  }
  async function run(...args: string[]) {
    const p = spawnCaptured([nativeBinary("Whatever"), "--mode", "server", "--project", ...args], {
      env: { ...env, RUST_LOG: "whatever_engine=info" },
    });
    let out = "";
    const read = (async () => {
      for await (const chunk of p.stdout) out += new TextDecoder().decode(chunk);
    })();
    const err = readText(p.stderr);
    async function wait(text: string, command?: string) {
      const cursor = command ? out.length : 0;
      if (command) p.stdin.write(command + "\n");
      for (let i = 0; i < 1000 && p.exitCode === null; i++) {
        const lines = out.slice(cursor).split("\n");
        lines.pop(); // The last line can still be arriving across stdout chunks.
        const match = lines.find((line) => line.includes(text));
        if (match) return match;
        await sleep(30);
      }
      throw Error(text + " missing\n" + out.slice(-2000) + (p.exitCode === null ? "" : await err));
    }
    try {
      await wait("COINWATCH_READY");
      if (args[0] === packed) {
        await wait("UNIVERSAL_ACTIVE", "universal_check");
        expect(out).not.toContain("WRONG_GAME_ACTIVE");
      }
      await wait("hitscan", "prism");
      await wait("Teleported", "coinwatch teleport 0 9");
      await wait("Spawning false", "coinwatch spawning false");
      await wait("Spawned", "coinwatch enemy 0 0");
      // The sentinel can roam sideways before the next command. Use its current
      // position after physics has registered it, instead of guessing a delay.
      const line = await wait('"states":', "coinwatch status");
      const { states } = JSON.parse(line.slice(line.indexOf("{")));
      expect(states).toHaveLength(1);
      const aim = states[0].position.map((v: number) => v.toFixed(4)).join(" ");
      await wait("Fired", `coinwatch shoot ${aim}`);
      await sleep(250);
      await wait('"kills":1', "coinwatch status");
      await wait("projectile", "prism");
      await wait("Fired", "coinwatch shoot 0 1000 9");
      await wait('"projectiles":1', "coinwatch status");
      expect(out).not.toContain("Tick handler failed");
    } finally {
      if (p.exitCode === null) p.kill();
      await read;
      await err;
    }
  }
  try {
    cli("pak", "pack", game, "--output", packed);
    const dir = join(temp, "Gedanken Versichert/coinwatch/mods");
    mkdirSync(dir, { recursive: true });
    const file = join(dir, "prism.wmod");
    cli("mod", "build", mod, "--output", file);
    const list = cli("pak", "list", file);
    expect(list).toContain("changes/built/core/textures/coin.png");
    expect(list).not.toContain("changes/original");
    // Exercise a second, independent script entry and an incompatible package.
    for (const [id, compatibility, script] of [
      [
        "universal_check",
        "universal=true",
        'import { Console } from "@whatever-engine/api"; Console.register({name:"universal_check",description:"Smoke test",handler:()=>"UNIVERSAL_ACTIVE"});',
      ],
      [
        "wrong_game",
        'game="a_different_game"\ngame_version="*"',
        'throw Error("WRONG_GAME_ACTIVE")',
      ],
    ]) {
      const workspace = join(temp, id);
      mkdirSync(join(workspace, "scripts"), { recursive: true });
      writeFileSync(join(workspace, "mod.wproject"), "version=1\n" + compatibility + "\n");
      writeFileSync(
        join(workspace, "mod.toml"),
        `[mod]\nid="${id}"\nname="${id}"\nversion="1.0.0"\n[script]\nentry="scripts/index.ts"\n`,
      );
      writeFileSync(join(workspace, "scripts/index.ts"), script);
      cli("mod", "build", workspace, "--output", join(dir, id + ".wmod"));
    }
    await run(packed);
    await run(game, "--user-mod", mod);
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
}, 120000);
