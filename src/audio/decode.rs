//! File decoding in fixed blocks of stereo frames, with frame-accurate random access.
use anyhow::{Context, anyhow};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use symphonia::core::codecs::audio::AudioDecoder;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Timestamp;

pub const BLOCK_FRAMES: usize = 4096;
/// Audio decoded and thrown away before a seek target, so decoders that carry state from packet to packet (MP3's
/// bit reservoir and overlap, AAC, Opus) are warmed up and the block matches a straight-through decode. One block is
/// enough for MP3; Opus needs about 300 ms to match exactly.
const PREROLL: u64 = BLOCK_FRAMES as u64 * 4;
/// This many damaged packets in a row means the rest of the file is junk: end there.
const MAX_BAD_PACKETS: u32 = 64;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceInfo {
    pub rate: u32,
    /// The output is always 2: mono is duplicated, surround keeps front left and right.
    pub channels: usize,
    pub total_frames: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeEnd {
    Eof,
    Error,
}

pub trait FrameSource: Send {
    fn info(&self) -> SourceInfo;
    /// Block `block` as interleaved stereo, `BLOCK_FRAMES` frames (the last one may be shorter).
    fn decode_block(&mut self, block: usize) -> Result<Vec<f32>, DecodeEnd>;
}

pub struct FileSource {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    /// Timestamp units per frame as (numer * rate, denom), and the first timestamp.
    tb: (i128, i128),
    start_ts: i64,
    info: SourceInfo,
    /// Decoded stereo frames not yet handed out, starting at frame `pending_start`.
    pending: Vec<f32>,
    pending_start: u64,
    /// False right after a seek, until a packet's timestamp says where the audio is.
    positioned: bool,
    eof: bool,
    bad_packets: u32,
    next_block: usize,
    scratch: Vec<f32>,
    /// After a seek done by reading on from the start: packets ending at or before this frame aren't decoded.
    skip_to: i64,
    /// To open the file afresh (with the zero-count patch, if it needed one).
    path: std::path::PathBuf,
    patch: Option<(u64, [u8; 4])>,
}

impl FileSource {
    pub fn open(path: &Path) -> anyhow::Result<FileSource> {
        let (mut reader, mut track) = probe(path, None)?;
        let mut patch = None;
        // An MP3 header that says 0 frames (the encoder never filled it in) makes symphonia trim every packet away
        // and refuse every seek. Count the frames and read the file as if the header had said so.
        if track.num_frames == Some(0)
            && let Some(at) = zero_count_at(path)
        {
            let mut packets = 0u32;
            while let Ok(Some(p)) = reader.next_packet() {
                packets += (p.track_id == track.id) as u32;
            }
            patch = Some((at, packets.to_be_bytes()));
            (reader, track) = probe(path, patch)?;
        }
        let rate = track.codec_params.as_ref().and_then(|p| p.audio()).and_then(|a| a.sample_rate).ok_or_else(|| anyhow!("no sample rate"))?;
        let decoder = super::decoder(&track).ok_or_else(|| anyhow!("no decoder for this codec"))?;
        let tb = track.time_base.map_or((1, 1), |t| (t.numer.get() as i128 * rate as i128, t.denom.get() as i128));
        // A length the header doesn't give (WebM, Matroska, a zero-count MP3) is estimated with room to spare;
        // the real one replaces it when decoding reaches the end.
        let total_frames = match track.num_frames.filter(|&n| n > 0) {
            Some(n) => n,
            None => super::probe_duration(path).map_or(0, |secs| ((secs * 1.02 + 1.0) * rate as f64) as u64),
        };
        Ok(FileSource {
            reader,
            decoder,
            track_id: track.id,
            tb,
            start_ts: track.start_ts.get(),
            info: SourceInfo { rate, channels: 2, total_frames },
            pending: Vec::new(),
            pending_start: 0,
            positioned: false,
            eof: false,
            bad_packets: 0,
            next_block: 0,
            scratch: Vec::new(),
            skip_to: i64::MIN,
            path: path.to_path_buf(),
            patch,
        })
    }

    fn pending_end(&self) -> u64 {
        self.pending_start + (self.pending.len() / 2) as u64
    }

    /// Timestamp → frame index (may be negative before the start).
    fn frame_at(&self, ts: i64) -> i64 {
        ((ts - self.start_ts) as i128 * self.tb.0 / self.tb.1) as i64
    }

    fn ts_at(&self, frame: u64) -> i64 {
        (frame as i128 * self.tb.1 / self.tb.0) as i64 + self.start_ts
    }

    fn finish(&mut self, end: u64) {
        self.eof = true;
        self.info.total_frames = end;
    }

    fn seek(&mut self, frame: u64) {
        // Symphonia's fragmented-MP4 reader seeks "successfully" once it has read to the end, then gives no packets.
        let used_up = self.eof;
        self.pending.clear();
        self.positioned = false;
        self.eof = false;
        self.skip_to = i64::MIN;
        let target = frame.saturating_sub(PREROLL);
        let to = SeekTo::Timestamp { ts: Timestamp::new(self.ts_at(target)), track_id: self.track_id };
        if used_up && !self.reopen() {
            return self.finish(frame.min(self.info.total_frames));
        }
        if self.reader.seek(SeekMode::Accurate, to).is_ok() {
            self.decoder.reset();
        } else if frame < self.info.total_frames && self.reopen() {
            // The MP4 reader refuses a jump past the end of any track (a video shorter than the audio) and is left
            // unusable: read a fresh one on from the start, skipping packets up to the target without decoding them.
            self.skip_to = target as i64;
        } else {
            self.finish(frame.min(self.info.total_frames)); // past the real end
        }
    }

    /// A fresh reader and decoder at the start of the file.
    fn reopen(&mut self) -> bool {
        match probe(&self.path, self.patch).ok().and_then(|(r, t)| Some((r, super::decoder(&t)?))) {
            Some((reader, decoder)) => {
                (self.reader, self.decoder) = (reader, decoder);
                true
            }
            None => false,
        }
    }

    /// Decodes one packet into `pending`.
    fn decode_packet(&mut self) {
        let packet = match self.reader.next_packet() {
            Ok(Some(p)) => p,
            // the end, or a read error (a truncated file): what was decoded is the whole song
            _ => return self.finish(if self.positioned { self.pending_end() } else { self.info.total_frames.min(self.pending_start) }),
        };
        if packet.track_id != self.track_id {
            return;
        }
        // timestamps are in the container's units (milliseconds in Matroska); trims are in frames
        let (pts, dur) = (packet.pts.get(), packet.dur.get() as i64);
        if !self.positioned && self.frame_at(pts.saturating_add(dur)) <= self.skip_to {
            // where the audio resumes, so reaching the end while skipping still finds the real length
            self.pending_start = self.frame_at(pts.saturating_add(dur)).max(0) as u64;
            return;
        }
        let (trim_start, trim_end) = (packet.trim_start.get() as i64, packet.trim_end.get() as i64);
        let buf = match self.decoder.decode(&packet) {
            Ok(buf) => buf,
            Err(_) => {
                // a damaged packet: skipped, and the next packet's timestamp leaves a gap of silence in its place
                self.bad_packets += 1;
                if self.bad_packets > MAX_BAD_PACKETS {
                    self.finish(self.pending_end());
                }
                return;
            }
        };
        self.bad_packets = 0;
        let ch = buf.spec().channels().count().max(1);
        buf.copy_to_vec_interleaved::<f32>(&mut self.scratch);
        let frames = (self.scratch.len() / ch) as i64;
        let mut skip = 0;
        if !self.positioned {
            self.positioned = true;
            // Placed by where the packet ends: decoders trim the start differently (the Opus adapter drops its
            // pre-skip only from the first packet it ever decodes), but a packet always ends where it says.
            let at = if dur > 0 { self.frame_at(pts.saturating_add(dur)) - trim_end - frames } else { self.frame_at(pts) + trim_start };
            skip += (-at).max(0) as usize; // audio before frame 0 (encoder delay the header didn't mark)
            self.pending_start = at.max(0) as u64;
        } else {
            let at = self.frame_at(pts) + trim_start;
            // packets normally follow on exactly; a jump forward is a skipped packet (beyond one timestamp tick of rounding)
            let tick = (self.tb.0 / self.tb.1) as u64 + 1;
            let gap = (at.max(0) as u64).saturating_sub(self.pending_end());
            if gap > tick {
                self.pending.resize(self.pending.len() + gap as usize * 2, 0.0);
            }
        }
        let frames = self.scratch.chunks_exact(ch).skip(skip);
        match ch {
            1 => self.pending.extend(frames.flat_map(|f| [f[0], f[0]])),
            2 => self.pending.extend_from_slice(&self.scratch[skip.min(self.scratch.len() / 2) * 2..]),
            _ => self.pending.extend(frames.flat_map(|f| [f[0], f[1]])),
        }
    }
}

fn probe(path: &Path, patch: Option<(u64, [u8; 4])>) -> anyhow::Result<(Box<dyn FormatReader>, symphonia::core::formats::Track)> {
    let file = File::open(path).with_context(|| format!("can't open {}", path.display()))?;
    let source: Box<dyn MediaSource> = match patch {
        Some((at, bytes)) => Box::new(Patched { len: file.metadata()?.len(), file, at, bytes, pos: 0 }),
        None => Box::new(file),
    };
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mss = MediaSourceStream::new(source, Default::default());
    let reader = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())?;
    let track = reader.default_track(TrackType::Audio).ok_or_else(|| anyhow!("no audio track"))?.clone();
    Ok((reader, track))
}

