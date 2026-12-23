//! Looks of a control in its states, opacity and motion.
use super::{Canvas, Content, Element, style_binding::Binding};
use fused_style::{Paint, mix};
use std::cell::{Cell, RefCell};

/// Changes to the look of a button or a checkbox in one state. A pressed
/// button also has the look of a button under the pointer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateStyle {
    pub background: Option<Paint>,
    pub border: Option<u32>,
    pub color: Option<u32>,
    /// `transform: scale()`. The place of the control stays the same.
    pub scale: Option<f32>,
}

/// Looks of a control in all of its states.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StateStyles {
    pub normal: StateStyle,
    pub hover: StateStyle,
    pub pressed: StateStyle,
    pub disabled: StateStyle,
    /// A checkbox or a radio button that is on.
    pub checked: StateStyle,
}

/// Speed of a change over time: two points of a cubic curve, like
/// `cubic-bezier()` in CSS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Easing(pub [f32; 4]);

impl Easing {
    pub const LINEAR: Self = Self([0., 0., 1., 1.]);
    pub const EASE: Self = Self([0.25, 0.1, 0.25, 1.]);
    pub const EASE_IN: Self = Self([0.42, 0., 1., 1.]);
    pub const EASE_OUT: Self = Self([0., 0., 0.58, 1.]);
    pub const EASE_IN_OUT: Self = Self([0.42, 0., 0.58, 1.]);

    /// Part of the change that is done after this part of the time.
    pub fn at(self, time: f32) -> f32 {
        if self == Self::LINEAR || time <= 0. || time >= 1. {
            return time.clamp(0., 1.);
        }
        let [x1, y1, x2, y2] = self.0;
        let curve = |a: f32, b: f32, t: f32| {
            let rest = 1. - t;
            3. * a * t * rest * rest + 3. * b * t * t * rest + t * t * t
        };
        // The first coordinate only grows, so halving finds its place.
        let (mut low, mut high) = (0., 1.);
        for _ in 0..20 {
            let middle = (low + high) / 2.;
            if curve(x1, x2, middle) < time {
                low = middle
            } else {
                high = middle
            }
        }
        curve(y1, y2, low)
    }
}

/// How long a control takes to change its look.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transition {
    pub seconds: f32,
    pub easing: Easing,
}

/// One moment of an [`Animation`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Keyframe {
    /// Part of the duration, from 0 to 1.
    pub at: f32,
    pub opacity: f32,
    /// Distance from the place of the element in logical pixels.
    pub shift: (f32, f32),
    pub scale: f32,
}

impl Keyframe {
    /// The element as it is without an animation.
    pub const REST: Self = Self {
        at: 0.,
        opacity: 1.,
        shift: (0., 0.),
        scale: 1.,
    };
}

/// Motion that starts when an element is drawn for the first time.
#[derive(Clone, Debug, PartialEq)]
pub struct Animation {
    /// In the order of time.
    pub frames: Vec<Keyframe>,
    pub seconds: f32,
    pub delay: f32,
    /// `None` repeats it for as long as the element exists.
    pub count: Option<f32>,
    /// Every second time goes backwards.
    pub alternate: bool,
    /// Applies between each two frames, as in CSS.
    pub easing: Easing,
}

impl Animation {
    /// The state after some seconds, or `None` when it is over.
    fn at(&self, seconds: f32) -> Option<Keyframe> {
        let time = (seconds - self.delay).max(0.) / self.seconds.max(1e-3);
        if self.count.is_some_and(|count| time >= count) {
            return None;
        }
        let mut part = time.fract();
        if self.alternate && time as u64 % 2 == 1 {
            part = 1. - part;
        }
        let next = self.frames.iter().position(|frame| frame.at >= part);
        let next = next.unwrap_or(self.frames.len().checked_sub(1)?);
        let (a, b) = (self.frames[next.saturating_sub(1)], self.frames[next]);
        let part = if b.at > a.at {
            self.easing.at((part - a.at) / (b.at - a.at))
        } else {
            1.
        };
        let between = |a: f32, b: f32| a + (b - a) * part;
        Some(Keyframe {
            at: 0.,
            opacity: between(a.opacity, b.opacity),
            shift: (between(a.shift.0, b.shift.0), between(a.shift.1, b.shift.1)),
            scale: between(a.scale, b.scale),
        })
    }
}

