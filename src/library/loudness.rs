//! EBU R128 loudness per track, and the gain that levels it to −18 LUFS without pushing peaks past −1 dBTP.
use super::{Library, Loudness};
use crate::audio::decode::{FileSource, FrameSource};
use ebur128::{Channel, EbuR128, Mode};
use rayon::prelude::*;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The quietest values stored: R128's absolute gate, and the floor of 24-bit audio. Silence would otherwise be
/// −∞, which JSON can't hold.
const FLOOR_LUFS: f64 = -70.0;
const FLOOR_DBTP: f64 = -144.0;

const TARGET_LUFS: f32 = -18.0;
const CEILING_DBTP: f32 = -1.0;
/// The most ebur128's 4x true-peak interpolator lifts a peak above the samples: its largest phase sum of
/// |coefficients| is 1.864 (+5.41 dB), rounded up for its f32 arithmetic.
const MAX_OVERSHOOT_DB: f32 = 5.5;

fn meter(channels: u32, rate: u32, mode: Mode) -> Option<EbuR128> {
    let mut m = EbuR128::new(channels, rate, mode).ok()?;
    if channels == 1 {
        // the player sends mono to both speakers, so it is as loud as the same signal in stereo
        m.set_channel(0, Channel::DualMono).ok()?;
    }
    Some(m)
}

fn peak_db(m: &EbuR128, channels: u32, peak: fn(&EbuR128, u32) -> Result<f64, ebur128::Error>) -> f32 {
    let p = (0..channels).filter_map(|c| peak(m, c).ok()).fold(0.0, f64::max);
    (20.0 * p.log10()).max(FLOOR_DBTP) as f32
}

/// Whether the −1 dBTP ceiling could lower this track's gain: only when even the interpolator's worst overshoot
/// may bring the true peak within reach of it. Otherwise the 4x-oversampled pass (most of the cost) is skipped.
/// If the target or ceiling change, the library cache's VERSION must too.
fn needs_true_peak(integrated_lufs: f32, sample_peak_db: f32) -> bool {
    CEILING_DBTP - (sample_peak_db + MAX_OVERSHOOT_DB) < TARGET_LUFS - integrated_lufs
}

/// Loudness from `feed`, which plays the whole track into the meter it's given (twice when the true peak matters).
/// `true_peak_dbtp` is measured where it can cap the gain; elsewhere it is the sample peak, at most 5.5 dB under.
fn measure(channels: u32, rate: u32, mut feed: impl FnMut(&mut EbuR128) -> Option<()>) -> Option<Loudness> {
    let mut m = meter(channels, rate, Mode::I | Mode::SAMPLE_PEAK)?;
    feed(&mut m)?;
    let lufs = m.loudness_global().unwrap_or(f64::NEG_INFINITY).max(FLOOR_LUFS) as f32;
    let mut peak = peak_db(&m, channels, EbuR128::sample_peak);
    if needs_true_peak(lufs, peak) {
        let mut m = meter(channels, rate, Mode::TRUE_PEAK)?;
        feed(&mut m)?;
        peak = peak_db(&m, channels, EbuR128::true_peak);
    }
    Some(Loudness { integrated_lufs: lufs, true_peak_dbtp: peak })
}

pub fn analyse_interleaved(samples: &[f32], channels: u32, rate: u32) -> Loudness {
    measure(channels, rate, |m| m.add_frames_f32(samples).ok()).expect("1+ channels at a real rate, whole frames")
}

/// Decodes the file block by block through the player's decoder, so it measures what will play. A file cut short
/// is measured up to where it breaks; None when nothing decodes.
pub fn analyse_file(path: &Path) -> Option<Loudness> {
    let src = FileSource::open(path).ok()?;
    let rate = src.info().rate;
    let mut first = Some(src);
    measure(2, rate, |m| {
        let mut src = first.take().or_else(|| FileSource::open(path).ok())?;
        let mut blocks = 0;
        while let Ok(block) = src.decode_block(blocks) {
            m.add_frames_f32(&block).ok()?;
            blocks += 1;
        }
        (blocks > 0).then_some(())
    })
}

