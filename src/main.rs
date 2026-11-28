use spindle::config::{Paths, Settings, load};
use spindle::library::scan;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--print-titles") {
        let root = args.get(1).map(PathBuf::from).unwrap_or_else(|| load::<Settings>(&Paths::new().config.join("config.toml")).music_root);
        print_titles(scan(&root, None, None));
        return;
    }
    println!("spindle");
}

/// `filename ⇒ title — artist`, one per song, to check the display names against the files.
fn print_titles(lib: spindle::library::Library) {
    for t in &lib.tracks {
        let file = t.path.file_name().unwrap_or_default().to_string_lossy();
        match &t.artist {
            Some(a) => println!("{file} ⇒ {} — {a}", t.title),
            None => println!("{file} ⇒ {}", t.title),
        }
    }
}
