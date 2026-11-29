//! The window: an iced application drawing the aluminium body, the record, the screen and the wheel.
mod ask;
mod picture;
pub mod body;
mod cut;
mod draw;
mod drawer;
mod ime;
pub mod geometry;
pub mod keys;
pub mod label;
pub mod library_view;
pub mod nowplaying;
mod playback;
mod playlists;
pub mod pocket;
pub mod record;
pub mod settings;
pub mod vis;
pub mod wheel;

use crate::audio::engine::{Command, Engine, EngineEvent, Snapshot};
use crate::config::{Paths, Repeat, ResumeState, Settings, load};
use crate::hypr;
use crate::mpris::{MprisCmd, MprisHandle, PositionReport};
use crate::library::{Library, cache};
use crate::queue::Queue;
use iced::futures::channel::mpsc;
use iced::widget::{canvas, stack};
use iced::{Color, Element, Font, Length, Size, Subscription, Task, event, font, keyboard, window};
use keys::Action;
use playback::{Label, Parcel};
use pocket::{ListCursor, PocketScreen};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use wheel::WheelButton;

pub struct App {
    paths: Paths,
    settings: Settings,
    resume: ResumeState,
    library: Library,
    screen: PocketScreen,
    /// Each list's selection, kept while you go in and out.
    cursors: HashMap<PocketScreen, ListCursor>,
    /// Song and folder names cut with "…" to fit a pocket list row and a library row, by path (made in the background).
    fitted: HashMap<PathBuf, (String, String)>,
    scanning: bool,
    /// The music folder typed by hand, when no folder chooser could open; and what was wrong with the last try.
    root_input: Option<String>,
    root_error: Option<String>,
    /// The library screen is wanted; the drawer slides toward it.
    expanded: bool,
    drawer: drawer::Drawer,
    /// The window's width as it was last laid out.
    win_w: f32,
    /// How far open the body was last drawn while sliding.
    drawn: std::cell::Cell<f32>,
    /// How far the window moved left to fit the library on its monitor, to move back when it closes.
    shifted: i32,
    /// Focus the search field once the library screen is up.
    focus_search: bool,
    /// The library screen: the folder picked in its sidebar, the search, its results and selection.
    lib_folder: Option<usize>,
    query: String,
    results: Vec<usize>,
    lib_cursor: ListCursor,
    /// Where the cursor was when a search began, to go back to when it's left.
    browsing: ListCursor,
    /// When the pocket screen last changed level, and which way (see `pocket::push_dir`).
    pushed: Option<(Instant, f32)>,
    lib_scroll_px: f32,
    /// The playlists (sorted by name) and their songs' library indices (None: the file isn't in the library).
    playlists: Vec<crate::playlist::Playlist>,
    playlist_songs: Vec<Vec<Option<usize>>>,
    /// The playlist the library screen shows instead of a folder.
    lib_playlist: Option<usize>,
    naming: Option<playlists::Naming>,
    /// Where the "Add to playlist" list goes back to.
    picker_from: PocketScreen,
    /// Shift+Delete asked to delete this playlist: Enter confirms, anything else keeps it.
    /// Selecting a music folder asked to remove it: selecting again does, Back keeps it.
    /// A question in a card (remove a folder, delete a playlist), waiting for its answer.
    asking: Option<ask::Asking>,
    /// The picture on the pocket's face, read and ready to draw.
    skin: Option<picture::Loaded>,
    /// The last picture chosen couldn't be read.
    picture_failed: bool,
    /// A knob on the Picture screen has the wheel.
    adjusting: bool,
    /// None when no audio output could be opened: the player still opens, silent.
    engine: Option<Engine>,
    /// The engine's state, read at every message.
    snap: Option<Snapshot>,
    queue: Option<Queue>,
    /// The library track loaded in the engine.
    now: Option<usize>,
    /// Tracks that failed to open.
    unplayable: HashSet<usize>,
    volume: f32,
    muted: bool,
    pictures: record::Pictures,
    /// The label shown while a song's own is being made, or when nothing is loaded.
    blank: iced::widget::image::Handle,
    labels: HashMap<(PathBuf, crate::palette::Colourway), Label>,
    /// While the record is held: whether it was playing when the hand landed.
    held_while_playing: Option<bool>,
    hold: Option<nowplaying::Hold>,
    /// The playing song's lyrics: None while looking, then (its path, the lyrics or None when there are none).
    lyrics: Option<(PathBuf, Option<crate::lyrics::Lyrics>)>,
    /// The library screen shows the lyrics instead of the songs (`l`).
    show_lyrics: bool,
    /// The lyric lines cut to fit the pocket screen.
    lyric_fitted: Vec<String>,
    /// The media player on the session bus, its controls, and what it was last told.
    mpris: Option<MprisHandle>,
    mpris_rx: crossbeam_channel::Receiver<MprisCmd>,
    mpris_playing: Option<bool>,
    mpris_order: Option<(bool, Repeat)>,
    /// The position last told, and when.
    mpris_pos: Option<f64>,
    /// Ticks while anything moves: a window on another workspace gets no frames, and the media player still needs
    /// to hear about pauses and positions.
    ticks: crossbeam_channel::Receiver<Instant>,
    mpris_pos_at: Instant,
    /// Counts songs started, for MPRIS track ids.
    track_serial: u64,
    /// Whether the last song asked to load was to play: a song that fails to load hands this on to the next one.
    load_play: bool,
    /// `--perf`: frame timings, and the signal that the time is up.
    frames: crate::perf::Frames,
    perf_done: Option<crossbeam_channel::Receiver<()>>,
    spectrum: vis::Spectrum,
    bands: [f32; vis::BANDS],
    /// The volume or the repeat mode, shown on the now-playing screen for a moment after it changes.
    flash: Option<(Instant, Flash)>,
    busy_until: Instant,
    last_save: Instant,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// A press on bare aluminium: let the compositor move the window.
    Drag,
    /// Notches turned, clockwise positive.
    Wheel(i32),
    WheelPress(WheelButton),
    /// A wheel button held down: once after 350 ms, then every 150 ms.
    WheelHold(WheelButton),
    /// A hand on the record, holding it at this position (seconds).
    Grab(f64),
    /// The hand let go, moving at this speed (1.0 = normal playback).
    Release(f64),
    /// The progress bar was clicked or dragged to this position (seconds).
    Seek(f64),
    Key(Action),
    Engine(EngineEvent),
    Label(Label),
    Scanned(Parcel<Library>),
    Analysed(Parcel<Library>),
    /// A list row clicked.
    Pick(usize),
    Fitted(Parcel<HashMap<PathBuf, (String, String)>>),
    /// The folder chooser closed: the folder, and whether it closed too quickly to have been shown.
    FolderPicked(Option<PathBuf>, bool),
    /// The picture chooser's answer, as for folders.
    PicturePicked(Option<PathBuf>, bool),
    PictureLoaded(PathBuf, Result<picture::Loaded, String>),
    /// The card's answer: do it (true), or keep things as they are.
    Answer(bool),
    RootTyped(String),
    RootSubmitted,
    /// The library search changed.
    Query(String),
    LibPick(usize),
    LibPlay(usize),
    /// Pixels scrolled over the library list, down positive.
    LibScroll(f32),
    LibFolder(usize),
    LibPlaylist(usize),
    /// A control from the bar, the lock screen or a media key.
    Mpris(MprisCmd),
    /// A song's lyrics were looked up, and their lines fitted to the pocket screen.
    Lyrics(PathBuf, crate::lyrics::Found, Vec<String>),
    /// A right-click on a row of the pocket list or of the library: add its song to a playlist.
    RightPick(usize),
    LibRightPick(usize),
    NewPlaylist,
    NameTyped(String),
    NameSubmitted,
    Resized(Size),
    /// A frame while something moves.
    Frame,
    /// A tick while something moves, which comes even when the window isn't drawn.
    Tick,
    /// `--perf`'s time is up: print the measurements.
    PerfDone,
    Quit,
}

