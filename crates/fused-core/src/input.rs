use fused_renderer::Rect;
#[derive(Clone, Copy, Debug)]
pub enum PointerEvent {
    Move(f32, f32),
    Leave,
    Press,
    Release,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondaryButton {
    Right,
    Middle,
}

#[derive(Default, Debug)]
pub struct ButtonState {
    pointer: Option<(f32, f32)>,
    armed: bool,
}

impl ButtonState {
    pub fn hovered(&self, bounds: Rect) -> bool {
        self.pointer.is_some_and(|p| bounds.contains(p))
    }

    pub fn pressed(&self, bounds: Rect) -> bool {
        self.armed && self.hovered(bounds)
    }

    /// Forget a press that has not been released yet.
    pub(crate) fn disarm(&mut self) {
        self.armed = false;
    }

    /// A click requires both a press and a release inside the button.
    pub fn update(&mut self, event: PointerEvent, bounds: Rect) -> bool {
        match event {
            PointerEvent::Move(x, y) => self.pointer = Some((x, y)),
            PointerEvent::Leave => self.pointer = None,
            PointerEvent::Press => self.armed = self.hovered(bounds),
            PointerEvent::Release => {
                return std::mem::take(&mut self.armed) && self.hovered(bounds);
            }
            PointerEvent::Cancel => *self = Self::default(),
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::{PointerEvent::*, *};
    const B: Rect = Rect {
        x: 10.,
        y: 10.,
        width: 100.,
        height: 40.,
    };
    #[test]
    fn activates_once_on_release() {
        let mut s = ButtonState::default();
        s.update(Move(10., 10.), B);
        assert!(!s.update(Press, B));
        assert!(s.pressed(B));
        assert!(s.update(Release, B));
        assert!(!s.update(Release, B));
    }
    #[test]
    fn ignores_outside_release_and_focus_loss() {
        for event in [Move(110., 20.), Leave, Cancel] {
            let mut s = ButtonState::default();
            s.update(Move(20., 20.), B);
            s.update(Press, B);
            s.update(event, B);
            assert!(!s.update(Release, B));
        }
    }
    #[test]
    fn dragging_in_does_not_activate() {
        let mut s = ButtonState::default();
        s.update(Press, B);
        s.update(Move(20., 20.), B);
        assert!(!s.update(Release, B));
    }
}
