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
pub const BODY_RADIUS: f32 = 30.0;

/// The whole player is drawn this much bigger than the sizes here (the spec's 1x was small on a 1080p screen).
pub const SCALE: f32 = 1.5;

/// A size in the compositor's pixels, for Hyprland and for pictures drawn at full sharpness.
pub fn screen_px((w, h): (f32, f32)) -> (u32, u32) {
    ((w * SCALE).round() as u32, (h * SCALE).round() as u32)
}

/// The window is the body, nothing round it: the compositor snaps its edges and draws its shadow (a transparent
/// margin for a shadow of our own counted as window, leaving a gap where it snapped to a screen edge).
pub fn pocket_window() -> (f32, f32) {
    (BODY_W, BODY_H)
}

pub fn expanded_window() -> (f32, f32) {
    (PAD + LIB_W + PAD + SCREEN_W + PAD, BODY_H)
}

/// Whether the window isn't the size asked for (pocket or `wide`): something else resized it.
pub fn resized_by_others((w, h): (f32, f32), wide: bool) -> bool {
    let (want_w, want_h) = window(wide);
    (w - want_w).abs() >= 1.0 || (h - want_h).abs() >= 1.0
}

/// The body's corner radius in the compositor's pixels, for the rounding it gives the window.
pub fn radius_px() -> u32 {
    (BODY_RADIUS * SCALE).round() as u32
}

/// The window's size: the pocket player's, or with the library out.
pub fn window(wide: bool) -> (f32, f32) {
    if wide { expanded_window() } else { pocket_window() }
}

/// The window's width with the body `open`: it is the body.
pub fn width_at(open: f32) -> f32 {
    body(open).width
}

/// How far open the body is in a window `w` wide.
pub fn open_of_width(w: f32) -> f32 {
    ((w - BODY_W) / (LIB_W + PAD)).clamp(0.0, 1.0)
}

/// The body's shape as painted: while it slides, aluminium to past the widest window, so whatever the window's width
/// its right side is plain aluminium. Hyprland rounds those corners itself, and a frame it shows before the
/// picture catches up with the window stretches that last column: more aluminium, not the rounded edge.
pub fn body_painted(open: f32, sliding: bool) -> Rectangle {
    let b = body(open);
    if sliding { Rectangle { width: width_at(1.0) + BODY_RADIUS, ..b } } else { b }
}

