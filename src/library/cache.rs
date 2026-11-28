//! library.json: the scanned library, so the next launch skips reading tags. The search index is rebuilt on load.
use super::{Folder, Library, Track};
use crate::config::{Paths, write_atomic};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::{Path, PathBuf};

/// Bump when `Track` or `Folder` change shape, so an old cache is rescanned instead of misread.
const VERSION: u32 = 1;

#[derive(Deserialize)]
struct Stored {
    version: u32,
    root: PathBuf,
    tracks: Vec<Track>,
    folders: Vec<Folder>,
}

#[derive(Serialize)]
struct StoredRef<'a> {
    version: u32,
    root: &'a Path,
    tracks: &'a [Track],
    folders: &'a [Folder],
}

fn file(paths: &Paths) -> PathBuf {
    paths.cache.join("library.json")
}

/// None when there is no cache, or it is unreadable, from another version, or inconsistent.
pub fn load(paths: &Paths) -> Option<Library> {
    let s: Stored = serde_json::from_slice(&std::fs::read(file(paths)).ok()?).ok()?;
    let consistent = s.version == VERSION
        && s.tracks.iter().all(|t| t.folder < s.folders.len())
        && s.folders.iter().flat_map(|f| &f.tracks).all(|&i| i < s.tracks.len());
    consistent.then(|| Library::new(s.root, s.tracks, s.folders))
}

pub fn save(paths: &Paths, lib: &Library) -> io::Result<()> {
    let stored = StoredRef { version: VERSION, root: &lib.root, tracks: &lib.tracks, folders: &lib.folders };
    write_atomic(&file(paths), &serde_json::to_vec(&stored).map_err(io::Error::other)?)
}
