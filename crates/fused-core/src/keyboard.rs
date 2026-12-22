use winit::keyboard::{Key as WinitKey, KeyCode, ModifiersState, NamedKey, PhysicalKey};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    Space,
    Tab,
    Escape,
    Insert,
    Function(u8),
    Unidentified,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    /// Logical character, preserving the active layout and case.
    Character(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
    /// Ctrl, or ⌘ on macOS. False while AltGr is held.
    pub command: bool,
    /// Moves by words: Ctrl, or ⌥ on macOS.
    pub word: bool,
}

#[derive(Clone, Debug)]
pub struct KeyEvent {
    pub key: Key,
    /// Text this press types, after applying the layout and dead keys.
    pub text: Option<String>,
    pub modifiers: Modifiers,
    /// ASCII character at the physical key position, independent of layout.
    pub physical_ascii: Option<char>,
    pub repeat: bool,
}

impl KeyEvent {
    /// A key without text, modifiers, or platform-specific information.
    pub fn new(key: Key) -> Self {
        Self {
            key,
            text: None,
            modifiers: Modifiers::default(),
            physical_ascii: None,
            repeat: false,
        }
    }

    /// Visible text produced by a key, including input made with AltGr.
    pub fn printable_text(&self) -> Option<&str> {
        self.text
            .as_deref()
            .filter(|text| !text.is_empty() && text.chars().all(|c| !c.is_control()))
    }

    /// Logical ASCII character for shortcuts, with a physical fallback on non-Latin layouts.
    pub fn shortcut_char(&self) -> Option<char> {
        if let Key::Character(text) = &self.key {
            let mut chars = text.chars();
            if let (Some(c), None) = (chars.next(), chars.next()) {
                if c.is_ascii() {
                    return Some(c.to_ascii_lowercase());
                }
                return self.physical_ascii.or(Some(c.to_ascii_lowercase()));
            }
        }
        if self.key == Key::Space {
            return Some(' ');
        }
        None
    }
}

#[derive(Clone, Debug)]
pub enum ImeEvent {
    /// Uncommitted text and its caret range in bytes. Empty text cancels it.
    Compose(String, Option<(usize, usize)>),
    Commit(String),
}

pub(crate) fn modifiers(state: ModifiersState) -> Modifiers {
    let (command, word) = if cfg!(target_os = "macos") {
        (state.super_key(), state.alt_key())
    } else {
        let control = state.control_key() && !state.alt_key();
        (control, control)
    };
    Modifiers {
        shift: state.shift_key(),
        control: state.control_key(),
        alt: state.alt_key(),
        super_key: state.super_key(),
        command,
        word,
    }
}

pub(crate) fn translate(event: &winit::event::KeyEvent, modifiers: Modifiers) -> KeyEvent {
    let key = match &event.logical_key {
        WinitKey::Character(text) => Key::Character(text.to_string()),
        WinitKey::Named(name) => match name {
            NamedKey::Enter => Key::Enter,
            NamedKey::Space => Key::Space,
            NamedKey::Tab => Key::Tab,
            NamedKey::Escape => Key::Escape,
            NamedKey::Insert => Key::Insert,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::F1 => Key::Function(1),
            NamedKey::F2 => Key::Function(2),
            NamedKey::F3 => Key::Function(3),
            NamedKey::F4 => Key::Function(4),
            NamedKey::F5 => Key::Function(5),
            NamedKey::F6 => Key::Function(6),
            NamedKey::F7 => Key::Function(7),
            NamedKey::F8 => Key::Function(8),
            NamedKey::F9 => Key::Function(9),
            NamedKey::F10 => Key::Function(10),
            NamedKey::F11 => Key::Function(11),
            NamedKey::F12 => Key::Function(12),
            NamedKey::F13 => Key::Function(13),
            NamedKey::F14 => Key::Function(14),
            NamedKey::F15 => Key::Function(15),
            NamedKey::F16 => Key::Function(16),
            NamedKey::F17 => Key::Function(17),
            NamedKey::F18 => Key::Function(18),
            NamedKey::F19 => Key::Function(19),
            NamedKey::F20 => Key::Function(20),
            NamedKey::F21 => Key::Function(21),
            NamedKey::F22 => Key::Function(22),
            NamedKey::F23 => Key::Function(23),
            NamedKey::F24 => Key::Function(24),
            NamedKey::F25 => Key::Function(25),
            NamedKey::F26 => Key::Function(26),
            NamedKey::F27 => Key::Function(27),
            NamedKey::F28 => Key::Function(28),
            NamedKey::F29 => Key::Function(29),
            NamedKey::F30 => Key::Function(30),
            NamedKey::F31 => Key::Function(31),
            NamedKey::F32 => Key::Function(32),
            NamedKey::F33 => Key::Function(33),
            NamedKey::F34 => Key::Function(34),
            NamedKey::F35 => Key::Function(35),
            _ => Key::Unidentified,
        },
        _ => Key::Unidentified,
    };
    KeyEvent {
        key,
        text: event
            .state
            .is_pressed()
            .then(|| event.text.as_ref().map(ToString::to_string))
            .flatten(),
        modifiers,
        physical_ascii: physical_ascii(event.physical_key),
        repeat: event.repeat,
    }
}