const FAMILY: &str = "Barlow Semi Condensed";
/// The bundled type, for iced and for the labels' own text setting.
const FONTS: [&[u8]; 4] = [
    include_bytes!("../../assets/fonts/BarlowSemiCondensed-Regular.ttf"),
    include_bytes!("../../assets/fonts/BarlowSemiCondensed-Medium.ttf"),
    include_bytes!("../../assets/fonts/BarlowSemiCondensed-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/BarlowSemiCondensed-Bold.ttf"),
];
/// How long the volume or the repeat mode shows after it changes.
const FLASH_SHOWN: Duration = Duration::from_millis(1200);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flash {
    Volume,
    Repeat,
}

pub fn run() -> iced::Result {
    let (w, h) = geometry::pocket_window(); // a launch starts with the library closed
    let (pw, ph) = geometry::screen_px((w, h));
    // the user's float-new-windows rule sizes every new window: take our size back once we're mapped, then stay
    // floating for good
    std::thread::spawn(move || {
        if let Err(e) = hypr::fit_when_mapped(pw, ph, geometry::radius_px()) {
            eprintln!("spindle: can't size the window: {e}");
            return;
        }
        if let Some(Err(e)) = hypr::own_address().map(|a| hypr::keep_floating(&a)) {
            eprintln!("spindle: can't keep the window floating: {e}");
        }
    });
    iced::application(boot, update, view)
        .title("Spindle")
        .antialiasing(true)
        .scale_factor(|_| geometry::SCALE)
        .window(window::Settings {
            size: Size::new(w, h),
            transparent: true,
            decorations: false,
            // a non-resizable window can't grow when the library opens (Task 1 spike)
            resizable: true,
            // closing saves where playback was first
            exit_on_close_request: false,
            platform_specific: window::settings::PlatformSpecific { application_id: "spindle".into(), ..Default::default() },
            ..Default::default()
        })
        .font(FONTS[0])
        .font(FONTS[1])
        .font(FONTS[2])
        .font(FONTS[3])
        .default_font(Font { family: font::Family::Name(FAMILY), weight: font::Weight::Medium, ..Font::DEFAULT })
        .style(|_, _| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: crate::palette::SCREEN_TEXT })
        .subscription(subscription)
        .run()
}

