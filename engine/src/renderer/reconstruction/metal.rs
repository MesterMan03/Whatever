//! MetalFX uses the same ordered command queue as the scene and the UI.
//! wgpu 25 exposes the queue but not the encoder's Metal command buffer.
use super::{Color, Sample, Upscaler, draw, inputs, native_image, pipeline};
use crate::renderer::{GpuStage, Scene, Work, timestamps::Timestamps};
use anyhow::{Context, Result, ensure};
use glam::Mat4;
use metal::foreign_types::ForeignType;
use std::{ffi::c_void, ptr::NonNull};
use wgpu::{
    CommandEncoder, Device, Queue, Texture, TextureFormat, TextureUsages as Usage, TextureView,
    hal::api::Metal,
};

unsafe extern "C" {
    fn whatever_metal_fx_supports_temporal(device: *mut c_void) -> bool;
    fn whatever_metal_fx_create(
        color: *mut c_void,
        output: *mut c_void,
        depth: *mut c_void,
        motion: *mut c_void,
    ) -> *mut c_void;
    fn whatever_metal_fx_encode(
        handle: *mut c_void,
        queue: *mut c_void,
        color: *mut c_void,
        temporal: bool,
        x: f32,
        y: f32,
        reset: bool,
    ) -> bool;
    fn whatever_metal_fx_release(handle: *mut c_void);
}

fn supports_temporal(device: &Device) -> bool {
    // SAFETY: the device stays borrowed for the synchronous capability query.
    unsafe {
        device.as_hal::<Metal, _, _>(|metal| {
            metal.is_some_and(|gpu| {
                whatever_metal_fx_supports_temporal(gpu.raw_device().lock().as_ptr().cast())
            })
        })
    }
}

struct Scaler(NonNull<c_void>);

impl Drop for Scaler {
    fn drop(&mut self) {
        // SAFETY: balances the single retained reference returned by create.
        unsafe { whatever_metal_fx_release(self.0.as_ptr()) }
    }
}

fn texture(t: &Texture) -> Result<metal::Texture> {
    // SAFETY: retain the Metal object while the wgpu resource is alive.
    unsafe { t.as_hal::<Metal, _, _>(|t| t.map(|t| t.raw_handle().clone())) }
        .context("expected a Metal texture")
}

struct Temporal {
    fields: inputs::Inputs,
    phase: u32,
    phases: u32,
    size: [u32; 2],
}

pub(super) struct Native {
    scaler: Scaler,
    temporal: Option<Temporal>,
    _result: Texture,
    pub display: TextureView,
    composite: wgpu::RenderPipeline,
    initialized: bool,
    pub samples: u32,
}

