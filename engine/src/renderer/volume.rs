//! One resident light volume. Rebind only on a scene or asset change.
use super::WgpuContext;
use crate::{
    ecs::LightVolume,
    lighting::BakedVolume,
    vfs::{Vfs, VfsPath},
};
use anyhow::{Context, Result, ensure};
use wgpu::util::DeviceExt;

// Add one byte per cell to the in-memory resource. The six low bits
// describe which directional lobes have any light at the eight corners.
// Bit 6 marks cells that may need the visibility rejection branch.
// Leave disk format and quantization unchanged.
fn accelerate(payload: &[u8], dims: [u32; 3]) -> Vec<u8> {
    let [nx, ny, nz] = dims.map(|x| x as usize);
    let count = nx * ny * nz;
    let mut bytes = Vec::with_capacity(payload.len() + count.next_multiple_of(4));
    bytes.extend_from_slice(payload);
    bytes[44..48].copy_from_slice(&2u32.to_le_bytes());
    bytes.resize(payload.len() + count.next_multiple_of(4), 0);
    let masks = &mut bytes[payload.len()..];
    for (i, sample) in payload[48..].as_chunks::<24>().0.iter().enumerate() {
        let mut flags = 0u8;
        for (dir, lobe) in sample.as_chunks::<4>().0.iter().enumerate() {
            flags |= (u8::from((lobe[0] | lobe[1] | lobe[2]) != 0)) << dir;
            flags |= u8::from(lobe[3] != 255) << 6;
        }
        masks[i] = flags;
    }
    // A lower corner is guaranteed to have a neighbor in each direction.
    // Forward sweeps propagate the OR of all eight corners to that cell.
    // Upper-edge scratch entries are never used as lower corners.
    for offset in [1, nx, nx * ny] {
        for i in 0..count - offset {
            masks[i] |= masks[i + offset];
        }
    }
    bytes
}

pub(super) struct VolumeBuffer {
    pub gpu: wgpu::Buffer,
    path: Option<String>,
    gain: f32,
    pub count: u32,
    pub dirty: bool,
}

impl VolumeBuffer {
    pub fn new(ctx: &WgpuContext) -> Self {
        Self {
            gpu: buffer(&ctx.device, &[0; 72]),
            path: None,
            gain: 1.,
            count: 0,
            dirty: false,
        }
    }
    fn load(&mut self, ctx: &WgpuContext, vfs: &dyn Vfs, uri: &str) -> Result<()> {
        let path = VfsPath::parse(uri).context("expected a light volume VFS path")?;
        ensure!(path.path.ends_with(".wlight"), "expected a .wlight asset");
        let bytes = vfs.read(&path)?;
        let (grid, payload) = BakedVolume::payload(&bytes)?;
        let payload = accelerate(payload, grid.dims);
        ensure!(
            payload.len() <= ctx.device.limits().max_storage_buffer_binding_size as usize,
            "light volume exceeds device storage limit"
        );
        self.gpu = buffer(&ctx.device, &payload);
        self.count = grid.count() as u32;
        self.gain = 1.;
        Ok(())
    }
    pub fn sync(&mut self, ctx: &WgpuContext, vfs: &dyn Vfs, volume: Option<&LightVolume>) -> bool {
        let path = volume.map(|v| v.asset.as_str());
        let reload = self.dirty || path != self.path.as_deref();
        if reload {
            self.dirty = false;
            self.path = path.map(str::to_owned);
            self.count = 0;
            if let Some(uri) = path
                && let Err(error) = self.load(ctx, vfs, uri)
            {
                tracing::warn!(
                    uri,
                    "could not load lighting, using realtime fallback: {error:#}"
                );
            }
            if self.count == 0 {
                self.gpu = buffer(&ctx.device, &[0; 72]);
            }
        }
        let gain = volume.map_or(1., |v| {
            if v.gain.is_finite() {
                v.gain.max(0.)
            } else {
                1.
            }
        });
        if self.count > 0 && self.gain != gain {
            ctx.queue.write_buffer(&self.gpu, 12, &gain.to_le_bytes());
            self.gain = gain;
        }
        reload
    }
}
fn buffer(device: &wgpu::Device, bytes: &[u8]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("baked directional lighting"),
        contents: bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
    })
}

pub(super) fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    global: &wgpu::Buffer,
    masks: &wgpu::Buffer,
    local: &wgpu::Buffer,
    volume: &VolumeBuffer,
    shadows: &super::shadows::ShadowMaps,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("lighting_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: global.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: masks.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: local.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: volume.gpu.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&shadows.view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::Sampler(&shadows.sampler),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: shadows.matrices.as_entire_binding(),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn corner_masks_are_exact_and_keep_disk_layout_intact() {
        let mut file = vec![0u8; 48 + 24 * 60];
        for i in 0..60 * 6 {
            file[48 + 4 * i + 3] = 255;
        }
        // One nonzero red sample, one wall and one faint blue contribution.
        file[48 + 24 * 26 + 4] = 1;
        file[48 + 24 * 10 + 3] = 253;
        file[48 + 24 * 59 + 22] = 1;
        let packed = super::accelerate(&file, [5, 3, 4]);
        assert_eq!(packed[44], 2);
        assert_eq!(&packed[48..file.len()], &file[48..]);
        let mask = &packed[file.len()..];
        for z in 0..3 {
            for y in 0..2 {
                for x in 0..4 {
                    let i = x + 5 * y + 15 * z;
                    let ids = [i, i + 1, i + 5, i + 6, i + 15, i + 16, i + 20, i + 21];
                    let expected = (u8::from(ids.contains(&26)) * 2)
                        | (u8::from(ids.contains(&10)) * 64)
                        | (u8::from(ids.contains(&59)) * 32);
                    assert_eq!(mask[i], expected, "cell {x},{y},{z}");
                }
            }
        }
    }
}
