//! Playlists on screen: making, naming, filling, reordering and deleting them.
use super::pocket::PocketScreen;
use super::{App, Message, geometry as g, library_view};
use crate::config::QueueSource;
use crate::palette::SCREEN_TEXT;
use crate::playlist::{self, Playlist};
use iced::widget::{column, container, text, text_input};
use iced::{Color, Element, Length, Padding, Task, font};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const NAME_INPUT: &str = "playlist-name";

/// A playlist name being typed: for a new playlist (then maybe adding a song to it), or renaming one.
#[derive(Debug, Clone, Default)]
pub struct Naming {
    pub text: String,
    pub renaming: Option<usize>,
    pub then_add: Option<usize>,
    pub error: Option<String>,
}

impl App {
    pub(super) fn playlist_dir(&self) -> PathBuf {
        self.paths.data.join("playlists")
    }

    /// Reads the playlists again and finds their songs in the library. The playlist open in the library and on the
    /// pocket screen stay open by name (indices shift as names sort).
    pub(super) fn reload_playlists(&mut self) {
        let name_of = |i: usize| self.playlists.get(i).map(|p| p.name.clone());
        let lib = self.lib_playlist.and_then(name_of);
        let pocket = match self.screen {
            PocketScreen::Playlist(i) => Some(name_of(i)),
            _ => None,
        };
        self.playlists = playlist::list(&self.playlist_dir());
        let by_path: HashMap<&Path, usize> = self.library.tracks.iter().enumerate().map(|(i, t)| (t.path.as_path(), i)).collect();
        self.playlist_songs = self.playlists.iter().map(|p| p.paths.iter().map(|q| by_path.get(q.as_path()).copied()).collect()).collect();
        let find = |list: &[Playlist], n: Option<String>| n.and_then(|n| list.iter().position(|p| p.name == n));
        if self.lib_playlist.is_some() {
            self.lib_playlist = find(&self.playlists, lib);
            self.lib_move(0);
        }
        if let Some(n) = pocket {
            match find(&self.playlists, n) {
                Some(i) => self.screen = PocketScreen::Playlist(i),
                None => self.screen = PocketScreen::Playlists,
            }
            self.move_cursor(0);
        }
    }

    /// Writes playlist `i` as it is in memory, then reads them all back (a failed write shows the old list).
    fn save_playlist(&mut self, i: usize) {
        let lib = &self.library;
        let by_path: HashMap<&Path, usize> = lib.tracks.iter().enumerate().map(|(i, t)| (t.path.as_path(), i)).collect();
        let info = |p: &Path| {
            let t = &lib.tracks[*by_path.get(p)?];
            Some((t.duration_secs, t.artist.clone().unwrap_or_default(), t.title.clone()))
        };
        // shortcut: a failed write is only logged and the list reverts on reload; add an on-screen notice if it ever happens
        if let Err(e) = playlist::save(&self.playlist_dir(), &self.playlists[i], info) {
            eprintln!("spindle: can't save the playlist {}: {e}", self.playlists[i].name);
        }
        self.reload_playlists();
    }

    /// The playlist being edited and its selected row: the one the library shows, or the pocket screen's.
    pub(super) fn current_playlist(&self) -> Option<(usize, usize)> {
        if self.lib_has_keys() {
            return self.lib_playlist_shown().map(|p| (p, self.lib_cursor.sel));
        }
        match self.screen {
            PocketScreen::Playlist(p) => Some((p, self.cursor().sel)),
            _ => None,
        }
    }

    /// The song `a` or a right-click adds: the selected row's, or the playing one on the now-playing screen.
    pub(super) fn song_to_add(&self) -> Option<usize> {
        if self.lib_has_keys() {
            return self.lib_entry(self.lib_cursor.sel).flatten();
        }
        let sel = self.cursor().sel;
        match self.screen {
            PocketScreen::NowPlaying => self.now,
            PocketScreen::Folder(f) => self.library.folders.get(f)?.tracks.get(sel).copied(),
            PocketScreen::Playlist(p) => self.playlist_songs.get(p)?.get(sel).copied().flatten(),
            _ => None,
        }
    }

    /// Opens the "Add to playlist" list on the pocket screen.
    pub(super) fn open_picker(&mut self, song: usize) {
        if !matches!(self.screen, PocketScreen::AddTo(_)) {
            self.picker_from = self.screen;
        }
        self.push(PocketScreen::AddTo(song));
        self.move_cursor(0);
    }

    pub(super) fn close_picker(&mut self) {
        self.push(self.picker_from);
        self.move_cursor(0);
    }

    pub(super) fn add_to(&mut self, p: usize, song: usize) {
        let path = self.library.tracks[song].path.clone();
        self.playlists[p].paths.push(path);
        self.save_playlist(p);
        self.close_picker();
    }

    pub(super) fn start_naming(&mut self, renaming: Option<usize>, then_add: Option<usize>) -> Task<Message> {
        let text = renaming.and_then(|i| self.playlists.get(i)).map(|p| p.name.clone()).unwrap_or_default();
        self.naming = Some(Naming { text, renaming, then_add, error: None });
        iced::widget::operation::focus(NAME_INPUT)
    }

