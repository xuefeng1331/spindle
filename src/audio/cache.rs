//! The decoded-block cache the audio callback reads from, and the policy that keeps it filled around the playhead.
use super::decode::{BLOCK_FRAMES, DecodeEnd, FrameSource, SourceInfo};
use arc_swap::ArcSwapOption;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// One block of interleaved stereo; the last block of a track is zero-padded (`total_frames` says where it ends).
/// Fixed-size because arc-swap can only hold sized values.
pub type Block = [f32; BLOCK_FRAMES * 2];

/// Blocks kept around the playhead: behind and ahead in the playing direction.
const AHEAD: usize = 32;
const BEHIND: usize = 8;
/// Blocks further than this from the playhead are dropped (about 6 s at 44.1 kHz).
const KEEP: usize = 64;

pub struct TrackBuffer {
    blocks: Box<[ArcSwapOption<Block>]>,
    rate: u32,
    total: AtomicU64,
    /// The block the callback needs next.
    want: AtomicUsize,
    /// Which blocks are filled; only the decoding thread touches it, so eviction never scans the whole track.
    resident: Mutex<Vec<usize>>,
}

impl TrackBuffer {
    pub fn new(info: SourceInfo) -> Arc<TrackBuffer> {
        let n = info.total_frames.div_ceil(BLOCK_FRAMES as u64) as usize;
        Arc::new(TrackBuffer {
            blocks: (0..n).map(|_| ArcSwapOption::empty()).collect(),
            rate: info.rate,
            total: AtomicU64::new(info.total_frames),
            want: AtomicUsize::new(0),
            resident: Mutex::new(Vec::new()),
        })
    }

    /// Wait-free; safe in the audio callback.
    pub fn get(&self, block: usize) -> Option<Arc<Block>> {
        self.blocks.get(block)?.load_full()
    }

    /// Stores up to one block of interleaved stereo; a block past the end of the track is ignored.
    pub fn put(&self, block: usize, data: &[f32]) {
        let Some(slot) = self.blocks.get(block) else { return };
        let mut b = Arc::new([0.0; BLOCK_FRAMES * 2]);
        let n = data.len().min(BLOCK_FRAMES * 2);
        Arc::get_mut(&mut b).expect("new")[..n].copy_from_slice(&data[..n]);
        slot.store(Some(b));
        let mut resident = self.resident.lock().unwrap();
        if !resident.contains(&block) {
            resident.push(block);
        }
    }

    /// Drops every block outside all of `keep`.
    pub fn evict_outside(&self, keep: &[Range<usize>]) {
        self.resident.lock().unwrap().retain(|&b| keep.iter().any(|r| r.contains(&b)) || self.blocks[b].swap(None).is_some() && false);
    }

    pub fn resident(&self) -> usize {
        self.resident.lock().unwrap().len()
    }

    pub fn want(&self) -> usize {
        self.want.load(Relaxed)
    }

    pub fn set_want(&self, block: usize) {
        self.want.store(block, Relaxed);
    }

    pub fn info(&self) -> SourceInfo {
        SourceInfo { rate: self.rate, channels: 2, total_frames: self.total.load(Relaxed) }
    }

    /// The real length, once decoding found the end sooner than the header said.
    pub fn set_total(&self, frames: u64) {
        self.total.store(frames, Relaxed);
    }
}

