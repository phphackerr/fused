//! Retained elements laid out in logical pixels.
use crate::{
    Application, ButtonState, Canvas, Clipboard, Cursor, ImeEvent, KeyEvent, Length, Overflow,
    PointerEvent, Rect, WindowError, clipboard::SystemClipboard,
};
use fused_reactive::Subscription;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

mod dynamic;
mod field;
use field::Field;
pub use field::InputStyle;
mod focus;
use focus::{Focus, Paint};
mod geometry;
mod scroll;
use scroll::Scroll;
mod label;
use label::Label;

/// Stable for the lifetime of one mounted element.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct NodeId(u64);

#[derive(Clone, Copy, Debug)]
pub struct ButtonStyle {
    pub normal: u32,
    pub hover: u32,
    pub pressed: u32,
    pub radius: f32,
}

struct Button {
    state: ButtonState,
    style: ButtonStyle,
    action: Box<dyn FnMut()>,
}

impl Button {
    fn color(&self, bounds: Rect) -> u32 {
        if self.state.pressed(bounds) {
            self.style.pressed
        } else if self.state.hovered(bounds) {
            self.style.hover
        } else {
            self.style.normal
        }
    }
}

type Painter = Box<dyn Fn(&mut Canvas, Rect)>;

enum Content {
    Flex {
        children: Vec<Element>,
        gap: f32,
        row: bool,
        padding: f32,
    },
    Label {
        label: Rc<RefCell<Label>>,
        _subscription: Option<Subscription>,
    },
    Input(Box<Field>),
    Custom(Painter),
}

/// An owned node. Dropping a subtree releases its listeners and text caches.
pub struct Element {
    dynamic: Option<Box<dynamic::Dynamic>>,
    mount: Option<Box<dyn FnOnce() -> dynamic::Cleanup>>,
    cleanup: Option<dynamic::Cleanup>,
    id: NodeId,
    bounds: Rect,
    background: Option<u32>,
    width: Length,
    height: Length,
    scroll: Scroll,
    radius: f32,
    outline: u32,
    content: Content,
    button: Option<Button>,
}

