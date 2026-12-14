// The standard DX12 pipeline cache in wgpu 25 doesn't feed bytecode to
// D3D12. Intercept only the FXC call in this pinned, private UWP build.
// Leave Naga validation, translation, pipeline creation and fallback intact.
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";

type Package = { name: string; version: string; manifest_path: string };

export function stageShaderCache(
  packages: Package[],
  stage: string,
  write: (path: string, value: string) => void,
) {
  const pkg = packages.find((p) => p.name === "wgpu-hal" && p.version === "25.0.2");
  if (!pkg) throw Error("Review Xbox shader compilation for the new wgpu-hal version");
  // Package the exact WGSL embedded in the renderer selected by Cargo.lock.
  // This is a build input for the exporter, never a game asset or VFS lookup.
  const ui = packages.find((p) => p.name === "egui-wgpu" && p.version === "0.32.3");
  if (!ui) throw Error("Review the Xbox UI shader bindings after the egui-wgpu update");
  write(join(stage, "egui.wgsl"), readFileSync(join(dirname(ui.manifest_path), "src/egui.wgsl"), "utf8"));
  const cwd = dirname(pkg.manifest_path);
  const out = join(stage, "wgpu-hal");
  const read = (file: string) => readFileSync(file, "utf8");
  const files = [
    "Cargo.toml",
    "README.md",
    "LICENSE.APACHE",
    "LICENSE.MIT",
    "build.rs",
    ...new Bun.Glob("{src,examples}/**/*").scanSync({ cwd, onlyFiles: true }),
  ];
  let changes = 0;
  for (const file of files) {
    let source = read(join(cwd, file));
    function inject(anchor: string, code: string) {
      if (source.split(anchor).length !== 2) throw Error("Check Xbox shader hook in " + file);
      source = source.replace(anchor, () => code + anchor);
      changes++;
    }
    switch (file.replaceAll("\\", "/")) {
      case "Cargo.toml":
        source += '\n[dependencies.sha2]\nversion = "0.10"\n';
        break;
      case "src/dx12/mod.rs":
        inject("pub(super) enum CompiledShader {", "mod fxc_archive;\npub mod xbox_cache;\n\n");
        inject("    Fxc(Direct3D::ID3DBlob),", "    Precompiled(&'static [u8]),\n");
        inject(
          "            CompiledShader::Fxc(shader) =>",
          `            CompiledShader::Precompiled(bytes) => Direct3D12::D3D12_SHADER_BYTECODE {
                pShaderBytecode: bytes.as_ptr().cast(),
                BytecodeLength: bytes.len(),
            },
`,
        );
        break;
      case "src/dx12/shader_compilation.rs":
        inject(
          "    let raw_ep = std::ffi::CString::new(raw_ep)",
          `    if let Some(bytes) = super::xbox_cache::lookup(source, raw_ep, full_stage, compile_flags) {
        return Ok(super::CompiledShader::Precompiled(bytes));
    }
`,
        );
        break;
    }
    write(join(out, file), source);
  }
  if (changes !== 4) throw Error("Incomplete Xbox shader hooks");
  write(
    join(out, "src/dx12/fxc_archive.rs"),
    read(join(import.meta.dir, "../../engine/src/renderer/fxc_archive.rs")),
  );
  write(join(out, "src/dx12/xbox_cache.rs"), read(join(import.meta.dir, "shader-cache.rs")));
}
