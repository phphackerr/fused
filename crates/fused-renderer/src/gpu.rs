use super::Canvas;
use vello::{
    AaConfig, RenderParams,
    util::{RenderContext, RenderSurface},
    wgpu::{PresentMode, SurfaceTarget},
};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("GPU rendering failed: {0}")]
    Gpu(#[from] vello::Error),
}

pub struct Renderer {
    surface: RenderSurface<'static>,
    renderer: vello::Renderer,
    context: RenderContext,
}

impl Renderer {
    pub fn new(
        window: impl Into<SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let mut context = RenderContext::new();
        let surface = pollster::block_on(context.create_surface(
            window,
            width.max(1),
            height.max(1),
            PresentMode::AutoVsync,
        ))?;
        let renderer =
            vello::Renderer::new(&context.devices[surface.dev_id].device, Default::default())?;
        Ok(Self {
            surface,
            renderer,
            context,
        })
    }

    /// Returns false if the caller should request another frame.
    pub fn present(
        &mut self,
        canvas: &Canvas,
        width: u32,
        height: u32,
    ) -> Result<bool, RenderError> {
        if width == 0 || height == 0 {
            return Ok(true);
        }
        let s = &mut self.surface;
        if (width, height) != (s.config.width, s.config.height) {
            self.context.resize_surface(s, width, height);
        }
        use vello::wgpu::CurrentSurfaceTexture;
        let mut suboptimal = false;
        let frame = match s.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(frame) => frame,
            CurrentSurfaceTexture::Suboptimal(frame) => {
                suboptimal = true;
                frame
            }
            CurrentSurfaceTexture::Lost | CurrentSurfaceTexture::Outdated => {
                self.context.resize_surface(s, width, height);
                return Ok(false);
            }
            CurrentSurfaceTexture::Timeout
            | CurrentSurfaceTexture::Occluded
            | CurrentSurfaceTexture::Validation => return Ok(false),
        };
        let gpu = &self.context.devices[s.dev_id];
        self.renderer.render_to_texture(
            &gpu.device,
            &gpu.queue,
            &canvas.scene,
            &s.target_view,
            &RenderParams {
                base_color: canvas.background,
                width,
                height,
                antialiasing_method: AaConfig::Area,
            },
        )?;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let view = frame.texture.create_view(&Default::default());
        s.blitter
            .copy(&gpu.device, &mut encoder, &s.target_view, &view);
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(frame);
        // A surface cannot be reconfigured while one of its frames is alive.
        if suboptimal {
            self.context.configure_surface(s);
        }
        Ok(true)
    }
}
