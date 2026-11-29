//! The strobe-dot click wheel: notches from the mouse wheel, touchpad and circular drags; four buttons and a centre.
use super::Message;
use super::draw::{blurred, linear};
use super::geometry as g;
use crate::palette::{Colourway, Palette};
use iced::mouse::{self, Button, Cursor};
use iced::widget::canvas::{self, Event, Frame, Path, Stroke, path::Arc};
use iced::{Color, Point, Radians, Rectangle, Renderer, Size, Theme, Vector, window};
use std::cell::Cell;
use std::f64::consts::{PI, TAU};
use std::time::{Duration, Instant};

/// One notch is one strobe dot: 6° of turn.
pub const NOTCH: f64 = TAU / 60.0;
const PX_PER_NOTCH: f32 = 24.0;
const HOLD_AFTER: Duration = Duration::from_millis(350);
const HOLD_EVERY: Duration = Duration::from_millis(150);
/// Less travel than this between press and release is a button press, not a drag.
const PRESS_SLOP: f32 = 4.0;
const HUB_R: f32 = 28.0;
const WHEEL_R: f32 = 76.0;

/// Turns scrolls and drags into whole notches, keeping the remainders. Positive is clockwise.
#[derive(Debug, Default)]
pub struct Notches {
    lines: f32,
    pixels: f32,
    angle: f64,
    last: Option<f64>,
}

impl Notches {
    pub fn scroll_lines(&mut self, lines: f32) -> i32 {
        whole(&mut self.lines, lines)
    }

    pub fn scroll_pixels(&mut self, px: f32) -> i32 {
        let mut n = self.pixels / PX_PER_NOTCH;
        let out = whole(&mut n, px / PX_PER_NOTCH);
        self.pixels = n * PX_PER_NOTCH;
        out
    }

    /// The pointer's angle around the centre (radians, screen y down, so clockwise grows). The first call of a drag
    /// only sets where it starts.
    pub fn drag(&mut self, angle: f64) -> i32 {
        let Some(last) = self.last.replace(angle) else { return 0 };
        let mut d = (angle - last).rem_euclid(TAU);
        if d > PI {
            d -= TAU;
        }
        self.angle += d;
        let n = (self.angle / NOTCH).trunc();
        self.angle -= n * NOTCH;
        n as i32
    }

    pub fn release(&mut self) {
        (self.last, self.angle) = (None, 0.0);
    }
}

fn whole(acc: &mut f32, add: f32) -> i32 {
    *acc += add;
    let n = acc.trunc();
    *acc -= n;
    n as i32
}

