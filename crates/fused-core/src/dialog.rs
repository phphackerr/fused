//! System dialogs. They run beside the event loop, so the window keeps drawing.
use crate::{Task, spawn, window::current_window};
use std::path::{Path, PathBuf};

/// The system dialog for choosing a folder.
#[derive(Clone, Debug, Default)]
pub struct FolderDialog(rfd::AsyncFileDialog);

impl FolderDialog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn title(self, title: impl Into<String>) -> Self {
        Self(self.0.set_title(title))
    }

    /// Folder to show first. A missing one leaves the choice to the system.
    pub fn directory(self, path: impl AsRef<Path>) -> Self {
        Self(self.0.set_directory(path))
    }

    /// Show the dialog and return at once. [`Task::then`] receives the folder,
    /// or `None` if the user cancelled. Call it on the UI thread: the window
    /// ignores input until the dialog closes.
    pub fn open(self) -> Task<Option<PathBuf>> {
        let dialog = match current_window() {
            Some(window) => self.0.set_parent(&*window),
            None => self.0,
        };
        // macOS needs the dialog to start on the UI thread. Only the wait moves.
        let choice = dialog.pick_folder();
        spawn(move || pollster::block_on(choice).map(|folder| folder.path().to_owned()))
    }
}