/// A value on its way to another one.
struct Tween<T> {
    from: T,
    to: T,
    since: f64,
}

/// A value that follows its target with a delay.
struct Follow<T>(RefCell<Option<Tween<T>>>);

impl<T> Default for Follow<T> {
    fn default() -> Self {
        Self(RefCell::new(None))
    }
}

impl<T: Clone + PartialEq> Follow<T> {
    fn get(
        &self,
        canvas: &mut Canvas,
        transition: Option<Transition>,
        target: T,
        between: impl Fn(&T, &T, f32) -> T,
    ) -> T {
        let (Some(transition), false) = (transition, canvas.is_still()) else {
            self.0.replace(None);
            return target;
        };
        let now = canvas.time();
        let mut tween = self.0.borrow_mut();
        let Some(tween) = tween.as_mut() else {
            *tween = Some(Tween {
                from: target.clone(),
                to: target.clone(),
                since: f64::NEG_INFINITY,
            });
            return target;
        };
        let place = |tween: &Tween<T>| {
            let part = ((now - tween.since) as f32 / transition.seconds.max(1e-3)).min(1.);
            let value = if part < 1. {
                between(&tween.from, &tween.to, transition.easing.at(part))
            } else {
                tween.to.clone()
            };
            (value, part < 1.)
        };
        if tween.to != target {
            let from = place(tween).0;
            *tween = Tween {
                from,
                to: target,
                since: now,
            };
        }
        let (value, moving) = place(tween);
        if moving {
            canvas.animate();
        }
        value
    }
}

/// Everything about an element that most elements do without.
#[derive(Default)]
pub(super) struct Effects {
    pub states: StateStyles,
    pub opacity: Option<f32>,
    pub opacity_binding: Option<Binding<f32>>,
    pub transition: Option<Transition>,
    animation: Option<Animation>,
    /// When the animation began.
    since: Cell<Option<f64>>,
    background: Follow<Paint>,
    border: Follow<u32>,
    color: Follow<u32>,
    checked: Follow<f32>,
    /// Opacity and scale.
    pose: Follow<(f32, f32)>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum State {
    Normal,
    Hover,
    Pressed,
    Disabled,
}

impl StateStyles {
    /// The nearest state that sets a property.
    fn find<T>(&self, state: State, get: impl Fn(&StateStyle) -> Option<T>) -> Option<T> {
        let order: &[&StateStyle] = match state {
            State::Normal => &[&self.normal],
            State::Hover => &[&self.hover, &self.normal],
            State::Pressed => &[&self.pressed, &self.hover, &self.normal],
            State::Disabled => &[&self.disabled, &self.normal],
        };
        order.iter().find_map(|style| get(style))
    }
}

impl Element {
    pub(super) fn state(&self) -> State {
        match &self.button {
            _ if self.is_disabled() => State::Disabled,
            Some(button) if button.state.pressed(self.bounds) => State::Pressed,
            Some(button) if button.state.hovered(self.bounds) => State::Hover,
            _ => State::Normal,
        }
    }

    fn effects(&mut self) -> &mut Effects {
        self.effects.get_or_insert_default()
    }

