//! The pocket player's screen when it isn't showing the record: the ≡ menu and the lists browsed with the wheel.
use super::keys::Action;
use super::ask::Question;
use super::{App, Message, geometry as g, nowplaying, settings};
use crate::config::QueueSource;
use crate::palette::SCREEN_TEXT;
use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{Space, column, container, mouse_area, row, text};
use iced::{Color, Element, Font, Length, Padding, Task, font, mouse};
use std::path::Path;
use std::time::Duration;

/// The pocket screen's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PocketScreen {
    #[default]
    NowPlaying,
    Menu,
    Folders,
    Folder(usize),
    Playlists,
    Playlist(usize),
    Settings,
    /// Settings › Music folders: the folders, then "+ Add folder" and "+ Type a path".
    MusicFolders,
    /// "Add to playlist" for this song: the playlists, then "+ New playlist".
    AddTo(usize),
    /// Settings › Picture: choose it, then its knobs.
    Picture,
}

/// How long a new pocket screen takes to slide into place.
pub const PUSH: Duration = Duration::from_millis(200);
/// How far from its place it starts: under half the panel, so the panel never shows empty between two screens.
pub const PUSH_BY: f32 = 72.0;

/// Which way a move between screens goes: 1 deeper (it comes in from the right), -1 back up, 0 neither.
pub fn push_dir(from: PocketScreen, to: PocketScreen) -> f32 {
    (to.depth() as i8 - from.depth() as i8).signum() as f32
}

/// How far a screen pushed `since` ago in direction `dir` still is from its place, until it gets there.
pub fn push_offset(dir: f32, since: Duration) -> Option<f32> {
    let t = since.as_secs_f32() / PUSH.as_secs_f32();
    (t < 1.0).then(|| dir * PUSH_BY * (1.0 - t).powi(3))
}

impl PocketScreen {
    /// How many levels below the menu.
    fn depth(self) -> u8 {
        match self {
            PocketScreen::Menu => 0,
            PocketScreen::NowPlaying | PocketScreen::Folders | PocketScreen::Playlists | PocketScreen::Settings => 1,
            PocketScreen::Folder(_) | PocketScreen::Playlist(_) | PocketScreen::AddTo(_) | PocketScreen::MusicFolders | PocketScreen::Picture => 2,
        }
    }

    /// Where ≡ or Back goes: up one level, and from the now-playing screen into the menu.
    pub fn back(self) -> PocketScreen {
        match self {
            PocketScreen::NowPlaying => PocketScreen::Menu,
            PocketScreen::Menu => PocketScreen::NowPlaying,
            PocketScreen::Folder(_) => PocketScreen::Folders,
            PocketScreen::Playlist(_) => PocketScreen::Playlists,
            PocketScreen::MusicFolders | PocketScreen::Picture => PocketScreen::Settings,
            PocketScreen::Folders | PocketScreen::Playlists | PocketScreen::Settings => PocketScreen::Menu,
            // App::back returns to where the list was opened from
            PocketScreen::AddTo(_) => PocketScreen::NowPlaying,
        }
    }
}

pub fn menu_items() -> [&'static str; 5] {
    ["Library", "Folders", "Playlists", "Shuffle all", "Settings"]
}

/// A list's selection and its first visible row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ListCursor {
    pub sel: usize,
    pub top: usize,
}

impl ListCursor {
    /// Moves the selection by `delta` rows, clamped to the list, scrolling just enough to keep it in view.
    pub fn moved(self, delta: i32, len: usize, visible: usize) -> ListCursor {
        if len == 0 {
            return ListCursor::default();
        }
        let sel = (self.sel as i64 + delta as i64).clamp(0, len as i64 - 1) as usize;
        let visible = visible.max(1);
        let top = self.top.min(len.saturating_sub(visible));
        let top = if sel < top {
            sel
        } else if sel >= top + visible {
            sel + 1 - visible
        } else {
            top
        };
        ListCursor { sel, top }
    }

