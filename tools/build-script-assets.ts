import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { build, transform, type Plugin } from "esbuild";

const root = resolve(import.meta.dirname, "..");
const output = resolve(root, "runtime/guest/generated");
const compilerEnvironment: Plugin = {
  name: "contained-compiler-environment",
  setup(build) {
    build.onResolve({ filter: /^(node:)?(fs|path|os|perf_hooks)$/ }, () => ({
      path: resolve(root, "runtime/compiler/environment.ts"),
    }));
  },
};

await build({
  absWorkingDir: root,
  entryPoints: ["runtime/src/index.ts"],
  bundle: true,
  platform: "browser",
  format: "esm",
  outfile: "runtime/dist/index.js",
  footer: { js: "// With love from the Whatever team <3\n// https://github.com/MesterMan03/Whatever" },
});

mkdirSync(output, { recursive: true });
for (const [name, entry, compiler] of [
  ["api", "runtime/embedded/entry.ts", false],
  ["api-jsc", "runtime/embedded/entry.ts", false],
  ["compiler", "runtime/compiler/index.ts", true],
] as const) {
  const result = await build({
    absWorkingDir: root,
    entryPoints: [entry],
    bundle: true,
    write: false,
    platform: "browser",
    format: name === "api" ? "esm" : "cjs",
    minify: true,
    loader: { ".d.ts": "text" },
    plugins: compiler ? [compilerEnvironment] : [],
  });
  const source = result.outputFiles[0]?.text;
  if (!source) throw Error(`No generated source for ${name}`);
  if (name === "api-jsc") {
    const read = (file: string) => readFileSync(resolve(root, file), "utf8");
    const boot = `(function(native){"use strict";
      ${read("runtime/guest/polyfills.js")}
      const sdk=()=>{const module={exports:{}};
      ${source}
      return module.exports;};
      ${read("script-vm/src/runtime/shared.js")}
      ${read("script-vm/src/runtime/jsc/bootstrap.js")}
    })`;
    const android = await transform(boot, { target: "es2019", minify: false });
    writeFileSync(resolve(output, "bootstrap-android.js"), android.code);
  }
  writeFileSync(
    resolve(output, `${name}.js`),
    compiler ? `(function(module,exports){${source}\n})(globalThis.__bundle={exports:{}},globalThis.__bundle.exports);\n` : source,
  );
}