    /// Opacity, distance and scale at this moment.
    pub(super) fn pose(&self, canvas: &mut Canvas) -> Keyframe {
        let state = self.state();
        let disabled = match state {
            State::Disabled => self.disabled_style.opacity,
            _ => 1.,
        };
        let Some(effects) = &self.effects else {
            return Keyframe {
                opacity: disabled,
                ..Keyframe::REST
            };
        };
        let opacity = effects.opacity_binding.as_ref().map(Binding::value);
        let opacity = opacity.or(effects.opacity).unwrap_or(1.).clamp(0., 1.) * disabled;
        let scale = effects
            .states
            .find(state, |style| style.scale)
            .unwrap_or(1.);
        let (opacity, scale) = effects.pose.get(
            canvas,
            effects.transition,
            (opacity, scale),
            |a, b, part| (a.0 + (b.0 - a.0) * part, a.1 + (b.1 - a.1) * part),
        );
        let mut pose = Keyframe {
            opacity,
            scale,
            ..Keyframe::REST
        };
        if let Some(animation) = effects.animation.as_ref().filter(|_| !canvas.is_still()) {
            let since = effects.since.get().unwrap_or(canvas.time());
            effects.since.set(Some(since));
            if let Some(frame) = animation.at((canvas.time() - since) as f32) {
                pose.opacity *= frame.opacity;
                pose.scale *= frame.scale;
                pose.shift = frame.shift;
                canvas.animate();
            }
        }
        pose
    }

    /// Background of a button.
    pub(super) fn face(&self, canvas: &mut Canvas, plain: u32) -> Paint {
        let Some(effects) = &self.effects else {
            return Paint::Color(plain);
        };
        let paint = effects
            .states
            .find(self.state(), |style| style.background.clone());
        let paint = paint.unwrap_or(Paint::Color(plain));
        effects
            .background
            .get(canvas, effects.transition, paint, Paint::mix)
    }

    /// Color of a border around the element.
    pub(super) fn edge(&self, canvas: &mut Canvas, plain: u32) -> u32 {
        let Some(effects) = &self.effects else {
            return plain;
        };
        let color = effects.states.find(self.state(), |style| style.border);
        let color = color.unwrap_or(plain);
        effects
            .border
            .get(canvas, effects.transition, color, |a, b, part| {
                mix(*a, *b, part)
            })
    }

    /// Color of text, where it differs from the usual one in some state.
    pub(super) fn ink(&self, canvas: &mut Canvas, plain: u32) -> u32 {
        let Some(effects) = &self.effects else {
            return plain;
        };
        let color = effects.states.find(self.state(), |style| style.color);
        let color = color.unwrap_or(plain);
        effects
            .color
            .get(canvas, effects.transition, color, |a, b, part| {
                mix(*a, *b, part)
            })
    }

    /// How far a checkbox is from off to on.
    pub(super) fn checked_part(&self, canvas: &mut Canvas, on: bool) -> f32 {
        let target = if on { 1. } else { 0. };
        let Some(effects) = &self.effects else {
            return target;
        };
        effects
            .checked
            .get(canvas, effects.transition, target, |a, b, part| {
                a + (b - a) * part
            })
    }

    pub(super) fn checked_style(&self) -> StateStyle {
        let effects = self.effects.as_ref();
        effects.map_or_else(StateStyle::default, |e| e.states.checked.clone())
    }

    /// `corner-shape: bevel`: cut the corners straight instead of rounding
    /// them. The size of a cut is the radius.
    pub fn cut_corners(mut self) -> Self {
        self.cut = true;
        self
    }

    /// Paint a color or a gradient behind this element's content.
    pub fn filled(mut self, paint: impl Into<Paint>, radius: f32) -> Self {
        self.background = Some(paint.into());
        self.radius = radius.max(0.);
        self
    }

    /// Change the look of a button or a checkbox in its states.
    pub fn state_styles(mut self, states: StateStyles) -> Self {
        self.effects().states = states;
        self
    }

    /// Change colors, scale and opacity gradually.
    pub fn transition(mut self, transition: Transition) -> Self {
        self.effects().transition = Some(transition);
        self
    }

    /// Move the element from its first frame on.
    pub fn animation(mut self, animation: Animation) -> Self {
        self.effects().animation = Some(animation);
        self
    }

    /// Draw the element and its children as one group, from 0 to 1. The group
    /// ends at the bounds of the element.
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.effects().opacity = Some(opacity);
        self
    }

    /// Bind the opacity to reactive state.
    pub fn bound_opacity(mut self, read: impl Fn() -> f32 + 'static) -> Self {
        self.effects().opacity_binding = Some(Binding::new(read));
        self
    }

