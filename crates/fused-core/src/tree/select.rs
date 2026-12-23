//! A box that shows one of several options and opens a list to change it.
use super::control::{Watch, legible};
use super::{
    Canvas, Content, Cursor, DisabledStyle, Element, Length, NodeId, PointerEvent, Rect, Ui,
};
use crate::{ButtonState, Key, KeyEvent};
use fused_renderer::{TextFace, Typesetter};
use fused_style::Corner;

#[derive(Clone, Copy, Debug)]
pub struct SelectStyle {
    pub background: u32,
    /// Background under the pointer.
    pub hover: u32,
    /// Background of the highlighted row in the open list.
    pub accent: u32,
    pub border: u32,
    pub border_width: f32,
    pub radius: f32,
    /// Top, right, bottom, left.
    pub padding: [f32; 4],
}

impl Default for SelectStyle {
    fn default() -> Self {
        Self {
            background: 0xffffff,
            hover: 0xffffff,
            accent: 0x3b82f6,
            border: 0xb8bcc4,
            border_width: 1.,
            radius: 4.,
            padding: [8.; 4],
        }
    }
}

/// Width of the arrow with the gap before it.
const ARROW: f32 = 18.;
/// Distance between the box and the list.
const GAP: f32 = 4.;
/// Space around the rows of the list.
const EDGE: f32 = 4.;

pub(super) struct Select {
    pub options: Watch<Vec<String>>,
    pub index: Watch<usize>,
    style: SelectStyle,
    size: f32,
    color: u32,
    change: Box<dyn FnMut(usize)>,
    pub hover: ButtonState,
    /// Options with the widest one's width and the line height.
    measured: Option<(Vec<String>, (f32, f32))>,
}

impl Select {
    pub fn measure(&mut self, fonts: &mut Typesetter) {
        if !self.stale() {
            return;
        }
        let options = self.options.get();
        let face = TextFace::new(self.size);
        let line = fonts.shape("X", &face).height().ceil();
        let width = options
            .iter()
            .map(|option| fonts.shape(option, &face).width().ceil())
            .fold(0., f32::max);
        self.measured = Some((options, (width, line)));
    }

    /// The options changed since they were measured.
    pub fn stale(&self) -> bool {
        match &self.measured {
            Some((options, _)) => self.options.with(|now| now != options),
            None => true,
        }
    }

    fn text_size(&self) -> (f32, f32) {
        self.measured
            .as_ref()
            .map_or((0., self.size), |(_, size)| *size)
    }

    /// Size for automatic dimensions, known after `measure`.
    pub fn natural(&self) -> (f32, f32) {
        let [top, right, bottom, left] = self.style.padding;
        let (width, line) = self.text_size();
        (width + ARROW + left + right, line + top + bottom)
    }

    pub fn text(&self) -> String {
        let index = self.index.get();
        self.options
            .with(|options| options.get(index).cloned().unwrap_or_default())
    }

    fn pick(&mut self, index: usize) {
        if index != self.index.get() && index < self.options.with(Vec::len) {
            fused_reactive::batch(|| (self.change)(index));
        }
    }

    fn corner(&self, radius: f32, cut: bool) -> Corner {
        if cut {
            Corner::Cut(radius)
        } else {
            Corner::Round(radius)
        }
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        bounds: Rect,
        disabled: Option<&DisabledStyle>,
        cut: bool,
    ) {
        let s = &self.style;
        let background = match disabled {
            Some(look) => look.background.unwrap_or(s.background),
            None if self.hover.hovered(bounds) => s.hover,
            None => s.background,
        };
        let color = disabled.and_then(|look| look.color).unwrap_or(self.color);
        let corner = self.corner(s.radius, cut);
        canvas.fill(bounds, corner, &background.into());
        if s.border_width > 0. {
            canvas.stroke(bounds, corner, s.border_width, &s.border.into());
        }
        let [_, right, _, left] = s.padding;
        let area = Rect {
            x: bounds.x + left,
            width: bounds.width - left - right - ARROW,
            ..bounds
        };
        self.draw_option(canvas, &self.text(), area, color);
        let (x, y) = (
            bounds.x + bounds.width - right - 10.,
            bounds.y + bounds.height / 2.,
        );
        canvas.polyline(
            &[(x, y - 2.5), (x + 5., y + 2.5), (x + 10., y - 2.5)],
            1.5,
            color,
        );
    }

    fn draw_option(&self, canvas: &mut Canvas, value: &str, area: Rect, color: u32) {
        let text = canvas.shape_face(value, &TextFace::new(self.size));
        canvas.clipped(area, 0., |canvas| {
            let y = area.y + (area.height - text.height()) / 2.;
            canvas.draw_text(&text, area.x, y, color)
        });
    }
}

