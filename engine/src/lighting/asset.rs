//! A directional irradiance lattice with visibility along all six axes.
//! Each sample uses 24 bytes. Files include a version and payload digest.
//! VFS inputs are validated before using counts or uploading to the GPU.
use crate::ecs::LightVolume;
use anyhow::{Result, ensure};
use glam::Vec3;
#[cfg(not(target_os = "ios"))]
use sha2::{Digest, Sha256};
#[cfg(target_os = "ios")]
use whatever_script_vm::apple_hash::Sha256;

pub const MAX_PROBES: usize = 1_048_576;
const MAGIC: &[u8; 8] = b"WLIGHT\0\x01";
const META: usize = 8 + 32;
const HEADER: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub min: Vec3,
    pub step: Vec3,
    pub dims: [u32; 3],
}

impl Grid {
    pub fn new(center: Vec3, settings: &LightVolume) -> Result<Self> {
        let size = Vec3::from(settings.size);
        let spacing = settings.spacing;
        ensure!(
            spacing.is_finite() && spacing > 0. && size.is_finite() && size.min_element() > 0.,
            "light volume size and spacing must be finite and positive"
        );
        ensure!(
            settings.indirect.is_finite() && (0.0..=1.0).contains(&settings.indirect),
            "indirect reflectance must be between zero and one"
        );
        let cells = (size / spacing).ceil().max(Vec3::ONE);
        ensure!(
            cells.max_element() < MAX_PROBES as f32,
            "too many cells on one axis"
        );
        let grid = Self {
            min: center - size * 0.5,
            step: size / cells,
            dims: cells.to_array().map(|n| n as u32 + 1),
        };
        grid.validate()?;
        Ok(grid)
    }

    fn validate(&self) -> Result<usize> {
        ensure!(
            self.min.is_finite()
                && self.step.is_finite()
                && self.step.min_element() > 0.
                && self.step.recip().is_finite(),
            "invalid light volume bounds"
        );
        let mut count = 1;
        for d in self.dims {
            ensure!(
                d >= 2 && (d as usize) <= MAX_PROBES / count,
                "invalid light volume dimensions {:?}, limit is {MAX_PROBES} probes. Increase spacing or reduce the volume",
                self.dims
            );
            count *= d as usize;
        }
        let max = self.min + self.step * Vec3::from(self.dims.map(|d| (d - 1) as f32));
        ensure!(
            max.is_finite() && self.min.cmplt(max).all(),
            "degenerate light volume"
        );
        Ok(count)
    }

    pub fn count(&self) -> usize {
        self.dims.iter().map(|v| *v as usize).product()
    }
    pub fn position(&self, index: usize) -> Vec3 {
        let [w, h, _] = self.dims.map(|d| d as usize);
        self.min
            + self.step
                * Vec3::new(
                    (index % w) as f32,
                    ((index / w) % h) as f32,
                    (index / w / h) as f32,
                )
    }
}

/// Payload starts with three vec4s (minimum + gain, inverse cell size,
/// dimensions). The fourth dimension enables sampling in clustered WGSL.
#[derive(Debug)]
pub struct BakedVolume {
    pub grid: Grid,
    pub(crate) samples: Vec<[u32; 6]>,
}

impl BakedVolume {
    pub fn samples(&self) -> &[[u32; 6]] {
        &self.samples
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        ensure!(
            self.grid.validate()? == self.samples.len(),
            "light volume sample count mismatch"
        );
        let mut output = Vec::with_capacity(META + HEADER + 24 * self.samples.len());
        output.extend_from_slice(MAGIC);
        output.extend_from_slice(&[0; 32]);
        for v in self
            .grid
            .min
            .extend(1.)
            .to_array()
            .into_iter()
            .chain(self.grid.step.recip().extend(0.).to_array())
        {
            output.extend_from_slice(&v.to_le_bytes());
        }
        for d in self.grid.dims.into_iter().chain([1]) {
            output.extend_from_slice(&d.to_le_bytes());
        }
        for word in self.samples.iter().flatten() {
            output.extend_from_slice(&word.to_le_bytes());
        }
        let hash = Sha256::digest(&output[META..]);
        output[8..META].copy_from_slice(&hash);
        Ok(output)
    }

    pub fn payload(bytes: &[u8]) -> Result<(Grid, &[u8])> {
        ensure!(
            (META + HEADER..=META + HEADER + 24 * MAX_PROBES).contains(&bytes.len())
                && bytes.starts_with(MAGIC),
            "unsupported or malformed .wlight"
        );
        let payload = &bytes[META..];
        let mut words = [0; 12];
        for (i, d) in payload[..HEADER].as_chunks::<4>().0.iter().enumerate() {
            words[i] = u32::from_le_bytes(*d);
        }
        let v = words.map(f32::from_bits);
        let grid = Grid {
            min: Vec3::from_slice(&v[..3]),
            step: Vec3::from_slice(&v[4..7]).recip(),
            dims: [words[8], words[9], words[10]],
        };
        let count = grid.validate()?;
        ensure!(
            v[3] == 1. && words[7] == 0 && words[11] == 1 && payload.len() == HEADER + count * 24,
            "light volume metadata or byte count mismatch"
        );
        ensure!(
            Sha256::digest(payload)[..] == bytes[8..META],
            "light volume checksum failed"
        );
        Ok((grid, payload))
    }
}
