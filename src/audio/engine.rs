//! The engine: a control thread that opens files, keeps the block caches filled, talks to the mixer, and rebuilds
//! the output if the device goes away.
use super::cache::{TrackBuffer, fill};
use super::decode::{BLOCK_FRAMES, FileSource, FrameSource};
use super::mixer::{Mixer, MixerMsg, Shared};
use super::output::{self, Output};
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use rtrb::{Consumer, Producer, RingBuffer};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the record stays still before the sound card is stopped (and with it ~170 wakeups a second).
const SLEEP_AFTER: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(30) };

pub enum Command {
    Load { path: PathBuf, start_secs: f64, gain_db: f32, play: bool },
    SetNext { path: Option<PathBuf>, gain_db: f32 },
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

#[derive(Debug, Clone, PartialEq)]
pub enum EngineEvent {
    TrackStarted { path: PathBuf, serial: u64 },
    LoadFailed(PathBuf),
    Ended,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Snapshot {
    pub serial: u64,
    pub pos_secs: f64,
    pub duration_secs: f64,
    pub rate: f64,
    pub playing: bool,
    pub starved_frames: u64,
    pub late_callbacks: u64,
    pub worst_callback_us: u32,
    /// The last song played to its end with nothing after it.
    pub ended: bool,
}

/// Called by the output when the device fails; the engine then rebuilds it.
pub type Lost = Arc<dyn Fn() + Send + Sync>;

enum Ctl {
    Cmd(Command),
    /// The output of this generation failed.
    Lost(u64),
    Quit,
}

pub struct Engine {
    pub events: Receiver<EngineEvent>,
    /// Mono music samples for the visualizer. Behind a mutex because a rebuilt output brings a new ring; the
    /// callback side never locks.
    pub vis: Arc<Mutex<Consumer<f32>>>,
    tx: Sender<Ctl>,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    /// Plays through the system's default output (PipeWire).
    pub fn start() -> anyhow::Result<Engine> {
        Engine::start_with(output::open)
    }

    /// `open_output` builds a running output around a mixer; tests pass a fake sound card.
    pub fn start_with<S: Output + 'static>(open_output: impl FnMut(Mixer, Lost) -> anyhow::Result<S> + Send + 'static) -> anyhow::Result<Engine> {
        let (tx, rx) = crossbeam_channel::unbounded();
        let (events_tx, events) = crossbeam_channel::unbounded();
        let (ready_tx, ready) = crossbeam_channel::bounded(1);
        let shared = Arc::new(Shared::default());
        let vis = Arc::new(Mutex::new(RingBuffer::new(1).1));
        let (ctl_tx, ctl_shared, ctl_vis) = (tx.clone(), shared.clone(), vis.clone());
        // built on its own thread: the output stream (cpal's isn't Send) never leaves it
        let thread = std::thread::Builder::new().name("spindle-engine".into()).spawn(move || {
            // decoding is background work, kept seconds ahead: let the audio and the UI go first
            // SAFETY: on Linux this sets the calling thread's nice value; nothing else is touched.
            unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
            let mut ctl = Control::new(open_output, rx, ctl_tx, events_tx, ctl_shared, ctl_vis);
            let opened = ctl.open_output();
            let ok = opened.is_ok();
            let _ = ready_tx.send(opened);
            if ok {
                ctl.run();
            }
        })?;
        ready.recv()??;
        Ok(Engine { events, vis, tx, shared, thread: Some(thread) })
    }

    pub fn send(&self, c: Command) {
        let _ = self.tx.send(Ctl::Cmd(c));
    }

