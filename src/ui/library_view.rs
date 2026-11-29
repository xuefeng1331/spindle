//! The expanded library screen left of the pocket player: search, folders and playlists, and the song list.
use super::draw::shrink;
use super::{App, Message, geometry as g, nowplaying};
use crate::config::QueueSource;
use crate::palette::SCREEN_TEXT;
use iced::alignment::Vertical;
use iced::mouse::{self, Cursor, ScrollDelta};
use iced::widget::canvas::{Frame, Path, Stroke};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{Space, canvas, column, container, mouse_area, row, text, text_input};
use iced::{Border, Color, Element, Font, Length, Padding, Point, Rectangle, Renderer, Task, Theme, font};

/// A song row: 3.5 px padding, a 12 px title on an 18 px line and a 10.5 px artist on a 12.6 px line (the mockup).
pub const ROW_H: f32 = 37.6;
/// Rows wholly in view under the search field; one more is drawn, cut by the screen's edge.
pub const VISIBLE: usize = 8;
pub const SEARCH: &str = "search";
const SIDE_W: f32 = 112.0;

fn ink(a: f32) -> Color {
    Color { a, ..SCREEN_TEXT }
}

fn weight(w: font::Weight) -> Font {
    Font { family: font::Family::Name(super::FAMILY), weight: w, ..Font::DEFAULT }
}

/// The screens' text fields: no box of their own, ink text, a selection in the accent.
pub fn input_style(accent: Color) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_, _| text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: Border::default(),
        icon: ink(0.5),
        placeholder: ink(0.5),
        value: SCREEN_TEXT,
        selection: Color { a: 0.3, ..accent },
    }
}

/// The search field's box: white at 70 % with a faint ink ring.
pub fn field_box(_: &Theme) -> container::Style {
    container::Style {
        background: Some(Color::from_rgba(1.0, 1.0, 1.0, 0.7).into()),
        border: Border { color: ink(0.15), width: 1.0, radius: 4.0.into() },
        ..Default::default()
    }
}

impl App {
    /// The folder the list shows when not searching: the one picked, else the playing song's, else the first.
    pub(super) fn lib_folder(&self) -> usize {
        self.lib_folder.or_else(|| self.now.map(|n| self.library.tracks[n].folder)).unwrap_or(0)
    }

    /// The playlist the list shows (not while searching).
    pub(super) fn lib_playlist_shown(&self) -> Option<usize> {
        self.lib_playlist.filter(|_| self.query.is_empty())
    }

    /// Rows in the list.
    pub(super) fn lib_len(&self) -> usize {
        match self.lib_playlist_shown() {
            Some(p) => self.playlist_songs.get(p).map_or(0, Vec::len),
            None => self.lib_items().len(),
        }
    }

    /// Row `i`'s song; `Some(None)` is a playlist entry whose file isn't in the library.
    pub(super) fn lib_entry(&self, i: usize) -> Option<Option<usize>> {
        match self.lib_playlist_shown() {
            Some(p) => self.playlist_songs.get(p)?.get(i).copied(),
            None => self.lib_items().get(i).map(|&n| Some(n)),
        }
    }

    /// The songs in the list: search results while searching, otherwise the folder's songs.
    fn lib_items(&self) -> &[usize] {
        if !self.query.is_empty() {
            return &self.results;
        }
        self.library.folders.get(self.lib_folder()).map_or(&[], |f| &f.tracks[..])
    }

    pub(super) fn lib_move(&mut self, n: i32) {
        if self.show_lyrics {
            return;
        }
        self.lib_cursor = self.lib_cursor.moved(n, self.lib_len(), VISIBLE);
    }

    /// A mouse wheel or touchpad over the list, in pixels: scrolls the view a row at a time.
    pub(super) fn lib_scroll(&mut self, px: f32) {
        self.lib_scroll_px += px;
        let rows = (self.lib_scroll_px / ROW_H).trunc();
        self.lib_scroll_px -= rows * ROW_H;
        self.lib_cursor = self.lib_cursor.scrolled(rows as i32, self.lib_len(), VISIBLE);
    }

