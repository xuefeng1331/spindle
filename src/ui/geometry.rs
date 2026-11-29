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

/// The aluminium body, `open` from 0 (the pocket player) to 1 (the library out): its left edge never moves.
pub fn body(open: f32) -> Rectangle {
    Rectangle::new(Point::new(MARGIN, MARGIN), Size::new(BODY_W + open * (LIB_W + PAD), BODY_H))
}

/// Where the pocket player's column (screen over wheel) starts.
fn column() -> Point {
    body(0.0).position() + Vector::new(PAD, PAD)
}

/// The now-playing screen, bezel included.
pub fn screen() -> Rectangle {
    Rectangle::new(column(), Size::new(SCREEN_W, SCREEN_H))
}

/// The library screen, bezel included, where it rests with the library out.
pub fn library() -> Rectangle {
    Rectangle::new(Point::new(MARGIN + PAD + SCREEN_W + PAD, MARGIN + PAD), Size::new(LIB_W, LIB_H))
}

/// The part of the library screen showing while the body is `open`: it comes out from under the column's edge.
pub fn library_shown(open: f32) -> Rectangle {
    let (lib, b) = (library(), body(open));
    let right = (b.x + b.width - PAD).min(lib.x + lib.width);
    Rectangle { width: (right - lib.x).max(0.0), ..lib }
}

/// The record on the now-playing screen: centred, 10 px below the panel's top (inside the 8 px bezel).
pub fn record_centre() -> Point {
    column() + Vector::new(SCREEN_W / 2.0, 8.0 + 10.0 + RECORD / 2.0)
}

pub fn wheel_centre() -> Point {
    column() + Vector::new(SCREEN_W / 2.0, SCREEN_H + GAP + WHEEL / 2.0)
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

/// The 10 × 60 px grip centred on the body's right edge: a press opens or closes the library.
pub fn grip(open: f32) -> Rectangle {
    let b = body(open);
    Rectangle { x: b.x + b.width - 5.0, y: b.y + b.height / 2.0 - 30.0, width: 10.0, height: 60.0 }
}

/// A left press here moves the window: bare aluminium, not a screen, the wheel or the grip.
pub fn drags_window(p: Point, open: f32) -> bool {
    in_rounded(body(open), BODY_RADIUS, p)
        && !grip(open).contains(p)
        && !screen().contains(p)
        && !library_shown(open).contains(p)
        && p.distance(wheel_centre()) > WHEEL / 2.0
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
        assert_eq!(wheel_centre(), Point::new(136.0, 338.0));
        assert_eq!(wheel_centre().y + WHEEL / 2.0 + PAD, MARGIN + BODY_H);
        assert_eq!(record_centre(), Point::new(136.0, 110.0));
        assert_eq!(screen(), Rectangle::new(Point::new(40.0, 40.0), Size::new(SCREEN_W, SCREEN_H)));
    }

    #[test]
    fn the_body_opens_to_the_right_and_its_left_edge_stays() {
        assert_eq!(body(0.0), Rectangle::new(Point::new(24.0, 24.0), Size::new(224.0, 406.0)));
        assert_eq!(body(1.0), Rectangle::new(Point::new(24.0, 24.0), Size::new(680.0, 406.0)));
        assert_eq!(body(0.5).width, 452.0, "halfway");
        assert_eq!(body(1.0).x + body(1.0).width + MARGIN, expanded_window().0);
        assert_eq!(body(0.0).x + body(0.0).width + MARGIN, pocket_window().0);
    }

    #[test]
    fn the_library_rests_right_of_the_column_and_comes_out_with_the_edge() {
        assert_eq!(library(), Rectangle::new(Point::new(248.0, 40.0), Size::new(LIB_W, LIB_H)));
        assert_eq!(library().y + LIB_H + PAD, MARGIN + BODY_H);
        assert_eq!(library().x + LIB_W + PAD, body(1.0).x + body(1.0).width);
        assert_eq!(library_shown(1.0), library());
        assert_eq!(library_shown(0.0).width, 0.0, "closed: none of it shows");
        let half = library_shown(0.5);
        assert_eq!((half.x, half.width), (248.0, 452.0 + 24.0 - 16.0 - 248.0), "up to the moving edge's padding");
    }

    #[test]
    fn grip_rides_the_right_edge() {
        assert_eq!(grip(0.0), Rectangle { x: 243.0, y: 197.0, width: 10.0, height: 60.0 });
        assert_eq!(grip(1.0).x, 699.0);
        assert!(!drags_window(Point::new(245.0, 227.0), 0.0), "a press on the grip opens the library instead of dragging");
        assert!(!drags_window(Point::new(701.0, 227.0), 1.0));
    }

    #[test]
    fn press_on_bare_aluminium_drags() {
        let drags = |x, y, open| drags_window(Point::new(x, y), open);
        assert!(drags(30.0, 250.0, 0.0), "beside the wheel");
        assert!(drags(136.0, 251.0, 0.0), "between screen and wheel");
        assert!(!drags(10.0, 250.0, 0.0), "the transparent margin");
        assert!(!drags(26.0, 26.0, 0.0), "outside the rounded corner");
        assert!(!drags(40.0, 40.0, 0.0), "the screen");
        assert!(!drags(136.0, 338.0, 0.0), "the wheel");
        assert!(!drags(300.0, 250.0, 0.0), "past the closed body");
        assert!(!drags(400.0, 200.0, 1.0), "the library screen");
        assert!(drags(240.0, 300.0, 1.0), "between the column and the library");
        assert!(drags(696.0, 300.0, 1.0), "right of the library");
        assert!(!drags(400.0, 200.0, 0.5), "the part of the library already out");
        assert!(drags(468.0, 300.0, 0.5), "the moving edge's padding");
    }
}
