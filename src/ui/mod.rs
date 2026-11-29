//! The window: an iced application drawing the aluminium body.
pub mod body;
mod draw;
pub mod geometry;
pub mod wheel;

use crate::audio::engine::{Command, Engine};
use crate::config::{Paths, ResumeState, Settings, load};
use iced::widget::{canvas, stack};
use iced::{Color, Element, Font, Length, Size, Subscription, Task, font, window};

pub struct App {
    settings: Settings,
    expanded: bool,
    /// None when no audio output could be opened: the player still opens, silent.
    engine: Option<Engine>,
    volume: f32,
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
}

const FAMILY: &str = "Barlow Semi Condensed";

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
        .font(include_bytes!("../../assets/fonts/BarlowSemiCondensed-Regular.ttf").as_slice())
        .font(include_bytes!("../../assets/fonts/BarlowSemiCondensed-Medium.ttf").as_slice())
        .font(include_bytes!("../../assets/fonts/BarlowSemiCondensed-SemiBold.ttf").as_slice())
        .font(include_bytes!("../../assets/fonts/BarlowSemiCondensed-Bold.ttf").as_slice())
        .default_font(Font { family: font::Family::Name(FAMILY), weight: font::Weight::Medium, ..Font::DEFAULT })
        .style(|_, _| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: crate::palette::SCREEN_TEXT })
        .subscription(subscription)
        .run()
}

fn boot() -> App {
    let settings: Settings = load(&Paths::new().config.join("config.toml"));
    let engine = Engine::start().inspect_err(|e| eprintln!("spindle: no audio output: {e}")).ok();
    let app = App { engine, expanded: false, volume: ResumeState::default().volume, settings };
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
    }
    Task::none()
}

fn view(app: &App) -> Element<'_, Message> {
    let (colourway, expanded) = (app.settings.colourway, app.expanded);
    stack![
        canvas(body::BodyCanvas { colourway, expanded }).width(Length::Fill).height(Length::Fill),
        canvas(wheel::WheelWidget { colourway, expanded }).width(Length::Fill).height(Length::Fill),
    ]
    .into()
}

fn subscription(_: &App) -> Subscription<Message> {
    Subscription::none()
}