impl Element {
    /// A box with a list of `options`. `index` returns the position of the
    /// chosen one, and picking another calls `change` with its position.
    pub fn select(
        options: impl Fn() -> Vec<String> + 'static,
        index: impl Fn() -> usize + 'static,
        size: f32,
        color: u32,
        style: SelectStyle,
        change: impl FnMut(usize) + 'static,
    ) -> Self {
        let select = Select {
            options: Watch::new(options),
            index: Watch::new(index),
            style,
            size,
            color,
            change: Box::new(change),
            hover: ButtonState::default(),
            measured: None,
        };
        Self::new(Content::Select(Box::new(select)), 0., 0.).dimensions(Length::Auto, Length::Auto)
    }

    pub(super) fn as_select(&self) -> Option<&Select> {
        match &self.content {
            Content::Select(select) => Some(select),
            _ => None,
        }
    }
}

/// The open list. It is drawn over everything else and takes all input.
pub(super) struct Popup {
    node: NodeId,
    /// First visible row.
    first: usize,
    highlighted: usize,
    /// A press on a row waits for its release.
    pressed: bool,
}

/// Where the open list is.
struct Place {
    area: Rect,
    row: f32,
    /// Number of visible rows.
    rows: usize,
    len: usize,
}

impl Place {
    fn row_area(&self, position: usize) -> Rect {
        Rect {
            x: self.area.x + EDGE,
            y: self.area.y + EDGE + position as f32 * self.row,
            width: self.area.width - EDGE * 2.,
            height: self.row,
        }
    }
    fn row_at(&self, point: (f32, f32)) -> Option<usize> {
        (0..self.rows).find(|&i| self.row_area(i).contains(point))
    }
}

impl Ui {
    /// Position of the open list, if there is one.
    pub fn open_list(&self) -> Option<Rect> {
        Some(self.popup_place()?.area)
    }

    fn popup_place(&self) -> Option<Place> {
        let node = self.root.find(self.popup.as_ref()?.node)?;
        let select = node.as_select()?;
        let len = select.options.with(Vec::len);
        let bounds = node.bounds();
        let (screen_width, screen_height) = self.viewport;
        let row = select.text_size().1 + 10.;
        let wanted = row * len as f32 + EDGE * 2.;
        let below = screen_height - bounds.y - bounds.height - GAP;
        let above = bounds.y - GAP;
        let under = wanted <= below || below >= above;
        let space = if under { below } else { above };
        let fits = ((space - EDGE * 2.) / row).floor().max(1.) as usize;
        let rows = fits.min(len);
        let height = row * rows as f32 + EDGE * 2.;
        let width = bounds.width.max(select.natural().0).min(screen_width);
        Some(Place {
            area: Rect {
                x: bounds.x.min(screen_width - width).max(0.),
                y: if under {
                    bounds.y + bounds.height + GAP
                } else {
                    bounds.y - GAP - height
                },
                width,
                height,
            },
            row,
            rows,
            len,
        })
    }

    pub(super) fn open_popup(&mut self, node: NodeId) -> bool {
        let Some(select) = self.root.find(node).and_then(Element::as_select) else {
            return false;
        };
        if select.options.with(Vec::is_empty) {
            return false;
        }
        self.popup = Some(Popup {
            node,
            first: 0,
            highlighted: select.index.get(),
            pressed: false,
        });
        self.highlight(self.popup.as_ref().map_or(0, |popup| popup.highlighted));
        // Nothing below the list reacts to the pointer.
        self.root.dispatch(PointerEvent::Leave);
        true
    }

    /// Close the list and let the elements below see the pointer again.
    pub(super) fn close_popup(&mut self) -> bool {
        if self.popup.take().is_none() {
            return false;
        }
        if let Some((x, y)) = self.pointer_position {
            self.root.dispatch(PointerEvent::Move(x, y));
        }
        true
    }

    /// The box may disappear, become disabled, or lose its options.
    pub(super) fn check_popup(&mut self) {
        let Some(popup) = &self.popup else { return };
        let usable = self.root.find(popup.node).is_some_and(|node| {
            !node.is_disabled()
                && node
                    .as_select()
                    .is_some_and(|select| !select.options.with(Vec::is_empty))
        });
        if usable {
            self.highlight(popup.highlighted);
        } else {
            self.close_popup();
        }
    }

    /// Highlight a row and scroll it into view.
    fn highlight(&mut self, row: usize) {
        let Some(place) = self.popup_place() else {
            return;
        };
        if let Some(popup) = &mut self.popup {
            popup.highlighted = row.min(place.len.saturating_sub(1));
            popup.first = popup
                .first
                .max((popup.highlighted + 1).saturating_sub(place.rows))
                .min(popup.highlighted)
                .min(place.len - place.rows);
        }
    }

    fn pick_highlighted(&mut self) {
        let Some(popup) = &self.popup else { return };
        let (node, row) = (popup.node, popup.highlighted);
        self.close_popup();
        self.pick(node, row);
    }

    fn pick(&mut self, node: NodeId, row: usize) {
        if let Some(Content::Select(select)) =
            self.root.find_mut(node).map(|node| &mut node.content)
        {
            select.pick(row);
        }
    }

