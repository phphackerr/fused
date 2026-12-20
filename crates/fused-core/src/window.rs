use crate::{
    ImeEvent, KeyEvent, PointerEvent,
    keyboard::{modifiers, translate},
};
use fused_renderer::{Canvas, Rect, RenderError, Renderer};
use std::{sync::Arc, time::Instant};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, StartCause, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::ModifiersState,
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

/// Pointer shape requested by the content under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Default,
    Pointer,
    Text,
}

pub trait Application {
    /// Receive native keys for controls that need terminal-specific key encoding.
    /// Return Some(redraw) to consume the event, or None for normal dispatch.
    fn native_key(&mut self, _: &winit::event::KeyEvent, _: ModifiersState) -> Option<bool> {
        None
    }
    /// Receive a thread-safe handle for waking the window from external I/O.
    fn on_wake_ready(&mut self, _: Arc<dyn Fn() + Send + Sync>) {}
    /// Handle a key press. Return true when a redraw is needed.
    fn key(&mut self, _event: KeyEvent) -> bool {
        false
    }
    fn ime(&mut self, _event: ImeEvent) -> bool {
        false
    }
    /// Caret bounds while text input is focused. `None` turns the IME off.
    fn ime_area(&self) -> Option<Rect> {
        None
    }
    /// The window gained or lost keyboard focus.
    fn window_focus(&mut self, _focused: bool) -> bool {
        false
    }
    /// Request a redraw at a later time, for example to blink a caret.
    fn next_frame(&self) -> Option<Instant> {
        None
    }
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
    fn cursor(&self) -> Cursor {
        Cursor::Default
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
    modifiers: ModifiersState,
    ime: Option<Rect>,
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
        modifiers: ModifiersState::empty(),
        ime: None,
        error: None,
    };
    let events = EventLoop::<()>::with_user_event().build()?;
    let proxy = events.create_proxy();
    crate::task::set_proxy(proxy.clone());
    host.app.on_wake_ready(Arc::new(move || {
        let _ = proxy.send_event(());
    }));
    events.run_app(&mut host)?;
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
        self.ime = None;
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
            WindowEvent::Focused(focused) => {
                if self.app.window_focus(focused) {
                    window.request_redraw()
                }
                (!focused).then_some(PointerEvent::Cancel)
            }
            WindowEvent::ModifiersChanged(state) => {
                self.modifiers = state.state();
                return Ok(());
            }
            // Synthetic presses replay keys held while the window gains focus.
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state.is_pressed() => {
                self.app.prepare()?;
                let redraw = self
                    .app
                    .native_key(&event, self.modifiers)
                    .unwrap_or_else(|| {
                        translate(&event, modifiers(self.modifiers))
                            .is_some_and(|event| self.app.key(event))
                    });
                if redraw {
                    window.request_redraw()
                }
                None
            }
            WindowEvent::Ime(event) => {
                let event = match event {
                    Ime::Preedit(text, cursor) => ImeEvent::Compose(text, cursor),
                    Ime::Commit(text) => ImeEvent::Commit(text),
                    Ime::Disabled => ImeEvent::Compose(String::new(), None),
                    Ime::Enabled => return Ok(()),
                };
                self.app.prepare()?;
                if self.app.ime(event) {
                    window.request_redraw()
                }
                None
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.app.prepare()?;
                Some(match state {
                    ElementState::Pressed => PointerEvent::Press,
                    ElementState::Released => PointerEvent::Release,
                })
            }
            _ => return Ok(()),
        };
        if let Some(event) = pointer
            && self.app.pointer(event)
        {
            window.request_redraw()
        }
        window.set_cursor(match self.app.cursor() {
            Cursor::Default => CursorIcon::Default,
            Cursor::Pointer => CursorIcon::Pointer,
            Cursor::Text => CursorIcon::Text,
        });
        let area = self.app.ime_area();
        if area != self.ime {
            if area.is_some() != self.ime.is_some() {
                window.set_ime_allowed(area.is_some());
            }
            if let Some(r) = area {
                window.set_ime_cursor_area(
                    LogicalPosition::new(r.x, r.y),
                    LogicalSize::new(r.width, r.height),
                );
            }
            self.ime = area;
        }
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
    fn new_events(&mut self, _: &ActiveEventLoop, cause: StartCause) {
        if let (StartCause::ResumeTimeReached { .. }, Some((window, _))) = (cause, &self.active) {
            window.request_redraw()
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        events.set_control_flow(match self.app.next_frame() {
            Some(time) if self.active.is_some() => ControlFlow::WaitUntil(time),
            _ => ControlFlow::Wait,
        });
    }
    fn user_event(&mut self, _: &ActiveEventLoop, _: ()) {
        crate::task::drain();
        if let Some((window, _)) = &self.active {
            window.request_redraw();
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
