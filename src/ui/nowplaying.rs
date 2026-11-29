//! The now-playing screen: record, title and artist, progress bar, times, the power and repeat icons, and the volume overlay.
use super::keys::Action;
use super::wheel::WheelButton;
use super::{Message, geometry as g};
use crate::config::Repeat;
use crate::palette::SCREEN_TEXT;
use iced::alignment::Horizontal;
use iced::mouse::{self, Cursor};
use iced::widget::canvas::{Event, Frame, LineCap, Path, Stroke, path::Arc};
use iced::widget::text::{LineHeight, Wrapping};
use iced::widget::{Space, canvas, column, container, mouse_area, row, stack, text};
use iced::{Color, Element, Font, Length, Padding, Point, Rectangle, Renderer, Size, Theme, font};
use std::time::{Duration, Instant};

/// `m:ss`, or `h:mm:ss` from an hour.
pub fn clock(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", s / 60 % 60, s % 60),
    }
}

/// Seconds per repeat while ⏮ or ⏭ is held: 5, rising evenly to 30 over the first 2 s.
pub fn hold_step(held_secs: f64) -> f64 {
    5.0 + 25.0 * (held_secs / 2.0).clamp(0.0, 1.0)
}

/// ⏮ or ⏭ held down: seeking back or forward on each repeat.
#[derive(Debug, Clone, Copy)]
pub struct Hold {
    button: WheelButton,
    song: Option<usize>,
    first: Instant,
    last: Instant,
    /// Where the seeks have got to (the engine's position lags a repeat behind).
    pub target: f64,
}

impl Hold {
    /// The next repeat: it continues `prev` when that was the same button on the same song a moment ago, and otherwise
    /// starts again from `pos` (so a hold that runs off the end carries on from the next song's start).
    pub fn next(prev: Option<Hold>, button: WheelButton, song: Option<usize>, pos: f64, now: Instant) -> Hold {
        // repeats come every 150 ms
        let (first, from) = match prev {
            Some(h) if h.button == button && h.song == song && now - h.last < Duration::from_millis(300) => (h.first, h.target),
            _ => (now, pos),
        };
        let sign = if button == WheelButton::Prev { -1.0 } else { 1.0 };
        Hold { button, song, first, last: now, target: from + sign * hold_step((now - first).as_secs_f64()) }
    }
}

/// The song's length to show: the library's, since the engine pads lengths it can only estimate.
pub fn length(library_secs: f64, engine_secs: f64) -> f64 {
    if library_secs > 0.0 { library_secs } else { engine_secs }
}

/// What the screen shows.
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub pos_secs: f64,
    /// 0 when nothing is loaded: no bar or times then.
    pub length_secs: f64,
    pub accent: Color,
    /// Shown instead of title and artist for a moment after the volume changes.
    pub volume: Option<(f32, bool)>,
    /// The repeat icon in the corner, and whether to show the mode instead of title and artist for a moment.
    pub repeat: Repeat,
    pub repeat_shown: bool,
    /// The lyric line being sung, under the artist.
    pub line: Option<String>,
}

const SEMIBOLD: Font = Font { family: font::Family::Name(super::FAMILY), weight: font::Weight::Semibold, ..Font::DEFAULT };