fn boot() -> (App, Task<Message>) {
    let paths = Paths::new();
    let settings: Settings = load(&paths.config.join("config.toml"));
    let resume: ResumeState = load(&paths.state.join("state.toml"));
    // the cached library shows at once; a rescan follows in the background
    let library = cache::load(&paths)
        .filter(|l| l.roots == settings.music_folders)
        .unwrap_or_else(|| Library::new(settings.music_folders.clone(), Vec::new(), Vec::new()));
    let engine = Engine::start().inspect_err(|e| eprintln!("spindle: no audio output: {e}")).ok();
    let (mpris_tx, mpris_rx) = crossbeam_channel::unbounded();
    let mut app = new_app(paths, settings, resume, library, engine, Some(crate::mpris::spawn(mpris_tx)), mpris_rx);
    app.send(Command::Fx { vinyl: app.settings.vinyl_audio, crackle: app.settings.crackle, clicks: app.settings.clicks });
    app.send(Command::Volume(app.volume));
    app.reload_playlists();
    let fit = app.fit_titles();
    let scan = app.rescan();
    let picture = app.settings.picture.as_ref().map_or_else(Task::none, |p| picture::load_task(p.path.clone()));
    (app, Task::batch([fit, scan, picture]))
}

/// The app as it starts, before it has told the engine anything.
fn new_app(
    paths: Paths,
    settings: Settings,
    resume: ResumeState,
    library: Library,
    engine: Option<Engine>,
    mpris: Option<MprisHandle>,
    mpris_rx: crossbeam_channel::Receiver<MprisCmd>,
) -> App {
    let blank = record::handle(label::render_printed("", None, &settings.colourway.palette(), record::label_px()));
    App {
        paths,
        volume: resume.volume,
        library,
        screen: PocketScreen::NowPlaying,
        cursors: HashMap::new(),
        fitted: HashMap::new(),
        scanning: true,
        root_input: None,
        root_error: None,
        expanded: resume.expanded,
        drawer: drawer::Drawer::default(),
        win_w: geometry::window(resume.expanded).0,
        drawn: std::cell::Cell::new(0.0),
        shifted: 0,
        focus_search: false,
        lib_folder: None,
        query: String::new(),
        results: Vec::new(),
        lib_cursor: ListCursor::default(),
        browsing: ListCursor::default(),
        pushed: None,
        lib_scroll_px: 0.0,
        playlists: Vec::new(),
        playlist_songs: Vec::new(),
        lib_playlist: None,
        naming: None,
        picker_from: PocketScreen::NowPlaying,
        asking: None,
        skin: None,
        picture_failed: false,
        adjusting: false,
        engine,
        snap: None,
        queue: None,
        now: None,
        unplayable: HashSet::new(),
        muted: false,
        pictures: record::Pictures::new(),
        blank,
        labels: HashMap::new(),
        held_while_playing: None,
        hold: None,
        lyrics: None,
        show_lyrics: false,
        lyric_fitted: Vec::new(),
        mpris,
        mpris_rx,
        mpris_playing: None,
        mpris_order: None,
        mpris_pos: None,
        ticks: crossbeam_channel::tick(Duration::from_millis(200)),
        mpris_pos_at: Instant::now(),
        track_serial: 0,
        load_play: false,
        frames: crate::perf::Frames::default(),
        perf_done: crate::perf::PERF_SECS.get().map(|&secs| {
            let (tx, rx) = crossbeam_channel::bounded(1);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs_f64(secs));
                let _ = tx.send(());
            });
            rx
        }),
        spectrum: vis::Spectrum::new(crate::audio::output::RATE),
        bands: [0.0; vis::BANDS],
        flash: None,
        busy_until: Instant::now(),
        last_save: Instant::now(),
        settings,
        resume,
    }
}

