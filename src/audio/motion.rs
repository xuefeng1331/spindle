//! How fast the record turns: spin-up, spin-down, a hand holding it, and a flick that coasts back to speed.

/// Seconds to stop from full speed, and to reach it from a stop (linear ramps).
pub const SPIN_DOWN: f64 = 0.6;
pub const SPIN_UP: f64 = 0.4;
/// The fastest the record turns either way, in multiples of normal speed.
pub const MAX_RATE: f64 = 8.0;
/// While held, the record closes the gap to the hand at gap / FOLLOW per second.
pub const FOLLOW: f64 = 0.03;
/// A released record's speed decays toward its goal with this time constant.
pub const COAST_TAU: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Playing,
    Paused,
    /// A hand holds the record; `target` is where the hand has moved it to, in seconds.
    Held { target: f64 },
    Coasting,
}

pub struct Motion {
    pub mode: Mode,
    pub rate: f64,
    /// Off: no ramps or coasting, every change is instant.
    pub vinyl: bool,
    /// Where a coast settles: 1.0 to keep playing, 0.0 to stop.
    coast_goal: f64,
}

impl Motion {
    pub fn new(vinyl: bool) -> Motion {
        Motion { mode: Mode::Paused, rate: 0.0, vinyl, coast_goal: 0.0 }
    }

    pub fn play(&mut self) {
        self.mode = Mode::Playing;
    }

    pub fn pause(&mut self) {
        self.mode = Mode::Paused;
    }

    pub fn grab(&mut self, target_secs: f64) {
        self.mode = Mode::Held { target: target_secs };
    }

    /// The hand lets go moving at `velocity` (multiples of normal speed).
    pub fn release(&mut self, velocity: f64, resume_playing: bool) {
        if self.vinyl {
            self.mode = Mode::Coasting;
            self.rate = velocity.clamp(-MAX_RATE, MAX_RATE);
            self.coast_goal = if resume_playing { 1.0 } else { 0.0 };
        } else {
            self.mode = if resume_playing { Mode::Playing } else { Mode::Paused };
        }
    }

    /// The rate for the next `dt` seconds, given where the playhead is now.
    pub fn step(&mut self, dt: f64, pos_secs: f64) -> f64 {
        // lands exactly on the goal (rounding would leave 0.9999…, and only exactly 1.0 takes the playhead's exact copy)
        let toward = |rate: f64, goal: f64, ramp: f64| {
            let max = dt / ramp;
            if (goal - rate).abs() <= max * (1.0 + 1e-6) { goal } else { rate + (goal - rate).clamp(-max, max) }
        };
        self.rate = match self.mode {
            Mode::Playing if self.vinyl => toward(self.rate, 1.0, SPIN_UP),
            Mode::Paused if self.vinyl => toward(self.rate, 0.0, SPIN_DOWN),
            Mode::Playing => 1.0,
            Mode::Paused => 0.0,
            Mode::Held { target } => ((target - pos_secs) / FOLLOW).clamp(-MAX_RATE, MAX_RATE),
            Mode::Coasting => {
                let goal = self.coast_goal;
                let rate = goal + (self.rate - goal) * (-dt / COAST_TAU).exp();
                if (rate - goal).abs() < 0.01 {
                    self.mode = if goal == 1.0 { Mode::Playing } else { Mode::Paused };
                    goal
                } else {
                    rate
                }
            }
        };
        self.rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 0.001;

    /// Steps for `secs`, integrating the position; returns (every rate returned, final position).
    fn run(m: &mut Motion, pos: &mut f64, secs: f64) -> Vec<f64> {
        (0..(secs / DT).round() as usize)
            .map(|_| {
                let r = m.step(DT, *pos);
                *pos += r * DT;
                r
            })
            .collect()
    }

    fn playing(vinyl: bool) -> Motion {
        let mut m = Motion::new(vinyl);
        m.play();
        run(&mut m, &mut 0.0, 1.0);
        m
    }

    #[test]
    fn starts_paused_and_still() {
        let m = Motion::new(true);
        assert_eq!((m.mode, m.rate), (Mode::Paused, 0.0));
    }

    #[test]
    fn spin_down() {
        let mut m = playing(true);
        m.pause();
        let rates = run(&mut m, &mut 0.0, 0.6);
        assert!((rates[299] - 0.5).abs() < 0.01, "{}", rates[299]);
        assert_eq!(*rates.last().unwrap(), 0.0);
    }

    #[test]
    fn spin_up() {
        let mut m = Motion::new(true);
        m.play();
        let rates = run(&mut m, &mut 0.0, 0.4);
        assert!((rates[199] - 0.5).abs() < 0.01);
        assert_eq!(*rates.last().unwrap(), 1.0);
    }

    #[test]
    fn vinyl_off_is_instant() {
        let mut m = Motion::new(false);
        m.play();
        assert_eq!(m.step(DT, 0.0), 1.0);
        m.pause();
        assert_eq!(m.step(DT, 0.0), 0.0);
        m.release(3.0, true);
        assert_eq!((m.mode, m.step(DT, 0.0)), (Mode::Playing, 1.0));
    }

    #[test]
    fn held_follows_target() {
        let mut m = playing(true);
        let mut pos = 10.0;
        m.grab(10.1);
        let rates = run(&mut m, &mut pos, 0.2);
        assert!((pos - 10.1).abs() < 0.005, "{pos}");
        assert!(rates.iter().all(|r| r.abs() <= MAX_RATE));
        // a hand yanking far away is limited to MAX_RATE
        m.grab(100.0);
        assert_eq!(m.step(DT, pos), MAX_RATE);
    }

    #[test]
    fn flick_coasts_back() {
        let mut m = playing(true);
        m.release(3.0, true);
        let rates = run(&mut m, &mut 0.0, 2.0);
        assert!((rates[0] - 3.0).abs() < 0.01, "{}", rates[0]);
        assert!((rates.last().unwrap() - 1.0).abs() < 0.05);
        run(&mut m, &mut 0.0, 1.0);
        assert_eq!((m.mode, m.rate), (Mode::Playing, 1.0));
    }

    #[test]
    fn flick_when_paused_stops() {
        let mut m = Motion::new(true);
        m.release(-3.0, false);
        run(&mut m, &mut 5.0, 4.0);
        assert_eq!((m.mode, m.rate), (Mode::Paused, 0.0));
    }
}
