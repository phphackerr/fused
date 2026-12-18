use crate::PointerEvent;
use fused_renderer::{Canvas, RenderError, Renderer};
use std::sync::Arc;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    window::{CursorIcon, Window, WindowId},
};

#[derive(Debug, thiserror::Error)]
pub enum WindowError {
    #[error(transparent)]
    EventLoop(#[from] winit::error::EventLoopError),
    #[error(transparent)]
    Window(#[from] winit::error::OsError),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error(transparent)]
    Layout(#[from] taffy::TaffyError),
}

pub trait Application {
    fn scroll(&mut self, _dx: f32, _dy: f32) -> bool {
        false
    }
    /// Apply pending structural changes before drawing a frame.
    fn prepare(&mut self) -> Result<(), WindowError> {
        Ok(())
    }
    /// Connect reactive bindings to the current window without keeping it alive.
    fn on_redraw_ready(&mut self, _request: std::rc::Rc<dyn Fn()>) {}
    fn layout(&mut self, viewport: (f32, f32)) -> Result<(), WindowError>;
    fn draw(&mut self, canvas: &mut Canvas);
    /// Return true when the visual state changed.
    fn pointer(&mut self, event: PointerEvent) -> bool;
    fn pointing(&self) -> bool {
        false
    }
    fn background(&self) -> u32 {
        0xffffff
    }
}

struct Host<A> {
    app: A,
    title: String,
    initial: LogicalSize<f64>,
    active: Option<(Arc<Window>, Renderer)>,
    canvas: Canvas,
    error: Option<WindowError>,
}

pub fn run(
    title: impl Into<String>,
    size: (u32, u32),
    app: impl Application,
) -> Result<(), WindowError> {
    let mut host = Host {
        app,
        title: title.into(),
        initial: LogicalSize::new(size.0 as f64, size.1 as f64),
        active: None,
        canvas: Canvas::default(),
        error: None,
    };
    EventLoop::new()?.run_app(&mut host)?;
    host.error.map_or(Ok(()), Err)
}

fn layout(app: &mut impl Application, window: &Window) -> Result<(), WindowError> {
    let size = window.inner_size().to_logical::<f32>(window.scale_factor());
    if size.width > 0. && size.height > 0. {
        app.layout((size.width, size.height))?;
        window.request_redraw();
    }
    Ok(())
}

impl<A: Application> Host<A> {
    fn open(&mut self, events: &ActiveEventLoop) -> Result<(), WindowError> {
        let attributes = Window::default_attributes()
            .with_title(&self.title)
            .with_inner_size(self.initial)
            .with_visible(false);
        let window = Arc::new(events.create_window(attributes)?);
        let size = window.inner_size();
        let renderer = Renderer::new(window.clone(), size.width, size.height)?;
        layout(&mut self.app, &window)?;
        let weak = Arc::downgrade(&window);
        self.app.on_redraw_ready(std::rc::Rc::new(move || {
            if let Some(window) = weak.upgrade() {
                window.request_redraw();
            }
        }));
        window.set_visible(true);
        self.active = Some((window, renderer));
        Ok(())
    }

    fn handle(
        &mut self,
        events: &ActiveEventLoop,
        id: WindowId,
        event: WindowEvent,
    ) -> Result<(), WindowError> {
        let Some((window, renderer)) = &mut self.active else {
            return Ok(());
        };
        if window.id() != id {
            return Ok(());
        }
        let pointer = match event {
            WindowEvent::CloseRequested => {
                events.exit();
                None
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                layout(&mut self.app, window)?;
                None
            }
            WindowEvent::RedrawRequested => {
                let size = window.inner_size();
                if size.width == 0 || size.height == 0 {
                    return Ok(());
                }
                self.app.prepare()?;
                self.canvas
                    .begin(window.scale_factor(), self.app.background());
                self.app.draw(&mut self.canvas);
                window.pre_present_notify();
                if !renderer.present(&self.canvas, size.width, size.height)? {
                    window.request_redraw()
                }
                None
            }
            WindowEvent::CursorMoved { position, .. } => {
                let p = position.to_logical::<f32>(window.scale_factor());
                Some(PointerEvent::Move(p.x, p.y))
            }
            WindowEvent::CursorLeft { .. } => Some(PointerEvent::Leave),
            WindowEvent::MouseWheel { delta, .. } => {
                let (dx, dy) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (x * 40., y * 40.),
                    MouseScrollDelta::PixelDelta(p) => {
                        let p = p.to_logical::<f32>(window.scale_factor());
                        (p.x, p.y)
                    }
                };
                if self.app.scroll(-dx, -dy) {
                    window.request_redraw()
                }
                None
            }
            WindowEvent::Focused(false) => Some(PointerEvent::Cancel),
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => Some(match state {
                ElementState::Pressed => PointerEvent::Press,
                ElementState::Released => PointerEvent::Release,
            }),
            _ => return Ok(()),
        };
        if let Some(event) = pointer
            && self.app.pointer(event)
        {
            window.request_redraw()
        }
        window.set_cursor(if self.app.pointing() {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        });
        Ok(())
    }
}

impl<A: Application> ApplicationHandler for Host<A> {
    fn resumed(&mut self, events: &ActiveEventLoop) {
        if self.active.is_none()
            && let Err(e) = self.open(events)
        {
            self.error = Some(e);
            events.exit()
        }
    }
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.app.pointer(PointerEvent::Cancel);
        self.active = None;
    }
    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let Err(e) = self.handle(events, id, event) {
            self.error = Some(e);
            events.exit()
        }
    }
}
