use super::{Canvas, Content, Element, Overflow, PointerEvent, Rect, Ui};

#[derive(Default)]
pub(super) struct Scroll {
    /// `scrollbar-color`: the part that moves.
    pub color: Option<u32>,
    pub x: Overflow,
    pub y: Overflow,
    pub offset: (f32, f32),
    limit: (f32, f32),
}

impl Scroll {
    pub fn clips(&self) -> bool {
        self.x != Overflow::Visible || self.y != Overflow::Visible
    }
    pub fn resize(&mut self, area: Rect, extent: (f32, f32)) {
        let limit = |mode, n: f32| {
            if matches!(mode, Overflow::Auto | Overflow::Scroll) {
                n.max(0.)
            } else {
                0.
            }
        };
        self.limit = (
            limit(self.x, extent.0 - area.width),
            limit(self.y, extent.1 - area.height),
        );
        self.offset.0 = self.offset.0.min(self.limit.0);
        self.offset.1 = self.offset.1.min(self.limit.1);
    }
}

impl Element {
    /// Configure horizontal and vertical overflow for a flex container.
    pub fn overflow(mut self, x: Overflow, y: Overflow) -> Self {
        self.scroll.x = x;
        self.scroll.y = y;
        self
    }

    pub fn scrollbar_color(mut self, color: u32) -> Self {
        self.scroll.color = Some(color);
        self
    }

    pub fn scroll_offset(&self) -> (f32, f32) {
        self.scroll.offset
    }
    pub fn scroll_limit(&self) -> (f32, f32) {
        self.scroll.limit
    }

    fn translate(&mut self, dx: f32, dy: f32) {
        self.bounds.x += dx;
        self.bounds.y += dy;
        if let Content::Flex { children, .. } = &mut self.content {
            for child in children {
                child.translate(dx, dy)
            }
        }
    }

    // Consume only the distance this viewport can travel, then let the
    // enclosing viewport handle any remaining wheel movement.
    fn scroll_at(&mut self, point: (f32, f32), delta: &mut (f32, f32)) {
        if self.hidden() || self.scroll.clips() && !self.bounds.contains(point) {
            return;
        }
        if let Content::Flex { children, .. } = &mut self.content {
            for child in children.iter_mut().rev() {
                child.scroll_at(point, delta);
                if *delta == (0., 0.) {
                    return;
                }
            }
        }
        if !self.bounds.contains(point) {
            return;
        }
        self.consume(delta)
    }

    fn consume(&mut self, delta: &mut (f32, f32)) {
        let s = &mut self.scroll;
        let old = s.offset;
        s.offset.0 = (old.0 + delta.0).clamp(0., s.limit.0);
        s.offset.1 = (old.1 + delta.1).clamp(0., s.limit.1);
        let (dx, dy) = (old.0 - s.offset.0, old.1 - s.offset.1);
        if dx != 0. || dy != 0. {
            delta.0 += dx;
            delta.1 += dy;
            // A text area has no children and scrolls while drawing.
            if let Content::Flex { children, .. } = &mut self.content {
                for child in children {
                    child.translate(dx, dy)
                }
            }
        }
    }

    /// Scroll every enclosing viewport just enough to show an element.
    /// With `caret`, show only the caret of a text area, which can be larger
    /// than the viewport. Returns the final bounds of the shown area, or
    /// `None` if the element is not in this subtree.
    pub(super) fn reveal(&mut self, id: super::NodeId, caret: bool) -> Option<Rect> {
        if self.hidden() {
            return None;
        }
        if self.id == id {
            if let Content::Input(field) = &self.content
                && caret
                && field.multiline()
                && let Some(area) = field.caret_rect(self.bounds, self.scroll.offset.1)
            {
                return Some(area);
            }
            return Some(self.bounds);
        }
        let Content::Flex { children, .. } = &mut self.content else {
            return None;
        };
        let mut target = children
            .iter_mut()
            .find_map(|child| child.reveal(id, caret))?;
        if self.scroll.clips() {
            // Align the near edge when the target is larger than the viewport.
            let shift = |start: f32, size: f32, view: f32, span: f32| {
                let (before, after) = (start - view, start + size - view - span);
                if before < 0. {
                    before
                } else {
                    after.clamp(0., before)
                }
            };
            let area = self.bounds;
            let wanted = (
                shift(target.x, target.width, area.x, area.width),
                shift(target.y, target.height, area.y, area.height),
            );
            let mut rest = wanted;
            self.consume(&mut rest);
            target.x -= wanted.0 - rest.0;
            target.y -= wanted.1 - rest.1;
        }
        Some(target)
    }

