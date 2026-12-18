use winit::keyboard::{Key as WinitKey, KeyCode, ModifiersState, NamedKey, PhysicalKey};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    Space,
    Tab,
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
    /// The lowercase character on the key. For command shortcuts this is the
    /// Latin letter even when another keyboard layout is active.
    Character(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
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
    pub repeat: bool,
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
        command,
        word,
    }
}

pub(crate) fn translate(event: &winit::event::KeyEvent, modifiers: Modifiers) -> Option<KeyEvent> {
    let key = match &event.logical_key {
        WinitKey::Character(c) => Key::Character(if modifiers.command {
            shortcut(c, event.physical_key)
        } else {
            c.to_lowercase()
        }),
        WinitKey::Named(name) => match name {
            NamedKey::Enter => Key::Enter,
            NamedKey::Space => Key::Space,
            NamedKey::Tab => Key::Tab,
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
            _ => return None,
        },
        // A dead key or an unidentified key can still produce text.
        _ => Key::Character(String::new()),
    };
    Some(KeyEvent {
        key,
        text: event.text.as_ref().map(ToString::to_string),
        modifiers,
        repeat: event.repeat,
    })
}

/// Ctrl+C must work on a Cyrillic or Greek layout, where the same key
/// produces a different letter.
fn shortcut(character: &str, physical: PhysicalKey) -> String {
    if character.is_ascii() {
        return character.to_lowercase();
    }
    match physical {
        PhysicalKey::Code(KeyCode::KeyA) => "a",
        PhysicalKey::Code(KeyCode::KeyC) => "c",
        PhysicalKey::Code(KeyCode::KeyV) => "v",
        PhysicalKey::Code(KeyCode::KeyX) => "x",
        PhysicalKey::Code(KeyCode::KeyY) => "y",
        PhysicalKey::Code(KeyCode::KeyZ) => "z",
        _ => character,
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_follow_the_layout_and_fall_back_to_the_key_position() {
        let key = PhysicalKey::Code(KeyCode::KeyC);
        assert_eq!(shortcut("с", key), "c", "Cyrillic es");
        assert_eq!(shortcut("J", key), "j", "Dvorak keeps its own letter");
    }

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn altgr_types_text_instead_of_running_shortcuts() {
        let state = ModifiersState::CONTROL | ModifiersState::ALT;
        assert!(!modifiers(state).command);
        assert!(modifiers(ModifiersState::CONTROL).command);
    }
}
