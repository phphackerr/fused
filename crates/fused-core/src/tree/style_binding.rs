use super::{Element, Length, Rc, RefCell, Subscription};

/// Reactive overrides for a label's text face.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FontOverrides {
    pub family: Option<String>,
    pub size: Option<f32>,
    pub line_height: Option<f32>,
    pub weight: Option<f32>,
    pub italic: Option<bool>,
    /// Underline and strikethrough, in that order.
    pub decoration: Option<(bool, bool)>,
}

#[derive(Default)]
struct BindingState<T> {
    value: T,
    applied: Option<T>,
    dirty: bool,
    redraw: Option<Rc<dyn Fn()>>,
}

pub(super) struct Binding<T> {
    state: Rc<RefCell<BindingState<T>>>,
    pub(super) watch: Subscription,
}

impl<T: Copy + Default + PartialEq + 'static> Binding<T> {
    pub fn connect(&self, request: &Rc<dyn Fn()>) {
        self.state.borrow_mut().redraw = Some(request.clone());
    }

    pub fn dirty(&self) -> bool {
        self.state.borrow().dirty
    }

    pub fn consume(&self) -> T {
        let mut state = self.state.borrow_mut();
        state.dirty = false;
        state.applied = Some(state.value);
        state.value
    }
    pub fn applied(&self) -> Option<T> {
        self.state.borrow().applied
    }

    pub fn value(&self) -> T {
        self.state.borrow().value
    }

    pub fn new(read: impl Fn() -> T + 'static) -> Self {
        let state = Rc::new(RefCell::new(BindingState::default()));
        let target = state.clone();
        let watch = Subscription::new(move || {
            let value = read();
            let redraw = {
                let mut state = target.borrow_mut();
                if state.value == value {
                    return;
                }
                state.value = value;
                state.dirty = true;
                state.redraw.clone()
            };
            if let Some(redraw) = redraw {
                redraw();
            }
        });
        Self { state, watch }
    }
}

impl Element {
    /// Bind top, right, bottom and left insets to reactive state.
    pub fn bound_inset(mut self, absolute: bool, read: impl Fn() -> [Length; 4] + 'static) -> Self {
        self.positioned = Some((absolute, [Length::Auto; 4]));
        self.inset_binding = Some(Binding::new(move || read().map(finite_length)));
        self
    }

    /// Bind foreground and background colors as packed RGB values.
    pub fn bound_colors(mut self, read: impl Fn() -> [Option<u32>; 2] + 'static) -> Self {
        self.color_binding = Some(Binding::new(read));
        self
    }

    /// Bind width and height. A missing axis preserves its configured dimension.
    pub fn bound_dimensions(mut self, read: impl Fn() -> [Option<Length>; 2] + 'static) -> Self {
        self.dimension_binding = Some(Binding::new(move || {
            read().map(|side| side.map(finite_length))
        }));
        self
    }

    /// The current foreground and background overrides.
    pub fn reactive_colors(&self) -> [Option<u32>; 2] {
        self.color_binding
            .as_ref()
            .map_or([None; 2], Binding::value)
    }
}

fn finite_length(length: Length) -> Length {
    match length {
        Length::Px(n) | Length::Percent(n) if !n.is_finite() => Length::Auto,
        length => length,
    }
}
