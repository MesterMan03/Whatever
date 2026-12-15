import { afterEach, expect, test } from "bun:test";
import { cpSync, existsSync, mkdirSync, mkdtempSync, rmSync, unlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { prepareJsc, runtimeFiles } from "../xbox-player/standalone-jsc";

const temporary: string[] = [];
afterEach(() => {
  for (const dir of temporary.splice(0)) rmSync(dir, { recursive: true, force: true });
});

function fixture() {
  const dir = mkdtempSync(join(tmpdir(), "whatever-jsc-cache-"));
  temporary.push(dir);
  const write = (file: string, value: string) => {
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, value);
  };
  write(join(dir, "build-jsc.ps1"), "pinned WebKit revision and toolchain");
  write(join(dir, "jsc-uwp.patch"), "UWP patch");
  let builds = 0;
  const compile = (work: string) => {
    builds++;
    write(join(work, "out22/bin/JavaScriptCore.dll"), "WhateverJSCTierPeakMicros");
    write(join(work, "WebKit/Source/JavaScriptCore/COPYING.LIB"), "WebKit license");
    write(join(work, "icu/LICENSE"), "ICU license");
  };
  const prepare = (runner: string) => prepareJsc(join(dir, runner), dir, compile);
  const runtime = prepare("first");
  const restored = join(dir, "second/runtime");
  cpSync(runtime, restored, { recursive: true });
  return { dir, restored, prepare, builds: () => builds };
}

test("a new release can restore the DLL and both licenses without a WebKit checkout", () => {
  const { dir, restored, prepare, builds } = fixture();
  writeFileSync(join(dir, "Cargo.lock"), "different engine version");
  expect(prepare("second")).toBe(restored);
  expect(builds()).toBe(1);
  expect(existsSync(join(dir, "second/WebKit"))).toBe(false);
  for (const name of runtimeFiles) expect(existsSync(join(restored, name))).toBe(true);
});

for (const input of ["build-jsc.ps1", "jsc-uwp.patch"]) {
  test(`changing ${input} invalidates the restored runtime`, () => {
    const { dir, prepare, builds } = fixture();
    writeFileSync(join(dir, input), "changed");
    prepare("second");
    prepare("second");
    expect(builds()).toBe(2);
  });
}

test("a missing license is restored from a matching local build without recompiling", () => {
  const { dir, prepare, builds } = fixture();
  const license = join(dir, "first/runtime/JSC-COPYING.LIB.txt");
  unlinkSync(license);
  prepare("first");
  expect(existsSync(license)).toBe(true);
  expect(builds()).toBe(1);
});

for (const file of [...runtimeFiles, "runtime.sha256"]) {
  test(`a corrupt ${file} forces a fresh build on a clean runner`, () => {
    const { restored, prepare, builds } = fixture();
    writeFileSync(join(restored, file), "corrupt WhateverJSCTierPeakMicros");
    prepare("second");
    expect(builds()).toBe(2);
  });
}
