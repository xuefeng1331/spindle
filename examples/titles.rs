//! Dev tool: every song as folder \t filename \t title \t artist, using the real scanner.
//!
//! cargo run --release --example titles [-- <root>]              (default ~/Music)
//! cargo run --release --example titles -- --search khong dang   (only the rows that match)
use spindle::library::scan;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, query) = match args.first().map(String::as_str) {
        Some("--search") => (None, Some(args[1..].join(" "))),
        _ => (args.first().map(PathBuf::from), None),
    };
    let lib = scan(&[root.unwrap_or_else(|| dirs::home_dir().unwrap().join("Music"))], None, None);
    let hits: Vec<usize> = match query {
        Some(q) => lib.search.search(&q),
        None => (0..lib.tracks.len()).collect(),
    };
    for i in hits {
        let t = &lib.tracks[i];
        let stem = t.path.file_stem().unwrap_or_default().to_string_lossy();
        println!("{}\t{stem}\t{}\t{}", lib.folders[t.folder].name, t.title, t.artist.as_deref().unwrap_or_default());
    }
}
