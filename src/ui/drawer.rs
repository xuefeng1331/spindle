//! How far the library is out: 0 the pocket player, 1 the library open. It eases toward where it was asked to be.
//!
//! The window only ever grows or shrinks to the right, its top-left held, so Hyprland showing an old picture for a
//! frame shows it in the right place. Opening waits for the window to have room before the body slides out;
//! closing slides the body in first, and only then is the window made small.
use std::time::{Duration, Instant};

pub const SLIDE: Duration = Duration::from_millis(240);
/// Opening starts anyway if the window hasn't grown by then (a compositor that ignores the request).
pub const WAIT_MAX: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Phase {
    #[default]
    Still,
    /// Asked to open; the window hasn't grown yet.
    Waiting(Instant),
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
            Phase::Waiting(_) => self.from,
            Phase::Sliding(start) => {
                let t = (now.saturating_duration_since(start).as_secs_f32() / SLIDE.as_secs_f32()).min(1.0);
                self.from + (to - self.from) * (1.0 - (1.0 - t).powi(3))
            }
        }
    }

    /// Asked to end up `open` from wherever it is now; `room` says whether the window is already big enough.
    pub fn turn(&mut self, now: Instant, open: bool, room: bool) {
        self.from = self.at(now, !open);
        self.phase = if room { Phase::Sliding(now) } else { Phase::Waiting(now) };
    }

    /// The window has grown: an opening that was waiting starts sliding.
    pub fn room(&mut self, now: Instant) {
        if let Phase::Waiting(_) = self.phase {
            self.phase = Phase::Sliding(now);
        }
    }

    /// Moves time on; true once, when a slide has just finished.
    pub fn step(&mut self, now: Instant) -> bool {
        match self.phase {
            Phase::Waiting(asked) if now.saturating_duration_since(asked) > WAIT_MAX => self.phase = Phase::Sliding(now),
            Phase::Sliding(start) if now.saturating_duration_since(start) >= SLIDE => {
                self.phase = Phase::Still;
                return true;
            }
            _ => {}
        }
        false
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
    fn opening_waits_for_room_then_eases_out() {
        let t0 = Instant::now();
        let mut d = Drawer::default();
        assert_eq!(d.at(t0, false), 0.0);
        d.turn(t0, true, false);
        assert!(d.moving());
        assert_eq!(d.at(t0 + 100 * MS, true), 0.0, "the window hasn't grown");
        let t1 = t0 + 100 * MS;
        d.room(t1);
        // ease-out cubic: halfway through the time it's 1 - 0.5³ of the way
        assert!((d.at(t1 + SLIDE / 2, true) - 0.875).abs() < 1e-3);
        assert!(!d.step(t1 + SLIDE / 2));
        assert_eq!(d.at(t1 + SLIDE, true), 1.0);
        assert!(d.step(t1 + SLIDE), "the slide just finished");
        assert!(!d.step(t1 + SLIDE + MS), "and says so once");
        assert!(!d.moving());
        assert_eq!(d.at(t1 + 10 * SLIDE, true), 1.0);
    }

    #[test]
    fn turning_back_midway_starts_from_where_it_is() {
        let t0 = Instant::now();
        let mut d = Drawer::default();
        d.turn(t0, true, true);
        let mid = d.at(t0 + SLIDE / 2, true);
        d.turn(t0 + SLIDE / 2, false, true);
        assert_eq!(d.at(t0 + SLIDE / 2, false), mid, "no jump");
        assert!(d.at(t0 + SLIDE, false) < mid);
        assert_eq!(d.at(t0 + SLIDE / 2 + SLIDE, false), 0.0);
    }

    #[test]
    fn closing_needs_no_room() {
        let t0 = Instant::now();
        let mut d = Drawer::default();
        d.turn(t0, false, true);
        assert!(d.at(t0, false) == 1.0 && d.moving(), "slides in from open at once");
        assert_eq!(d.at(t0 + SLIDE, false), 0.0);
        assert!(d.step(t0 + SLIDE));
    }

    #[test]
    fn stops_waiting_for_a_window_that_never_grows() {
        let t0 = Instant::now();
        let mut d = Drawer::default();
        d.turn(t0, true, false);
        assert!(!d.step(t0 + WAIT_MAX / 2));
        assert_eq!(d.at(t0 + WAIT_MAX / 2, true), 0.0);
        let t1 = t0 + WAIT_MAX + MS;
        assert!(!d.step(t1), "starts sliding instead");
        assert_eq!(d.at(t1 + SLIDE, true), 1.0);
    }
}