impl Element {
    fn new(content: Content, width: f32, height: f32) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NodeId(NEXT.fetch_add(1, Ordering::Relaxed)),
            dynamic: None,
            mount: None,
            cleanup: None,
            bounds: Rect {
                width,
                height,
                ..Default::default()
            },
            background: None,
            width: Length::Px(width),
            height: Length::Px(height),
            scroll: Scroll::default(),
            radius: 0.,
            outline: 0x3b82f6,
            content,
            button: None,
        }
    }

    pub fn id(&self) -> NodeId {
        self.id
    }
    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    pub fn children(&self) -> &[Element] {
        match &self.content {
            Content::Flex { children, .. } => children,
            _ => &[],
        }
    }

    pub fn text(&self) -> Option<String> {
        match &self.content {
            Content::Label { label, .. } => Some(label.borrow().value.clone()),
            Content::Input(field) => Some(field.text()),
            _ => None,
        }
    }

    /// Paint a rounded background behind this element's content.
    pub fn surface(mut self, color: u32, radius: f32) -> Self {
        self.background = Some(color);
        self.radius = radius.max(0.);
        self
    }

    /// Override the intrinsic size this element requests from its parent.
    pub fn sized(mut self, width: Option<f32>, height: Option<f32>) -> Self {
        if let Some(width) = width {
            self.bounds.width = width.max(0.);
            self.width = Length::Px(self.bounds.width);
        }
        if let Some(height) = height {
            self.bounds.height = height.max(0.);
            self.height = Length::Px(self.bounds.height);
        }
        self
    }

    /// Set each axis independently, including auto and parent-relative sizes.
    pub fn dimensions(mut self, width: Length, height: Length) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Measure a label from its shaped text within the available width.
    pub fn text_label(value: impl Into<String>, size: f32, color: u32) -> Self {
        Self::label(value, size, color, (0., 0.)).dimensions(Length::Auto, Length::Auto)
    }

    pub fn line_count(&self) -> Option<usize> {
        if let Content::Label { label, .. } = &self.content {
            label.borrow().line_count()
        } else {
            None
        }
    }

    /// Centers the children and sizes this group to their combined extent.
    pub fn column(children: impl IntoIterator<Item = Element>, gap: f32) -> Self {
        Self::flex(children, gap, false)
    }

    /// Centers fixed-size children horizontally.
    pub fn row(children: impl IntoIterator<Item = Element>, gap: f32) -> Self {
        Self::flex(children, gap, true)
    }

    fn flex(children: impl IntoIterator<Item = Element>, gap: f32, row: bool) -> Self {
        let children = children.into_iter().collect();
        let group = Self::new(
            Content::Flex {
                children,
                gap,
                row,
                padding: 0.,
            },
            0.,
            0.,
        );

        group.dimensions(Length::Auto, Length::Auto)
    }

    /// Uniform logical-pixel padding inside a flex container.
    pub fn padded(mut self, amount: f32) -> Self {
        if let Content::Flex { padding, .. } = &mut self.content {
            *padding = amount.max(0.);
        }
        self
    }

    pub fn label(value: impl Into<String>, size: f32, color: u32, bounds: (f32, f32)) -> Self {
        let label = Rc::new(RefCell::new(Label::new(value.into(), size, color)));
        Self::new(
            Content::Label {
                label,
                _subscription: None,
            },
            bounds.0,
            bounds.1,
        )
    }

    pub fn bound_text(
        read: impl Fn() -> String + 'static,
        size: f32,
        color: u32,
        bounds: (f32, f32),
    ) -> Self {
        let label = Rc::new(RefCell::new(Label::new(String::new(), size, color)));
        let target = label.clone();
        let sub = Subscription::new(move || {
            let next = read();
            let request = target.borrow_mut().set(next);
            if let Some(request) = request {
                request();
            }
        });

        Self::new(
            Content::Label {
                label,
                _subscription: Some(sub),
            },
            bounds.0,
            bounds.1,
        )
    }

    pub fn button(
        value: impl Into<String>,
        size: f32,
        color: u32,
        bounds: (f32, f32),
        style: ButtonStyle,
        action: impl FnMut() + 'static,
    ) -> Self {
        let mut node = Self::label(value, size, color, bounds);
        node.button = Some(Button {
            state: ButtonState::default(),
            style,
            action: Box::new(action),
        });
        node
    }

    pub fn paint(bounds: (f32, f32), draw: impl Fn(&mut Canvas, Rect) + 'static) -> Self {
        Self::new(Content::Custom(Box::new(draw)), bounds.0, bounds.1)
    }

    fn connect(&self, request: &Rc<dyn Fn()>) {
        if let Some(dynamic) = &self.dynamic {
            dynamic.wake.replace(Some(request.clone()));
        }
        if let Content::Label {
            label,
            _subscription: Some(_),
        } = &self.content
        {
            label.borrow_mut().request = Some(request.clone());
        }
        if let Content::Input(field) = &self.content {
            field.connect(request);
        }
        for child in self.children() {
            child.connect(request);
        }
    }

    fn draw(&self, canvas: &mut Canvas, state: &Paint) {
        if self.hidden() {
            return;
        }
        if self.scroll.clips() || matches!(self.content, Content::Label { .. }) {
            canvas.clipped(self.bounds, self.radius, |canvas| {
                self.paint_content(canvas, state);
                self.paint_bars(canvas)
            });
        } else {
            self.paint_content(canvas, state)
        }
        if let Some(button) = &self.button
            && state.ring
            && state.focus == Some(self.id)
        {
            let r = self.bounds;
            let ring = Rect {
                x: r.x - 4.,
                y: r.y - 4.,
                width: r.width + 8.,
                height: r.height + 8.,
            };
            canvas.outline(ring, button.style.radius + 4., 2., self.outline);
        }
    }

    fn paint_content(&self, canvas: &mut Canvas, state: &Paint) {
        if let Some(background) = self.background {
            canvas.rounded_rect(self.bounds, self.radius, background);
        }
        if let Some(button) = &self.button {
            canvas.rounded_rect(self.bounds, button.style.radius, button.color(self.bounds));
        }
        match &self.content {
            Content::Flex { children, .. } => {
                for c in children {
                    c.draw(canvas, state)
                }
            }
            Content::Label { label, .. } => label.borrow_mut().draw(canvas, self.bounds),
            Content::Input(field) => {
                let focused = state.focus == Some(self.id);
                field.draw(
                    canvas,
                    self.bounds,
                    focused.then_some(self.outline),
                    state.caret,
                )
            }
            Content::Custom(paint) => paint(canvas, self.bounds),
        }
    }

    fn dispatch(&mut self, event: PointerEvent) -> bool {
        let event = match event {
            PointerEvent::Move(x, y) if self.scroll.clips() && !self.bounds.contains((x, y)) => {
                PointerEvent::Leave
            }
            _ => event,
        };
        if let Some(button) = &mut self.button {
            let before = button.color(self.bounds);
            if button.state.update(event, self.bounds) {
                fused_reactive::batch(&mut button.action);
                return true;
            }
            return before != button.color(self.bounds);
        }
        let mut changed = false;
        if let Content::Flex { children, .. } = &mut self.content {
            for child in children {
                // Every button must receive release/cancel, even outside its bounds.
                changed |= child.dispatch(event);
            }
        }
        changed
    }
}

