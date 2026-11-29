//! The player's glue: the library and its background refresh, the queue, loading songs into the engine, engine
//! events, resume state, and the labels' background rendering.
use super::{App, Message, label, record};
use crate::audio::engine::{Command, EngineEvent};
use crate::config::{QueueSource, Repeat, save};
use crate::library::loudness::{analyse_missing, track_gain_db};
use crate::library::{Library, cache, scan};
use crate::palette::Colourway;
use crate::lyrics;
use crate::queue::Queue;
use iced::Task;
use iced::widget::image::Handle;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Carries a value that can't be cloned (a whole library) through a message.
pub struct Parcel<T>(Arc<Mutex<Option<T>>>);

impl<T> Parcel<T> {
    pub(super) fn new(v: T) -> Self {
        Parcel(Arc::new(Mutex::new(Some(v))))
    }

    pub(super) fn take(&self) -> Option<T> {
        self.0.lock().ok()?.take()
    }
}

impl<T> Clone for Parcel<T> {
    fn clone(&self) -> Self {
        Parcel(self.0.clone())
    }
}

impl<T> fmt::Debug for Parcel<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Parcel")
    }
}

/// A song's label picture and its title and artist cut to fit the screen.
#[derive(Debug, Clone)]
pub struct Label {
    pub path: PathBuf,
    pub colourway: Colourway,
    pub image: Handle,
    pub title: String,
    pub artist: String,
}

/// The now-playing screen's text area is 156 px wide.
const TEXT_W: f32 = 156.0;
/// ⏮ restarts the song after this much of it has played.
const RESTART_AFTER: f64 = 3.0;
const SAVE_EVERY: Duration = Duration::from_secs(10);

impl App {
    pub(super) fn send(&self, c: Command) {
        if let Some(e) = &self.engine {
            e.send(c);
        }
    }

    /// Keep drawing frames for a moment: the engine answers a command a few milliseconds later.
    pub(super) fn busy(&mut self) {
        self.busy_until = Instant::now() + Duration::from_millis(400);
    }

    pub(super) fn index_of(&self, path: &Path) -> Option<usize> {
        self.library.tracks.iter().position(|t| t.path == path)
    }

    pub(super) fn pos_secs(&self) -> f64 {
        self.snap.map_or(0.0, |s| s.pos_secs)
    }

    pub(super) fn playing(&self) -> bool {
        self.snap.is_some_and(|s| s.playing)
    }

    /// The loaded song's length, from the library when it knows (the engine pads estimates).
    pub(super) fn length_secs(&self) -> f64 {
        match self.now {
            Some(i) => super::nowplaying::length(self.library.tracks[i].duration_secs, self.snap.map_or(0.0, |s| s.duration_secs)),
            None => 0.0,
        }
    }

    /// Leveling's gain for a song, fixed when it loads.
    fn gain(&self, i: usize) -> f32 {
        match self.library.tracks[i].loudness {
            Some(l) if self.settings.leveling => track_gain_db(l),
            _ => 0.0,
        }
    }

    pub(super) fn load(&mut self, i: usize, start_secs: f64, play: bool) -> Task<Message> {
        self.send(Command::Load { path: self.library.tracks[i].path.clone(), start_secs, gain_db: self.gain(i), play });
        self.now = Some(i);
        self.load_play = play;
        self.busy();
        self.song_changed(i)
    }

    /// A new song: its label and its lyrics, both made in the background.
    fn song_changed(&mut self, i: usize) -> Task<Message> {
        if let Some(m) = &self.mpris {
            let t = &self.library.tracks[i];
            let art = t.cover_key.as_ref().map(|k| self.paths.cache.join("covers").join(format!("{k}.png"))).filter(|p| p.exists());
            self.track_serial += 1;
            m.set_meta(crate::mpris::MprisMeta { title: t.title.clone(), artist: t.artist.clone(), art, length_secs: t.duration_secs, track_id: self.track_serial });
        }
        Task::batch([self.label_for(i), self.lyrics_for(i)])
    }

