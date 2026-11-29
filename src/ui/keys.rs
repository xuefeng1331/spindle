//! The keyboard map from the spec: every action works without a mouse.
use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    Select,
    PlayPause,
    SeekBack5,
    SeekFwd5,
    Back,
    Search,
    ToggleExpand,
    VolUp,
    VolDown,
    Mute,
    Lyrics,
    AddToPlaylist,
    /// Inside a playlist: move the selected song up or down, remove it, rename or delete the playlist.
    MoveUp,
    MoveDown,
    Remove,
    Rename,
    DeletePlaylist,
    /// Repeat: Off → All → One.
    Repeat,
}

/// The action for a key press. While `typing` (a search field has the keys) only Esc, Enter, ↑ and ↓ map.
pub fn key_action(key: &Key, mods: Modifiers, typing: bool) -> Option<Action> {
    if mods.control() || mods.alt() || mods.logo() {
        return None;
    }
    let action = match key.as_ref() {
        Key::Named(Named::ArrowUp) if mods.shift() && !typing => Action::MoveUp,
        Key::Named(Named::ArrowDown) if mods.shift() && !typing => Action::MoveDown,
        Key::Named(Named::ArrowUp) => Action::Up,
        Key::Named(Named::ArrowDown) => Action::Down,
        Key::Named(Named::Enter) => Action::Select,
        Key::Named(Named::Escape) => Action::Back,
        _ if typing => return None,
        Key::Named(Named::Space) => Action::PlayPause,
        Key::Named(Named::ArrowLeft) => Action::SeekBack5,
        Key::Named(Named::ArrowRight) => Action::SeekFwd5,
        Key::Named(Named::Backspace) => Action::Back,
        Key::Named(Named::Tab) => Action::ToggleExpand,
        Key::Named(Named::Delete) if mods.shift() => Action::DeletePlaylist,
        Key::Named(Named::Delete) => Action::Remove,
        Key::Named(Named::F2) => Action::Rename,
        Key::Character(c) => match c {
            "k" => Action::Up,
            "j" => Action::Down,
            "/" => Action::Search,
            "+" | "=" => Action::VolUp,
            "-" => Action::VolDown,
            "m" => Action::Mute,
            "l" => Action::Lyrics,
            "a" => Action::AddToPlaylist,
            "r" => Action::Repeat,
            _ => return None,
        },
        _ => return None,
    };
    Some(action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::key::Named;
    use iced::keyboard::{Key, Modifiers};

    fn ch(c: &str) -> Key {
        Key::Character(c.into())
    }

    #[test]
    fn r_cycles_repeat_unless_typing() {
        assert_eq!(key_action(&ch("r"), Modifiers::empty(), false), Some(Action::Repeat));
        assert_eq!(key_action(&ch("r"), Modifiers::empty(), true), None, "an r in the search");
    }

    #[test]
    fn every_spec_binding_maps() {
        let none = Modifiers::empty();
        let cases = [
            (Key::Named(Named::ArrowUp), Action::Up),
            (ch("k"), Action::Up),
            (Key::Named(Named::ArrowDown), Action::Down),
            (ch("j"), Action::Down),
            (Key::Named(Named::Enter), Action::Select),
            (Key::Named(Named::Space), Action::PlayPause),
            (Key::Named(Named::ArrowLeft), Action::SeekBack5),
            (Key::Named(Named::ArrowRight), Action::SeekFwd5),
            (Key::Named(Named::Escape), Action::Back),
            (Key::Named(Named::Backspace), Action::Back),
            (ch("/"), Action::Search),
            (Key::Named(Named::Tab), Action::ToggleExpand),
            (ch("+"), Action::VolUp),
            (ch("="), Action::VolUp),
            (ch("-"), Action::VolDown),
            (ch("m"), Action::Mute),
            (ch("l"), Action::Lyrics),
            (ch("a"), Action::AddToPlaylist),
        ];
        for (key, want) in cases {
            assert_eq!(key_action(&key, none, false), Some(want), "{key:?}");
        }
        assert_eq!(key_action(&ch("+"), Modifiers::SHIFT, false), Some(Action::VolUp), "+ is shift-= on most layouts");
        assert_eq!(key_action(&ch("q"), none, false), None);
        assert_eq!(key_action(&ch("m"), Modifiers::CTRL, false), None, "shortcuts with Ctrl or Alt are someone else's");
    }

    #[test]
    fn playlist_editing_keys() {
        let (none, shift) = (Modifiers::empty(), Modifiers::SHIFT);
        assert_eq!(key_action(&Key::Named(Named::ArrowUp), shift, false), Some(Action::MoveUp));
        assert_eq!(key_action(&Key::Named(Named::ArrowDown), shift, false), Some(Action::MoveDown));
        assert_eq!(key_action(&Key::Named(Named::Delete), none, false), Some(Action::Remove));
        assert_eq!(key_action(&Key::Named(Named::Delete), shift, false), Some(Action::DeletePlaylist));
        assert_eq!(key_action(&Key::Named(Named::F2), none, false), Some(Action::Rename));
        assert_eq!(key_action(&Key::Named(Named::Delete), none, true), None, "Delete deletes text while typing");
    }

    #[test]
    fn typing_keeps_only_navigation() {
        let none = Modifiers::empty();
        assert_eq!(key_action(&ch("j"), none, true), None);
        assert_eq!(key_action(&Key::Named(Named::Space), none, true), None);
        assert_eq!(key_action(&Key::Named(Named::Backspace), none, true), None, "Backspace deletes while typing");
        assert_eq!(key_action(&Key::Named(Named::Escape), none, true), Some(Action::Back));
        assert_eq!(key_action(&Key::Named(Named::Enter), none, true), Some(Action::Select));
        assert_eq!(key_action(&Key::Named(Named::ArrowUp), none, true), Some(Action::Up));
        assert_eq!(key_action(&Key::Named(Named::ArrowDown), none, true), Some(Action::Down));
    }
}
