//! Editable text bound to a string signal.
use super::history::{History, Kind, Snapshot};
use super::{
    Canvas, Content, DisabledStyle, Element, Length, Overflow, Rc, Rect, RefCell, Subscription,
};
use fused_reactive::Signal;
use fused_renderer::{Edit, Editor, Motion, Text, TextFace, Typesetter};
use fused_style::Corner;

#[derive(Clone, Copy, Debug)]
pub struct InputStyle {
    pub background: u32,
    /// Background while the input has keyboard focus.
    pub focus: u32,
    pub border: u32,
    pub border_width: f32,
    pub radius: f32,
    /// Top, right, bottom, left.
    pub padding: [f32; 4],
}

impl Default for InputStyle {
    fn default() -> Self {
        Self {
            background: 0xffffff,
            focus: 0xffffff,
            border: 0xb8bcc4,
            border_width: 1.,
            radius: 4.,
            padding: [8.; 4],
        }
    }
}

const WIDTH: f32 = 200.;
/// Lines shown by a text area with an automatic height.
const LINES: f32 = 3.;
const SELECTION: u32 = 0x3b82f6;

pub(super) type Request = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

pub(super) struct Field {
    editor: Editor,
    value: Signal<String>,
    /// Signal value the editor last showed or produced.
    synced: Option<String>,
    placeholder: String,
    hint: Option<Text>,
    style: InputStyle,
    size: f32,
    color: u32,
    line: f32,
    /// Wrap text and keep line breaks.
    multiline: bool,
    /// Horizontal scroll of a single line. The element scrolls text areas.
    scroll: f32,
    history: History,
    composition_start: Option<Snapshot>,
    pub submit: Option<Box<dyn FnMut()>>,
    request: Request,
    _watch: Subscription,
}

/// Blend two packed colors. Zero returns `a`, one returns `b`.
fn mix(a: u32, b: u32, amount: f32) -> u32 {
    let (a, b) = (a.to_be_bytes(), b.to_be_bytes());
    u32::from_be_bytes(std::array::from_fn(|i| {
        (a[i] as f32 + (b[i] as f32 - a[i] as f32) * amount).round() as u8
    }))
}

/// Line breaks and tabs become spaces. Other control characters are dropped.
fn single_line(text: &str) -> String {
    text.replace("\r\n", " ")
        .chars()
        .map(|c| {
            if matches!(c, '\n' | '\r' | '\t') {
                ' '
            } else {
                c
            }
        })
        .filter(|c| !c.is_control())
        .collect()
}

/// One kind of line break and no control characters except tabs.
fn plain_lines(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}

impl Field {
    fn new(
        value: Signal<String>,
        size: f32,
        color: u32,
        style: InputStyle,
        multiline: bool,
    ) -> Self {
        let request = Request::default();
        let watch = Subscription::new({
            let (value, request) = (value.clone(), request.clone());
            move || {
                value.with(|_| ());
                let request = request.borrow().clone();
                if let Some(request) = request {
                    request()
                }
            }
        });
        Self {
            editor: Editor::new(size),
            value,
            synced: None,
            placeholder: String::new(),
            hint: None,
            style,
            size,
            color,
            line: 0.,
            multiline,
            scroll: 0.,
            history: History::default(),
            composition_start: None,
            submit: None,
            request,
            _watch: watch,
        }
    }

    pub fn connect(&self, request: &Rc<dyn Fn()>) {
        self.request.replace(Some(request.clone()));
    }
    pub fn multiline(&self) -> bool {
        self.multiline
    }
    /// Text that this kind of field can hold.
    fn clean(&self, text: &str) -> String {
        if self.multiline {
            plain_lines(text)
        } else {
            single_line(text)
        }
    }
    pub fn text(&self) -> String {
        if let Some(start) = &self.composition_start {
            return start.text.clone();
        }
        match &self.synced {
            Some(_) => self.editor.text(),
            None => self.value.with(|value| self.clean(value)),
        }
    }
    pub fn selected(&self) -> Option<String> {
        self.editor.selected().map(str::to_owned)
    }
    pub fn composing(&self) -> bool {
        self.editor.composing()
    }

