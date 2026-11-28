//! Risk spike (throwaway): a transparent, undecorated, rounded window on Hyprland that drags to move,
//! grows to the expanded size while its left part stays put (Hyprland IPC), takes IME text, and
//! reports how long it took to show its first frame.
//!
//! cargo run --release --example spike_window
use iced::widget::{button, column, container, mouse_area, text, text_input};
use iced::{Background, Border, Color, Element, Length, Size, Subscription, Task, window};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
const POCKET: Size = Size::new(272.0, 454.0);
const EXPANDED: Size = Size::new(728.0, 454.0);
const GROWTH: i32 = 456;

#[derive(Default)]
struct Spike {
    expanded: bool,
    input: String,
    first_frame_ms: Option<u128>,
    frames: u32,
    log: String,
}

#[derive(Debug, Clone)]
enum Msg {
    Drag,
    Typed(String),
    Toggle,
    Frame,
}

fn main() -> iced::Result {
    START.set(Instant::now()).ok();
    iced::application(Spike::default, update, view)
        .window(window::Settings {
            size: POCKET,
            transparent: true,
            decorations: false,
            resizable: true,
            platform_specific: window::settings::PlatformSpecific { application_id: "spindle".into(), ..Default::default() },
            ..Default::default()
        })
        .style(|_, _| iced::theme::Style { background_color: Color::TRANSPARENT, text_color: Color::from_rgb8(0x18, 0x20, 0x2C) })
        .subscription(|s: &Spike| if s.first_frame_ms.is_none() || auto() { window::frames().map(|_| Msg::Frame) } else { Subscription::none() })
        .run()
}

fn update(s: &mut Spike, msg: Msg) -> Task<Msg> {
    match msg {
        Msg::Frame => {
            s.frames += 1;
            if s.first_frame_ms.is_none() {
                let ms = START.get().unwrap().elapsed().as_millis();
                println!("first frame after {ms} ms");
                s.first_frame_ms = Some(ms);
            }
            // SPIKE_AUTO=1: report geometry, expand, report again, collapse, report, quit (no pointer needed)
            match (auto(), s.frames) {
                (true, 60) | (true, 150) | (true, 240) => println!("geometry: {}", hypr_geom()),
                (true, 90) | (true, 180) => return update(s, Msg::Toggle),
                (true, 250) => return iced::exit(),
                _ => {}
            }
            Task::none()
        }
        Msg::Drag => window::latest().and_then(window::drag),
        Msg::Typed(t) => {
            s.input = t;
            Task::none()
        }
        Msg::Toggle => {
            s.expanded = !s.expanded;
            let (size, dx) = if s.expanded { (EXPANDED, -GROWTH) } else { (POCKET, GROWTH) };
            s.log = hypr_move(dx);
            println!("{}", s.log);
            window::latest().and_then(move |id| window::resize(id, size))
        }
    }
}

fn view(s: &Spike) -> Element<'_, Msg> {
    let body = container(
        column![
            text(match s.first_frame_ms {
                Some(ms) => format!("first frame: {ms} ms"),
                None => "…".into(),
            }),
            text_input("Type Chinese / Korean here", &s.input).on_input(Msg::Typed),
            text(format!("typed: {}", s.input)),
            button(text(if s.expanded { "Collapse" } else { "Expand" })).on_press(Msg::Toggle),
            text(&s.log).size(11),
        ]
        .spacing(10),
    )
    .padding(16)
    .width(Length::Fill)
    .height(Length::Fill)
    .style(|_| container::Style {
        background: Some(Background::Color(Color::from_rgb8(0xEC, 0xEC, 0xE8))),
        border: Border { radius: 30.0.into(), ..Default::default() },
        ..Default::default()
    });
    container(mouse_area(body).on_press(Msg::Drag)).padding(24).into()
}

fn auto() -> bool {
    std::env::var_os("SPIKE_AUTO").is_some()
}

/// Our window's position and size as Hyprland sees them.
fn hypr_geom() -> String {
    let out = Command::new("hyprctl").args(["-j", "clients"]).output().ok();
    let v: serde_json::Value = out.and_then(|o| serde_json::from_slice(&o.stdout).ok()).unwrap_or_default();
    let pid = std::process::id() as u64;
    v.as_array()
        .and_then(|a| a.iter().find(|c| c["pid"].as_u64() == Some(pid)))
        .map(|c| format!("at {} size {} floating {}", c["at"], c["size"], c["floating"]))
        .unwrap_or_else(|| "not found".into())
}

/// Grows or shrinks our window through Hyprland IPC: an exact resize, then an exact move by dx,
/// so the right-hand (pocket) part stays where it is. Hyprland reads a move without "exact" as absolute.
fn hypr_move(dx: i32) -> String {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return "not on Hyprland: no move".into();
    }
    let out = Command::new("hyprctl").args(["-j", "clients"]).output();
    let clients: serde_json::Value = match out.ok().and_then(|o| serde_json::from_slice(&o.stdout).ok()) {
        Some(v) => v,
        None => return "hyprctl clients failed".into(),
    };
    let pid = std::process::id() as u64;
    let Some(c) = clients.as_array().and_then(|a| a.iter().find(|c| c["pid"].as_u64() == Some(pid))) else {
        return format!("own window (pid {pid}) not found");
    };
    let addr = c["address"].as_str().unwrap_or_default();
    let (x, y) = (c["at"][0].as_i64().unwrap_or(0), c["at"][1].as_i64().unwrap_or(0));
    let size = if dx < 0 { EXPANDED } else { POCKET };
    let resize = format!("hl.dsp.window.resize({{ x = {}, y = {}, \"exact\", window = \"address:{addr}\" }})", size.width, size.height);
    let mv = format!("hl.dsp.window.move({{ x = {}, y = {y}, \"exact\", window = \"address:{addr}\" }})", x + dx as i64);
    let mut log = String::new();
    for cmd in [resize, mv] {
        let res = Command::new("hyprctl").args(["dispatch", &cmd]).output();
        log += &match res {
            Ok(o) => format!("{cmd} → {}\n", String::from_utf8_lossy(&o.stdout).trim()),
            Err(e) => format!("dispatch failed: {e}\n"),
        };
    }
    log
}
