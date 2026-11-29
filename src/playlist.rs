//! Playlists: `.m3u8` files in the app's data folder (`~/.local/share/spindle/playlists/`), never in the music folder.
use crate::config::write_atomic;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    /// The file's name without `.m3u8`.
    pub name: String,
    /// In order; entries that point nowhere are kept (the screen shows them as "Can't play").
    pub paths: Vec<PathBuf>,
}

impl Playlist {
    /// Moves entry `i` one place up (-1) or down (+1); returns where it is now.
    pub fn move_entry(&mut self, i: usize, delta: i32) -> usize {
        let to = i as i64 + delta.signum() as i64;
        if i >= self.paths.len() || to < 0 || to as usize >= self.paths.len() {
            return i;
        }
        self.paths.swap(i, to as usize);
        to as usize
    }
}

/// The playlist's file: `/` and NUL can't be in a file name, so they become `_`.
/// The name a typed one is saved and listed under: a file name can't hold `/`, so a look-alike (∕) stands in for it.
pub fn clean_name(typed: &str) -> String {
    typed.replace('/', "\u{2215}").replace('\0', "").trim().to_string()
}

pub fn file_name(name: &str) -> String {
    format!("{}.m3u8", name.replace(['/', '\0'], "_"))
}

/// Every `.m3u8` in `dir`, sorted by name; a missing folder has none.
pub fn list(dir: &Path) -> Vec<Playlist> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Playlist> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = path.file_name()?.to_str()?.strip_suffix(".m3u8")?.to_string();
            let text = std::fs::read_to_string(&path).ok()?;
            let paths = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(|l| dir.join(l)).collect();
            Some(Playlist { name, paths })
        })
        .collect();
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// Writes the playlist (atomically). `info` gives a song's length, artist and title for its `#EXTINF` line.
pub fn save(dir: &Path, p: &Playlist, info: impl Fn(&Path) -> Option<(f64, String, String)>) -> io::Result<()> {
    let mut text = String::from("#EXTM3U\n");
    for path in &p.paths {
        let line = match info(path) {
            Some((secs, artist, title)) => format!("#EXTINF:{},{artist} - {title}", secs.round() as i64),
            None => format!("#EXTINF:-1,{}", path.file_stem().unwrap_or_default().to_string_lossy()),
        };
        text += &format!("{line}\n{}\n", path.display());
    }
    write_atomic(&dir.join(file_name(&p.name)), text.as_bytes())
}

fn taken(dir: &Path, name: &str) -> io::Result<()> {
    if dir.join(file_name(name)).exists() {
        Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("A playlist named {name} already exists.")))
    } else {
        Ok(())
    }
}

/// A new, empty playlist; never replaces one with the same name.
pub fn create(dir: &Path, name: &str) -> io::Result<()> {
    taken(dir, name)?;
    save(dir, &Playlist { name: name.into(), paths: Vec::new() }, |_| None)
}

pub fn delete(dir: &Path, name: &str) -> io::Result<()> {
    std::fs::remove_file(dir.join(file_name(name)))
}

