//! Disabled controls, checkboxes, radio buttons and values that controls follow.
use super::StateStyle;
use super::field::Request;
use super::{
    Button, ButtonStyle, Canvas, Content, Element, Length, Rc, Rect, Signal, Subscription,
};
use crate::ButtonState;
use fused_style::{Corner, Paint, mix};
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

/// Appearance of a checkbox or a radio button.
#[derive(Clone, Copy, Debug)]
pub struct CheckboxStyle {
    pub background: u32,
    pub hover: u32,
    /// Fill while checked. The mark is white or black, whichever is clearer.
    pub accent: u32,
    pub border: u32,
    pub border_width: f32,
    /// A radio button ignores it and stays round.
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
const SWITCH: (f32, f32) = (44., 24.);

pub(super) struct Check {
    pub on: Flag,
    style: CheckboxStyle,
    pub radio: Option<Radio>,
    /// Drawn as a thumb that moves from side to side.
    pub switch: bool,
    pub thumb: Option<u32>,
}

#[derive(Default)]
pub(super) struct Radio {
    /// Key of the signal that the buttons of one group write.
    pub group: Option<usize>,
    /// Keeps the key unique for the lifetime of the button.
    _signal: Option<Box<dyn std::any::Any>>,
}

impl Check {
    pub fn radius(&self, bounds: Rect) -> f32 {
        if self.radio.is_some() {
            bounds.width.min(bounds.height) / 2.
        } else {
            self.style.radius
        }
    }

    /// Size with automatic dimensions.
    pub fn natural(&self) -> (f32, f32) {
        if self.switch { SWITCH } else { (SIZE, SIZE) }
    }

    /// `on` goes from 0 to 1. The background without a mark is there already.
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        bounds: Rect,
        corner: Corner,
        on: f32,
        checked: &StateStyle,
    ) {
        let s = &self.style;
        let accent = Paint::Color(s.accent);
        let fill = checked.background.as_ref().unwrap_or(&accent);
        let nothing = Paint::Color(0xff000000);
        canvas.fill(bounds, corner, &nothing.mix(fill, on));
        // A checked box had no border of its own, so only a rule adds one.
        let around = match (checked.border, fill) {
            (Some(border), _) => border,
            (None, Paint::Color(fill)) => *fill,
            _ => 0xff000000,
        };
        let border = mix(s.border, around, on);
        canvas.stroke(bounds, corner, s.border_width, &border.into());
        let mark = checked.color.or(self.thumb).unwrap_or(legible(s.accent));
        if self.switch {
            let thumb = self.thumb.unwrap_or(s.border);
            return self.draw_thumb(canvas, bounds, corner, on, mix(thumb, mark, on));
        }
        if on <= 0. {
            return;
        }
        let mark = fused_style::with_opacity(mark, on);
        let side = bounds.width.min(bounds.height);
        let (x, y) = (
            bounds.x + (bounds.width - side) / 2.,
            bounds.y + (bounds.height - side) / 2.,
        );
        if self.radio.is_some() {
            let dot = side * 0.4;
            let area = Rect {
                x: x + (side - dot) / 2.,
                y: y + (side - dot) / 2.,
                width: dot,
                height: dot,
            };
            canvas.rounded_rect(area, dot / 2., mark);
            return;
        }
        let tick = [(0.25, 0.52), (0.43, 0.7), (0.76, 0.32)];
        canvas.polyline(
            &tick.map(|(dx, dy)| (x + dx * side, y + dy * side)),
            side / 9.,
            mark,
        );
    }

    fn draw_thumb(&self, canvas: &mut Canvas, bounds: Rect, corner: Corner, on: f32, color: u32) {
        let side = bounds.height * 0.6;
        let inset = (bounds.height - side) / 2.;
        let area = Rect {
            x: bounds.x + inset + (bounds.width - bounds.height) * on,
            y: bounds.y + inset,
            width: side,
            height: side,
        };
        // Round, or a diamond in a box with cut corners.
        let corner = match corner {
            Corner::Round(_) => Corner::Round(side / 2.),
            Corner::Cut(_) => Corner::Cut(side / 2.),
        };
        canvas.fill(area, corner, &color.into());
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
        Self::check(checked, style, None, move |on| change(!on))
    }

    /// A round button that shows `checked`. A click or Space calls `change`
    /// unless the button is already checked. See [`Element::radio_group`].
    pub fn radio(
        checked: impl Fn() -> bool + 'static,
        style: CheckboxStyle,
        mut change: impl FnMut() + 'static,
    ) -> Self {
        Self::check(checked, style, Some(Radio::default()), move |on| {
            if !on {
                change()
            }
        })
    }

    /// Join the radio buttons that write to the same signal. The group is one
    /// Tab stop, and the arrow keys choose another button in it.
    pub fn radio_group<T: 'static>(mut self, signal: &Signal<T>) -> Self {
        if let Content::Check(Check {
            radio: Some(radio), ..
        }) = &mut self.content
        {
            *radio = Radio {
                group: Some(signal.key()),
                _signal: Some(Box::new(signal.clone())),
            };
        }
        self
    }

    /// `press` receives the current state.
    fn check(
        checked: impl Fn() -> bool + 'static,
        style: CheckboxStyle,
        radio: Option<Radio>,
        mut press: impl FnMut(bool) + 'static,
    ) -> Self {
        let on = Flag::new(checked);
        let value = on.value.clone();
        let check = Check {
            on,
            style,
            radio,
            switch: false,
            thumb: None,
        };
        let mut node = Self::new(Content::Check(check), SIZE, SIZE);
        node.button = Some(Button {
            state: ButtonState::default(),
            style: ButtonStyle {
                normal: style.background,
                hover: style.hover,
                pressed: style.hover,
                radius: style.radius,
            },
            action: Box::new(move || {
                let on = *value.borrow();
                press(on)
            }),
        });
        // A long label next to the box must not squeeze it.
        node.dimensions(Length::Auto, Length::Auto).shrink(0.)
    }

    /// Draw a checkbox as a switch with a thumb that moves from side to side.
    pub fn switch(mut self) -> Self {
        if let Content::Check(check) = &mut self.content {
            check.switch = true;
        }
        self
    }

    /// Let clicks anywhere in this container act on its first control.
    pub fn labelled(mut self) -> Self {
        self.labels = true;
        self
    }

    /// State of a checkbox or a radio button, or `None` for other elements.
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