/// The screen's text and bar, laid over the panel (the record is its own layer above the title).
pub fn view<'a>(np: NowPlaying) -> Element<'a, Message> {
    let line = |s: String, size: f32, lh: f32| text(s).size(size).line_height(LineHeight::Relative(lh)).wrapping(Wrapping::None).width(Length::Fill).align_x(Horizontal::Center);
    // a lyric line needs 12 px the screen doesn't have: the lines above and below it close up to make room
    let tight = np.line.is_some() && np.volume.is_none() && !np.repeat_shown;
    let lh = |normal: f32| if tight { 1.0 } else { normal };
    let middle: Element<'a, Message> = match np.volume {
        Some((v, muted)) => column![
            line(if muted { "Muted".into() } else { format!("Volume {} %", (v * 100.0).round()) }, 13.0, 1.15).font(SEMIBOLD),
            container(canvas(Bar { frac: if muted { 0.0 } else { v }, accent: np.accent, length_secs: 0.0 }).width(Length::Fixed(96.0)).height(Length::Fixed(9.0)))
                .center_x(Length::Fill),
        ]
        .into(),
        None if np.repeat_shown => line(format!("Repeat: {}", super::settings::repeat_name(np.repeat)), 13.0, 1.15).font(SEMIBOLD).into(),
        None => {
            let lyric: Element<'a, Message> = match np.line.filter(|_| tight) {
                Some(l) => container(line(l, 10.0, 1.2).color(Color { a: 0.55, ..SCREEN_TEXT })).clip(true).into(),
                None => Space::new().into(),
            };
            column![line(np.title, 13.0, lh(1.15)).font(SEMIBOLD), line(np.artist, 11.0, lh(1.3)).color(Color { a: 0.7, ..SCREEN_TEXT }), lyric].into()
        }
    };
    let bottom: Element<'a, Message> = if np.length_secs > 0.0 {
        let times = row![
            tabular(clock(np.pos_secs), lh(1.3)),
            Space::new().width(Length::Fill),
            tabular(format!("-{}", clock(np.length_secs - np.pos_secs)), lh(1.3)),
        ];
        column![
            canvas(Bar { frac: (np.pos_secs / np.length_secs).clamp(0.0, 1.0) as f32, accent: np.accent, length_secs: np.length_secs })
                .width(Length::Fill)
                .height(Length::Fixed(9.0)),
            times,
        ]
        .into()
    } else {
        Space::new().into()
    };
    let panel = g::screen();
    let content = column![Space::new().height(Length::Fixed(g::RECORD + 8.0)), middle, Space::new().height(Length::Fill), bottom]
        .padding(Padding { top: 10.0, right: 10.0, bottom: 8.0, left: 10.0 })
        .width(Length::Fixed(panel.width - 16.0))
        .height(Length::Fixed(panel.height - 16.0));
    // top right beside the record; a click goes Off → All → One
    let icon = canvas(RepeatIcon { repeat: np.repeat, accent: np.accent }).width(Length::Fixed(ICON)).height(Length::Fixed(ICON));
    let icon = mouse_area(container(icon).padding(5)).on_press(Message::Key(Action::Repeat)).interaction(mouse::Interaction::Pointer);
    let corner = Padding { top: panel.y + 8.0 + 2.0, left: panel.x + panel.width - 8.0 - 2.0 - (ICON + 10.0), ..Padding::ZERO };
    // top left, its mirror: a click quits
    let power = canvas(PowerIcon).width(Length::Fixed(ICON)).height(Length::Fixed(ICON));
    let power = mouse_area(container(power).padding(5)).on_press(Message::Quit).interaction(mouse::Interaction::Pointer);
    let left = Padding { top: corner.top, left: panel.x + 8.0 + 2.0, ..Padding::ZERO };
    stack![
        container(content).padding(Padding { top: panel.y + 8.0, left: panel.x + 8.0, ..Padding::ZERO }),
        container(icon).padding(corner),
        container(power).padding(left),
    ]
    .into()
}

const ICON: f32 = 16.0;

/// ⏻, as faint as the repeat icon when it's off.
struct PowerIcon;

impl canvas::Program<Message> for PowerIcon {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        use std::f32::consts::PI;
        let mut f = Frame::new(renderer, bounds.size());
        let (c, r) = (f.center(), 5.5);
        let pen = Stroke::default().with_width(1.6).with_color(Color { a: 0.3, ..SCREEN_TEXT }).with_line_cap(LineCap::Round);
        // the ring, open at the top where the bar comes down into it
        let (from, to) = (-PI / 2.0 + 0.75, 1.5 * PI - 0.75);
        f.stroke(&Path::new(|b| b.arc(Arc { center: c, radius: r, start_angle: iced::Radians(from), end_angle: iced::Radians(to) })), pen);
        f.stroke(&Path::line(Point::new(c.x, c.y - r - 1.0), Point::new(c.x, c.y - 0.5)), pen);
        vec![f.into_geometry()]
    }
}

/// ↻: faint when off, in the accent when on, with a 1 inside when it repeats one song.
struct RepeatIcon {
    repeat: Repeat,
    accent: Color,
}

impl canvas::Program<Message> for RepeatIcon {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        use std::f32::consts::PI;
        let mut f = Frame::new(renderer, bounds.size());
        let (c, r) = (f.center(), 5.5);
        let ink = if self.repeat == Repeat::Off { Color { a: 0.3, ..SCREEN_TEXT } } else { self.accent };
        // clockwise from just right of the top round to just left of it, the gap at the top
        let (from, to) = (-PI / 2.0 + 0.45, 1.5 * PI - 0.6);
        f.stroke(&Path::new(|b| b.arc(Arc { center: c, radius: r, start_angle: iced::Radians(from), end_angle: iced::Radians(to) })), Stroke::default().with_width(1.6).with_color(ink));
        // the arrowhead at the end, pointing on round
        let (sin, cos) = to.sin_cos();
        let (end, out, on) = (Point::new(c.x + r * cos, c.y + r * sin), (cos, sin), (-sin, cos));
        let at = |along: f32, across: f32| Point::new(end.x + on.0 * along + out.0 * across, end.y + on.1 * along + out.1 * across);
        f.fill(&Path::new(|b| {
            b.move_to(at(2.6, 0.0));
            b.line_to(at(-0.8, 2.4));
            b.line_to(at(-0.8, -2.4));
            b.close();
        }), ink);
        if self.repeat == Repeat::One {
            f.fill_text(canvas::Text {
                content: "1".into(),
                position: c,
                color: ink,
                size: 7.5.into(),
                font: SEMIBOLD,
                align_x: iced::widget::text::Alignment::Center,
                align_y: iced::alignment::Vertical::Center,
                ..canvas::Text::default()
            });
        }
        vec![f.into_geometry()]
    }
}

