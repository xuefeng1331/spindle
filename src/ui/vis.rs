//! The visualizer: the music's spectrum as 48 bands for the ring of bars around the record.
use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub const BANDS: usize = 48;
const N: usize = 2048;
const LOW_HZ: f32 = 40.0;
const HIGH_HZ: f32 = 16_000.0;

/// Band `b`'s frequencies: log-spaced from 40 Hz to 16 kHz.
pub fn band_range(b: usize) -> (f32, f32) {
    let edge = |b: usize| LOW_HZ * (HIGH_HZ / LOW_HZ).powf(b as f32 / BANDS as f32);
    (edge(b), edge(b + 1))
}

/// Where a band reads the spectrum: its loudest bin, or, for a band narrower than a bin (the lowest ones), the
/// spectrum interpolated at its middle so that neighbours sharing a bin still differ.
#[derive(Clone, Copy)]
enum Pick {
    Bins(usize, usize),
    At(f32),
}

/// The latest 2048 samples and the bands made from them. `update` allocates nothing.
pub struct Spectrum {
    history: Vec<f32>,
    at: usize,
    window: Vec<f32>,
    fft: Arc<dyn RealToComplex<f32>>,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    bins: [Pick; BANDS],
    bands: [f32; BANDS],
}

impl Spectrum {
    pub fn new(rate: u32) -> Spectrum {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(N);
        let bin_of = |hz: f32| hz * N as f32 / rate as f32;
        let last = N / 2;
        let bins = std::array::from_fn(|b| {
            let (lo, hi) = band_range(b);
            let (start, end) = (bin_of(lo).ceil() as usize, bin_of(hi).ceil() as usize);
            if end > start { Pick::Bins(start.min(last), end.min(last + 1)) } else { Pick::At(bin_of((lo * hi).sqrt()).min((last - 1) as f32)) }
        });
        Spectrum {
            history: vec![0.0; N],
            at: 0,
            window: (0..N).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos()).collect(),
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            bins,
            bands: [0.0; BANDS],
        }
    }

    /// Adds samples without working out the bands (for the first of a ring buffer's two slices).
    pub fn push(&mut self, samples: &[f32]) {
        for &x in samples {
            self.history[self.at] = x;
            self.at = (self.at + 1) % N;
        }
    }

    /// Adds samples and returns the bands, 0..1 for −60..0 dB, each falling at most to 0.85 of its last value.
    pub fn update(&mut self, samples: &[f32]) -> &[f32; BANDS] {
        self.push(samples);
        for i in 0..N {
            self.input[i] = self.history[(self.at + i) % N] * self.window[i];
        }
        if self.fft.process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch).is_err() {
            return &self.bands;
        }
        // a full-scale sine peaks at N/4 through a Hann window
        let full = N as f32 / 4.0;
        for (b, &pick) in self.bins.iter().enumerate() {
            let peak = match pick {
                Pick::Bins(start, end) => self.output[start..end].iter().map(|c| c.norm()).fold(0.0, f32::max),
                Pick::At(k) => {
                    let (i, t) = (k.floor() as usize, k.fract());
                    self.output[i].norm() * (1.0 - t) + self.output[i + 1].norm() * t
                }
            };
            let db = 20.0 * (peak / full + 1e-12).log10();
            let new = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
            self.bands[b] = new.max(self.bands[b] * 0.85);
        }
        &self.bands
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const RATE: u32 = 44_100;

    fn tone(hz: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| 0.5 * (TAU * hz * i as f32 / RATE as f32).sin()).collect()
    }

    fn loudest(v: &[f32; BANDS]) -> usize {
        (0..BANDS).max_by(|&a, &b| v[a].total_cmp(&v[b])).unwrap()
    }

    #[test]
    fn sine_1k_peaks_in_its_band() {
        let mut s = Spectrum::new(RATE);
        let v = *s.update(&tone(1000.0, 2048));
        let (lo, hi) = band_range(loudest(&v));
        assert!(lo <= 1000.0 && 1000.0 < hi, "loudest band {lo}..{hi} Hz");
        assert!(v[loudest(&v)] > 0.8, "a −6 dB tone fills most of its bar: {}", v[loudest(&v)]);
        let (lo, hi) = band_range(loudest(&*s.update(&tone(100.0, 2048))));
        assert!(lo <= 100.0 && 100.0 < hi, "a bass tone too: {lo}..{hi} Hz");
    }

    #[test]
    fn silence_is_low() {
        let mut s = Spectrum::new(RATE);
        assert!(s.update(&[0.0; 4096]).iter().all(|&b| b < 0.05));
    }

    #[test]
    fn decays() {
        let mut s = Spectrum::new(RATE);
        let mut prev = *s.update(&tone(1000.0, 2048));
        let band = loudest(&prev);
        for _ in 0..5 {
            let now = *s.update(&[0.0; 2048]);
            assert!(now[band] <= prev[band] * 0.85 + 1e-6 && now[band] > 0.0, "{} then {}", prev[band], now[band]);
            prev = now;
        }
    }

    #[test]
    fn bands_cover_40_hz_to_16_khz() {
        assert_eq!(band_range(0).0, 40.0);
        assert!((band_range(BANDS - 1).1 - 16_000.0).abs() < 1.0);
        assert_eq!(band_range(10).1, band_range(11).0);
    }
}