    /// Size for automatic dimensions. The line height is known after `sync`.
    pub fn natural(&self) -> (f32, f32) {
        let [top, _, bottom, _] = self.style.padding;
        let lines = if self.multiline { LINES } else { 1. };
        (WIDTH, self.line * lines + top + bottom)
    }

    /// Show a value the application wrote since the last edit.
    pub fn sync(&mut self, fonts: &mut Typesetter) -> bool {
        if self.line == 0. {
            self.line = fonts.shape("X", &TextFace::new(self.size)).height().ceil();
        }
        if self.hint.is_none() && !self.placeholder.is_empty() {
            self.hint = Some(fonts.shape(&self.placeholder, &TextFace::new(self.size)));
        }
        let value = self
            .value
            .with(|v| (self.synced.as_ref() != Some(v)).then(|| v.clone()));
        let Some(value) = value else { return false };
        let text = self.clean(&value);
        self.editor.set_text(fonts, &text);
        self.composition_start = None;
        self.synced = Some(value);
        // Old steps describe text that the application has replaced.
        self.history = History::default();
        true
    }

    /// The caller brings the caret into view afterwards.
    pub fn edit(&mut self, fonts: &mut Typesetter, edit: Edit) {
        self.sync(fonts);
        match edit {
            Edit::Compose("", _) | Edit::ClearCompose => {
                if let Some(start) = self.composition_start.take() {
                    self.editor.restore(fonts, &start.text, start.selection);
                }
                return;
            }
            Edit::Compose(text, cursor) => {
                if self.composition_start.is_none() {
                    self.composition_start = Some(self.snapshot());
                    self.history.close();
                }
                let cursor = cursor.filter(|&(start, end)| {
                    text.is_char_boundary(start) && text.is_char_boundary(end)
                });
                self.editor.edit(fonts, Edit::Compose(text, cursor));
                return;
            }
            _ => {}
        }
        let before = self.snapshot();
        let kind = match edit {
            Edit::Insert(text) => {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) if c.is_whitespace() => Kind::Space,
                    (Some(_), None) => Kind::Word,
                    _ => Kind::Single,
                }
            }
            Edit::Backspace { .. } | Edit::Delete { .. } => {
                if before.selection.0 == before.selection.1 {
                    Kind::Erase
                } else {
                    Kind::Single
                }
            }
            _ => {
                self.history.close();
                Kind::Single
            }
        };
        match edit {
            Edit::Insert(text) => {
                let text = self.clean(text);
                self.editor.edit(fonts, Edit::Insert(&text))
            }
            _ => self.editor.edit(fonts, edit),
        }
        let text = self.editor.text();
        if text != before.text {
            self.history.record(before, kind);
            self.write(text);
        }
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.editor.text(),
            selection: self.editor.selection_range(),
        }
    }

    fn write(&mut self, text: String) {
        self.synced = Some(text.clone());
        self.value.set(text);
    }

    /// Step back, or forward again with `redo`. Returns false at the end.
    pub fn undo(&mut self, fonts: &mut Typesetter, redo: bool) -> bool {
        self.sync(fonts);
        let now = self.snapshot();
        let step = if redo {
            self.history.redo(now)
        } else {
            self.history.undo(now)
        };
        let Some(Snapshot { text, selection }) = step else {
            return false;
        };
        self.editor.restore(fonts, &text, selection);
        self.write(text);
        true
    }

    /// Break lines at the width of the element.
    pub fn wrap(&mut self, fonts: &mut Typesetter, width: f32) {
        let [_, right, _, left] = self.style.padding;
        let width = (width - left - right).max(0.);
        self.editor.wrap(fonts, Some(width));
        if let Some(hint) = &mut self.hint {
            hint.reflow(Some(width));
        }
    }

    /// Height of the text with its vertical padding.
    pub fn extent(&self) -> f32 {
        let [top, _, bottom, _] = self.style.padding;
        self.editor.height() + top + bottom
    }

    /// Top and bottom of the caret's line with the padding around it, from
    /// the start of the scrolled content.
    pub fn caret_span(&self) -> Option<(f32, f32)> {
        let [top, _, bottom, _] = self.style.padding;
        let caret = self.editor.caret()?;
        Some((caret.y, caret.y + caret.height + top + bottom))
    }

    /// Keep the caret inside the visible part of a long line.
    pub fn follow(&mut self, width: f32) {
        let [_, right, _, left] = self.style.padding;
        let visible = (width - left - right).max(0.);
        let caret = self.editor.caret().map_or(self.scroll, |caret| caret.x);
        let limit = (self.editor.width() + 1. - visible).max(0.);
        self.scroll = self
            .scroll
            .max(caret + 1. - visible)
            .min(caret)
            .clamp(0., limit);
    }

    /// Convert a window coordinate into a position inside the text.
    pub fn offset(&self, bounds: Rect, scroll: f32, (x, y): (f32, f32)) -> (f32, f32) {
        let (left, top) = self.origin(bounds, scroll);
        // A single line reacts to the pointer over its whole height.
        let y = if self.multiline {
            y - top
        } else {
            self.line / 2.
        };
        (x - left, y)
    }

    /// Window position of the text. A single line is centered between the
    /// vertical paddings.
    fn origin(&self, bounds: Rect, scroll: f32) -> (f32, f32) {
        let [top, _, bottom, left] = self.style.padding;
        let y = if self.multiline {
            top - scroll
        } else {
            top + (bounds.height - top - bottom - self.line) / 2.
        };
        (bounds.x + left - self.scroll, bounds.y + y)
    }

    pub fn caret_rect(&self, bounds: Rect, scroll: f32) -> Option<Rect> {
        let caret = self.editor.caret()?;
        let (x, y) = self.origin(bounds, scroll);
        Some(Rect {
            x: x + caret.x,
            y: y + caret.y,
            width: 1.,
            height: caret.height,
        })
    }

    /// While focused, `focus` has the color of the ring and whether the caret shows.
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        bounds: Rect,
        scroll: f32,
        focus: Option<(u32, bool)>,
        disabled: Option<&DisabledStyle>,
        cut: bool,
    ) {
        let s = &self.style;
        let (outline, caret) = (focus.map(|(color, _)| color), focus.is_some_and(|f| f.1));
        let text = disabled.and_then(|d| d.color).unwrap_or(self.color);
        let background = if let Some(color) = disabled.and_then(|d| d.background) {
            color
        } else if outline.is_some() {
            s.focus
        } else {
            s.background
        };
        let corner = if cut {
            Corner::Cut(s.radius)
        } else {
            Corner::Round(s.radius)
        };
        canvas.fill(bounds, corner, &background.into());
        match outline {
            Some(color) => canvas.stroke(bounds, corner, 2., &color.into()),
            None if s.border_width > 0. => {
                canvas.stroke(bounds, corner, s.border_width, &s.border.into())
            }
            None => {}
        }
        let [_, right, _, left] = s.padding;
        let (x, y) = self.origin(bounds, scroll);
        // Leave room for a caret at the very edge of the text.
        let inner = Rect {
            x: bounds.x + left - 1.,
            y: bounds.y,
            width: bounds.width - left - right + 2.,
            height: bounds.height,
        };
        canvas.clipped(inner, 0., |canvas| {
            if outline.is_some() {
                for area in self.editor.selection() {
                    let area = Rect {
                        x: x + area.x,
                        y: y + area.y,
                        ..area
                    };
                    canvas.rounded_rect(area, 0., mix(background, SELECTION, 0.35));
                }
            }
            if !self.editor.is_empty() {
                canvas.draw_editor(&self.editor, x, y, text);
            } else if let Some(hint) = &self.hint {
                canvas.draw_text(hint, x, y, mix(background, text, 0.55));
            }
            if caret
                && outline.is_some()
                && let Some(area) = self.caret_rect(bounds, scroll)
            {
                canvas.rounded_rect(area, 0., self.color);
            }
        });
    }
}

