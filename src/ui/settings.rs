//! The pocket Settings list: its rows and how Select changes each.
use super::{App, Message, PocketScreen, geometry as g, label, record};
use crate::audio::engine::Command;
use crate::config::{Repeat, save};
use crate::palette::{Colourway, SCREEN_TEXT, SCREEN_TOP};
use iced::widget::{Space, column, container, mouse_area, opaque, row, text, text_input};
use iced::{Border, Color, Element, Length, Padding, Task, font, mouse};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The typed music folder's field.
pub const ROOT_INPUT: &str = "music-root";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Colour,
    MusicFolder,
    Repeat,
    Shuffle,
    VinylAudio,
    Crackle,
    ClickSounds,
    Leveling,
    Visualizer,
    OnlineLyrics,
    Rescan,
}

pub const ROWS: [Row; 11] = [
    Row::Colour,
    Row::MusicFolder,
    Row::Repeat,
    Row::Shuffle,
    Row::VinylAudio,
    Row::Crackle,
    Row::ClickSounds,
    Row::Leveling,
    Row::Visualizer,
    Row::OnlineLyrics,
    Row::Rescan,
];

impl Row {
    pub fn label(self) -> &'static str {
        match self {
            Row::Colour => "Colour",
            Row::MusicFolder => "Music folders",
            Row::Repeat => "Repeat",
            Row::Shuffle => "Shuffle",
            Row::VinylAudio => "Vinyl audio",
            Row::Crackle => "Crackle",
            Row::ClickSounds => "Click sounds",
            Row::Leveling => "Leveling",
            Row::Visualizer => "Visualizer",
            Row::OnlineLyrics => "Online lyrics",
            Row::Rescan => "Rescan",
        }
    }
}

pub fn next_repeat(r: Repeat) -> Repeat {
    match r {
        Repeat::Off => Repeat::All,
        Repeat::All => Repeat::One,
        Repeat::One => Repeat::Off,
    }
}

pub fn repeat_name(r: Repeat) -> &'static str {
    match r {
        Repeat::Off => "Off",
        Repeat::All => "All",
        Repeat::One => "One",
    }
}

pub fn next_colourway(c: Colourway) -> Colourway {
    let i = Colourway::ALL.iter().position(|&x| x == c).unwrap_or(0);
    Colourway::ALL[(i + 1) % Colourway::ALL.len()]
}

pub fn on_off(b: bool) -> &'static str {
    if b { "On" } else { "Off" }
}

/// A path cut from the left to about `max` characters, so its last folders show.
pub fn tail(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max { path.to_string() } else { format!("…{}", path.chars().skip(n + 1 - max).collect::<String>()) }
}

/// What an empty library says, in two lines: where it looked, and what to do.
pub fn no_songs(roots: &[PathBuf]) -> (String, String) {
    match roots {
        [] => ("No music folders.".into(), "Add one in Settings.".into()),
        [one] => (format!("No songs in {}.", super::home_relative(one)), "Add a folder in Settings.".into()),
        _ => ("No songs in your music folders.".into(), "Add a folder in Settings.".into()),
    }
}

impl App {
    pub(super) fn save_settings(&self) {
        if let Err(e) = save(&self.paths.config.join("config.toml"), &self.settings) {
            eprintln!("spindle: can't save the settings: {e}");
        }
    }

    pub(super) fn setting_value(&self, row: Row) -> String {
        let s = &self.settings;
        match row {
            Row::Colour => s.colourway.name().into(),
            Row::MusicFolder => match &s.music_folders[..] {
                [] => "None".into(),
                [one] => tail(&super::home_relative(one), 14),
                many => format!("{} folders", many.len()),
            },
            Row::Repeat => repeat_name(self.resume.repeat).into(),
            Row::Shuffle => on_off(self.resume.shuffle).into(),
            Row::VinylAudio => on_off(s.vinyl_audio).into(),
            Row::Crackle => on_off(s.crackle).into(),
            Row::ClickSounds => on_off(s.clicks).into(),
            Row::Leveling => on_off(s.leveling).into(),
            Row::Visualizer => on_off(s.visualizer).into(),
            Row::OnlineLyrics => on_off(s.online_lyrics).into(),
            Row::Rescan if self.scanning => "Scanning…".into(),
            Row::Rescan => format!("{} songs", self.library.tracks.len()),
        }
    }

