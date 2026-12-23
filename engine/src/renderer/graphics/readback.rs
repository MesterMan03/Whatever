//! Explicit exports and offline graphics tests only. Never map a buffer on normal frames.
use super::super::gpu;
use super::{
    Graphics,
    spec::{Format, Id, Spec},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};

pub(super) struct Export {
    pub id: Option<Id>,
    pub result: OnceLock<Result<(), String>>,
    game: crate::mods::GameInfo,
    path: String,
}
impl Graphics {
    pub(crate) fn png_command(
        &mut self,
        game: &crate::mods::GameInfo,
        owner: &str,
        request: Value,
    ) -> Result<Value> {
        if !self.0.contains_key(owner) && request["action"] == "capturePng" {
            Arc::make_mut(&mut self.0).entry(owner.into()).or_default();
        }
        let rows = self.0.get(owner).context("no graphics resources")?;
        let status = rows.export.as_ref().and_then(|e| e.result.get());
        if request["action"] == "pngStatus" {
            return Ok(match status {
                Some(Ok(())) => json!("saved"),
                Some(Err(message)) => anyhow::bail!("{message}"),
                None if rows.export.is_some() => json!("pending"),
                None => json!("idle"),
            });
        }
        ensure!(
            rows.export.is_none()
                || status.is_some()
                || rows
                    .export
                    .as_ref()
                    .is_some_and(|job| job.id.is_some_and(|id| !rows.rows.contains_key(&id))),
            "PNG export pending"
        );
        let id = if request["action"] == "capturePng" {
            None
        } else {
            let id = Id::try_from(request["id"].as_u64().context("missing target")?)?;
            let image = rows.rows.get(&id).context("unknown graphics target")?;
            ensure!(
                matches!(image.spec.as_ref(),Spec::Target(i) if matches!(i.format,Format::Rgba8Unorm|Format::Rgba8UnormSrgb)),
                "export requires an RGBA8 target"
            );
            Some(id)
        };
        let path = request["path"].as_str().context("expected PNG path")?;
        ensure!(
            path.len() <= 256 && path.ends_with(".png"),
            "expected a .png filename"
        );
        crate::script::resolve_mod_data_path(game, owner, path)?;
        let rows = Arc::make_mut(
            Arc::make_mut(&mut self.0)
                .get_mut(owner)
                .context("missing owner")?,
        );
        rows.export = Some(Arc::new(Export {
            id,
            game: game.clone(),
            path: path.into(),
            result: OnceLock::new(),
        }));
        Ok(Value::Null)
    }
}
impl Export {
    pub fn save(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        t: &wgpu::Texture,
        owner: &str,
    ) -> Result<()> {
        use wgpu::TextureFormat::*;
        ensure!(
            t.usage().contains(wgpu::TextureUsages::COPY_SRC)
                && matches!(
                    t.format(),
                    Rgba8Unorm | Rgba8UnormSrgb | Bgra8Unorm | Bgra8UnormSrgb
                ),
            "presentation surface does not support 8-bit capture"
        );
        ensure!(
            u64::from(t.width()) * u64::from(t.height()) <= 4096 * 4096 * 2,
            "frame too large for PNG export"
        );
        let read = Readback::new(device, t.width(), t.height());
        let mut encoder = device.create_command_encoder(&Default::default());
        read.copy(&mut encoder, t);
        queue.submit([encoder.finish()]);
        let mut bytes = read.finish(device)?;
        if self.id.is_none() {
            let bgra = matches!(t.format(), Bgra8Unorm | Bgra8UnormSrgb);
            for pixel in bytes.as_chunks_mut::<4>().0 {
                if bgra {
                    pixel.swap(0, 2);
                }
                pixel[3] = 255;
            }
        }
        let mut png = Vec::new();
        use image::ImageEncoder;
        image::codecs::png::PngEncoder::new(&mut png).write_image(
            &bytes,
            t.width(),
            t.height(),
            image::ExtendedColorType::Rgba8,
        )?;
        let path = crate::script::resolve_mod_data_path(&self.game, owner, &self.path)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::sandbox::atomic_write(&path, &png)?;
        Ok(())
    }
}

pub(super) struct Readback {
    buffer: wgpu::Buffer,
    pitch: u32,
    width: u32,
    height: u32,
}

impl Readback {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let pitch = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu::buffer(
            device,
            "explicit RGBA8 readback",
            u64::from(pitch) * u64::from(height),
            wgpu::BufferUsages::MAP_READ,
        );
        Self {
            buffer,
            pitch,
            width,
            height,
        }
    }
    pub fn copy(&self, encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture) {
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.pitch),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
    }
    pub fn finish(&self, device: &wgpu::Device) -> Result<Vec<u8>> {
        let (tx, rx) = std::sync::mpsc::channel();
        self.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        device.poll(wgpu::PollType::Wait)?;
        rx.recv()??;
        let mut bytes = Vec::with_capacity((self.width * self.height * 4) as usize);
        for row in self
            .buffer
            .slice(..)
            .get_mapped_range()
            .chunks_exact(self.pitch as usize)
        {
            bytes.extend_from_slice(&row[..self.width as usize * 4]);
        }
        self.buffer.unmap();
        Ok(bytes)
    }
}
