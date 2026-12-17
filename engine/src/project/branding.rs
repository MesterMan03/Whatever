use super::Project;
use anyhow::{Context, ensure};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::path::Path;

/// Vector-like engine mark rasterized at the requested icon size, without external tools.
pub fn default_icon_rgba(size: u32) -> Vec<u8> {
    let points = [
        (0.21_f32, 0.28_f32),
        (0.32, 0.72),
        (0.5, 0.44),
        (0.68, 0.72),
        (0.79, 0.28),
    ];
    let mut image = RgbaImage::new(size, size);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let mut sum = [0_f32; 4];
        for sy in 0..4 {
            for sx in 0..4 {
                let px = (x as f32 + (sx as f32 + 0.5) / 4.0) / size as f32;
                let py = (y as f32 + (sy as f32 + 0.5) / 4.0) / size as f32;
                let dx = (px - 0.5).abs() - 0.30;
                let dy = (py - 0.5).abs() - 0.30;
                let inside = (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt()
                    + dx.max(dy).min(0.0)
                    <= 0.18;
                if !inside {
                    continue;
                }
                let mark = points.windows(2).any(|pair| {
                    let (ax, ay) = pair[0];
                    let (bx, by) = pair[1];
                    let t = (((px - ax) * (bx - ax) + (py - ay) * (by - ay))
                        / ((bx - ax).powi(2) + (by - ay).powi(2)))
                    .clamp(0.0, 1.0);
                    ((px - ax - t * (bx - ax)).powi(2) + (py - ay - t * (by - ay)).powi(2)).sqrt()
                        < 0.037
                });
                let color = if mark {
                    [93.0 + py * 70.0, 217.0 - py * 80.0, 255.0, 255.0]
                } else {
                    [21.0 + py * 17.0, 28.0 + px * 11.0, 47.0 + py * 34.0, 255.0]
                };
                for channel in 0..4 {
                    sum[channel] += color[channel] / 16.0;
                }
            }
        }
        *pixel = Rgba(sum.map(|c| c.round() as u8));
    }
    image.into_raw()
}

pub fn game_icon(project: &Project) -> anyhow::Result<DynamicImage> {
    let image = if let Some(icon) = &project.build.icon {
        let path = project
            .path
            .parent()
            .context("project directory")?
            .join(icon);
        image::open(&path)
            .with_context(|| format!("read game icon {}", super::display_path(&path)))?
    } else {
        DynamicImage::ImageRgba8(
            RgbaImage::from_raw(256, 256, default_icon_rgba(256)).context("default icon")?,
        )
    };
    ensure!(
        image.width() > 0 && image.height() > 0,
        "game icon is empty"
    );
    Ok(image)
}

pub(super) fn brand(project: &Project, executable: &Path, output: &Path) -> anyhow::Result<()> {
    semver::Version::parse(&project.build.version)
        .context("invalid game version in Build Settings")?;
    let image = game_icon(project)?;
    let image = image.resize_exact(256, 256, image::imageops::FilterType::Lanczos3);
    std::fs::create_dir_all(output.join("branding"))?;
    image.save_with_format(output.join("branding/icon.png"), ImageFormat::Png)?;
    // The Windows resource editor only understands PE launchers.
    if project.build.target.os() != "windows" {
        return Ok(());
    }
    whatever_platform::tooling::brand_executable(
        &whatever_platform::tooling::ExecutableBrand {
            name: &project.name,
            company: &project.build.company,
            version: &project.build.version,
        },
        executable,
        &image,
    )
}