    /// Select on a Settings row: cycle or toggle it, and save at once.
    pub(super) fn apply_setting(&mut self, row: Row) -> Task<Message> {
        let s = &mut self.settings;
        match row {
            Row::Colour => {
                s.colourway = next_colourway(s.colourway);
                self.blank = record::handle(label::render_printed("", None, &s.colourway.palette(), record::label_px()));
                self.save_settings();
                return self.now.map_or_else(Task::none, |i| self.label_for(i));
            }
            Row::MusicFolder => {
                self.go(PocketScreen::MusicFolders);
                return Task::none();
            }
            Row::Repeat => {
                self.set_order(self.resume.shuffle, next_repeat(self.resume.repeat));
                return Task::none();
            }
            Row::Shuffle => {
                self.set_order(!self.resume.shuffle, self.resume.repeat);
                return Task::none();
            }
            Row::Rescan => return self.start_rescan(),
            Row::VinylAudio => s.vinyl_audio = !s.vinyl_audio,
            Row::Crackle => s.crackle = !s.crackle,
            Row::ClickSounds => s.clicks = !s.clicks,
            // leveling applies from the next song loaded
            Row::Leveling => s.leveling = !s.leveling,
            Row::Visualizer => s.visualizer = !s.visualizer,
            Row::OnlineLyrics => {
                s.online_lyrics = !s.online_lyrics;
                // turned on: look the song up now rather than at the next one
                if s.online_lyrics && let Some(i) = self.now {
                    self.lyrics = None;
                    self.save_settings();
                    return self.lyrics_for(i);
                }
            }
        }
        self.send(Command::Fx { vinyl: self.settings.vinyl_audio, crackle: self.settings.crackle, clicks: self.settings.clicks });
        self.save_settings();
        Task::none()
    }

    pub(super) fn start_rescan(&mut self) -> Task<Message> {
        if self.scanning {
            return Task::none();
        }
        self.scanning = true;
        self.rescan()
    }

    /// Adds a music folder, once, and rescans.
    pub(super) fn add_folder(&mut self, folder: PathBuf) -> Task<Message> {
        if self.settings.music_folders.contains(&folder) {
            return Task::none();
        }
        self.settings.music_folders.push(folder);
        self.folders_changed()
    }

    /// Answers the question over the music folders, which closes it: remove the folder, or keep it.
    pub(super) fn answer_folder(&mut self, remove: bool) -> Task<Message> {
        match self.removing.take() {
            Some(r) if remove => self.remove_folder(r.folder),
            _ => Task::none(),
        }
    }

    /// Moves the question's choice to "Remove" or to "Keep".
    pub(super) fn choose_folder(&mut self, remove: bool) {
        if let Some(r) = &mut self.removing {
            r.remove = remove;
        }
    }

    /// Takes a music folder out of the library; its files stay where they are.
    pub(super) fn remove_folder(&mut self, i: usize) -> Task<Message> {
        if i >= self.settings.music_folders.len() {
            return Task::none();
        }
        self.settings.music_folders.remove(i);
        self.move_cursor(0);
        self.folders_changed()
    }

    fn folders_changed(&mut self) -> Task<Message> {
        self.save_settings();
        self.scanning = false; // a scan of the old folders may still be running; its result is replaced by this one
        self.start_rescan()
    }

    /// Opens the field for typing a music folder's path.
    pub(super) fn type_folder(&mut self) -> Task<Message> {
        self.root_input = Some("~/".into());
        self.root_error = None;
        iced::widget::operation::focus(ROOT_INPUT)
    }

    /// Enter in the typed music folder: take it if it is a folder, else say why not.
    pub(super) fn submit_root(&mut self) -> Task<Message> {
        let Some(typed) = self.root_input.clone() else { return Task::none() };
        let t = typed.trim();
        let path = match t.strip_prefix("~/") {
            Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
            None if t == "~" => dirs::home_dir().unwrap_or_default(),
            None => PathBuf::from(t),
        };
        if !path.is_dir() {
            self.root_error = Some(format!("{t} isn't a folder."));
            return Task::none();
        }
        self.root_input = None;
        self.root_error = None;
        self.add_folder(path)
    }

    /// The music folder typed by hand: the field, and a hint or what went wrong.
    pub(super) fn root_view(&self) -> Element<'_, Message> {
        let panel = g::screen();
        let typed = self.root_input.as_deref().unwrap_or_default();
        let note = self.root_error.clone().unwrap_or_else(|| "Enter adds it. Esc cancels.".into());
        let semibold = iced::Font { family: font::Family::Name(super::FAMILY), weight: font::Weight::Semibold, ..iced::Font::DEFAULT };
        let content = column![
            text("Add a music folder").size(12).font(semibold),
            container(super::ime::field(
                text_input("~/Music", typed)
                    .id(ROOT_INPUT)
                    .on_input(Message::RootTyped)
                    .on_submit(Message::RootSubmitted)
                    .size(12)
                    .padding(0)
                    .style(super::library_view::input_style(self.settings.colourway.palette().accent))
            ))
            .padding([5.0, 8.0])
            .style(super::library_view::field_box),
            text(note).size(10.5).color(Color { a: 0.65, ..SCREEN_TEXT }),
        ]
        .spacing(8)
        .padding(10)
        .width(Length::Fixed(panel.width - 16.0));
        container(content).padding(Padding { top: panel.y + 8.0 + 30.0, left: panel.x + 8.0, ..Padding::ZERO }).into()
    }
}