/// Times in fixed-width cells, so the digits don't shift as they count (Barlow's figures are proportional).
fn tabular<'a>(s: String, lh: f32) -> Element<'a, Message> {
    const SIZE: f32 = 9.0;
    let cell = |c: char| {
        let w = if c.is_ascii_digit() { 0.51 } else { 0.36 };
        text(c.to_string()).size(SIZE).line_height(LineHeight::Relative(lh)).color(Color { a: 0.65, ..SCREEN_TEXT }).width(Length::Fixed(w * SIZE)).align_x(Horizontal::Center)
    };
    row(s.chars().map(|c| cell(c).into())).into()
}

/// A 3 px bar in a 9 px tall strip. With a length it is the progress bar: click or drag to seek.
struct Bar {
    frac: f32,
    accent: Color,
    length_secs: f64,
}

#[derive(Default)]
struct BarState {
    /// While dragging: where the hand is (0..1), and when the last seek went out.
    drag: Option<(f32, Option<Instant>)>,
}

/// Seeks while dragging go out at most this often; the release always sends the last one.
const DRAG_SEEK_EVERY: Duration = Duration::from_millis(50);

impl canvas::Program<Message> for Bar {
    type State = BarState;

    fn update(&self, st: &mut BarState, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<canvas::Action<Message>> {
        if self.length_secs <= 0.0 {
            return None;
        }
        let frac_at = |p: Point| ((p.x - bounds.x) / bounds.width).clamp(0.0, 1.0);
        let seek = |f: f32| canvas::Action::publish(Message::Seek(f as f64 * self.length_secs)).and_capture();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let f = frac_at(cursor.position_over(bounds)?);
                st.drag = Some((f, Some(Instant::now())));
                Some(seek(f))
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let (f, last) = st.drag.as_mut()?;
                *f = frac_at(*position);
                if last.is_none_or(|t| t.elapsed() >= DRAG_SEEK_EVERY) {
                    *last = Some(Instant::now());
                    Some(seek(*f))
                } else {
                    // the bar follows the hand now; the next move or the release sends the seek
                    Some(canvas::Action::request_redraw().and_capture())
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                let (f, _) = st.drag.take()?;
                Some(seek(f))
            }
            _ => None,
        }
    }

    fn draw(&self, st: &BarState, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        let frac = st.drag.map_or(self.frac, |(f, _)| f);
        let y = (bounds.height - 3.0) / 2.0;
        let bar = |f: &mut Frame, w: f32, c: Color| f.fill(&Path::rounded_rectangle(Point::new(0.0, y), Size::new(w, 3.0), 2.0.into()), c);
        bar(&mut f, bounds.width, Color { a: 0.16, ..SCREEN_TEXT });
        if frac > 0.0 {
            bar(&mut f, (bounds.width * frac).max(3.0), self.accent);
        }
        vec![f.into_geometry()]
    }

    fn mouse_interaction(&self, st: &BarState, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        if self.length_secs > 0.0 && (st.drag.is_some() || cursor.is_over(bounds)) { mouse::Interaction::Pointer } else { mouse::Interaction::None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_formats() {
        assert_eq!(clock(0.0), "0:00");
        assert_eq!(clock(65.4), "1:05");
        assert_eq!(clock(599.99), "9:59");
        assert_eq!(clock(5942.0), "1:39:02", "the 99-minute mixes");
        assert_eq!(clock(-3.0), "0:00");
    }

    #[test]
    fn holding_seeks_faster_over_two_seconds() {
        assert_eq!(hold_step(0.0), 5.0);
        assert_eq!(hold_step(1.0), 17.5);
        assert_eq!(hold_step(2.0), 30.0);
        assert_eq!(hold_step(9.0), 30.0);
    }

    #[test]
    fn length_prefers_the_library() {
        assert_eq!(length(201.2, 210.0), 201.2, "the engine pads lengths it has to estimate");
        assert_eq!(length(0.0, 210.0), 210.0);
    }

    #[test]
    fn hold_repeats_seek_further_and_further() {
        let t0 = Instant::now();
        let h = Hold::next(None, WheelButton::Next, Some(3), 60.0, t0);
        assert_eq!(h.target, 65.0);
        let h = Hold::next(Some(h), WheelButton::Next, Some(3), 61.0, t0 + Duration::from_millis(150));
        assert_eq!(h.target, 65.0 + 6.875, "follows its own target, not the engine's lagging position");
        let h = Hold::next(Some(h), WheelButton::Prev, Some(3), 80.0, t0 + Duration::from_millis(300));
        assert_eq!(h.target, 75.0, "the other button starts a new hold");
    }

    #[test]
    fn a_hold_that_runs_into_the_next_song_starts_from_its_beginning() {
        let t0 = Instant::now();
        let h = Hold::next(None, WheelButton::Next, Some(3), 230.0, t0);
        let h = Hold::next(Some(h), WheelButton::Next, Some(4), 0.1, t0 + Duration::from_millis(150));
        assert_eq!(h.target, 5.1);
    }

    #[test]
    fn a_pause_between_repeats_starts_a_new_hold() {
        let t0 = Instant::now();
        let h = Hold::next(None, WheelButton::Next, Some(3), 60.0, t0);
        let h = Hold::next(Some(h), WheelButton::Next, Some(3), 70.0, t0 + Duration::from_millis(900));
        assert_eq!(h.target, 75.0);
    }
}
