use crate::Rect;
use crate::text::{Typesetter, style};
use parley::{BoundingBox, Layout, PlainEditor, PlainEditorDriver};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    Start,
    End,
}

/// Points are logical pixels from the top left corner of the text.
#[derive(Clone, Copy, Debug)]
pub enum Edit<'a> {
    Insert(&'a str),
    Backspace {
        word: bool,
    },
    Delete {
        word: bool,
    },
    Move {
        motion: Motion,
        select: bool,
    },
    SelectAll,
    SelectWord(f32, f32),
    /// The text between two line breaks.
    SelectLine(f32, f32),
    Place(f32, f32),
    Extend(f32, f32),
    /// Show uncommitted IME text with an optional caret range inside it.
    Compose(&'a str, Option<(usize, usize)>),
    ClearCompose,
}

/// Shaped editable text with a caret and a selection.
pub struct Editor(PlainEditor<[u8; 4]>);

impl Editor {
    pub fn new(size: f32) -> Self {
        let mut editor = PlainEditor::new(size);
        for property in style(size) {
            editor.edit_styles().insert(property);
        }
        Self(editor)
    }

    fn driver<'a>(&'a mut self, fonts: &'a mut Typesetter) -> PlainEditorDriver<'a, [u8; 4]> {
        self.0.driver(&mut fonts.fonts, &mut fonts.layout)
    }

    /// Replace the content and move the caret to its end.
    pub fn set_text(&mut self, fonts: &mut Typesetter, text: &str) {
        self.driver(fonts).clear_compose();
        self.0.set_text(text);
        let mut driver = self.driver(fonts);
        driver.refresh_layout();
        driver.move_to_text_end();
    }

    /// Anchor and caret as byte offsets.
    pub fn selection_range(&self) -> (usize, usize) {
        let selection = self.0.raw_selection();
        (selection.anchor().index(), selection.focus().index())
    }

    /// Replace the content and select a range given as anchor and caret.
    pub fn restore(&mut self, fonts: &mut Typesetter, text: &str, (anchor, caret): (usize, usize)) {
        self.set_text(fonts, text);
        let mut driver = self.driver(fonts);
        driver.move_to_byte(anchor);
        if anchor != caret {
            driver.extend_selection_to_byte(caret);
        }
    }

    pub fn edit(&mut self, fonts: &mut Typesetter, edit: Edit) {
        let mut d = self.driver(fonts);
        d.refresh_layout();
        let end = d.editor.raw_text().len();
        match edit {
            Edit::Insert(text) => d.insert_or_replace_selection(text),
            Edit::Backspace { word: false } => d.backdelete(),
            Edit::Backspace { word: true } => d.backdelete_word(),
            Edit::Delete { word: false } => d.delete(),
            Edit::Delete { word: true } => d.delete_word(),
            Edit::Move { motion, select } => match (motion, select) {
                (Motion::Left, false) => d.move_left(),
                (Motion::Left, true) => d.select_left(),
                (Motion::Right, false) => d.move_right(),
                (Motion::Right, true) => d.select_right(),
                (Motion::WordLeft, false) => d.move_word_left(),
                (Motion::WordLeft, true) => d.select_word_left(),
                (Motion::WordRight, false) => d.move_word_right(),
                (Motion::WordRight, true) => d.select_word_right(),
                (Motion::Up, false) => d.move_up(),
                (Motion::Up, true) => d.select_up(),
                (Motion::Down, false) => d.move_down(),
                (Motion::Down, true) => d.select_down(),
                (Motion::LineStart, false) => d.move_to_line_start(),
                (Motion::LineStart, true) => d.select_to_line_start(),
                (Motion::LineEnd, false) => d.move_to_line_end(),
                (Motion::LineEnd, true) => d.select_to_line_end(),
                // Parley 0.6 ignores `move_to_text_start` in single-line text.
                (Motion::Start, false) => d.move_to_byte(0),
                (Motion::Start, true) => d.extend_selection_to_byte(0),
                (Motion::End, false) => d.move_to_byte(end),
                (Motion::End, true) => d.extend_selection_to_byte(end),
            },
            Edit::SelectAll => d.select_all(),
            Edit::SelectWord(x, y) => d.select_word_at_point(x, y),
            Edit::SelectLine(x, y) => d.select_hard_line_at_point(x, y),
            Edit::Place(x, y) => d.move_to_point(x, y),
            Edit::Extend(x, y) => d.extend_selection_to_point(x, y),
            Edit::Compose("", _) | Edit::ClearCompose => d.clear_compose(),
            Edit::Compose(text, cursor) => d.set_compose(text, cursor),
        }
    }

    /// Committed text, without any IME composition in progress.
    pub fn text(&self) -> String {
        self.0.text().to_string()
    }
    /// True when there is nothing to show, not even a composition.
    pub fn is_empty(&self) -> bool {
        self.0.raw_text().is_empty()
    }
    pub fn composing(&self) -> bool {
        self.0.is_composing()
    }
    pub fn selected(&self) -> Option<&str> {
        self.0.selected_text()
    }

    /// Caret position, unless the IME asked to hide it. The width is zero.
    pub fn caret(&self) -> Option<Rect> {
        self.0.cursor_geometry(0.).map(rect)
    }

    /// Selected areas. One line of bidirectional text can have several.
    pub fn selection(&self) -> Vec<Rect> {
        let areas = self.0.selection_geometry();
        areas.into_iter().map(|(area, _)| rect(area)).collect()
    }

    /// Wrap lines at a width, or keep one line with `None`.
    pub fn wrap(&mut self, fonts: &mut Typesetter, width: Option<f32>) {
        self.0.set_width(width.map(|width| width.max(1.)));
        self.driver(fonts).refresh_layout();
    }

    pub fn height(&self) -> f32 {
        self.layout().map_or(0., Layout::height)
    }

    pub fn width(&self) -> f32 {
        self.layout().map_or(0., Layout::full_width)
    }
    pub(crate) fn layout(&self) -> Option<&Layout<[u8; 4]>> {
        self.0.try_layout()
    }
}

fn rect(area: BoundingBox) -> Rect {
    Rect {
        x: area.x0 as f32,
        y: area.y0 as f32,
        width: (area.x1 - area.x0) as f32,
        height: (area.y1 - area.y0) as f32,
    }
}
