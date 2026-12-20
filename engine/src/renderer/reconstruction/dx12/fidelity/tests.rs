use super::super::{image, tests::read};
use super::{
    api::Effect,
    commands::{Commands, Frame, Job},
};
use anyhow::Result;
use wgpu::{TextureFormat as Format, TextureUsages as Usage};

fn clear(encoder: &mut wgpu::CommandEncoder, t: &wgpu::Texture, components: [f64; 3]) {
    let view = t.create_view(&Default::default());
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("FidelityFX test inputs"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: components[0],
                    g: components[1],
                    b: components[2],
                    a: 1.,
                }),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    }));
}

#[test]
#[ignore = "requires a DX12 GPU and the pinned AMD FidelityFX library"]
fn amd_signed_temporal_upscale_and_real_midpoint() -> Result<()> {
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
    let input = [384, 216];
    let output = [640, 360];
    for samples in [1, 4] {
        for temporal in [true, false] {
            let _fixture = super::inputs::Inputs::new(&device, input, samples, temporal);
        }
    }
    let commands = Commands::new(&device, input, output, true, true);
    if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        let error = commands.err().expect("software adapter must reject FSR 3");
        assert!(error.to_string().contains("hardware DX12 adapter"));
        return Ok(());
    }
    let mut commands = commands?;
    let source = Usage::TEXTURE_BINDING | Usage::RENDER_ATTACHMENT;
    let dest = source | Usage::STORAGE_BINDING | Usage::COPY_SRC;
    let color = image(
        &device,
        "linear world",
        input,
        Format::Rgba16Float,
        source,
        &[],
    );
    let depth = image(&device, "world depth", input, Format::R32Float, source, &[]);
    let motion = image(
        &device,
        "view velocity",
        input,
        Format::Rg16Float,
        source,
        &[],
    );
    let reactive = image(&device, "reactive", input, Format::R8Unorm, source, &[]);
    let upscale = image(
        &device,
        "temporal AA",
        output,
        Format::Rgba16Float,
        dest,
        &[],
    );
    let visible = image(
        &device,
        "world before UI",
        output,
        Format::Rgba8Unorm,
        source | Usage::COPY_DST,
        &[],
    );
    let generated = image(&device, "FG", output, Format::Rgba8Unorm, dest, &[]);
    for j in 0..8 {
        let start = 128 + j * 12;
        let end = start + 160;
        let mut pixels = vec![0u8; 640 * 360 * 4];
        for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let l = if (start..end).contains(&(i % 640)) {
                221
            } else {
                26
            };
            p.copy_from_slice(&[l, l, l, 255]);
        }
        queue.write_texture(
            visible.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(640 * 4),
                ..Default::default()
            },
            visible.size(),
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        let frame = Frame {
            id: j as u64 + 1,
            time_ms: 16.667,
            reset: j == 0,
            jitter: [0., 0.],
            near: 0.1,
            far: 300.,
            fov: 1.05,
            sharpness: 0.,
        };
        clear(&mut encoder, &depth, [0.95, 0., 0.]);
        clear(&mut encoder, &motion, [-12. / 640., 0., 0.]);
        clear(&mut encoder, &reactive, [0.; 3]);
        clear(&mut encoder, &color, [0.5, 0.25, 0.125]);
        // A non-black sentinel catches failed writes and misordered clears.
        clear(&mut encoder, &upscale, [1., 0., 1.]);
        clear(&mut encoder, &generated, [1., 0., 1.]);
        commands.dispatch(
            &device,
            &queue,
            &mut encoder,
            Effect::Upscaling,
            Job {
                frame,
                color: &color,
                depth: &depth,
                motion: &motion,
                reactive: Some(&reactive),
                output: &upscale,
            },
            None,
        )?;
        commands.dispatch(
            &device,
            &queue,
            &mut encoder,
            Effect::Generation,
            Job {
                frame,
                color: &visible,
                depth: &depth,
                motion: &motion,
                reactive: None,
                output: &generated,
            },
            None,
        )?;
        queue.submit([encoder.finish()]);
        let bytes = read(&device, &queue, &generated)?;
        let mid = &bytes[640 * 180 * 4..640 * 181 * 4];
        let (pixels, _) = mid.as_chunks::<4>();
        let first = pixels.iter().position(|p| p[1] > 127);
        let last = pixels.iter().rposition(|p| p[1] > 127);
        if j >= 3 {
            let lhs = first.expect("the generated edge should be visible");
            let rhs = last.expect("the generated edge should be visible");
            assert!(
                lhs.abs_diff(start - 6) <= 2 && rhs.abs_diff(end - 7) <= 2,
                "frame {j} measured {lhs}..{rhs}, expected {}..{}",
                start - 6,
                end - 7
            );
        }
        let bytes = read_half_pixel(&device, &queue, &upscale)?;
        for (&half, expected) in bytes.iter().zip([0x3800_u16, 0x3400_u16, 0x3000_u16]) {
            assert!(
                half.abs_diff(expected) < 32,
                "linear color on frame {j} is {bytes:X?}"
            );
        }
    }
    Ok(())
}

