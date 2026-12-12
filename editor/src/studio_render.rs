//! Small test-only rasterizer for egui's actual clipped output. Tests never
//! allocate a desktop window, request a graphics adapter or touch the clipboard.
use anyhow::{Context, Result};
use egui::{
    ColorImage, FullOutput, Rect, TextureId, Vec2,
    epaint::{ImageData, Primitive, Vertex},
    pos2,
};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Canvas {
    textures: HashMap<TextureId, ColorImage>,
}
impl Canvas {
    pub fn update(&mut self, frame: &FullOutput) {
        for (id, delta) in &frame.textures_delta.set {
            let ImageData::Color(source) = &delta.image;
            if let Some([x, y]) = delta.pos {
                if let Some(tex) = self.textures.get_mut(id) {
                    let w = tex.width();
                    for (n, row) in source.pixels.chunks_exact(source.width()).enumerate() {
                        let start = (y + n) * w + x;
                        tex.pixels[start..start + row.len()].copy_from_slice(row);
                    }
                }
            } else {
                self.textures.insert(*id, source.as_ref().clone());
            }
        }
    }

    pub fn free(&mut self, frame: &FullOutput) {
        for id in &frame.textures_delta.free {
            self.textures.remove(id);
        }
    }

    pub fn png(
        &self,
        ctx: &egui::Context,
        frame: &FullOutput,
        width: usize,
        height: usize,
    ) -> Result<Vec<u8>> {
        let mut pixels = vec![0u8; width * height * 4];
        for alpha in pixels.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        let screen = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
        for batch in ctx.tessellate(frame.shapes.clone(), frame.pixels_per_point) {
            let Primitive::Mesh(mesh) = batch.primitive else {
                continue;
            };
            let tex = self
                .textures
                .get(&mesh.texture_id)
                .context("missing egui texture")?;
            let clip = batch.clip_rect.intersect(screen);
            if !clip.is_positive() {
                continue;
            }
            for tri in mesh.indices.chunks_exact(3) {
                let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| mesh.vertices[i as usize]);
                triangle(&mut pixels, width, clip, tex, a, b, c);
            }
        }
        super::engine::mods::encode_png(width as u32, height as u32, &pixels)
    }
}
fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}
fn inside(value: f32, edge: Vec2) -> bool {
    value > 0. || (value == 0. && (edge.y < 0. || (edge.y == 0. && edge.x > 0.)))
}
fn triangle(
    frame: &mut [u8],
    width: usize,
    clip: Rect,
    tex: &ColorImage,
    a: Vertex,
    mut b: Vertex,
    mut c: Vertex,
) {
    let area = cross(b.pos - a.pos, c.pos - a.pos);
    if area.abs() < 0.00001 {
        return;
    }
    if area < 0. {
        std::mem::swap(&mut b, &mut c);
    }
    let area = area.abs();
    let min = a.pos.min(b.pos).min(c.pos).max(clip.min);
    let max = a.pos.max(b.pos).max(c.pos).min(clip.max);
    let ab = b.pos - a.pos;
    let bc = c.pos - b.pos;
    let ca = a.pos - c.pos;
    let colors = [a, b, c].map(|v| v.color.to_array().map(f32::from));
    let constant = a.uv == b.uv && a.uv == c.uv && a.uv == egui::epaint::WHITE_UV;
    for y in min.y.floor() as usize..max.y.ceil() as usize {
        for x in min.x.floor() as usize..max.x.ceil() as usize {
            let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
            let u = cross(bc, p - b.pos);
            let v = cross(ca, p - c.pos);
            let w = cross(ab, p - a.pos);
            if !inside(u, bc) || !inside(v, ca) || !inside(w, ab) {
                continue;
            }
            let [u, v, w] = [u, v, w].map(|f| f / area);
            let sample = if constant {
                [255; 4]
            } else {
                let uv = a.uv.to_vec2() * u + b.uv.to_vec2() * v + c.uv.to_vec2() * w;
                let tx = ((uv.x * tex.width() as f32) as usize).min(tex.width() - 1);
                let ty = ((uv.y * tex.height() as f32) as usize).min(tex.height() - 1);
                tex[(tx, ty)].to_array()
            };
            let source = |k: usize| {
                (colors[0][k] * u + colors[1][k] * v + colors[2][k] * w) * f32::from(sample[k])
                    / 255.
            };
            let dest = (y * width + x) * 4;
            let keep = 1. - source(3) / 255.;
            for k in 0..3 {
                frame[dest + k] = (source(k) + f32::from(frame[dest + k]) * keep).round() as u8;
            }
        }
    }
}
