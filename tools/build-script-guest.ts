import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const browser = process.argv.includes("--browser");
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const manifest = join(root, "runtime/guest/Cargo.toml");
const environment = { ...process.env };

function run(args: string[], capture = false): string {
  const child = spawnSync("cargo", args, {
    cwd: root,
    env: environment,
    stdio: ["ignore", capture ? "pipe" : "inherit", "inherit"],
    encoding: "utf8",
    maxBuffer: 16 * 1024 * 1024,
  });
  if (child.status !== 0) {
    throw Error(`cargo ${args[0]} failed; the Rust wasm32-unknown-unknown target and a Wasm-capable clang are required.`, { cause: child.error });
  }
  return child.stdout ?? "";
}

// Apple's ar cannot index the Wasm objects produced by clang. Prefer the
// matching Rust toolchain's llvm-tools component when no archiver is configured.
if (process.platform === "darwin" && !environment.AR_wasm32_unknown_unknown && !environment.AR && !environment.TARGET_AR) {
  const libdir = spawnSync("rustc", ["--print", "target-libdir"], { cwd: root, encoding: "utf8" });
  if (libdir.status === 0) {
    const archiver = join(dirname(libdir.stdout.trim()), "bin", "llvm-ar");
    if (existsSync(archiver)) environment.AR_wasm32_unknown_unknown = archiver;
  }
}

if (process.platform === "win32") {
  const tools = join(root, "target/build-tools");
  const llvm = existsSync(tools) && readdirSync(tools).find(name => name.startsWith("clang+llvm-"));
  if (llvm) {
    environment.CC_wasm32_unknown_unknown ??= join(tools, llvm, "bin/clang.exe");
    environment.AR_wasm32_unknown_unknown ??= join(tools, llvm, "bin/llvm-ar.exe");
  }
  // Clang canonicalizes the crate's -isystem directory to a Windows extended path,
  // then cannot resolve nested headers through it. Use a separate ordinary include path.
  const metadata = JSON.parse(run(["metadata", "--manifest-path", manifest, "--format-version", "1", "--locked"], true));
  const dependency = metadata.packages.find((pkg: { name: string }) => pkg.name === "rquickjs-sys");
  if (!dependency) throw Error("QuickJS dependency metadata is missing");
  const headers = join(root, "target/quickjs-wasm-headers");
  cpSync(join(dirname(dependency.manifest_path), "vendor/wasi-libc/include"), headers, { recursive: true });
  environment.CFLAGS_wasm32_unknown_unknown = `${environment.CFLAGS_wasm32_unknown_unknown ?? ""} -I"${headers.replaceAll("\\", "/")}"`;
  environment.CC_SHELL_ESCAPED_FLAGS = "1";
}

run(["build", ...(browser ? ["--features","browser"] : []), "--manifest-path", manifest, "--target", "wasm32-unknown-unknown", "--target-dir", join(root, "target/script-guest"), "--release", "--locked"]);
const output = join(root, browser ? "target/web-guest/guest.wasm" : "runtime/dist/whatever-script-guest.wasm");
mkdirSync(dirname(output), { recursive: true });
cpSync(join(root, "target/script-guest/wasm32-unknown-unknown/release/whatever_script_guest.wasm"), output);
if (!browser) {
  // The host and the player kit build the guest independently. LLVM, Rust and
  // paths in the Wasm image can differ even when the script transforms agree.
  const fingerprint = createHash("sha256").update("Whatever/bundled-modules/v1\0");
  for (const name of [
    "Cargo.toml", "Cargo.lock", "src/lib.rs", "src/typed.rs", "polyfills.js",
    "generated/compiler.js", "generated/api.js", "generated/api-jsc.js",
  ]) {
    const text = readFileSync(join(root, "runtime/guest", name), "utf8").replaceAll("\r\n", "\n");
    fingerprint.update(name).update("\0").update(createHash("sha256").update(text).digest());
  }
  writeFileSync(join(root, "runtime/dist/script-compiler.sha256"), fingerprint.digest());
}
console.log(`Built ${output}`);
