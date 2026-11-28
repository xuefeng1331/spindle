//! Audio: codecs, block decoding and caching, and (later) the playhead, mixer and output.
pub mod cache;
pub mod decode;
pub mod engine;
pub mod fx;
pub mod mixer;
pub mod output;
pub mod motion;
pub mod playhead;

use std::path::Path;
use std::sync::LazyLock;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, Track, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Timestamp;

/// Symphonia's decoders plus Opus (libopus), which symphonia lacks. Use this, not `symphonia::default::get_codecs()`.
pub fn codecs() -> &'static CodecRegistry {
    static REGISTRY: LazyLock<CodecRegistry> = LazyLock::new(|| {
        let mut registry = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut registry);
        registry.register_audio_decoder::<symphonia_adapter_libopus::OpusDecoder>();
        registry
    });
    &REGISTRY
}

/// A decoder for `track` that drops encoder padding (gapless), except when the header says the track has 0 frames:
/// some encoders never fill that count in, and trimming to it would silence the whole file.
pub fn decoder(track: &Track) -> Option<Box<dyn AudioDecoder>> {
    let params = track.codec_params.as_ref()?.audio()?;
    codecs().make_audio_decoder(params, &AudioDecoderOptions::default().gapless(track.num_frames != Some(0))).ok()
}

/// The length the container states, for files whose tags the tag reader can't open (WebM, Matroska, CAF).
pub fn probe_duration(path: &Path) -> Option<f64> {
    let mss = MediaSourceStream::new(Box::new(std::fs::File::open(path).ok()?), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut reader = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).ok()?;
    let track = reader.default_track(TrackType::Audio)?;
    let from_frames = || {
        let rate = track.codec_params.as_ref()?.audio()?.sample_rate?;
        Some(track.num_frames? as f64 / rate as f64)
    };
    // a zero length is a header nobody filled in (zero-count MP3s), not a real one
    let stated = track.time_base.zip(track.duration).and_then(|(tb, d)| tb.calc_duration(d)).map(|t| t.as_secs_f64()).or_else(from_frames).filter(|&s| s > 0.0);
    if stated.is_some() {
        return stated;
    }
    // Matroska/WebM state no per-track length: walk the packets (no decoding) to where the last one ends.
    let (id, tb, start) = (track.id, track.time_base?, track.start_ts.get());
    let mut end = start;
    while let Ok(Some(p)) = reader.next_packet() {
        if p.track_id == id {
            end = end.max(p.pts.get().saturating_add(p.dur.get() as i64));
        }
    }
    tb.calc_time(Timestamp::new(end - start)).map(|t| t.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Decodes a whole file the way the player will, and returns its length in seconds.
    fn decode_all(path: &Path, ext: &str) -> f64 {
        let mss = MediaSourceStream::new(Box::new(std::fs::File::open(path).unwrap()), Default::default());
        let mut hint = Hint::new();
        hint.with_extension(ext);
        let mut reader = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).unwrap();
        let track = reader.default_track(TrackType::Audio).unwrap().clone();
        let params = track.codec_params.as_ref().and_then(|p| p.audio()).unwrap();
        let mut decoder = decoder(&track).unwrap_or_else(|| panic!("{ext}: no decoder"));
        let mut frames = 0;
        while let Some(packet) = reader.next_packet().unwrap() {
            if packet.track_id == track.id {
                frames += decoder.decode(&packet).unwrap_or_else(|e| panic!("{ext}: {e}")).frames();
            }
        }
        frames as f64 / params.sample_rate.unwrap() as f64
    }

    #[test]
    fn every_listed_format_decodes() {
        for (ext, fixture, _) in crate::library::FORMATS {
            let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(fixture);
            let secs = decode_all(&path, ext);
            assert!((secs - 0.5).abs() < 0.1, "{ext}: decoded {secs} s");
        }
    }

    #[test]
    fn zero_frame_count_header_decodes_whole_file() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zero_count.mp3");
        let secs = decode_all(&path, "mp3");
        assert!((secs - 2.0).abs() < 0.1, "decoded {secs} s");
    }
}
