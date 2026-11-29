//! Drawing helpers shared by the canvases: CSS-like gradients, rounded shapes and blurred shadows.
use iced::widget::canvas::{Frame, Path, gradient::Linear};
use iced::{Color, Point, Rectangle, Size, Vector};

/// A CSS-style linear gradient at `deg` (0 = up, 90 = right) across `r`, with the CSS gradient-line length.
pub fn linear(r: Rectangle, deg: f32, stops: &[(f32, Color)]) -> Linear {
    let (s, c) = deg.to_radians().sin_cos();
    let half = (r.width * s.abs() + r.height * c.abs()) / 2.0;
    let dir = Vector::new(s, -c) * half;
    stops.iter().fold(Linear::new(r.center() - dir, r.center() + dir), |l, &(at, colour)| l.add_stop(at, colour))
}

pub fn rounded(r: Rectangle, radius: f32) -> Path {
    Path::rounded_rectangle(r.position(), r.size(), radius.into())
}

pub fn shrink(r: Rectangle, by: f32) -> Rectangle {
    grow(r, -by)
}

pub fn grow(r: Rectangle, by: f32) -> Rectangle {
    Rectangle::new(Point::new(r.x - by, r.y - by), Size::new(r.width + 2.0 * by, r.height + 2.0 * by))
}

/// Complementary error function (Abramowitz–Stegun 7.1.26, error < 1.5e-7).
pub fn erfc(x: f32) -> f32 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let y = t * (0.254_829_6 + t * (-0.284_496_7 + t * (1.421_413_7 + t * (-1.453_152_1 + t * 1.061_405_4))));
    let v = y * (-x * x).exp();
    if x >= 0.0 { v } else { 2.0 - v }
}

/// A Gaussian-edged shadow (σ px) of `colour`, built from nested fills since the canvas has no blur:
/// `shape(e)` is the shadow's shape grown by e px; layers run from e = `from` (outermost) in to −3σ.
pub fn blurred(f: &mut Frame, colour: Color, sigma: f32, from: f32, shape: impl Fn(f32) -> Path) {
    let coverage = |e: f32| colour.a * 0.5 * erfc(e / (sigma * std::f32::consts::SQRT_2));
    let step = (sigma / 10.0).clamp(0.25, 1.0);
    let (mut e, mut below) = (from, 0.0); // `below`: coverage already laid down by the larger layers
    while e > -3.0 * sigma {
        let want = coverage(e - step / 2.0);
        f.fill(&shape(e), Color { a: 1.0 - (1.0 - want) / (1.0 - below), ..colour });
        below = want;
        e -= step;
    }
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