/// The offset of an MP3's Xing/Info frame count when it is present and 0: in the first frame after the ID3 tag,
/// past the 4-byte frame header and up to 32 bytes of side info.
fn zero_count_at(path: &Path) -> Option<u64> {
    let mut f = File::open(path).ok()?;
    let mut id3 = [0u8; 10];
    f.read_exact(&mut id3).ok()?;
    let start = if &id3[..3] == b"ID3" {
        let size = id3[6..10].iter().fold(0u64, |n, &b| n << 7 | (b & 0x7f) as u64);
        10 + size + if id3[5] & 0x10 != 0 { 10 } else { 0 }
    } else {
        0
    };
    f.seek(SeekFrom::Start(start)).ok()?;
    let mut head = Vec::new();
    f.take(4096).read_to_end(&mut head).ok()?;
    let sync = head.windows(2).position(|w| w[0] == 0xff && w[1] & 0xe0 == 0xe0)?;
    let window = head.get(sync + 4..sync + 4 + 36 + 4)?;
    let tag = sync + 4 + window.windows(4).position(|w| w == b"Xing" || w == b"Info")?;
    let field = head.get(tag + 4..tag + 12)?;
    (field[3] & 1 != 0 && field[4..8] == [0; 4]).then_some(start + tag as u64 + 8)
}

