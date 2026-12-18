use crate::text::{Typesetter, style};
use parley::{Layout, PlainEditor, PlainEditorDriver};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}

/// Horizontal positions are logical pixels from the start of the text.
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
    SelectWord(f32),
    Place(f32),
    Extend(f32),
    /// Show uncommitted IME text with an optional caret range inside it.
    Compose(&'a str, Option<(usize, usize)>),
    ClearCompose,
}

/// A shaped line of editable text with a caret and a selection.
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
        let y = d.editor.try_layout().map_or(0., Layout::height) / 2.;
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
                // Parley 0.6 ignores `move_to_text_start` in single-line text.
                (Motion::Start, false) => d.move_to_byte(0),
                (Motion::Start, true) => d.extend_selection_to_byte(0),
                (Motion::End, false) => d.move_to_byte(end),
                (Motion::End, true) => d.extend_selection_to_byte(end),
            },
            Edit::SelectAll => d.select_all(),
            Edit::SelectWord(x) => d.select_word_at_point(x, y),
            Edit::Place(x) => d.move_to_point(x, y),
            Edit::Extend(x) => d.extend_selection_to_point(x, y),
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

    /// Caret position, unless the IME asked to hide it.
    pub fn caret(&self) -> Option<f32> {
        self.0.cursor_geometry(0.).map(|r| r.x0 as f32)
    }

    /// Start and end of each selected stretch. Bidirectional text can have several.
    pub fn selection(&self) -> Vec<(f32, f32)> {
        self.0
            .selection_geometry()
            .into_iter()
            .map(|(r, _)| (r.x0 as f32, r.x1 as f32))
            .collect()
    }

    pub fn width(&self) -> f32 {
        self.layout().map_or(0., Layout::full_width)
    }
    pub(crate) fn layout(&self) -> Option<&Layout<[u8; 4]>> {
        self.0.try_layout()
    }
}