    pub(super) fn submit_name(&mut self) {
        let Some(n) = self.naming.clone() else { return };
        // the name it will be listed under, so the new playlist can be found again
        let name = playlist::clean_name(&n.text);
        let dir = self.playlist_dir();
        let done = if name.is_empty() {
            Err("Type a name first.".to_string())
        } else {
            match n.renaming {
                Some(i) => playlist::rename(&dir, &self.playlists[i].name, &name),
                None => playlist::create(&dir, &name),
            }
            .map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { e.to_string() } else { format!("Can't save it: {e}") })
        };
        if let Err(e) = done {
            self.naming = Some(Naming { error: Some(e), ..n });
            return;
        }
        self.naming = None;
        if let Some(i) = n.renaming {
            let old = std::mem::replace(&mut self.playlists[i].name, name.clone());
            if self.resume.source == Some(QueueSource::Playlist(old)) {
                self.resume.source = Some(QueueSource::Playlist(name.clone()));
            }
        }
        self.reload_playlists();
        let Some(p) = self.playlists.iter().position(|p| p.name == name) else { return };
        match n.then_add {
            Some(song) => self.add_to(p, song),
            // a new playlist opens, ready for songs
            None if n.renaming.is_none() && self.expanded => self.show_playlist(p),
            None => {}
        }
    }

    pub(super) fn move_entry(&mut self, delta: i32) {
        let Some((p, sel)) = self.current_playlist() else { return };
        let to = self.playlists[p].move_entry(sel, delta);
        if to != sel {
            self.save_playlist(p);
            if self.lib_has_keys() { self.lib_move(delta) } else { self.move_cursor(delta) }
        }
    }

    pub(super) fn remove_entry(&mut self) {
        let Some((p, sel)) = self.current_playlist() else { return };
        if sel < self.playlists[p].paths.len() {
            self.playlists[p].paths.remove(sel);
            self.save_playlist(p);
        }
    }

    pub(super) fn delete_playlist(&mut self, p: usize) {
        if let Err(e) = playlist::delete(&self.playlist_dir(), &self.playlists[p].name) {
            eprintln!("spindle: can't delete the playlist {}: {e}", self.playlists[p].name);
        }
        self.reload_playlists();
    }

    /// Plays a playlist's row; a row whose file is gone plays the next one that can.
    pub(super) fn play_entry(&mut self, p: usize, i: usize) -> Task<Message> {
        let Some(song) = self.playlist_songs.get(p).and_then(|s| s.iter().skip(i).flatten().next().copied()) else { return Task::none() };
        let source = QueueSource::Playlist(self.playlists[p].name.clone());
        self.play(song, Some(&source))
    }

    /// The library songs of the playlist called `name`, in order (entries that point nowhere are left out).
    pub(super) fn playlist_items(&self, name: &str) -> Option<Vec<usize>> {
        let p = self.playlists.iter().position(|p| p.name == name)?;
        Some(self.playlist_songs[p].iter().flatten().copied().collect())
    }

    /// A playlist row's name: the song's fitted title, or the file's name when it isn't in the library.
    pub(super) fn entry_title(&self, p: &Playlist, i: usize, song: Option<usize>, wide: bool) -> String {
        match song {
            Some(n) => {
                let t = &self.library.tracks[n];
                self.fitted.get(&t.path).map_or_else(|| t.title.clone(), |f| if wide { f.1.clone() } else { f.0.clone() })
            }
            None => p.paths[i].file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        }
    }

    /// The name field, on the pocket screen (in the library it sits in the sidebar).
    pub(super) fn naming_view(&self) -> Element<'_, Message> {
        let n = self.naming.as_ref().expect("naming_view without a name being typed");
        let heading = if n.renaming.is_some() { "Rename playlist" } else { "New playlist" };
        let note = n.error.clone().unwrap_or_else(|| "Enter saves. Esc cancels.".into());
        let semibold = iced::Font { family: font::Family::Name(super::FAMILY), weight: font::Weight::Semibold, ..iced::Font::DEFAULT };
        let panel = g::screen();
        let content = column![text(heading).size(12).font(semibold), self.name_field(), text(note).size(10.5).color(Color { a: 0.65, ..SCREEN_TEXT })]
            .spacing(8)
            .padding(10)
            .width(Length::Fixed(panel.width - 16.0));
        container(content).padding(Padding { top: panel.y + 8.0 + 30.0, left: panel.x + 8.0, ..Padding::ZERO }).into()
    }

    pub(super) fn name_field(&self) -> Element<'_, Message> {
        let typed = self.naming.as_ref().map_or("", |n| n.text.as_str());
        let input = text_input("Playlist name", typed)
            .id(NAME_INPUT)
            .on_input(Message::NameTyped)
            .on_submit(Message::NameSubmitted)
            .size(12)
            .padding(0)
            .style(library_view::input_style(self.settings.colourway.palette().accent));
        container(super::ime::field(input)).padding([4.0, 6.0]).style(library_view::field_box).into()
    }
}