/// Selecting a music folder asks whether to remove it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removing {
    /// Its place in the music folders.
    pub folder: usize,
    /// "Remove" is chosen rather than "Keep".
    pub remove: bool,
}

/// The question over the music folders: remove `folder`, or keep it. `remove`: "Remove" is chosen.
pub fn remove_view<'a>(folder: &std::path::Path, remove: bool, accent: Color) -> Element<'a, Message> {
    let panel = g::screen();
    let (w, h) = (panel.width - 16.0, panel.height - 16.0);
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
        mouse_area(face).on_press(Message::FolderAnswer(answer)).interaction(mouse::Interaction::Pointer)
    };
    let card = container(column![
        text("Remove this folder?").size(12).font(semibold).color(SCREEN_TEXT),
        text(tail(&super::home_relative(folder), 26)).size(10.5).color(ink(0.75)),
        text("Its files stay where they are.").size(10.5).color(ink(0.6)),
        Space::new().height(Length::Fixed(4.0)),
        row![button("Remove", remove, true), button("Keep", !remove, false)].spacing(6),
    ]
    .spacing(3))
    .padding(10)
    .width(Length::Fixed(w - 16.0))
    .style(move |_| container::Style {
        background: Some(SCREEN_TOP.into()),
        border: Border { radius: 6.0.into(), width: 1.0, color: ink(0.2) },
        ..Default::default()
    });
    // the dimmed list around the card: a click there keeps the folder
    let scrim = container(opaque(card))
        .center_x(Length::Fixed(w))
        .center_y(Length::Fixed(h))
        .style(move |_| container::Style { background: Some(ink(0.35).into()), border: Border { radius: 5.0.into(), ..Border::default() }, ..Default::default() });
    let scrim = mouse_area(scrim).on_press(Message::FolderAnswer(false));
    container(scrim).padding(Padding { top: panel.y + 8.0, left: panel.x + 8.0, ..Padding::ZERO }).into()
}

/// Opens the desktop's folder chooser (xdg-desktop-portal).
pub(super) fn pick_folder() -> Task<Message> {
    Task::perform(
        async {
            let asked = Instant::now();
            let picked = rfd::AsyncFileDialog::new().set_title("Add a music folder").pick_folder().await.map(|h| h.path().to_path_buf());
            // shortcut: rfd says None both for "cancelled" and "no chooser could open"; a None within half a second means
            // nobody saw a chooser. Upgrade if rfd ever reports portal errors.
            (picked, asked.elapsed() < Duration::from_millis(500))
        },
        |(p, quick)| Message::FolderPicked(p, quick),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Repeat;
    use crate::palette::Colourway;

    #[test]
    fn an_empty_library_says_where_it_looked() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(no_songs(&[home.join("Music")]), ("No songs in ~/Music.".into(), "Add a folder in Settings.".into()));
        assert_eq!(no_songs(&[home.join("a"), home.join("b")]).0, "No songs in your music folders.");
        assert_eq!(no_songs(&[]), ("No music folders.".into(), "Add one in Settings.".into()));
    }

    #[test]
    fn repeat_cycles_off_all_one() {
        assert_eq!(next_repeat(Repeat::Off), Repeat::All);
        assert_eq!(next_repeat(Repeat::All), Repeat::One);
        assert_eq!(next_repeat(Repeat::One), Repeat::Off);
    }

    #[test]
    fn colour_cycles_through_all_eight() {
        let mut c = Colourway::QuartzWhite;
        let mut seen = vec![c];
        for _ in 0..7 {
            c = next_colourway(c);
            seen.push(c);
        }
        assert_eq!(seen, Colourway::ALL);
        assert_eq!(next_colourway(c), Colourway::QuartzWhite);
    }

    #[test]
    fn long_paths_keep_their_end() {
        assert_eq!(tail("~/Music", 14), "~/Music");
        assert_eq!(tail("/mnt/data/media/Music", 10), "…dia/Music");
        assert_eq!(tail("/mnt/data/media/Music", 10).chars().count(), 10);
    }

    #[test]
    fn rows_in_spec_order() {
        let labels: Vec<_> = ROWS.iter().map(|r| r.label()).collect();
        assert_eq!(
            labels,
            ["Colour", "Music folders", "Repeat", "Shuffle", "Vinyl audio", "Crackle", "Click sounds", "Leveling", "Visualizer", "Online lyrics", "Rescan"]
        );
    }
}