/// A file read with 4 bytes at `at` replaced. The file on disk is never changed.
struct Patched {
    file: File,
    len: u64,
    at: u64,
    bytes: [u8; 4],
    pos: u64,
}

impl Read for Patched {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        for i in 0..4 {
            if let Some(b) = (self.at + i).checked_sub(self.pos).filter(|&o| o < n as u64) {
                buf[b as usize] = self.bytes[i as usize];
            }
        }
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Patched {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.pos = self.file.seek(to)?;
        Ok(self.pos)
    }
}

impl MediaSource for Patched {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

impl FrameSource for FileSource {
    fn info(&self) -> SourceInfo {
        self.info
    }

    fn decode_block(&mut self, block: usize) -> Result<Vec<f32>, DecodeEnd> {
        let start = (block * BLOCK_FRAMES) as u64;
        if start >= self.info.total_frames {
            return Err(DecodeEnd::Eof);
        }
        if block != self.next_block || (self.positioned && self.pending_start > start) {
            self.seek(start);
        }
        while !self.eof && (!self.positioned || self.pending_end() < start + BLOCK_FRAMES as u64) {
            self.decode_packet();
        }
        // drop what lies before the block (preroll); a seek that landed late leaves silence at the front
        if self.pending_start < start {
            let drop = ((start - self.pending_start) as usize).min(self.pending.len() / 2);
            self.pending.drain(..drop * 2);
            self.pending_start += drop as u64;
        } else if self.pending_start > start && !self.pending.is_empty() {
            let gap = (self.pending_start - start) as usize * 2;
            self.pending.splice(0..0, std::iter::repeat_n(0.0, gap));
            self.pending_start = start;
        }
        let end = (start + BLOCK_FRAMES as u64).min(self.info.total_frames).min(self.pending_end());
        if self.pending_start != start || end <= start {
            self.finish(self.info.total_frames.min(start));
            return Err(DecodeEnd::Eof);
        }
        let n = (end - start) as usize;
        let out = self.pending.drain(..n * 2).collect();
        self.pending_start += n as u64;
        self.next_block = block + 1;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    /// Every block from 0 until Eof, concatenated; panics on a runaway loop.
    fn decode_all(src: &mut FileSource) -> Vec<f32> {
        let mut all = Vec::new();
        for n in 0..10_000 {
            match src.decode_block(n) {
                Ok(b) => all.extend(b),
                Err(DecodeEnd::Eof) => return all,
                Err(e) => panic!("block {n}: {e:?}"),
            }
        }
        panic!("never reached Eof");
    }

    #[test]
    fn gapless_frame_count() {
        let mut src = FileSource::open(&fixture("sine440_2s.mp3")).unwrap();
        let all = decode_all(&mut src);
        assert_eq!(all.len(), 88_200 * 2);
        assert_eq!(src.info().total_frames, 88_200);
        assert_eq!(src.info().channels, 2);
    }

    #[test]
    fn random_access_matches_sequential() {
        // exact where the decoder settles within the preroll; a small tolerance for the other lossy codecs
        for (name, block, tol) in [
            ("sine440_2s.mp3", 10, 0.0),
            ("zero_count.mp3", 10, 0.0),
            ("tone.flac", 3, 0.0),
            ("tone.wav", 3, 0.0),
            ("tone.ogg", 3, 1e-3),
            ("tone.m4a", 3, 1e-3),
            ("tone.opus", 3, 1e-3),
            ("tone.aac", 3, 1e-3),
            ("tone.mp2", 3, 1e-3),
        ] {
            let seq = decode_all(&mut FileSource::open(&fixture(name)).unwrap());
            let want = &seq[block * BLOCK_FRAMES * 2..((block + 1) * BLOCK_FRAMES * 2).min(seq.len())];
            let got = FileSource::open(&fixture(name)).unwrap().decode_block(block).unwrap_or_else(|e| panic!("{name}: {e:?}"));
            assert_eq!(got.len(), want.len(), "{name}");
            let worst = got.iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst <= tol, "{name}: block {block} differs by {worst}");
        }
    }