impl Native {
    pub fn new(
        device: &Device,
        source: &Color,
        format: TextureFormat,
        output: [u32; 2],
        samples: u32,
        prefer_temporal: bool,
    ) -> Result<Self> {
        ensure!(
            matches!(
                format.remove_srgb_suffix(),
                TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm
            ),
            "expected an SDR scene"
        );
        let size = [source.texture.width(), source.texture.height()];
        let result = native_image(
            device,
            "MetalFX output",
            output,
            TextureFormat::Rgba8Unorm,
            Usage::TEXTURE_BINDING | Usage::RENDER_ATTACHMENT | Usage::STORAGE_BINDING,
            &[TextureFormat::Rgba8UnormSrgb],
        );
        let color = texture(&source.texture)?;
        let dest = texture(&result)?;
        let create = |depth: Option<&metal::Texture>, motion: Option<&metal::Texture>| {
            let ptr =
                |t: Option<&metal::Texture>| t.map_or(std::ptr::null_mut(), |t| t.as_ptr().cast());
            // SAFETY: these are live Metal textures on one device. The bridge
            // checks support and usage flags and retains the bound textures.
            NonNull::new(unsafe {
                whatever_metal_fx_create(
                    color.as_ptr().cast(),
                    dest.as_ptr().cast(),
                    ptr(depth),
                    ptr(motion),
                )
            })
            .map(Scaler)
        };
        let mut temporal = None;
        let mut scaler = None;
        if prefer_temporal && supports_temporal(device) {
            // The scene is already resolved. Only generate depth and normalized
            // velocity here, without the FSR color conversion or reactive mask.
            let fields = inputs::Inputs::new(device, size, samples, false);
            scaler = create(
                Some(&texture(&fields.depth.texture)?),
                Some(&texture(&fields.velocity.texture)?),
            );
            if scaler.is_some() {
                let ratio = output[0] as f32 / size[0] as f32;
                temporal = Some(Temporal {
                    fields,
                    phase: 0,
                    phases: (8. * ratio * ratio) as u32,
                    size,
                });
            }
        }
        let scaler = scaler
            .or_else(|| create(None, None))
            .context("MetalFX unavailable on this device or texture configuration")?;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MetalFX composite"),
            source: wgpu::ShaderSource::Wgsl(include_str!("composite.wgsl").into()),
        });
        Ok(Self {
            scaler,
            temporal,
            display: result.create_view(&wgpu::TextureViewDescriptor {
                format: Some(if format.is_srgb() {
                    TextureFormat::Rgba8UnormSrgb
                } else {
                    TextureFormat::Rgba8Unorm
                }),
                usage: Some(Usage::TEXTURE_BINDING | Usage::RENDER_ATTACHMENT),
                ..Default::default()
            }),
            _result: result,
            composite: pipeline(device, &module, "present", format),
            initialized: false,
            samples,
        })
    }

    pub fn provider(&self) -> Upscaler {
        if self.temporal.is_some() {
            Upscaler::MetalFxTemporal
        } else {
            Upscaler::MetalFxSpatial
        }
    }

    pub fn reset(&mut self) {
        if let Some(t) = &mut self.temporal {
            t.phase = 0;
            t.fields.objects.clear();
        }
    }

    pub fn jittered(&self, vp: Mat4) -> Mat4 {
        self.temporal.as_ref().map_or(vp, |t| {
            inputs::jittered(vp, inputs::jitter(t.phase), t.size)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn resolve(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        source: &Color,
        depth: &TextureView,
        scene: Option<&Scene>,
        sample: Option<Sample>,
        previous: Option<Sample>,
        target: Option<&TextureView>,
        timer: Option<&Timestamps>,
    ) -> Result<u32> {
        let mut draws = u32::from(target.is_some());
        let mut jitter = [0.; 2];
        let mut reset = false;
        if let Some(t) = &mut self.temporal {
            let previous =
                sample.and_then(|now| previous.filter(|&p| now.reproject_previous(p).is_some()));
            reset = previous.is_none();
            if sample.is_some() {
                // Geometry moves by +jitter in framebuffer pixels, so the
                // sample location relative to its pixel center is -jitter.
                jitter = inputs::jitter(t.phase);
                t.phase = (t.phase + 1) % t.phases;
            }
            draws += t.fields.encode(
                device,
                queue,
                encoder,
                depth,
                &source.view,
                scene,
                sample.map_or(Mat4::IDENTITY, |s| s.vp),
                previous.map(|p| p.vp),
                jitter,
                timer,
            );
        }
        self.encode(device, queue, encoder, source, target, timer, jitter, reset)?;
        Ok(draws)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        source: &Color,
        target: Option<&TextureView>,
        timer: Option<&Timestamps>,
        jitter: [f32; 2],
        reset: bool,
    ) -> Result<()> {
        let color = texture(&source.texture)?;
        if !self.initialized {
            // Prevent wgpu's first-use safety clear from erasing the native write.
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("initialize MetalFX output"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.display,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            }));
            self.initialized = true;
        }
        let next = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("after MetalFX"),
        });
        let end = timer.and_then(|t| t.command(encoder, GpuStage::Upscale, self.provider().key()));
        queue.submit([std::mem::replace(encoder, next).finish()]);
        // SAFETY: the queue is borrowed only while committing the retained
        // command buffer. Metal tracks hazards between these submissions.
        let encoded = unsafe {
            queue.as_hal::<Metal, _, _>(|q| {
                q.is_some_and(|q| {
                    let queue = q.as_raw().lock();
                    whatever_metal_fx_encode(
                        self.scaler.0.as_ptr(),
                        queue.as_ptr().cast(),
                        color.as_ptr().cast(),
                        self.temporal.is_some(),
                        jitter[0],
                        jitter[1],
                        reset,
                    )
                })
            })
        };
        if let Some(timer) = timer {
            timer.end_command(encoder, end);
        }
        ensure!(encoded, "MetalFX command buffer unavailable");
        // An active camera effect can sample the native result directly.
        let Some(target) = target else { return Ok(()) };
        draw(
            device,
            encoder,
            &self.composite,
            target,
            [(0, wgpu::BindingResource::TextureView(&self.display))],
            timer.and_then(|t| t.pass(GpuStage::Upscale, "Output composite", Work::default())),
        );
        Ok(())
    }
}

