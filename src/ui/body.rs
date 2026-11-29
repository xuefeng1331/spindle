//! The anodized aluminium body (the compositor draws its shadow): 160° gradient, vertical brush lines, inner light and shade,
//! and the screens' bezels with their blank LCD panels. Drawn once into a cache.
use super::Message;
use super::keys::Action;
use super::draw::{linear, rounded, shrink};
use super::geometry::{self as g, BODY_RADIUS};
use crate::palette::{Colourway, SCREEN_BEZEL, SCREEN_BOTTOM, SCREEN_TOP};
use iced::advanced::image::Handle;
use iced::mouse::{self, Button, Cursor};
use iced::widget::canvas::{self, Event, Frame, Path, Stroke, path::Arc};
use iced::{Color, Point, Radians, Rectangle, Renderer, Size, Theme};
use std::cell::Cell;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

pub struct BodyCanvas {
    pub colourway: Colourway,
    /// How far the library is out, 0 to 1.
    pub open: f32,
    /// The window is being resized with it.
    pub sliding: bool,
    /// A picture covers the pocket's face (drawn by `Face`, under this), so the aluminium starts right of it.
    pub skinned: bool,
}

#[derive(Default)]
pub struct State {
    cache: canvas::Cache,
    drawn: Cell<Option<(Colourway, u32, bool, bool)>>,
}

/// The picture on the pocket's face: the image, where it goes, and its tilt in degrees. A canvas of its own under the
/// body's, because a canvas draws its images over its shapes and the screen's bezel must stay on top.
pub struct Face(pub Option<(Handle, Rectangle, f32)>);

impl canvas::Program<Message> for Face {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        let Some((h, at, tilt)) = &self.0 else { return vec![] };
        let mut f = Frame::new(renderer, bounds.size());
        // on the pocket's face only (the window's rounding cuts its corners); the library's frame stays aluminium
        f.with_clip(g::body(0.0), |f| f.draw_image(*at, canvas::Image::new(h.clone()).rotation(Radians(tilt.to_radians()))));
        vec![f.into_geometry()]
    }
}

impl canvas::Program<Message> for BodyCanvas {
    type State = State;

    fn update(&self, _: &mut State, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<canvas::Action<Message>> {
        let Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) = event else { return None };
        let p = cursor.position_in(bounds)?;
        if g::grip(self.open).contains(p) {
            return Some(canvas::Action::publish(Message::Key(Action::ToggleExpand)).and_capture());
        }
        g::drags_window(p, self.open).then(|| canvas::Action::publish(Message::Drag).and_capture())
    }

    fn mouse_interaction(&self, _: &State, bounds: Rectangle, cursor: Cursor) -> mouse::Interaction {
        match cursor.position_in(bounds) {
            Some(p) if g::grip(self.open).contains(p) => mouse::Interaction::Pointer,
            _ => mouse::Interaction::None,
        }
    }

    fn draw(&self, state: &State, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        let key = (self.colourway, self.open.to_bits(), self.sliding, self.skinned);
        if state.drawn.replace(Some(key)) != Some(key) {
            state.cache.clear();
        }
        vec![state.cache.draw(renderer, bounds.size(), |f| paint(f, self.colourway, self.open, self.sliding, self.skinned))]
    }
}

fn paint(f: &mut Frame, colourway: Colourway, open: f32, sliding: bool, skinned: bool) {
    let body = g::body_painted(open, sliding);
    let p = colourway.palette();
    let from = if skinned { g::BODY_W } else { f32::MIN };
    // shaded across the body itself, so the shading stays put when the slide starts and ends
    if let Some(metal) = cut_rounded(body, BODY_RADIUS, from) {
        f.fill(&metal, linear(g::body(open), 160.0, &[(0.0, p.body[0]), (0.55, p.body[1]), (1.0, p.body[2])]));
    }
    brush(f, body, from, if colourway.is_light() { Color::from_rgba(0.0, 0.0, 0.0, 0.022) } else { Color::from_rgba(1.0, 1.0, 1.0, 0.06) });
    edges(f, body);
    grip(f, open, colourway.is_light());
    bezel(f, g::screen(), f32::MIN);
    let shown = g::library_shown(open);
    if shown.width > 0.0 {
        // the library screen comes out with the edge, its right side first, from under the column's edge
        bezel(f, Rectangle { x: shown.x + shown.width - g::LIB_W, ..g::library() }, shown.x);
    }
}

/// A screen's dark bezel and its blank LCD panel, with anything left of `cut` not drawn.
fn bezel(f: &mut Frame, s: Rectangle, cut: f32) {
    if let Some(p) = cut_rounded(s, 10.0, cut) {
        f.fill(&p, SCREEN_BEZEL);
    }
    let panel = shrink(s, 8.0);
    if let Some(p) = cut_rounded(panel, 5.0, cut) {
        f.fill(&p, linear(panel, 180.0, &[(0.0, SCREEN_TOP), (1.0, SCREEN_BOTTOM)]));
    }
}