fn read_half_pixel(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    t: &wgpu::Texture,
) -> Result<[u16; 4]> {
    let dst = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 8,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    let mut src = t.as_image_copy();
    src.origin = wgpu::Origin3d {
        x: 320,
        y: 180,
        z: 0,
    };
    encoder.copy_texture_to_buffer(
        src,
        wgpu::TexelCopyBufferInfo {
            buffer: &dst,
            layout: Default::default(),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    dst.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = send.send(r);
    });
    device.poll(wgpu::PollType::Wait)?;
    receive.recv()??;
    let value = bytemuck::pod_read_unaligned(&dst.slice(..).get_mapped_range());
    dst.unmap();
    Ok(value)
}

// Includes the actual input preparation, camera motion, display transfer,
// frame ordering and history invalidation, on both common DX12 surfaces.
#[test]
#[ignore = "requires a DX12 GPU and the pinned AMD FidelityFX library"]
fn temporal_pipeline_preserves_color_order_and_cuts() -> Result<()> {
    use crate::renderer::reconstruction::{
        Color, PresentationSettings, Reconstruction, Sample, Upscaler,
    };
    use glam::{Mat4, Vec3};
    use web_time::{Duration, Instant};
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
    let dimensions = [640, 360];
    for (format, method, samples, scale, generate) in [
        (Format::Bgra8UnormSrgb, Upscaler::Fsr3, 4, 0.5, true),
        (Format::Rgba8UnormSrgb, Upscaler::Fsr3, 1, 1., false),
        (Format::Rgba8UnormSrgb, Upscaler::Nis, 4, 0.5, true),
        (Format::Bgra8UnormSrgb, Upscaler::Auto, 1, 1., true),
        (Format::Bgra8UnormSrgb, Upscaler::Fsr1, 1, 0.5, true),
    ] {
        let mut r = Reconstruction::new(dimensions);
        let target = image(
            &device,
            "presentation",
            dimensions,
            format,
            Usage::RENDER_ATTACHMENT | Usage::COPY_SRC,
            &[],
        );
        let output = target.create_view(&Default::default());
        let mut settings = PresentationSettings {
            upscaler: method,
            frame_generation: generate,
            render_scale: scale,
            sharpness: 0.35,
        };
        r.configure(&device, &queue, format, dimensions, samples, settings);
        if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
            let expected = match method {
                _ if scale == 1. => "native",
                Upscaler::Fsr3 => "fsr1",
                _ => method.key(),
            };
            assert_eq!(r.provider(), expected);
            assert_eq!(r.generator(), if generate { "motion" } else { "off" });
            assert_eq!(r.jitter(Mat4::IDENTITY), Mat4::IDENTITY);
            continue;
        }
        let provider = if method == Upscaler::Auto {
            "native"
        } else {
            method.key()
        };
        assert_eq!(r.provider(), provider);
        assert_eq!(r.generator(), if generate { "fsr3" } else { "off" });
        let [w, h] = r.size;
        let source = image(
            &device,
            "moving foreground",
            r.size,
            format.remove_srgb_suffix(),
            Usage::TEXTURE_BINDING | Usage::COPY_DST | Usage::RENDER_ATTACHMENT,
            &[format],
        );
        r.images.as_mut().expect("active temporal scene").current = Color {
            view: source.create_view(&wgpu::TextureViewDescriptor {
                format: Some(format),
                ..Default::default()
            }),
            texture: source.clone(),
        };
        let depth = crate::renderer::render::create_depth_view(&device, w, h, samples, true);
        let start = Instant::now();
        for j in 0..10_u32 {
            if j == 4 {
                settings.sharpness = 0.25;
                r.configure(&device, &queue, format, dimensions, samples, settings);
            }
            if j == 7 {
                r.reset();
            }
            let x = 120 + 12 * j;
            let vp = Mat4::from_translation(Vec3::new(j as f32 * 24. / 640., 0., 0.));
            let jitter = r.jitter(vp);
            assert_eq!(jitter != vp, method == Upscaler::Fsr3);
            r.begin(&output);
            let pixels: Vec<u8> = (0..w * h)
                .flat_map(|i| {
                    if (x..x + 96).contains(&((i % w) * 640 / w)) {
                        [255, 255, 255, 255]
                    } else {
                        [39u8, 63, 105, 255]
                    }
                })
                .collect();
            queue.write_texture(
                source.as_image_copy(),
                &pixels,
                wgpu::TexelCopyBufferLayout {
                    bytes_per_row: Some(4 * w),
                    ..Default::default()
                },
                source.size(),
            );
            let mut encoder = device.create_command_encoder(&Default::default());
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("fixed depth"),
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.9),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            }));
            let sample = Sample {
                vp,
                eye: if j >= 8 { Vec3::splat(2.) } else { Vec3::ZERO },
                at: start + Duration::from_millis(u64::from(j) * 16),
            };
            r.resolve(
                &device,
                &queue,
                &mut encoder,
                &depth,
                &output,
                false,
                Some(sample),
                None,
                None,
            );
            queue.submit([encoder.finish()]);
            assert_eq!(r.provider(), provider);
            assert_eq!(r.pending, generate && !matches!(j, 0 | 7 | 8));
            let verify = |expected: u32| -> Result<()> {
                let bytes = read(&device, &queue, &target)?;
                let row = &bytes[640 * 180 * 4..640 * 181 * 4];
                for (a, b) in row[240..243].iter().zip([39, 63, 105]) {
                    assert!(
                        a.abs_diff(b) <= 5,
                        "{method:?} frame {j} color {:?}",
                        &row[240..244]
                    );
                }
                let (pixels, _) = row.as_chunks::<4>();
                let left = pixels.iter().position(|p| p[1] > 165).expect("left edge");
                let right = pixels.iter().rposition(|p| p[1] > 165).expect("right edge");
                assert!(
                    left.abs_diff(expected as usize) <= 3
                        && right.abs_diff(expected as usize + 95) <= 3,
                    "{method:?} frame {j}: observed {left}..{right}, expected {expected}..{}",
                    expected + 95
                );
                Ok(())
            };
            if r.pending {
                if (3..7).contains(&j) {
                    verify(x - 6)?;
                }
                let mut encoder = device.create_command_encoder(&Default::default());
                r.spatial(&device, &queue, &mut encoder, &output, None, false);
                queue.submit([encoder.finish()]);
                r.pending = false;
            }
            verify(x)?;
        }
        device.poll(wgpu::PollType::Wait)?;
    }
    Ok(())
}
