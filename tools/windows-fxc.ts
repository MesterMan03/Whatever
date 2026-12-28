// Same staging model as the Android emulator overrides. Do not edit the registry.
import { cpSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { execFileSync } from "node:child_process";

export function windowsFxc(target: string) {
  const { packages } = JSON.parse(
    execFileSync(
      "cargo",
      [
        "metadata",
        "--locked",
        "--format-version",
        "1",
        "--filter-platform",
        "x86_64-pc-windows-msvc",
      ],
      { encoding: "utf8", maxBuffer: 32 << 20, windowsHide: true },
    ),
  );
  const pkg = packages.find(
    (p: { name: string; version: string }) => p.name === "wgpu-hal" && p.version === "25.0.2",
  );
  if (!pkg) throw Error("Review Windows FXC caching for the new wgpu-hal version");
  const source = dirname(pkg.manifest_path);
  const out = join(target, "windows-fxc", "wgpu-hal-" + pkg.version);
  if (!existsSync(join(out, "Cargo.toml"))) cpSync(source, out, { recursive: true });
  const save = (file: string, text: string) => {
    const dest = join(out, "src/dx12", file);
    if (!existsSync(dest) || readFileSync(dest, "utf8") !== text) writeFileSync(dest, text);
  };
  const patch = (file: string, changes: [string, string][]) => {
    let text = readFileSync(join(source, "src/dx12", file), "utf8");
    for (const [anchor, add] of changes) {
      if (text.split(anchor).length !== 2) throw Error("Check Windows FXC hook " + file);
      text = text.replace(anchor, () => add + anchor);
    }
    save(file, text);
  };
  patch("mod.rs", [
    ["pub(super) enum CompiledShader {", "mod windows_fxc;\n"],
    ["    Fxc(Direct3D::ID3DBlob),", "    Cached(std::vec::Vec<u8>),\n"],
    [
      "            CompiledShader::Fxc(shader) =>",
      "            CompiledShader::Cached(bytes) => Direct3D12::D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() },\n",
    ],
  ]);
  patch("shader_compilation.rs", [
    [
      "    let raw_ep = std::ffi::CString::new(raw_ep)",
      "    let cache_key = super::windows_fxc::key(source,raw_ep,full_stage,compile_flags);\n    if let Some(bytes)=cache_key.as_ref().and_then(super::windows_fxc::lookup){return Ok(super::CompiledShader::Cached(bytes));}\n",
    ],
    [
      "            Ok(super::CompiledShader::Fxc(shader_data))",
      "            if let Some(key)=cache_key {\n                // The COM blob owns the pointer through this synchronous copy.\n                let bytes=unsafe {std::slice::from_raw_parts(shader_data.GetBufferPointer().cast::<u8>(),shader_data.GetBufferSize())};\n                let _=super::windows_fxc::store(&key,bytes);\n            }\n",
    ],
  ]);
  save("windows_fxc.rs", readFileSync(join(import.meta.dir, "windows-fxc-cache.rs"), "utf8"));
  return ["--config", "paths=" + JSON.stringify([out.replaceAll("\\", "/")])];
}
