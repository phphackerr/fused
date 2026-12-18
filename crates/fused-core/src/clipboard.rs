/// Plain-text clipboard access used by editable text.
pub trait Clipboard {
    fn read(&mut self) -> Option<String>;
    fn write(&mut self, text: String);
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
    fn write(&mut self, text: String) {
        if let Some(clipboard) = self.open()
            && let Err(e) = clipboard.set_text(text)
        {
            eprintln!("Fused: cannot copy text: {e}")
        }
    }
}