    /// Looks up song `i`'s lyrics (the network, when online lookup is on, only off the UI thread).
    pub(super) fn lyrics_for(&mut self, i: usize) -> Task<Message> {
        let t = &self.library.tracks[i];
        if self.lyrics.as_ref().is_some_and(|(p, _)| *p == t.path) {
            return Task::none();
        }
        self.lyrics = None;
        let (path, title, artist, secs) = (t.path.clone(), t.title.clone(), t.artist.clone(), t.duration_secs);
        let (cache, online) = (self.paths.cache.clone(), self.settings.online_lyrics);
        Task::perform(
            async move {
                let found = lyrics::lookup(&path, &title, artist.as_deref(), secs, &cache, online, &lyrics::lrclib::fetch);
                // cut with "…" to the screen's width here, not while drawing every frame
                let fitted = match &found {
                    lyrics::Found::Lyrics(l) => l.lines.iter().map(|(_, words)| label::fit_line(words, 10.0, 500, TEXT_W)).collect(),
                    lyrics::Found::None => Vec::new(),
                };
                (path, found, fitted)
            },
            |(path, found, fitted)| Message::Lyrics(path, found, fitted),
        )
    }

    /// The lyric line being sung now.
    pub(super) fn lyric_line(&self, pos: f64) -> Option<String> {
        let l = self.lyrics.as_ref()?.1.as_ref()?;
        let i = l.line_at(pos)?;
        Some(self.lyric_fitted.get(i).unwrap_or(&l.lines[i].1).clone())
    }

    /// The songs a source plays, in order, and the source itself. Without one: the song's own folder.
    fn source_items(&self, source: Option<&QueueSource>, song: usize) -> (Vec<usize>, QueueSource) {
        match source {
            Some(QueueSource::All) => return ((0..self.library.tracks.len()).collect(), QueueSource::All),
            Some(QueueSource::Folder(p)) => {
                if let Some(f) = self.library.folders.iter().find(|f| &f.path == p && f.tracks.contains(&song)) {
                    return (f.tracks.clone(), QueueSource::Folder(f.path.clone()));
                }
            }
            Some(QueueSource::Playlist(name)) => {
                if let Some(items) = self.playlist_items(name).filter(|items| items.contains(&song)) {
                    return (items, QueueSource::Playlist(name.clone()));
                }
            }
            None => {}
        }
        // vanished folders and playlists fall back to the song's folder
        let f = &self.library.folders[self.library.tracks[song].folder];
        (f.tracks.clone(), QueueSource::Folder(f.path.clone()))
    }

