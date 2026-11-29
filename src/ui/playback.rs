//! The player's glue: the library and its background refresh, the queue, loading songs into the engine, engine
//! events, resume state, and the labels' background rendering.
use super::{App, Message, label, record};
use crate::audio::engine::{Command, EngineEvent};
use crate::config::{QueueSource, save};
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

    /// On launch: the song, place and queue from last time, loaded paused.
    pub(super) fn resume_playback(&mut self) -> Task<Message> {
        let Some(song) = self.resume.track.clone().and_then(|p| self.index_of(&p)) else { return Task::none() };
        let source = self.resume.source.clone();
        self.make_queue(song, source.as_ref());
        self.load(song, self.resume.position_secs, false)
    }

    pub(super) fn play_pause(&mut self) -> Task<Message> {
        if self.now.is_none() {
            // nothing loaded yet: start the library from the top
            return match self.library.folders.first().and_then(|f| f.tracks.first().copied()) {
                Some(first) => self.play(first, None),
                None => Task::none(),
            };
        }
        self.send(if self.playing() { Command::Pause } else { Command::Play });
        self.busy();
        Task::none()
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
        if let Some(m) = &self.mpris {
            m.seeked(to);
        }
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
                        Some(n) if n != i => self.load(n, 0.0, true),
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
        let prev = Library::new(self.library.root.clone(), self.library.tracks.clone(), self.library.folders.clone());
        let (root, paths) = (self.settings.music_root.clone(), self.paths.clone());
        Task::perform(
            async move {
                let lib = scan(&root, Some(&prev), Some(&paths.cache.join("covers")));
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
            // nothing loaded yet (no cache at launch): resume now that the songs are known
            (None, None) => self.resume_playback(),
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
        let mut lib = Library::new(self.library.root.clone(), self.library.tracks.clone(), self.library.folders.clone());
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
        // a pocket list row, and a library row (less its sidebar and the playing marker)
        const POCKET_W: f32 = 128.0;
        const LIBRARY_W: f32 = 240.0;
        let names: Vec<(PathBuf, String)> = self
            .library
            .tracks
            .iter()
            .map(|t| (t.path.clone(), t.title.clone()))
            .chain(self.library.folders.iter().map(|f| (f.path.clone(), f.name.clone())))
            .collect();
        if names.is_empty() {
            return Task::none();
        }
        Task::perform(
            async move {
                let fit = |n: &str, w| label::fit_line(n, 12.0, 700, w);
                Parcel::new(names.into_iter().map(|(p, n)| (p, (fit(&n, POCKET_W), fit(&n, LIBRARY_W)))).collect())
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

    pub(super) fn save_resume(&mut self) {
        self.last_save = Instant::now();
        self.resume.track = self.now.map(|i| self.library.tracks[i].path.clone());
        if let Some(s) = self.snap.filter(|s| s.serial > 0) {
            self.resume.position_secs = s.pos_secs;
        }
        self.resume.volume = self.volume;
        if let Err(e) = save(&self.paths.state.join("state.toml"), &self.resume) {
            eprintln!("spindle: can't save the resume state: {e}");
        }
    }

    pub(super) fn save_now_and_then(&mut self) {
        if self.playing() && self.last_save.elapsed() >= SAVE_EVERY {
            self.save_resume();
        }
    }
}
