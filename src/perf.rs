//! `spindle --perf <secs>`: the normal player, plus one line of measurements after that many seconds.
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// When `main()` started.
pub static START: OnceLock<Instant> = OnceLock::new();
/// `--perf`'s seconds.
pub static PERF_SECS: OnceLock<f64> = OnceLock::new();
/// From `main()` to the first `view()`.
pub static LAUNCH_MS: OnceLock<u64> = OnceLock::new();

/// Called from every `view()`; only the first one counts.
pub fn first_view() {
    if let Some(s) = START.get() {
        LAUNCH_MS.get_or_init(|| s.elapsed().as_millis() as u64);
    }
}

/// A gap longer than this between frames is a pause (nothing moved, so no frame was wanted), not a slow frame.
const PAUSE: Duration = Duration::from_millis(250);

/// Frame timings while something moves.
#[derive(Debug, Default)]
pub struct Frames {
    intervals: u64,
    busy: Duration,
    worst: Duration,
    last: Option<Instant>,
}

impl Frames {
    pub fn frame(&mut self, at: Instant) {
        if let Some(d) = self.last.map(|l| at - l).filter(|&d| d < PAUSE) {
            self.intervals += 1;
            self.busy += d;
            self.worst = self.worst.max(d);
        }
        self.last = Some(at);
    }

    pub fn fps(&self) -> f64 {
        if self.busy.is_zero() { 0.0 } else { self.intervals as f64 / self.busy.as_secs_f64() }
    }

    pub fn worst_ms(&self) -> f64 {
        self.worst.as_secs_f64() * 1000.0
    }
}

pub struct Report {
    pub launch_ms: u64,
    pub fps: f64,
    pub frame_worst_ms: f64,
    pub callback_worst_us: u32,
    pub period_us: u32,
    pub late: u64,
    pub starved: u64,
    pub rss_mb: f64,
    /// Spindle's own (anonymous) memory: the budget, without the GPU driver's shared mappings.
    pub own_mb: f64,
}

impl Report {
    pub fn line(&self) -> String {
        format!(
            "launch {} ms · fps {:.0} · frame worst {:.1} ms · callback worst {} µs ({:.1} % of period) · late {} · starved {} · rss {:.0} MB (own {:.0} MB)",
            self.launch_ms,
            self.fps,
            self.frame_worst_ms,
            self.callback_worst_us,
            self.callback_worst_us as f64 / self.period_us.max(1) as f64 * 100.0,
            self.late,
            self.starved,
            self.rss_mb,
            self.own_mb,
        )
    }
}

/// (resident MB from `/proc/self/statm`, anonymous MB from `/proc/self/status`).
pub fn memory_mb() -> (f64, f64) {
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as f64;
    let rss = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| s.split_whitespace().nth(1)?.parse::<f64>().ok())
        .map_or(0.0, |pages| pages * page / 1_048_576.0);
    let own = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| s.lines().find_map(|l| l.strip_prefix("RssAnon:")?.trim().strip_suffix("kB")?.trim().parse::<f64>().ok()))
        .map_or(0.0, |kb| kb / 1024.0);
    (rss, own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn format_line() {
        let r = Report {
            launch_ms: 231,
            fps: 59.6,
            frame_worst_ms: 21.4,
            callback_worst_us: 180,
            period_us: 5805,
            late: 2,
            starved: 0,
            rss_mb: 211.6,
            own_mb: 41.2,
        };
        assert_eq!(r.line(), "launch 231 ms · fps 60 · frame worst 21.4 ms · callback worst 180 µs (3.1 % of period) · late 2 · starved 0 · rss 212 MB (own 41 MB)");
    }

    #[test]
    fn frames_count_only_while_animating() {
        let mut f = Frames::default();
        let t0 = std::time::Instant::now();
        for i in 0..=60 {
            f.frame(t0 + Duration::from_millis(16 * i));
        }
        // paused for 5 s: no frames, and the gap isn't a slow frame
        f.frame(t0 + Duration::from_millis(16 * 60 + 5000));
        f.frame(t0 + Duration::from_millis(16 * 60 + 5000 + 40));
        assert_eq!(f.worst_ms(), 40.0);
        assert!((f.fps() - 61.0 / (0.96 + 0.04)).abs() < 0.1, "{}", f.fps());
    }
}
