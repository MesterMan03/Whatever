//! Bake the vendor compute shaders for desktop DX12. No device, runtime
//! shader cache or external SDK installation is needed on the build host.
use std::io::{self, Write};

#[cfg(windows)]
#[path = "src/renderer/fxc.rs"]
mod fxc;
#[cfg(windows)]
#[path = "src/renderer/reconstruction/dx12/kernel.rs"]
mod kernel;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut cargo = io::stdout().lock();
    for path in [
        "build.rs",
        "src/renderer/fxc.rs",
        "src/renderer/reconstruction/dx12/kernel.rs",
        "src/renderer/reconstruction/dx12/fsr.hlsl",
        "vendor/nis",
        "vendor/fsr",
    ] {
        writeln!(cargo, "cargo:rerun-if-changed={path}")?;
    }
    #[cfg(target_vendor = "apple")]
    if std::env::var("CARGO_CFG_TARGET_VENDOR")? == "apple" {
        let path = "src/renderer/reconstruction/metalfx.m";
        writeln!(cargo, "cargo:rerun-if-changed={path}")?;
        cc::Build::new()
            .file(path)
            .flag("-fobjc-arc")
            .compile("whatever_metalfx");
        writeln!(cargo, "cargo:rustc-link-lib=framework=Foundation")?;
    }
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS")? == "windows"
        && std::env::var("CARGO_CFG_TARGET_VENDOR")? != "uwp"
    {
        use kernel::Kernel;
        use windows::Win32::Graphics::Direct3D::Fxc::D3DCOMPILE_OPTIMIZATION_LEVEL3;
        let dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").ok_or("missing OUT_DIR")?);
        for (kernel, file) in [
            (Kernel::Nis128, "nis128.dxbc"),
            (Kernel::Nis256, "nis256.dxbc"),
            (Kernel::Easu, "easu.dxbc"),
            (Kernel::Rcas, "rcas.dxbc"),
        ] {
            let code = fxc::compile(
                &kernel.source(),
                "main",
                "cs_5_0",
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
            )?;
            std::fs::write(dir.join(file), code)?;
        }
        writeln!(cargo, "cargo:rustc-cfg=whatever_embedded_fxc")?;
    }
    Ok(())
}
