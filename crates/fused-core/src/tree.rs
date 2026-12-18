//! Retained, fixed-size elements laid out in logical pixels.
use crate::{
    Application, ButtonState, Canvas, PointerEvent, Rect, WindowError, layout::layout_column,
};
use fused_reactive::Subscription;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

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
    Column {
        children: Vec<Element>,
        gap: f32,
    },
    Label {
        label: Rc<RefCell<Label>>,
        _subscription: Option<Subscription>,
    },
    Custom(Painter),
}

/// An owned node. Dropping a subtree releases its listeners and text caches.
pub struct Element {
    id: NodeId,
    bounds: Rect,
    content: Content,
    button: Option<Button>,
}

impl Element {
    fn new(content: Content, width: f32, height: f32) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NodeId(NEXT.fetch_add(1, Ordering::Relaxed)),
            bounds: Rect {
                width,
                height,
                ..Default::default()
            },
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
            Content::Column { children, .. } => children,
            _ => &[],
        }
    }

    pub fn text(&self) -> Option<String> {
        match &self.content {
            Content::Label { label, .. } => Some(label.borrow().value.clone()),
            _ => None,
        }
    }

    /// Centers the children and sizes this group to their combined extent.
    pub fn column(children: impl IntoIterator<Item = Element>, gap: f32) -> Self {
        let children: Vec<_> = children.into_iter().collect();
        let width = children.iter().map(|c| c.bounds.width).fold(0., f32::max);
        let height = children.iter().map(|c| c.bounds.height).sum::<f32>()
            + gap * children.len().saturating_sub(1) as f32;
        Self::new(Content::Column { children, gap }, width, height)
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

    fn place(&mut self, bounds: Rect) -> Result<(), WindowError> {
        self.bounds = bounds;
        if let Content::Column { children, gap } = &mut self.content {
            let sizes = children
                .iter()
                .map(|c| (c.bounds.width, c.bounds.height))
                .collect::<Vec<_>>();
            let mut positions = vec![Rect::default(); children.len()];
            layout_column((bounds.width, bounds.height), &sizes, *gap, &mut positions)?;
            for (child, mut pos) in children.iter_mut().zip(positions) {
                pos.x += bounds.x;
                pos.y += bounds.y;
                child.place(pos)?;
            }
        }
        Ok(())
    }

    fn connect(&self, request: &Rc<dyn Fn()>) {
        if let Content::Label {
            label,
            _subscription: Some(_),
        } = &self.content
        {
            label.borrow_mut().request = Some(request.clone());
        }
        for child in self.children() {
            child.connect(request);
        }
    }

    fn draw(&self, canvas: &mut Canvas) {
        if let Some(button) = &self.button {
            canvas.rounded_rect(self.bounds, button.style.radius, button.color(self.bounds));
        }
        match &self.content {
            Content::Column { children, .. } => {
                for c in children {
                    c.draw(canvas)
                }
            }
            Content::Label { label, .. } => label.borrow_mut().draw(canvas, self.bounds),
            Content::Custom(paint) => paint(canvas, self.bounds),
        }
    }

    fn pointing(&self) -> bool {
        self.button
            .as_ref()
            .is_some_and(|b| b.state.hovered(self.bounds))
            || self.children().iter().any(Self::pointing)
    }

    fn dispatch(&mut self, event: PointerEvent) -> bool {
        if let Some(button) = &mut self.button {
            let before = button.color(self.bounds);
            if button.state.update(event, self.bounds) {
                (button.action)();
                return true;
            }
            return before != button.color(self.bounds);
        }
        let mut changed = false;
        if let Content::Column { children, .. } = &mut self.content {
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
    root: Element,
    background: u32,
}

impl Ui {
    pub fn new(root: Element, background: u32) -> Self {
        Self { root, background }
    }
    pub fn root(&self) -> &Element {
        &self.root
    }
}

impl Application for Ui {
    fn on_redraw_ready(&mut self, request: Rc<dyn Fn()>) {
        self.root.connect(&request);
    }
    fn background(&self) -> u32 {
        self.background
    }
    fn layout(&mut self, (width, height): (f32, f32)) -> Result<(), WindowError> {
        let mut bounds = self.root.bounds;
        bounds.x = (width - bounds.width) * 0.5;
        bounds.y = (height - bounds.height) * 0.5;
        self.root.place(bounds)
    }
    fn draw(&mut self, canvas: &mut Canvas) {
        self.root.draw(canvas)
    }
    fn pointing(&self) -> bool {
        self.root.pointing()
    }
    fn pointer(&mut self, event: PointerEvent) -> bool {
        self.root.dispatch(event)
    }
}
