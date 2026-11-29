//! The window: an iced application drawing the aluminium body, the record, the screen and the wheel.
pub mod body;
mod draw;
pub mod geometry;
pub mod keys;
pub mod label;
pub mod nowplaying;
mod playback;
pub mod pocket;
pub mod record;
pub mod settings;
pub mod wheel;

use crate::audio::engine::{Command, Engine, EngineEvent, Snapshot};
use crate::config::{Paths, ResumeState, Settings, load};
use crate::library::{Library, cache};
use crate::queue::Queue;
use iced::futures::channel::mpsc;
use iced::widget::{canvas, stack};
use iced::{Color, Element, Font, Length, Size, Subscription, Task, font, keyboard, window};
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
    /// Song and folder names cut to fit a pocket list row, by path (made in the background).
    fitted: HashMap<PathBuf, String>,
    scanning: bool,
    /// The music folder typed by hand, when no folder chooser could open; and what was wrong with the last try.
    root_input: Option<String>,
    root_error: Option<String>,
    expanded: bool,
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
    volume_shown: Option<Instant>,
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
    Fitted(Parcel<HashMap<PathBuf, String>>),
    /// The folder chooser closed: the folder, and whether it closed too quickly to have been shown.
    FolderPicked(Option<PathBuf>, bool),
    RootTyped(String),
    RootSubmitted,
    /// A frame while something moves.
    Frame,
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
/// How long the volume shows after it changes.
const VOLUME_SHOWN: Duration = Duration::from_millis(1200);

pub fn run() -> iced::Result {
    let (w, h) = geometry::pocket_window();
    iced::application(boot, update, view)
        .title("Spindle")
        .antialiasing(true)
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
        .filter(|l| l.root == settings.music_root)
        .unwrap_or_else(|| Library::new(settings.music_root.clone(), Vec::new(), Vec::new()));
    let engine = Engine::start().inspect_err(|e| eprintln!("spindle: no audio output: {e}")).ok();
    let blank = record::handle(label::render_printed("", None, &settings.colourway.palette(), record::label_px()));
    let mut app = App {
        paths,
        volume: resume.volume,
        resume,
        library,
        screen: PocketScreen::NowPlaying,
        cursors: HashMap::new(),
        fitted: HashMap::new(),
        scanning: true,
        root_input: None,
        root_error: None,
        expanded: false,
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
        volume_shown: None,
        busy_until: Instant::now(),
        last_save: Instant::now(),
        settings,
    };
    app.send(Command::Fx { vinyl: app.settings.vinyl_audio, crackle: app.settings.crackle, clicks: app.settings.clicks });
    app.send(Command::Volume(app.volume));
    let resumed = app.resume_playback();
    let fit = app.fit_titles();
    let scan = app.rescan();
    (app, Task::batch([resumed, fit, scan]))
}

impl App {
    fn change_volume(&mut self, by: f32) {
        // in 2 % steps
        self.volume = ((self.volume + by) * 50.0).round().clamp(0.0, 50.0) / 50.0;
        self.send(Command::Volume(self.volume));
        self.volume_shown = Some(Instant::now());
    }

    fn act(&mut self, a: Action) -> Task<Message> {
        match a {
            Action::PlayPause => return self.play_pause(),
            Action::Select if self.screen == PocketScreen::NowPlaying => {
                if !self.playing() {
                    return self.play_pause();
                }
            }
            Action::Select => return self.select(),
            Action::Back => self.back(),
            Action::Up if self.screen != PocketScreen::NowPlaying => self.move_cursor(-1),
            Action::Down if self.screen != PocketScreen::NowPlaying => self.move_cursor(1),
            Action::SeekBack5 => return self.seek(self.pos_secs() - 5.0),
            Action::SeekFwd5 => return self.seek(self.pos_secs() + 5.0),
            Action::VolUp => self.change_volume(0.04),
            Action::VolDown => self.change_volume(-0.04),
            Action::Mute => {
                self.muted = !self.muted;
                self.send(Command::Mute(self.muted));
                self.volume_shown = Some(Instant::now());
            }
            // search, expanding, lyrics and playlists arrive in Tasks 20–23
            _ => {}
        }
        Task::none()
    }