fn physical_ascii(key: PhysicalKey) -> Option<char> {
    match key {
        PhysicalKey::Code(KeyCode::KeyA) => Some('a'),
        PhysicalKey::Code(KeyCode::KeyB) => Some('b'),
        PhysicalKey::Code(KeyCode::KeyC) => Some('c'),
        PhysicalKey::Code(KeyCode::KeyD) => Some('d'),
        PhysicalKey::Code(KeyCode::KeyE) => Some('e'),
        PhysicalKey::Code(KeyCode::KeyF) => Some('f'),
        PhysicalKey::Code(KeyCode::KeyG) => Some('g'),
        PhysicalKey::Code(KeyCode::KeyH) => Some('h'),
        PhysicalKey::Code(KeyCode::KeyI) => Some('i'),
        PhysicalKey::Code(KeyCode::KeyJ) => Some('j'),
        PhysicalKey::Code(KeyCode::KeyK) => Some('k'),
        PhysicalKey::Code(KeyCode::KeyL) => Some('l'),
        PhysicalKey::Code(KeyCode::KeyM) => Some('m'),
        PhysicalKey::Code(KeyCode::KeyN) => Some('n'),
        PhysicalKey::Code(KeyCode::KeyO) => Some('o'),
        PhysicalKey::Code(KeyCode::KeyP) => Some('p'),
        PhysicalKey::Code(KeyCode::KeyQ) => Some('q'),
        PhysicalKey::Code(KeyCode::KeyR) => Some('r'),
        PhysicalKey::Code(KeyCode::KeyS) => Some('s'),
        PhysicalKey::Code(KeyCode::KeyT) => Some('t'),
        PhysicalKey::Code(KeyCode::KeyU) => Some('u'),
        PhysicalKey::Code(KeyCode::KeyV) => Some('v'),
        PhysicalKey::Code(KeyCode::KeyW) => Some('w'),
        PhysicalKey::Code(KeyCode::KeyX) => Some('x'),
        PhysicalKey::Code(KeyCode::KeyY) => Some('y'),
        PhysicalKey::Code(KeyCode::KeyZ) => Some('z'),
        PhysicalKey::Code(KeyCode::Space) => Some(' '),
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_follow_the_layout_and_fall_back_to_the_key_position() {
        let mut event = KeyEvent {
            key: Key::Character("с".into()),
            text: None,
            modifiers: Modifiers::default(),
            physical_ascii: physical_ascii(PhysicalKey::Code(KeyCode::KeyC)),
            repeat: false,
        };
        assert_eq!(event.shortcut_char(), Some('c'));
        event.key = Key::Character("J".into());
        assert_eq!(event.shortcut_char(), Some('j'));
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn altgr_types_text_instead_of_running_shortcuts() {
        let state = ModifiersState::CONTROL | ModifiersState::ALT;
        assert!(!modifiers(state).command);
        assert!(modifiers(ModifiersState::CONTROL).command);
    }
}
