//! Settings (`config.toml`), resume state (`state.toml`) and where Spindle keeps its files.
use crate::palette::Colourway;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub colourway: Colourway,
    #[serde(alias = "music_root", deserialize_with = "one_or_many")] // music_root: before there could be several
    pub music_folders: Vec<PathBuf>,
    pub vinyl_audio: bool,
    pub crackle: bool,
    pub clicks: bool,
    pub leveling: bool,
    pub visualizer: bool,
    pub online_lyrics: bool,
    /// A picture on the pocket's face instead of the colourway's aluminium.
    pub picture: Option<Picture>,
}

/// The picture on the pocket's face, and how it sits there. It always covers the face.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picture {
    pub path: PathBuf,
    /// 100 just covers the face; up to 400.
    pub zoom: u16,
    /// Degrees clockwise, -180 to 180.
    pub tilt: i16,
    /// Which part shows: 0 the left (top) of the picture, 100 its right (bottom).
    pub x: u8,
    pub y: u8,
}

impl Default for Picture {
    fn default() -> Self {
        Self { path: PathBuf::new(), zoom: 100, tilt: 0, x: 50, y: 50 }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            colourway: Colourway::QuartzWhite,
            music_folders: vec![dirs::home_dir().unwrap_or_default().join("Music")],
            vinyl_audio: true,
            crackle: false,
            clicks: true,
            leveling: true,
            visualizer: true,
            online_lyrics: true,
            picture: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// What the play queue was built from, so it can be rebuilt on the next launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum QueueSource {
    Folder(PathBuf),
    Playlist(String),
    /// "Shuffle all": every song.
    All,
}

/// The volume, repeat and shuffle, kept between launches, and where playback is in this run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResumeState {
    // where you were is this run's only: each launch starts with nothing loaded and the library closed
    #[serde(skip)]
    pub track: Option<PathBuf>,
    #[serde(skip)]
    pub position_secs: f64,
    pub volume: f32,
    #[serde(skip)]
    pub expanded: bool,
    #[serde(skip)]
    pub source: Option<QueueSource>,
    pub repeat: Repeat,
    pub shuffle: bool,
}

impl Default for ResumeState {
    fn default() -> Self {
        Self { track: None, position_secs: 0.0, volume: 0.8, expanded: false, source: None, repeat: Repeat::Off, shuffle: false }
    }
}

/// Spindle's own directories. Nothing is ever written inside the music root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
    pub cache: PathBuf,
    pub data: PathBuf,
}

impl Paths {
    /// ~/.config/spindle, ~/.local/state/spindle, ~/.cache/spindle, ~/.local/share/spindle.
    pub fn new() -> Paths {
        let home = dirs::home_dir().unwrap_or_default();
        let dir = |d: Option<PathBuf>, fallback: &str| d.unwrap_or_else(|| home.join(fallback)).join("spindle");
        Paths {
            config: dir(dirs::config_dir(), ".config"),
            state: dir(dirs::state_dir(), ".local/state"),
            cache: dir(dirs::cache_dir(), ".cache"),
            data: dir(dirs::data_dir(), ".local/share"),
        }
    }

    /// The same layout under one root, for tests.
    pub fn under(root: &Path) -> Paths {
        Paths { config: root.join("config"), state: root.join("state"), cache: root.join("cache"), data: root.join("data") }
    }
}

impl Default for Paths {
    fn default() -> Self {
        Self::new()
    }
}

/// Reads a TOML file. A missing file gives the default; an unreadable one is set aside as `<name>.bad`
/// (so the user's edits aren't lost) and gives the default.
pub fn load<T: Default + DeserializeOwned>(path: &Path) -> T {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            eprintln!("spindle: can't read {}: {e}; using defaults", path.display());
            return T::default();
        }
    };
    toml::from_str(&text).unwrap_or_else(|e| {
        let bad = with_suffix(path, ".bad");
        eprintln!("spindle: {} is invalid ({e}); moved it to {} and using defaults", path.display(), bad.display());
        let _ = std::fs::rename(path, &bad);
        T::default()
    })
}

/// A list of paths, or the single path an older file kept in its place.
pub(crate) fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<PathBuf>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Paths {
        One(PathBuf),
        Many(Vec<PathBuf>),
    }
    Ok(match Paths::deserialize(d)? {
        Paths::One(p) => vec![p],
        Paths::Many(v) => v,
    })
}

/// Writes a TOML file atomically.
pub fn save<T: Serialize>(path: &Path, v: &T) -> io::Result<()> {
    write_atomic(path, toml::to_string(v).map_err(io::Error::other)?.as_bytes())
}

