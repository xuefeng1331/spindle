//! The audio callback's brain: takes messages, moves the record, reads the track, and mixes in clicks and crackle.
//! Testable offline: `render` is plain code over buffers.
use super::cache::TrackBuffer;
use super::fx::{Clicks, Crackle, db_to_lin};
use super::motion::{Mode, Motion};
use super::playhead::{Playhead, Render};
use rtrb::{Consumer, Producer};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

/// Frames per motion step and per gain ramp.
const CHUNK: usize = 64;
/// Below this speed the music fades with the record, so stopping ends in silence instead of a click
/// (a stylus's output falls with its speed too).
const QUIET_BELOW: f64 = 0.25;

pub enum MixerMsg {
    Load { buf: Arc<TrackBuffer>, serial: u64, start_frame: f64, gain_db: f32, play: bool },
    Next { buf: Option<Arc<TrackBuffer>>, serial: u64, gain_db: f32 },
    Play,
    Pause,
    Seek(f64),
    Grab(f64),
    Release { velocity: f64, resume: bool },
    Volume(f32),
    Mute(bool),
    Tick,
    Clack,
    Fx { vinyl: bool, crackle: bool, clicks: bool },
}

/// What the callback reports, all atomics so anyone can read them without locking.
#[derive(Default)]
pub struct Shared {
    pub pos_bits: AtomicU64,
    pub rate_bits: AtomicU64,
    pub serial: AtomicU64,
    pub playing: AtomicBool,
    pub starved_frames: AtomicU64,
    pub late_callbacks: AtomicU64,
    pub worst_callback_us: AtomicU32,
    /// The last track ended with nothing after it.
    pub ended: AtomicBool,
    /// The playing track's length (it can shrink when decoding finds the real end).
    pub duration_bits: AtomicU64,
    /// Set when a stopped output starts again, so the callback doesn't count the pause as a late callback.
    pub resumed: AtomicBool,
}

impl Shared {
    pub fn pos_secs(&self) -> f64 {
        f64::from_bits(self.pos_bits.load(Relaxed))
    }
    pub fn rate(&self) -> f64 {
        f64::from_bits(self.rate_bits.load(Relaxed))
    }
    pub fn duration_secs(&self) -> f64 {
        f64::from_bits(self.duration_bits.load(Relaxed))
    }
}

struct Track {
    buf: Arc<TrackBuffer>,
    serial: u64,
    gain: f32,
    src_rate: f64,
    /// Source rate over device rate.
    ratio: f64,
}

pub struct Mixer {
    device_rate: u32,
    msgs: Consumer<MixerMsg>,
    shared: Arc<Shared>,
    vis: Producer<f32>,
    old_bufs: Producer<Arc<TrackBuffer>>,
    /// Finished buffers waiting for room in `old_bufs`; never dropped here.
    stash: [Option<Arc<TrackBuffer>>; 8],
    cur: Option<Track>,
    next: Option<Track>,
    playhead: Playhead,
    motion: Motion,
    playing: bool,
    volume: f32,
    mute: bool,
    crackle_on: bool,
    clicks_on: bool,
    clicks: Clicks,
    crackle: Crackle,
    /// The music level (volume × mute × speed) reached at the end of the last chunk; the next ramps from it.
    level: f32,
}

impl Mixer {
    pub fn new(
        device_rate: u32,
        msgs: Consumer<MixerMsg>,
        shared: Arc<Shared>,
        vis: Producer<f32>,
        old_bufs: Producer<Arc<TrackBuffer>>,
    ) -> Mixer {
        Mixer {
            device_rate,
            msgs,
            shared,
            vis,
            old_bufs,
            stash: Default::default(),
            cur: None,
            next: None,
            playhead: Playhead { pos: 0.0 },
            motion: Motion::new(true),
            playing: false,
            volume: 1.0,
            mute: false,
            crackle_on: false,
            clicks_on: true,
            clicks: Clicks::new(device_rate),
            crackle: Crackle::new(device_rate, 0x5eed),
            level: 0.0,
        }
    }

    pub fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    fn track(&self, buf: Arc<TrackBuffer>, serial: u64, gain_db: f32) -> Track {
        let src_rate = buf.info().rate as f64;
        Track { buf, serial, gain: db_to_lin(gain_db), src_rate, ratio: src_rate / self.device_rate as f64 }
    }

