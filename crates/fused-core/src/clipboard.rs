/// Plain-text clipboard access used by editable text.
pub trait Clipboard {
    fn read(&mut self) -> Option<String>;
    /// Returns true when the clipboard accepted the text.
    fn write(&mut self, text: String) -> bool;
}

/// Connects on first use and stays open, because some platforms drop the
/// copied text together with the connection.
#[derive(Default)]
pub(crate) struct SystemClipboard(Option<arboard::Clipboard>);

impl SystemClipboard {
    fn open(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.0.is_none() {
            self.0 = arboard::Clipboard::new()
                .inspect_err(|e| eprintln!("Fused: clipboard unavailable: {e}"))
                .ok();
        }
        self.0.as_mut()
    }
}

impl Clipboard for SystemClipboard {
    fn read(&mut self) -> Option<String> {
        self.open()?.get_text().ok()
    }
    fn write(&mut self, text: String) -> bool {
        self.open().is_some_and(|clipboard| {
            clipboard
                .set_text(text)
                .inspect_err(|e| eprintln!("Fused: cannot copy text: {e}"))
                .is_ok()
        })
    }
}
