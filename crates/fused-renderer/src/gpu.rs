use crate::{
    Canvas, TextBlending,
    glyph::Smoothing,
    overlay::{Overlay, Settings},
};
use std::sync::{Mutex, PoisonError};
use vello::{
    AaConfig, RenderParams,
    peniko::Color,
    util::{RenderContext, RenderSurface},
    wgpu::{
        self, PresentMode, SurfaceTarget,
        util::{TextureBlitter, TextureBlitterBuilder},
    },
};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("GPU rendering failed: {0}")]
    Gpu(#[from] vello::Error),
}

pub struct Renderer {
    surface: RenderSurface<'static>,
    painter: Painter,
    /// Whether the surface can mix colors by the amount of light.
    linear: bool,
    context: RenderContext,
}

impl Renderer {
    pub fn new(
        window: impl Into<SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let mut context = RenderContext::new();
        let mut surface = pollster::block_on(context.create_surface(
            window,
            width.max(1),
            height.max(1),
            PresentMode::AutoVsync,
        ))?;
        let handle = &context.devices[surface.dev_id];
        let abilities = handle.adapter().get_downlevel_capabilities().flags;
        let linear = abilities.contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS);
        if linear {
            surface.config.view_formats = vec![surface.format.add_srgb_suffix()];
            context.configure_surface(&surface);
        }
        let painter = Painter::new(&handle.device, surface.format)?;
        Ok(Self {
            surface,
            painter,
            linear,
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
        let view = frame.texture.create_view(&Default::default());
        let linear_view = self.linear.then(|| linear_view(&frame.texture));
        let target = Target {
            shapes: &s.target_view,
            output: &view,
            linear: linear_view.as_ref(),
            width,
            height,
        };
        self.painter
            .paint(&gpu.device, &gpu.queue, canvas, target)?;
        gpu.queue.present(frame);
        // A surface cannot be reconfigured while one of its frames is alive.
        if suboptimal {
            self.context.configure_surface(s);
        }
        Ok(true)
    }
}

fn linear_view(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor {
        format: Some(texture.format().add_srgb_suffix()),
        ..Default::default()
    })
}

struct Target<'a> {
    /// Receives the shapes of one layer at a time.
    shapes: &'a wgpu::TextureView,
    output: &'a wgpu::TextureView,
    /// The same texture for mixing by the amount of light, if supported.
    linear: Option<&'a wgpu::TextureView>,
    width: u32,
    height: u32,
}

/// Draws the layers of a canvas, each with its shapes below its text.
struct Painter {
    shapes: vello::Renderer,
    blitter: TextureBlitter,
    overlay: Overlay,
}

impl Painter {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Result<Self, RenderError> {
        Ok(Self {
            shapes: vello::Renderer::new(device, Default::default())?,
            blitter: TextureBlitterBuilder::new(device, format)
                .blend_state(wgpu::BlendState::ALPHA_BLENDING)
                .build(),
            overlay: Overlay::new(device, format),
        })
    }

    fn paint(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        canvas: &Canvas,
        target: Target,
    ) -> Result<(), RenderError> {
        let layers = canvas.layers();
        let items = layers.iter().map(|layer| layer.items());
        let options = canvas.text_rendering();
        let linear = target
            .linear
            .filter(|_| options.blending == TextBlending::Linear);
        let settings = Settings {
            size: (target.width, target.height),
            smoothing: Smoothing::new(options.smoothing),
            density: options.safe_density(),
            linear: linear.is_some(),
        };
        let ranges = self
            .overlay
            .prepare(device, queue, settings, items, canvas.glyphs());
        for (i, (layer, instances)) in layers.iter().zip(ranges).enumerate() {
            let params = RenderParams {
                base_color: if i == 0 {
                    canvas.background()
                } else {
                    Color::TRANSPARENT
                },
                width: target.width,
                height: target.height,
                antialiasing_method: AaConfig::Area,
            };
            self.shapes
                .render_to_texture(device, queue, layer.scene(), target.shapes, &params)?;
            let mut encoder = device.create_command_encoder(&Default::default());
            self.blitter
                .copy(device, &mut encoder, target.shapes, target.output);
            self.overlay.draw(
                &mut encoder,
                linear.unwrap_or(target.output),
                linear.is_some(),
                instances,
            );
            queue.submit([encoder.finish()]);
        }
        Ok(())
    }
}

/// Draw a finished canvas without a window. Returns its RGBA pixels row by
/// row, or `None` on a computer without a suitable GPU.
pub fn snapshot(canvas: &Canvas, width: u32, height: u32) -> Result<Option<Vec<u8>>, RenderError> {
    // Some drivers hang when several threads open the GPU at the same time.
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut context = RenderContext::new();
    let Some(id) = pollster::block_on(context.device(None)) else {
        return Ok(None);
    };
    let (device, queue) = (&context.devices[id].device, &context.devices[id].queue);
    let texture = |usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
        })
    };
    use wgpu::TextureUsages as Usage;
    let shapes = texture(Usage::STORAGE_BINDING | Usage::TEXTURE_BINDING);
    let output = texture(Usage::RENDER_ATTACHMENT | Usage::COPY_SRC);
    let target = Target {
        shapes: &shapes.create_view(&Default::default()),
        output: &output.create_view(&Default::default()),
        linear: Some(&linear_view(&output)),
        width,
        height,
    };
    Painter::new(device, output.format())?.paint(device, queue, canvas, target)?;
    let row = width * 4;
    let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: None,
            },
        },
        output.size(),
    );
    queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |_| {});
    if device.poll(wgpu::PollType::wait_indefinitely()).is_err() {
        return Ok(None);
    }
    Ok(buffer.get_mapped_range(..).ok().map(|data| {
        data.chunks(padded as usize)
            .flat_map(|line| &line[..row as usize])
            .copied()
            .collect()
    }))
}

#[cfg(test)]
mod tests;
