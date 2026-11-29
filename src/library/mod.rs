//! The music library: scanning, display names, search.
pub mod cache;
pub mod clean;
pub mod cover;
pub mod loudness;
pub mod search;

use clean::clean_name;
use lofty::prelude::*;
use rayon::prelude::*;
use search::SearchIndex;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// Extensions (any case) Spindle lists. Each one is decodable; `audio::tests` and `FORMATS` prove it.
const AUDIO: [&str; 15] = ["mp3", "mp2", "flac", "ogg", "oga", "opus", "m4a", "m4b", "aac", "wav", "aiff", "aif", "caf", "webm", "mka"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub path: PathBuf,
    /// Index into `Library::folders`.
    pub folder: usize,
    pub title: String,
    pub artist: Option<String>,
    /// 0.0 when the file couldn't be read.
    pub duration_secs: f64,
    pub cover_key: Option<String>,
    pub loudness: Option<Loudness>,
    /// Modification time in nanoseconds since the epoch; with `size`, tells whether a rescan can reuse this entry.
    pub mtime: i64,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Loudness {
    pub integrated_lufs: f32,
    pub true_peak_dbtp: f32,
}

/// A directory that directly holds audio files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
    /// Indices into `Library::tracks`, in natural filename order.
    pub tracks: Vec<usize>,
}

pub struct Library {
    /// The music folders it was scanned from.
    pub roots: Vec<PathBuf>,
    pub tracks: Vec<Track>,
    pub folders: Vec<Folder>,
    pub search: SearchIndex,
}

impl Library {
    /// Builds the search index; callers guarantee every `track.folder` is a valid folder index.
    pub fn new(roots: Vec<PathBuf>, tracks: Vec<Track>, folders: Vec<Folder>) -> Library {
        let search = SearchIndex::new(tracks.iter().map(|t| (t.title.as_str(), t.artist.as_deref(), folders[t.folder].name.as_str())));
        Library { roots, tracks, folders, search }
    }
}

/// Finds every audio file under the music folders `roots`, as one list of folders by name. Entries of `previous` whose path, mtime and size still match are reused
/// (keeping their loudness and cover); the rest have their tags read in parallel. With `covers`, cover art is cut
/// into that directory for new or changed tracks. A missing root adds nothing.
pub fn scan<P: AsRef<Path>>(roots: &[P], previous: Option<&Library>, covers: Option<&Path>) -> Library {
    let mut files = Vec::new();
    for r in roots {
        walk(r.as_ref(), &mut files);
    }
    files.sort();
    files.dedup(); // a music folder inside another is walked twice
    let mut by_dir: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
    for f in files {
        by_dir.entry(f.parent().unwrap_or(Path::new("")).to_path_buf()).or_default().push(f);
    }
    let mut dirs: Vec<(String, PathBuf, Vec<PathBuf>)> = by_dir
        .into_iter()
        .map(|(dir, mut files)| {
            files.sort_by(|a, b| natural_cmp(&file_name(a), &file_name(b)));
            (file_name(&dir), dir, files)
        })
        .collect();
    // two folders of one name say which folder each is in: "kpop · Downloads"
    // shortcut: two whose parents share a name too stay alike; show more of the path if that ever happens
    let mut named: HashMap<String, usize> = HashMap::new();
    for d in &dirs {
        *named.entry(d.0.clone()).or_default() += 1;
    }
    for d in &mut dirs {
        if named[&d.0] > 1 {
            d.0 = format!("{} · {}", d.0, d.1.parent().map(file_name).unwrap_or_default());
        }
    }
    dirs.sort_by(|a, b| natural_cmp(&a.0, &b.0).then_with(|| a.1.cmp(&b.1)));

    let prev: HashMap<&Path, &Track> = previous.map(|l| l.tracks.iter().map(|t| (t.path.as_path(), t)).collect()).unwrap_or_default();
    let jobs: Vec<(usize, &PathBuf)> = dirs.iter().enumerate().flat_map(|(i, d)| d.2.iter().map(move |f| (i, f))).collect();
    let tracks: Vec<Track> = jobs.par_iter().map(|&(folder, path)| read_track(path, folder, &prev, covers)).collect();

    let mut next = 0;
    let folders = dirs
        .into_iter()
        .map(|(name, path, files)| {
            let tracks = (next..next + files.len()).collect();
            next += files.len();
            Folder { name, path, tracks }
        })
        .collect();
    Library::new(roots.iter().map(|r| r.as_ref().to_path_buf()).collect(), tracks, folders)
}

