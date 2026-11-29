//! Sizes in logical px, from the spec's pocket player geometry. Positions are in window coordinates.
use iced::{Point, Rectangle, Size, Vector};

pub const BODY_W: f32 = 224.0;
pub const BODY_H: f32 = 406.0;
pub const PAD: f32 = 16.0;
pub const SCREEN_W: f32 = 192.0;
pub const SCREEN_H: f32 = 200.0;
pub const GAP: f32 = 22.0;
pub const WHEEL: f32 = 152.0;
pub const HUB: f32 = 56.0;
pub const RECORD: f32 = 104.0;
pub const LABEL_FRAC: f32 = 0.44;
pub const LIB_W: f32 = 440.0;
pub const LIB_H: f32 = 374.0;
/// Transparent room around the body for its shadow.
pub const MARGIN: f32 = 24.0;
pub const BODY_RADIUS: f32 = 30.0;

/// The whole player is drawn this much bigger than the sizes here (the spec's 1x was small on a 1080p screen).
pub const SCALE: f32 = 1.5;

/// A size in the compositor's pixels, for Hyprland and for pictures drawn at full sharpness.
pub fn screen_px((w, h): (f32, f32)) -> (u32, u32) {
    ((w * SCALE).round() as u32, (h * SCALE).round() as u32)
}

pub fn pocket_window() -> (f32, f32) {
    (BODY_W + 2.0 * MARGIN, BODY_H + 2.0 * MARGIN)
}

pub fn expanded_window() -> (f32, f32) {
    (PAD + LIB_W + PAD + SCREEN_W + PAD + 2.0 * MARGIN, BODY_H + 2.0 * MARGIN)
}

/// The aluminium body.
pub fn body(expanded: bool) -> Rectangle {
    let (w, h) = if expanded { expanded_window() } else { pocket_window() };
    Rectangle::new(Point::new(MARGIN, MARGIN), Size::new(w - 2.0 * MARGIN, h - 2.0 * MARGIN))
}

/// Where the pocket player's column (screen over wheel) starts: it never moves inside the body's right end.
fn column(expanded: bool) -> Point {
    body(expanded).position() + Vector::new(if expanded { PAD + LIB_W + PAD } else { PAD }, PAD)
}

/// The now-playing screen, bezel included.
pub fn screen(expanded: bool) -> Rectangle {
    Rectangle::new(column(expanded), Size::new(SCREEN_W, SCREEN_H))
}

/// The library screen, bezel included; only shown when expanded.
pub fn library() -> Rectangle {
    Rectangle::new(Point::new(MARGIN + PAD, MARGIN + PAD), Size::new(LIB_W, LIB_H))
}

/// The record on the now-playing screen: centred, 10 px below the panel's top (inside the 8 px bezel).
pub fn record_centre(expanded: bool) -> Point {
    column(expanded) + Vector::new(SCREEN_W / 2.0, 8.0 + 10.0 + RECORD / 2.0)
}

pub fn wheel_centre(expanded: bool) -> Point {
    column(expanded) + Vector::new(SCREEN_W / 2.0, SCREEN_H + GAP + WHEEL / 2.0)
}

/// Whether `p` lies inside the rounded rectangle `r` with corner radius `radius`.
pub fn in_rounded(r: Rectangle, radius: f32, p: Point) -> bool {
    if !r.contains(p) {
        return false;
    }
    let cx = p.x.clamp(r.x + radius, r.x + r.width - radius);
    let cy = p.y.clamp(r.y + radius, r.y + r.height - radius);
    p.distance(Point::new(cx, cy)) <= radius
}

/// The 10 × 60 px grip centred on the body's left edge: a press expands or collapses the library.
pub fn grip(expanded: bool) -> Rectangle {
    let b = body(expanded);
    Rectangle { x: b.x - 5.0, y: b.y + b.height / 2.0 - 30.0, width: 10.0, height: 60.0 }
}

/// A left press here moves the window: bare aluminium, not a screen, the wheel or the grip.
pub fn drags_window(p: Point, expanded: bool) -> bool {
    in_rounded(body(expanded), BODY_RADIUS, p)
        && !grip(expanded).contains(p)
        && !screen(expanded).contains(p)
        && !(expanded && library().contains(p))
        && p.distance(wheel_centre(expanded)) > WHEEL / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_is_drawn_one_and_a_half_times_the_spec() {
        assert_eq!(screen_px(pocket_window()), (408, 681));
        assert_eq!(screen_px(expanded_window()), (1092, 681));
    }

    #[test]
    fn window_sizes() {
        assert_eq!(pocket_window(), (272.0, 454.0));
        assert_eq!(expanded_window(), (728.0, 454.0));
    }

    #[test]
    fn pocket_parts_fill_the_body() {
        assert_eq!(wheel_centre(false), Point::new(136.0, 338.0));
        assert_eq!(wheel_centre(false).y + WHEEL / 2.0 + PAD, MARGIN + BODY_H);
        // expanding adds the library to the left; the pocket column keeps its place from the body's right edge
        let right = |e| body(e).x + body(e).width - screen(e).x;
        assert_eq!(right(true), right(false));
        assert_eq!(library().y + LIB_H + PAD, MARGIN + BODY_H);
        assert_eq!(record_centre(false), Point::new(136.0, 110.0));
    }

    #[test]
    fn grip_sits_on_the_left_edge() {
        assert_eq!(grip(false), Rectangle { x: 19.0, y: 197.0, width: 10.0, height: 60.0 });
        assert_eq!(grip(true), grip(false), "the body's left edge doesn't move inside the window");
        assert!(!drags_window(Point::new(26.0, 227.0), false), "a press on the grip expands instead of dragging");
    }

    #[test]
    fn press_on_bare_aluminium_drags() {
        let drags = |x, y, e| drags_window(Point::new(x, y), e);
        assert!(drags(30.0, 250.0, false), "beside the wheel");
        assert!(drags(136.0, 251.0, false), "between screen and wheel");
        assert!(!drags(10.0, 250.0, false), "the transparent margin");
        assert!(!drags(26.0, 26.0, false), "outside the rounded corner");
        assert!(!drags(40.0, 40.0, false), "the screen");
        assert!(!drags(136.0, 338.0, false), "the wheel");
        assert!(!drags(200.0, 200.0, true), "the library screen");
        assert!(drags(30.0, 250.0, true), "the library screen's left side");
        assert!(drags(488.0, 300.0, true), "between the library and the wheel");
    }
}
