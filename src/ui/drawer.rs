//! How far the library is asked to be out: 0 the pocket player, 1 the library open. It eases toward where it was
//! asked to be, and the window is resized to it on every frame, its top-left held: the window is always the body,
//! so the compositor's shadow and snapping hug it all the way.
use std::time::{Duration, Instant};

pub const SLIDE: Duration = Duration::from_millis(240);
/// About a frame.
pub const FRAME: Duration = Duration::from_millis(16);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Still,
    Sliding(Instant),
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Drawer {
    from: f32,
    phase: Phase,
}

impl Drawer {
    /// Where it is when it should end up `open`.
    pub fn at(&self, now: Instant, open: bool) -> f32 {
        let to = if open { 1.0 } else { 0.0 };
        match self.phase {
            Phase::Still => to,
            Phase::Sliding(start) => {
                let t = (now.saturating_duration_since(start).as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
                self.from + (to - self.from) * (1.0 - (1.0 - t).powi(3))
            }
        }
    }

    /// Asked to end up `open` from wherever it is now.
    pub fn turn(&mut self, now: Instant, open: bool) {
        self.from = self.at(now, !open);
        self.phase = Phase::Sliding(now);
    }

    /// Moves time on; true once, when a slide has just finished.
    pub fn step(&mut self, now: Instant) -> bool {
        match self.phase {
            Phase::Sliding(start) if now.saturating_duration_since(start) >= SLIDE => {
                self.phase = Phase::Still;
                return true;
            }
            _ => {}
        }
        false
    }

    /// How far open to draw it in a window `window_open` open: as far as the window is, but closing, as far as it
    /// will be next frame, because Hyprland shrinks the window before the next picture comes and would cut the
    /// library off at its edge.
    pub fn shown(&self, now: Instant, open: bool, window_open: f32) -> f32 {
        window_open.min(self.at(now + FRAME, open))
    }

    /// How far open to make the window, `drawn` being the last picture's: where the slide is, but closing, no
    /// smaller than that picture, or Hyprland would cut the library off at the edge until the next one comes.
    pub fn window_open(&self, now: Instant, open: bool, drawn: f32) -> f32 {
        let at = self.at(now, open);
        if open || !self.moving() { at } else { at.max(drawn) }
    }

    pub fn moving(&self) -> bool {
        self.phase != Phase::Still
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn opening_eases_out_at_once() {
        let t0 = Instant::now();
        let mut d = Drawer::default();
        assert_eq!(d.at(t0, false), 0.0);
        d.turn(t0, true);
        assert!(d.moving());
        // ease-out cubic: halfway through the time it's 1 - 0.5³ of the way
        assert!((d.at(t0 + SLIDE / 2, true) - 0.875).abs() < 1e-3);
        assert!(!d.step(t0 + SLIDE / 2));
        assert_eq!(d.at(t0 + SLIDE, true), 1.0);
        assert!(d.step(t0 + SLIDE), "the slide just finished");
        assert!(!d.step(t0 + SLIDE + MS), "and says so once");
        assert!(!d.moving());
        assert_eq!(d.at(t0 + 10 * SLIDE, true), 1.0);
    }

    #[test]
    fn turning_back_midway_starts_from_where_it_is() {
        let t0 = Instant::now();
        let mut d = Drawer::default();
        d.turn(t0, true);
        let mid = d.at(t0 + SLIDE / 2, true);
        d.turn(t0 + SLIDE / 2, false);
        assert_eq!(d.at(t0 + SLIDE / 2, false), mid, "no jump");
        assert!(d.at(t0 + SLIDE, false) < mid);
        assert_eq!(d.at(t0 + SLIDE / 2 + SLIDE, false), 0.0);
    }

    #[test]
    fn it_is_drawn_where_the_window_is_or_will_be_next() {
        let t0 = Instant::now();
        let mut d = Drawer::default();
        d.turn(t0, true);
        let now = t0 + SLIDE / 3;
        assert_eq!(d.shown(now, true, 0.2), 0.2, "opening: no further than the window has grown");
        d.turn(now, false);
        let later = now + SLIDE / 3;
        assert_eq!(d.shown(later, false, 0.9), d.at(later + FRAME, false), "closing: where the window shrinks to next");
        assert!(d.shown(later, false, 0.9) < d.at(later, false));
    }

    #[test]
    fn closing_never_shrinks_the_window_past_the_picture() {
        let t0 = Instant::now();
        let mut d = Drawer::default();
        d.turn(t0, false);
        let later = t0 + SLIDE / 3;
        assert!(d.at(later, false) < 0.7);
        assert_eq!(d.window_open(later, false, 0.7), 0.7, "the picture drawn so far is 0.7 open");
        assert_eq!(d.window_open(later, false, 0.1), d.at(later, false));
        d.turn(later, true);
        assert_eq!(d.window_open(later + SLIDE / 3, true, 0.1), d.at(later + SLIDE / 3, true), "opening leads");
        d.step(later + SLIDE);
        assert_eq!(d.window_open(later + SLIDE, true, 0.1), 1.0, "and it ends where it was going");
    }

    #[test]
    fn closing_slides_in_from_open() {
        let t0 = Instant::now();
        let mut d = Drawer::default();
        d.turn(t0, false);
        assert!(d.at(t0, false) == 1.0 && d.moving());
        assert_eq!(d.at(t0 + SLIDE, false), 0.0);
        assert!(d.step(t0 + SLIDE));
    }
}
