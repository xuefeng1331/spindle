//! Synced lyrics: an `.lrc` beside the song, else the cache, else LRCLIB (when online lookup is on).
pub mod lrclib;

use crate::config::write_atomic;
use std::path::Path;

/// Timed lines, sorted by time (seconds).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Lyrics {
    pub lines: Vec<(f64, String)>,
}

impl Lyrics {
    /// The line being sung at `secs`: the last one that has started.
    pub fn line_at(&self, secs: f64) -> Option<usize> {
        self.lines.partition_point(|(t, _)| *t <= secs).checked_sub(1)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Lyrics(Lyrics),
    None,
}

/// `mm:ss` or `mm:ss.xx` in milliseconds; None for metadata tags like `ar:` or `offset:`.
fn time_of(tag: &str) -> Option<i64> {
    let (m, s) = tag.split_once(':')?;
    if m.is_empty() || !m.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let secs: f64 = s.trim().parse().ok()?;
    Some(m.parse::<i64>().ok()? * 60_000 + (secs * 1000.0).round() as i64)
}

/// Reads LRC: every time tag at a line's start gives that line a time; `[offset:±ms]` moves them all (positive:
/// earlier); other tags and lines with no words are dropped.
pub fn parse_lrc(s: &str) -> Lyrics {
    let mut offset_ms = 0;
    let mut timed: Vec<(i64, String)> = Vec::new();
    for raw in s.lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            match time_of(tag) {
                Some(t) => times.push(t),
                None => {
                    if let Some(ms) = tag.strip_prefix("offset:").and_then(|ms| ms.trim().parse::<i64>().ok()) {
                        offset_ms = ms;
                    }
                }
            }
            rest = after.trim_start();
        }
        let text = rest.trim();
        if !text.is_empty() {
            timed.extend(times.into_iter().map(|t| (t, text.to_string())));
        }
    }
    timed.sort_by_key(|(t, _)| *t);
    Lyrics { lines: timed.into_iter().map(|(t, text)| ((t - offset_ms).max(0) as f64 / 1000.0, text)).collect() }
}

/// The cache's name for a song's lyrics.
pub fn cache_key(track_path: &Path) -> String {
    crate::library::cover::cover_key(track_path, 0)
}