    pub fn snapshot(&self) -> Snapshot {
        let s = &self.shared;
        Snapshot {
            serial: s.serial.load(Ordering::Relaxed),
            pos_secs: s.pos_secs(),
            duration_secs: s.duration_secs(),
            rate: s.rate(),
            playing: s.playing.load(Ordering::Relaxed),
            starved_frames: s.starved_frames.load(Ordering::Relaxed),
            late_callbacks: s.late_callbacks.load(Ordering::Relaxed),
            worst_callback_us: s.worst_callback_us.load(Ordering::Relaxed),
            ended: s.ended.load(Ordering::Relaxed),
        }
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.tx.send(Ctl::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A track the engine has open: its decoder and the cache the mixer reads.
struct Slot {
    path: PathBuf,
    src: FileSource,
    buf: Arc<TrackBuffer>,
    serial: u64,
    gain_db: f32,
}

struct Control<S, F> {
    open: F,
    stream: Option<S>,
    generation: u64,
    rx: Receiver<Ctl>,
    tx: Sender<Ctl>,
    events: Sender<EngineEvent>,
    shared: Arc<Shared>,
    vis: Arc<Mutex<Consumer<f32>>>,
    msgs: Producer<MixerMsg>,
    old: Consumer<Arc<TrackBuffer>>,
    cur: Option<Slot>,
    next: Option<Slot>,
    serial: u64,
    seen_serial: u64,
    seen_ended: bool,
    /// A seek's block, filled around until the playhead's own `want` arrives there. Until the mixer takes the seek,
    /// `want` still names the old place, and filling there would evict what the seek just decoded.
    seek_block: Option<usize>,
    /// When the record last stopped turning with no command since; the output stops SLEEP_AFTER later.
    still_since: Option<Instant>,
    asleep: bool,
    // replayed into a rebuilt output
    fx: (bool, bool, bool),
    volume: f32,
    mute: bool,
}

impl<S: Output, F: FnMut(Mixer, Lost) -> anyhow::Result<S>> Control<S, F> {
    fn new(open: F, rx: Receiver<Ctl>, tx: Sender<Ctl>, events: Sender<EngineEvent>, shared: Arc<Shared>, vis: Arc<Mutex<Consumer<f32>>>) -> Self {
        Control {
            open,
            stream: None,
            generation: 0,
            rx,
            tx,
            events,
            shared,
            vis,
            msgs: RingBuffer::new(1).0,
            old: RingBuffer::new(1).1,
            cur: None,
            next: None,
            serial: 0,
            seen_serial: 0,
            seen_ended: false,
            seek_block: None,
            still_since: None,
            asleep: false,
            fx: (true, false, true),
            volume: 1.0,
            mute: false,
        }
    }

    /// (Re)builds the output with a fresh mixer, and puts back what was playing, where it was.
    fn open_output(&mut self) -> anyhow::Result<()> {
        let (msgs, msgs_rx) = RingBuffer::new(256);
        let (vis_tx, vis_rx) = RingBuffer::new(8192);
        let (old_tx, old_rx) = RingBuffer::new(64);
        let mixer = Mixer::new(output::RATE, msgs_rx, self.shared.clone(), vis_tx, old_tx);
        self.generation += 1;
        let (tx, generation) = (self.tx.clone(), self.generation);
        let lost: Lost = Arc::new(move || {
            let _ = tx.send(Ctl::Lost(generation));
        });
        self.stream = None; // let go of the device first
        self.stream = Some((self.open)(mixer, lost)?);
        (self.asleep, self.still_since) = (false, None); // a new output starts running
        self.msgs = msgs;
        self.old = old_rx;
        *self.vis.lock().unwrap() = vis_rx;
        let (vinyl, crackle, clicks) = self.fx;
        self.push(MixerMsg::Fx { vinyl, crackle, clicks });
        self.push(MixerMsg::Volume(self.volume));
        self.push(MixerMsg::Mute(self.mute));
        if let Some(c) = &self.cur {
            let (pos, play) = (self.shared.pos_secs(), self.shared.playing.load(Ordering::Relaxed));
            let start_frame = pos * c.buf.info().rate as f64;
            c.buf.set_want(start_frame as usize / BLOCK_FRAMES);
            let msg = MixerMsg::Load { buf: c.buf.clone(), serial: c.serial, start_frame, gain_db: c.gain_db, play };
            self.push(msg);
        }
        if let Some(n) = &self.next {
            let msg = MixerMsg::Next { buf: Some(n.buf.clone()), serial: n.serial, gain_db: n.gain_db };
            self.push(msg);
        }
        Ok(())
    }

    fn push(&mut self, m: MixerMsg) {
        let _ = self.msgs.push(m);
    }

    fn run(&mut self) {
        loop {
            // wake often only while the record turns; commands wake it at once
            // Decoding keeps 3 s ahead at normal speed, so 20 ms is plenty; a fast scrub eats that window 8x faster.
            // Asleep, nothing changes until a command arrives.
            let rate = self.shared.rate().abs();
            let wait = Duration::from_millis(match rate {
                _ if self.asleep => 3_600_000,
                r if r > 1.5 => 5,
                r if r > 0.0 => 20,
                _ => 50,
            });
            let first = match self.rx.recv_timeout(wait) {
                Ok(c) => Some(c),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            for c in first.into_iter().chain(std::iter::from_fn(|| self.rx.try_recv().ok()).collect::<Vec<_>>()) {
                match c {
                    Ctl::Cmd(cmd) => {
                        self.wake();
                        self.command(cmd)
                    }
                    Ctl::Lost(g) if g == self.generation => {
                        if !self.reopen() {
                            return;
                        }
                    }
                    Ctl::Lost(_) => {}
                    Ctl::Quit => return,
                }
            }
            self.maintain();
            self.sleep_when_still();
        }
    }

    /// Restarts a stopped output before a command reaches the mixer, and restarts the stillness clock.
    fn wake(&mut self) {
        self.still_since = None;
        if self.asleep {
            self.asleep = false;
            self.shared.resumed.store(true, Ordering::Relaxed);
            if let Some(s) = &self.stream {
                s.set_running(true);
            }
        }
    }

    fn sleep_when_still(&mut self) {
        if self.shared.rate() != 0.0 {
            self.still_since = None;
        } else if !self.asleep && self.still_since.get_or_insert_with(Instant::now).elapsed() >= SLEEP_AFTER {
            if let Some(s) = &self.stream {
                s.set_running(false);
                self.asleep = true;
            }
        }
    }

    /// Retries every 500 ms until the output works again; false if asked to quit meanwhile.
    fn reopen(&mut self) -> bool {
        self.stream = None;
        while self.open_output().is_err() {
            match self.rx.recv_timeout(Duration::from_millis(500)) {
                Ok(Ctl::Quit) | Err(RecvTimeoutError::Disconnected) => return false,
                Ok(Ctl::Cmd(c)) => self.command(c),
                _ => {}
            }
        }
        true
    }

    fn open_slot(&mut self, path: PathBuf, gain_db: f32) -> Option<Slot> {
        match FileSource::open(&path) {
            Ok(src) => {
                self.serial += 1;
                Some(Slot { buf: TrackBuffer::new(src.info()), src, path, serial: self.serial, gain_db })
            }
            Err(_) => {
                let _ = self.events.send(EngineEvent::LoadFailed(path));
                None
            }
        }
    }

    fn command(&mut self, cmd: Command) {
        match cmd {
            Command::Load { path, start_secs, gain_db, play } => {
                if let Some(mut slot) = self.open_slot(path, gain_db) {
                    let start_frame = start_secs.max(0.0) * slot.buf.info().rate as f64;
                    // decoded before the mixer hears of it, so the first callback doesn't starve
                    let block = start_frame as usize / BLOCK_FRAMES;
                    slot.buf.set_want(block);
                    fill(&mut slot.src, &slot.buf, block, 1);
                    self.seek_block = None;
                    self.push(MixerMsg::Load { buf: slot.buf.clone(), serial: slot.serial, start_frame, gain_db, play });
                    self.cur = Some(slot);
                    self.next = None;
                }
            }
            Command::SetNext { path, gain_db } => {
                self.next = path.and_then(|p| self.open_slot(p, gain_db));
                let msg = match &mut self.next {
                    Some(n) => {
                        fill(&mut n.src, &n.buf, 0, 1);
                        MixerMsg::Next { buf: Some(n.buf.clone()), serial: n.serial, gain_db }
                    }
                    None => MixerMsg::Next { buf: None, serial: 0, gain_db: 0.0 },
                };
                self.push(msg);
            }
            Command::Seek(secs) => {
                if let Some(c) = &mut self.cur {
                    let block = (secs.max(0.0) * c.buf.info().rate as f64) as usize / BLOCK_FRAMES;
                    fill(&mut c.src, &c.buf, block, 1);
                    self.seek_block = Some(block);
                }
                self.push(MixerMsg::Seek(secs));
            }
            Command::Volume(v) => {
                self.volume = v;
                self.push(MixerMsg::Volume(v));
            }
            Command::Mute(m) => {
                self.mute = m;
                self.push(MixerMsg::Mute(m));
            }
            Command::Fx { vinyl, crackle, clicks } => {
                self.fx = (vinyl, crackle, clicks);
                self.push(MixerMsg::Fx { vinyl, crackle, clicks });
            }
            Command::Play => self.push(MixerMsg::Play),
            Command::Pause => self.push(MixerMsg::Pause),
            Command::Grab(secs) => self.push(MixerMsg::Grab(secs)),
            Command::Release { velocity, resume } => self.push(MixerMsg::Release { velocity, resume }),
            Command::Tick => self.push(MixerMsg::Tick),
            Command::Clack => self.push(MixerMsg::Clack),
        }
    }

    /// Drops buffers the mixer is done with, reports track changes and the end, and keeps the caches filled.
    fn maintain(&mut self) {
        while self.old.pop().is_ok() {}
        let serial = self.shared.serial.load(Ordering::Relaxed);
        if serial != self.seen_serial {
            self.seen_serial = serial;
            if self.next.as_ref().is_some_and(|n| n.serial == serial) {
                self.cur = self.next.take(); // the mixer moved on to the next track by itself
            }
            if let Some(c) = self.cur.as_ref().filter(|c| c.serial == serial) {
                let _ = self.events.send(EngineEvent::TrackStarted { path: c.path.clone(), serial });
            }
        }
        let ended = self.shared.ended.load(Ordering::Relaxed);
        if ended && !self.seen_ended {
            let _ = self.events.send(EngineEvent::Ended);
        }
        self.seen_ended = ended;
        let dir = if self.shared.rate() < 0.0 { -1 } else { 1 };
        if let Some(c) = &mut self.cur {
            let want = c.buf.want();
            let centre = match self.seek_block {
                Some(b) if b.abs_diff(want) > 32 => b,
                _ => {
                    self.seek_block = None;
                    want
                }
            };
            fill(&mut c.src, &c.buf, centre, dir);
        }
        if let Some(n) = &mut self.next {
            fill(&mut n.src, &n.buf, 0, 1);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::time::{Duration, Instant};

    /// A pretend sound card: renders the mixer in real time on a thread until dropped.
    struct FakeStream {
        stop: Arc<AtomicBool>,
        running: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Output for FakeStream {
        fn set_running(&self, on: bool) {
            self.running.store(on, Ordering::Relaxed);
        }
    }

    impl Drop for FakeStream {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            self.thread.take().unwrap().join().unwrap();
        }
    }

    type LostSlot = Arc<Mutex<Option<Lost>>>;

    fn fake(opens: Arc<AtomicUsize>, lost: LostSlot, running: Arc<AtomicBool>) -> impl FnMut(Mixer, Lost) -> anyhow::Result<FakeStream> + Send + 'static {
        move |mut mixer, on_lost| {
            opens.fetch_add(1, Ordering::Relaxed);
            *lost.lock().unwrap() = Some(on_lost);
            running.store(true, Ordering::Relaxed);
            let stop = Arc::new(AtomicBool::new(false));
            let (s, r) = (stop.clone(), running.clone());
            let thread = std::thread::spawn(move || {
                let mut out = vec![0.0; 1024];
                while !s.load(Ordering::Relaxed) {
                    if r.load(Ordering::Relaxed) {
                        mixer.render(&mut out);
                    }
                    std::thread::sleep(Duration::from_secs_f64(512.0 / 44_100.0));
                }
            });
            Ok(FakeStream { stop, running: running.clone(), thread: Some(thread) })
        }
    }

    pub(crate) fn fixture(name: &str) -> PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    pub(crate) fn engine() -> (Engine, Arc<AtomicUsize>, LostSlot, Arc<AtomicBool>) {
        let (opens, lost, running) = (Arc::new(AtomicUsize::new(0)), LostSlot::default(), Arc::new(AtomicBool::new(false)));
        (Engine::start_with(fake(opens.clone(), lost.clone(), running.clone())).unwrap(), opens, lost, running)
    }

    fn wait_for(engine: &Engine, secs: f64, mut want: impl FnMut(&EngineEvent) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while let Ok(e) = engine.events.recv_deadline(end) {
            if want(&e) {
                return true;
            }
        }
        false
    }

    fn until(secs: f64, mut ok: impl FnMut() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < end {
            if ok() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn load_failure_emits_event_and_queue_skips() {
        let (e, ..) = engine();
        let missing = PathBuf::from("/nonexistent/song.mp3");
        e.send(Command::Load { path: missing.clone(), start_secs: 0.0, gain_db: 0.0, play: true });
        assert!(wait_for(&e, 0.5, |ev| matches!(ev, EngineEvent::LoadFailed(p) if *p == missing)));
    }

    #[test]
    fn track_started_on_load() {
        let (e, ..) = engine();
        let path = fixture("sine440_2s.mp3");
        e.send(Command::Load { path: path.clone(), start_secs: 0.0, gain_db: 0.0, play: true });
        assert!(wait_for(&e, 1.0, |ev| matches!(ev, EngineEvent::TrackStarted { path: p, .. } if *p == path)));
        assert!(until(1.0, || e.snapshot().pos_secs > 0.1));
        let s = e.snapshot();
        assert!((s.duration_secs - 2.0).abs() < 0.01 && s.playing && s.starved_frames == 0, "{s:?}");
    }

    #[test]
    fn gapless_next_and_ended() {
        let (e, ..) = engine();
        e.send(Command::Fx { vinyl: false, crackle: false, clicks: false });
        e.send(Command::Load { path: fixture("part_a.mp3"), start_secs: 0.5, gain_db: 0.0, play: true });
        e.send(Command::SetNext { path: Some(fixture("part_b.mp3")), gain_db: 0.0 });
        let b = fixture("part_b.mp3");
        assert!(wait_for(&e, 2.0, |ev| matches!(ev, EngineEvent::TrackStarted { path, .. } if *path == b)));
        assert!(wait_for(&e, 2.0, |ev| matches!(ev, EngineEvent::Ended)));
        assert_eq!(e.snapshot().starved_frames, 0);
    }

    #[test]
    fn stream_lost_reopens_and_resumes() {
        let (e, opens, lost, _) = engine();
        e.send(Command::Load { path: fixture("sine440_2s.mp3"), start_secs: 0.8, gain_db: 0.0, play: false });
        assert!(until(1.0, || (e.snapshot().pos_secs - 0.8).abs() < 0.01));
        (lost.lock().unwrap().as_ref().unwrap())();
        assert!(until(2.0, || opens.load(Ordering::Relaxed) == 2), "reopened");
        assert!(until(1.0, || (e.snapshot().pos_secs - 0.8).abs() < 0.1), "{:?}", e.snapshot());
        assert!(!e.snapshot().playing);
        // and it still plays afterwards
        e.send(Command::Play);
        assert!(until(1.0, || e.snapshot().pos_secs > 0.9));
    }

    /// A `secs`-long mono 8-bit WAV of a 200 Hz tone at `rate`; at 8 kHz, 40 s passes the 64-block window.
    fn long_wav(secs: u32, rate: u32) -> PathBuf {
        let path = std::env::temp_dir().join(format!("spindle-engine-{secs}s-{rate}.wav"));
        let n = rate * secs;
        let mut w = Vec::with_capacity(44 + n as usize);
        w.extend(b"RIFF");
        w.extend((36 + n).to_le_bytes());
        w.extend(b"WAVEfmt ");
        w.extend(16u32.to_le_bytes());
        w.extend([1, 0, 1, 0]); // PCM, mono
        w.extend(rate.to_le_bytes());
        w.extend(rate.to_le_bytes());
        w.extend([1, 0, 8, 0]); // 1 byte per frame, 8 bits
        w.extend(b"data");
        w.extend(n.to_le_bytes());
        w.extend((0..n).map(|i| (128.0 + 60.0 * (i as f32 * 200.0 / rate as f32 * std::f32::consts::TAU).sin()) as u8));
        std::fs::write(&path, w).unwrap();
        path
    }

    #[test]
    fn far_seek_and_far_start_do_not_starve() {
        let (e, ..) = engine();
        let path = long_wav(40, 8000);
        e.send(Command::Fx { vinyl: false, crackle: false, clicks: false });
        // resuming far into a song, then jumping back across the cache window
        e.send(Command::Load { path: path.clone(), start_secs: 36.0, gain_db: 0.0, play: true });
        assert!(until(1.0, || e.snapshot().pos_secs > 36.05));
        e.send(Command::Seek(1.0));
        assert!(until(1.0, || (1.05..2.0).contains(&e.snapshot().pos_secs)));
        e.send(Command::Seek(35.0));
        assert!(until(1.0, || e.snapshot().pos_secs > 35.05));
        assert_eq!(e.snapshot().starved_frames, 0);
    }

    #[test]
    fn fast_backward_scrub_does_not_starve() {
        let (e, ..) = engine();
        e.send(Command::Fx { vinyl: true, crackle: false, clicks: false });
        e.send(Command::Load { path: long_wav(40, 44_100), start_secs: 30.0, gain_db: 0.0, play: true });
        assert!(until(1.0, || e.snapshot().pos_secs > 30.2));
        // the hand drags the record back at 8x for two seconds, then lets go
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            e.send(Command::Grab(30.2 - 8.0 * start.elapsed().as_secs_f64()));
            std::thread::sleep(Duration::from_millis(5));
        }
        e.send(Command::Release { velocity: 0.0, resume: true });
        assert!(until(3.0, || e.snapshot().rate == 1.0)); // coasting 0 → 1 settles in ~2.3 s (τ 0.5)
        let s = e.snapshot();
        assert!(s.pos_secs < 20.0, "moved back: {s:?}"); // 16 s back, then ~2 s of coasting up to speed
        assert_eq!(s.starved_frames, 0, "{s:?}");
    }

    #[test]
    fn still_record_lets_the_sound_card_sleep() {
        let (e, _, _, running) = engine();
        let asleep = || !running.load(Ordering::Relaxed);
        let sent = Instant::now();
        e.send(Command::Load { path: fixture("sine440_2s.mp3"), start_secs: 0.5, gain_db: 0.0, play: false });
        assert!(until(1.0, || e.snapshot().serial == 1));
        assert!(until(1.5, asleep), "asleep once still for a while");
        assert!(sent.elapsed() >= SLEEP_AFTER, "not before SLEEP_AFTER from the last command");
        e.send(Command::Tick);
        assert!(until(0.05, || !asleep()), "a command wakes it");
        assert!(e.shared.resumed.load(Ordering::Relaxed) || !asleep(), "the callback is told to forget the gap");
        e.send(Command::Play);
        std::thread::sleep(Duration::from_millis(600));
        assert!(!asleep() && e.snapshot().pos_secs > 0.7, "stays awake while turning: {:?}", e.snapshot());
    }

    #[test]
    fn seek_lands_without_starving() {
        let (e, ..) = engine();
        e.send(Command::Fx { vinyl: false, crackle: false, clicks: false });
        e.send(Command::Load { path: fixture("sine440_2s.mp3"), start_secs: 0.0, gain_db: 0.0, play: true });
        assert!(until(1.0, || e.snapshot().pos_secs > 0.05));
        e.send(Command::Seek(1.5));
        assert!(until(1.0, || e.snapshot().pos_secs >= 1.5));
        assert_eq!(e.snapshot().starved_frames, 0);
    }
}