    /// Scrolls the view by `delta` rows and leaves the selection where it is (a mouse wheel over a list).
    pub fn scrolled(self, delta: i32, len: usize, visible: usize) -> ListCursor {
        let max = len.saturating_sub(visible.max(1)) as i64;
        ListCursor { sel: self.sel, top: (self.top as i64 + delta as i64).clamp(0, max) as usize }
    }
}

/// One line of a list: the name on the left, a detail (length, count, setting) on the right.
pub struct Row {
    pub text: String,
    pub value: String,
    /// The playing song.
    pub strong: bool,
}

pub const ROW_H: f32 = 22.0;
/// Rows that fit the 184 px panel.
pub const VISIBLE: usize = 8;

/// A list on the pocket screen: `len` rows, built only for the ones in view.
pub fn list<'a>(len: usize, row_at: impl Fn(usize) -> Row, cursor: ListCursor, accent: Color, empty: String) -> Element<'a, Message> {
    let panel = g::screen();
    let (w, h) = (panel.width - 16.0, panel.height - 16.0);
    let body: Element<'a, Message> = if len == 0 {
        container(text(empty).size(12).color(Color { a: 0.6, ..SCREEN_TEXT }).center()).center(Length::Fill).padding(12).into()
    } else {
        let end = (cursor.top + VISIBLE).min(len);
        column((cursor.top..end).map(|i| line(i, row_at(i), i == cursor.sel, accent))).into()
    };
    let body = container(body).width(Length::Fixed(w)).height(Length::Fixed(h)).padding(Padding { top: (h - VISIBLE as f32 * ROW_H) / 2.0, ..Padding::ZERO });
    container(body).padding(Padding { top: panel.y + 8.0, left: panel.x + 8.0, ..Padding::ZERO }).into()
}

fn line<'a>(i: usize, r: Row, selected: bool, accent: Color) -> Element<'a, Message> {
    let ink = if selected { Color::WHITE } else { SCREEN_TEXT };
    let weight = if r.strong { font::Weight::Bold } else { font::Weight::Medium };
    let name = text(r.text).size(12).font(Font { family: font::Family::Name(super::FAMILY), weight, ..Font::DEFAULT }).color(ink).wrapping(Wrapping::None);
    let detail = text(r.value).size(10.5).color(Color { a: if selected { 0.75 } else { 0.6 }, ..ink }).wrapping(Wrapping::None);
    let content = row![container(name).width(Length::Fill).clip(true), Space::new().width(Length::Fixed(6.0)), detail].align_y(Vertical::Center);
    let bar = container(content)
        .padding(Padding { left: 8.0, right: 10.0, ..Padding::ZERO })
        .width(Length::Fill)
        .height(Length::Fixed(ROW_H))
        .align_y(Vertical::Center)
        .style(move |_| container::Style { background: selected.then(|| accent.into()), ..Default::default() });
    mouse_area(bar).on_press(Message::Pick(i)).on_right_press(Message::RightPick(i)).interaction(mouse::Interaction::Pointer).into()
}

impl App {
    fn list_len(&self, s: PocketScreen) -> usize {
        match s {
            PocketScreen::NowPlaying => 0,
            PocketScreen::Menu => menu_items().len(),
            PocketScreen::Folders => self.library.folders.len(),
            PocketScreen::Folder(f) => self.library.folders.get(f).map_or(0, |f| f.tracks.len()),
            // the playlists, then "+ New playlist"
            PocketScreen::Playlists | PocketScreen::AddTo(_) => self.playlists.len() + 1,
            PocketScreen::Playlist(p) => self.playlist_songs.get(p).map_or(0, Vec::len),
            PocketScreen::Settings => settings::ROWS.len(),
            // the folders, then "+ Add folder" and "+ Type a path"
            PocketScreen::MusicFolders => self.settings.music_folders.len() + 2,
            PocketScreen::Picture => self.picture_rows(),
        }
    }

    pub(super) fn cursor(&self) -> ListCursor {
        self.cursors.get(&self.screen).copied().unwrap_or_default()
    }

    pub(super) fn move_cursor(&mut self, delta: i32) {
        let c = self.cursor().moved(delta, self.list_len(self.screen), VISIBLE);
        self.cursors.insert(self.screen, c);
    }