    /// An area painted by a function. It is called for every frame of the
    /// window; [`Canvas::animate`] asks for the next one.
    pub fn canvas(draw: impl Fn(&mut Canvas, super::Rect) + 'static) -> Self {
        Self::paint((0., 0.), draw).dimensions(super::Length::Auto, super::Length::Auto)
    }

    /// Request a frame when anything that `read` reads changes.
    pub fn repaints(mut self, read: impl Fn() + 'static) -> Self {
        let turn = Cell::new(0_u64);
        self.repaint = Some(Binding::new(move || {
            read();
            turn.set(turn.get() + 1);
            turn.get()
        }));
        self
    }

    /// Color of the thumb of a slider or of a switch.
    pub fn thumb_color(mut self, color: u32) -> Self {
        match &mut self.content {
            Content::Slider(slider) => slider.thumb = Some(color),
            Content::Check(check) => check.thumb = Some(color),
            _ => {}
        }
        self
    }

    /// Paint the part of a slider that is behind the thumb. A gradient spans
    /// the whole track.
    pub fn track_fill(mut self, paint: impl Into<Paint>) -> Self {
        if let Content::Slider(slider) = &mut self.content {
            slider.filled = Some(paint.into());
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(at: f32, x: f32) -> Keyframe {
        Keyframe {
            at,
            shift: (x, 0.),
            ..Keyframe::REST
        }
    }

    fn motion(count: Option<f32>, alternate: bool) -> Animation {
        Animation {
            frames: vec![frame(0., 0.), frame(0.5, 10.), frame(1., 0.)],
            seconds: 2.,
            delay: 1.,
            count,
            alternate,
            easing: Easing::LINEAR,
        }
    }

    #[test]
    fn frames_follow_each_other() {
        let once = motion(Some(1.), false);
        let x = |seconds| once.at(seconds).map(|frame| frame.shift.0);
        assert_eq!(x(0.5), Some(0.), "it waits for its delay");
        assert_eq!(x(1.5), Some(5.));
        assert_eq!(x(2.), Some(10.));
        assert_eq!(x(2.5), Some(5.));
        assert_eq!(x(3.), None);
        let mut endless = motion(None, true);
        endless.frames.pop();
        endless.frames[1].at = 1.;
        let x = |seconds| endless.at(seconds).map(|frame| frame.shift.0);
        assert_eq!((x(2.), x(4.)), (Some(5.), Some(5.)));
        assert_eq!((x(2.5), x(3.5)), (Some(7.5), Some(7.5)), "it turns back");
    }

    #[test]
    fn easing_begins_and_ends_with_the_change() {
        for easing in [Easing::LINEAR, Easing::EASE, Easing::EASE_IN_OUT] {
            assert_eq!((easing.at(0.), easing.at(1.)), (0., 1.));
        }
        assert!((Easing::EASE_IN_OUT.at(0.5) - 0.5).abs() < 1e-3);
        assert!(Easing::EASE_IN.at(0.3) < 0.2);
        assert!(Easing::EASE_OUT.at(0.3) > 0.4);
    }

    #[test]
    fn a_value_moves_to_its_target_and_can_turn_back() {
        let follow = Follow::default();
        let transition = Some(Transition {
            seconds: 1.,
            easing: Easing::LINEAR,
        });
        let mut canvas = Canvas::default();
        let mut at = |seconds, target: f32| {
            canvas.begin(1., 0);
            canvas.set_time(seconds);
            let value = follow.get(&mut canvas, transition, target, |a, b, p| a + (b - a) * p);
            (value, canvas.is_animated())
        };
        assert_eq!(at(Some(0.), 0.), (0., false));
        assert_eq!(at(Some(5.), 10.), (0., true));
        assert_eq!(at(Some(5.5), 10.), (5., true));
        assert_eq!(at(Some(5.5), 0.), (5., true));
        assert_eq!(at(Some(6.), 0.), (2.5, true));
        assert_eq!(at(Some(7.), 0.), (0., false));
        assert_eq!(at(None, 10.), (10., false), "a still picture does not wait");
    }
}
