//! The spinning record: 33⅓ rpm, one turn per 1.8 s of audio, and grabbing it to scrub.
use super::{Message, geometry as g, label};
use iced::mouse::{self, Cursor};
use iced::widget::canvas::Event;
use iced::widget::image::Handle;
use iced::widget::{canvas, container, image, stack};
use iced::widget::canvas::{Frame, LineCap, Path, Stroke};
use iced::{Color, Element, Length, Padding, Point, Radians, Rectangle, Renderer, Rotation, Size, Theme, Vector};
use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};
use std::time::Instant;

/// One record turn is 1.8 s of audio (33⅓ rpm).
pub const TURN_SECS: f64 = 1.8;

/// The label's rotation at a playback position, clockwise.
pub fn record_angle(pos_secs: f64) -> f32 {
    ((pos_secs / TURN_SECS).rem_euclid(1.0) * TAU) as f32
}

/// `now` (an atan2 angle) moved by whole turns to lie within half a turn of `prev`, so a drag can go round and round.
pub fn unwrap_angle(prev: f64, now: f64) -> f64 {
    let mut d = (now - prev).rem_euclid(TAU);
    if d > PI {
        d -= TAU;
    }
    prev + d
}

/// Turns a hand on the record into playback positions, and measures how fast it was moving when it let go.
#[derive(Debug, Default)]
pub struct GrabTracker {
    start_pos: f64,
    start_angle: f64,
    /// (time, position) over the last 50 ms.
    samples: VecDeque<(f64, f64)>,
}

const WINDOW: f64 = 0.050;

impl GrabTracker {
    pub fn start(&mut self, pos: f64, angle: f64) {
        (self.start_pos, self.start_angle) = (pos, angle);
        self.samples.clear();
    }

    /// The position under the hand at the unwrapped `angle` (clockwise is forward), at time `t` in seconds.
    pub fn move_to(&mut self, angle: f64, t: f64) -> f64 {
        let pos = self.start_pos + (angle - self.start_angle) / TAU * TURN_SECS;
        self.samples.push_back((t, pos));
        while self.samples.front().is_some_and(|&(t0, _)| t0 < t - WINDOW) {
            self.samples.pop_front();
        }
        pos
    }

    /// Playback speed of the hand (positions per second, so 1.0 is normal speed) over the 50 ms before `t`.
    pub fn velocity(&self, t: f64) -> f64 {
        let recent: Vec<_> = self.samples.iter().filter(|&&(ts, _)| ts >= t - WINDOW - 1e-9).collect();
        match (recent.first(), recent.last()) {
            (Some(&&(t0, p0)), Some(&&(t1, p1))) if t1 > t0 => (p1 - p0) / (t1 - t0),
            _ => 0.0,
        }
    }
}

/// The record's still pictures, rendered once.
pub struct Pictures {
    pub grooves: Handle,
    pub sheen: Handle,
}

/// The record's pictures in pixels.
fn picture_px() -> u32 {
    (g::RECORD * g::SCALE).round() as u32
}

impl Pictures {
    pub fn new() -> Pictures {
        let px = picture_px();
        Pictures { grooves: handle(label::render_grooves(px)), sheen: handle(label::render_sheen(px)) }
    }
}

pub fn handle(img: ::image::RgbaImage) -> Handle {
    Handle::from_rgba(img.width(), img.height(), img.into_raw())
}

/// The label's size in pixels: twice its size on screen, so turning it samples a sharper picture.
pub fn label_px() -> u32 {
    (g::RECORD * g::LABEL_FRAC * 2.0 * g::SCALE).round() as u32
}

/// The record placed on the now-playing screen: grooves, the label turned to `angle`, the fixed sheen, and a pad
/// that turns a hand on the record into `Message::Grab` / `Message::Release`.
pub fn view<'a>(pictures: &'a Pictures, label: &'a Handle, angle: f32, pos_secs: f64, expanded: bool) -> Element<'a, Message> {
    let size = Length::Fixed(g::RECORD);
    let label_size = Length::Fixed(g::RECORD * g::LABEL_FRAC);
    let disc = stack![
        image(&pictures.grooves).width(size).height(size),
        container(image(label).width(label_size).height(label_size).rotation(Rotation::Floating(Radians(angle))))
            .center(size),
        image(&pictures.sheen).width(size).height(size),
        canvas(Pad { pos_secs }).width(size).height(size),
    ];
    let at = g::record_centre(expanded) - Vector::new(g::RECORD / 2.0, g::RECORD / 2.0);
    container(disc).padding(Padding { top: at.y, left: at.x, ..Padding::ZERO }).into()
}

/// The visualizer: 48 bars around the record from radius 54 to 54 + 10·v, clipped to the inside of the screen
/// (a full bar would reach 2 px into the bezel above the record).
pub fn ring<'a>(bands: [f32; super::vis::BANDS], accent: Color, expanded: bool) -> Element<'a, Message> {
    let c = g::record_centre(expanded);
    let inner = super::draw::shrink(g::screen(expanded), 8.0);
    let square = Rectangle::new(c - Vector::new(64.0, 64.0), Size::new(128.0, 128.0));
    let area = square.intersection(&inner).unwrap_or(square);
    let ring = canvas(Ring { bands, accent, centre: c - Vector::new(area.x, area.y) }).width(area.width).height(area.height);
    container(ring).padding(Padding { top: area.y, left: area.x, ..Padding::ZERO }).into()
}

