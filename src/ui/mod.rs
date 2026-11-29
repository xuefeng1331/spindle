//! The window: an iced application drawing the aluminium body.
pub mod body;
pub mod geometry;

use crate::config::{Paths, Settings, load};
use iced::widget::canvas;
use iced::{Color, Element, Font, Length, Size, Subscription, Task, font, window};

pub struct App {
    settings: Settings,
    expanded: bool,
}

#[derive(Debug, Clone)]
pub enum Message {
    /// A press on bare aluminium: let the compositor move the window.
    Drag,
}

const FAMILY: &str = "Barlow Semi Condensed";

pub fn run() -> iced::Result {
    let (w, h) = geometry::pocket_window();
    iced::application(boot, update, view)
        .title("Spindle")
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
    App { settings: load(&Paths::new().config.join("config.toml")), expanded: false }
}

fn update(_: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::Drag => window::latest().and_then(window::drag),
    }
}

fn view(app: &App) -> Element<'_, Message> {
    canvas(body::BodyCanvas { colourway: app.settings.colourway, expanded: app.expanded }).width(Length::Fill).height(Length::Fill).into()
}

fn subscription(_: &App) -> Subscription<Message> {
    Subscription::none()
}