impl App {
    fn change_volume(&mut self, by: f32) {
        // in 2 % steps
        self.volume = ((self.volume + by) * 50.0).round().clamp(0.0, 50.0) / 50.0;
        self.send(Command::Volume(self.volume));
        self.flash = Some((Instant::now(), Flash::Volume));
    }

    /// r, the repeat icon or a held centre button: Off → All → One, with the wheel's click, saved and shown for a moment.
    pub(super) fn cycle_repeat(&mut self) {
        self.send(Command::Tick); // silent when Click sounds is off
        self.set_order(self.resume.shuffle, settings::next_repeat(self.resume.repeat));
        self.flash = Some((Instant::now(), Flash::Repeat));
    }

    /// Opens or closes the library: the window grows to the right first, or shrinks once the body has slid in
    /// (see `drawer`), so the pocket player never moves.
    fn toggle_expand(&mut self) -> Task<Message> {
        self.expanded = !self.expanded;
        self.resume.expanded = self.expanded;
        if self.expanded {
            self.screen = PocketScreen::NowPlaying;
            self.show_playing();
        }
        self.drawer.turn(Instant::now(), self.expanded); // the frames resize the window with it
        Task::none()
    }

    /// Asks Hyprland and iced for a window `w` wide, keeping its top-left corner where the monitor has room (see
    /// `hypr::regrow`).
    fn size_window(&mut self, w: f32) -> Task<Message> {
        let h = geometry::pocket_window().1;
        let (pw, ph) = geometry::screen_px((w, h));
        match hypr::regrow(pw, ph, self.shifted) {
            Ok(moved) => self.shifted += moved,
            Err(e) => eprintln!("spindle: can't resize the window: {e}"),
        }
        window::latest().and_then(move |id| window::resize(id, Size::new(w, h)))
    }

    /// Whether the library's list takes the wheel and the arrow keys: it's open, and no list on the pocket screen
    /// ("Add to playlist") has asked for them.
    fn lib_has_keys(&self) -> bool {
        self.expanded && !matches!(self.screen, PocketScreen::AddTo(_))
    }

    fn act(&mut self, a: Action) -> Task<Message> {
        let lib = self.lib_has_keys();
        if self.naming.is_some() && a == Action::Back {
            self.naming = None;
            return Task::none();
        }
        if let Some(done) = self.ask_key(a).or_else(|| self.adjust_key(a)) {
            return done;
        }
        match a {
            Action::AddToPlaylist => {
                if let Some(song) = self.song_to_add() {
                    self.open_picker(song);
                }
                return Task::none();
            }
            Action::MoveUp => self.move_entry(-1),
            Action::MoveDown => self.move_entry(1),
            Action::Remove => self.remove_entry(),
            Action::Rename => {
                if let Some((p, _)) = self.current_playlist() {
                    return self.start_naming(Some(p), None);
                }
            }
            Action::DeletePlaylist => {
                if let Some((p, _)) = self.current_playlist() {
                    self.ask(ask::Question::DeletePlaylist(p));
                }
            }
            _ => {}
        }
        match a {
            Action::ToggleExpand => return self.toggle_expand(),
            Action::Lyrics => {
                self.show_lyrics = !self.show_lyrics || !self.expanded;
                if self.show_lyrics && !self.expanded {
                    return self.toggle_expand();
                }
            }
            Action::Up | Action::Down | Action::Select if lib && self.show_lyrics => {}
            Action::Back if lib && self.show_lyrics => self.show_lyrics = false,
            Action::Search if lib => {
                self.show_lyrics = false;
                return iced::widget::operation::focus(library_view::SEARCH);
            }
            Action::Search => {
                self.focus_search = true;
                return self.toggle_expand();
            }
            // with the library open, the wheel's keys work its list; Back leaves the search, then the library
            Action::Up if lib => self.lib_move(-1),
            Action::Down if lib => self.lib_move(1),
            Action::Select if lib => return self.lib_play(self.lib_cursor.sel),
            Action::Back if lib && !self.query.is_empty() => self.set_query(String::new()),
            Action::Back if lib => return self.toggle_expand(),
            Action::PlayPause => return self.play_pause(),
            Action::Select if self.screen == PocketScreen::NowPlaying => {
                if !self.playing() {
                    return self.play_pause();
                }
            }
            Action::Select => return self.select(),
            Action::Back => self.back(),
            Action::Up if self.screen != PocketScreen::NowPlaying && self.root_input.is_none() => self.move_cursor(-1),
            Action::Down if self.screen != PocketScreen::NowPlaying && self.root_input.is_none() => self.move_cursor(1),
            Action::SeekBack5 => return self.seek(self.pos_secs() - 5.0),
            Action::SeekFwd5 => return self.seek(self.pos_secs() + 5.0),
            Action::VolUp => self.change_volume(0.04),
            Action::VolDown => self.change_volume(-0.04),
            Action::Mute => {
                self.muted = !self.muted;
                self.send(Command::Mute(self.muted));
                self.flash = Some((Instant::now(), Flash::Volume));
            }
            Action::Repeat => self.cycle_repeat(),
            _ => {}
        }
        Task::none()
    }

