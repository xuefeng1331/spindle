//! EBU R128 loudness per track, and the gain that levels it to −18 LUFS without pushing peaks past −1 dBTP.
use super::{Library, Loudness};
use ebur128::{Channel, EbuR128, Mode};
use rayon::prelude::*;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

/// The quietest values stored: R128's absolute gate, and the floor of 24-bit audio. Silence would otherwise be
/// −∞, which JSON can't hold.
const FLOOR_LUFS: f64 = -70.0;
const FLOOR_DBTP: f64 = -144.0;

fn meter(channels: u32, rate: u32) -> Option<EbuR128> {
    let mut m = EbuR128::new(channels, rate, Mode::I | Mode::TRUE_PEAK).ok()?;
    if channels == 1 {
        // the player sends mono to both speakers, so it is as loud as the same signal in stereo
        m.set_channel(0, Channel::DualMono).ok()?;
    }
    Some(m)
}

fn finish(m: &EbuR128, channels: u32) -> Loudness {
    let lufs = m.loudness_global().unwrap_or(f64::NEG_INFINITY).max(FLOOR_LUFS);
    let peak = (0..channels).filter_map(|c| m.true_peak(c).ok()).fold(0.0, f64::max);
    Loudness { integrated_lufs: lufs as f32, true_peak_dbtp: (20.0 * peak.log10()).max(FLOOR_DBTP) as f32 }
}

pub fn analyse_interleaved(samples: &[f32], channels: u32, rate: u32) -> Loudness {
    let mut m = meter(channels, rate).expect("1+ channels at a real rate");
    m.add_frames_f32(samples).expect("whole frames");
    finish(&m, channels)
}

/// Decodes the whole file once (streaming, not held in memory). A file cut short is measured up to where it
/// breaks; None when nothing decodes.
pub fn analyse_file(path: &Path) -> Option<Loudness> {
    let mss = MediaSourceStream::new(Box::new(std::fs::File::open(path).ok()?), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut reader = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).ok()?;
    let track = reader.default_track(TrackType::Audio)?;
    let id = track.id;
    let mut decoder = crate::audio::decoder(track)?;
    let (mut m, mut shape, mut samples) = (None, (0, 0), Vec::new());
    while let Ok(Some(packet)) = reader.next_packet() {
        if packet.track_id != id {
            continue;
        }
        let Ok(buf) = decoder.decode(&packet) else { continue }; // a damaged packet is skipped, as the player would
        if buf.frames() == 0 {
            continue; // the meter starts at the first real audio, so a file that yields none stays unmeasured
        }
        let now = (buf.spec().channels().count() as u32, buf.spec().rate());
        if m.is_none() {
            (m, shape) = (meter(now.0, now.1), now);
        }
        if now != shape {
            continue;
        }
        buf.copy_to_vec_interleaved::<f32>(&mut samples);
        m.as_mut()?.add_frames_f32(&samples).ok()?;
    }
    Some(finish(m.as_ref()?, shape.0))
}

/// dB to add so the track plays near −18 LUFS, lowered if that would push its true peak above −1 dBTP.
pub fn track_gain_db(l: Loudness) -> f32 {
    (-18.0 - l.integrated_lufs).min(-1.0 - l.true_peak_dbtp)
}

/// Measures every track without a loudness, in parallel. `on_progress(done, total)` runs after each one.
pub fn analyse_missing(lib: &mut Library, on_progress: impl Fn(usize, usize) + Sync) {
    let mut todo: Vec<_> = lib.tracks.iter_mut().filter(|t| t.loudness.is_none()).collect();
    // longest first, each idle thread taking the next file, so a 99-minute mix never starts last
    todo.sort_by(|a, b| b.duration_secs.total_cmp(&a.duration_secs));
    let (total, done) = (todo.len(), AtomicUsize::new(0));
    todo.into_iter().par_bridge().for_each(|t| {
        t.loudness = analyse_file(&t.path);
        on_progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
    });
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
        let mut lib = super::super::scan(&root, None, None);
        let calls = std::sync::Mutex::new(Vec::new());
        analyse_missing(&mut lib, |done, total| calls.lock().unwrap().push((done, total)));
        let loud = |f: &str| lib.tracks.iter().find(|t| t.path.ends_with(f)).unwrap().loudness;
        assert!(loud("sine.mp3").is_some() && loud("tone.flac").is_some());
        assert_eq!(loud("broken.mp3"), None);
        let mut calls = calls.into_inner().unwrap();
        calls.sort();
        assert_eq!(calls, [(1, 3), (2, 3), (3, 3)]);
    }
}