    /// Hands a finished buffer back to the control thread to drop. If both the ring and the stash are full it is
    /// leaked rather than freed here.
    fn retire(&mut self, buf: Arc<TrackBuffer>) {
        if let Err(rtrb::PushError::Full(buf)) = self.old_bufs.push(buf) {
            match self.stash.iter_mut().find(|s| s.is_none()) {
                Some(slot) => *slot = Some(buf),
                None => std::mem::forget(buf),
            }
        }
    }

    fn handle(&mut self, msg: MixerMsg) {
        match msg {
            MixerMsg::Load { buf, serial, start_frame, gain_db, play } => {
                let track = self.track(buf, serial, gain_db);
                if let Some(old) = self.cur.replace(track) {
                    self.retire(old.buf);
                }
                if let Some(old) = self.next.take() {
                    self.retire(old.buf);
                }
                self.playhead.pos = start_frame.max(0.0);
                self.shared.serial.store(serial, Relaxed);
                self.shared.ended.store(false, Relaxed);
                self.set_playing(play);
            }
            MixerMsg::Next { buf, serial, gain_db } => {
                let next = buf.map(|b| self.track(b, serial, gain_db));
                if let Some(old) = std::mem::replace(&mut self.next, next) {
                    self.retire(old.buf);
                }
            }
            MixerMsg::Play => {
                self.shared.ended.store(false, Relaxed);
                self.set_playing(true);
            }
            MixerMsg::Pause => self.set_playing(false),
            MixerMsg::Seek(secs) => {
                if let Some(t) = &self.cur {
                    self.playhead.pos = (secs * t.src_rate).clamp(0.0, t.buf.info().total_frames as f64);
                    self.shared.ended.store(false, Relaxed);
                }
            }
            MixerMsg::Grab(secs) => self.motion.grab(secs),
            MixerMsg::Release { velocity, resume } => {
                self.motion.release(velocity, resume);
                self.playing = resume;
            }
            MixerMsg::Volume(v) => self.volume = v.clamp(0.0, 1.0),
            MixerMsg::Mute(m) => self.mute = m,
            MixerMsg::Tick if self.clicks_on => self.clicks.trigger_tick(),
            MixerMsg::Clack if self.clicks_on => self.clicks.trigger_clack(),
            MixerMsg::Tick | MixerMsg::Clack => {}
            MixerMsg::Fx { vinyl, crackle, clicks } => {
                self.motion.vinyl = vinyl;
                self.crackle_on = crackle;
                self.clicks_on = clicks;
            }
        }
    }

    fn set_playing(&mut self, play: bool) {
        self.playing = play;
        if play { self.motion.play() } else { self.motion.pause() }
    }

    /// Fills interleaved stereo `out`. Never allocates, locks or frees.
    pub fn render(&mut self, out: &mut [f32]) {
        for i in 0..self.stash.len() {
            if let Some(buf) = self.stash[i].take() {
                self.retire(buf);
            }
        }
        while let Ok(msg) = self.msgs.pop() {
            self.handle(msg);
        }
        for chunk in out.chunks_mut(CHUNK * 2) {
            let frames = chunk.len() / 2;
            let pos_secs = self.cur.as_ref().map_or(0.0, |t| self.playhead.pos / t.src_rate);
            let rate = self.motion.step(frames as f64 / self.device_rate as f64, pos_secs);
            self.music(chunk, rate);
            self.effects(chunk, rate);
        }
        let s = &self.shared;
        s.pos_bits.store(self.cur.as_ref().map_or(0.0, |t| self.playhead.pos / t.src_rate).to_bits(), Relaxed);
        s.rate_bits.store(self.motion.rate.to_bits(), Relaxed);
        let duration = self.cur.as_ref().map_or(0.0, |t| t.buf.info().total_frames as f64 / t.src_rate);
        s.duration_bits.store(duration.to_bits(), Relaxed);
        s.playing.store(self.playing, Relaxed);
    }