/// The decode thread's policy: blocks `centre-8 ..= centre+32` resident when playing forward (`dir >= 0`), and
/// `centre-32 ..= centre+8` backward; everything beyond ±64 blocks of both `centre` and the playhead (`want`)
/// evicted, so a seek decoding far away never takes blocks from under the playhead before it jumps. The centre
/// block comes first, then each side in ascending order so the decoder mostly reads straight on.
pub fn fill(src: &mut dyn FrameSource, buf: &TrackBuffer, centre: usize, dir: i8) {
    let near = |b: usize| b.saturating_sub(KEEP)..b + KEEP + 1;
    buf.evict_outside(&[near(centre), near(buf.want())]);
    let blocks = (buf.info().total_frames.div_ceil(BLOCK_FRAMES as u64) as usize).min(buf.blocks.len());
    if centre >= blocks {
        return;
    }
    let (behind, ahead) = if dir >= 0 { (BEHIND, AHEAD) } else { (AHEAD, BEHIND) };
    let (lo, hi) = (centre.saturating_sub(behind), (centre + ahead).min(blocks - 1));
    let after = centre + 1..hi + 1;
    let before = lo..centre;
    let order: Box<dyn Iterator<Item = usize>> = if dir >= 0 {
        Box::new(std::iter::once(centre).chain(after).chain(before))
    } else {
        Box::new(std::iter::once(centre).chain(before).chain(after))
    };
    for block in order {
        if buf.blocks[block].load().is_some() {
            continue;
        }
        match src.decode_block(block) {
            Ok(data) => buf.put(block, &data),
            Err(DecodeEnd::Eof | DecodeEnd::Error) => {
                buf.set_total(src.info().total_frames);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decode::{BLOCK_FRAMES, DecodeEnd, FrameSource, SourceInfo};

    /// A synthetic source: a sine of `frames` frames, or a file that breaks at `eof_block`.
    struct Sine {
        frames: u64,
        eof_block: usize,
    }

    impl FrameSource for Sine {
        fn info(&self) -> SourceInfo {
            SourceInfo { rate: 44_100, channels: 2, total_frames: self.frames }
        }
        fn decode_block(&mut self, block: usize) -> Result<Vec<f32>, DecodeEnd> {
            let start = (block * BLOCK_FRAMES) as u64;
            if block >= self.eof_block || start >= self.frames {
                self.frames = self.frames.min(start);
                return Err(DecodeEnd::Eof);
            }
            let n = (self.frames - start).min(BLOCK_FRAMES as u64);
            Ok((start..start + n).flat_map(|i| [(i as f32 * 0.0627).sin(); 2]).collect())
        }
    }

    #[test]
    fn cache_window_is_bounded_on_long_track() {
        let mut src = Sine { frames: 45 * 60 * 44_100, eof_block: usize::MAX };
        let buf = TrackBuffer::new(src.info());
        for (centre, dir) in [(0, 1), (20_000, 1), (5, 1), (20_000, -1)] {
            fill(&mut src, &buf, centre, dir);
            buf.set_want(centre); // the playhead got there
            // around the fill's centre, and around where the playhead still is until it moves
            assert!(buf.resident() <= 2 * (2 * 64 + 1), "{} resident at {centre}", buf.resident());
            assert!(buf.get(centre).is_some(), "centre {centre} missing");
        }
        // reading backwards fills further behind
        assert!(buf.get(20_000 - 32).is_some());
    }

    #[test]
    fn fill_keeps_the_playing_region_until_the_playhead_moves() {
        let mut src = Sine { frames: 45 * 60 * 44_100, eof_block: usize::MAX };
        let buf = TrackBuffer::new(src.info());
        fill(&mut src, &buf, 0, 1);
        // a seek far away: decoded there, but the playhead is still reading around block 0
        fill(&mut src, &buf, 20_000, 1);
        assert!(buf.get(0).is_some() && buf.get(20_000).is_some());
        buf.set_want(20_000);
        fill(&mut src, &buf, 20_000, 1);
        assert!(buf.get(0).is_none() && buf.resident() <= 2 * 64 + 1);
    }

    #[test]
    fn blocks_hold_frames_and_last_is_padded() {
        let mut src = Sine { frames: (BLOCK_FRAMES * 2 + 100) as u64, eof_block: usize::MAX };
        let buf = TrackBuffer::new(src.info());
        fill(&mut src, &buf, 0, 1);
        let last = buf.get(2).unwrap();
        assert_eq!(last[..200], src.decode_block(2).unwrap()[..]);
        assert!(last[200..].iter().all(|&x| x == 0.0));
        assert!(buf.get(3).is_none());
    }

    #[test]
    fn eof_shrinks_buffer_total() {
        // a header that promised 10 blocks, a file that breaks after 6
        let mut src = Sine { frames: (BLOCK_FRAMES * 10) as u64, eof_block: 6 };
        let buf = TrackBuffer::new(src.info());
        fill(&mut src, &buf, 0, 1);
        assert_eq!(buf.info().total_frames, (BLOCK_FRAMES * 6) as u64);
        assert!(buf.get(5).is_some());
    }

    #[test]
    fn want_is_shared() {
        let buf = TrackBuffer::new(SourceInfo { rate: 44_100, channels: 2, total_frames: 1 << 20 });
        buf.set_want(42);
        assert_eq!(buf.want(), 42);
    }
}
