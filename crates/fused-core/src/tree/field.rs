//! Single-line editable text bound to a string signal.
use super::history::{History, Kind, Snapshot};
use super::{Canvas, Content, DisabledStyle, Element, Length, Rc, Rect, RefCell, Subscription};
use fused_reactive::Signal;
use fused_renderer::{Edit, Editor, Motion, Text, TextFace, Typesetter};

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
    scroll: f32,
    history: History,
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

impl Field {
    fn new(value: Signal<String>, size: f32, color: u32, style: InputStyle) -> Self {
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
            scroll: 0.,
            history: History::default(),
            submit: None,
            request,
            _watch: watch,
        }
    }

    pub fn connect(&self, request: &Rc<dyn Fn()>) {
        self.request.replace(Some(request.clone()));
    }
    pub fn text(&self) -> String {
        match &self.synced {
            Some(_) => self.editor.text(),
            None => self.value.with(|value| single_line(value)),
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
        (WIDTH, self.line + top + bottom)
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
        self.editor.set_text(fonts, &single_line(&value));
        self.synced = Some(value);
        // Old steps describe text that the application has replaced.
        self.history = History::default();
        true
    }

    pub fn edit(&mut self, fonts: &mut Typesetter, edit: Edit, width: f32) {
        self.sync(fonts);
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
            Edit::Compose(..) | Edit::ClearCompose => Kind::Compose,
            _ => {
                self.history.close();
                Kind::Single
            }
        };
        match edit {
            Edit::Insert(text) => self.editor.edit(fonts, Edit::Insert(&single_line(text))),
            _ => self.editor.edit(fonts, edit),
        }
        self.follow(width);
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
    pub fn undo(&mut self, fonts: &mut Typesetter, redo: bool, width: f32) -> bool {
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
        self.follow(width);
        self.write(text);
        true
    }

    /// Keep the caret inside the visible part of a long line.
    pub fn follow(&mut self, width: f32) {
        let [_, right, _, left] = self.style.padding;
        let visible = (width - left - right).max(0.);
        let caret = self.editor.caret().unwrap_or(self.scroll);
        let limit = (self.editor.width() + 1. - visible).max(0.);
        self.scroll = self
            .scroll
            .max(caret + 1. - visible)
            .min(caret)
            .clamp(0., limit);
    }

    /// Convert a window coordinate into a position inside the text.
    pub fn offset(&self, bounds: Rect, x: f32) -> f32 {
        x - bounds.x - self.style.padding[3] + self.scroll
    }

    /// Top of the text line, centered between the vertical paddings.
    fn line_top(&self, bounds: Rect) -> f32 {
        let [top, _, bottom, _] = self.style.padding;
        bounds.y + top + (bounds.height - top - bottom - self.line) / 2.
    }

    pub fn caret_rect(&self, bounds: Rect) -> Option<Rect> {
        Some(Rect {
            x: bounds.x + self.style.padding[3] - self.scroll + self.editor.caret()?,
            y: self.line_top(bounds),
            width: 1.,
            height: self.line,
        })
    }

    /// `outline` is set while focused.
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        bounds: Rect,
        outline: Option<u32>,
        caret: bool,
        disabled: Option<&DisabledStyle>,
    ) {
        let s = &self.style;
        let text = disabled.and_then(|d| d.color).unwrap_or(self.color);
        let background = if let Some(color) = disabled.and_then(|d| d.background) {
            color
        } else if outline.is_some() {
            s.focus
        } else {
            s.background
        };
        canvas.rounded_rect(bounds, s.radius, background);
        match outline {
            Some(color) => canvas.outline(bounds, s.radius, 2., color),
            None if s.border_width > 0. => {
                canvas.outline(bounds, s.radius, s.border_width, s.border)
            }
            None => {}
        }
        let [_, right, _, left] = s.padding;
        let x = bounds.x + left - self.scroll;
        let y = self.line_top(bounds);
        // Leave room for a caret at the very edge of the text.
        let inner = Rect {
            x: bounds.x + left - 1.,
            y: bounds.y,
            width: bounds.width - left - right + 2.,
            height: bounds.height,
        };
        canvas.clipped(inner, 0., |canvas| {
            if outline.is_some() {
                for (start, end) in self.editor.selection() {
                    let area = Rect {
                        x: x + start,
                        y,
                        width: end - start,
                        height: self.line,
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
                && let Some(area) = self.caret_rect(bounds)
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
        let field = Field::new(value, size, color, style);
        Self::new(Content::Input(Box::new(field)), 0., 0.).dimensions(Length::Auto, Length::Auto)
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
                    field.follow(self.bounds.width)
                }
            }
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
pub(super) fn motion(key: &crate::Key, m: crate::Modifiers) -> Option<Motion> {
    use crate::Key;
    // ⌘ with an arrow jumps to the edge of the line on macOS.
    let edge = m.command && !m.word;
    Some(match key {
        Key::Left if edge => Motion::Start,
        Key::Right if edge => Motion::End,
        Key::Left if m.word => Motion::WordLeft,
        Key::Right if m.word => Motion::WordRight,
        Key::Left => Motion::Left,
        Key::Right => Motion::Right,
        Key::Home | Key::Up => Motion::Start,
        Key::End | Key::Down => Motion::End,
        _ => return None,
    })
}