impl Element {
    /// Single-line text input. Edits write to `value`, and other writes to
    /// `value` replace the text.
    pub fn input(value: Signal<String>, size: f32, color: u32, style: InputStyle) -> Self {
        let field = Field::new(value, size, color, style, false);
        Self::new(Content::Input(Box::new(field)), 0., 0.).dimensions(Length::Auto, Length::Auto)
    }

    /// Text input with several lines. Long lines wrap, and text that does not
    /// fit scrolls. An automatic height shows three lines.
    pub fn textarea(value: Signal<String>, size: f32, color: u32, style: InputStyle) -> Self {
        let field = Field::new(value, size, color, style, true);
        Self::new(Content::Input(Box::new(field)), 0., 0.)
            .dimensions(Length::Auto, Length::Auto)
            .overflow(Overflow::Hidden, Overflow::Auto)
    }

    /// Break lines for the current size and find how far the text scrolls.
    pub(super) fn wrap_field(&mut self, fonts: &mut Typesetter) {
        if let Content::Input(field) = &mut self.content {
            if field.multiline {
                field.wrap(fonts, self.bounds.width);
                self.scroll.resize(self.bounds, (0., field.extent()));
            } else {
                field.follow(self.bounds.width);
            }
        }
    }

    /// Scroll the text to its caret after an edit.
    pub(super) fn show_caret(&mut self) {
        let Content::Input(field) = &mut self.content else {
            return;
        };
        if !field.multiline {
            field.follow(self.bounds.width);
            return;
        }
        self.scroll.resize(self.bounds, (0., field.extent()));
        if let Some((top, bottom)) = field.caret_span() {
            let offset = &mut self.scroll.offset.1;
            *offset = offset.max(bottom - self.bounds.height).min(top).max(0.);
        }
    }