    /// The track (and, at its end, the next one) into `chunk`, with track gain and a ramped level.
    fn music(&mut self, chunk: &mut [f32], rate: f64) {
        let frames = chunk.len() / 2;
        let speed = (rate.abs() / QUIET_BELOW).min(1.0) as f32;
        let target = if self.mute { 0.0 } else { self.volume * speed };
        let mut done = 0;
        while done < frames {
            let Some(t) = &self.cur else { break };
            if rate == 0.0 {
                break;
            }
            let (buf, gain) = (t.buf.clone(), t.gain);
            let seg = &mut chunk[done * 2..];
            let result = self.playhead.render(&buf, rate, t.ratio, seg);
            let end = match result {
                Render::Ok => frames,
                Render::Starved => {
                    self.shared.starved_frames.fetch_add((frames - done) as u64, Relaxed);
                    frames
                }
                Render::End(n) => done + n,
            };
            chunk[done * 2..end * 2].iter_mut().for_each(|x| *x *= gain);
            done = end;
            drop(buf); // still held by `cur` (or retired below), so this never frees
            if let Render::End(_) = result {
                match self.next.take() {
                    Some(next) => {
                        self.shared.serial.store(next.serial, Relaxed);
                        let old = self.cur.replace(next).expect("playing");
                        self.retire(old.buf);
                        self.playhead.pos = 0.0;
                    }
                    None => {
                        self.shared.ended.store(true, Relaxed);
                        self.motion.mode = Mode::Paused;
                        self.motion.rate = 0.0;
                        self.playing = false;
                        break;
                    }
                }
            }
        }
        chunk[done * 2..].fill(0.0);
        if done == 0 {
            // still (or nothing loaded): silence needs no ramp, and the visualizer is hidden
            self.level = target;
            return;
        }
        let from = self.level;
        for (i, f) in chunk.chunks_exact_mut(2).enumerate() {
            let g = from + (target - from) * (i + 1) as f32 / frames as f32;
            // the ring shows the song (levelled), not the volume knob: muted or quiet, it still moves
            let _ = self.vis.push((f[0] + f[1]) * 0.5);
            f[0] *= g;
            f[1] *= g;
        }
        self.level = target;
    }

    /// Crackle (part of the record: follows volume, mute and speed) and clicks (always at their own level).
    fn effects(&mut self, chunk: &mut [f32], rate: f64) {
        let noise = if self.motion.vinyl && self.crackle_on && rate != 0.0 && !self.mute {
            self.volume * (rate.abs() / QUIET_BELOW).min(1.0) as f32
        } else {
            0.0
        };
        for f in chunk.chunks_exact_mut(2) {
            let mut add = self.clicks.next();
            if noise > 0.0 {
                add += self.crackle.next() * noise;
            }
            f[0] += add;
            f[1] += add;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decode::{FileSource, FrameSource};
    use std::cell::Cell;
    use std::path::Path;
    use std::sync::atomic::Ordering::Relaxed;

    // counts allocations made by the current thread, so parallel tests don't disturb the count
    thread_local!(static ALLOCS: Cell<usize> = const { Cell::new(0) });
    struct Counting;
    unsafe impl std::alloc::GlobalAlloc for Counting {
        unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
            ALLOCS.with(|c| c.set(c.get() + 1));
            unsafe { std::alloc::System.alloc(l) }
        }
        unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
            ALLOCS.with(|c| c.set(c.get() + 1));
            unsafe { std::alloc::System.dealloc(p, l) }
        }
    }
    #[global_allocator]
    static GLOBAL: Counting = Counting;

    const RATE: u32 = 44_100;

