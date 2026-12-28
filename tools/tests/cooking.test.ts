import { expect, test } from "bun:test";
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { nativeBinary } from "./native.ts";

// Go through the installed command surface and a new profile for every test.
// No desktop window, game SDK or graphics adapter is required.
function fixture() {
  const root = mkdtempSync(join(tmpdir(), "whatever-cook-"));
  const source = join(root, "source");
  const mod = join(source, "mods/core");
  const assets = join(mod, "assets");
  const image = (name: string) =>
    resolve(import.meta.dir, "../../games/riverkin/mods/core/assets", name);
  const target = join(root, "game");
  mkdirSync(assets, { recursive: true });
  writeFileSync(join(source, "whatever.wproject"), 'schema_version=2\nmods=["mods/core"]\n');
  writeFileSync(
    join(mod, "mod.toml"),
    '[mod]\nid="core"\nname="Test"\nversion="1.0.0"\n[game]\nid="test_cook"\n',
  );
  copyFileSync(image("blue.png"), join(assets, "a.png"));
  writeFileSync(
    join(assets, "tile.wmat"),
    'version=1\npreload=true\n[grid]\ncolumns=1\ncell=[8,8]\ntiles=["core://a.png"]\n',
  );
  function run(args: string[], success = true, password?: string) {
    const child = Bun.spawnSync([nativeBinary("wmod"), ...args], {
      cwd: root,
      windowsHide: true,
      timeout: 30000,
      env: {
        ...process.env,
        NO_COLOR: "1",
        WHATEVER_BACKGROUND_TEST: "1",
        WHATEVER_TEST_STORAGE: join(root, "profile"),
      },
      stdin: password ? Buffer.from(password + "\n") : "ignore",
    });
    const output = child.stdout.toString() + child.stderr.toString();
    if (child.exitCode === null || (child.exitCode === 0) !== success) throw Error(output);
    return output;
  }
  return { root, source, target, assets, image, run };
}

test("pre-cooked WPAK takes a replacement from disk or WMOD and restores the original", () => {
  const { root, source, target, assets, image, run } = fixture();
  try {
    run(["pak", "pack", source, "--pre-cook", "--output", target]);
    expect(readdirSync(join(target, "packs/cooked"))).toHaveLength(2);
    const warm = run(["cook", target, "--verify", "--explain"]);
    expect(warm).toContain("shipped");
    expect(warm).toContain("0 bytes written");
    const workspace = join(root, "repaint");
    const changes = join(workspace, "changes/replace/core");
    mkdirSync(changes, { recursive: true });
    writeFileSync(
      join(workspace, "mod.wproject"),
      'version=1\ngame="test_cook"\ngame_version="*"\n',
    );
    writeFileSync(
      join(workspace, "mod.toml"),
      '[mod]\nid="repaint"\nname="Paint"\nversion="1.0.0"\n[dependencies]\ncore="*"\n',
    );
    copyFileSync(image("fire.png"), join(changes, "a.png"));
    const archive = join(root, "repaint.wmod");
    run(["mod", "build", workspace, "--output", archive]);
    const material = (name: string, ...flags: string[]) => {
      const output = join(root, name);
      run(["cook", target, "--material", "core://tile.wmat", "--output", output, ...flags]);
      return readFileSync(output);
    };
    const original = material("original.raw");
    expect(original.length).toBe(256);
    expect(run(["cook", target, "--mod", workspace, "--verify"])).toContain("2 cooked");
    expect(existsSync(join(root, "profile", "Whatever Games", "test_cook", "cache", "assets"))).toBe(true);
    const preview = material("preview.raw", "--mod", workspace);
    expect(preview.equals(original)).toBe(false);
    expect(material("archive.raw", "--mod", archive).equals(preview)).toBe(true);
    expect(material("restored.raw").equals(original)).toBe(true);
    expect(readFileSync(join(assets, "a.png")).equals(readFileSync(image("blue.png")))).toBe(true);
    run(
      ["cook", target, "--material", "core://tile.wmat", "--output", join(root, "original.raw")],
      false,
    );
    expect(readFileSync(join(root, "original.raw")).equals(original)).toBe(true);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});

test("encrypted games keep derived products in memory", () => {
  const { root, source, target, run } = fixture();
  const pass = "fixture only";
  try {
    run(
      ["pak", "pack", source, "--pre-cook", "--encrypt", "--password-stdin", "--output", target],
      true,
      pass,
    );
    expect(existsSync(join(target, "packs/cooked"))).toBe(false);
    const report = run(["cook", target, "--verify", "--password-stdin"], true, pass);
    expect(report).toContain("2 transient");
    expect(report).toContain("0 bytes written");
    const output = join(root, "persistent");
    run(["cook", target, "--password-stdin", "--output", output], false, pass);
    run(
      ["cook", target, "--password-stdin", "--output", output, "--material", "core://tile.wmat"],
      false,
      pass,
    );
    expect(existsSync(output)).toBe(false);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
