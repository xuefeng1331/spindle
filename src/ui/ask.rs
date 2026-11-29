//! A question in a card over a list: do it, or keep things as they are ("Keep" is chosen first).
//! While it is up the wheel, ↑/↓/←/→, Enter, ≡ and Esc answer it; play and volume still work.
use super::keys::Action;
use super::{App, Message, geometry as g, settings};
use crate::palette::{SCREEN_TEXT, SCREEN_TOP};
use iced::widget::{Space, column, container, mouse_area, opaque, row, text};
use iced::{Border, Color, Element, Length, Task, font, mouse};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    /// Take this music folder out of the library (its files stay).
    RemoveFolder(usize),
    /// Delete this playlist (its songs stay).
    DeletePlaylist(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asking {
    pub what: Question,
    /// The doing button ("Remove", "Delete") is chosen rather than "Keep".
    pub yes: bool,
}

impl App {
    pub(super) fn ask(&mut self, what: Question) {
        self.asking = Some(Asking { what, yes: false });
    }

    /// Answers the question, which closes it.
    pub(super) fn answer(&mut self, yes: bool) -> Task<Message> {
        match self.asking.take() {
            Some(Asking { what: Question::RemoveFolder(i), .. }) if yes => self.remove_folder(i),
            Some(Asking { what: Question::DeletePlaylist(p), .. }) if yes => {
                self.delete_playlist(p);
                Task::none()
            }
            _ => Task::none(),
        }
    }

    /// Moves the choice: `yes` to the doing button on the left, otherwise to "Keep".
    pub(super) fn choose(&mut self, yes: bool) {
        if let Some(q) = &mut self.asking {
            q.yes = yes;
        }
    }

    /// A key while the question is up: Some(what it did), or None when the key works as usual.
    pub(super) fn ask_key(&mut self, a: Action) -> Option<Task<Message>> {
        let q = self.asking?;
        Some(match a {
            Action::Up | Action::SeekBack5 | Action::Down | Action::SeekFwd5 => {
                self.choose(matches!(a, Action::Up | Action::SeekBack5));
                Task::none()
            }
            Action::Select => self.answer(q.yes),
            Action::Back => self.answer(false),
            Action::PlayPause | Action::VolUp | Action::VolDown | Action::Mute => return None,
            _ => Task::none(),
        })
    }

    /// The card, filling the list it dims, when the question is about `what`.
    pub(super) fn ask_card<'a>(&self, what: Question, accent: Color) -> Option<Element<'a, Message>> {
        let q = self.asking.filter(|q| q.what == what)?;
        let (title, name, note, verb) = match what {
            Question::RemoveFolder(i) => {
                let f = self.settings.music_folders.get(i)?;
                ("Remove this folder?", settings::tail(&super::home_relative(f), 26), "Its files stay where they are.", "Remove")
            }
            Question::DeletePlaylist(p) => {
                let name = &self.playlists.get(p)?.name;
                let name = if name.chars().count() > 24 { format!("{}…", name.chars().take(23).collect::<String>()) } else { name.clone() };
                ("Delete this playlist?", name, "Its songs stay in your library.", "Delete")
            }
        };
        Some(card(title, name, note, verb, q.yes, accent))
    }
}

fn card<'a>(title: &'static str, name: String, note: &'static str, verb: &'static str, yes: bool, accent: Color) -> Element<'a, Message> {
    let semibold = iced::Font { family: font::Family::Name(super::FAMILY), weight: font::Weight::Semibold, ..iced::Font::DEFAULT };
    let ink = |a: f32| Color { a, ..SCREEN_TEXT };
    let button = |label: &'static str, on: bool, answer: bool| {
        let face = container(text(label).size(12).font(semibold).color(if on { Color::WHITE } else { SCREEN_TEXT }))
            .center_x(Length::Fill)
            .center_y(Length::Fixed(24.0))
            .style(move |_| container::Style {
                background: on.then(|| accent.into()),
                border: Border { radius: 4.0.into(), width: if on { 0.0 } else { 1.0 }, color: ink(0.3) },
                ..Default::default()
            });
        mouse_area(face).on_press(Message::Answer(answer)).interaction(mouse::Interaction::Pointer)
    };
    let card = container(
        column![
            text(title).size(12).font(semibold).color(SCREEN_TEXT),
            text(name).size(10.5).color(ink(0.75)),
            text(note).size(10.5).color(ink(0.6)),
            Space::new().height(Length::Fixed(4.0)),
            row![button(verb, yes, true), button("Keep", !yes, false)].spacing(6),
        ]
        .spacing(3),
    )
    .padding(10)
    .width(Length::Fixed(g::screen().width - 32.0))
    .style(move |_| container::Style {
        background: Some(SCREEN_TOP.into()),
        border: Border { radius: 6.0.into(), width: 1.0, color: ink(0.2) },
        ..Default::default()
    });
    // the dimmed list around the card: a click there keeps things as they are
    let scrim = container(opaque(card)).center(Length::Fill).style(move |_| container::Style {
        background: Some(ink(0.35).into()),
        border: Border { radius: 5.0.into(), ..Border::default() },
        ..Default::default()
    });
    mouse_area(scrim).on_press(Message::Answer(false)).into()
}
