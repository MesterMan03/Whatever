use super::super::{Influence, Joint};
use super::*;
use anyhow::{Context, Result};
use std::sync::Arc;
use wgpu::naga;

#[test]
fn layout_and_shader() -> Result<()> {
    assert_eq!(size_of::<Source>(), 80);
    assert_eq!(size_of::<Vertex>(), 48);
    assert_eq!(size_of::<Rows>(), 96);
    let module = naga::front::wgsl::parse_str(SHADER)?;
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)?;
    assert_eq!(module.entry_points[0].workgroup_size, [GROUP_SIZE, 1, 1]);
    Ok(())
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn compute_matches_cpu_for_mixed_ranges_normals_and_unbound_palettes() -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread().build()?;
    let instance = wgpu::Instance::default();
    let adapter = rt.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let (device, queue) =
        rt.block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    // Include a final partial workgroup and rigid vertices between two skins.
    let vertices: Vec<_> = (0..MIN_VERTICES + 17)
        .map(|i| Vertex {
            position: [1., 3., i as f32 * 0.001],
            normal: if i % 11 == 0 {
                [0.; 3]
            } else {
                [0.2, -0.5, 0.4]
            },
            tex_coords: [0.5, 0.7],
            color: [0., 1., 0.2, 0.1],
        })
        .collect();
    let skins: Arc<[Skin]> = [4, 201]
        .map(|first| Skin {
            first,
            joints: (0..4)
                .map(|i| Joint {
                    name: format!("joint{i}"),
                    offset: Affine3A::IDENTITY,
                })
                .collect(),
            influences: (0..112)
                .map(|i| Influence {
                    indices: [1, 0, 3, 2],
                    weights: if i % 2 == 0 {
                        [0.2, 0.5, 0.2, 0.1]
                    } else {
                        [0., 0., 1., 0.]
                    },
                })
                .collect(),
        })
        .into();
    let mut binding = Binding::new(&skins).context("load skin")?;
    for (i, p) in binding.palettes.iter_mut().enumerate() {
        p.bones = (0..4)
            .map(|j| {
                Bone::new(Affine3A::from_scale_rotation_translation(
                    [0.2, 1.1 + j as f32, -0.8].into(),
                    Quat::from_rotation_x(j as f32 * 0.2),
                    [i as f32, 0.9, 0.5].into(),
                ))
            })
            .collect();
    }
    let input = Input::new(&device, &vertices, &skins).context("compute enabled")?;
    let pipeline = Pipeline::new(&device);
    let mut belt = wgpu::util::StagingBelt::new(4096);
    let size = size_of_val(vertices.as_slice()) as u64;
    let buffer = |usage| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("skin test"),
            size,
            usage,
            mapped_at_creation: false,
        })
    };
    let output = buffer(Usage::STORAGE | Usage::VERTEX | Usage::COPY_SRC);
    let read = buffer(Usage::MAP_READ | Usage::COPY_DST);
    let job = pipeline.bind(&device, &input, &output);

    for (a, b, sx) in [
        (true, true, -2.),
        (false, true, 1.),
        (true, false, 0.),
        (false, false, 0.8),
    ] {
        let root = Transform {
            position: [0.5, 1., 2.],
            rotation: Quat::from_rotation_z(0.7).to_array(),
            scale: [sx, 2.5, 0.8],
        };
        binding.palettes[0].bound = a;
        binding.palettes[1].bound = b;
        let mut expected = vertices.clone();
        binding.bake(&vertices, &root, &mut expected);

        let mut encoder = device.create_command_encoder(&Default::default());
        belt.recall();
        assert_eq!(
            job.stage(&mut belt, &mut encoder, &device, &binding, &root),
            9 * 96
        );
        belt.finish();
        pipeline.encode(&mut encoder, &[&job], None);
        encoder.copy_buffer_to_buffer(&output, 0, &read, 0, size);
        queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = send.send(r);
        });
        device.poll(wgpu::PollType::Wait)?;
        receive.recv()??;
        {
            let view = read.slice(..).get_mapped_range();
            for (i, (gpu, cpu)) in bytemuck::cast_slice::<u8, Vertex>(&view)
                .iter()
                .zip(&expected)
                .enumerate()
            {
                assert_eq!(gpu.color, cpu.color);
                assert_eq!(gpu.tex_coords, cpu.tex_coords);
                for (u, v) in gpu
                    .position
                    .iter()
                    .chain(&gpu.normal)
                    .zip(cpu.position.iter().chain(&cpu.normal))
                {
                    assert!(
                        (u - v).abs() < 1e-5,
                        "vertex {i}, palette {a}/{b}, scale {sx}, GPU {u}, CPU {v}"
                    );
                }
            }
        }
        read.unmap();
    }
    Ok(())
}