/// The aluminium body, `open` from 0 (the pocket player) to 1 (the library out): its left edge never moves.
pub fn body(open: f32) -> Rectangle {
    Rectangle::new(Point::ORIGIN, Size::new(BODY_W + open * (LIB_W + PAD), BODY_H))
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
    Rectangle::new(Point::new(PAD + SCREEN_W + PAD, PAD), Size::new(LIB_W, LIB_H))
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

/// The 10 × 60 px grip just inside the body's right edge, half way down: a press opens or closes the library.
pub fn grip(open: f32) -> Rectangle {
    let b = body(open);
    Rectangle { x: b.x + b.width - 10.0, y: b.y + b.height / 2.0 - 30.0, width: 10.0, height: 60.0 }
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
        assert_eq!(screen_px(pocket_window()), (336, 609));
        assert_eq!(screen_px(expanded_window()), (1020, 609));
    }

    #[test]
    fn the_window_is_the_body_so_the_compositor_snaps_and_shadows_the_body_itself() {
        assert_eq!(pocket_window(), (BODY_W, BODY_H));
        assert_eq!(expanded_window(), (680.0, 406.0));
        assert_eq!(body(0.0), Rectangle::new(Point::ORIGIN, Size::new(pocket_window().0, pocket_window().1)));
        assert_eq!(body(1.0), Rectangle::new(Point::ORIGIN, Size::new(expanded_window().0, expanded_window().1)));
    }

    #[test]
    fn the_window_follows_the_body_while_it_slides() {
        assert_eq!(width_at(0.0), pocket_window().0);
        assert_eq!(width_at(1.0), expanded_window().0);
        assert!((open_of_width(width_at(0.3)) - 0.3).abs() < 1e-5);
        assert_eq!((open_of_width(100.0), open_of_width(2000.0)), (0.0, 1.0));
        assert_eq!(body(0.3).width, width_at(0.3), "the body fills the window");
        assert!(body_painted(0.3, true).width >= width_at(1.0) + BODY_RADIUS, "sliding, it covers the widest window, its rounded side past the edge");
        assert_eq!(body_painted(0.3, false), body(0.3));
    }

    #[test]
    fn a_size_nobody_asked_for_is_put_back() {
        assert!(!resized_by_others((224.0, 406.0), false));
        assert!(!resized_by_others((680.4, 406.0), true), "rounding");
        assert!(resized_by_others((680.0, 406.0), false), "the library's size while it should be the pocket's");
        assert!(resized_by_others((240.0, 406.0), false), "dragged wider by its border");
    }

    #[test]
    fn pocket_parts_fill_the_body() {
        assert_eq!(wheel_centre(), Point::new(112.0, 314.0));
        assert_eq!(wheel_centre().y + WHEEL / 2.0 + PAD, BODY_H);
        assert_eq!(record_centre(), Point::new(112.0, 86.0));
        assert_eq!(screen(), Rectangle::new(Point::new(16.0, 16.0), Size::new(SCREEN_W, SCREEN_H)));
    }

    #[test]
    fn the_body_opens_to_the_right_and_its_left_edge_stays() {
        assert_eq!(body(0.5), Rectangle::new(Point::ORIGIN, Size::new(452.0, 406.0)), "halfway");
    }

    #[test]
    fn the_library_rests_right_of_the_column_and_comes_out_with_the_edge() {
        assert_eq!(library(), Rectangle::new(Point::new(224.0, 16.0), Size::new(LIB_W, LIB_H)));
        assert_eq!(library().y + LIB_H + PAD, BODY_H);
        assert_eq!(library().x + LIB_W + PAD, body(1.0).x + body(1.0).width);
        assert_eq!(library_shown(1.0), library());
        assert_eq!(library_shown(0.0).width, 0.0, "closed: none of it shows");
        let half = library_shown(0.5);
        assert_eq!((half.x, half.width), (224.0, 452.0 - 16.0 - 224.0), "up to the moving edge's padding");
    }

    #[test]
    fn grip_sits_just_inside_the_right_edge() {
        assert_eq!(grip(0.0), Rectangle { x: 214.0, y: 173.0, width: 10.0, height: 60.0 });
        assert_eq!(grip(1.0).x, 670.0);
        assert!(!drags_window(Point::new(221.0, 203.0), 0.0), "a press on the grip opens the library instead of dragging");
        assert!(!drags_window(Point::new(676.0, 203.0), 1.0));
    }

    #[test]
    fn press_on_bare_aluminium_drags() {
        let drags = |x, y, open| drags_window(Point::new(x, y), open);
        assert!(drags(6.0, 226.0, 0.0), "beside the wheel");
        assert!(drags(112.0, 227.0, 0.0), "between screen and wheel");
        assert!(!drags(2.0, 2.0, 0.0), "outside the rounded corner");
        assert!(!drags(16.0, 16.0, 0.0), "the screen");
        assert!(!drags(112.0, 314.0, 0.0), "the wheel");
        assert!(!drags(276.0, 226.0, 0.0), "past the closed body");
        assert!(!drags(376.0, 176.0, 1.0), "the library screen");
        assert!(drags(216.0, 276.0, 1.0), "between the column and the library");
        assert!(drags(672.0, 276.0, 1.0), "right of the library");
        assert!(!drags(376.0, 176.0, 0.5), "the part of the library already out");
        assert!(drags(444.0, 276.0, 0.5), "the moving edge's padding");
    }
}
