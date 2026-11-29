//! The anodized aluminium body: drop shadow, 160° gradient, vertical brush lines, inner light and shade,
//! and the screens' bezels with their blank LCD panels. Drawn once into a cache.
use super::Message;
use super::geometry::{self as g, BODY_RADIUS};
use crate::palette::{Colourway, SCREEN_BEZEL, SCREEN_BOTTOM, SCREEN_TOP};
use iced::mouse::{self, Button, Cursor};
use iced::widget::canvas::{self, Event, Frame, Path, Stroke, gradient::Linear, path::Arc};
use iced::{Color, Point, Radians, Rectangle, Renderer, Size, Theme, Vector};
use std::cell::Cell;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI};

pub struct BodyCanvas {
    pub colourway: Colourway,
    pub expanded: bool,
}

#[derive(Default)]
pub struct State {
    cache: canvas::Cache,
    drawn: Cell<Option<(Colourway, bool)>>,
}

impl canvas::Program<Message> for BodyCanvas {
    type State = State;

    fn update(&self, _: &mut State, event: &Event, bounds: Rectangle, cursor: Cursor) -> Option<canvas::Action<Message>> {
        let Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) = event else { return None };
        let p = cursor.position_in(bounds)?;
        g::drags_window(p, self.expanded).then(|| canvas::Action::publish(Message::Drag).and_capture())
    }

    fn draw(&self, state: &State, renderer: &Renderer, _: &Theme, bounds: Rectangle, _: Cursor) -> Vec<canvas::Geometry> {
        let key = (self.colourway, self.expanded);
        if state.drawn.replace(Some(key)) != Some(key) {
            state.cache.clear();
        }
        vec![state.cache.draw(renderer, bounds.size(), |f| paint(f, self.colourway, self.expanded))]
    }
}

fn paint(f: &mut Frame, colourway: Colourway, expanded: bool) {
    let body = g::body(expanded);
    let p = colourway.palette();
    shadow(f, body);
    f.fill(&rounded(body, BODY_RADIUS), linear(body, 160.0, &[(0.0, p.body[0]), (0.55, p.body[1]), (1.0, p.body[2])]));
    brush(f, body, if colourway.is_light() { Color::from_rgba(0.0, 0.0, 0.0, 0.022) } else { Color::from_rgba(1.0, 1.0, 1.0, 0.06) });
    edges(f, body);
    let mut screens = vec![g::screen(expanded)];
    if expanded {
        screens.push(g::library());
    }
    for s in screens {
        f.fill(&rounded(s, 10.0), SCREEN_BEZEL);
        let panel = shrink(s, 8.0);
        f.fill(&rounded(panel, 5.0), linear(panel, 180.0, &[(0.0, SCREEN_TOP), (1.0, SCREEN_BOTTOM)]));
    }
}

/// The mockup's `0 18px 30px -14px rgba(20,25,35,.5)`: a box 14 px smaller than the body, 18 px lower, blurred.
/// The canvas has no blur, so nested rounded fills build the Gaussian edge, ending inside the window's margin.
fn shadow(f: &mut Frame, body: Rectangle) {
    let core = Rectangle { y: body.y + 14.0 + 18.0, ..shrink(body, 14.0) };
    let (sigma, step) = (11.0_f32, 1.0_f32);
    let target = |e: f32| 0.5 * 0.5 * erfc(e / (sigma * std::f32::consts::SQRT_2));
    let mut below = 0.0; // coverage already laid down by the larger layers
    let mut e = g::MARGIN - (core.y + core.height - body.y - body.height); // the margin left below the core
    while e > -3.0 * sigma {
        let want = target(e - step / 2.0);
        let a = 1.0 - (1.0 - want) / (1.0 - below);
        f.fill(&rounded(grow(core, e), (16.0 + e).max(0.0)), Color::from_rgba(20.0 / 255.0, 25.0 / 255.0, 35.0 / 255.0, a));
        below = want;
        e -= step;
    }
}

/// Vertical 1 px lines every 3 px, trimmed to the rounded corners.
fn brush(f: &mut Frame, body: Rectangle, colour: Color) {
    let r = BODY_RADIUS;
    let mut x = 0.0;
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

/// A CSS-style linear gradient at `deg` (0 = up, 90 = right) across `r`, with the CSS gradient-line length.
fn linear(r: Rectangle, deg: f32, stops: &[(f32, Color)]) -> Linear {
    let (s, c) = deg.to_radians().sin_cos();
    let half = (r.width * s.abs() + r.height * c.abs()) / 2.0;
    let dir = Vector::new(s, -c) * half;
    stops.iter().fold(Linear::new(r.center() - dir, r.center() + dir), |l, &(at, colour)| l.add_stop(at, colour))
}

fn rounded(r: Rectangle, radius: f32) -> Path {
    Path::rounded_rectangle(r.position(), r.size(), radius.into())
}

fn shrink(r: Rectangle, by: f32) -> Rectangle {
    grow(r, -by)
}

fn grow(r: Rectangle, by: f32) -> Rectangle {
    Rectangle::new(Point::new(r.x - by, r.y - by), Size::new(r.width + 2.0 * by, r.height + 2.0 * by))
}

/// Complementary error function (Abramowitz–Stegun 7.1.26, error < 1.5e-7).
fn erfc(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let y = t * (0.254_829_6 + t * (-0.284_496_7 + t * (1.421_413_7 + t * (-1.453_152_1 + t * 1.061_405_4))));
    let v = y * (-x * x).exp();
    if x >= 0.0 { v } else { 2.0 - v }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erfc_matches_known_values() {
        for (x, want) in [(0.0, 1.0), (0.5, 0.479_500), (1.0, 0.157_299), (-1.0, 1.842_701), (2.0, 0.004_678)] {
            assert!((erfc(x) - want).abs() < 1e-5, "erfc({x}) = {}", erfc(x));
        }
    }
}
