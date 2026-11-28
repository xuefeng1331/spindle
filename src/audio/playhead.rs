//! Reads the block cache at any speed and direction: the needle on the record.
use super::cache::{Block, TrackBuffer};
use super::decode::BLOCK_FRAMES;
use std::sync::Arc;

pub struct Playhead {
    /// In source frames. Frame i covers [i, i+1): forward reads the frame at `pos`, backward the one before it.
    pub pos: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Render {
    Ok,
    /// A block wasn't decoded yet: the rest is silence and `pos` waits there (the buffer's `want` names the block).
    Starved,
    /// The track ended after this many frames; the rest is silence, ready for the next track.
    End(usize),
}

/// The blocks being read (at most two, for interpolation across a boundary), held for one render call.
struct Reader<'a> {
    buf: &'a TrackBuffer,
    total: i64,
    held: [Option<(usize, Arc<Block>)>; 2],
}

impl Reader<'_> {
    /// Frame `i` as [left, right]: silence outside the track, Err(block) when that block isn't decoded.
    fn frame(&mut self, i: i64) -> Result<[f32; 2], usize> {
        if i < 0 || i >= self.total {
            return Ok([0.0; 2]);
        }
        let (b, o) = (i as usize / BLOCK_FRAMES, i as usize % BLOCK_FRAMES * 2);
        if let Some((_, blk)) = self.held.iter().flatten().find(|(n, _)| *n == b) {
            return Ok([blk[o], blk[o + 1]]);
        }
        let blk = self.buf.get(b).ok_or(b)?;
        let v = [blk[o], blk[o + 1]];
        self.held.swap(0, 1);
        self.held[0] = Some((b, blk));
        Ok(v)
    }

    /// 4-point cubic Hermite between frames floor(at) and floor(at)+1.
    fn hermite(&mut self, at: f64) -> Result<[f32; 2], usize> {
        let i = at.floor() as i64;
        let t = (at - i as f64) as f32;
        let (xm, x0, x1, x2) = (self.frame(i - 1)?, self.frame(i)?, self.frame(i + 1)?, self.frame(i + 2)?);
        Ok(std::array::from_fn(|c| {
            let c1 = 0.5 * (x1[c] - xm[c]);
            let c2 = xm[c] - 2.5 * x0[c] + 2.0 * x1[c] - 0.5 * x2[c];
            let c3 = 0.5 * (x2[c] - xm[c]) + 1.5 * (x0[c] - x1[c]);
            ((c3 * t + c2) * t + c1) * t + x0[c]
        }))
    }
}