/// How many list rows one notch moves at this spin speed: 1 below 12 notches/s, 3 from 24/s, linear between.
pub fn accel(notches_per_sec: f64) -> i32 {
    (1.0 + 2.0 * ((notches_per_sec - 12.0) / 12.0).clamp(0.0, 1.0)).round() as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WheelButton {
    Menu,
    Prev,
    Next,
    PlayPause,
    Centre,
}

/// Which button lies at (x, y) from the wheel's centre: the hub, or the 90° sector of the ring around a symbol.
pub fn hit(x: f32, y: f32) -> Option<WheelButton> {
    let r = x.hypot(y);
    Some(match () {
        _ if r <= HUB_R => WheelButton::Centre,
        _ if r > WHEEL_R => return None,
        _ if y.abs() >= x.abs() => if y < 0.0 { WheelButton::Menu } else { WheelButton::PlayPause },
        _ => if x < 0.0 { WheelButton::Prev } else { WheelButton::Next },
    })
}

/// One press on the wheel, from button down to button up: a click, a hold that repeats, or a drag around the ring.
#[derive(Debug, Default)]
pub struct Gesture {
    notches: Notches,
    press: Option<Press>,
}

#[derive(Debug)]
struct Press {
    button: WheelButton,
    from: (f32, f32),
    ring: bool,
    dragging: bool,
    held: bool,
    next_hold: Instant,
}

impl Press {
    /// Whether a hold is still to come: not on a drag, and only once on the centre button.
    fn holds(&self) -> bool {
        !self.dragging && !(self.held && self.button == WheelButton::Centre)
    }
}

impl Gesture {
    /// A press at (x, y) from the centre. False when it misses the wheel.
    pub fn press(&mut self, x: f32, y: f32, now: Instant) -> bool {
        let Some(button) = hit(x, y) else { return false };
        let ring = button != WheelButton::Centre;
        self.notches.release();
        if ring {
            self.notches.drag(angle(x, y));
        }
        self.press = Some(Press { button, from: (x, y), ring, dragging: false, held: false, next_hold: now + HOLD_AFTER });
        true
    }

    /// The pointer moved while pressed: notches once it has travelled far enough from a press on the ring.
    pub fn moved(&mut self, x: f32, y: f32) -> i32 {
        let Some(p) = &mut self.press else { return 0 };
        if p.ring && !p.held && (x - p.from.0).hypot(y - p.from.1) >= PRESS_SLOP {
            p.dragging = true;
        }
        if p.dragging { self.notches.drag(angle(x, y)) } else { 0 }
    }

    /// The button that was clicked, unless the press became a drag or a hold.
    pub fn release(&mut self) -> Option<WheelButton> {
        self.notches.release();
        self.press.take().filter(|p| !p.dragging && !p.held).map(|p| p.button)
    }

    /// The held button, when a hold (or its next repeat) is due. The centre button holds once.
    pub fn hold(&mut self, now: Instant) -> Option<WheelButton> {
        let p = self.press.as_mut().filter(|p| p.holds() && now >= p.next_hold)?;
        p.held = true;
        p.next_hold += HOLD_EVERY;
        Some(p.button)
    }

    pub fn next_wake(&self) -> Option<Instant> {
        self.press.as_ref().filter(|p| p.holds()).map(|p| p.next_hold)
    }

    pub fn is_dragging(&self) -> bool {
        self.press.as_ref().is_some_and(|p| p.dragging)
    }
}

fn angle(x: f32, y: f32) -> f64 {
    (y as f64).atan2(x as f64)
}

/// The drawn wheel. It lives in a full-window layer and draws itself around `geometry::wheel_centre`.
pub struct WheelWidget {
    pub colourway: Colourway,
    /// How far the library is out, 0 to 1: it scrolls itself.
    pub open: f32,
}

#[derive(Default)]
pub struct State {
    gesture: Gesture,
    scroll: Notches,
    /// Where the dots are heading, where they are, and the start of the 80 ms ease between.
    target: f32,
    shown: f32,
    from: f32,
    since: Option<Instant>,
    face: canvas::Cache,
    dots: canvas::Cache,
    drawn: Cell<Option<Colourway>>,
    dots_at: Cell<f32>,
}

const EASE: f32 = 0.080;

impl State {
    fn turn(&mut self, n: i32, now: Instant) {
        (self.from, self.since) = (self.shown, Some(now));
        self.target += n as f32;
    }
}

impl canvas::Program<Message> for WheelWidget {
    type State = State;

    fn update(&self, st: &mut State, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<canvas::Action<Message>> {
        let now = Instant::now();
        let c = g::wheel_centre() + (bounds.position() - Point::ORIGIN);
        let rel = |p: Point| (p.x - c.x, p.y - c.y);
        let turned = |st: &mut State, n: i32| {
            st.turn(n, now);
            canvas::Action::publish(Message::Wheel(n)).and_capture()
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let (x, y) = rel(cursor.position_over(bounds)?);
                st.gesture.press(x, y, now).then(|| wake(&st.gesture).and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) if st.gesture.next_wake().is_some() || st.gesture.is_dragging() => {
                let (x, y) = rel(*position);
                match st.gesture.moved(x, y) {
                    0 => Some(canvas::Action::capture()),
                    n => Some(turned(st, n)),
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) if st.gesture.next_wake().is_some() || st.gesture.is_dragging() => {
                Some(match st.gesture.release() {
                    Some(b) => canvas::Action::publish(Message::WheelPress(b)).and_capture(),
                    None => canvas::Action::capture(),
                })
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let p = cursor.position_over(bounds)?;
                // the library list scrolls itself; everywhere else on the body turns the wheel
                if !g::in_rounded(g::body(self.open), g::BODY_RADIUS, p) || g::library_shown(self.open).contains(p) {
                    return None;
                }
                // scrolling down turns the wheel clockwise, like moving down a list
                let n = match *delta {
                    mouse::ScrollDelta::Lines { y, .. } => st.scroll.scroll_lines(-y),
                    mouse::ScrollDelta::Pixels { y, .. } => st.scroll.scroll_pixels(-y),
                };
                Some(if n == 0 { canvas::Action::capture() } else { turned(st, n) })
            }
            Event::Window(window::Event::RedrawRequested(at)) => {
                if let Some(b) = st.gesture.hold(*at) {
                    return Some(canvas::Action::publish(Message::WheelHold(b)));
                }
                if let Some(t0) = st.since {
                    let p = (at.saturating_duration_since(t0).as_secs_f32() / EASE).min(1.0);
                    st.shown = st.from + (st.target - st.from) * (1.0 - (1.0 - p).powi(3));
                    if p < 1.0 {
                        return Some(canvas::Action::request_redraw());
                    }
                    st.since = None;
                }
                st.gesture.next_wake().map(canvas::Action::request_redraw_at)
            }
            _ => None,
        }
    }

    fn draw(&self, st: &State, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        if st.drawn.replace(Some(self.colourway)) != Some(self.colourway) {
            st.face.clear();
            st.dots.clear();
        }
        if st.dots_at.replace(st.shown) != st.shown {
            st.dots.clear();
        }
        let p = self.colourway.palette();
        let c = g::wheel_centre();
        vec![
            st.face.draw(renderer, bounds.size(), |f| face(f, c, &p, self.colourway.is_light())),
            st.dots.draw(renderer, bounds.size(), |f| dots(f, c, p.ink, st.shown)),
        ]
    }

    fn mouse_interaction(&self, st: &State, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        let over = cursor.position_over(bounds).is_some_and(|p| p.distance(g::wheel_centre() + (bounds.position() - Point::ORIGIN)) <= WHEEL_R);
        match () {
            _ if st.gesture.is_dragging() => mouse::Interaction::Grabbing,
            _ if over => mouse::Interaction::Pointer,
            _ => mouse::Interaction::None,
        }
    }
}

/// Ask for a redraw when the held button's next repeat is due.
fn wake(g: &Gesture) -> canvas::Action<Message> {
    g.next_wake().map_or_else(canvas::Action::capture, canvas::Action::request_redraw_at)
}

/// The still parts: the wheel's lip, its 160° face and inner shade, the four symbols and the centre button.
fn face(f: &mut Frame, c: Point, p: &Palette, light: bool) {
    let disc = Rectangle::new(c - Vector::new(WHEEL_R, WHEEL_R), Size::new(2.0 * WHEEL_R, 2.0 * WHEEL_R));
    // `0 1px 0 rgba(255,255,255,.5)`: a hairline of light under the wheel
    f.fill(&Path::circle(c + Vector::new(0.0, 1.0), WHEEL_R), Color::from_rgba(1.0, 1.0, 1.0, 0.5));
    f.fill(&Path::circle(c, WHEEL_R), linear(disc, 160.0, &[(0.0, p.wheel[0]), (1.0, p.wheel[1])]));
    // `inset 0 2px 5px rgba(0,0,0,.18)`: shade inside the rim, deepest at the top
    for (depth, top, mid, bottom) in [(0.5, 0.13, 0.076, 0.03), (1.5, 0.10, 0.05, 0.02), (2.5, 0.076, 0.03, 0.01), (3.5, 0.05, 0.015, 0.0), (4.5, 0.03, 0.0, 0.0)] {
        let shade = |a: f32| Color::from_rgba(0.0, 0.0, 0.0, a);
        let ring = linear(disc, 180.0, &[(0.0, shade(top)), (0.5, shade(mid)), (1.0, shade(bottom))]);
        f.stroke(&Path::circle(c, WHEEL_R - depth), Stroke { style: canvas::Style::Gradient(ring.into()), width: 1.0, ..Stroke::default() });
    }
    let (shadow, dy) = if light { (Color::from_rgba(1.0, 1.0, 1.0, 0.75), 1.0) } else { (Color::from_rgba(0.0, 0.0, 0.0, 0.3), -1.0) };
    for (at, sym) in [((0.0, -55.5), Symbol::Menu), ((-54.5, 0.0), Symbol::Prev), ((54.5, 0.0), Symbol::Next), ((0.0, 55.5), Symbol::PlayPause)] {
        let at = c + Vector::new(at.0, at.1);
        f.fill(&symbol(sym, at + Vector::new(0.0, dy)), shadow);
        f.fill(&symbol(sym, at), p.ink);
    }
    // the centre button: `0 2px 4px rgba(0,0,0,.18)` below it, `inset 0 1px 0 rgba(255,255,255,.8)` along its top
    let hub = Rectangle::new(c - Vector::new(HUB_R, HUB_R), Size::new(2.0 * HUB_R, 2.0 * HUB_R));
    blurred(f, Color::from_rgba(0.0, 0.0, 0.0, 0.18), 2.0, 6.0, |e| Path::circle(c + Vector::new(0.0, 2.0), HUB_R + e));
    f.fill(&Path::circle(c, HUB_R), linear(hub, 160.0, &[(0.0, p.hub[0]), (1.0, p.hub[1])]));
    let lit = linear(hub, 180.0, &[(0.0, Color::from_rgba(1.0, 1.0, 1.0, 0.8)), (0.3, Color::TRANSPARENT)]);
    f.stroke(&Path::circle(c, HUB_R - 0.5), Stroke { style: canvas::Style::Gradient(lit.into()), width: 1.0, ..Stroke::default() });
}

/// The 60 strobe dots, each 1.7° of the ring between radius 67.25 and 71.25 (the mockup mask's soft 67–67.5 and
/// 71–71.5 edges, halfway), turned by `notches`.
fn dots(f: &mut Frame, c: Point, ink: Color, notches: f32) {
    let turn = notches as f64 * NOTCH;
    let path = Path::new(|b| {
        for i in 0..60 {
            // 0° is straight up, as in the mockup's conic gradient
            let a0 = (turn + i as f64 * NOTCH - PI / 2.0) as f32;
            let a1 = a0 + 1.7_f32.to_radians();
            let at = |r: f32, a: f32| c + Vector::new(r * a.cos(), r * a.sin());
            b.move_to(at(71.25, a0));
            b.arc(Arc { center: c, radius: 71.25, start_angle: Radians(a0), end_angle: Radians(a1) });
            b.line_to(at(67.25, a1));
            b.arc(Arc { center: c, radius: 67.25, start_angle: Radians(a1), end_angle: Radians(a0) });
            b.close();
        }
    });
    f.fill(&path, Color { a: 0.5, ..ink });
}

#[derive(Clone, Copy)]
enum Symbol {
    Menu,
    Prev,
    Next,
    PlayPause,
}

/// The wheel's symbols as shapes about 11 px wide, centred on `at` (fonts would mix in colour emoji).
fn symbol(s: Symbol, at: Point) -> Path {
    let p = |x: f32, y: f32| at + Vector::new(x, y);
    Path::new(|b| {
        let mut rect = |x: f32, y: f32, w: f32, h: f32| {
            b.move_to(p(x, y));
            b.line_to(p(x + w, y));
            b.line_to(p(x + w, y + h));
            b.line_to(p(x, y + h));
            b.close();
        };
        match s {
            Symbol::Menu => {
                for y in [-4.3, -0.8, 2.7] {
                    rect(-5.5, y, 11.0, 1.6);
                }
            }
            Symbol::PlayPause => {
                rect(1.6, -4.0, 1.6, 8.0);
                rect(4.4, -4.0, 1.6, 8.0);
            }
            Symbol::Prev => rect(-5.5, -4.0, 1.6, 8.0),
            Symbol::Next => rect(3.9, -4.0, 1.6, 8.0),
        }
        let mut tri = |tip: f32, base: f32| {
            b.move_to(p(tip, 0.0));
            b.line_to(p(base, -4.0));
            b.line_to(p(base, 4.0));
            b.close();
        };
        match s {
            Symbol::Menu => {}
            Symbol::PlayPause => tri(0.0, -6.0),
            Symbol::Prev => {
                tri(-3.9, 0.8);
                tri(0.8, 5.5);
            }
            Symbol::Next => {
                tri(3.9, -0.8);
                tri(-0.8, -5.5);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn pixels_accumulate() {
        let mut n = Notches::default();
        assert_eq!(n.scroll_pixels(10.0), 0);
        assert_eq!(n.scroll_pixels(10.0), 0);
        assert_eq!(n.scroll_pixels(10.0), 1);
        assert_eq!(n.scroll_pixels(-30.0), -1, "6 px left over, then −30");
    }

    #[test]
    fn lines_are_notches() {
        let mut n = Notches::default();
        assert_eq!(n.scroll_lines(1.0), 1);
        assert_eq!(n.scroll_lines(-3.0), -3);
        assert_eq!(n.scroll_lines(0.5), 0);
        assert_eq!(n.scroll_lines(0.5), 1);
    }

    #[test]
    fn drag_wraps_across_pi() {
        let mut n = Notches::default();
        assert_eq!(n.drag(3.10), 0);
        assert_eq!(n.drag(-3.10), 0, "+4.8° across ±π");
        assert_eq!(n.drag(-3.06), 1, "7.1° in all");
    }

    #[test]
    fn drag_ccw_negative() {
        let mut n = Notches::default();
        assert_eq!(n.drag(0.0), 0);
        assert_eq!(n.drag(-0.22), -2, "−12.6°");
        n.release();
        assert_eq!(n.drag(1.0), 0, "a new drag starts from where it is pressed");
    }

    #[test]
    fn accel_curve() {
        assert_eq!(accel(5.0), 1);
        assert_eq!(accel(18.0), 2);
        assert_eq!(accel(30.0), 3);
    }

    #[test]
    fn hit_sectors() {
        assert_eq!(hit(0.0, -50.0), Some(WheelButton::Menu));
        assert_eq!(hit(-50.0, 0.0), Some(WheelButton::Prev));
        assert_eq!(hit(50.0, 0.0), Some(WheelButton::Next));
        assert_eq!(hit(0.0, 50.0), Some(WheelButton::PlayPause));
        assert_eq!(hit(0.0, 0.0), Some(WheelButton::Centre));
        assert_eq!(hit(80.0, 0.0), None);
    }

    #[test]
    fn short_press_is_a_button_and_a_drag_is_not() {
        let t = Instant::now();
        let mut g = Gesture::default();
        assert!(g.press(0.0, 50.0, t));
        assert_eq!(g.moved(2.0, 51.0), 0);
        assert_eq!(g.release(), Some(WheelButton::PlayPause), "2 px of travel is still a press");

        assert!(g.press(0.0, 50.0, t));
        let quarter = g.moved(-50.0, 0.0); // down → left: clockwise a quarter turn
        assert_eq!(quarter, 15);
        assert_eq!(g.release(), None, "a drag is not a press");

        assert!(g.press(0.0, 10.0, t), "the centre");
        assert_eq!(g.moved(0.0, 40.0), 0, "the centre never turns the wheel");
        assert!(!g.press(90.0, 0.0, t), "off the wheel");
    }

    #[test]
    fn a_held_centre_acts_once() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut g = Gesture::default();
        g.press(0.0, 10.0, t);
        assert_eq!(g.hold(ms(350)), Some(WheelButton::Centre));
        assert_eq!((g.hold(ms(450)), g.hold(ms(2000))), (None, None), "no repeats");
        assert_eq!(g.next_wake(), None, "nothing more to wake for");
        assert_eq!(g.release(), None, "and no click when it is let go");
    }

    #[test]
    fn hold_repeats_and_replaces_the_press() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut g = Gesture::default();
        g.press(50.0, 0.0, t);
        assert_eq!(g.hold(ms(349)), None);
        assert_eq!(g.next_wake(), Some(ms(350)));
        assert_eq!(g.hold(ms(350)), Some(WheelButton::Next));
        assert_eq!(g.hold(ms(400)), None);
        assert_eq!(g.hold(ms(500)), Some(WheelButton::Next));
        assert_eq!(g.next_wake(), Some(ms(650)));
        assert_eq!(g.release(), None, "a hold already acted");
        assert_eq!(g.next_wake(), None);

        g.press(50.0, 0.0, t);
        g.moved(0.0, 50.0);
        assert_eq!(g.hold(ms(400)), None, "a drag never holds");
    }
}