    /// Hint shown while an input is empty.
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        if let Content::Input(field) = &mut self.content {
            field.placeholder = text.into();
            field.hint = None;
        }
        self
    }

    /// Run when Enter is pressed in an input.
    pub fn on_submit(mut self, action: impl FnMut() + 'static) -> Self {
        if let Content::Input(field) = &mut self.content {
            field.submit = Some(Box::new(action));
        }
        self
    }

    /// Color of the focus indicator on inputs and buttons.
    pub fn outline(mut self, color: u32) -> Self {
        self.outline = color;
        self
    }

    pub(super) fn sync_fields(&mut self, fonts: &mut Typesetter) {
        match &mut self.content {
            Content::Input(field) => {
                if field.sync(fonts) {
                    self.wrap_field(fonts)
                }
            }
            Content::Select(select) => select.measure(fonts),
            Content::Flex { children, .. } => {
                for child in children {
                    child.sync_fields(fonts)
                }
            }
            _ => {}
        }
    }
}

/// Map a navigation key to a caret movement.
pub(super) fn motion(key: &crate::Key, m: crate::Modifiers, multiline: bool) -> Option<Motion> {
    use crate::Key;
    // ⌘ with an arrow jumps to the edge of the line or text on macOS.
    let edge = m.command && !m.word;
    let motion = match key {
        Key::Left if edge => Motion::LineStart,
        Key::Right if edge => Motion::LineEnd,
        Key::Left if m.word => Motion::WordLeft,
        Key::Right if m.word => Motion::WordRight,
        Key::Left => Motion::Left,
        Key::Right => Motion::Right,
        Key::Up if edge => Motion::Start,
        Key::Down if edge => Motion::End,
        Key::Up => Motion::Up,
        Key::Down => Motion::Down,
        Key::Home if m.command => Motion::Start,
        Key::End if m.command => Motion::End,
        Key::Home => Motion::LineStart,
        Key::End => Motion::LineEnd,
        _ => return None,
    };
    Some(match motion {
        Motion::Up | Motion::LineStart if !multiline => Motion::Start,
        Motion::Down | Motion::LineEnd if !multiline => Motion::End,
        _ => motion,
    })
}
