//! Resample in linear light and associate opacity before interpolation. A row
//! cache bounds temporary memory even when a very wide image replaces a tall
//! texture. Never allocate a full-resolution floating point copy of a mod image.
use super::{
    Color, Filter, Recipe,
    image::{encode, linear_table},
};
use glam::Vec4;
use image::{Rgba, RgbaImage};

struct Kernel {
    start: usize,
    weights: Vec<f32>,
}

fn kernels(input: usize, output: usize) -> Vec<Kernel> {
    let ratio = input as f64 / output as f64;
    let scale = ratio.max(1.);
    let sinc = |x: f64| if x.abs() < 1e-10 { 1. } else { x.sin() / x };
    (0..output)
        .map(|i| {
            if input == output || input == 1 {
                return Kernel {
                    start: i.min(input - 1),
                    weights: vec![1.],
                };
            }
            let center = (i as f64 + 0.5) * ratio - 0.5;
            let start = (center - 3. * scale).ceil().max(0.) as usize;
            let end = ((center + 3. * scale).floor() as usize + 1).min(input);
            let mut weights: Vec<_> = (start..end)
                .map(|x| {
                    let p = std::f64::consts::PI * (x as f64 - center) / scale;
                    (sinc(p) * sinc(p / 3.)) as f32
                })
                .collect();
            let sum = weights.iter().sum::<f32>();
            for w in &mut weights {
                *w /= sum;
            }
            Kernel { start, weights }
        })
        .collect()
}

pub(super) fn resize(src: &RgbaImage, [width, height]: [u32; 2], recipe: Recipe) -> RgbaImage {
    let (w, h) = src.dimensions();
    if recipe.filter == Filter::Nearest {
        return RgbaImage::from_fn(width, height, |x, y| {
            *src.get_pixel(
                (2 * x + 1) * w / (2 * width),
                (2 * y + 1) * h / (2 * height),
            )
        });
    }
    // Apply the stronger reduction first to minimize the intermediate work.
    let transpose = width * h > height * w;
    let (sw, sh, dw, dh) = if transpose {
        (h, w, height, width)
    } else {
        (w, h, width, height)
    };
    let (sw, sh, dw, dh) = (sw as usize, sh as usize, dw as usize, dh as usize);
    let at = |x: usize, y: usize| {
        if transpose {
            (y as u32, x as u32)
        } else {
            (x as u32, y as u32)
        }
    };
    let x_filters = kernels(sw, dw);
    let y_filters = kernels(sh, dh);
    let srgb = recipe.color == Color::Srgb;
    let opacity = srgb && !recipe.independent_alpha;
    let lut = linear_table();
    let mut dst = RgbaImage::new(width, height);
    let mut source = vec![Vec4::ZERO; sw];
    let mut row = vec![Vec4::ZERO; dw];
    let taps = y_filters.iter().map(|k| k.weights.len()).max().unwrap_or(1);
    let count = taps.min((8 << 20) / (dw * size_of::<Vec4>())).max(1);
    let mut cache = vec![(usize::MAX, vec![Vec4::ZERO; dw]); count];
    for (y, filter) in y_filters.iter().enumerate() {
        row.fill(Vec4::ZERO);
        for (i, &weight) in filter.weights.iter().enumerate() {
            let sy = filter.start + i;
            let (cached, values) = &mut cache[sy % count];
            if *cached != sy {
                for (x, pixel) in source.iter_mut().enumerate() {
                    let (u, v) = at(x, sy);
                    let [r, g, b, a] = src.get_pixel(u, v).0;
                    let alpha = a as f32 / 255.;
                    let weight = if opacity { alpha } else { 1. };
                    let decode = |byte: u8| {
                        if srgb {
                            lut[byte as usize] * weight
                        } else {
                            byte as f32 / 255.
                        }
                    };
                    *pixel = Vec4::new(decode(r), decode(g), decode(b), alpha);
                }
                for (v, k) in values.iter_mut().zip(&x_filters) {
                    *v = source[k.start..]
                        .iter()
                        .zip(&k.weights)
                        .fold(Vec4::ZERO, |acc, (&p, &w)| acc + p * w);
                }
                *cached = sy;
            }
            for (p, &v) in row.iter_mut().zip(values.iter()) {
                *p += v * weight;
            }
        }
        for (x, &v) in row.iter().enumerate() {
            let byte = |n: f32| (n * 255.).round() as u8;
            let alpha = byte(v.w);
            let convert = |n: f32| {
                if !srgb {
                    byte(n)
                } else if !opacity {
                    encode(n)
                } else if alpha == 0 {
                    0
                } else {
                    encode(n / v.w)
                }
            };
            let (u, vv) = at(x, y);
            dst.put_pixel(
                u,
                vv,
                Rgba([convert(v.x), convert(v.y), convert(v.z), alpha]),
            );
        }
    }
    dst
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resampling_obeys_opacity_color_and_axis_order() {
        let red = Rgba([255, 0, 0, 255]);
        let hidden = Rgba([0, 255, 0, 0]);
        for (w, h) in [(2, 1), (1, 2)] {
            let src = RgbaImage::from_fn(w, h, |x, y| if x + y == 0 { red } else { hidden });
            let pixel = |r| resize(&src, [1, 1], r).get_pixel(0, 0).0;
            assert_eq!(pixel(Recipe::default()), [255, 0, 0, 128]);
            assert_eq!(
                pixel(Recipe {
                    color: Color::Linear,
                    ..Default::default()
                }),
                [128, 128, 0, 128]
            );
            assert_eq!(
                pixel(Recipe {
                    independent_alpha: true,
                    ..Default::default()
                }),
                [188, 188, 0, 128]
            );
            assert_eq!(
                pixel(Recipe {
                    filter: Filter::Nearest,
                    ..Default::default()
                }),
                hidden.0
            );
        }
        let strip = RgbaImage::from_pixel(1, 16384, red);
        assert!(
            resize(&strip, [8192, 1], Recipe::default())
                .pixels()
                .all(|p| *p == red)
        );
    }
}