/// Parent directories, then `<name>.tmp`, then a rename over the old file, so a crash never leaves half a file.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = with_suffix(path, ".tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// `config.toml` → `config.toml.bad`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Colourway;

    fn tmp(name: &str) -> Paths {
        let root = std::env::temp_dir().join(format!("spindle-config-{name}"));
        let _ = std::fs::remove_dir_all(&root);
        Paths::under(&root)
    }

    #[test]
    fn a_picture_keeps_how_it_sits_and_starts_centred() {
        let path = tmp("picture").config.join("config.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        assert_eq!(Settings::default().picture, None);
        std::fs::write(&path, "[picture]\npath = \"/p/a.jpg\"\n").unwrap();
        let p = load::<Settings>(&path).picture.unwrap();
        assert_eq!((p.path.to_str().unwrap(), p.zoom, p.tilt, p.x, p.y), ("/p/a.jpg", 100, 0, 50, 50));
        let s = Settings { picture: Some(Picture { zoom: 180, tilt: -12, x: 0, y: 100, ..p }), ..Settings::default() };
        save(&path, &s).unwrap();
        assert_eq!(load::<Settings>(&path), s);
    }

    #[test]
    fn default_colourway_is_quartz_white() {
        assert_eq!(Settings::default().colourway, Colourway::QuartzWhite);
        assert_eq!(Colourway::default().name(), "Quartz White");
        assert_eq!(Colourway::ALL[7], Colourway::SaffronOrange);
    }

    #[test]
    fn settings_defaults_match_the_spec() {
        let s = Settings::default();
        assert!(s.vinyl_audio && !s.crackle && s.clicks && s.leveling && s.visualizer && s.online_lyrics);
        assert!(s.music_folders.len() == 1 && s.music_folders[0].ends_with("Music"));
        assert_eq!(ResumeState::default().volume, 0.8);
    }

    #[test]
    fn settings_roundtrip() {
        let path = tmp("settings").config.join("config.toml");
        let s = Settings { colourway: Colourway::CrimsonRed, crackle: true, clicks: false, ..Settings::default() };
        save(&path, &s).unwrap();
        assert_eq!(load::<Settings>(&path), s);
        assert!(std::fs::read_to_string(&path).unwrap().contains("colourway = \"crimson-red\""));
    }

    #[test]
    fn a_config_with_one_music_folder_still_loads() {
        let path = tmp("one-folder").config.join("config.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "colourway = \"crimson-red\"\nmusic_root = \"/home/me/Tunes\"\n").unwrap();
        let s = load::<Settings>(&path);
        assert_eq!(s.music_folders, [PathBuf::from("/home/me/Tunes")]);
        assert_eq!(s.colourway, Colourway::CrimsonRed, "the rest of the file still counts");
        let two = Settings { music_folders: vec!["/a".into(), "/b".into()], ..s };
        save(&path, &two).unwrap();
        assert_eq!(load::<Settings>(&path), two);
    }

    #[test]
    fn only_volume_repeat_and_shuffle_are_kept() {
        let path = tmp("resume").state.join("state.toml");
        let r = ResumeState {
            track: Some("/music/Không Đáng - 不值得.mp3".into()),
            position_secs: 83.5,
            volume: 0.6,
            expanded: true,
            source: Some(QueueSource::Folder("/music/China".into())),
            repeat: Repeat::One,
            shuffle: true,
        };
        save(&path, &r).unwrap();
        assert_eq!(load::<ResumeState>(&path), ResumeState { volume: 0.6, repeat: Repeat::One, shuffle: true, ..ResumeState::default() }, "not where you were");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("track") && !text.contains("position") && !text.contains("expanded") && !text.contains("source"));
        // a file from before still loads, without them
        std::fs::write(&path, "track = \"/m/a.mp3\"\nposition_secs = 12.0\nvolume = 0.5\nexpanded = true\nrepeat = \"all\"\nshuffle = false\n\n[source]\nfolder = \"/m\"\n").unwrap();
        assert_eq!(load::<ResumeState>(&path), ResumeState { volume: 0.5, repeat: Repeat::All, ..ResumeState::default() });
        assert!(!path.with_file_name("state.toml.bad").exists());
    }

    #[test]
    fn missing_file_gives_default() {
        let path = tmp("missing").config.join("config.toml");
        assert_eq!(load::<Settings>(&path), Settings::default());
        assert!(!path.exists());
    }

    #[test]
    fn corrupt_file_gives_default_and_bad_copy() {
        let path = tmp("corrupt").config.join("config.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "colourway = 5").unwrap();
        assert_eq!(load::<Settings>(&path), Settings::default());
        assert!(path.with_file_name("config.toml.bad").exists());
        assert!(!path.exists());
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let path = tmp("partial").config.join("config.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "crackle = true\n").unwrap();
        assert_eq!(load::<Settings>(&path), Settings { crackle: true, ..Settings::default() });
    }
}
