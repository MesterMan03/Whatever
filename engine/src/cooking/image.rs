use super::plan::MipFilter;
use super::{Artifact, Assets, Color, Recipe, Source};
use crate::vfs::Vfs;
use anyhow::{Context, Result, ensure};
use image::{ImageReader, RgbaImage};
use std::io::Cursor;

/// Contiguous RGBA8 levels, largest first. The exact same representation uploads
/// on desktop, mobile, consoles and WebGPU without a PNG decoder on a cache hit.
pub(crate) struct Pixels {
    pub size: [u32; 2],
    pub levels: u32,
    pub data: Vec<u8>,
}

fn length([mut w, mut h]: [u32; 2], levels: u32) -> Result<usize> {
    ensure!(
        w > 0 && h > 0 && w <= 16384 && h <= 16384 && levels > 0 && levels <= w.max(h).ilog2() + 1,
        "invalid texture dimensions or mip count"
    );
    let mut total = 0u64;
    for _ in 0..levels {
        total += u64::from(w) * u64::from(h) * 4;
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    ensure!(total <= 224 << 20, "decoded texture exceeds 224 MiB");
    Ok(total as usize)
}

impl Artifact for Pixels {
    fn encode(&self) -> Result<Option<Vec<u8>>> {
        let mut bytes = Vec::with_capacity(12 + self.data.len());
        for v in [self.size[0], self.size[1], self.levels] {
            bytes.extend(v.to_le_bytes());
        }
        bytes.extend_from_slice(&self.data);
        Ok(Some(bytes))
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let (header, data) = bytes.split_at_checked(12).context("short texture header")?;
        let [w, h, levels] = bytemuck::pod_read_unaligned::<[u32; 3]>(header).map(u32::from_le);
        ensure!(
            length([w, h], levels)? == data.len(),
            "invalid texture payload"
        );
        Ok(Self {
            size: [w, h],
            levels,
            data: data.to_vec(),
        })
    }
}

pub(super) fn linear_table() -> &'static [f32; 256] {
    static TABLE: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    })
}

pub(super) fn encode(v: f32) -> u8 {
    let v = if v <= 0.0031308 {
        12.92 * v
    } else {
        1.055 * v.powf(1. / 2.4) - 0.055
    };
    (v * 255.).round() as u8
}

// Area averaging includes the last row/column for odd dimensions. Filter
// sRGB in linear light with premultiplied alpha to avoid translucent fringes.
// A linear data map has four independent channels.
fn reduce(src: &[u8], w: usize, h: usize, recipe: Recipe, out: &mut [u8]) {
    let color = recipe.color;
    let rms = recipe.mip_filter == MipFilter::Rms;
    let nw = (w / 2).max(1);
    let nh = (h / 2).max(1);
    let linear = linear_table();
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0.; 4];
            let mut n = 0.;
            let mut plain = [0.; 3];
            let mut weight = 0f64;
            for j in y * h / nh..(y + 1) * h / nh {
                for i in x * w / nw..(x + 1) * w / nw {
                    let p = &src[(j * w + i) * 4..][..4];
                    let a = p[3] as f64;
                    let alpha = if recipe.independent_alpha || color == Color::Linear {
                        1.
                    } else {
                        a
                    };
                    weight += alpha;
                    for k in 0..3 {
                        let v = p[k] as f64;
                        plain[k] += v;
                        let value = if rms {
                            v * v
                        } else if color == Color::Srgb {
                            linear[p[k] as usize] as f64
                        } else {
                            v
                        };
                        sum[k] += value * alpha;
                    }
                    sum[3] += a;
                    n += 1.;
                }
            }
            let p = &mut out[(y * nw + x) * 4..][..4];
            for k in 0..3 {
                let v = sum[k] / weight.max(1.);
                p[k] = if weight == 0. {
                    (plain[k] / n).round() as u8
                } else if rms {
                    v.sqrt().round() as u8
                } else if color == Color::Srgb {
                    encode(v as f32)
                } else {
                    v.round() as u8
                };
            }
            p[3] = (sum[3] / n).round() as u8;
        }
    }
}

fn coverage(data: &[u8], threshold: u8, scale: f64) -> f64 {
    data.as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] as f64 * scale >= threshold as f64)
        .count() as f64
        * 4.
        / data.len() as f64
}

fn preserve_coverage(data: &mut [u8], threshold: u8, target: f64) {
    let (mut low, mut high) = (0.82, 1.65);
    for _ in 0..9 {
        let middle = (low + high) * 0.5;
        if coverage(data, threshold, middle) < target {
            low = middle;
        } else {
            high = middle;
        }
    }
    for p in data.as_chunks_mut::<4>().0 {
        p[3] = (p[3] as f64 * high).round() as u8;
    }
}