    pub(super) fn go(&mut self, to: PocketScreen) {
        self.push(to);
        self.move_cursor(0); // the list may have changed since it was last open
    }

    /// Shows another screen, sliding in from the side its level is on.
    pub(super) fn push(&mut self, to: PocketScreen) {
        let dir = push_dir(self.screen, to);
        if dir != 0.0 {
            self.pushed = Some((std::time::Instant::now(), dir));
        }
        self.asking = None;
        self.adjusting = false;
        self.screen = to;
    }

    /// ≡ or Back: closes the typed music folder first, otherwise goes up a level.
    pub(super) fn back(&mut self) {
        if self.root_input.take().is_some() {
            self.root_error = None;
        } else if matches!(self.screen, PocketScreen::AddTo(_)) {
            self.close_picker();
        } else {
            self.go(self.screen.back());
        }
    }

    pub(super) fn set_sel(&mut self, i: usize) {
        let top = self.cursor().top;
        self.cursors.insert(self.screen, ListCursor { sel: i, top });
    }

    pub(super) fn pick(&mut self, i: usize) -> Task<Message> {
        self.set_sel(i);
        self.select()
    }

    /// The centre button or Enter: open the selected row, or play it.
    pub(super) fn select(&mut self) -> Task<Message> {
        let sel = self.cursor().sel;
        match self.screen {
            PocketScreen::NowPlaying => self.play_pause(),
            PocketScreen::Menu => match menu_items()[sel] {
                "Library" => self.act(Action::ToggleExpand),
                "Folders" => self.open(PocketScreen::Folders),
                "Playlists" => self.open(PocketScreen::Playlists),
                "Shuffle all" => {
                    self.go(PocketScreen::NowPlaying);
                    self.shuffle_all()
                }
                _ => self.open(PocketScreen::Settings),
            },
            PocketScreen::Folders if sel < self.library.folders.len() => self.open(PocketScreen::Folder(sel)),
            PocketScreen::Folder(f) => {
                let Some((song, path)) = self.library.folders.get(f).and_then(|f| Some((*f.tracks.get(sel)?, f.path.clone()))) else {
                    return Task::none();
                };
                self.go(PocketScreen::NowPlaying);
                self.play(song, Some(&QueueSource::Folder(path)))
            }
            PocketScreen::Settings => self.apply_setting(settings::ROWS[sel]),
            PocketScreen::MusicFolders => {
                let n = self.settings.music_folders.len();
                if sel < n {
                    self.ask(Question::RemoveFolder(sel));
                    Task::none()
                } else if sel == n {
                    settings::pick_folder()
                } else {
                    self.type_path()
                }
            }
            PocketScreen::Picture => self.select_picture_row(sel),
            PocketScreen::Playlists if sel < self.playlists.len() => self.open(PocketScreen::Playlist(sel)),
            PocketScreen::Playlists => self.start_naming(None, None),
            PocketScreen::Playlist(p) => {
                self.go(PocketScreen::NowPlaying);
                self.play_entry(p, sel)
            }
            PocketScreen::AddTo(song) if sel < self.playlists.len() => {
                self.add_to(sel, song);
                Task::none()
            }
            PocketScreen::AddTo(song) => self.start_naming(None, Some(song)),
            _ => Task::none(),
        }
    }

    fn open(&mut self, to: PocketScreen) -> Task<Message> {
        self.go(to);
        Task::none()
    }

    fn fit(&self, path: &Path, name: &str) -> String {
        self.fitted.get(path).map_or_else(|| name.to_string(), |f| f.0.clone())
    }

