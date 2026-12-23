//! A value picked by dragging a thumb along a track.
use super::control::Watch;
use super::{Canvas, Content, Element, Length, Rect};
use crate::{Key, PointerEvent};
use fused_style::{Corner, Paint};

#[derive(Clone, Copy, Debug)]
pub struct SliderStyle {
    /// Color of the track to the right of the thumb.
    pub background: u32,
    /// Color of the thumb and the track to its left.
    pub accent: u32,
}

impl Default for SliderStyle {
    fn default() -> Self {
        Self {
            background: 0xd3d6dc,
            accent: 0x3b82f6,
        }
    }
}

/// Size of a slider with automatic dimensions.
pub(super) const NATURAL: (f32, f32) = (160., 20.);
const THUMB: f32 = 8.;
const TRACK: f32 = 4.;
/// Steps moved by Page Up and Page Down.
const PAGE: f32 = 10.;

pub(super) struct Slider {
    /// Value, minimum, maximum and step.
    pub state: Watch<[f32; 4]>,
    style: SliderStyle,
    /// Color of the thumb when it differs from the track behind it.
    pub thumb: Option<u32>,
    pub filled: Option<Paint>,
    change: Box<dyn FnMut(f32)>,
    pointer: Option<(f32, f32)>,
    dragging: bool,
}

impl Slider {
    /// Ask for a value. It is rounded to a step and kept inside the range.
    fn ask(&mut self, value: f32) {
        let [now, min, max, step] = self.state.get();
        // Also false when a side is not a number.
        if !(value.is_finite() && min <= max) {
            return;
        }
        let value = if step > 0. {
            min + ((value - min) / step).round() * step
        } else {
            value
        };
        let value = value.clamp(min, max);
        if value != now {
            fused_reactive::batch(|| (self.change)(value));
        }
    }

    fn follow(&mut self, bounds: Rect) {
        let Some((x, _)) = self.pointer.filter(|_| self.dragging) else {
            return;
        };
        let [_, min, max, _] = self.state.get();
        let travel = (bounds.width - THUMB * 2.).max(1.);
        let part = ((x - bounds.x - THUMB) / travel).clamp(0., 1.);
        self.ask(min + (max - min) * part);
    }

    pub fn pointer(&mut self, event: PointerEvent, bounds: Rect) -> bool {
        match event {
            PointerEvent::Move(x, y) => self.pointer = Some((x, y)),
            PointerEvent::Leave => self.pointer = None,
            PointerEvent::Press => {
                self.dragging = self.pointer.is_some_and(|point| bounds.contains(point))
            }
            PointerEvent::Release | PointerEvent::Cancel => {
                return std::mem::take(&mut self.dragging);
            }
        }
        self.follow(bounds);
        self.dragging
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    pub fn key(&mut self, key: &Key) -> bool {
        let [now, min, max, step] = self.state.get();
        let step = if step > 0. { step } else { (max - min) / 100. };
        let value = match key {
            Key::Left | Key::Down => now - step,
            Key::Right | Key::Up => now + step,
            Key::PageDown => now - step * PAGE,
            Key::PageUp => now + step * PAGE,
            Key::Home => min,
            Key::End => max,
            _ => return false,
        };
        self.ask(value);
        true
    }

    pub fn draw(&self, canvas: &mut Canvas, bounds: Rect, cut: bool) {
        let [now, min, max, _] = self.state.get();
        let part = if max > min {
            (now - min) / (max - min)
        } else {
            0.
        };
        let part = if part.is_finite() {
            part.clamp(0., 1.)
        } else {
            0.
        };
        let middle = bounds.y + bounds.height / 2.;
        let thumb = bounds.x + THUMB + (bounds.width - THUMB * 2.).max(0.) * part;
        let track = Rect {
            y: middle - TRACK / 2.,
            height: TRACK,
            ..bounds
        };
        let corner = |size: f32| {
            if cut {
                Corner::Cut(size)
            } else {
                Corner::Round(size)
            }
        };
        canvas.fill(track, corner(TRACK / 2.), &self.style.background.into());
        let filled = Rect {
            width: thumb - bounds.x,
            ..track
        };
        let accent = Paint::Color(self.style.accent);
        match &self.filled {
            // A gradient belongs to the track, not to its visible part.
            Some(paint) => canvas.clipped(filled, 0., |canvas| {
                canvas.fill(track, corner(TRACK / 2.), paint)
            }),
            None => canvas.fill(filled, corner(TRACK / 2.), &accent),
        }
        let area = Rect {
            x: thumb - THUMB,
            y: middle - THUMB,
            width: THUMB * 2.,
            height: THUMB * 2.,
        };
        canvas.fill(
            area,
            corner(THUMB),
            &self.thumb.map_or(accent, Paint::Color),
        );
    }
}

impl Element {
    /// A thumb on a track. `read` returns the value, the minimum, the maximum
    /// and the step; a step of zero allows any value. Dragging and the arrow
    /// keys call `change`, and the thumb follows once `read` returns the value.
    pub fn slider(
        read: impl Fn() -> [f32; 4] + 'static,
        style: SliderStyle,
        change: impl FnMut(f32) + 'static,
    ) -> Self {
        let slider = Slider {
            state: Watch::new(read),
            style,
            thumb: None,
            filled: None,
            change: Box::new(change),
            pointer: None,
            dragging: false,
        };
        Self::new(Content::Slider(slider), NATURAL.0, NATURAL.1)
            .dimensions(Length::Auto, Length::Auto)
    }

    /// Value of a slider, or `None` for other elements.
    pub fn value(&self) -> Option<f32> {
        match &self.content {
            Content::Slider(slider) => Some(slider.state.get()[0]),
            _ => None,
        }
    }
}
