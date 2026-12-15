//! Build-time shader assembly. Cross-builds from a non-Windows host
//! reuse it on demand when the host cannot link the Windows compiler.
#[derive(Clone, Copy, PartialEq)]
pub enum Kernel {
    Nis128,
    Nis256,
    Easu,
    Rcas,
}

#[cfg(not(whatever_embedded_fxc))]
impl Kernel {
    pub fn source(self) -> String {
        match self {
            Self::Nis128 | Self::Nis256 => {
                let threads = if self == Self::Nis128 { 128 } else { 256 };
                // FXC promotes the negative first tile origin to uint when
                // adding px/py. Convert back to int before adding the
                // floating offset. Otherwise the top and left taps can
                // sample the opposite edge despite clamp addressing.
                let scaler = include_str!("../../../../vendor/nis/NIS_Scaler.h")
                    .replace(
                        "srcBlockStartX + px + kInputViewportOriginX + kShift",
                        "NVI(srcBlockStartX + px + kInputViewportOriginX) + kShift",
                    )
                    .replace(
                        "srcBlockStartY + py + kInputViewportOriginY + kShift",
                        "NVI(srcBlockStartY + py + kInputViewportOriginY) + kShift",
                    )
                    .replace(
                        "NVU(dstX) > kOutputViewportWidth",
                        "NVU(dstX) >= kOutputViewportWidth",
                    )
                    .replace(
                        "NVU(dstY) > kOutputViewportHeight",
                        "NVU(dstY) >= kOutputViewportHeight",
                    );
                let code = include_str!("../../../../vendor/nis/NIS_Main.hlsl")
                    .replace("#include \"NIS_Scaler.h\"", &scaler);
                // NISOptimizer::NVIDIA_Generic chooses a 32x24 tile and 128
                // threads. AMD_Generic and Intel_Generic use 256 threads.
                format!(
                    "#define NIS_BLOCK_WIDTH 32\n#define NIS_BLOCK_HEIGHT 24\n#define NIS_THREAD_GROUP_SIZE {threads}\n#define NIS_VIEWPORT_SUPPORT 1\n{code}"
                )
            }
            Self::Easu | Self::Rcas => {
                let pass = u32::from(self == Self::Easu);
                let code = include_str!("fsr.hlsl")
                    .replace(
                        "#include \"ffx_a.h\"",
                        include_str!("../../../../vendor/fsr/ffx_a.h"),
                    )
                    .replace(
                        "#include \"ffx_fsr1.h\"",
                        include_str!("../../../../vendor/fsr/ffx_fsr1.h"),
                    );
                format!("#define EASU {pass}\n{code}")
            }
        }
    }
}