struct Ring {
    bands: [f32; super::vis::BANDS],
    accent: Color,
    centre: Point,
}

impl canvas::Program<Message> for Ring {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let stroke = Stroke::default().with_width(2.0).with_color(Color { a: 0.7, ..self.accent }).with_line_cap(LineCap::Butt);
        let n = self.bands.len();
        for (b, &v) in self.bands.iter().enumerate().filter(|&(_, &v)| v > 0.02) {
            // the lowest band at twelve o'clock, rising clockwise
            let a = b as f32 / n as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let dir = Vector::new(a.cos(), a.sin());
            f.stroke(&Path::line(self.centre + dir * 54.0, self.centre + dir * (54.0 + 10.0 * v)), stroke);
        }
        vec![f.into_geometry()]
    }
}

/// Catches a hand on the record.
struct Pad {
    pos_secs: f64,
}

#[derive(Default)]
struct PadState {
    grab: Option<Hand>,
}

struct Hand {
    tracker: GrabTracker,
    angle: f64,
    since: Instant,
}

impl canvas::Program<Message> for Pad {
    type State = PadState;

    fn update(&self, st: &mut PadState, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<canvas::Action<Message>> {
        let angle_at = |p: Point| {
            let c = bounds.center();
            ((p.y - c.y) as f64).atan2((p.x - c.x) as f64)
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_over(bounds)?;
                if p.distance(bounds.center()) > g::RECORD / 2.0 {
                    return None;
                }
                let mut tracker = GrabTracker::default();
                tracker.start(self.pos_secs, angle_at(p));
                st.grab = Some(Hand { tracker, angle: angle_at(p), since: Instant::now() });
                // the hand stops the record where it is
                Some(canvas::Action::publish(Message::Grab(self.pos_secs)).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let h = st.grab.as_mut()?;
                h.angle = unwrap_angle(h.angle, angle_at(*position));
                let target = h.tracker.move_to(h.angle, h.since.elapsed().as_secs_f64());
                Some(canvas::Action::publish(Message::Grab(target)).and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let h = st.grab.take()?;
                Some(canvas::Action::publish(Message::Release(h.tracker.velocity(h.since.elapsed().as_secs_f64()))).and_capture())
            }
            _ => None,
        }
    }

    fn draw(&self, _: &PadState, _: &Renderer, _: &Theme, _: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        vec![]
    }

    fn mouse_interaction(&self, st: &PadState, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        match cursor.position_over(bounds) {
            _ if st.grab.is_some() => mouse::Interaction::Grabbing,
            Some(p) if p.distance(bounds.center()) <= g::RECORD / 2.0 => mouse::Interaction::Grab,
            _ => mouse::Interaction::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_drawn_at_screen_size() {
        // the label: twice its on-screen size (45.76 px at 1x, 68.64 at 1.5x) so turning it stays sharp
        assert_eq!(label_px(), 137);
        assert_eq!(picture_px(), 156, "the grooves and sheen: one picture pixel per screen pixel");
    }
    use std::f64::consts::{PI, TAU};

    #[test]
    fn record_angle_turn() {
        assert!(record_angle(1.8).abs() < 1e-4 || (record_angle(1.8) - TAU as f32).abs() < 1e-4);
        assert!((record_angle(0.9) - PI as f32).abs() < 1e-4);
    }

    #[test]
    fn grab_full_turn_is_1_8s() {
        let mut g = GrabTracker::default();
        g.start(10.0, 0.0);
        assert!((g.move_to(TAU, 0.1) - 11.8).abs() < 1e-9);
        assert!((g.move_to(-TAU / 2.0, 0.2) - 9.1).abs() < 1e-9, "backwards half a turn");
    }

    #[test]
    fn unwrap_crosses_pi() {
        let a = unwrap_angle(3.1, -3.1);
        assert!((a - (TAU - 3.1)).abs() < 1e-9, "{a}");
        let b = unwrap_angle(-3.1 + TAU * 2.0, 3.1);
        assert!((b - (3.1 + TAU)).abs() < 1e-9, "{b}");
        assert!((unwrap_angle(0.5, 0.7) - 0.7).abs() < 1e-9);
    }

    #[test]
    fn velocity_from_samples() {
        let mut g = GrabTracker::default();
        g.start(0.0, 0.0);
        assert_eq!(g.velocity(0.0), 0.0);
        g.move_to(0.0, 1.0);
        assert_eq!(g.velocity(1.0), 0.0, "one sample");
        g.move_to(0.9 / 1.8 * TAU, 1.05);
        assert!((g.velocity(1.05) - 18.0).abs() < 0.5, "{}", g.velocity(1.05));
        assert_eq!(g.velocity(1.2), 0.0, "the hand stopped before letting go");
    }
}