/// The part of `r` right of `x`: square where it was cut, rounded elsewhere.
fn cut_rounded(r: Rectangle, radius: f32, x: f32) -> Option<Path> {
    let (part, cut) = right_of(r, x)?;
    let left = if cut { 0.0 } else { radius };
    let radii = iced::border::Radius { top_left: left, bottom_left: left, top_right: radius, bottom_right: radius };
    Some(Path::rounded_rectangle(part.position(), part.size(), radii))
}

/// The part of `r` right of `x`, and whether anything was cut away.
fn right_of(r: Rectangle, x: f32) -> Option<(Rectangle, bool)> {
    let right = r.x + r.width;
    if x >= right {
        return None;
    }
    Some(if x <= r.x { (r, false) } else { (Rectangle { x, width: right - x, ..r }, true) })
}

/// A short slot engraved by the right edge, the handle that opens the library: a shaded groove with a lit lip.
fn grip(f: &mut Frame, open: f32, light: bool) {
    let g = g::grip(open);
    let slot = Rectangle { x: g.x + g.width - 6.0, y: g.y + 17.0, width: 3.0, height: 26.0 };
    let shade = if light { 0.16 } else { 0.32 };
    f.fill(&rounded(slot, 1.5), Color::from_rgba(0.0, 0.0, 0.0, shade));
    let lip = Rectangle { x: slot.x + 3.0, ..slot };
    f.fill(&rounded(Rectangle { width: 1.0, ..lip }, 0.5), Color::from_rgba(1.0, 1.0, 1.0, if light { 0.6 } else { 0.12 }));
}

/// Vertical 1 px lines every 3 px from `from` on, trimmed to the rounded corners.
fn brush(f: &mut Frame, body: Rectangle, from: f32, colour: Color) {
    let r = BODY_RADIUS;
    let mut x = (from - body.x).max(0.0);
    while x < body.width {
        let cx = x + 0.5;
        let d = r - cx.min(body.width - cx).min(r); // how far into a corner this column is
        let inset = r - (r * r - d * d).max(0.0).sqrt();
        f.fill_rectangle(Point::new(body.x + x, body.y + inset), Size::new(1.0, body.height - 2.0 * inset), colour);
        x += 3.0;
    }
}

/// The mockup's inset shadows: a 1 px light line along the top, a faint dark rim, and shade inside the bottom edge.
fn edges(f: &mut Frame, body: Rectangle) {
    let rim = shrink(body, 0.5);
    f.stroke(&rounded(rim, BODY_RADIUS - 0.5), Stroke::default().with_width(1.0).with_color(Color::from_rgba(0.0, 0.0, 0.0, 0.06)));
    for (depth, alpha) in [(0.5, 0.09), (1.5, 0.07), (2.5, 0.045), (3.5, 0.025), (4.5, 0.012)] {
        let r = shrink(body, depth);
        f.stroke(&side(r, BODY_RADIUS - depth, false), Stroke::default().with_width(1.0).with_color(Color::from_rgba(0.0, 0.0, 0.0, alpha)));
    }
    f.stroke(&side(rim, BODY_RADIUS - 0.5, true), Stroke::default().with_width(1.0).with_color(Color::from_rgba(1.0, 1.0, 1.0, 0.7)));
}

/// The top (or bottom) straight edge with the half of each corner arc next to it, so the line fades into the sides.
fn side(r: Rectangle, radius: f32, top: bool) -> Path {
    let arc = |b: &mut canvas::path::Builder, centre: Point, from: f32, to: f32| {
        b.arc(Arc { center: centre, radius, start_angle: Radians(from), end_angle: Radians(to) })
    };
    Path::new(|b| {
        let (l, rt) = (r.x + radius, r.x + r.width - radius);
        if top {
            let y = r.y + radius;
            arc(b, Point::new(l, y), PI + FRAC_PI_4, PI + FRAC_PI_2);
            arc(b, Point::new(rt, y), PI + FRAC_PI_2, 2.0 * PI - FRAC_PI_4);
        } else {
            let y = r.y + r.height - radius;
            arc(b, Point::new(rt, y), FRAC_PI_4, FRAC_PI_2);
            arc(b, Point::new(l, y), FRAC_PI_2, PI - FRAC_PI_4);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Point;

    #[test]
    fn a_screen_coming_out_shows_only_its_right_part() {
        let r = Rectangle::new(Point::new(100.0, 40.0), Size::new(440.0, 374.0));
        assert_eq!(right_of(r, 50.0), Some((r, false)), "all of it");
        assert_eq!(right_of(r, 500.0), Some((Rectangle::new(Point::new(500.0, 40.0), Size::new(40.0, 374.0)), true)));
        assert_eq!(right_of(r, 540.0), None, "none of it yet");
    }
}