    fn press(&mut self, b: WheelButton) -> Task<Message> {
        self.send(Command::Clack);
        if let Some(q) = self.asking {
            match b {
                WheelButton::Centre => return self.answer(q.yes),
                WheelButton::Menu => return self.answer(false),
                _ => {}
            }
        }
        if self.adjusting && matches!(b, WheelButton::Centre | WheelButton::Menu) {
            self.adjusting = false;
            return Task::none();
        }
        match b {
            WheelButton::PlayPause => self.play_pause(),
            WheelButton::Centre if self.lib_has_keys() => self.act(Action::Select),
            WheelButton::Centre => self.select(),
            WheelButton::Menu if self.lib_has_keys() => self.act(Action::Back),
            WheelButton::Next => self.next(),
            WheelButton::Prev => self.prev(),
            WheelButton::Menu => {
                self.back();
                Task::none()
            }
        }
    }

    /// ⏮ / ⏭ held: seek 5 s per repeat, rising to 30 s over 2 s.
    fn hold(&mut self, b: WheelButton) -> Task<Message> {
        if b == WheelButton::Centre && self.screen == PocketScreen::NowPlaying {
            self.cycle_repeat();
        }
        if !matches!(b, WheelButton::Next | WheelButton::Prev) {
            return Task::none();
        }
        let h = nowplaying::Hold::next(self.hold, b, self.now, self.pos_secs(), Instant::now());
        self.hold = Some(h);
        self.seek(h.target)
    }

    /// Feeds the music played since the last frame to the visualizer.
    fn drain_vis(&mut self) {
        if !self.settings.visualizer {
            return;
        }
        let Some(e) = &self.engine else { return };
        let Ok(mut tap) = e.vis.lock() else { return };
        let n = tap.slots();
        if n == 0 {
            return;
        }
        if let Ok(chunk) = tap.read_chunk(n) {
            let (a, b) = chunk.as_slices();
            self.spectrum.push(a);
            self.bands = *self.spectrum.update(b);
            chunk.commit_all();
        }
    }

    /// Tells the media player whether we're playing, and where, once a second while playing.
    fn sync_mpris(&mut self) {
        let Some(m) = &self.mpris else { return };
        let order = (self.resume.shuffle, self.resume.repeat);
        if self.mpris_order != Some(order) {
            self.mpris_order = Some(order);
            m.set_order(order.0, order.1);
        }
        let playing = self.playing();
        if self.mpris_playing != Some(playing) {
            self.mpris_playing = Some(playing);
            m.set_playing(playing);
        }
        let now = Instant::now();
        let told = self.mpris_pos.map(|p| (p, (now - self.mpris_pos_at).as_secs_f64()));
        let report = crate::mpris::position_report(playing, self.pos_secs(), told);
        match report {
            Some(PositionReport::Jump(p)) => m.seeked(p),
            Some(PositionReport::Steady(p)) => m.set_position(p),
            None => return,
        }
        if let Some(PositionReport::Jump(p) | PositionReport::Steady(p)) = report {
            self.mpris_pos = Some(p);
            self.mpris_pos_at = now;
        }
    }

    fn on_mpris(&mut self, cmd: MprisCmd) -> Task<Message> {
        match cmd {
            MprisCmd::PlayPause => self.play_pause(),
            MprisCmd::Play if !self.playing() => self.play_pause(),
            MprisCmd::Pause if self.playing() => self.play_pause(),
            MprisCmd::Play | MprisCmd::Pause => Task::none(),
            MprisCmd::Next => self.next(),
            MprisCmd::Previous => self.prev(),
            MprisCmd::Seek(by) => self.seek(self.pos_secs() + by),
            MprisCmd::SetPosition(at) => self.seek(at),
            MprisCmd::SetShuffle(on) => {
                self.set_order(on, self.resume.repeat);
                Task::none()
            }
            MprisCmd::SetRepeat(r) => {
                self.set_order(self.resume.shuffle, r);
                Task::none()
            }
            MprisCmd::Raise => {
                let focused = hypr::own_address().ok_or_else(|| "no window".to_string()).and_then(|a| hypr::request(&hypr::focus_cmd(&a)).map_err(|e| e.to_string()));
                if let Err(e) = focused {
                    eprintln!("spindle: can't bring the window forward: {e}");
                }
                Task::none()
            }
        }
    }

