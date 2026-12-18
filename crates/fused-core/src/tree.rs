//! Retained, fixed-size elements laid out in logical pixels.
use crate::{
    Application, ButtonState, Canvas, PointerEvent, Rect, WindowError, layout::layout_flex,
};
use fused_reactive::Subscription;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

mod dynamic;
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
    explicit_width: Option<f32>,
    explicit_height: Option<f32>,
    radius: f32,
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
            explicit_width: None,
            explicit_height: None,
            radius: 0.,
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
            self.explicit_width = Some(self.bounds.width);
        }
        if let Some(height) = height {
            self.bounds.height = height.max(0.);
            self.explicit_height = Some(self.bounds.height);
        }
        self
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
        let mut group = Self::new(
            Content::Flex {
                children,
                gap,
                row,
                padding: 0.,
            },
            0.,
            0.,
        );
        group.measure_group();
        group
    }

    /// Uniform logical-pixel padding inside a flex container.
    pub fn padded(mut self, amount: f32) -> Self {
        if let Content::Flex { padding, .. } = &mut self.content {
            *padding = amount.max(0.);
            self.measure_group();
        }
        self
    }

    fn measure_group(&mut self) {
        let Content::Flex {
            children,
            gap,
            row,
            padding,
        } = &self.content
        else {
            return;
        };
        let mut main = 0_f32;
        let mut cross = 0_f32;
        for (i, c) in children.iter().filter(|c| !c.hidden()).enumerate() {
            let (w, h) = (c.bounds.width, c.bounds.height);
            if i > 0 {
                main += gap
            }
            main += if *row { w } else { h };
            cross = cross.max(if *row { h } else { w });
        }
        let (w, h) = if *row { (main, cross) } else { (cross, main) };
        self.bounds.width = self.explicit_width.unwrap_or(w + 2. * padding);
        self.bounds.height = self.explicit_height.unwrap_or(h + 2. * padding);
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
        if let Some(mount) = self.mount.take() {
            self.cleanup = Some(mount())
        }
        if let Content::Flex {
            children,
            gap,
            row,
            padding,
        } = &mut self.content
        {
            let sizes = children
                .iter()
                .filter(|c| !c.hidden())
                .map(|c| (c.bounds.width, c.bounds.height))
                .collect::<Vec<_>>();
            let mut positions = vec![Rect::default(); sizes.len()];
            layout_flex(
                (
                    (bounds.width - 2. * *padding).max(0.),
                    (bounds.height - 2. * *padding).max(0.),
                ),
                &sizes,
                *gap,
                *row,
                &mut positions,
            )?;
            for (child, mut pos) in children.iter_mut().filter(|c| !c.hidden()).zip(positions) {
                pos.x += bounds.x + *padding;
                pos.y += bounds.y + *padding;
                child.place(pos)?;
            }
        }
        Ok(())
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
        for child in self.children() {
            child.connect(request);
        }
    }

    fn draw(&self, canvas: &mut Canvas) {
        if let Some(background) = self.background {
            canvas.rounded_rect(self.bounds, self.radius, background);
        }
        if let Some(button) = &self.button {
            canvas.rounded_rect(self.bounds, button.style.radius, button.color(self.bounds));
        }
        match &self.content {
            Content::Flex { children, .. } => {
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
    pointer_position: Option<(f32, f32)>,
    request: Option<Rc<dyn Fn()>>,
    viewport: (f32, f32),
    root: Element,
    background: u32,
}

impl Ui {
    pub fn new(root: Element, background: u32) -> Self {
        Self {
            pointer_position: None,
            root,
            background,
            request: None,
            viewport: (0., 0.),
        }
    }
    pub fn root(&self) -> &Element {
        &self.root
    }
}

impl Application for Ui {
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
        if self.root.reconcile()? {
            self.place()?
        }
        Ok(())
    }
    fn draw(&mut self, canvas: &mut Canvas) {
        self.root.draw(canvas)
    }
    fn pointing(&self) -> bool {
        self.root.pointing()
    }
    fn pointer(&mut self, event: PointerEvent) -> bool {
        match event {
            PointerEvent::Move(x, y) => self.pointer_position = Some((x, y)),
            PointerEvent::Leave | PointerEvent::Cancel => self.pointer_position = None,
            _ => {}
        }
        self.root.dispatch(event)
    }
}

impl Ui {
    fn place(&mut self) -> Result<(), WindowError> {
        let (width, height) = self.viewport;
        if let Some(request) = &self.request {
            self.root.connect(request)
        }
        let mut bounds = self.root.bounds;
        bounds.x = (width - bounds.width) * 0.5;
        bounds.y = (height - bounds.height) * 0.5;
        self.root.place(bounds)?;
        if let Some((x, y)) = self.pointer_position {
            self.root.dispatch(PointerEvent::Move(x, y));
        }
        Ok(())
    }
}