    /// The pocket screen for every page but now-playing.
    pub(super) fn pocket_view(&self) -> Element<'_, Message> {
        let (cursor, expanded) = (self.cursor(), self.expanded);
        let accent = self.settings.colourway.palette().accent;
        let lib = &self.library;
        let no_songs = || {
            let (a, b) = settings::no_songs(&lib.roots);
            format!("{a}\n{b}")
        };
        if self.naming.is_some() && !expanded {
            return self.naming_view();
        }
        let new_row = || Row { text: "+ New playlist".into(), value: String::new(), strong: false };
        match self.screen {
            PocketScreen::Menu => {
                let row = |i: usize| Row {
                    text: menu_items()[i].into(),
                    value: if matches!(menu_items()[i], "Folders" | "Playlists" | "Settings") { "›".into() } else { String::new() },
                    strong: false,
                };
                list(menu_items().len(), row, cursor, accent, String::new())
            }
            PocketScreen::Folders => {
                let row = |i: usize| {
                    let f = &lib.folders[i];
                    Row { text: self.fit(&f.path, &f.name), value: f.tracks.len().to_string(), strong: self.now.is_some_and(|n| f.tracks.contains(&n)) }
                };
                list(lib.folders.len(), row, cursor, accent, no_songs())
            }
            PocketScreen::Folder(fi) => {
                let tracks = lib.folders.get(fi).map_or(&[][..], |f| &f.tracks[..]);
                let row = |i: usize| {
                    let (n, t) = (tracks[i], &lib.tracks[tracks[i]]);
                    let value = if self.unplayable.contains(&n) { "Can't play".into() } else { nowplaying::clock(t.duration_secs) };
                    Row { text: self.fit(&t.path, &t.title), value, strong: self.now == Some(n) }
                };
                list(tracks.len(), row, cursor, accent, no_songs())
            }
            PocketScreen::Settings => {
                let row = |i: usize| Row { text: settings::ROWS[i].label().into(), value: self.setting_value(settings::ROWS[i]), strong: false };
                list(settings::ROWS.len(), row, cursor, accent, String::new())
            }
            PocketScreen::Playlists | PocketScreen::AddTo(_) => {
                // the picker has no heading: its rows say what they do
                let adding = matches!(self.screen, PocketScreen::AddTo(_));
                let row = |i: usize| match self.playlists.get(i) {
                    Some(p) => Row { text: if adding { format!("Add to {}", p.name) } else { p.name.clone() }, value: p.paths.len().to_string(), strong: false },
                    None => new_row(),
                };
                list(self.playlists.len() + 1, row, cursor, accent, String::new())
            }
            PocketScreen::Playlist(pi) => {
                let (p, songs) = (&self.playlists[pi], &self.playlist_songs[pi]);
                let row = |i: usize| {
                    let n = songs[i];
                    let dead = n.is_none_or(|n| self.unplayable.contains(&n));
                    let value = match n {
                        Some(n) if !dead => nowplaying::clock(lib.tracks[n].duration_secs),
                        _ => "Can't play".into(),
                    };
                    Row { text: self.entry_title(p, i, n, false), value, strong: n.is_some() && self.now == n }
                };
                let rows = list(songs.len(), row, cursor, accent, "No songs yet.\nPress a on a song to add it here.".into());
                self.with_card(rows, Question::DeletePlaylist(pi), accent)
            }
            PocketScreen::MusicFolders | PocketScreen::Picture if self.root_input.is_some() => self.root_view(),
            PocketScreen::Picture => {
                let row = |i: usize| {
                    let (text, value) = self.picture_row(i);
                    Row { text: text.into(), value, strong: false }
                };
                list(self.picture_rows(), row, cursor, accent, String::new())
            }
            PocketScreen::MusicFolders => {
                let folders = &self.settings.music_folders;
                let row = |i: usize| match folders.get(i) {
                    Some(f) => Row {
                        text: settings::tail(&super::home_relative(f), 24),
                        value: lib.tracks.iter().filter(|t| t.path.starts_with(f)).count().to_string(),
                        strong: false,
                    },
                    None if i == folders.len() => Row { text: "+ Add folder".into(), value: String::new(), strong: false },
                    None => Row { text: "+ Type a path".into(), value: String::new(), strong: false },
                };
                let rows = list(folders.len() + 2, row, cursor, accent, String::new());
                match self.asking.map(|q| q.what) {
                    Some(q @ Question::RemoveFolder(_)) => self.with_card(rows, q, accent),
                    _ => rows,
                }
            }
            PocketScreen::NowPlaying => Space::new().into(),
        }
    }

    /// `rows` with the question's card over the screen, when it is about `what`.
    fn with_card<'a>(&self, rows: Element<'a, Message>, what: Question, accent: Color) -> Element<'a, Message> {
        let Some(card) = self.ask_card(what, accent) else { return rows };
        let panel = g::screen();
        let card = container(card).width(Length::Fixed(panel.width - 16.0)).height(Length::Fixed(panel.height - 16.0));
        iced::widget::stack![rows, container(card).padding(Padding { top: panel.y + 8.0, left: panel.x + 8.0, ..Padding::ZERO })].into()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn going_deeper_comes_in_from_the_right_and_back_from_the_left() {
        use PocketScreen::*;
        assert_eq!(push_dir(Menu, Folders), 1.0);
        assert_eq!(push_dir(Folders, Folder(2)), 1.0);
        assert_eq!(push_dir(NowPlaying, AddTo(3)), 1.0, "the picker opens on top");
        assert_eq!(push_dir(Folder(2), Folders), -1.0);
        assert_eq!(push_dir(NowPlaying, Menu), -1.0, "≡ goes up to the menu");
        assert_eq!(push_dir(Folders, Folders), 0.0, "no move, no slide");
    }

    #[test]
    fn a_pushed_screen_eases_into_place() {
        assert!(PUSH_BY < (g::SCREEN_W - 16.0) / 2.0, "most of it shows from the first frame: the panel never blinks empty");
        assert_eq!(push_offset(1.0, Duration::ZERO), Some(PUSH_BY));
        assert_eq!(push_offset(-1.0, PUSH / 2), Some(-PUSH_BY / 8.0), "mostly there halfway");
        assert_eq!(push_offset(1.0, PUSH), None, "then still");
    }

    #[test]
    fn cursor_clamps() {
        let c = ListCursor::default();
        assert_eq!(c.moved(-5, 30, 8), ListCursor { sel: 0, top: 0 });
        assert_eq!(c.moved(100, 30, 8), ListCursor { sel: 29, top: 22 });
        assert_eq!(c.moved(3, 0, 8), ListCursor { sel: 0, top: 0 }, "an empty list");
        assert_eq!(ListCursor { sel: 29, top: 22 }.moved(0, 5, 8), ListCursor { sel: 4, top: 0 }, "the list got shorter");
    }

    #[test]
    fn cursor_scrolls_to_keep_visible() {
        let c = ListCursor::default().moved(10, 30, 8);
        assert_eq!(c, ListCursor { sel: 10, top: 3 });
        let c = c.moved(-1, 30, 8);
        assert_eq!(c, ListCursor { sel: 9, top: 3 }, "still visible: no scroll");
        assert_eq!(c.moved(-8, 30, 8), ListCursor { sel: 1, top: 1 });
    }

    #[test]
    fn scrolling_moves_the_view_not_the_selection() {
        let c = ListCursor { sel: 2, top: 0 };
        assert_eq!(c.scrolled(5, 30, 8), ListCursor { sel: 2, top: 5 });
        assert_eq!(c.scrolled(100, 30, 8), ListCursor { sel: 2, top: 22 });
        assert_eq!(c.scrolled(-3, 30, 8), ListCursor { sel: 2, top: 0 });
        assert_eq!(c.scrolled(5, 30, 8).moved(1, 30, 8), ListCursor { sel: 3, top: 3 }, "moving brings the selection back into view");
    }

    #[test]
    fn menu_items_exact() {
        assert_eq!(menu_items(), ["Library", "Folders", "Playlists", "Shuffle all", "Settings"]);
    }

    #[test]
    fn back_goes_up_one_level() {
        use PocketScreen::*;
        assert_eq!(NowPlaying.back(), Menu);
        assert_eq!(Menu.back(), NowPlaying);
        assert_eq!(Folders.back(), Menu);
        assert_eq!(Folder(2).back(), Folders);
        assert_eq!(Playlist(0).back(), Playlists);
        assert_eq!(Settings.back(), Menu);
        assert_eq!(MusicFolders.back(), Settings);
    }
}