    fn thumb(&self, vertical: bool) -> Option<(Rect, f32)> {
        let r = self.bounds;
        let (axis, offset, limit) = if vertical {
            (r.height, self.scroll.offset.1, self.scroll.limit.1)
        } else {
            (r.width, self.scroll.offset.0, self.scroll.limit.0)
        };
        if limit <= 0. || axis < 12. {
            return None;
        }
        let track = axis - 8.;
        let thumb = (track * axis / (limit + axis)).max(18.).min(track * 0.8);
        let ratio = (track - thumb) / limit;
        let start = 4. + ratio * offset;
        let rect = if vertical {
            Rect {
                x: r.x + r.width - 6.,
                y: r.y + start,
                width: 3.,
                height: thumb,
            }
        } else {
            Rect {
                x: r.x + start,
                y: r.y + r.height - 6.,
                width: thumb,
                height: 3.,
            }
        };
        Some((rect, ratio))
    }

    pub(super) fn paint_bars(&self, canvas: &mut Canvas) {
        for vertical in [true, false] {
            if let Some((rect, _)) = self.thumb(vertical) {
                canvas.rounded_rect(rect, 1.5, self.scroll.color.unwrap_or(0x898d96));
            }
        }
    }

    fn grab(&self, point: (f32, f32)) -> Option<Drag> {
        if self.hidden() || self.scroll.clips() && !self.bounds.contains(point) {
            return None;
        }
        for vertical in [true, false] {
            if let Some((mut thumb, _)) = self.thumb(vertical) {
                if vertical {
                    thumb.x -= 4.;
                    thumb.width += 7.;
                } else {
                    thumb.y -= 4.;
                    thumb.height += 7.;
                }
                if thumb.contains(point) {
                    return Some(Drag {
                        id: self.id,
                        vertical,
                        last: point,
                    });
                }
            }
        }
        self.children()
            .iter()
            .rev()
            .find_map(|child| child.grab(point))
    }

    fn drag_to(&mut self, drag: &Drag, point: (f32, f32)) -> bool {
        if self.id == drag.id {
            let Some((_, ratio)) = self.thumb(drag.vertical) else {
                return false;
            };
            let mut delta = if drag.vertical {
                (0., (point.1 - drag.last.1) / ratio)
            } else {
                ((point.0 - drag.last.0) / ratio, 0.)
            };
            self.consume(&mut delta);
            return true;
        }
        if let Content::Flex { children, .. } = &mut self.content {
            return children.iter_mut().any(|child| child.drag_to(drag, point));
        }
        false
    }
}

pub(super) struct Drag {
    id: super::NodeId,
    vertical: bool,
    last: (f32, f32),
}

impl Ui {
    pub(super) fn drag_scrollbar(&mut self, event: PointerEvent) -> bool {
        match event {
            PointerEvent::Press => {
                self.drag = self.pointer_position.and_then(|p| self.root.grab(p));
                if self.drag.is_some() {
                    self.root.dispatch(PointerEvent::Cancel);
                }
                self.drag.is_some()
            }
            PointerEvent::Move(x, y) => {
                let Some(drag) = self.drag.as_mut() else {
                    return false;
                };
                if self.root.drag_to(drag, (x, y)) {
                    drag.last = (x, y)
                } else {
                    self.drag = None
                }
                true
            }
            PointerEvent::Release | PointerEvent::Cancel | PointerEvent::Leave => {
                if self.drag.take().is_none() {
                    return false;
                }
                if let Some((x, y)) = self.pointer_position {
                    self.root.dispatch(PointerEvent::Move(x, y));
                }
                true
            }
        }
    }
    /// Positive logical deltas move the viewport right and down.
    pub fn scroll_by(&mut self, dx: f32, dy: f32) -> bool {
        let Some(point) = self.pointer_position else {
            return false;
        };
        if !dx.is_finite() || !dy.is_finite() {
            return false;
        }
        let mut delta = (dx, dy);
        self.root.scroll_at(point, &mut delta);
        if delta == (dx, dy) {
            return false;
        }
        self.root.dispatch(PointerEvent::Move(point.0, point.1));
        true
    }
}
