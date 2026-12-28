//! Run a scripted graphics project on the selected GPU without a window or present queue.
//! Every sample includes a simulation tick, retained graphics sync, all passes and a fenced pixel.
use super::{Backend, Graphics, readback::Readback};
use crate::renderer::{
    gpu,
    scene::Uploads,
    timestamps::{GpuStage, Submission, Timestamps, Work},
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::json;
use std::{fs, path::Path, time::Instant};

#[derive(Deserialize)]
struct Case {
    name: String,
    width: u32,
    height: u32,
    warmup: u32,
    frames: u32,
}

pub(crate) fn run(dir: &Path, mut tick: impl FnMut() -> Result<Graphics>) -> Result<()> {
    let cases: Vec<Case> = serde_json::from_slice(&fs::read(dir.join("cases.json"))?)?;
    ensure!(!cases.is_empty(), "No graphics cases supplied");
    let rt = tokio::runtime::Builder::new_current_thread().build()?;
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
    let adapter = rt.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let info = adapter.get_info();
    let (device, queue) = rt.block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: adapter.features() & wgpu::Features::TIMESTAMP_QUERY,
        ..Default::default()
    }))?;
    let mut timer = Timestamps::new(&device);
    let mut gpu_samples = Vec::new();
    let layout = gpu::camera_layout(&device);
    let uniform = gpu::buffer(
        &device,
        "benchmark camera",
        112,
        wgpu::BufferUsages::UNIFORM,
    );
    let camera = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let material = gpu::texture_layout(&device);
    let mut backend = Backend::default();
    let mut results = vec![];
    let pixel = Readback::new(&device, 1, 1);
    for Case {
        name,
        width,
        height,
        warmup,
        frames,
    } in cases
    {
        ensure!(frames > 0 && width > 0 && height > 0);
        ensure!(!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut desc = gpu::Image::target([width, height], format, 1, false);
        desc.usage |= wgpu::TextureUsages::COPY_SRC;
        let output = desc.create(&device, "benchmark", &[]);
        let view = output.create_view(&Default::default());
        let depth =
            gpu::Image::target([width, height], wgpu::TextureFormat::Depth32Float, 1, false)
                .create(&device, "depth", &[])
                .create_view(&Default::default());
        let mut samples = vec![];
        for i in 0..warmup + frames {
            let start = Instant::now();
            backend.source = tick()?;
            let tick_ms = start.elapsed().as_secs_f64() * 1000.;
            let mut uploads = Uploads::default();
            backend.sync(
                &device,
                &queue,
                [&layout, &material, &layout],
                format,
                1,
                &mut uploads,
            );
            let mut encoder = device.create_command_encoder(&Default::default());
            timer.begin();
            let draws = backend.encode(&device, &mut encoder, &camera, Some(&timer));
            let main = {
                let mut pass = gpu::Pass {
                    color: Some((&view, wgpu::LoadOp::Clear(wgpu::Color::BLACK))),
                    depth: Some((&depth, 1.)),
                    timestamps: timer.pass(GpuStage::Scene, "benchmark scene", Work::default()),
                    ..Default::default()
                }
                .begin(&mut encoder, "benchmark scene");
                backend.draw_scene(&mut pass, &camera, false, None)
            };
            ensure!(main > 0, "{name}: no main draws on frame {i}");
            pixel.copy(&mut encoder, &output);
            let pending = timer.resolve(&mut encoder);
            queue.submit([encoder.finish()]);
            let submitted_ms = start.elapsed().as_secs_f64() * 1000.;
            timer.submit(pending, u64::from(i), Submission::World);
            backend.exports(&device, &queue, None);
            pixel.finish(&device)?;
            let ms = start.elapsed().as_secs_f64() * 1000.;
            timer.collect(&queue, &mut gpu_samples);
            if i >= warmup {
                let gpu_ms = gpu_samples
                    .iter()
                    .find(|(frame, _)| *frame == u64::from(i))
                    .map(|(_, ms)| *ms);
                samples.push(json!({
                    "ms":ms,"tick":tick_ms,"submitted":submitted_ms,"gpu":gpu_ms,
                    "bytes":uploads.bytes,"offscreen":draws,"main":main
                }));
            }
        }
        let full = Readback::new(&device, width, height);
        let mut encoder = device.create_command_encoder(&Default::default());
        full.copy(&mut encoder, &output);
        queue.submit([encoder.finish()]);
        let data = full.finish(&device)?;
        ensure!(
            data.as_chunks::<4>().0.iter().any(|p| p != &data[..4]),
            "{name}: flat image"
        );
        image::save_buffer(
            dir.join(format!("{name}.png")),
            &data,
            width,
            height,
            image::ColorType::Rgba8,
        )?;
        results.push(
            json!({"name":name,"width":width,"height":height,"warmup":warmup,"samples":samples}),
        );
        fs::write(
            dir.join("samples.json"),
            serde_json::to_vec(
                &json!({"adapter":info.name,"driver":info.driver_info,"backend":format!("{:?}",info.backend),"cases":results}),
            )?,
        )?;
    }
    Ok(())
}