/// Collects audio files. Skips dot-directories and never follows a symlink to a directory (so loops end).
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let (path, Ok(kind)) = (e.path(), e.file_type()) else { continue };
        if kind.is_dir() {
            if !e.file_name().to_string_lossy().starts_with('.') {
                walk(&path, out);
            }
        } else if (kind.is_file() || (kind.is_symlink() && path.is_file())) && is_audio(&path) {
            out.push(path);
        }
    }
}

fn is_audio(path: &Path) -> bool {
    path.extension().is_some_and(|x| AUDIO.contains(&x.to_string_lossy().to_lowercase().as_str()))
}

fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn read_track(path: &Path, folder: usize, prev: &HashMap<&Path, &Track>, covers: Option<&Path>) -> Track {
    let (mtime, size) = std::fs::metadata(path).map(|m| (m.mtime() * 1_000_000_000 + m.mtime_nsec(), m.len())).unwrap_or((0, 0));
    let cut_cover = |key: String| covers.and_then(|dir| cover::extract(path, dir, &key)).map(|_| key);
    if let Some(p) = prev.get(path).filter(|p| p.mtime == mtime && p.size == size) {
        let mut t = Track { folder, ..(*p).clone() };
        // the cover cache may have been cleared since
        if let (Some(dir), Some(key)) = (covers, &t.cover_key) {
            if !dir.join(format!("{key}.png")).exists() {
                t.cover_key = cut_cover(key.clone());
            }
        }
        return t;
    }
    // The tag reader goes by content, not extension (.oga, .m4b, misnamed files). When it can't read a file,
    // the file still lists under its cleaned name, with the container's length if the decoder can find one.
    let read = lofty::probe::Probe::open(path).ok().and_then(|p| p.guess_file_type().ok()).and_then(|p| p.read().ok());
    let (tag_title, tag_artist, tag_secs) = match read {
        Some(file) => {
            let tag = file.primary_tag().or_else(|| file.first_tag());
            let text = |f: fn(&lofty::tag::Tag) -> Option<std::borrow::Cow<'_, str>>| tag.and_then(f).map(|s| s.into_owned());
            (text(|t| t.title()), text(|t| t.artist()), file.properties().duration().as_secs_f64())
        }
        None => (None, None, 0.0),
    };
    // lofty reports 0 for some files it reads (fragmented MP4s): ask the decoder then
    let duration_secs = if tag_secs > 0.0 { tag_secs } else { crate::audio::probe_duration(path).unwrap_or(0.0) };
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = clean_name(&stem, tag_title.as_deref(), tag_artist.as_deref());
    let cover_key = cut_cover(cover::cover_key(path, mtime));
    Track { path: path.to_path_buf(), folder, title: name.title, artist: name.artist, duration_secs, cover_key, loudness: None, mtime, size }
}

/// Case-insensitive order where digit runs compare as numbers: "Track 2" < "track 10".
fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let num = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        s.push(c);
                    }
                    s
                };
                let (na, nb) = (num(&mut a), num(&mut b));
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