#[test]
#[ignore = "requires a MetalFX-capable GPU"]
fn metal_fx_srgb_history_and_fallback() -> Result<()> {
    use super::{PresentationSettings, Reconstruction, tests::read};
    use web_time::{Duration, Instant};
    let rt = tokio::runtime::Builder::new_current_thread().build()?;
    let instance = wgpu::Instance::default();
    let adapter = rt.block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = rt.block_on(adapter.request_device(&Default::default()))?;
    // Virtualized Macs may offer Spatial without Temporal. Still verify the
    // selected scaler, jitter, output pixels and reset on every frame.
    let temporal = supports_temporal(&device);
    let size = [641, 361];
    let mut r = Reconstruction::new(size);
    for (method, samples, format) in [
        (Upscaler::MetalFxSpatial, 1, TextureFormat::Bgra8UnormSrgb),
        (Upscaler::MetalFxTemporal, 4, TextureFormat::Bgra8UnormSrgb),
        (Upscaler::Auto, 1, TextureFormat::Rgba8UnormSrgb),
        (Upscaler::Bilinear, 1, TextureFormat::Rgba8UnormSrgb),
    ] {
        let settings = PresentationSettings {
            upscaler: method,
            render_scale: 2. / 3.,
            ..Default::default()
        };
        r.configure(&device, &queue, format, size, samples, settings);
        let expected = match method {
            Upscaler::Auto | Upscaler::MetalFxTemporal if temporal => Upscaler::MetalFxTemporal,
            Upscaler::Auto | Upscaler::MetalFxTemporal => Upscaler::MetalFxSpatial,
            other => other,
        };
        assert_eq!(r.provider(), expected.key());
        let target = native_image(
            &device,
            "test display",
            size,
            format,
            Usage::RENDER_ATTACHMENT | Usage::COPY_SRC,
            &[],
        );
        let output = target.create_view(&Default::default());
        let depth = crate::renderer::render::create_depth_view(
            &device, r.size[0], r.size[1], samples, true,
        );
        let start = Instant::now();
        for i in 0..3 {
            if i == 2 {
                r.reset();
            }
            let jittered = r.jitter(Mat4::IDENTITY);
            assert_eq!(jittered != Mat4::IDENTITY, r.metal_temporal());
            let mut encoder = device.create_command_encoder(&Default::default());
            let view = r.begin(&output);
            let value = if i == 2 { 0.75 } else { 0.25 };
            let color = wgpu::Color {
                r: value,
                g: 0.5,
                b: 0.125,
                a: 1.,
            };
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("MetalFX gamma test"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            }));
            let sample = Sample {
                vp: Mat4::IDENTITY,
                eye: glam::Vec3::ZERO,
                at: start + Duration::from_millis(i * 16),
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
            assert_eq!(r.provider(), expected.key());
            let bytes = read(&device, &queue, &target)?;
            let mut expected = [if i == 2 { 225u8 } else { 137 }, 188, 99, 255];
            if format == TextureFormat::Bgra8UnormSrgb {
                expected.swap(0, 2);
            }
            for pixel in bytes.as_chunks::<4>().0.iter().step_by(1031) {
                assert!(
                    pixel.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 3),
                    "{method:?} frame {i}: {pixel:?} vs {expected:?}"
                );
            }
        }
    }
    r.configure(
        &device,
        &queue,
        TextureFormat::Bgra8UnormSrgb,
        size,
        1,
        PresentationSettings::default(),
    );
    assert_eq!(r.provider(), "native");
    assert!(!r.active());
    Ok(())
}