    fn animating(&self) -> bool {
        let now = Instant::now();
        self.snap.is_some_and(|s| s.playing || s.rate != 0.0)
            || self.held_while_playing.is_some()
            || self.flash.is_some_and(|(t, _)| now - t < FLASH_SHOWN)
            || now < self.busy_until
            || self.drawer.moving()
            || self.push_offset().is_some()
    }

    /// Where the pocket screen's content is on its way in from the side, if it is.
    fn push_offset(&self) -> Option<f32> {
        self.pushed.and_then(|(at, dir)| pocket::push_offset(dir, at.elapsed()))
    }
}

fn update(app: &mut App, message: Message) -> Task<Message> {
    let task = handle(app, message);
    app.sync_mpris();
    task
}

fn handle(app: &mut App, message: Message) -> Task<Message> {
    app.snap = app.engine.as_ref().map(Engine::snapshot);
    match message {
        Message::Drag => return window::latest().and_then(window::drag),
        Message::Wheel(n) => {
            // on the now-playing screen the wheel is the volume knob, clockwise louder; in lists it moves the selection
            if app.asking.is_some() {
                app.choose(n < 0); // anticlockwise to the doing button on the left
            } else if app.adjusting {
                app.nudge(n);
            } else if app.lib_has_keys() {
                app.lib_move(n);
            } else if app.screen == PocketScreen::NowPlaying {
                app.change_volume(0.02 * n as f32);
            } else if app.root_input.is_none() {
                app.move_cursor(n);
            }
            for _ in 0..n.unsigned_abs().min(8) {
                app.send(Command::Tick);
            }
        }
        Message::WheelPress(b) => return app.press(b),
        Message::WheelHold(b) => return app.hold(b),
        Message::Grab(secs) => {
            let first = app.held_while_playing.is_none();
            if first {
                app.held_while_playing = Some(app.playing());
            }
            if app.settings.vinyl_audio {
                app.send(Command::Grab(secs));
            } else if !first {
                // without vinyl audio the record jumps instead of being dragged through
                app.send(Command::Seek(secs));
            }
        }
        Message::Release(velocity) => {
            let resume = app.held_while_playing.take().unwrap_or(false);
            app.send(Command::Release { velocity, resume });
            app.busy();
        }
        Message::Seek(secs) => return app.seek(secs),
        Message::Key(a) => return app.act(a),
        Message::Mpris(cmd) => return app.on_mpris(cmd),
        Message::Engine(ev) => return app.on_engine(ev),
        Message::Label(l) => {
            app.labels.insert((l.path.clone(), l.colourway), l);
        }
        Message::Scanned(lib) => {
            app.scanning = false;
            if let Some(lib) = lib.take() {
                return app.adopt(lib);
            }
        }
        Message::Analysed(lib) => {
            if let Some(lib) = lib.take() {
                app.adopt_loudness(lib);
            }
        }
        Message::Pick(i) => return app.pick(i),
        Message::Fitted(f) => {
            if let Some(f) = f.take() {
                app.fitted = f;
            }
        }
        Message::FolderPicked(Some(p), _) => return app.add_folder(p),
        Message::Answer(yes) => return app.answer(yes),
        // no chooser appeared (no portal): ask for the path instead
        Message::FolderPicked(None, true) | Message::PicturePicked(None, true) => return app.type_path(),
        Message::PicturePicked(Some(p), _) => return app.use_picture(p),
        Message::PicturePicked(None, false) => {}
        Message::PictureLoaded(p, l) => app.picture_loaded(p, l),
        Message::FolderPicked(None, false) => {}
        Message::RootTyped(t) => {
            app.root_input = Some(t);
            app.root_error = None;
        }
        Message::RootSubmitted => return app.submit_root(),
        Message::Query(q) => app.set_query(q),
        Message::LibPick(i) => app.lib_cursor.sel = i,
        Message::LibPlay(i) => return app.lib_play(i),
        Message::LibScroll(px) => app.lib_scroll(px),
        Message::LibFolder(f) => {
            app.show_lyrics = false;
            app.show_folder(f);
        }
        Message::LibPlaylist(p) => {
            app.show_lyrics = false;
            app.show_playlist(p);
        }
        Message::Lyrics(path, found, fitted) => {
            if app.now.is_some_and(|n| app.library.tracks[n].path == path) {
                app.lyric_fitted = fitted;
                let lyrics = match found {
                    crate::lyrics::Found::Lyrics(l) if !l.lines.is_empty() => Some(l),
                    _ => None,
                };
                app.lyrics = Some((path, lyrics));
            }
        }
        Message::RightPick(i) => {
            app.set_sel(i);
            return app.act(Action::AddToPlaylist);
        }
        Message::LibRightPick(i) => {
            app.lib_cursor.sel = i;
            return app.act(Action::AddToPlaylist);
        }
        Message::NewPlaylist => return app.start_naming(None, None),
        Message::NameTyped(t) => {
            if let Some(n) = &mut app.naming {
                n.text = t;
                n.error = None;
            }
        }
        Message::NameSubmitted => app.submit_name(),
        Message::Resized(size) => {
            app.win_w = size.width;
            // something else resized it (a keyboard resize bind): back to its size, where it is. Not while it's a
            // tile for a moment: floating again puts it back by itself
            if !app.drawer.moving() && geometry::resized_by_others((size.width, size.height), app.expanded) && hypr::fitted() && !hypr::tiled() {
                let (w, h) = geometry::window(app.expanded);
                let (pw, ph) = geometry::screen_px((w, h));
                if let Err(e) = hypr::refit(pw, ph) {
                    eprintln!("spindle: can't resize the window: {e}");
                }
                return window::latest().and_then(move |id| window::resize(id, Size::new(w, h)));
            }
        }
        Message::Tick => app.save_now_and_then(),
        Message::Frame => {
            let now = Instant::now();
            app.frames.frame(now);
            app.save_now_and_then();
            app.drain_vis();
            let mut tasks = Vec::new();
            if app.drawer.moving() {
                app.drawer.step(now);
                let open = app.drawer.window_open(now, app.expanded, app.drawn.get());
                tasks.push(app.size_window(geometry::width_at(open)));
            }
            if app.focus_search && app.expanded {
                app.focus_search = false;
                tasks.push(iced::widget::operation::focus(library_view::SEARCH));
            }
            return Task::batch(tasks);
        }
        Message::PerfDone => {
            let s = app.snap.unwrap_or_default();
            let (rss_mb, own_mb) = crate::perf::memory_mb();
            let r = crate::perf::Report {
                launch_ms: crate::perf::LAUNCH_MS.get().copied().unwrap_or(0),
                fps: app.frames.fps(),
                frame_worst_ms: app.frames.worst_ms(),
                callback_worst_us: s.worst_callback_us,
                period_us: (crate::audio::output::FRAMES as f64 / crate::audio::output::RATE as f64 * 1e6).round() as u32,
                late: s.late_callbacks,
                starved: s.starved_frames,
                rss_mb,
                own_mb,
            };
            println!("{}", r.line());
        }
        Message::Quit => {
            app.save_resume();
            return iced::exit();
        }
    }
    Task::none()
}