/// Finds a song's lyrics: the `.lrc` beside it, the cache, a cached "not found", then (only when `online`) `fetch`,
/// whose answer is cached either way. A failed fetch (offline, timeout) caches nothing, so it is tried again later.
/// Blocks on the network: run it in the background.
pub fn lookup(
    track_path: &Path,
    title: &str,
    artist: Option<&str>,
    duration: f64,
    cache_dir: &Path,
    online: bool,
    fetch: &dyn Fn(&str, Option<&str>, f64) -> anyhow::Result<Option<String>>,
) -> Found {
    if let Ok(s) = std::fs::read_to_string(track_path.with_extension("lrc")) {
        return Found::Lyrics(parse_lrc(&s));
    }
    let (dir, key) = (cache_dir.join("lyrics"), cache_key(track_path));
    let (lrc, none) = (dir.join(format!("{key}.lrc")), dir.join(format!("{key}.none")));
    if let Ok(s) = std::fs::read_to_string(&lrc) {
        return Found::Lyrics(parse_lrc(&s));
    }
    if none.exists() || !online {
        return Found::None;
    }
    let (found, cached) = match fetch(title, artist, duration) {
        Ok(Some(text)) => (Found::Lyrics(parse_lrc(&text)), write_atomic(&lrc, text.as_bytes())),
        Ok(None) => (Found::None, write_atomic(&none, b"")),
        Err(e) => {
            eprintln!("spindle: lyrics lookup failed: {e}");
            return Found::None;
        }
    };
    if let Err(e) = cached {
        eprintln!("spindle: can't cache lyrics: {e}");
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::path::PathBuf;

    const LRC: &str = "[ar:Somebody]\n[length: 03:20]\n[00:01.00]Hello\n[00:03]World\n";

    fn tmp(name: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("spindle-lyrics-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("music")).unwrap();
        (dir.join("music/Song.mp3"), dir.join("cache"))
    }

    #[test]
    fn parse_multi_tags_and_offset() {
        let l = parse_lrc("[ti:Song]\n[offset:+500]\n[00:01.00][00:05.50]Hello\n[00:03]World\n[00:04.00]\n[01:02.345] Last \n");
        assert_eq!(
            l.lines,
            [(0.5, "Hello".to_string()), (2.5, "World".into()), (5.0, "Hello".into()), (61.845, "Last".into())],
            "a positive offset shows lines earlier; metadata and empty lines are dropped"
        );
        assert_eq!(parse_lrc("[offset:-1000]\n[00:00.50]a\n").lines, [(1.5, "a".to_string())]);
        assert!(parse_lrc("just words, no times\n").lines.is_empty());
    }

    #[test]
    fn line_at_boundaries() {
        let l = parse_lrc(LRC);
        assert_eq!(l.line_at(0.99), None);
        assert_eq!(l.line_at(1.0), Some(0));
        assert_eq!(l.line_at(2.99), Some(0));
        assert_eq!(l.line_at(3.0), Some(1));
        assert_eq!(l.line_at(1e6), Some(1));
        assert_eq!(Lyrics::default().line_at(5.0), None);
    }

    #[test]
    fn sidecar_wins() {
        let (song, cache) = tmp("sidecar");
        std::fs::write(song.with_extension("lrc"), LRC).unwrap();
        let calls = Cell::new(0);
        let fetch = |_: &str, _: Option<&str>, _: f64| -> anyhow::Result<Option<String>> {
            calls.set(calls.get() + 1);
            Ok(None)
        };
        assert_eq!(lookup(&song, "Song", Some("Somebody"), 200.0, &cache, true, &fetch), Found::Lyrics(parse_lrc(LRC)));
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn fetched_lyrics_and_not_found_are_cached() {
        let (song, cache) = tmp("cached");
        let calls = Cell::new(0);
        let found = |_: &str, _: Option<&str>, _: f64| -> anyhow::Result<Option<String>> {
            calls.set(calls.get() + 1);
            Ok(Some(LRC.into()))
        };
        assert_eq!(lookup(&song, "Song", None, 200.0, &cache, true, &found), Found::Lyrics(parse_lrc(LRC)));
        assert_eq!(lookup(&song, "Song", None, 200.0, &cache, true, &found), Found::Lyrics(parse_lrc(LRC)));
        assert_eq!(calls.get(), 1, "the second time comes from the cache");

        let (other, cache) = tmp("cached-none");
        let missing = |_: &str, _: Option<&str>, _: f64| -> anyhow::Result<Option<String>> {
            calls.set(calls.get() + 1);
            Ok(None)
        };
        assert_eq!(lookup(&other, "Song", None, 200.0, &cache, true, &missing), Found::None);
        assert_eq!(lookup(&other, "Song", None, 200.0, &cache, true, &missing), Found::None);
        assert_eq!(calls.get(), 2, "\"not found\" is cached too");
    }

    #[test]
    fn none_marker_prevents_fetch() {
        let (song, cache) = tmp("marker");
        std::fs::create_dir_all(cache.join("lyrics")).unwrap();
        std::fs::write(cache.join("lyrics").join(format!("{}.none", cache_key(&song))), "").unwrap();
        let fetch = |_: &str, _: Option<&str>, _: f64| -> anyhow::Result<Option<String>> { panic!("fetched despite the marker") };
        assert_eq!(lookup(&song, "Song", None, 200.0, &cache, true, &fetch), Found::None);
    }

    #[test]
    fn fetch_error_not_cached() {
        let (song, cache) = tmp("error");
        let calls = Cell::new(0);
        let fetch = |_: &str, _: Option<&str>, _: f64| -> anyhow::Result<Option<String>> {
            calls.set(calls.get() + 1);
            anyhow::bail!("offline")
        };
        assert_eq!(lookup(&song, "Song", None, 200.0, &cache, true, &fetch), Found::None);
        assert_eq!(lookup(&song, "Song", None, 200.0, &cache, true, &fetch), Found::None);
        assert_eq!(calls.get(), 2, "tried again next time");
        assert!(!cache.join("lyrics").join(format!("{}.none", cache_key(&song))).exists());
    }

    #[test]
    fn offline_never_fetches() {
        let (song, cache) = tmp("offline");
        let fetch = |_: &str, _: Option<&str>, _: f64| -> anyhow::Result<Option<String>> { panic!("fetched while offline") };
        assert_eq!(lookup(&song, "Song", None, 200.0, &cache, false, &fetch), Found::None);
        assert!(!cache.join("lyrics").exists(), "nothing written either: turning online lookup on later still fetches");
    }
}
