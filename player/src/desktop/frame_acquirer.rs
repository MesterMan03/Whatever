use anyhow::Context;
use std::sync::{Arc, mpsc};
use whatever_engine::renderer::{AcquiredFrame, WgpuContext};
type Acquisition = Result<AcquiredFrame, wgpu::SurfaceError>;
/// At most one outstanding acquire. The window thread owns rendering and surface configuration.
pub(crate) struct FrameAcquirer {
    request: mpsc::Sender<()>,
    response: mpsc::Receiver<Acquisition>,
    pub pending: bool,
}

impl FrameAcquirer {
    pub fn spawn(ctx: &WgpuContext, window: Arc<winit::window::Window>) -> anyhow::Result<Self> {
        let (request, requests) = mpsc::channel();
        let (responses, response) = mpsc::channel();
        let surface = Arc::clone(&ctx.surface);
        std::thread::Builder::new()
            .name("whatever-frame-acquire".into())
            .spawn(move || {
                while requests.recv().is_ok() {
                    if responses.send(AcquiredFrame::acquire(&surface)).is_err() {
                        break;
                    }
                    window.request_redraw();
                }
            })?;
        Ok(Self {
            request,
            response,
            pending: false,
        })
    }

    pub fn request(&mut self) -> anyhow::Result<()> {
        debug_assert!(!self.pending);
        self.request.send(()).context("request a surface frame")?;
        self.pending = true;
        Ok(())
    }

    pub fn take_ready(&mut self) -> anyhow::Result<Option<Acquisition>> {
        match self.response.try_recv() {
            Ok(result) => {
                self.pending = false;
                Ok(Some(result))
            }
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(error) => Err(error).context("receive a surface frame"),
        }
    }
}
