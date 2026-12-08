#![cfg(all(windows, target_vendor = "uwp"))]

use std::{ffi::c_void, ptr};

struct Probe {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
}

// The UI host supplies a writable buffer for this call only.
unsafe fn report(out: *mut u8, len: usize, message: &str) {
    if !out.is_null() && len > 0 {
        let n = message.len().min(len - 1);
        unsafe {
            ptr::copy_nonoverlapping(message.as_ptr(), out, n);
            *out.add(n) = 0;
        }
    }
}

async unsafe fn open(panel: *mut c_void) -> Result<(Probe, String), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12,
        flags: wgpu::InstanceFlags::empty(),
        ..Default::default()
    });
    // The host passes a queried ISwapChainPanelNative on its owning UI thread.
    // The DX12 backend retains its own reference.
    let surface =
        unsafe { instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::SwapChainPanel(panel)) }
            .map_err(|e| format!("Create panel surface: {e}"))?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        })
        .await
        .ok_or("No compatible DX12 adapter")?;
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu {
        return Err(format!("Only a software adapter was found: {}", info.name));
    }
    let (device, queue) = adapter
        .request_device(
            &wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults(),
                ..Default::default()
            },
            None,
        )
        .await
        .map_err(|e| format!("Request device: {e}"))?;
    let config = surface
        .get_default_config(&adapter, 640, 360)
        .ok_or("No panel surface format")?;
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    surface.configure(&device, &config);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Xbox triangle"),
        source: wgpu::ShaderSource::Wgsl(include_str!("triangle.wgsl").into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Xbox probe"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(config.format.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });
    if let Some(e) = device.pop_error_scope().await {
        return Err(format!("Configure surface or create WGSL pipeline: {e}"));
    }
    Ok((
        Probe {
            surface,
            device,
            queue,
            pipeline,
        },
        format!("{} ({:?})", info.name, info.backend),
    ))
}

// Opaque handle. All exports are called serially on the UI thread.
#[unsafe(no_mangle)]
unsafe extern "C" fn probe_open(panel: *mut c_void, out: *mut u8, len: usize) -> *mut c_void {
    if panel.is_null() {
        return ptr::null_mut();
    }
    match pollster::block_on(unsafe { open(panel) }) {
        Ok((probe, message)) => {
            unsafe { report(out, len, &message) };
            Box::into_raw(Box::new(probe)).cast()
        }
        Err(message) => {
            unsafe { report(out, len, &message) };
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn probe_frame(
    handle: *mut c_void,
    pressed: u32,
    out: *mut u8,
    len: usize,
) -> i32 {
    let Some(probe) = (unsafe { handle.cast::<Probe>().as_ref() }) else {
        return -1;
    };
    let frame = match probe.surface.get_current_texture() {
        Ok(frame) => frame,
        Err(wgpu::SurfaceError::Timeout) => return 0,
        Err(e) => {
            unsafe { report(out, len, &format!("Acquire frame: {e}")) };
            return -1;
        }
    };
    let view = frame.texture.create_view(&Default::default());
    let mut encoder = probe.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&probe.pipeline);
        let i = u32::from(pressed != 0);
        pass.draw(0..3, i..i + 1);
    }
    probe.queue.submit([encoder.finish()]);
    frame.present();
    1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn probe_close(handle: *mut c_void) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle.cast::<Probe>()) });
    }
}