    pub(super) fn set_query(&mut self, q: String) {
        self.results = if q.trim().is_empty() { Vec::new() } else { self.library.search.search(&q) };
        // results start at their top; leaving the search goes back to the row it began on
        if self.query.is_empty() && !q.is_empty() {
            self.browsing = self.lib_cursor;
        }
        self.lib_cursor = if q.is_empty() && !self.query.is_empty() { self.browsing } else { Default::default() };
        self.query = q;
    }

    pub(super) fn show_folder(&mut self, f: usize) {
        self.lib_folder = Some(f);
        self.lib_playlist = None;
        self.browsing = Default::default();
        self.set_query(String::new());
    }

    pub(super) fn show_playlist(&mut self, p: usize) {
        self.lib_playlist = Some(p);
        self.browsing = Default::default();
        self.set_query(String::new());
    }

    /// Selects the playing song in its folder, a few rows down from the top, when the library opens.
    pub(super) fn show_playing(&mut self) {
        let Some(n) = self.now.filter(|_| self.query.is_empty()) else { return };
        // a playlist that's open stays open when it has the song
        if self.lib_playlist_shown().is_none_or(|p| !self.playlist_songs[p].contains(&Some(n))) {
            self.lib_playlist = None;
            self.lib_folder = Some(self.library.tracks[n].folder);
        }
        if let Some(i) = (0..self.lib_len()).position(|i| self.lib_entry(i) == Some(Some(n))) {
            let len = self.lib_len();
            self.lib_cursor = super::pocket::ListCursor { sel: i, top: i.saturating_sub(3) }.moved(0, len, VISIBLE);
        }
    }

    /// Enter, the centre button or a double click: play the row, queueing its folder or playlist.
    pub(super) fn lib_play(&mut self, i: usize) -> Task<Message> {
        if let Some(p) = self.lib_playlist_shown() {
            self.lib_cursor.sel = i;
            return self.play_entry(p, i);
        }
        let Some(&song) = self.lib_items().get(i) else { return Task::none() };
        self.lib_cursor.sel = i;
        let folder = self.library.folders[self.library.tracks[song].folder].path.clone();
        self.play(song, Some(&QueueSource::Folder(folder)))
    }