    #[test]
    fn zero_count_header_decodes_like_the_original() {
        // the same file with its frame count zeroed must decode, trim and seek exactly like the original
        let original = decode_all(&mut FileSource::open(&fixture("sine440_2s.mp3")).unwrap());
        let mut src = FileSource::open(&fixture("zero_count.mp3")).unwrap();
        assert_eq!(src.info().total_frames, 88_200);
        assert_eq!(decode_all(&mut src), original);
        assert_eq!(src.decode_block(15).unwrap(), &original[15 * BLOCK_FRAMES * 2..16 * BLOCK_FRAMES * 2]);
    }

    #[test]
    fn every_listed_format_seeks() {
        // a jump straight to block 3 (and back to 1) must land, not end the song
        for (ext, name, _) in crate::library::FORMATS {
            let seq = decode_all(&mut FileSource::open(&fixture(name)).unwrap());
            let mut src = FileSource::open(&fixture(name)).unwrap();
            for block in [3, 1] {
                let got = src.decode_block(block).unwrap_or_else(|e| panic!("{ext}: block {block}: {e:?}"));
                let want = &seq[block * BLOCK_FRAMES * 2..((block + 1) * BLOCK_FRAMES * 2).min(seq.len())];
                assert_eq!(got.len(), want.len(), "{ext}: block {block}");
                let worst = got.iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
                assert!(worst < 0.05, "{ext}: block {block} differs by {worst}");
            }
            // decoding runs ahead to the end; a jump back afterwards must still play
            while src.decode_block(src.next_block).is_ok() {}
            assert!(src.decode_block(1).is_ok(), "{ext}: jump back after the end");
        }
    }

