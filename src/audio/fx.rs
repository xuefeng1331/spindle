//! Small sounds made in the callback: the wheel's ticks and clacks, vinyl crackle, and gain in dB.
use std::f32::consts::TAU;

pub fn db_to_lin(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// A decaying sine burst: `secs` long at `freq`, falling to e^-5 of `peak` by the end.
fn burst(rate: u32, secs: f32, freq: f32, peak: f32) -> Vec<f32> {
    let len = (rate as f32 * secs).round() as usize;
    (0..len).map(|i| peak * (TAU * freq * i as f32 / rate as f32).sin() * (-5.0 * i as f32 / len as f32).exp()).collect()
}

/// The wheel's sounds: a tick per notch, a clack for a button. Mono, summed into both channels by the mixer.
pub struct Clicks {
    tick: Vec<f32>,
    clack: Vec<f32>,
    /// Up to 4 sounds at once: (is a clack, next sample).
    voices: [Option<(bool, usize)>; 4],
}

impl Clicks {
    pub fn new(rate: u32) -> Clicks {
        Clicks { tick: burst(rate, 0.003, 2500.0, 0.25), clack: burst(rate, 0.012, 900.0, 0.3), voices: [None; 4] }
    }

    pub fn trigger_tick(&mut self) {
        self.start(false);
    }

    pub fn trigger_clack(&mut self) {
        self.start(true);
    }

    /// Takes a free voice, or the one furthest along when all four are busy.
    fn start(&mut self, clack: bool) {
        let slot = self.voices.iter().position(Option::is_none).unwrap_or_else(|| {
            (0..4).max_by_key(|&i| self.voices[i].map_or(0, |v| v.1)).unwrap_or(0)
        });
        self.voices[slot] = Some((clack, 0));
    }

    pub fn next(&mut self) -> f32 {
        let mut sum = 0.0;
        for v in &mut self.voices {
            if let Some((clack, i)) = v {
                let table = if *clack { &self.clack } else { &self.tick };
                sum += table[*i];
                *i += 1;
                if *i == table.len() {
                    *v = None;
                }
            }
        }
        sum
    }
}

/// Vinyl surface noise: hiss at −54 dBFS low-passed at 4 kHz, and pops about 8 times a second.
pub struct Crackle {
    state: u64,
    pop_chance: f32,
    min_pop: f32,
    max_pop: f32,
    pop_left: f32,
    pop_len: f32,
    pop_amp: f32,
    lp: f32,
    lp_a: f32,
    hiss_gain: f32,
}

impl Crackle {
    pub fn new(rate: u32, seed: u64) -> Crackle {
        let lp_a = 1.0 - (-TAU * 4000.0 / rate as f32).exp();
        // uniform noise has RMS 1/√3; a one-pole low-pass keeps a/(2−a) of its power
        let hiss_gain = db_to_lin(-54.0) / ((1.0 / 3f32.sqrt()) * (lp_a / (2.0 - lp_a)).sqrt());
        Crackle {
            state: seed.max(1),
            pop_chance: 8.0 / rate as f32,
            min_pop: 0.0002 * rate as f32,
            max_pop: 0.001 * rate as f32,
            pop_left: 0.0,
            pop_len: 1.0,
            pop_amp: 0.0,
            lp: 0.0,
            lp_a,
            hiss_gain,
        }
    }

    /// xorshift64, as a float in [0, 1).
    fn rand(&mut self) -> f32 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        (self.state >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn next(&mut self) -> f32 {
        let white = self.rand() * 2.0 - 1.0;
        self.lp += self.lp_a * (white - self.lp);
        let mut x = self.lp * self.hiss_gain;
        if self.pop_left <= 0.0 && self.rand() < self.pop_chance {
            self.pop_len = self.min_pop + (self.max_pop - self.min_pop) * self.rand();
            self.pop_left = self.pop_len;
            let sign = if self.rand() < 0.5 { -1.0 } else { 1.0 };
            self.pop_amp = sign * (0.05 + 0.1 * self.rand());
        }
        if self.pop_left > 0.0 {
            let t = self.pop_left / self.pop_len; // 1 → 0: a sharp edge, then a quick fade
            x += self.pop_amp * t * t * t;
            self.pop_left -= 1.0;
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples until the sound is over (a run of 50 near-silent ones), and its peak.
    fn shape(c: &mut Clicks) -> (usize, f32) {
        let v: Vec<f32> = (0..2000).map(|_| c.next()).collect();
        let len = v.iter().rposition(|x| x.abs() > 1e-6).map_or(0, |i| i + 1);
        (len, v.iter().fold(0.0, |m, x| m.max(x.abs())))
    }

    #[test]
    fn tick_shape() {
        let mut c = Clicks::new(44_100);
        c.trigger_tick();
        let (len, peak) = shape(&mut c);
        assert!(len.abs_diff(132) <= 1, "{len}");
        assert!((0.2..=0.25).contains(&peak), "{peak}");
    }

    #[test]
    fn clack_shape() {
        let mut c = Clicks::new(44_100);
        c.trigger_clack();
        let (len, peak) = shape(&mut c);
        assert!(len.abs_diff(529) <= 1, "{len}");
        assert!(peak <= 0.3 && peak > 0.2, "{peak}");
    }

    #[test]
    fn clicks_overlap_and_are_silent_when_idle() {
        let mut c = Clicks::new(44_100);
        assert_eq!(c.next(), 0.0);
        for _ in 0..6 {
            c.trigger_tick(); // more than 4 at once: the oldest is replaced, nothing panics
        }
        let (len, peak) = shape(&mut c);
        assert!(len.abs_diff(132) <= 1 && peak <= 4.0 * 0.25);
    }

    #[test]
    fn crackle_stats() {
        let rate = 44_100;
        let mut c = Crackle::new(rate, 7);
        let v: Vec<f32> = (0..rate * 10).map(|_| c.next()).collect();
        let pops = v.windows(2).filter(|w| w[0].abs() <= 0.04 && w[1].abs() > 0.04).count();
        let rms = (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        assert!((50..=110).contains(&pops), "{pops} pops");
        assert!(rms < 0.01, "rms {rms}");
        assert!(v.iter().all(|x| x.abs() <= 0.16));
    }

    #[test]
    fn crackle_is_seeded() {
        let (mut a, mut b) = (Crackle::new(44_100, 3), Crackle::new(44_100, 3));
        assert!((0..10_000).all(|_| a.next() == b.next()));
    }

    #[test]
    fn db_to_lin_values() {
        assert!((db_to_lin(-6.0) - 0.501).abs() < 1e-3);
        assert_eq!(db_to_lin(0.0), 1.0);
    }
}