    fn press(&mut self, b: WheelButton) -> Task<Message> {
        self.send(Command::Clack);
        match b {
            WheelButton::PlayPause => self.play_pause(),
            WheelButton::Centre => self.select(),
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
        if !matches!(b, WheelButton::Next | WheelButton::Prev) {
            return Task::none();
        }
        let h = nowplaying::Hold::next(self.hold, b, self.now, self.pos_secs(), Instant::now());
        self.hold = Some(h);
        self.seek(h.target)
    }

    fn animating(&self) -> bool {
        let now = Instant::now();
        self.snap.is_some_and(|s| s.playing || s.rate != 0.0)
            || self.held_while_playing.is_some()
            || self.volume_shown.is_some_and(|t| now - t < VOLUME_SHOWN)
            || now < self.busy_until
    }
}

fn update(app: &mut App, message: Message) -> Task<Message> {
    app.snap = app.engine.as_ref().map(Engine::snapshot);
    match message {
        Message::Drag => return window::latest().and_then(window::drag),
        Message::Wheel(n) => {
            // on the now-playing screen the wheel is the volume knob, clockwise louder; in lists it moves the selection
            if app.screen == PocketScreen::NowPlaying {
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
        Message::FolderPicked(Some(p), _) => return app.set_root(p),
        Message::FolderPicked(None, quick) => {
            if quick {
                // no chooser appeared (no portal): ask for the path instead
                app.root_input = Some(home_relative(&app.settings.music_root));
                app.root_error = None;
                return iced::widget::operation::focus(settings::ROOT_INPUT);
            }
        }
        Message::RootTyped(t) => {
            app.root_input = Some(t);
            app.root_error = None;
        }
        Message::RootSubmitted => return app.submit_root(),
        Message::Frame => app.save_now_and_then(),
        Message::Quit => {
            app.save_resume();
            return iced::exit();
        }
    }
    Task::none()
}

fn view(app: &App) -> Element<'_, Message> {
    let (colourway, expanded) = (app.settings.colourway, app.expanded);
    let pos = app.pos_secs();
    let label = app.now.and_then(|i| app.labels.get(&(app.library.tracks[i].path.clone(), colourway)));
    let (title, artist) = match (app.now, label) {
        (_, Some(l)) => (l.title.clone(), l.artist.clone()),
        (Some(i), None) => (app.library.tracks[i].title.clone(), app.library.tracks[i].artist.clone().unwrap_or_default()),
        (None, _) if app.library.tracks.is_empty() => (format!("No songs in {}.", home_relative(&app.library.root)), "Change the folder in Settings.".into()),
        (None, _) => ("Nothing playing".into(), "Press play to start".into()),
    };
    let np = nowplaying::NowPlaying {
        title,
        artist,
        pos_secs: pos,
        length_secs: app.length_secs(),
        accent: colourway.palette().accent,
        volume: app.volume_shown.filter(|t| t.elapsed() < VOLUME_SHOWN).map(|_| (app.volume, app.muted)),
        expanded,
    };
    let screen: Element<'_, Message> = if app.screen == PocketScreen::NowPlaying {
        stack![nowplaying::view(np), record::view(&app.pictures, label.map_or(&app.blank, |l| &l.image), record::record_angle(pos), pos, expanded)].into()
    } else {
        app.pocket_view()
    };
    stack![
        canvas(body::BodyCanvas { colourway, expanded }).width(Length::Fill).height(Length::Fill),
        screen,
        canvas(wheel::WheelWidget { colourway, expanded }).width(Length::Fill).height(Length::Fill),
    ]
    .into()
}

/// `~/Music` rather than `/home/…/Music`.
pub(crate) fn home_relative(p: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|h| p.strip_prefix(h).ok().map(|r| r.to_path_buf())) {
        Some(r) => format!("~/{}", r.display()),
        None => p.display().to_string(),
    }
}

/// The engine's event channel, as a subscription's identity (there is only ever one engine).
struct Events(crossbeam_channel::Receiver<EngineEvent>);

impl Hash for Events {
    fn hash<H: Hasher>(&self, h: &mut H) {
        "spindle-engine-events".hash(h);
    }
}

/// Moves engine events from their channel onto iced's, on a thread of their own (the receive blocks).
fn forward(e: &Events) -> mpsc::UnboundedReceiver<EngineEvent> {
    let (tx, rx) = mpsc::unbounded();
    let events = e.0.clone();
    let _ = std::thread::Builder::new().name("spindle-events".into()).spawn(move || {
        for ev in events.iter() {
            if tx.unbounded_send(ev).is_err() {
                break;
            }
        }
    });
    rx
}

fn on_key(e: keyboard::Event) -> Option<Message> {
    match e {
        keyboard::Event::KeyPressed { key, modifiers, .. } => keys::key_action(&key, modifiers, false).map(Message::Key),
        _ => None,
    }
}

/// While a text field has the keys: only Esc maps (Enter is the field's own submit).
fn on_key_typing(e: keyboard::Event) -> Option<Message> {
    match e {
        keyboard::Event::KeyPressed { key, modifiers, .. } => keys::key_action(&key, modifiers, true).filter(|a| *a == Action::Back).map(Message::Key),
        _ => None,
    }
}

fn subscription(app: &App) -> Subscription<Message> {
    let keys = if app.root_input.is_some() { keyboard::listen().filter_map(on_key_typing) } else { keyboard::listen().filter_map(on_key) };
    let mut subs = vec![keys, window::close_requests().map(|_| Message::Quit)];
    if let Some(e) = &app.engine {
        subs.push(Subscription::run_with(Events(e.events.clone()), forward).map(Message::Engine));
    }
    // frames only while something moves; a paused, still player draws nothing
    if app.animating() {
        subs.push(window::frames().map(|_| Message::Frame));
    }
    Subscription::batch(subs)
}