/// Native application backed by a retained element tree.
pub struct Ui {
    focus: Focus,
    clipboard: Box<dyn Clipboard>,
    drag: Option<scroll::Drag>,
    pointer_position: Option<(f32, f32)>,
    request: Option<Rc<dyn Fn()>>,
    viewport: (f32, f32),
    fonts: fused_renderer::Typesetter,
    root: Element,
    background: u32,
}

impl Ui {
    pub fn new(root: Element, background: u32) -> Self {
        Self {
            focus: Focus::default(),
            clipboard: Box::new(SystemClipboard::default()),
            pointer_position: None,
            drag: None,
            root,
            background,
            request: None,
            viewport: (0., 0.),
            fonts: Default::default(),
        }
    }
    pub fn root(&self) -> &Element {
        &self.root
    }

    /// Replace the system clipboard, for example in tests.
    pub fn with_clipboard(mut self, clipboard: impl Clipboard + 'static) -> Self {
        self.clipboard = Box::new(clipboard);
        self
    }
}

impl Application for Ui {
    fn scroll(&mut self, dx: f32, dy: f32) -> bool {
        self.scroll_by(dx, dy)
    }
    fn on_redraw_ready(&mut self, request: Rc<dyn Fn()>) {
        self.root.connect(&request);
        self.request = Some(request);
    }
    fn background(&self) -> u32 {
        self.background
    }
    fn layout(&mut self, (width, height): (f32, f32)) -> Result<(), WindowError> {
        self.viewport = (width, height);
        self.root.reconcile()?;
        self.place()
    }
    fn prepare(&mut self) -> Result<(), WindowError> {
        if self.root.reconcile()? || self.root.needs_measure() {
            self.place()?
        } else {
            self.root.sync_fields(&mut self.fonts)
        }
        Ok(())
    }
    fn draw(&mut self, canvas: &mut Canvas) {
        self.root.draw(canvas, &self.paint_state())
    }
    fn cursor(&self) -> Cursor {
        self.cursor_at_pointer()
    }
    fn key(&mut self, event: KeyEvent) -> bool {
        self.press_key(event)
    }
    fn ime(&mut self, event: ImeEvent) -> bool {
        self.compose(event)
    }
    fn ime_area(&self) -> Option<Rect> {
        self.caret_area()
    }
    fn window_focus(&mut self, focused: bool) -> bool {
        self.activate(focused)
    }
    fn next_frame(&self) -> Option<std::time::Instant> {
        self.next_blink()
    }
    fn pointer(&mut self, event: PointerEvent) -> bool {
        match event {
            PointerEvent::Move(x, y) => self.pointer_position = Some((x, y)),
            PointerEvent::Leave | PointerEvent::Cancel => self.pointer_position = None,
            _ => {}
        }
        if self.drag_scrollbar(event) {
            return true;
        }
        let focus = self.focus_pointer(event);
        self.root.dispatch(event) || focus
    }
}

impl Ui {
    fn place(&mut self) -> Result<(), WindowError> {
        let (width, height) = self.viewport;
        if let Some(request) = &self.request {
            self.root.connect(request)
        }
        self.root.sync_fields(&mut self.fonts);
        self.root.layout_tree((width, height), &mut self.fonts)?;
        self.forget_removed_focus();
        if let Some((x, y)) = self.pointer_position {
            self.root.dispatch(PointerEvent::Move(x, y));
        }
        Ok(())
    }
}
