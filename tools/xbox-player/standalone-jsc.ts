// Only these three files cross the boundary between the WebKit build and the
// Xbox player. Never restore a partial WebKit checkout or a CMake build tree.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const outputs = {
  "JavaScriptCore.dll": "out22/bin/JavaScriptCore.dll",
  "ICU-LICENSE.txt": "icu/LICENSE",
  "JSC-COPYING.LIB.txt": "WebKit/Source/JavaScriptCore/COPYING.LIB",
};
export const runtimeFiles = Object.keys(outputs);

function compile(work: string, build: string) {
  const cache = join(work, "out22/CMakeCache.txt");
  const previous = existsSync(cache)
    ? readFileSync(cache, "utf8").match(/^PYTHON_EXECUTABLE:FILEPATH=(.+)$/m)?.[1]?.trim()
    : undefined;
  const python =
    process.env.WHATEVER_JSC_PYTHON ||
    (previous && existsSync(previous) ? previous : Bun.which("python.exe"));
  if (!python || /[\\/]WindowsApps[\\/]python.exe$/i.test(python))
    throw Error("Set WHATEVER_JSC_PYTHON to the full path of a Windows x64 Python 3.12 executable.");
  const result = spawnSync(
    "pwsh.exe",
    ["-NoProfile", "-NonInteractive", "-File", build, "-Python", python],
    { windowsHide: true, stdio: "inherit" },
  );
  if (result.status !== 0) throw Error("Xbox JavaScriptCore build failed", { cause: result.error });
}

function runtimeDigest(directory: string, inputs: string) {
  const hash = createHash("sha256").update(inputs);
  for (const name of runtimeFiles) {
    const path = join(directory, name);
    if (!existsSync(path)) return;
    const bytes = readFileSync(path);
    if (
      !bytes.length ||
      (name === "JavaScriptCore.dll" && !bytes.includes("WhateverJSCTierPeakMicros"))
    )
      return;
    hash.update(createHash("sha256").update(bytes).digest());
  }
  return hash.digest("hex");
}

export function prepareJsc(
  work = resolve(import.meta.dir, "../../target/xbox-jsc"),
  tools = import.meta.dir,
  build = compile,
) {
  // Keep the GitHub cache key in editor.yml aligned with these two inputs.
  // The PowerShell script pins WebKit, ICU, build tools and compiler flags.
  const script = join(tools, "build-jsc.ps1");
  const inputs = createHash("sha256")
    .update(readFileSync(script))
    .update(readFileSync(join(tools, "jsc-uwp.patch")))
    .digest("hex");
  const runtime = join(work, "runtime");
  const manifest = join(runtime, "runtime.sha256");
  if (existsSync(manifest) && readFileSync(manifest, "utf8") === runtimeDigest(runtime, inputs)) {
    console.log("Reusing verified Xbox JavaScriptCore runtime.");
    return runtime;
  }

  // Existing local source builds can populate the portable cache directly.
  const marker = join(work, "jsc-inputs.sha256");
  if (
    !existsSync(marker) ||
    readFileSync(marker, "utf8") !== inputs ||
    !Object.values(outputs).every((path) => existsSync(join(work, path)))
  ) {
    build(work, script);
  }
  mkdirSync(runtime, { recursive: true });
  for (const [name, path] of Object.entries(outputs)) {
    copyFileSync(join(work, path), join(runtime, name));
  }
  const digest = runtimeDigest(runtime, inputs);
  if (!digest) throw Error("Missing Xbox JavaScriptCore export or license. Rebuild with build-jsc.ps1.");
  writeFileSync(marker, inputs);
  writeFileSync(manifest, digest);
  console.log("Staged Xbox JavaScriptCore runtime and licenses.");
  return runtime;
}

if (import.meta.main) {
  if (process.platform !== "win32" || process.arch !== "x64") throw Error("Expected Windows x64.");
  prepareJsc();
}