    fn decoded(name: &str) -> Arc<TrackBuffer> {
        let mut src = FileSource::open(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)).unwrap();
        let buf = TrackBuffer::new(src.info());
        let mut n = 0;
        while let Ok(b) = src.decode_block(n) {
            buf.put(n, &b);
            n += 1;
        }
        buf.set_total(src.info().total_frames);
        buf
    }

    struct Rig {
        mixer: Mixer,
        msgs: rtrb::Producer<MixerMsg>,
        shared: Arc<Shared>,
        vis: rtrb::Consumer<f32>,
        old: rtrb::Consumer<Arc<TrackBuffer>>,
    }

    fn rig() -> Rig {
        let (msgs, rx) = rtrb::RingBuffer::new(64);
        let (vis_tx, vis) = rtrb::RingBuffer::new(8192);
        let (old_tx, old) = rtrb::RingBuffer::new(16);
        let shared = Arc::new(Shared::default());
        Rig { mixer: Mixer::new(RATE, rx, shared.clone(), vis_tx, old_tx), msgs, shared, vis, old }
    }

    impl Rig {
        fn send(&mut self, m: MixerMsg) {
            assert!(self.msgs.push(m).is_ok());
        }
        /// Renders `secs` in 512-frame callbacks and returns the left channel.
        fn run(&mut self, secs: f64) -> Vec<f32> {
            let mut left = Vec::new();
            let mut out = vec![0.0; 1024];
            for _ in 0..(secs * RATE as f64 / 512.0).round() as usize {
                self.mixer.render(&mut out);
                left.extend(out.iter().step_by(2));
                while self.vis.pop().is_ok() {}
            }
            left
        }
        fn load(&mut self, name: &str, serial: u64, gain_db: f32) {
            self.send(MixerMsg::Load { buf: decoded(name), serial, start_frame: 0.0, gain_db, play: true });
        }
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    #[test]
    fn gapless_join() {
        let mut r = rig();
        r.send(MixerMsg::Fx { vinyl: false, crackle: false, clicks: false });
        r.load("part_a.mp3", 1, 0.0);
        r.send(MixerMsg::Next { buf: Some(decoded("part_b.mp3")), serial: 2, gain_db: 0.0 });
        let left = r.run(2.1);
        let middle = &left[RATE as usize / 2..RATE as usize * 3 / 2];
        let mut run = 0;
        for x in middle {
            run = if x.abs() < 1e-4 { run + 1 } else { 0 };
            assert!(run <= 4, "a gap in the join");
        }
        let jump = middle.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(jump < 0.1, "jump of {jump} across the join");
        assert_eq!(r.shared.serial.load(Relaxed), 2);
        assert!(r.old.pop().is_ok(), "part a handed back, not dropped in the callback");
    }

    #[test]
    fn end_without_next_pauses_and_reports() {
        let mut r = rig();
        r.send(MixerMsg::Fx { vinyl: false, crackle: false, clicks: false });
        r.load("part_a.mp3", 1, 0.0);
        let left = r.run(1.5);
        assert!(r.shared.ended.load(Relaxed) && !r.shared.playing.load(Relaxed));
        assert_eq!(peak(&left[RATE as usize * 11 / 10..]), 0.0);
        assert!((r.shared.pos_secs() - 1.0).abs() < 0.01);
    }

    #[test]
    fn pause_spins_down() {
        let mut r = rig();
        r.load("sine440_2s.mp3", 1, 0.0);
        r.run(0.6); // spun up
        assert_eq!(r.shared.rate(), 1.0);
        r.send(MixerMsg::Pause);
        let left = r.run(0.65);
        assert_eq!(r.shared.rate(), 0.0);
        assert!(!r.shared.playing.load(Relaxed));
        assert_eq!(peak(&left[(0.61 * RATE as f64) as usize..]), 0.0, "silent once stopped");
        // the slowing record still sounds on the way down
        assert!(peak(&left[..(0.3 * RATE as f64) as usize]) > 0.1);
    }

    #[test]
    fn mute_keeps_clicks() {
        let mut r = rig();
        r.load("sine440_2s.mp3", 1, 0.0);
        r.send(MixerMsg::Mute(true));
        r.run(0.5);
        assert_eq!(peak(&r.run(0.05)), 0.0);
        r.send(MixerMsg::Tick);
        assert!(peak(&r.run(0.05)) > 0.1);
    }

    #[test]
    fn volume_and_gain_apply() {
        let mut r = rig();
        r.send(MixerMsg::Fx { vinyl: false, crackle: false, clicks: false });
        r.load("sine440_2s.mp3", 1, -6.0);
        r.send(MixerMsg::Volume(0.5));
        let left = r.run(1.0);
        let source = peak(&decoded("sine440_2s.mp3").get(5).unwrap()[..]);
        let want = 0.5 * 0.501 * source;
        let got = peak(&left[RATE as usize / 4..]);
        assert!((got / want - 1.0).abs() < 0.02, "{got} vs {want}");
    }

    #[test]
    fn seek_moves_and_load_hands_back() {
        let mut r = rig();
        r.send(MixerMsg::Fx { vinyl: false, crackle: false, clicks: false });
        r.load("sine440_2s.mp3", 1, 0.0);
        r.run(0.1);
        r.send(MixerMsg::Seek(1.5));
        r.run(0.01);
        assert!((r.shared.pos_secs() - 1.51).abs() < 0.01, "{}", r.shared.pos_secs());
        r.load("part_a.mp3", 2, 0.0);
        r.run(0.01);
        assert_eq!(r.shared.serial.load(Relaxed), 2);
        assert!(r.old.pop().is_ok());
    }

    #[test]
    fn grab_holds_the_record() {
        let mut r = rig();
        r.load("sine440_2s.mp3", 1, 0.0);
        r.run(0.5);
        r.send(MixerMsg::Grab(0.1)); // pulled back
        r.run(0.3);
        assert!((r.shared.pos_secs() - 0.1).abs() < 0.01, "{}", r.shared.pos_secs());
        assert!(r.shared.rate().abs() < 0.1);
        // let go at 0.8× speed: coasts up to normal speed well before this 2 s song ends
        r.send(MixerMsg::Release { velocity: 0.8, resume: true });
        r.run(1.6);
        assert_eq!(r.shared.rate(), 1.0);
    }

    #[test]
    fn crackle_only_while_turning() {
        let mut r = rig();
        r.send(MixerMsg::Fx { vinyl: true, crackle: true, clicks: false });
        r.load("sine440_2s.mp3", 1, 0.0);
        r.send(MixerMsg::Mute(true));
        assert!(peak(&r.run(0.5)) == 0.0, "muted crackle is silent too");
        r.send(MixerMsg::Mute(false));
        r.send(MixerMsg::Pause);
        r.run(1.0);
        assert_eq!(peak(&r.run(0.2)), 0.0, "no crackle on a stopped record");
    }

    #[test]
    fn visualizer_gets_music() {
        let mut r = rig();
        r.load("sine440_2s.mp3", 1, 0.0);
        let mut out = vec![0.0; 1024];
        for _ in 0..40 {
            r.mixer.render(&mut out);
        }
        let mut n = 0;
        while r.vis.pop().is_ok() {
            n += 1;
        }
        assert_eq!(n, 8192, "full ring, the rest dropped");
    }

    #[test]
    fn visualizer_sees_the_music_whatever_the_volume() {
        let mut r = rig();
        r.send(MixerMsg::Volume(0.0));
        r.send(MixerMsg::Mute(true));
        r.load("sine440_2s.mp3", 1, 0.0);
        let mut out = vec![0.0; 1024];
        for _ in 0..8 {
            r.mixer.render(&mut out);
        }
        let mut peak = 0.0f32;
        while let Ok(x) = r.vis.pop() {
            peak = peak.max(x.abs());
        }
        assert!(peak > 0.1, "silent output, but the ring still shows the song: {peak}");
    }

    #[test]
    fn still_record_is_cheap_silence() {
        // once stopped, the callback writes silence without feeding the visualizer zeros
        let mut r = rig();
        r.load("sine440_2s.mp3", 1, 0.0);
        r.run(0.3);
        r.send(MixerMsg::Pause);
        r.run(1.0);
        let mut out = vec![1.0; 1024];
        r.mixer.render(&mut out);
        assert!(out.iter().all(|&x| x == 0.0));
        assert!(r.vis.pop().is_err(), "no samples while still");
        r.send(MixerMsg::Tick); // a click still sounds on a stopped record
        r.mixer.render(&mut out);
        assert!(peak(&out) > 0.1);
    }

    #[test]
    fn no_alloc_in_render() {
        let mut r = rig();
        let (a, b) = (decoded("part_a.mp3"), decoded("part_b.mp3"));
        r.send(MixerMsg::Fx { vinyl: true, crackle: true, clicks: true });
        r.send(MixerMsg::Load { buf: a.clone(), serial: 1, start_frame: 0.0, gain_db: -3.0, play: true });
        let mut out = vec![0.0; 1024];
        r.mixer.render(&mut out);
        let mut allocs = 0;
        for i in 0..1000u64 {
            let msg = match i % 9 {
                0 => MixerMsg::Tick,
                1 => MixerMsg::Volume(0.7),
                2 => MixerMsg::Seek(0.5),
                3 => MixerMsg::Next { buf: Some(b.clone()), serial: i, gain_db: -1.0 },
                4 => MixerMsg::Grab(0.2),
                5 => MixerMsg::Release { velocity: 2.0, resume: true },
                6 => MixerMsg::Load { buf: a.clone(), serial: i, start_frame: 40_000.0, gain_db: 0.0, play: true },
                7 => MixerMsg::Clack,
                _ => MixerMsg::Pause,
            };
            r.send(msg);
            let before = ALLOCS.with(Cell::get);
            r.mixer.render(&mut out);
            allocs += ALLOCS.with(Cell::get) - before;
            while r.vis.pop().is_ok() {}
            while r.old.pop().is_ok() {} // dropped here, on the test thread
        }
        assert_eq!(allocs, 0);
    }
}
