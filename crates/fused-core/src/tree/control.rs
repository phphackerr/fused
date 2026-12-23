//! Disabled controls, checkboxes and values that controls follow.
use super::field::Request;
use super::{Button, ButtonStyle, Canvas, Content, Element, Length, Rc, Rect, Subscription};
use crate::ButtonState;
use std::cell::RefCell;

/// A reactive value that requests a frame when it changes.
pub(super) struct Watch<T> {
    value: Rc<RefCell<T>>,
    request: Request,
    _watch: Subscription,
}

pub(super) type Flag = Watch<bool>;

impl<T: Clone + Default + PartialEq + 'static> Watch<T> {
    pub fn new(read: impl Fn() -> T + 'static) -> Self {
        let value = Rc::new(RefCell::new(T::default()));
        let request = Request::default();
        let watch = Subscription::new({
            let (value, request) = (value.clone(), request.clone());
            move || {
                let next = read();
                if *value.borrow() != next {
                    value.replace(next);
                    let request = request.borrow().clone();
                    if let Some(request) = request {
                        request()
                    }
                }
            }
        });
        Self {
            value,
            request,
            _watch: watch,
        }
    }
    pub fn get(&self) -> T {
        self.value.borrow().clone()
    }
    pub fn with<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        read(&self.value.borrow())
    }
    pub fn connect(&self, request: &Rc<dyn Fn()>) {
        self.request.replace(Some(request.clone()));
    }
}

/// Appearance of a control while it is disabled.
#[derive(Clone, Copy, Debug)]
pub struct DisabledStyle {
    /// Applies to the whole control, from 0 to 1.
    pub opacity: f32,
    pub background: Option<u32>,
    pub color: Option<u32>,
}

impl Default for DisabledStyle {
    fn default() -> Self {
        Self {
            opacity: 0.5,
            background: None,
            color: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CheckboxStyle {
    pub background: u32,
    pub hover: u32,
    /// Fill while checked. The tick is white or black, whichever is clearer.
    pub accent: u32,
    pub border: u32,
    pub border_width: f32,
    pub radius: f32,
}

impl Default for CheckboxStyle {
    fn default() -> Self {
        Self {
            background: 0xffffff,
            hover: 0xffffff,
            accent: 0x3b82f6,
            border: 0xb8bcc4,
            border_width: 1.,
            radius: 4.,
        }
    }
}

/// White or black, whichever is clearer on a color.
pub(super) fn legible(background: u32) -> u32 {
    let [_, r, g, b] = background.to_be_bytes().map(f32::from);
    if r * 0.299 + g * 0.587 + b * 0.114 > 170. {
        0x000000
    } else {
        0xffffff
    }
}

const SIZE: f32 = 18.;

pub(super) struct Check {
    pub on: Flag,
    style: CheckboxStyle,
}

impl Check {
    pub fn draw(&self, canvas: &mut Canvas, bounds: Rect) {
        let s = &self.style;
        if !self.on.get() {
            if s.border_width > 0. {
                canvas.outline(bounds, s.radius, s.border_width, s.border);
            }
            return;
        }
        canvas.rounded_rect(bounds, s.radius, s.accent);
        let side = bounds.width.min(bounds.height);
        let (x, y) = (
            bounds.x + (bounds.width - side) / 2.,
            bounds.y + (bounds.height - side) / 2.,
        );
        let tick = [(0.25, 0.52), (0.43, 0.7), (0.76, 0.32)];
        canvas.polyline(
            &tick.map(|(dx, dy)| (x + dx * side, y + dy * side)),
            side / 9.,
            legible(s.accent),
        );
    }
}

impl Element {
    /// A box that shows `checked`. A click or Space calls `change` with the
    /// opposite value, and the box follows once `checked` returns it.
    pub fn checkbox(
        checked: impl Fn() -> bool + 'static,
        style: CheckboxStyle,
        mut change: impl FnMut(bool) + 'static,
    ) -> Self {
        let on = Flag::new(checked);
        let value = on.value.clone();
        let mut node = Self::new(Content::Check(Check { on, style }), SIZE, SIZE);
        node.button = Some(Button {
            state: ButtonState::default(),
            style: ButtonStyle {
                normal: style.background,
                hover: style.hover,
                pressed: style.hover,
                radius: style.radius,
            },
            action: Box::new(move || {
                let next = !*value.borrow();
                change(next)
            }),
        });
        // A long label next to the box must not squeeze it.
        node.dimensions(Length::Auto, Length::Auto).shrink(0.)
    }

    /// Let clicks anywhere in this container act on its first control.
    pub fn labelled(mut self) -> Self {
        self.labels = true;
        self
    }

    /// State of a checkbox, or `None` for other elements.
    pub fn checked(&self) -> Option<bool> {
        match &self.content {
            Content::Check(check) => Some(check.on.get()),
            _ => None,
        }
    }

    /// Ignore the pointer and the keyboard while `read` returns true.
    pub fn disabled(mut self, read: impl Fn() -> bool + 'static) -> Self {
        self.disabled = Some(Flag::new(read));
        self
    }

    pub fn disabled_style(mut self, style: DisabledStyle) -> Self {
        self.disabled_style = style;
        self
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled.as_ref().is_some_and(Flag::get)
    }
}

/// Size of a checkbox with automatic dimensions.
pub(super) const NATURAL: (f32, f32) = (SIZE, SIZE);