    pub(super) fn popup_pointer(&mut self, event: PointerEvent) -> bool {
        let row = self
            .popup_place()
            .zip(self.pointer_position)
            .and_then(|(place, point)| place.row_at(point));
        let Some(popup) = &mut self.popup else {
            return false;
        };
        match event {
            PointerEvent::Move(..) => {
                let Some(row) = row.map(|row| popup.first + row) else {
                    return false;
                };
                std::mem::replace(&mut popup.highlighted, row) != row
            }
            PointerEvent::Press if row.is_some() => {
                popup.pressed = true;
                false
            }
            PointerEvent::Release => {
                if std::mem::take(&mut popup.pressed) && row.is_some() {
                    self.pick_highlighted();
                    return true;
                }
                false
            }
            PointerEvent::Leave => false,
            PointerEvent::Press | PointerEvent::Cancel => self.close_popup(),
        }
    }

    pub(super) fn popup_scroll(&mut self, dy: f32) -> bool {
        let Some(place) = self.popup_place() else {
            return false;
        };
        let last = place.len - place.rows;
        let row = self.pointer_position.and_then(|point| place.row_at(point));
        let Some(popup) = &mut self.popup else {
            return false;
        };
        let before = popup.first;
        if dy > 0. {
            popup.first = (before + 1).min(last)
        } else if dy < 0. {
            popup.first = before.saturating_sub(1)
        }
        if let Some(row) = row {
            popup.highlighted = popup.first + row;
        }
        popup.first != before
    }

    pub(super) fn popup_key(&mut self, event: &KeyEvent) -> bool {
        let Some(popup) = &self.popup else {
            return false;
        };
        let row = popup.highlighted;
        match event.key {
            Key::Up => self.highlight(row.saturating_sub(1)),
            Key::Down => self.highlight(row + 1),
            Key::Home => self.highlight(0),
            Key::End => self.highlight(usize::MAX),
            Key::Enter | Key::Space if !event.repeat => self.pick_highlighted(),
            Key::Escape => {
                self.close_popup();
            }
            Key::Tab => {
                self.close_popup();
                return self.step_focus(event.modifiers.shift);
            }
            _ => return false,
        }
        true
    }

    /// Keys of a focused select with a closed list.
    pub(super) fn select_key(&mut self, node: NodeId, event: &KeyEvent) -> bool {
        let Some(select) = self.root.find(node).and_then(Element::as_select) else {
            return false;
        };
        let last = select.options.with(Vec::len).saturating_sub(1);
        let row = select.index.get();
        let row = match event.key {
            Key::Enter | Key::Space if !event.repeat => return self.open_popup(node),
            Key::Up | Key::Down if event.modifiers.alt => return self.open_popup(node),
            Key::Up => row.saturating_sub(1),
            Key::Down => (row + 1).min(last),
            Key::Home => 0,
            Key::End => last,
            _ => return false,
        };
        self.pick(node, row);
        true
    }

    pub(super) fn popup_cursor(&self) -> Option<Cursor> {
        let place = self.popup_place()?;
        let over = self
            .pointer_position
            .is_some_and(|point| place.row_at(point).is_some());
        Some(if over {
            Cursor::Pointer
        } else {
            Cursor::Default
        })
    }

    pub(super) fn draw_popup(&self, canvas: &mut Canvas) {
        let (Some(popup), Some(place)) = (&self.popup, self.popup_place()) else {
            return;
        };
        let Some(node) = self.root.find(popup.node) else {
            return;
        };
        let Some(select) = node.as_select() else {
            return;
        };
        let s = &select.style;
        let corner = |radius| select.corner(radius, node.cut);
        canvas.fill(place.area, corner(s.radius), &s.background.into());
        let border = s.border_width.max(1.);
        canvas.stroke(place.area, corner(s.radius), border, &s.border.into());
        for position in 0..place.rows {
            let row = popup.first + position;
            let area = place.row_area(position);
            let color = if row == popup.highlighted {
                let radius = (s.radius - EDGE / 2.).max(0.);
                canvas.fill(area, corner(radius), &s.accent.into());
                legible(s.accent)
            } else {
                select.color
            };
            let inset = (s.padding[3] - EDGE).max(0.);
            let text = Rect {
                x: area.x + inset,
                width: area.width - inset * 2.,
                ..area
            };
            let option = select
                .options
                .with(|options| options.get(row).cloned().unwrap_or_default());
            select.draw_option(canvas, &option, text, color);
        }
        if place.rows < place.len {
            let track = place.area.height - EDGE * 2.;
            let height = track * place.rows as f32 / place.len as f32;
            let bar = Rect {
                x: place.area.x + place.area.width - 4.,
                y: place.area.y + EDGE + track * popup.first as f32 / place.len as f32,
                width: 3.,
                height,
            };
            canvas.rounded_rect(bar, 1.5, 0x898d96);
        }
    }
}