/// dB to add so the track plays near −18 LUFS, lowered if that would push its true peak above −1 dBTP.
pub fn track_gain_db(l: Loudness) -> f32 {
    (TARGET_LUFS - l.integrated_lufs).min(CEILING_DBTP - l.true_peak_dbtp)
}

/// Measures every track without a loudness, in parallel. `on_progress(done, total)` runs after each one.
pub fn analyse_missing(lib: &mut Library, on_progress: impl Fn(usize, usize) + Sync) {
    let mut todo: Vec<_> = lib.tracks.iter_mut().filter(|t| t.loudness.is_none()).collect();
    // longest first, each idle thread taking the next file, so a 99-minute mix never starts last
    todo.sort_by(|a, b| b.duration_secs.total_cmp(&a.duration_secs));
    let (total, done) = (todo.len(), AtomicUsize::new(0));
    let work = || {
        todo.into_iter().par_bridge().for_each(|t| {
            t.loudness = analyse_file(&t.path);
            on_progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
        })
    };
    // Its own pool at the lowest priority: as fast on an idle machine, and the decoder and the UI go first.
    // SAFETY: sets the nice value of the pool's own new thread.
    let low = rayon::ThreadPoolBuilder::new().start_handler(|_| {
        unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19) };
    });
    let low = low.build();
    match low {
        Ok(pool) => pool.install(work),
        Err(_) => work(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    /// A 997 Hz sine at 48 kHz, the same in every channel, interleaved.
    fn sine(channels: usize, secs: f64, amp: f64) -> Vec<f32> {
        let rate = 48_000.0;
        (0..(secs * rate) as usize)
            .flat_map(|i| std::iter::repeat_n((amp * (std::f64::consts::TAU * 997.0 * i as f64 / rate).sin()) as f32, channels))
            .collect()
    }

    #[test]
    fn stereo_sine_minus20() {
        let l = analyse_interleaved(&sine(2, 10.0, 0.1), 2, 48_000);
        assert!((l.integrated_lufs + 20.0).abs() < 0.1, "{l:?}");
        assert!((l.true_peak_dbtp + 20.0).abs() < 0.2, "{l:?}");
    }

    #[test]
    fn mono_counts_as_both_speakers() {
        // the player puts a mono file on both speakers, so it measures like the stereo sine
        let l = analyse_interleaved(&sine(1, 10.0, 0.1), 1, 48_000);
        assert!((l.integrated_lufs + 20.0).abs() < 0.1, "{l:?}");
    }

    #[test]
    fn silence_is_finite() {
        let l = analyse_interleaved(&vec![0.0; 96_000], 2, 48_000);
        assert!(l.integrated_lufs.is_finite() && l.true_peak_dbtp.is_finite(), "{l:?}");
        assert!(track_gain_db(l).is_finite());
        let json = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Loudness>(&json).unwrap(), l);
    }

    #[test]
    fn true_peak_needed_only_within_reach_of_the_ceiling() {
        // (integrated LUFS, sample peak dBFS): the cap can only win when the peak may be within 17 dB of the
        // loudness, and the 4x interpolator lifts a peak at most 5.5 dB above the samples
        assert!(!needs_true_peak(-8.0, -0.1), "a loud master");
        assert!(!needs_true_peak(-30.0, -18.6), "just out of reach");
        assert!(needs_true_peak(-30.0, -18.4), "just within reach");
        assert!(needs_true_peak(-16.0, -0.1), "a dynamic track");
    }

    #[test]
    fn gain_is_exact_whether_or_not_true_peak_is_measured() {
        let exact = |x: &[f32]| {
            let mut m = EbuR128::new(2, 48_000, Mode::I | Mode::TRUE_PEAK).unwrap();
            m.add_frames_f32(x).unwrap();
            let tp = (0..2).map(|c| m.true_peak(c).unwrap()).fold(0.0, f64::max);
            Loudness { integrated_lufs: m.loudness_global().unwrap() as f32, true_peak_dbtp: (20.0 * tp.log10()) as f32 }
        };
        let loud = sine(2, 10.0, 0.9);
        // quiet (-26 dBFS, loud enough to pass R128's relative gate), with a 10 ms burst at a quarter of the rate
        // whose samples miss its crests by 3 dB, so the ceiling sets the gain
        let mut dynamic = sine(2, 10.0, 0.05);
        for (i, x) in dynamic[48_000..48_000 + 960].iter_mut().enumerate() {
            *x = 0.9 * (std::f32::consts::FRAC_PI_2 * (i / 2) as f32 + std::f32::consts::FRAC_PI_4).sin();
        }
        for x in [&loud, &dynamic] {
            let (got, want) = (analyse_interleaved(x, 2, 48_000), exact(x));
            assert!((track_gain_db(got) - track_gain_db(want)).abs() < 0.01, "{got:?} vs {want:?}");
        }
        let (got, want) = (analyse_interleaved(&dynamic, 2, 48_000), exact(&dynamic));
        assert!(track_gain_db(want) > CEILING_DBTP - want.true_peak_dbtp - 0.01, "the ceiling sets this gain: {want:?}");
        assert!((got.true_peak_dbtp - want.true_peak_dbtp).abs() < 0.01, "measured where it caps: {got:?}");
    }

    #[test]
    fn gain_examples() {
        let g = |integrated_lufs, true_peak_dbtp| track_gain_db(Loudness { integrated_lufs, true_peak_dbtp });
        assert_eq!(g(-10.0, -0.5), -8.0);
        assert_eq!(g(-25.0, -3.0), 2.0);
        assert_eq!(g(-18.0, -6.0), 0.0);
    }

    #[test]
    fn analyse_fixture_some() {
        // a 440 Hz sine at half scale: peaks near −6 dBTP
        let l = analyse_file(&fixture("sine440_2s.mp3")).unwrap();
        assert!((l.true_peak_dbtp + 6.0).abs() < 0.5, "{l:?}");
        assert!(analyse_file(&fixture("tone.opus")).is_some(), "opus decodes through audio::codecs()");
        assert!(analyse_file(&fixture("truncated.mp3")).is_some());
    }

    #[test]
    fn zero_frame_count_header_still_measured() {
        // the same sine as sine440_2s.mp3, but its header claims 0 frames: measured, not silent
        let l = analyse_file(&fixture("zero_count.mp3")).unwrap();
        assert!((l.true_peak_dbtp + 6.0).abs() < 0.5, "{l:?}");
    }

    #[test]
    fn nothing_decoded_is_none() {
        // a None stays unmeasured; a silent Some would earn the track a +52 dB boost
        assert_eq!(analyse_file(&fixture("empty.wav")), None);
    }

    #[test]
    fn analyse_missing_fills_and_reports() {
        let root = std::env::temp_dir().join("spindle-loudness-missing");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a")).unwrap();
        std::fs::copy(fixture("sine440_2s.mp3"), root.join("a/sine.mp3")).unwrap();
        std::fs::copy(fixture("tone.flac"), root.join("a/tone.flac")).unwrap();
        std::fs::write(root.join("a/broken.mp3"), b"").unwrap();
        let mut lib = super::super::scan(&[&root], None, None);
        let calls = std::sync::Mutex::new(Vec::new());
        let nice = std::sync::Mutex::new(Vec::new());
        analyse_missing(&mut lib, |done, total| {
            calls.lock().unwrap().push((done, total));
            // SAFETY: reads the calling (worker) thread's nice value
            nice.lock().unwrap().push(unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) });
        });
        assert!(nice.into_inner().unwrap().iter().all(|&n| n == 19), "background work yields to the player and the UI");
        // SAFETY: as above, on the test's own thread
        assert_ne!(unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) }, 19, "the caller's thread is left alone");
        let loud = |f: &str| lib.tracks.iter().find(|t| t.path.ends_with(f)).unwrap().loudness;
        assert!(loud("sine.mp3").is_some() && loud("tone.flac").is_some());
        assert_eq!(loud("broken.mp3"), None);
        let mut calls = calls.into_inner().unwrap();
        calls.sort();
        assert_eq!(calls, [(1, 3), (2, 3), (3, 3)]);
    }
}
