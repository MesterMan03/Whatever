//! The same Shader Model 5 programs run on every supported DX12 feature level.
use super::kernel::Kernel;
use anyhow::{Context, Result, ensure};

impl Kernel {
    #[cfg(whatever_embedded_fxc)]
    pub fn bytecode(self) -> Result<&'static [u8]> {
        Ok(match self {
            Self::Nis128 => include_bytes!(concat!(env!("OUT_DIR"), "/nis128.dxbc")),
            Self::Nis256 => include_bytes!(concat!(env!("OUT_DIR"), "/nis256.dxbc")),
            Self::Easu => include_bytes!(concat!(env!("OUT_DIR"), "/easu.dxbc")),
            Self::Rcas => include_bytes!(concat!(env!("OUT_DIR"), "/rcas.dxbc")),
        })
    }

    #[cfg(not(whatever_embedded_fxc))]
    pub fn bytecode(self) -> Result<&'static [u8]> {
        use crate::renderer::fxc;
        use std::sync::OnceLock;
        use windows::Win32::Graphics::Direct3D::Fxc::D3DCOMPILE_OPTIMIZATION_LEVEL3;
        type Code = OnceLock<Result<Vec<u8>, String>>;
        static NIS_128: Code = OnceLock::new();
        static NIS_256: Code = OnceLock::new();
        static EASU: Code = OnceLock::new();
        static RCAS: Code = OnceLock::new();
        let slot = match self {
            Self::Nis128 => &NIS_128,
            Self::Nis256 => &NIS_256,
            Self::Easu => &EASU,
            Self::Rcas => &RCAS,
        };
        slot.get_or_init(|| {
            fxc::compile(
                &self.source(),
                "main",
                "cs_5_0",
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
            )
            .map_err(|e| format!("{e:#}"))
        })
        .as_deref()
        .map_err(|s| anyhow::anyhow!("{s}"))
    }

    pub fn groups(self, [w, h]: [u32; 2]) -> (u32, u32) {
        match self {
            Self::Nis128 | Self::Nis256 => (w.div_ceil(32), h.div_ceil(24)),
            _ => (w.div_ceil(16), h.div_ceil(16)),
        }
    }
}

/// Use the SDK's exact 64 phases × 8 coefficients. Read once at pipeline
/// creation. Keeping the original table avoids a duplicate generated asset.
pub(super) fn coefficients(table: &str) -> Result<Vec<f32>> {
    let source = include_str!("../../../../vendor/nis/NIS_Config.h");
    let prefix = format!("constexpr float {table}[kPhaseCount][kFilterSize] = {{");
    let (_, values) = source
        .split_once(&prefix)
        .context("missing NIS coefficients")?;
    let (values, _) = values.split_once("};").context("incomplete NIS table")?;
    let data: Vec<f32> = values
        .split([',', '{', '}'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.trim_end_matches('f').parse())
        .collect::<Result<_, _>>()?;
    ensure!(
        data.len() == 512 && data.iter().all(|n| n.is_finite()),
        "invalid NIS table"
    );
    Ok(data)
}

pub(super) const WORDS: usize = 28;
pub(super) type Parameters = [u32; WORDS];

/// SDR, full viewport variant of NVScalerUpdateConfig (NIS_Config.h).
pub(super) fn nis(input: [u32; 2], output: [u32; 2], sharpness: f32) -> Parameters {
    let [x, y] = input.map(|v| v as f32);
    let [w, h] = output.map(|v| v as f32);
    let delta = sharpness.clamp(0., 1.) - 0.5;
    let (min, max) = if delta >= 0. {
        (1.25, 1.25)
    } else {
        (1., 1.75)
    };
    let strength = (0.4 + delta * min * 1.2).max(0.);
    let limit = (0.14 + delta * min * 0.32).max(0.1);
    let mut constants = [0; WORDS];
    constants[..18].copy_from_slice(
        &[
            2. * 1127. / 1024.,
            64. / 1024.,
            2.,
            1. / 8.,
            1.,
            1. / 255.,
            0.45,
            1. / (0.9 - 0.45),
            strength,
            1.6 + delta * max * 1.8 - strength,
            limit,
            0.5 + delta * min * 0.6 - limit,
            x / w,
            y / h,
            w.recip(),
            h.recip(),
            x.recip(),
            y.recip(),
        ]
        .map(f32::to_bits),
    );
    constants[20..22].copy_from_slice(&input);
    constants[24..26].copy_from_slice(&output);
    constants
}

/// FsrEasuCon for a full texture. The half-pixel translation is necessary for
/// odd-sized inputs and to avoid a phase shift compared to native rendering.
pub(super) fn easu(input: [u32; 2], output: [u32; 2]) -> Parameters {
    let [x, y] = input.map(|v| v as f32);
    let [sx, sy] = output.map(|v| (v as f32).recip());
    let (u, v) = (x.recip(), y.recip());
    let mut constants = [0; WORDS];
    constants[..16].copy_from_slice(
        &[
            x * sx,
            y * sy,
            0.5 * x * sx - 0.5,
            0.5 * y * sy - 0.5,
            u,
            v,
            u,
            -v,
            -u,
            2. * v,
            u,
            2. * v,
            0.,
            4. * v,
            0.,
            0.,
        ]
        .map(f32::to_bits),
    );
    constants[16..18].copy_from_slice(&output);
    constants
}

pub(super) fn rcas(output: [u32; 2], sharpness: f32) -> Parameters {
    let mut constants = [0; WORDS];
    // FsrRcasCon consumes stops and stores the linear gain in word zero.
    // Our slider is already linear. Zero bypasses the second pass entirely.
    constants[0] = sharpness.clamp(0., 1.).to_bits();
    constants[16..18].copy_from_slice(&output);
    constants
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sdk_shaders_compile_and_coefficients_match() -> Result<()> {
        for pass in [Kernel::Nis128, Kernel::Nis256, Kernel::Easu, Kernel::Rcas] {
            assert!(pass.bytecode()?.starts_with(b"DXBC"));
        }
        let weights = coefficients("coef_scale")?;
        assert_eq!(&weights[0..4], &[0., 0., 1., 0.]);
        assert_eq!(coefficients("coef_usm")?.len(), 512);
        let c = nis([1280, 720], [1920, 1080], 0.5);
        assert_eq!(f32::from_bits(c[12]), 2. / 3.);
        assert_eq!(c[20..26], [1280, 720, 0, 0, 1920, 1080]);
        assert_eq!(Kernel::Nis128.groups([1921, 1081]), (61, 46));
        assert_eq!(Kernel::Easu.groups([1921, 1081]), (121, 68));
        let c = easu([960, 540], [1920, 1080]);
        assert_eq!(f32::from_bits(c[2]), -0.25);
        assert_eq!(rcas([1280, 720], 0.4)[0], 0.4f32.to_bits());
        Ok(())
    }
}