/// Each listed extension, the fixture it is tested with, and the title a scan shows: the tag's, or the file name
/// when the container or the tag reader has none.
#[cfg(test)]
pub(crate) const FORMATS: [(&str, &str, &str); 15] = [
    ("mp3", "tone.mp3", "Tone mp3"),
    ("mp2", "tone.mp2", "tone"),
    ("flac", "tone.flac", "Tone flac"),
    ("ogg", "tone.ogg", "Tone ogg"),
    ("oga", "tone.ogg", "Tone ogg"),
    ("opus", "tone.opus", "Tone opus"),
    ("m4a", "tone.m4a", "Tone m4a"),
    ("m4b", "tone.m4a", "Tone m4a"),
    ("aac", "tone.aac", "Tone aac"),
    ("wav", "tone.wav", "Tone wav"),
    ("aiff", "tone.aiff", "Tone aiff"),
    ("aif", "tone.aiff", "Tone aiff"),
    ("caf", "tone.caf", "tone"),
    ("webm", "tone.webm", "tone"),
    ("mka", "tone.mka", "tone"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Paths;
    use std::fs;
    use std::path::{Path, PathBuf};

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    fn tmp(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("spindle-scan-{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn put(root: &Path, rel: &str, fixture_name: &str) {
        let to = root.join(rel);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(fixture(fixture_name), to).unwrap();
    }

    fn by_name<'a>(lib: &'a Library, file: &str) -> Option<&'a Track> {
        lib.tracks.iter().find(|t| t.path.file_name().unwrap() == file)
    }

    fn file_names(lib: &Library) -> Vec<&str> {
        lib.tracks.iter().map(|t| t.path.file_name().unwrap().to_str().unwrap()).collect()
    }

    #[test]
    fn scan_fixtures() {
        let root = tmp("fixtures");
        put(&root, "a/sine440_2s.mp3", "sine440_2s.mp3");
        put(&root, "a/cover.mp3", "cover.mp3");
        put(&root, "b/tagless.wav", "tagless.wav");
        let lib = scan(&[&root], None, None);
        let names: Vec<&str> = lib.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        let sine = by_name(&lib, "sine440_2s.mp3").unwrap();
        assert_eq!((sine.title.as_str(), sine.artist.as_deref()), ("Sine A", Some("Test")));
        assert!((sine.duration_secs - 2.0).abs() < 0.05, "duration {}", sine.duration_secs);
        let wav = by_name(&lib, "tagless.wav").unwrap();
        assert_eq!((wav.title.as_str(), wav.artist.as_deref()), ("tagless", None));
        assert!((wav.duration_secs - 0.5).abs() < 0.05, "duration {}", wav.duration_secs);
        for (i, f) in lib.folders.iter().enumerate() {
            assert!(f.tracks.iter().all(|&t| lib.tracks[t].folder == i), "folder {} lists a stranger", f.name);
        }
        assert_eq!(lib.folders.iter().map(|f| f.tracks.len()).sum::<usize>(), lib.tracks.len());
        assert_eq!(lib.search.search("tagless b").len(), 1);
    }

    #[test]
    fn audio_list_matches_tested_formats() {
        let mut listed: Vec<&str> = AUDIO.to_vec();
        let mut tested: Vec<&str> = FORMATS.iter().map(|f| f.0).collect();
        listed.sort();
        tested.sort();
        assert_eq!(listed, tested);
    }

    #[test]
    fn scan_reads_every_format() {
        let root = tmp("formats");
        for (ext, fixture_name, _) in FORMATS {
            put(&root, &format!("f/tone.{ext}"), fixture_name);
        }
        let lib = scan(&[&root], None, None);
        for (ext, _, title) in FORMATS {
            let t = by_name(&lib, &format!("tone.{ext}")).unwrap_or_else(|| panic!("{ext}: not found"));
            assert_eq!(t.title, title, "{ext}");
            assert!((t.duration_secs - 0.5).abs() < 0.1, "{ext}: duration {}", t.duration_secs);
        }
    }

    #[test]
    fn scan_fills_cover_keys() {
        let root = tmp("covers");
        put(&root, "music/a/cover.mp3", "cover.mp3");
        put(&root, "music/a/tagless.wav", "tagless.wav");
        let (music, covers) = (root.join("music"), root.join("covers"));
        let first = scan(&[&music], None, Some(&covers));
        let key = by_name(&first, "cover.mp3").unwrap().cover_key.clone().expect("cover.mp3 has a cover");
        assert!(covers.join(format!("{key}.png")).exists());
        assert_eq!(by_name(&first, "tagless.wav").unwrap().cover_key, None);
        // the cover cache was cleared: an unchanged track gets its cover back on the next scan
        fs::remove_dir_all(&covers).unwrap();
        let second = scan(&[&music], Some(&first), Some(&covers));
        assert_eq!(by_name(&second, "cover.mp3").unwrap().cover_key.as_deref(), Some(key.as_str()));
        assert!(covers.join(format!("{key}.png")).exists());
    }

    #[test]
    fn scan_merges_music_folders_into_one_list() {
        let base = tmp("roots");
        put(&base, "one/kpop/a.wav", "tagless.wav");
        put(&base, "two/kpop/b.wav", "tagless.wav");
        put(&base, "two/chill/c.wav", "tagless.wav");
        let roots = [base.join("one"), base.join("two"), base.join("two/chill")]; // the last is inside the second
        let lib = scan(&roots, None, None);
        let names: Vec<&str> = lib.folders.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["chill", "kpop · one", "kpop · two"], "by name; a shared name says which folder it's in");
        assert_eq!(file_names(&lib).len(), 3, "a song in two music folders shows once");
        assert_eq!(lib.roots, roots);
        assert_eq!(scan::<PathBuf>(&[], None, None).tracks.len(), 0, "no music folders");
    }

    #[test]
    fn a_cache_from_one_music_folder_still_loads() {
        let paths = Paths::under(&tmp("cache-one"));
        fs::create_dir_all(&paths.cache).unwrap();
        fs::write(paths.cache.join("library.json"), r#"{"version":1,"root":"/m","tracks":[],"folders":[]}"#).unwrap();
        assert_eq!(cache::load(&paths).expect("loads").roots, [PathBuf::from("/m")]);
    }

    #[test]
    fn tracks_in_natural_order() {
        let root = tmp("natural");
        for f in ["Track 10.wav", "track 2.wav", "Track 1.wav"] {
            put(&root, &format!("x/{f}"), "tagless.wav");
        }
        let lib = scan(&[&root], None, None);
        assert_eq!(file_names(&lib), ["Track 1.wav", "track 2.wav", "Track 10.wav"]);
    }

    #[test]
    fn scan_reuses_unchanged() {
        let root = tmp("reuse");
        put(&root, "a/sine440_2s.mp3", "sine440_2s.mp3");
        put(&root, "a/part_a.mp3", "part_a.mp3");
        let mut first = scan(&[&root], None, None);
        let loud = Loudness { integrated_lufs: -14.0, true_peak_dbtp: -1.0 };
        for t in &mut first.tracks {
            t.loudness = Some(loud);
            t.cover_key = Some("k".into());
        }
        fs::copy(fixture("sine440_2s.mp3"), root.join("a/part_a.mp3")).unwrap(); // part_a changes size
        let second = scan(&[&root], Some(&first), None);
        let sine = by_name(&second, "sine440_2s.mp3").unwrap();
        assert_eq!((sine.loudness, sine.cover_key.as_deref()), (Some(loud), Some("k")));
        let changed = by_name(&second, "part_a.mp3").unwrap();
        assert_eq!((changed.loudness, changed.cover_key.as_deref()), (None, None));
    }

    #[test]
    fn cache_roundtrip() {
        let root = tmp("cache");
        put(&root, "music/a/sine440_2s.mp3", "sine440_2s.mp3");
        put(&root, "music/b/tagless.wav", "tagless.wav");
        let paths = Paths::under(&root.join("spindle"));
        assert!(cache::load(&paths).is_none());
        let lib = scan(&[root.join("music")], None, None);
        cache::save(&paths, &lib).unwrap();
        let back = cache::load(&paths).unwrap();
        assert_eq!(back.roots, lib.roots);
        assert_eq!(back.tracks, lib.tracks);
        assert_eq!(back.folders, lib.folders);
        assert_eq!(back.search.search("sine"), lib.search.search("sine"));
        fs::write(paths.cache.join("library.json"), "{oops").unwrap();
        assert!(cache::load(&paths).is_none());
    }

    #[test]
    fn fragmented_mp4_gets_its_length_from_the_decoder() {
        // lofty reads the tags but reports length 0 for fragmented MP4s (the user's "WIMY - pages")
        let root = tmp("fragmented");
        put(&root, "a/fragmented.m4a", "fragmented.m4a");
        let lib = scan(&[&root], None, None);
        let t = by_name(&lib, "fragmented.m4a").unwrap();
        assert!((t.duration_secs - 1.0).abs() < 0.05, "duration {}", t.duration_secs);
    }

    #[test]
    fn scan_hygiene() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp("hygiene");
        put(&root, "m/X.MP3", "sine440_2s.mp3");
        fs::write(root.join("m/notes.txt"), "hi").unwrap();
        put(&root, "m/.hidden/y.mp3", "sine440_2s.mp3");
        std::os::unix::fs::symlink(".", root.join("m/loop")).unwrap();
        fs::write(root.join("m/broken.mp3"), b"").unwrap();
        put(&root, "m/unreadable.mp3", "sine440_2s.mp3");
        fs::set_permissions(root.join("m/unreadable.mp3"), fs::Permissions::from_mode(0o000)).unwrap();

        let lib = scan(&[&root], None, None);
        let mut files = file_names(&lib);
        files.sort();
        assert_eq!(files, ["X.MP3", "broken.mp3", "unreadable.mp3"]);
        let broken = by_name(&lib, "broken.mp3").unwrap();
        assert_eq!((broken.title.as_str(), broken.duration_secs), ("broken", 0.0));

        let missing = scan(&[root.join("nope")], None, None);
        assert_eq!((missing.tracks.len(), missing.folders.len()), (0, 0));
        let empty = scan(&[tmp("hygiene-empty")], None, None);
        assert_eq!((empty.tracks.len(), empty.folders.len()), (0, 0));
    }
}
