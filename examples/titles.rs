//! Dev tool until Task 5 adds `spindle --print-titles`: prints every song as
//! folder \t filename \t tag title \t tag artist \t clean title \t clean artist (tab-separated).
//!
//! cargo run --release --example titles [-- <root>]   (default ~/Music)
//! cargo run --release --example titles -- --search khong dang   (only the rows that match)
use lofty::prelude::*;
use spindle::library::clean::clean_name;
use spindle::library::search::SearchIndex;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let hidden = e.file_name().to_string_lossy().starts_with('.');
        match e.file_type() {
            Ok(t) if t.is_dir() && !hidden => walk(&p, out),
            Ok(t) if t.is_file() => {
                let ext = p.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
                if ["mp3", "flac", "ogg", "m4a", "wav"].contains(&ext.as_str()) {
                    out.push(p);
                }
            }
            _ => {}
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, query) = match args.first().map(String::as_str) {
        Some("--search") => (None, Some(args[1..].join(" "))),
        _ => (args.first().map(PathBuf::from), None),
    };
    let root = root.unwrap_or_else(|| dirs::home_dir().unwrap().join("Music"));
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for f in files {
        let stem = f.file_stem().unwrap_or_default().to_string_lossy();
        let folder = f.parent().and_then(|p| p.file_name()).unwrap_or_default().to_string_lossy();
        let (tag_title, tag_artist) = match lofty::read_from_path(&f) {
            Ok(tagged) => {
                let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
                (tag.and_then(|t| t.title().map(|s| s.to_string())), tag.and_then(|t| t.artist().map(|s| s.to_string())))
            }
            Err(_) => (None, None),
        };
        let c = clean_name(&stem, tag_title.as_deref(), tag_artist.as_deref());
        lines.push(format!(
            "{folder}\t{stem}\t{}\t{}\t{}\t{}",
            tag_title.unwrap_or_default(),
            tag_artist.unwrap_or_default(),
            c.title,
            c.artist.clone().unwrap_or_default()
        ));
        rows.push((c.title, c.artist, folder.into_owned()));
    }
    let hits: Vec<usize> = match query {
        Some(q) => SearchIndex::new(rows.iter().map(|(t, a, f)| (t.as_str(), a.as_deref(), f.as_str()))).search(&q),
        None => (0..lines.len()).collect(),
    };
    for i in hits {
        println!("{}", lines[i]);
    }
}