fn view(app: &App) -> Element<'_, Message> {
    crate::perf::first_view();
    let colourway = app.settings.colourway;
    // while it slides the body fills the window as it is, so the picture and the window's shape never disagree
    let sliding = app.drawer.moving();
    let now = Instant::now();
    let open = if sliding { app.drawer.shown(now, app.expanded, geometry::open_of_width(app.win_w)) } else { app.drawer.at(now, app.expanded) };
    app.drawn.set(open);
    let pos = app.pos_secs();
    let label = app.now.and_then(|i| app.labels.get(&(app.library.tracks[i].path.clone(), colourway)));
    let (title, artist) = match (app.now, label) {
        (_, Some(l)) => (l.title.clone(), l.artist.clone()),
        (Some(i), None) => (app.library.tracks[i].title.clone(), app.library.tracks[i].artist.clone().unwrap_or_default()),
        (None, _) if app.library.tracks.is_empty() => settings::no_songs(&app.library.roots),
        (None, _) => ("Nothing playing".into(), "Press play to start".into()),
    };
    let flash = app.flash.filter(|(t, _)| t.elapsed() < FLASH_SHOWN).map(|f| f.1);
    let np = nowplaying::NowPlaying {
        title,
        artist,
        pos_secs: pos,
        length_secs: app.length_secs(),
        accent: colourway.palette().accent,
        volume: (flash == Some(Flash::Volume)).then_some((app.volume, app.muted)),
        repeat: app.resume.repeat,
        repeat_shown: flash == Some(Flash::Repeat),
        line: app.lyric_line(pos),
    };
    let screen: Element<'_, Message> = if app.screen == PocketScreen::NowPlaying {
        let ring: Element<'_, Message> = if app.settings.visualizer && app.playing() {
            record::ring(app.bands, colourway.palette().accent)
        } else {
            iced::widget::Space::new().into()
        };
        stack![nowplaying::view(np), ring, record::view(&app.pictures, label.map_or(&app.blank, |l| &l.image), record::record_angle(pos), pos)].into()
    } else {
        app.pocket_view()
    };
    let screen = match app.push_offset() {
        Some(dx) => cut::slide(screen, draw::shrink(geometry::screen(), 8.0), dx),
        None => screen,
    };
    // kept while waiting for the window to grow, so the search can take focus
    let library: Element<'_, Message> = if app.expanded || open > 0.0 { slid(app.library_view(), open) } else { iced::widget::Space::new().into() };
    stack![
        canvas(body::Face(app.skin_placed())).width(Length::Fill).height(Length::Fill),
        canvas(body::BodyCanvas { colourway, open, sliding, skinned: app.skin.is_some() }).width(Length::Fill).height(Length::Fill),
        library,
        screen,
        canvas(wheel::WheelWidget { colourway, open }).width(Length::Fill).height(Length::Fill),
    ]
    .into()
}