impl Pixels {
    pub fn from_image(image: RgbaImage, recipe: Recipe) -> Result<Self> {
        recipe.validate()?;
        let (w, h) = image.dimensions();
        let image = match recipe.size {
            Some([x, y]) if [w, h] != [x, y] => super::resize::resize(&image, [x, y], recipe),
            _ => image,
        };
        let (w, h) = image.dimensions();
        let levels = if recipe.mipmaps {
            w.max(h).ilog2() + 1
        } else {
            1
        };
        let total = length([w, h], levels)?;
        let mut data = image.into_raw();
        data.try_reserve_exact(total - data.len())?;
        let opacity = recipe.alpha_coverage.map(|t| (t, coverage(&data, t, 1.)));
        let mut start = 0;
        let (mut width, mut height) = (w as usize, h as usize);
        for _ in 1..levels {
            let end = data.len();
            data.resize(end + (width / 2).max(1) * (height / 2).max(1) * 4, 0);
            let (src, dst) = data.split_at_mut(end);
            reduce(&src[start..], width, height, recipe, dst);
            if let Some((threshold, target)) = opacity
                && width >= 8
            {
                preserve_coverage(dst, threshold, target);
            }
            start = end;
            width = (width / 2).max(1);
            height = (height / 2).max(1);
        }
        Ok(Self {
            size: [w, h],
            levels,
            data,
        })
    }

    pub(crate) fn decode_image(bytes: &[u8]) -> Result<RgbaImage> {
        let reader = || ImageReader::new(Cursor::new(bytes)).with_guessed_format();
        let (w, h) = reader()?.into_dimensions()?;
        length([w, h], 1)?;
        let mut reader = reader()?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(256 << 20);
        reader.limits(limits);
        Ok(reader.decode().context("decode texture")?.into_rgba8())
    }

    pub fn import(bytes: &[u8], recipe: Recipe) -> Result<Self> {
        Self::from_image(Self::decode_image(bytes)?, recipe)
    }
}

impl Assets {
    /// Graphics buffers use mip-major order. Shader-facing array uploads can
    /// instead stream individual cached layers straight to GPU memory.
    pub(crate) fn material_bytes(
        &self,
        vfs: &dyn Vfs,
        uri: &str,
        owner: Option<&str>,
        first: u32,
    ) -> Result<Vec<u8>> {
        let mat = self
            .materials
            .get(uri)
            .with_context(|| format!("unknown material {uri}"))?;
        let recipe = mat.settings;
        if let Some(grid) = &mat.grid {
            ensure!(first == 0, "grid has a single level");
            if let Some(owner) = owner {
                ensure!(
                    grid.tiles
                        .iter()
                        .all(|t| crate::vfs::VfsPath::parse(t).is_some_and(|p| p.mod_id == owner)),
                    "graphics texture tiles must belong to the calling mod"
                );
            }
            return Ok(self.pixels(vfs, uri, recipe)?.data);
        }
        ensure!(mat.array(), "expected a layered or grid material");
        let [w, h] = recipe.size.context("array material requires dimensions")?;
        let levels = if recipe.mipmaps {
            w.max(h).ilog2() + 1
        } else {
            1
        };
        ensure!(first < levels, "invalid starting mip");
        let size: u64 = (first..levels)
            .map(|l| {
                u64::from((w >> l).max(1))
                    * u64::from((h >> l).max(1))
                    * 4
                    * mat.layers.len() as u64
            })
            .sum();
        ensure!(size <= 384 << 20, "material array too large");
        let mut bytes = vec![0; size as usize];
        for (i, layer) in mat.layers.iter().enumerate() {
            let input = crate::vfs::VfsPath::parse(&layer.texture).context("invalid layer URI")?;
            ensure!(
                owner.is_none_or(|o| input.mod_id == o),
                "graphics texture layers must belong to the calling mod"
            );
            let pixels = self.pixels(vfs, &layer.texture, recipe)?;
            ensure!(
                pixels.size == [w, h] && pixels.levels == levels,
                "incompatible material image"
            );
            let mut start = 0;
            let mut offset = 0;
            for level in 0..levels {
                let n = ((w >> level).max(1) * (h >> level).max(1) * 4) as usize;
                if level >= first {
                    let pos = offset + i * n;
                    bytes[pos..pos + n].copy_from_slice(&pixels.data[start..start + n]);
                    offset += mat.layers.len() * n;
                }
                start += n;
            }
        }
        Ok(bytes)
    }

    pub(crate) fn pixels(&self, vfs: &dyn Vfs, uri: &str, recipe: Recipe) -> Result<Pixels> {
        if let Some(image) = self.ready_pixels(uri, recipe) {
            return Ok(image);
        }
        if let Some(grid) = self.materials.get(uri).and_then(|m| m.grid.as_ref()) {
            return grid.build(self, vfs, uri, recipe);
        }
        let source = Source::open(vfs, uri)?;
        self.load_pixels(vfs, uri, recipe, source)
    }

    pub(super) fn load_pixels(
        &self,
        vfs: &dyn Vfs,
        uri: &str,
        recipe: Recipe,
        source: Source,
    ) -> Result<Pixels> {
        // Sampling modes are GPU state, only nearest vs filtered resizing
        // changes the stored pixels.
        let settings = (
            recipe.size,
            recipe.color,
            recipe.mipmaps,
            recipe.mip_filter,
            recipe.independent_alpha,
            recipe.alpha_coverage,
            recipe.size.is_some() && recipe.filter == super::Filter::Nearest,
        );
        self.store
            .get(uri, "rgba8-v3", settings, &[source.id], || {
                Pixels::import(&source.read(vfs)?, recipe)
            })
            .with_context(|| format!("cook texture '{uri}'"))
    }
}