impl Playhead {
    /// Fills interleaved stereo `out`, moving `rate * ratio` source frames per output frame (`ratio` is source rate
    /// over device rate). Never allocates or locks.
    pub fn render(&mut self, buf: &TrackBuffer, rate: f64, ratio: f64, out: &mut [f32]) -> Render {
        let total = buf.info().total_frames;
        let mut r = Reader { buf, total: total as i64, held: [None, None] };
        let step = rate * ratio;
        for (n, f) in out.chunks_exact_mut(2).enumerate() {
            if step > 0.0 && self.pos >= total as f64 {
                self.pos = total as f64;
                out[n * 2..].fill(0.0);
                return Render::End(n);
            }
            let at = if step < 0.0 { self.pos + step } else { self.pos };
            if at < 0.0 {
                self.pos = 0.0;
                f.fill(0.0);
                continue;
            }
            // unity speed on a whole frame copies the samples untouched
            let v = if step == 1.0 && at.fract() == 0.0 { r.frame(at as i64) } else { r.hermite(at) };
            match v {
                Ok(v) => f.copy_from_slice(&v),
                Err(block) => {
                    buf.set_want(block);
                    out[n * 2..].fill(0.0);
                    return Render::Starved;
                }
            }
            self.pos = if step < 0.0 { at } else { at + step };
        }
        buf.set_want(self.pos as usize / BLOCK_FRAMES);
        Render::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decode::{BLOCK_FRAMES, SourceInfo};

    const TOTAL: u64 = 8 * BLOCK_FRAMES as u64;

    /// Both channels hold x[i] = i / 1e5; block `missing` is left out.
    fn ramp(missing: Option<usize>) -> std::sync::Arc<TrackBuffer> {
        let buf = TrackBuffer::new(SourceInfo { rate: 44_100, channels: 2, total_frames: TOTAL });
        for b in (0..8).filter(|&b| Some(b) != missing) {
            let data: Vec<f32> = (b * BLOCK_FRAMES..(b + 1) * BLOCK_FRAMES).flat_map(|i| [i as f32 / 1e5; 2]).collect();
            buf.put(b, &data);
        }
        buf
    }

    fn left(out: &[f32]) -> Vec<f32> {
        out.iter().step_by(2).copied().collect()
    }

    #[test]
    fn unity_is_bit_exact() {
        let buf = ramp(None);
        let mut p = Playhead { pos: 4000.0 };
        let mut out = vec![9.0; 2 * 1000];
        assert!(matches!(p.render(&buf, 1.0, 1.0, &mut out), Render::Ok));
        assert!(out.chunks(2).zip(4000..).all(|(f, i)| f[0] == i as f32 / 1e5 && f[1] == f[0]));
        assert_eq!(p.pos, 5000.0);
        assert_eq!(buf.want(), 5000 / BLOCK_FRAMES);
    }

    #[test]
    fn reverse_plays_backwards() {
        let mut p = Playhead { pos: 1000.0 };
        let mut out = vec![0.0; 2 * 3];
        p.render(&ramp(None), -1.0, 1.0, &mut out);
        assert_eq!(left(&out), [999e-5, 998e-5, 997e-5]);
        assert_eq!(p.pos, 997.0);
    }

    #[test]
    fn before_start_is_silent_and_clamped() {
        let mut p = Playhead { pos: 2.0 };
        let mut out = vec![9.0; 2 * 6];
        p.render(&ramp(None), -1.0, 1.0, &mut out);
        assert_eq!(left(&out)[2..], [0.0; 4]);
        assert_eq!(p.pos, 0.0);
    }

    #[test]
    fn half_speed_interpolates() {
        let mut p = Playhead { pos: 10.0 };
        let mut out = vec![0.0; 2 * 4];
        p.render(&ramp(None), 0.5, 1.0, &mut out);
        assert!((out[2] - 10.5e-5).abs() < 1e-6, "{out:?}");
        // the resampling ratio scales the step the same way
        let mut q = Playhead { pos: 10.0 };
        q.render(&ramp(None), 1.0, 0.5, &mut out);
        assert_eq!(q.pos, 12.0);
    }

    #[test]
    fn ramp_has_no_jumps() {
        let buf = ramp(None);
        let mut p = Playhead { pos: 100.0 };
        let mut all = Vec::new();
        for k in 0..64 {
            let mut out = vec![0.0; 2 * 64];
            p.render(&buf, 1.0 - k as f64 / 64.0, 1.0, &mut out);
            all.extend(left(&out));
        }
        let worst = all.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(worst <= 2e-5, "jump of {worst}");
    }

    #[test]
    fn starved_reports_and_requests() {
        let buf = ramp(Some(3));
        let mut p = Playhead { pos: (3 * BLOCK_FRAMES - 10) as f64 };
        let mut out = vec![9.0; 2 * 64];
        assert!(matches!(p.render(&buf, 1.0, 1.0, &mut out), Render::Starved));
        assert_eq!(buf.want(), 3);
        assert!(out[20..].iter().all(|&x| x == 0.0), "silence once the block is missing");
        assert!(p.pos <= (3 * BLOCK_FRAMES) as f64, "waits for the block instead of skipping it");
    }

    #[test]
    fn end_reported() {
        let mut p = Playhead { pos: (TOTAL - 10) as f64 };
        let mut out = vec![9.0; 2 * 64];
        assert!(matches!(p.render(&ramp(None), 1.0, 1.0, &mut out), Render::End(10)));
        assert_eq!(p.pos, TOTAL as f64);
        assert!(out[20..].iter().all(|&x| x == 0.0));
    }
}