    #[test]
    fn fragmented_mp4_seeks() {
        let seq = decode_all(&mut FileSource::open(&fixture("fragmented.m4a")).unwrap());
        let mut src = FileSource::open(&fixture("fragmented.m4a")).unwrap();
        for block in [8, 2, 9] {
            let got = src.decode_block(block).unwrap_or_else(|e| panic!("block {block}: {e:?}"));
            let want = &seq[block * BLOCK_FRAMES * 2..((block + 1) * BLOCK_FRAMES * 2).min(seq.len())];
            assert_eq!(got.len(), want.len(), "block {block}");
            let worst = got.iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 0.05, "block {block} differs by {worst}");
        }
        // read on to the end (decoding runs ahead of the playhead), then jump back
        while src.decode_block(src.next_block).is_ok() {}
        assert!(src.decode_block(3).is_ok(), "playable after decoding reached the end");
    }

    #[test]
    fn seeks_past_a_shorter_video_track() {
        // the reader refuses to jump past the end of any track, video included: the song must not end there
        let path = fixture("short_video.m4a");
        let seq = decode_all(&mut FileSource::open(&path).unwrap());
        let real_end = (seq.len() / 2) as u64;
        let mut src = FileSource::open(&path).unwrap();
        for block in [8, 2, 9] {
            let got = src.decode_block(block).unwrap_or_else(|e| panic!("block {block}: {e:?}"));
            let want = &seq[block * BLOCK_FRAMES * 2..((block + 1) * BLOCK_FRAMES * 2).min(seq.len())];
            assert_eq!(got.len(), want.len(), "block {block}");
            let worst = got.iter().zip(want).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(worst < 0.05, "block {block} differs by {worst}");
        }
        // a jump past the real end (inside the estimate) ends there, and finds the real length
        assert_eq!(src.decode_block(15), Err(DecodeEnd::Eof));
        assert_eq!(src.info().total_frames, real_end);
        assert!(src.decode_block(5).is_ok(), "still playable after");
    }

    #[test]
    fn backward_seek_after_reading_on() {
        let seq = decode_all(&mut FileSource::open(&fixture("sine440_2s.mp3")).unwrap());
        let mut src = FileSource::open(&fixture("sine440_2s.mp3")).unwrap();
        for n in 0..15 {
            src.decode_block(n).unwrap();
        }
        assert_eq!(src.decode_block(4).unwrap(), &seq[4 * BLOCK_FRAMES * 2..5 * BLOCK_FRAMES * 2]);
        assert_eq!(src.decode_block(5).unwrap(), &seq[5 * BLOCK_FRAMES * 2..6 * BLOCK_FRAMES * 2]);
    }

    #[test]
    fn truncated_file_ends_cleanly() {
        let start = std::time::Instant::now();
        let mut src = FileSource::open(&fixture("truncated.mp3")).unwrap();
        let frames = decode_all(&mut src).len() / 2;
        assert!(frames as f64 >= 44_100.0, "only {frames} frames");
        assert_eq!(src.info().total_frames, frames as u64);
        assert!(matches!(src.decode_block(frames / BLOCK_FRAMES + 1), Err(DecodeEnd::Eof)));
        assert!(start.elapsed().as_secs_f64() < 1.0);
    }

    #[test]
    fn mono_is_duplicated_and_surround_keeps_left_right() {
        let mono = FileSource::open(&fixture("mono.wav")).unwrap().decode_block(0).unwrap();
        assert!(mono.chunks(2).all(|f| f[0] == f[1]));
        assert!(mono.iter().any(|&x| x > 0.4));
        let surround = FileSource::open(&fixture("surround.flac")).unwrap().decode_block(0).unwrap();
        assert!(surround.chunks(2).all(|f| (f[0] - 0.25).abs() < 1e-3 && (f[1] + 0.5).abs() < 1e-3), "{:?}", &surround[..4]);
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(FileSource::open(Path::new("/nonexistent/song.mp3")).is_err());
        assert!(FileSource::open(&fixture("empty.wav")).is_ok_and(|mut s| matches!(s.decode_block(0), Err(DecodeEnd::Eof))));
    }
}