/// The library screen's content slid out with the body's edge, its right side first, and cut to the part that shows.
fn slid(content: Element<'_, Message>, open: f32) -> Element<'_, Message> {
    let shown = geometry::library_shown(open);
    // inside the 8 px bezel; a negative x leaves the content its full width to the left of the cut
    let at = iced::Point::new(8.0 + shown.width - geometry::LIB_W, 8.0);
    let piece = iced::widget::container(iced::widget::pin(content).position(at)).width(shown.width).height(shown.height);
    iced::widget::pin(cut::cut(piece)).position(shown.position()).into()
}

/// `~/Music` rather than `/home/…/Music`.
pub(crate) fn home_relative(p: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|h| p.strip_prefix(h).ok().map(|r| r.to_path_buf())) {
        Some(r) => format!("~/{}", r.display()),
        None => p.display().to_string(),
    }
}

/// A channel from another thread (the engine's events, the media player's controls), as a subscription's identity:
/// there is only ever one of each, so its name is enough.
struct Feed<T>(&'static str, crossbeam_channel::Receiver<T>);

impl<T> Hash for Feed<T> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.0.hash(h);
    }
}

/// Moves a feed's messages onto iced's channel, on a thread of their own (the receive blocks).
fn forward<T: Send + 'static>(f: &Feed<T>) -> mpsc::UnboundedReceiver<T> {
    let (tx, rx) = mpsc::unbounded();
    let events = f.1.clone();
    let _ = std::thread::Builder::new().name(f.0.into()).spawn(move || {
        for ev in events.iter() {
            if tx.unbounded_send(ev).is_err() {
                break;
            }
        }
    });
    rx
}

/// Keys, including those a focused text field took: of those only Esc maps (the field also let go of the keys with it),
/// so typing "j" in the search never moves the list.
fn on_event(e: iced::Event, status: event::Status, _: window::Id) -> Option<Message> {
    let iced::Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) = e else { return None };
    let typing = status == event::Status::Captured;
    keys::key_action(&key, modifiers, typing).filter(|a| !typing || *a == Action::Back).map(Message::Key)
}

fn subscription(app: &App) -> Subscription<Message> {
    let mut subs = vec![
        event::listen_with(on_event),
        window::close_requests().map(|_| Message::Quit),
        window::resize_events().map(|(_, size)| Message::Resized(size)),
    ];
    if let Some(e) = &app.engine {
        subs.push(Subscription::run_with(Feed("spindle-events", e.events.clone()), forward).map(Message::Engine));
    }
    subs.push(Subscription::run_with(Feed("spindle-mpris-controls", app.mpris_rx.clone()), forward).map(Message::Mpris));
    if let Some(rx) = &app.perf_done {
        subs.push(Subscription::run_with(Feed("spindle-perf", rx.clone()), forward).map(|()| Message::PerfDone));
    }
    // frames only while something moves; a paused, still player draws nothing
    if app.animating() {
        subs.push(window::frames().map(|_| Message::Frame));
        subs.push(Subscription::run_with(Feed("spindle-ticks", app.ticks.clone()), forward).map(|_| Message::Tick));
    }
    Subscription::batch(subs)
}