    fn make_queue(&mut self, song: usize, source: Option<&QueueSource>) {
        let (items, source) = self.source_items(source, song);
        let start = items.iter().position(|&t| t == song).unwrap_or(0);
        let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64);
        // "Shuffle all" is shuffled whatever the Shuffle setting says
        let shuffle = self.resume.shuffle || source == QueueSource::All;
        let mut q = Queue::new(items, start, shuffle, self.resume.repeat, seed);
        for &dead in &self.unplayable {
            q.remove_unplayable(dead);
        }
        self.queue = Some(q);
        self.resume.source = Some(source);
    }

    /// Plays `song`, queueing its folder (or `source`) in order.
    pub(super) fn play(&mut self, song: usize, source: Option<&QueueSource>) -> Task<Message> {
        self.make_queue(song, source);
        self.load(song, 0.0, true)
    }

    /// Every song, shuffled, starting anywhere.
    pub(super) fn shuffle_all(&mut self) -> Task<Message> {
        let n = self.library.tracks.len();
        if n == 0 {
            return Task::none();
        }
        let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos() as usize);
        self.play(seed % n, Some(&QueueSource::All))
    }

    /// Test setup: loads the song, place and queue `resume` names, paused (launches start with nothing loaded).
    #[cfg(test)]
    pub(super) fn resume_playback(&mut self) -> Task<Message> {
        let Some(song) = self.resume.track.clone().and_then(|p| self.index_of(&p)) else { return Task::none() };
        let source = self.resume.source.clone();
        self.make_queue(song, source.as_ref());
        self.load(song, self.resume.position_secs, false)
    }

    /// Shuffle and repeat, from Settings or the shell's player widget: the queue follows at once.
    pub(super) fn set_order(&mut self, shuffle: bool, repeat: Repeat) {
        self.resume.shuffle = shuffle;
        self.resume.repeat = repeat;
        if let Some(q) = self.queue.as_mut() {
            q.set_repeat(repeat);
            q.set_shuffle(shuffle);
        }
        self.preload_next();
        self.save_resume();
    }

    pub(super) fn play_pause(&mut self) -> Task<Message> {
        if self.now.is_none() {
            // nothing loaded yet: start the library from the top
            return match self.library.folders.first().and_then(|f| f.tracks.first().copied()) {
                Some(first) => self.play(first, None),
                None => Task::none(),
            };
        }
        if !self.playing() && self.at_queue_end() {
            // the queue played out (or was left at its end last time): Play starts it again
            if let Some(first) = self.queue.as_mut().and_then(Queue::restart) {
                return self.load(first, 0.0, true);
            }
        }
        self.send(if self.playing() { Command::Pause } else { Command::Play });
        self.busy();
        Task::none()
    }

    /// The last song is at its end and nothing comes after it.
    fn at_queue_end(&self) -> bool {
        let Some(s) = self.snap else { return false };
        let at_end = s.ended || (s.duration_secs > 0.0 && s.pos_secs >= s.duration_secs - 0.05);
        at_end && self.queue.as_ref().and_then(Queue::peek_next).is_none()
    }

    pub(super) fn next(&mut self) -> Task<Message> {
        let play = self.playing();
        match self.queue.as_mut().and_then(Queue::skip_next) {
            Some(i) => self.load(i, 0.0, play),
            None => Task::none(),
        }
    }

    /// ⏮: back to the start of the song, or, near its start, the song before.
    pub(super) fn prev(&mut self) -> Task<Message> {
        let play = self.playing();
        if self.pos_secs() > RESTART_AFTER {
            return self.seek(0.0);
        }
        match self.queue.as_mut().and_then(Queue::prev) {
            Some(i) if Some(i) != self.now => self.load(i, 0.0, play),
            _ => self.seek(0.0),
        }
    }

    pub(super) fn seek(&mut self, secs: f64) -> Task<Message> {
        let end = self.length_secs();
        let to = if end > 0.0 { secs.clamp(0.0, end) } else { secs.max(0.0) };
        self.send(Command::Seek(to));
        self.busy();
        Task::none()
    }

    pub(super) fn preload_next(&self) {
        let next = self.queue.as_ref().and_then(Queue::peek_next);
        self.send(Command::SetNext { path: next.map(|i| self.library.tracks[i].path.clone()), gain_db: next.map_or(0.0, |i| self.gain(i)) });
    }

    pub(super) fn on_engine(&mut self, ev: EngineEvent) -> Task<Message> {
        self.busy();
        match ev {
            EngineEvent::TrackStarted { path, .. } => {
                let Some(i) = self.index_of(&path) else { return Task::none() };
                let mut label = Task::none();
                if self.now != Some(i) {
                    // the preloaded next song took over without a gap
                    if let Some(q) = self.queue.as_mut()
                        && q.peek_next() == Some(i)
                    {
                        q.advance();
                    }
                    self.now = Some(i);
                    label = self.song_changed(i);
                }
                self.preload_next();
                label
            }
            EngineEvent::LoadFailed(path) => {
                let Some(i) = self.index_of(&path) else { return Task::none() };
                self.unplayable.insert(i);
                let Some(q) = self.queue.as_mut() else { return Task::none() };
                q.remove_unplayable(i);
                if self.now == Some(i) {
                    // the song itself failed: skip on to the next playable one
                    return match q.advance() {
                        Some(n) if n != i => self.load(n, 0.0, self.load_play),
                        _ => Task::none(),
                    };
                }
                self.preload_next(); // the preloaded one failed: line up the one after
                Task::none()
            }
            EngineEvent::Ended => Task::none(),
        }
    }

    /// Builds the song's label off the UI thread (the first one also pays for the system font scan).
    pub(super) fn label_for(&self, i: usize) -> Task<Message> {
        let t = &self.library.tracks[i];
        let colourway = self.settings.colourway;
        if self.labels.contains_key(&(t.path.clone(), colourway)) {
            return Task::none();
        }
        let (path, title, artist) = (t.path.clone(), t.title.clone(), t.artist.clone().unwrap_or_default());
        let cover = t.cover_key.as_ref().map(|k| self.paths.cache.join("covers").join(format!("{k}.png")));
        Task::perform(
            async move {
                let pal = colourway.palette();
                let px = record::label_px();
                let picture = match cover.and_then(|c| image::open(c).ok()) {
                    Some(c) => label::render_cover(&c.to_rgba8(), px),
                    None => label::render_printed(&title, Some(&artist), &pal, px),
                };
                Label {
                    title: label::fit_line(&title, 13.0, 600, TEXT_W),
                    artist: label::fit_line(&artist, 11.0, 500, TEXT_W),
                    image: record::handle(picture),
                    path,
                    colourway,
                }
            },
            Message::Label,
        )
    }

    /// Refreshes the library from disk in the background, then measures loudness for new songs.
    pub(super) fn rescan(&self) -> Task<Message> {
        let prev = Library::new(self.library.roots.clone(), self.library.tracks.clone(), self.library.folders.clone());
        let (roots, paths) = (self.settings.music_folders.clone(), self.paths.clone());
        Task::perform(
            async move {
                let lib = scan(&roots, Some(&prev), Some(&paths.cache.join("covers")));
                if let Err(e) = cache::save(&paths, &lib) {
                    eprintln!("spindle: can't save the library cache: {e}");
                }
                Parcel::new(lib)
            },
            Message::Scanned,
        )
    }

    /// Takes a fresh scan, keeping the playing song and its queue.
    pub(super) fn adopt(&mut self, lib: Library) -> Task<Message> {
        let now_path = self.now.map(|i| self.library.tracks[i].path.clone());
        self.library = lib;
        self.unplayable.clear();
        self.now = now_path.as_ref().and_then(|p| self.index_of(p));
        // the playlists' songs are library indices, which a scan renumbers
        self.reload_playlists();
        let resumed = match (now_path, self.now) {
            (_, Some(song)) => {
                let source = self.resume.source.clone();
                self.make_queue(song, source.as_ref());
                self.preload_next();
                Task::none()
            }
            (None, None) => Task::none(),
            // the playing song left the library (another music folder, or deleted): stop it rather than play on unseen
            (Some(_), None) => {
                self.send(Command::Pause);
                self.queue = None;
                Task::none()
            }
        };
        let resumed = Task::batch([resumed, self.fit_titles()]);
        if self.lib_folder.is_some_and(|f| f >= self.library.folders.len()) {
            self.lib_folder = None;
        }
        let q = std::mem::take(&mut self.query);
        let cursor = self.lib_cursor;
        self.set_query(q);
        self.lib_cursor = cursor;
        self.lib_move(0);
        if self.library.tracks.iter().all(|t| t.loudness.is_some()) {
            return resumed;
        }
        let mut lib = Library::new(self.library.roots.clone(), self.library.tracks.clone(), self.library.folders.clone());
        let paths = self.paths.clone();
        let analyse = Task::perform(
            async move {
                analyse_missing(&mut lib, |_, _| {});
                if let Err(e) = cache::save(&paths, &lib) {
                    eprintln!("spindle: can't save the library cache: {e}");
                }
                Parcel::new(lib)
            },
            Message::Analysed,
        );
        Task::batch([resumed, analyse])
    }

    /// Song titles and folder names cut to fit a pocket list row, made off the UI thread (the first pays for the font scan).
    pub(super) fn fit_titles(&self) -> Task<Message> {
        // bold, the widest a row's name is drawn, in the row less its padding and the length or count beside it:
        // a pocket list row, then a library row (less its sidebar and the playing marker) for a song or the
        // sidebar for a folder
        const POCKET_W: f32 = 128.0;
        const LIBRARY_W: f32 = 240.0;
        const SIDEBAR_W: f32 = 70.0;
        let names: Vec<(PathBuf, String, f32)> = self
            .library
            .tracks
            .iter()
            .map(|t| (t.path.clone(), t.title.clone(), LIBRARY_W))
            .chain(self.library.folders.iter().map(|f| (f.path.clone(), f.name.clone(), SIDEBAR_W)))
            .collect();
        if names.is_empty() {
            return Task::none();
        }
        Task::perform(
            async move {
                let fit = |n: &str, w| label::fit_line(n, 12.0, 700, w);
                Parcel::new(names.into_iter().map(|(p, n, w)| (p, (fit(&n, POCKET_W), fit(&n, w)))).collect())
            },
            Message::Fitted,
        )
    }

    /// Loudness measured in the background: future loads level with it; the playing song keeps its gain.
    pub(super) fn adopt_loudness(&mut self, lib: Library) {
        let measured: std::collections::HashMap<_, _> = lib.tracks.into_iter().map(|t| (t.path, t.loudness)).collect();
        for t in &mut self.library.tracks {
            if let Some(&l) = measured.get(&t.path) {
                t.loudness = l;
            }
        }
        self.preload_next();
    }

    /// Saves the volume, repeat and shuffle.
    pub(super) fn save_resume(&mut self) {
        self.last_save = Instant::now();
        self.resume.volume = self.volume;
        if let Err(e) = save(&self.paths.state.join("state.toml"), &self.resume) {
            eprintln!("spindle: can't save the resume state: {e}");
        }
    }

    /// A volume turned since the last save is saved, at most every SAVE_EVERY (repeat and shuffle save at once).
    pub(super) fn save_now_and_then(&mut self) {
        if self.volume != self.resume.volume && self.last_save.elapsed() >= SAVE_EVERY {
            self.save_resume();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{App, new_app};
    use crate::audio::engine::tests::{engine, fixture};
    use crate::config::{Paths, Repeat, ResumeState, Settings};
    use crate::mpris::MprisCmd;
    use crate::queue::Queue;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    /// A folder of copies of the 2 s test sine, scanned, played through a pretend sound card.
    fn app_with(name: &str, resume: impl FnOnce(&Path) -> ResumeState) -> (App, PathBuf) {
        let dir = std::env::temp_dir().join(format!("spindle-ui-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        let music = dir.join("music/Folder");
        std::fs::create_dir_all(&music).unwrap();
        for song in ["01.mp3", "02.mp3"] {
            std::fs::copy(fixture("sine440_2s.mp3"), music.join(song)).unwrap();
        }
        let paths = Paths { config: dir.join("config"), state: dir.join("state"), cache: dir.join("cache"), data: dir.join("data") };
        let settings = Settings { music_folders: vec![dir.join("music")], online_lyrics: false, ..Settings::default() };
        let library = crate::library::scan(&settings.music_folders, None, None);
        let (_, mpris_rx) = crossbeam_channel::unbounded();
        let app = new_app(paths, settings, resume(&music), library, Some(engine().0), None, mpris_rx);
        (app, music)
    }

    /// Hands the engine's events to the app, as the subscription does, until `done` (true) or `secs` pass (false).
    fn pump(app: &mut App, secs: f64, mut done: impl FnMut(&App) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < end {
            app.snap = app.engine.as_ref().map(|e| e.snapshot());
            if done(app) {
                return true;
            }
            if let Ok(ev) = app.engine.as_ref().unwrap().events.recv_timeout(Duration::from_millis(5)) {
                let _ = app.on_engine(ev);
            }
        }
        false
    }

    #[test]
    fn leaving_a_search_goes_back_to_the_row_you_were_on() {
        let (mut app, music) = app_with("search-back", |m| ResumeState { track: Some(m.join("02.mp3")), ..ResumeState::default() });
        let _ = app.resume_playback();
        app.expanded = true;
        app.show_playing();
        let was = app.lib_cursor;
        assert_eq!(app.lib_entry(was.sel), Some(app.index_of(&music.join("02.mp3"))), "on the playing song");
        app.set_query("0".into());
        assert_eq!(app.lib_cursor.sel, 0, "results start at the top");
        let _ = app.act(super::super::keys::Action::Back);
        assert!(app.query.is_empty());
        assert_eq!(app.lib_cursor, was, "back where it was");
        app.set_query("0".into());
        app.set_query(String::new());
        assert_eq!(app.lib_cursor, was, "and the same when the search is typed away");
        app.show_folder(0);
        assert_eq!(app.lib_cursor.sel, 0, "another folder starts at its top");
    }

    #[test]
    fn music_folders_are_added_once_and_removed_after_asking() {
        use super::super::{Message, PocketScreen, keys::Action, ask::{Asking, Question}, settings::Row, update, wheel::WheelButton};
        let (mut app, music) = app_with("folders", |_| ResumeState::default());
        let first = app.settings.music_folders[0].clone();
        let other = first.parent().unwrap().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let _ = update(&mut app, Message::FolderPicked(Some(other.clone()), false));
        let _ = update(&mut app, Message::FolderPicked(Some(other.clone()), false));
        assert_eq!(app.settings.music_folders, [first.clone(), other.clone()], "picked twice, added once");
        assert_eq!(app.setting_value(Row::MusicFolder), "2 folders");
        assert!(std::fs::read_to_string(app.paths.config.join("config.toml")).unwrap().contains("other"), "saved");

        app.screen = PocketScreen::Settings;
        app.set_sel(super::super::settings::ROWS.iter().position(|&r| r == Row::MusicFolder).unwrap());
        let _ = app.act(Action::Select); // Settings › Music folders
        assert_eq!(app.screen, PocketScreen::MusicFolders);
        app.set_sel(1);
        let _ = app.act(Action::Select);
        assert_eq!(app.asking, Some(Asking { what: Question::RemoveFolder(1), yes: false }), "selecting a folder only asks, Keep first");
        let _ = app.act(Action::Select);
        assert_eq!((app.settings.music_folders.len(), app.asking), (2, None), "Enter on Keep keeps it");
        let _ = app.act(Action::Select);
        let _ = app.act(Action::Back);
        assert_eq!((app.settings.music_folders.len(), app.asking, app.screen), (2, None, PocketScreen::MusicFolders), "Back keeps it, and stays");
        let _ = app.act(Action::Select);
        let _ = update(&mut app, Message::Wheel(-1));
        assert_eq!(app.asking.map(|q| q.yes), Some(true), "the wheel turns to Remove");
        let _ = update(&mut app, Message::Wheel(1));
        assert_eq!(app.asking.map(|q| q.yes), Some(false), "and back to Keep");
        let _ = app.act(Action::SeekBack5);
        assert_eq!(app.asking.map(|q| q.yes), Some(true), "← picks Remove");
        let _ = app.press(WheelButton::Centre);
        assert_eq!((app.settings.music_folders.clone(), app.asking), (vec![first.clone()], None), "the centre button answers");

        app.set_sel(2); // after "+ Add folder": type a path
        let _ = app.act(Action::Select);
        assert!(app.root_input.is_some());
        let _ = update(&mut app, Message::RootTyped(other.display().to_string()));
        let _ = update(&mut app, Message::RootSubmitted);
        assert_eq!((app.settings.music_folders.len(), app.root_input.as_ref()), (2, None), "a typed folder is added too");
        app.set_sel(1);
        let _ = app.act(Action::Select);
        let _ = update(&mut app, Message::Answer(true));
        assert_eq!(app.settings.music_folders, [first.clone()], "clicking Remove removes it");
        let _ = music;
    }

    #[test]
    fn deleting_a_playlist_asks_in_a_card_first() {
        use super::super::{Message, PocketScreen, ask::{Asking, Question}, keys::Action, update, wheel::WheelButton};
        let (mut app, music) = app_with("delete-playlist", |_| ResumeState::default());
        for name in ["chill", "road"] {
            crate::playlist::create(&app.playlist_dir(), name).unwrap();
        }
        app.reload_playlists();
        let names = |app: &App| app.playlists.iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        app.screen = PocketScreen::Playlist(0);
        let _ = app.act(Action::DeletePlaylist);
        assert_eq!(app.asking, Some(Asking { what: Question::DeletePlaylist(0), yes: false }), "Shift+Delete asks, Keep first");
        let _ = app.act(Action::Select);
        assert_eq!((names(&app).len(), app.asking), (2, None), "Enter on Keep keeps it");
        let _ = app.act(Action::DeletePlaylist);
        let _ = app.act(Action::Remove);
        assert!(app.asking.is_some(), "other keys wait for the answer");
        let _ = app.press(WheelButton::Menu);
        assert_eq!((names(&app).len(), app.asking, app.screen), (2, None, PocketScreen::Playlist(0)), "≡ keeps it");
        let _ = app.act(Action::DeletePlaylist);
        let _ = update(&mut app, Message::Wheel(-1));
        let _ = app.press(WheelButton::Centre);
        assert_eq!((names(&app), app.asking, app.now), (vec!["road".to_string()], None, None), "the centre button deletes it and plays nothing");
        app.screen = PocketScreen::Playlist(0);
        let _ = app.act(Action::DeletePlaylist);
        let _ = update(&mut app, Message::Answer(true));
        assert!(names(&app).is_empty(), "clicking Delete deletes it");
        let _ = music;
    }

    #[test]
    fn a_picture_is_chosen_and_set_with_the_wheel() {
        use super::super::{Message, PocketScreen, keys::Action, picture, settings::{ROWS, Row}, update, wheel::WheelButton};
        let (mut app, music) = app_with("picture", |_| ResumeState::default());
        let art = music.parent().unwrap().parent().unwrap().join("art.png");
        image::RgbaImage::from_pixel(40, 20, image::Rgba([200, 40, 40, 255])).save(&art).unwrap();
        let knobs = |app: &App| app.settings.picture.as_ref().map(|p| (p.zoom, p.tilt, p.x, p.y));

        app.screen = PocketScreen::Settings;
        app.set_sel(ROWS.iter().position(|&r| r == Row::Picture).unwrap());
        let _ = app.act(Action::Select);
        assert_eq!((app.screen, app.setting_value(Row::Picture)), (PocketScreen::Picture, "None".to_string()));
        app.set_sel(1); // "Type a path"
        let _ = app.act(Action::Select);
        let _ = update(&mut app, Message::RootTyped(music.display().to_string()));
        let _ = update(&mut app, Message::RootSubmitted);
        assert!(app.root_error.as_deref().is_some_and(|e| e.ends_with("isn't a picture.")), "a folder isn't taken: {:?}", app.root_error);
        let _ = update(&mut app, Message::RootTyped(art.display().to_string()));
        let _ = update(&mut app, Message::RootSubmitted);
        assert!(app.root_input.is_none());
        let _ = update(&mut app, Message::PictureLoaded(art.clone(), picture::load(&art)));
        assert_eq!((app.setting_value(Row::Picture), knobs(&app), app.skin.is_some()), ("art.png".to_string(), Some((100, 0, 50, 50)), true));

        app.set_sel(2); // Zoom
        let _ = app.act(Action::Select);
        assert!(app.adjusting, "selecting a knob turns it with the wheel");
        let _ = update(&mut app, Message::Wheel(3));
        let _ = app.act(Action::SeekBack5);
        assert_eq!(knobs(&app), Some((104, 0, 50, 50)), "the wheel and ← turn the zoom");
        let _ = app.press(WheelButton::Centre);
        let _ = update(&mut app, Message::Wheel(1));
        assert_eq!((app.adjusting, knobs(&app), app.cursor().sel), (false, Some((104, 0, 50, 50)), 3), "the centre button lets go; the wheel moves in the list again");
        let _ = app.act(Action::Select); // Tilt
        let _ = update(&mut app, Message::Wheel(-400));
        let _ = app.act(Action::Back);
        assert_eq!((knobs(&app), app.adjusting, app.screen), (Some((104, -180, 50, 50)), false, PocketScreen::Picture), "tilt stops at -180°; Back lets go and stays");
        app.set_sel(4); // Left–right
        let _ = app.act(Action::Select);
        let _ = app.act(Action::Up);
        let _ = update(&mut app, Message::Wheel(90));
        let _ = app.press(WheelButton::Menu);
        assert_eq!(knobs(&app), Some((104, -180, 100, 50)), "it stops at 100%");
        let saved = crate::config::load::<crate::config::Settings>(&app.paths.config.join("config.toml"));
        assert_eq!(saved.picture, app.settings.picture, "saved as it turns");

        app.set_sel(6); // Remove picture
        let _ = app.act(Action::Select);
        assert_eq!((app.settings.picture.clone(), app.skin.is_some(), app.setting_value(Row::Picture)), (None, false, "None".to_string()));
    }

    #[test]
    fn repeat_cycles_from_r_the_icon_and_a_held_centre() {
        use super::super::{Flash, Message, PocketScreen, keys::Action, update, wheel::WheelButton};
        let (mut app, music) = app_with("repeat", |_| ResumeState::default());
        let saved = |app: &App| crate::config::load::<ResumeState>(&app.paths.state.join("state.toml")).repeat;
        let _ = update(&mut app, Message::Key(Action::Repeat)); // r, and a click on the icon
        assert_eq!((app.resume.repeat, saved(&app)), (Repeat::All, Repeat::All), "saved at once");
        assert_eq!(app.flash.map(|f| f.1), Some(Flash::Repeat), "and shown for a moment");
        app.screen = PocketScreen::NowPlaying;
        let _ = app.hold(WheelButton::Centre);
        assert_eq!(app.resume.repeat, Repeat::One, "a held centre button on the now-playing screen");
        app.screen = PocketScreen::Settings;
        let _ = app.hold(WheelButton::Centre);
        assert_eq!(app.resume.repeat, Repeat::One, "not in lists");
        app.expanded = true;
        let _ = update(&mut app, Message::Key(Action::Repeat));
        assert_eq!(app.resume.repeat, Repeat::Off, "r works with the library open too");
        let _ = music;
    }

    #[test]
    fn the_state_file_is_written_only_when_the_volume_changed() {
        let (mut app, music) = app_with("save-volume", |m| ResumeState { track: Some(m.join("01.mp3")), ..ResumeState::default() });
        let file = app.paths.state.join("state.toml");
        let _ = app.resume_playback();
        let _ = app.play_pause();
        assert!(pump(&mut app, 2.0, App::playing));
        app.last_save -= super::SAVE_EVERY * 2;
        app.save_now_and_then();
        assert!(!file.exists(), "playing on its own writes nothing");
        app.change_volume(-0.1);
        app.save_now_and_then();
        assert!((crate::config::load::<ResumeState>(&file).volume - app.volume).abs() < 1e-6, "a new volume is saved");
        let _ = music;
    }

    #[test]
    fn a_dead_song_on_resume_stays_paused() {
        let (mut app, music) = app_with("dead-resume", |m| ResumeState { track: Some(m.join("01.mp3")), ..ResumeState::default() });
        std::fs::remove_file(music.join("01.mp3")).unwrap(); // deleted since the last scan
        let _ = app.resume_playback();
        let second = app.index_of(&music.join("02.mp3"));
        assert!(pump(&mut app, 2.0, |a| a.now == second), "moves on to the next song");
        assert!(pump(&mut app, 2.0, |a| a.snap.is_some_and(|s| s.duration_secs > 1.0)), "and loads it");
        assert!(!pump(&mut app, 0.5, App::playing), "without starting to play: the user hadn't pressed play");
    }

    #[test]
    fn play_after_the_queue_ended_starts_it_again() {
        let (mut app, music) = app_with("ended", |m| ResumeState { track: Some(m.join("02.mp3")), position_secs: 1.6, ..ResumeState::default() });
        let _ = app.resume_playback();
        assert!(pump(&mut app, 2.0, |a| a.snap.is_some_and(|s| s.duration_secs > 1.0)));
        let _ = app.play_pause();
        assert!(pump(&mut app, 3.0, |a| a.snap.is_some_and(|s| !s.playing && s.pos_secs > 1.9)), "the last song plays out");
        let _ = app.play_pause();
        assert!(pump(&mut app, 1.0, App::playing), "Play starts the queue again");
        assert_eq!(app.now, app.index_of(&music.join("01.mp3")), "from its first song");
    }

    #[test]
    fn shell_widget_shuffle_and_loop_change_the_queue() {
        let (mut app, music) = app_with("widget-order", |m| ResumeState { track: Some(m.join("02.mp3")), ..ResumeState::default() });
        let _ = app.resume_playback();
        assert_eq!(app.queue.as_ref().and_then(Queue::peek_next), None, "Repeat off: nothing after the last song");
        let _ = app.on_mpris(MprisCmd::SetRepeat(Repeat::All));
        assert_eq!(app.resume.repeat, Repeat::All);
        assert_eq!(app.queue.as_ref().and_then(Queue::peek_next), app.index_of(&music.join("01.mp3")), "the queue wraps now");
        let _ = app.on_mpris(MprisCmd::SetShuffle(true));
        assert!(app.resume.shuffle);
    }

    #[test]
    fn play_at_a_saved_end_starts_again() {
        // closed after the queue ended: the saved place is the end of the last song
        let (mut app, _) = app_with("saved-end", |m| ResumeState { track: Some(m.join("02.mp3")), position_secs: 2.0, ..ResumeState::default() });
        let _ = app.resume_playback();
        assert!(pump(&mut app, 2.0, |a| a.snap.is_some_and(|s| s.duration_secs > 1.0)));
        let _ = app.play_pause();
        assert!(pump(&mut app, 1.0, App::playing), "the first press of Play plays");
    }
}