    pub(super) fn library_view(&self) -> Element<'_, Message> {
        let panel = shrink(g::library(), 8.0);
        let accent = self.settings.colourway.palette().accent;
        let input = text_input(&format!("Search {} songs", self.library.tracks.len()), &self.query)
            .id(SEARCH)
            .on_input(Message::Query)
            .size(12)
            .padding(0)
            .style(input_style(accent));
        let search = container(row![text("⌕").size(12).color(ink(0.5)), super::ime::field(input)].spacing(6).align_y(Vertical::Center))
            .padding([5.0, 8.0])
            .style(field_box);
        let search = container(search).padding(Padding { top: 9.0, right: 9.0, bottom: 6.0, left: 9.0 });
        let divider = container(Space::new()).width(Length::Fixed(1.0)).height(Length::Fill).style(|_| container::Style {
            background: Some(ink(0.12).into()),
            ..Default::default()
        });
        // placed by the view, which slides it out with the body's edge
        column![search, row![self.sidebar(), divider, self.songs(accent)]]
            .width(Length::Fixed(panel.width))
            .height(Length::Fixed(panel.height))
            .into()
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let heading = |s: &'static str| container(text(s).size(10.5).font(weight(font::Weight::Semibold)).color(ink(0.55))).padding(Padding { top: 6.0, bottom: 3.0, ..Padding::ZERO });
        let playlist = self.lib_playlist_shown();
        let folder = (self.query.is_empty() && playlist.is_none()).then(|| self.lib_folder());
        let chip = |name: String, count: usize, on: bool, press: Message| -> Element<'_, Message> {
            let lh = LineHeight::Relative(1.5);
            let name = text(name).size(12).line_height(lh).font(weight(if on { font::Weight::Semibold } else { font::Weight::Medium })).wrapping(Wrapping::None);
            let count = text(count.to_string()).size(12).line_height(lh).color(ink(0.5));
            let line = row![container(name).width(Length::Fill).clip(true), count].spacing(4);
            let chip = container(line).padding(Padding { top: 2.0, right: 8.0, bottom: 2.0, left: 6.0 }).width(Length::Fill).style(move |_| container::Style {
                background: on.then(|| ink(0.1).into()),
                border: Border { radius: 3.0.into(), ..Border::default() },
                ..Default::default()
            });
            let chip = mouse_area(chip).on_press(press).interaction(mouse::Interaction::Pointer);
            container(chip).padding(Padding { right: 6.0, ..Padding::ZERO }).into()
        };
        let naming = self.naming.as_ref();
        let field = || container(self.name_field()).padding(Padding { right: 6.0, bottom: 2.0, ..Padding::ZERO }).into();
        let fitted = |f: &crate::library::Folder| self.fitted.get(&f.path).map_or_else(|| f.name.clone(), |n| n.1.clone());
        let folders = self.library.folders.iter().enumerate().map(|(i, f)| chip(fitted(f), f.tracks.len(), folder == Some(i), Message::LibFolder(i)));
        let lists = self.playlists.iter().enumerate().map(|(i, p)| match naming {
            Some(n) if n.renaming == Some(i) => field(),
            _ => chip(p.name.clone(), p.paths.len(), playlist == Some(i), Message::LibPlaylist(i)),
        });
        let new: Element<'_, Message> = match naming {
            Some(n) if n.renaming.is_none() => field(),
            _ => {
                let label = container(text("+ New playlist").size(12).line_height(LineHeight::Relative(1.5)).color(ink(0.6))).padding(Padding { top: 2.0, bottom: 2.0, left: 6.0, ..Padding::ZERO });
                mouse_area(label).on_press(Message::NewPlaylist).interaction(mouse::Interaction::Pointer).into()
            }
        };
        let note: Element<'_, Message> = match naming.and_then(|n| n.error.clone()) {
            Some(e) => container(text(e).size(10.5).color(ink(0.65))).padding(Padding { right: 6.0, left: 6.0, ..Padding::ZERO }).into(),
            None => Space::new().into(),
        };
        // shortcut: the sidebar doesn't scroll; fine for a handful of folders and playlists, make it a scrollable if they outgrow ~14 rows
        column![heading("Folders"), column(folders), heading("Playlists"), column(lists), new, note]
            .padding(Padding { top: 2.0, left: 9.0, ..Padding::ZERO })
            .width(Length::Fixed(SIDE_W))
            .into()
    }

    /// The playing song's lyrics in place of the list (`l`): the line being sung in the accent, kept a few lines
    /// from the top.
    fn lyrics_panel(&self, accent: Color) -> Element<'_, Message> {
        let note = |s: &str| -> Element<'_, Message> { container(text(s.to_string()).size(12).color(ink(0.6)).center()).center(Length::Fill).padding(12).into() };
        let body = match (&self.lyrics, self.now) {
            (_, None) => note("Nothing playing."),
            (None, _) => note("Looking for lyrics…"),
            (Some((_, None)), _) if self.settings.online_lyrics => note("No lyrics for this song."),
            (Some((_, None)), _) => note("No lyrics for this song.\nOnline lyrics are off in Settings."),
            (Some((_, Some(l))), _) => {
                let cur = l.line_at(self.pos_secs());
                let first = cur.unwrap_or(0).saturating_sub(5);
                let lines = l.lines.iter().enumerate().skip(first).take(20).map(|(i, (_, words))| {
                    let now = cur == Some(i);
                    text(words.clone())
                        .size(12.5)
                        .line_height(LineHeight::Relative(1.55))
                        .font(weight(if now { font::Weight::Bold } else { font::Weight::Medium }))
                        .color(if now { accent } else { ink(0.55) })
                        .into()
                });
                container(column(lines)).padding(Padding { top: 10.0, right: 12.0, bottom: 0.0, left: 14.0 }).into()
            }
        };
        container(body).width(Length::Fill).height(Length::Fill).clip(true).into()
    }

    fn songs(&self, accent: Color) -> Element<'_, Message> {
        if self.show_lyrics {
            return self.lyrics_panel(accent);
        }
        let len = self.lib_len();
        let c = self.lib_cursor;
        let body: Element<'_, Message> = if let Some(p) = self.confirm_delete.filter(|&p| self.lib_playlist_shown() == Some(p)) {
            container(text(super::pocket::delete_question(&self.playlists[p].name)).size(12).color(ink(0.8)).center()).center(Length::Fill).padding(12).into()
        } else if len == 0 {
            let msg = if self.lib_playlist_shown().is_some() {
                "No songs yet.\nPress a on a song, or right-click it, to add it here.".to_string()
            } else if self.query.is_empty() {
                let (a, b) = super::settings::no_songs(&self.library.roots);
                format!("{a}\n{b}")
            } else {
                format!("No songs match “{}”.", self.query.trim())
            };
            container(text(msg).size(12).color(ink(0.6)).center()).center(Length::Fill).padding(12).into()
        } else {
            let end = (c.top + VISIBLE + 1).min(len);
            column((c.top..end).map(|i| self.song_row(i, self.lib_entry(i).flatten(), i == c.sel, accent))).into()
        };
        let list = container(body).width(Length::Fill).height(Length::Fill).clip(true);
        mouse_area(list)
            .on_scroll(|d| {
                // scrolling down shows the rows further down
                Message::LibScroll(match d {
                    ScrollDelta::Lines { y, .. } => -y * ROW_H,
                    ScrollDelta::Pixels { y, .. } => -y,
                })
            })
            .into()
    }

    /// Row `i`: song `n`, or a playlist entry whose file isn't in the library.
    fn song_row(&self, i: usize, n: Option<usize>, selected: bool, accent: Color) -> Element<'_, Message> {
        let t = n.map(|n| &self.library.tracks[n]);
        let playing = n.is_some() && self.now == n;
        let dead = n.is_none_or(|n| self.unplayable.contains(&n));
        let base = if selected { Color::WHITE } else { SCREEN_TEXT };
        let tone = |a: f32| Color { a: a * if dead { 0.4 } else { 1.0 }, ..base };
        let title = match self.lib_playlist_shown() {
            Some(p) => self.entry_title(&self.playlists[p], i, n, true),
            None => t.map(|t| self.fitted.get(&t.path).map_or_else(|| t.title.clone(), |f| f.1.clone())).unwrap_or_default(),
        };
        let title = text(title)
            .size(12)
            .line_height(LineHeight::Relative(1.5))
            .font(weight(if playing { font::Weight::Bold } else { font::Weight::Medium }))
            .color(tone(1.0))
            .wrapping(Wrapping::None);
        let artist = text(t.and_then(|t| t.artist.clone()).unwrap_or_default()).size(10.5).line_height(LineHeight::Relative(1.2)).color(tone(if selected { 0.75 } else { 0.6 })).wrapping(Wrapping::None);
        let detail = match t {
            Some(t) if !dead => nowplaying::clock(t.duration_secs),
            _ => "Can't play".to_string(),
        };
        let detail = text(detail).size(10.5).color(tone(if selected { 0.75 } else { 0.6 }));
        let marker: Element<'_, Message> = if playing {
            canvas(Dot { label: self.settings.colourway.palette().label }).width(Length::Fixed(11.0)).height(Length::Fixed(11.0)).into()
        } else {
            Space::new().into()
        };
        let line = row![
            container(marker).width(Length::Fixed(14.0)).center_x(Length::Fixed(14.0)),
            container(column![title, artist]).width(Length::Fill).clip(true),
            detail,
        ]
        .spacing(6)
        .align_y(Vertical::Center);
        let bar = container(line)
            .padding(Padding { top: 3.5, right: 10.0, bottom: 3.5, left: 8.0 })
            .width(Length::Fill)
            .height(Length::Fixed(ROW_H))
            .align_y(Vertical::Center)
            .style(move |_| container::Style { background: selected.then(|| accent.into()), ..Default::default() });
        mouse_area(bar).on_press(Message::LibPick(i)).on_double_click(Message::LibPlay(i)).on_right_press(Message::LibRightPick(i)).into()
    }
}

/// The 11 px record beside the playing song: grooves and a dot of label colour. Its grooves are round, so turning it
/// would look the same; it stays still.
struct Dot {
    label: Color,
}

impl canvas::Program<Message> for Dot {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let c = Point::new(5.5, 5.5);
        f.fill(&Path::circle(c, 5.5), Color::from_rgb8(0x12, 0x12, 0x12));
        for r in [4.5, 2.5] {
            f.stroke(&Path::circle(c, r), Stroke::default().with_width(1.0).with_color(Color::from_rgb8(0x2a, 0x2a, 0x2a)));
        }
        f.fill(&Path::circle(c, 2.0), self.label);
        vec![f.into_geometry()]
    }
}
