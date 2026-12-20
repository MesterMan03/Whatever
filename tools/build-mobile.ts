import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { checkVersions } from "./check-versions.ts";

const version = checkVersions();
const platform = process.argv[2];
if (platform !== "android" && platform !== "ios") throw Error("Expected android or ios");
const source = platform === "ios" && process.argv.includes("--source");
const output = resolve("target", source ? "ios-source" : platform + "-player");
const target = resolve(process.env.CARGO_TARGET_DIR ?? "target");
const windows = process.platform === "win32";

// Keep JavaScriptCore optional at export time. The editor never needs an NDK
// or a Maven installation. Only the player kit builder downloads the pinned AAR.
function androidJsc(ndk: string, tool: (name: string) => string) {
  const release = "2026004.0.1";
  const url = "https://repo.maven.apache.org/maven2/io/github/react-native-community/" +
    `jsc-android/${release}/jsc-android-${release}.aar`;
  const sha256 = "349eea406904de65f68b03c3141592171415c9d11eb78ec6a9d8fd04e81daf82";
  const cache = join(target, "jsc-android-" + release + ".aar");
  mkdirSync(target, { recursive: true });
  const stage = mkdtempSync(join(target, "jsc-android-"));
  function run(exe: string, args: string[]) {
    const r = spawnSync(exe, args, { cwd: stage, stdio: "inherit", windowsHide: true });
    if (r.status !== 0) throw Error("Android JSC staging failed: " + exe, { cause: r.error });
  }
  try {
    const archive = existsSync(cache) ? cache : join(stage, "jsc.aar");
    if (archive !== cache) {
      // Some Central edges return a transient 404. Verify either mirror's bytes below.
      const args = ["-fsSL", "--retry", "3", "-o", archive];
      const download = spawnSync("curl", [...args, url], { cwd: stage, stdio: "inherit", windowsHide: true });
      if (download.status !== 0) run("curl", [...args, url.replace("repo.maven.apache.org", "repo1.maven.org")]);
    }
    if (createHash("sha256").update(readFileSync(archive)).digest("hex") !== sha256)
      throw Error("Unexpected Android JavaScriptCore checksum for " + archive);
    if (archive !== cache) copyFileSync(archive, cache);
    const files = ["jni/arm64-v8a/libjsc.so", "jni/x86_64/libjsc.so"];
    if (windows) run(join(process.env.SystemRoot ?? "C:/Windows", "System32/tar.exe"), ["-xf", archive, ...files]);
    else run("unzip", ["-q", archive, ...files]);
    for (const [abi, arch] of [["arm64-v8a", "aarch64"], ["x86_64", "x86_64"]] as const) {
      const dir = join(output, abi);
      mkdirSync(dir, { recursive: true });
      copyFileSync(join(stage, "jni", abi, "libjsc.so"), join(dir, "libjsc.so"));
      const runtime = join(dirname(tool("clang")), "../sysroot/usr/lib", arch + "-linux-android", "libc++_shared.so");
      run(tool("llvm-strip"), ["--strip-debug", "-o", join(dir, "libc++_shared.so"), runtime]);
    }
    copyFileSync(join(ndk, "NOTICE.toolchain"), join(output, "NOTICE.toolchain"));
    copyFileSync(resolve("engine/resources/JSC-LICENSES.txt"), join(output, "JSC-LICENSES.txt"));
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
}

// GFXStream reads one timeline value per wait, even for binary semaphores.
// Stage a paths override so this never changes Cargo's registry or the phone build.
function emulatorOverrides(triple: string) {
  const metadata = spawnSync("cargo", ["metadata", "--locked", "--format-version", "1",
    "--filter-platform", triple], { encoding: "utf8", maxBuffer: 32 << 20, windowsHide: true });
  if (metadata.status !== 0) throw Error(metadata.stderr);
  const packages: {name: string; version: string; manifest_path: string}[] = JSON.parse(metadata.stdout).packages;
  function stage(name: string, source: string, patch: (s: string) => string) {
    const pkg = packages.find(p => p.name === name);
    if (!pkg) throw Error("Missing emulator dependency " + name);
    const dir = join(target, "emulator", name + "-" + pkg.version);
    const file = join(dir, source);
    const root = dirname(pkg.manifest_path);
    const original = readFileSync(join(root, source), "utf8");
    const changed = patch(original);
    if (changed === original) throw Error("Review emulator workaround for " + name + " " + pkg.version);
    if (!existsSync(file) || readFileSync(file, "utf8") !== changed) {
      cpSync(root, dir, { recursive: true });
      writeFileSync(file, changed);
    }
    return dir.replaceAll("\\", "/");
  }
  const paths = [
    stage("wgpu-hal", "src/vulkan/mod.rs", s =>
      s.replace(/let mut vk_timeline_info;([\s\S]*?::default\(\))\.signal_semaphore_values\(&signal_values\)/,
        "let wait_values = vec![0_u64; wait_semaphores.len()]; let mut vk_timeline_info;$1.wait_semaphore_values(&wait_values).signal_semaphore_values(&signal_values)")),
    // Align Wasmtime code to 16 KiB on both 4 KiB and 16 KiB x86 Android images.
    stage("wasmtime-environ", "src/compile/mod.rs", s =>
      s.replace("(_, Architecture::Aarch64(..)) => 0x10000,", "(_, Architecture::Aarch64(..)) => 0x10000,\n            (_, Architecture::X86_64) => 0x4000,")),
    stage("cranelift-codegen", "src/isa/x64/mod.rs", s =>
      s.replace(/debug_assert_eq!\(1 << 12, 0x1000\);\s+12/, "14")),
  ];
  return ["--config", "paths=" + JSON.stringify(paths)];
}

function buildAndroid(triple: string, env: Record<string, string>, name: string, folder: string) {
  const result = spawnSync("cargo", [
    "rustc", ...(triple === "x86_64-linux-android" ? emulatorOverrides(triple) : []), "--locked", "--release", "--lib", "--target", triple, "-p", "whatever-mobile",
    "--crate-type", "cdylib",
    // Oboe is C++. Ship its C++ runtime inside the single NativeActivity library.
    "--", "-C", "link-arg=-lc++_static", "-C", "link-arg=-lc++abi",
    "-C", "link-arg=-Wl,--no-undefined", "-C", "strip=symbols",
  ], { env: { ...process.env, ...env, CARGO_ENCODED_RUSTFLAGS: undefined }, stdio: "inherit", windowsHide: true });
  if (result.status !== 0) throw Error("Player build failed for " + triple, { cause: result.error });
  mkdirSync(join(output, folder), { recursive: true });
  copyFileSync(join(target, triple, "release", name), join(output, folder, name));
}

if (platform === "ios") {
  // Both the release kit and development source archive build the same
  // isolated workspace. Swift symbols resolve at the final Xcode link.
  // Desktop dylibs would try to resolve them before the app exists.
  mkdirSync(output, { recursive: true });
  const dir = mkdtempSync(join(output, "src-"));
  try {
    const crates = ["player/mobile", "engine", "script-vm", "orchestra", "platform", "render-deps"];
    writeFileSync(join(dir, "Cargo.toml"), [
      "[workspace]", "resolver = \"2\"", "members = " + JSON.stringify(crates),
      "[workspace.package]", "version = " + JSON.stringify(version),
    ].join("\n"));
    for (const name of ["Cargo.lock", "LICENSE", "engine/build.rs", "engine/resources/JSC-LICENSES.txt",
      "engine/resources/RUNTIME-LICENSES.md", "engine/resources/apple/GameCenter.swift",
      "runtime/dist/whatever-script-guest.wasm",
      "runtime/dist/script-compiler.sha256", "runtime/guest/polyfills.js", "runtime/guest/generated/api-jsc.js",
      "tools/xbox-player/compile-vm.rs", "tools/compile-ios-vm.rs",
      ...crates.flatMap(c => [c + "/Cargo.toml", c + "/src"])]) {
      cpSync(name, join(dir, name), { recursive: true });
    }
    for (const crate of ["script-vm", "engine"]) {
      const file = join(dir, crate, "Cargo.toml");
      const manifest = readFileSync(file, "utf8");
      const staticOnly = manifest.replace('crate-type = ["dylib", "rlib"]', 'crate-type = ["rlib"]');
      if (staticOnly === manifest) throw Error("Review iOS library types for " + crate);
      writeFileSync(file, staticOnly);
    }
    if (source) {
      const archive = join(output, "source.zip");
      if (existsSync(archive)) rmSync(archive);
      const zip = windows ? [join(process.env.SystemRoot ?? "C:/Windows", "System32/tar.exe"), "-acf", archive, "."]
        : ["zip", "-qr", archive, "."];
      const result = spawnSync(zip[0]!, zip.slice(1), { cwd: dir, windowsHide: true });
      if (result.status !== 0) throw Error("Source archive failed: " + result.stderr);
    } else {
      const env = { ...process.env, CARGO_TARGET_DIR: target, IPHONEOS_DEPLOYMENT_TARGET: "27.0",
        RUSTFLAGS: "-C prefer-dynamic=no", CARGO_ENCODED_RUSTFLAGS: undefined };
      // The first invocation prunes desktop-only members from the copied lockfile.
      for (const args of [
        ["run", "--release", "-p", "whatever-script-vm", "--example", "compile-ios-vm", "--features", "ios-kit"],
        ["rustc", "--release", "--locked", "-p", "whatever-mobile", "--target", "aarch64-apple-ios", "--lib", "--crate-type", "staticlib"],
      ]) {
        const result = spawnSync("cargo", args, { cwd: dir, env, stdio: "inherit", windowsHide: true });
        if (result.status !== 0) throw Error("iOS build failed: cargo " + args[0], { cause: result.error });
      }
      const name = "libwhatever_mobile.a";
      copyFileSync(join(target, "aarch64-apple-ios", "release", name), join(output, name));
    }
  } finally {
    rmSync(dir, {recursive: true, force: true});
  }
} else {
  const ndk = process.env.ANDROID_NDK_HOME ?? process.env.ANDROID_NDK_ROOT;
  if (!ndk) throw Error("Set ANDROID_NDK_HOME to an installed Android NDK (r28 or newer)");
  const host = windows ? "windows" : process.platform;
  const tool = (name: string) => join(ndk, "toolchains/llvm/prebuilt", host + "-x86_64", "bin", name + (windows ? ".exe" : ""));
  if (!existsSync(tool("clang"))) throw Error("Missing NDK clang at " + tool("clang"));
  androidJsc(ndk, tool);
  for (const [cpu, abi] of [["x86_64", "x86_64"], ["aarch64", "arm64-v8a"]] as const) {
    const triple = cpu + "-linux-android";
    const key = triple.replaceAll("-", "_");
    const flags = "--target=" + triple + "28";
    buildAndroid(triple, {
      ["CC_" + key]: tool("clang"),
      ["CXX_" + key]: tool("clang++"),
      ["AR_" + key]: tool("llvm-ar"),
      ["CFLAGS_" + key]: flags,
      ["CXXFLAGS_" + key]: flags,
      ["CARGO_TARGET_" + key.toUpperCase() + "_LINKER"]: tool("clang"),
      RUSTFLAGS: "-C prefer-dynamic=no -C link-arg=" + flags + " -C link-arg=-Wl,-z,max-page-size=16384",
    }, "libwhatever_mobile.so", abi);
  }
}
writeFileSync(join(output, "distribution.json"), JSON.stringify({
  format: 2, version, platform, architecture: platform === "ios" ? "arm64" : "universal",
}));
console.log("Built " + output);
