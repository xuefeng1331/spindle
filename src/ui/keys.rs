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
}

/// The action for a key press. While `typing` (a search field has the keys) only Esc, Enter, ↑ and ↓ map.
pub fn key_action(key: &Key, mods: Modifiers, typing: bool) -> Option<Action> {
    if mods.control() || mods.alt() || mods.logo() {
        return None;
    }
    let action = match key.as_ref() {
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
        Key::Character(c) => match c {
            "k" => Action::Up,
            "j" => Action::Down,
            "/" => Action::Search,
            "+" | "=" => Action::VolUp,
            "-" => Action::VolDown,
            "m" => Action::Mute,
            "l" => Action::Lyrics,
            "a" => Action::AddToPlaylist,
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
