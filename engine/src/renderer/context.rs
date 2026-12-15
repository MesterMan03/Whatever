use anyhow::Context;
use std::sync::Arc;
use web_time::Instant;
pub struct WgpuContext {
    pub adapter_name: String,
    pub(super) profile_on_start: bool,
    // Only the desktop acquisition worker shares the surface across threads.
    #[cfg(not(target_arch = "wasm32"))]
    pub surface: Arc<wgpu::Surface<'static>>,
    #[cfg(target_arch = "wasm32")]
    pub surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    presenter: Option<Arc<dyn whatever_platform::PresentNotify>>,
}

pub struct AcquiredFrame {
    pub output: wgpu::SurfaceTexture,
    pub acquire_ms: f64,
}

type Acquisition = Result<AcquiredFrame, wgpu::SurfaceError>;

fn desired_latency(mode: wgpu::PresentMode) -> u32 {
    // Keep an extra frame available for unsynchronised rendering. With
    // VSync the tradeoff between latency and missed refreshes is sensitive
    // to the backend and desktop compositor, so allow a profiling override.
    static QUEUE: std::sync::LazyLock<u32> = std::sync::LazyLock::new(|| {
        match std::env::var("WHATEVER_VSYNC_QUEUE_FRAMES").as_deref() {
            Ok("1") => 1,
            Ok("2") => 2,
            Ok("3") => 3,
            Ok("4") => 4,
            _ if cfg!(target_os = "windows") => 2,
            _ => 1,
        }
    });
    match mode {
        wgpu::PresentMode::AutoVsync | wgpu::PresentMode::Fifo | wgpu::PresentMode::FifoRelaxed => {
            *QUEUE
        }
        _ => 2,
    }
}

impl AcquiredFrame {
    pub fn acquire(surface: &wgpu::Surface<'_>) -> Acquisition {
        let start = Instant::now();
        let output = surface.get_current_texture()?;
        Ok(AcquiredFrame {
            output,
            acquire_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }
}
impl WgpuContext {
    pub async fn new(target: whatever_platform::PresentationSurface) -> anyhow::Result<Self> {
        Self::with_timestamps(target, std::env::var_os("WHATEVER_FRAME_TRACE").is_some()).await
    }

    /// Desktop players can enable profiling live. Negotiate the capability
    /// up front and defer all queries and readback allocations until needed.
    pub async fn with_timestamps(
        target: whatever_platform::PresentationSurface,
        enabled: bool,
    ) -> anyhow::Result<Self> {
        let whatever_platform::PresentationSurface {
            instance,
            surface,
            width,
            height,
            presenter,
        } = target;
        #[cfg(not(target_arch = "wasm32"))]
        let surface = Arc::new(surface);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .context("no suitable GPU adapter found")?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("Whatever device"),
                required_features: if enabled
                    || cfg!(not(any(target_arch = "wasm32", target_vendor = "uwp")))
                {
                    adapter.features()
                        & (wgpu::Features::TIMESTAMP_QUERY
                            | wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES
                            | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
                } else {
                    wgpu::Features::empty()
                },
                required_limits: wgpu::Limits::default(),
                memory_hints: Default::default(),
                trace: wgpu::Trace::Off,
            })
            .await
            .context("request device")?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .find(|f| f.is_srgb())
            .copied()
            .unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | (if cfg!(target_os = "windows")
                    && std::env::var_os("WHATEVER_DIRECT_PRESENT").is_none()
                {
                    caps.usages & wgpu::TextureUsages::COPY_DST
                } else {
                    wgpu::TextureUsages::empty()
                }),
            format,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            // WebGPU canvases expose unorm formats. Render through their sRGB
            // views so linear lighting is encoded just like the desktop surface.
            view_formats: if cfg!(target_arch = "wasm32") {
                vec![format.add_srgb_suffix()]
            } else {
                Vec::new()
            },
            desired_maximum_frame_latency: desired_latency(wgpu::PresentMode::Fifo),
        };
        surface.configure(&device, &config);

        Ok(WgpuContext {
            profile_on_start: enabled,
            adapter_name: format!(
                "{} ({:?})",
                adapter.get_info().name,
                adapter.get_info().backend
            ),
            surface,
            device,
            queue,
            config,
            presenter,
        })
    }

    pub(super) fn output_format(&self) -> wgpu::TextureFormat {
        self.config
            .view_formats
            .first()
            .copied()
            .unwrap_or(self.config.format)
    }

    pub(super) fn output_view(&self, frame: &AcquiredFrame) -> wgpu::TextureView {
        frame
            .output
            .texture
            .create_view(&wgpu::TextureViewDescriptor {
                format: Some(self.output_format()),
                ..Default::default()
            })
    }

    pub fn acquire_frame(&self) -> anyhow::Result<Option<AcquiredFrame>> {
        self.resolve_frame(AcquiredFrame::acquire(&self.surface))
    }

    pub fn resolve_frame(&self, result: Acquisition) -> anyhow::Result<Option<AcquiredFrame>> {
        match result {
            Ok(frame) => Ok(Some(frame)),
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.config);
                Ok(None)
            }
            Err(wgpu::SurfaceError::Timeout) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn pre_present_notify(&self) {
        if let Some(window) = &self.presenter {
            window.pre_present_notify();
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    pub fn set_vsync(&mut self, enabled: bool) {
        self.set_present_mode(if enabled {
            wgpu::PresentMode::Fifo
        } else {
            wgpu::PresentMode::AutoNoVsync
        });
    }

    pub fn set_present_mode(&mut self, mode: wgpu::PresentMode) {
        let latency = desired_latency(mode);
        if self.config.present_mode == mode && self.config.desired_maximum_frame_latency == latency
        {
            return;
        }
        self.config.present_mode = mode;
        self.config.desired_maximum_frame_latency = latency;
        self.surface.configure(&self.device, &self.config);
    }
}
