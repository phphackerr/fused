//! Undo history of one text input.

/// Text with the selection as anchor and caret offsets in bytes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Snapshot {
    pub text: String,
    pub selection: (usize, usize),
}

/// Neighbouring edits of a kind that undo together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Word,
    Space,
    Erase,
    /// Uncommitted IME text, finished by the insertion that follows.
    Compose,
    /// Stands alone: paste, cut, deleting a selection.
    Single,
}

const LIMIT: usize = 200;

#[derive(Default)]
pub(super) struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    open: Option<Kind>,
}

impl History {
    /// Remember the state before an edit that changed the text.
    pub fn record(&mut self, before: Snapshot, kind: Kind) {
        use Kind::*;
        self.redo.clear();
        let replaces = before.selection.0 != before.selection.1;
        let joins = match (self.open, kind) {
            (Some(Compose), _) => true,
            (Some(Word), Word | Space) | (Some(Space), Space) | (Some(Erase), Erase) => !replaces,
            _ => false,
        };
        self.open = Some(kind);
        if !joins {
            if self.undo.len() == LIMIT {
                self.undo.remove(0);
            }
            self.undo.push(before);
        }
    }

    /// Moving the caret starts a new step.
    pub fn close(&mut self) {
        self.open = None;
    }

    pub fn undo(&mut self, now: Snapshot) -> Option<Snapshot> {
        self.open = None;
        let step = self.undo.pop()?;
        self.redo.push(now);
        Some(step)
    }

    pub fn redo(&mut self, now: Snapshot) -> Option<Snapshot> {
        self.open = None;
        let step = self.redo.pop()?;
        self.undo.push(now);
        Some(step)
    }
}