/// Renames the file; never replaces another playlist.
pub fn rename(dir: &Path, old: &str, new: &str) -> io::Result<()> {
    if file_name(old) != file_name(new) {
        taken(dir, new)?;
    }
    std::fs::rename(dir.join(file_name(old)), dir.join(file_name(new)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spindle-playlist-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn none(_: &Path) -> Option<(f64, String, String)> {
        None
    }

    #[test]
    fn roundtrip_unicode_names() {
        let dir = tmp("unicode");
        let p = Playlist {
            name: "Nhạc đêm 夜".into(),
            paths: vec!["/m/China/忘了.mp3".into(), "/m/kpop/a b.mp3".into(), "/m/Không đáng.mp3".into()],
        };
        save(&dir, &p, |path| (path.ends_with("忘了.mp3")).then(|| (201.4, "Mộng Phi Thuyền".into(), "Quên Rồi".into()))).unwrap();
        assert!(dir.join("Nhạc đêm 夜.m3u8").exists());
        assert!(!dir.join("Nhạc đêm 夜.m3u8.tmp").exists());
        let text = std::fs::read_to_string(dir.join("Nhạc đêm 夜.m3u8")).unwrap();
        assert!(text.starts_with("#EXTM3U\n#EXTINF:201,Mộng Phi Thuyền - Quên Rồi\n/m/China/忘了.mp3\n"), "{text}");
        assert!(text.contains("#EXTINF:-1,a b\n/m/kpop/a b.mp3\n"), "unknown songs get -1 and their file name: {text}");
        assert_eq!(list(&dir), vec![p]);
    }

    #[test]
    fn relative_paths_resolved() {
        let dir = tmp("relative");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mix.m3u8"), "#EXTM3U\r\n#EXTINF:3,a - b\r\nsongs/x.mp3\r\n\r\n/abs/y.mp3\r\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "/abs/z.mp3\n").unwrap();
        std::fs::write(dir.join("half.m3u8.tmp"), "/abs/z.mp3\n").unwrap();
        assert_eq!(list(&dir), vec![Playlist { name: "mix".into(), paths: vec![dir.join("songs/x.mp3"), "/abs/y.mp3".into()] }]);
    }

    #[test]
    fn missing_entries_kept_and_flagged() {
        let dir = tmp("missing");
        let p = Playlist { name: "gone".into(), paths: vec!["/nowhere/at/all.mp3".into()] };
        save(&dir, &p, none).unwrap();
        // the entry stays in the playlist; the screen shows it as "Can't play" and playing skips it
        assert_eq!(list(&dir)[0].paths, p.paths);
    }

    #[test]
    fn rename_moves_file() {
        let dir = tmp("rename");
        save(&dir, &Playlist { name: "a".into(), paths: vec!["/x.mp3".into()] }, none).unwrap();
        rename(&dir, "a", "b").unwrap();
        assert!(!dir.join("a.m3u8").exists());
        assert_eq!(list(&dir), vec![Playlist { name: "b".into(), paths: vec!["/x.mp3".into()] }]);
    }

    #[test]
    fn rename_and_create_never_overwrite_another_playlist() {
        let dir = tmp("clash");
        save(&dir, &Playlist { name: "a".into(), paths: vec!["/x.mp3".into()] }, none).unwrap();
        save(&dir, &Playlist { name: "b".into(), paths: vec!["/y.mp3".into()] }, none).unwrap();
        assert!(rename(&dir, "a", "b").is_err());
        assert!(create(&dir, "b").is_err());
        assert_eq!(list(&dir).len(), 2);
        create(&dir, "c").unwrap();
        assert_eq!(list(&dir)[2], Playlist { name: "c".into(), paths: vec![] });
    }

    #[test]
    fn a_name_is_listed_as_it_was_saved() {
        let dir = tmp("names");
        for typed in ["AC/DC", " Lo-fi / study ", "a\0b"] {
            let name = clean_name(typed);
            create(&dir, &name).unwrap();
            assert!(list(&dir).iter().any(|p| p.name == name), "{typed:?} saved as {name:?}");
        }
        assert_eq!(clean_name("AC/DC"), "AC\u{2215}DC", "a slash look-alike, so the name still reads as typed");
        assert_eq!(clean_name("  "), "");
    }

    #[test]
    fn delete_removes_the_file() {
        let dir = tmp("delete");
        save(&dir, &Playlist { name: "a".into(), paths: vec![] }, none).unwrap();
        delete(&dir, "a").unwrap();
        assert!(list(&dir).is_empty());
    }

    #[test]
    fn slash_in_name_sanitised() {
        assert_eq!(file_name("AC/DC\0live"), "AC_DC_live.m3u8");
        assert_eq!(file_name("Nhạc đêm"), "Nhạc đêm.m3u8");
    }

    #[test]
    fn move_entry_swaps_and_clamps() {
        let mut p = Playlist { name: "p".into(), paths: vec!["/a".into(), "/b".into(), "/c".into()] };
        assert_eq!(p.move_entry(0, 1), 1);
        assert_eq!(p.paths, [PathBuf::from("/b"), "/a".into(), "/c".into()]);
        assert_eq!(p.move_entry(0, -1), 0, "the top row stays on top");
        assert_eq!(p.move_entry(2, 1), 2, "the bottom row stays at the bottom");
        assert_eq!(p.paths, [PathBuf::from("/b"), "/a".into(), "/c".into()]);
        assert_eq!(p.move_entry(7, 1), 7, "past the end changes nothing");
    }

    #[test]
    fn missing_folder_lists_nothing() {
        assert!(list(&tmp("none")).is_empty());
    }
}
