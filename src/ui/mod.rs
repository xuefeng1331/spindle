//! The window: an iced application drawing the aluminium body.
pub mod body;
mod draw;
pub mod geometry;
pub mod label;
pub mod record;
pub mod wheel;

use crate::audio::engine::{Command, Engine, Snapshot};
use crate::config::{Paths, ResumeState, Settings, load};
use iced::widget::{canvas, stack};
use iced::{Color, Element, Font, Length, Size, Subscription, Task, font, window};

pub struct App {
    settings: Settings,
    expanded: bool,
    /// None when no audio output could be opened: the player still opens, silent.
    engine: Option<Engine>,
    volume: f32,
    pictures: record::Pictures,
    /// The label shown when nothing is loaded.
    blank: iced::widget::image::Handle,
    /// While the record is held: whether it was playing when the hand landed.
    held_while_playing: Option<bool>,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// A press on bare aluminium: let the compositor move the window.
    Drag,
    /// Notches turned, clockwise positive.
    Wheel(i32),
    WheelPress(wheel::WheelButton),
    /// A wheel button held down: once after 350 ms, then every 150 ms.
    WheelHold(wheel::WheelButton),
    /// A hand on the record, holding it at this position (seconds).
    Grab(f64),
    /// The hand let go, moving at this speed (1.0 = normal playback).
    Release(f64),
    /// A frame while the record turns.
    Frame,
}

const FAMILY: &str = "Barlow Semi Condensed";
/// The bundled type, for iced and for the labels' own text setting.
const FONTS: [&[u8]; 4] = [
    include_bytes!("../../assets/fonts/BarlowSemiCondensed-Regular.ttf"),
    include_bytes!("../../assets/fonts/BarlowSemiCondensed-Medium.ttf"),
    include_bytes!("../../assets/fonts/BarlowSemiCondensed-SemiBold.ttf"),
    include_bytes!("../../assets/fonts/BarlowSemiCondensed-Bold.ttf"),
];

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

fn boot() -> App {
    let settings: Settings = load(&Paths::new().config.join("config.toml"));
    let engine = Engine::start().inspect_err(|e| eprintln!("spindle: no audio output: {e}")).ok();
    let blank = record::handle(label::render_printed("", None, &settings.colourway.palette(), record::label_px()));
    let app = App {
        engine,
        expanded: false,
        volume: ResumeState::default().volume,
        pictures: record::Pictures::new(),
        blank,
        held_while_playing: None,
        settings,
    };
    app.send(Command::Fx { vinyl: app.settings.vinyl_audio, crackle: app.settings.crackle, clicks: app.settings.clicks });
    app.send(Command::Volume(app.volume));
    app
}

impl App {
    fn send(&self, c: Command) {
        if let Some(e) = &self.engine {
            e.send(c);
        }
    }

    fn snapshot(&self) -> Option<Snapshot> {
        self.engine.as_ref().map(Engine::snapshot)
    }
}

fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Drag => return window::latest().and_then(window::drag),
        Message::Wheel(n) => {
            // on the now-playing screen the wheel is the volume knob: 2 % a notch, clockwise louder
            app.volume = ((app.volume + 0.02 * n as f32) * 50.0).round().clamp(0.0, 50.0) / 50.0;
            app.send(Command::Volume(app.volume));
            for _ in 0..n.unsigned_abs().min(8) {
                app.send(Command::Tick);
            }
        }
        Message::WheelPress(_) => app.send(Command::Clack),
        Message::WheelHold(_) => {}
        Message::Grab(secs) => {
            let first = app.held_while_playing.is_none();
            if first {
                app.held_while_playing = Some(app.snapshot().is_some_and(|s| s.playing));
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
        }
        Message::Frame => {}
    }
    Task::none()
}

fn view(app: &App) -> Element<'_, Message> {
    let (colourway, expanded) = (app.settings.colourway, app.expanded);
    let pos = app.snapshot().map_or(0.0, |s| s.pos_secs);
    stack![
        canvas(body::BodyCanvas { colourway, expanded }).width(Length::Fill).height(Length::Fill),
        record::view(&app.pictures, &app.blank, record::record_angle(pos), pos, expanded),
        canvas(wheel::WheelWidget { colourway, expanded }).width(Length::Fill).height(Length::Fill),
    ]
    .into()
}

fn subscription(app: &App) -> Subscription<Message> {
    // redraw every frame only while the record turns or is held
    let moving = app.snapshot().is_some_and(|s| s.playing || s.rate != 0.0) || app.held_while_playing.is_some();
    if moving { window::frames().map(|_| Message::Frame) } else { Subscription::none() }
}
