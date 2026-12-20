pub(super) use super::super::tests::read;
use super::super::{Color, Reconstruction};
use super::*;
use wgpu::TexelCopyBufferLayout;

#[test]
#[ignore = "requires a Direct3D 12 adapter"]
fn dx12_provider_pixels_gamma_and_edges() -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread().build()?;
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12,
        ..Default::default()
    });
    let adapter = rt.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let (device, queue) =
        rt.block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let dimensions = [257, 147];
    let mut r = Reconstruction::new(dimensions);
    for format in [TextureFormat::Bgra8UnormSrgb, TextureFormat::Rgba8UnormSrgb] {
        let target = image(
            &device,
            "test result",
            dimensions,
            format,
            Usage::RENDER_ATTACHMENT | Usage::COPY_SRC,
            &[],
        );
        let output = target.create_view(&Default::default());
        let mut edges = Vec::new();
        for method in [
            Upscaler::Nis,
            Upscaler::Fsr1,
            Upscaler::Bilinear,
            Upscaler::Auto,
        ] {
            r.configure(
                &device,
                &queue,
                format,
                dimensions,
                1,
                PresentationSettings {
                    upscaler: method,
                    render_scale: 0.67,
                    ..Default::default()
                },
            );
            let expected = match method {
                Upscaler::Auto if adapter.get_info().vendor == 0x10de => "nis",
                Upscaler::Auto => "fsr1",
                _ => method.key(),
            };
            assert_eq!(r.provider(), expected);
            let [w, h] = r.size;
            let source = image(
                &device,
                "test input",
                r.size,
                format.remove_srgb_suffix(),
                Usage::TEXTURE_BINDING | Usage::RENDER_ATTACHMENT | Usage::COPY_DST,
                &[format],
            );
            r.images.as_mut().expect("scaled frame").current = Color {
                view: source.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(format),
                    ..Default::default()
                }),
                texture: source.clone(),
            };
            for i in 0..3 {
                // In-memory order matches the output order, including for BGRA.
                let plain = if i == 0 {
                    [38u8, 127, 219, 255]
                } else {
                    [211, 72, 48, 255]
                };
                let pixels: Vec<u8> = (0..w * h)
                    .flat_map(|n| {
                        if i == 2 && (n % w) * h > (n / w) * w {
                            [35, 174, 213, 255]
                        } else {
                            plain
                        }
                    })
                    .collect();
                queue.write_texture(
                    source.as_image_copy(),
                    &pixels,
                    TexelCopyBufferLayout {
                        bytes_per_row: Some(w * 4),
                        ..Default::default()
                    },
                    source.size(),
                );
                let mut encoder = device.create_command_encoder(&Default::default());
                r.begin(&output);
                r.resolve(
                    &device,
                    &queue,
                    &mut encoder,
                    &output,
                    &output,
                    false,
                    None,
                    None,
                    None,
                );
                queue.submit([encoder.finish()]);
                assert_eq!(r.provider(), expected);
                let bytes = read(&device, &queue, &target)?;
                for (n, p) in bytes.as_chunks::<4>().0.iter().enumerate() {
                    let x = n % 257;
                    let y = n / 257;
                    // Skip pixels whose directional filter can reach across
                    // the diagonal on either axis. Flat frames check all pixels.
                    if i == 2 && (x * 147).abs_diff(y * 257) < 13 * 257 {
                        continue;
                    }
                    let value = if i == 2 && x * 147 > y * 257 {
                        [35, 174, 213, 255]
                    } else {
                        plain
                    };
                    assert!(
                        p.iter().zip(value).all(|(&c, v)| c.abs_diff(v) <= 2),
                        "{format:?} {expected} at ({x},{y}) in frame {i} actual {p:?} expected {value:?}"
                    );
                }
                if i == 2 {
                    edges.push(bytes);
                }
            }
        }
        // Prove both kernels produced distinct edge reconstructions, and
        // that 'Auto' actually rendered through the selected GPU path.
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            assert!(
                edges[i]
                    .iter()
                    .zip(&edges[j])
                    .filter(|(a, b)| a != b)
                    .count()
                    > 150
            );
        }
        assert_eq!(
            edges[3],
            edges[usize::from(adapter.get_info().vendor != 0x10de)]
        );
        r.configure(
            &device,
            &queue,
            format,
            dimensions,
            1,
            PresentationSettings::default(),
        );
        assert_eq!(r.provider(), "native");
        assert!(!r.active());
        r = Reconstruction::new(dimensions);
    }
    Ok(())
}
