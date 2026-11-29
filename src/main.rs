use spindle::audio::engine::{Command, Engine, EngineEvent};
use spindle::config::{Paths, Settings, load};
use spindle::library::scan;
use std::path::PathBuf;
use std::time::Duration;

fn main() {
    let _ = spindle::perf::START.set(std::time::Instant::now());
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--perf") {
        let Some(secs) = args.get(1).and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0) else {
            eprintln!("usage: spindle --perf <seconds>");
            std::process::exit(2);
        };
        let _ = spindle::perf::PERF_SECS.set(secs);
    }
    if args.first().map(String::as_str) == Some("--print-titles") {
        let roots = args.get(1).map(|r| vec![PathBuf::from(r)]).unwrap_or_else(|| load::<Settings>(&Paths::new().config.join("config.toml")).music_folders);
        print_titles(scan(&roots, None, None));
        return;
    }
    if args.first().map(String::as_str) == Some("--play") {
        if let Err(e) = play(&args[1..]) {
            eprintln!("spindle: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = spindle::ui::run() {
        eprintln!("spindle: {e}");
        std::process::exit(1);
    }
}

/// `spindle --play [--muted] <file>…`: plays the files gaplessly without a window. Type p (pause/resume), t (tick),
/// m (mute), a number (seek to that many seconds) or q (quit), each followed by Enter. Prints the engine's state
/// every second.
fn play(args: &[String]) -> anyhow::Result<()> {
    let muted = args.iter().any(|a| a == "--muted");
    let files: Vec<PathBuf> = args.iter().filter(|a| *a != "--muted").map(PathBuf::from).collect();
    anyhow::ensure!(!files.is_empty(), "usage: spindle --play [--muted] <file>…");
    let engine = Engine::start()?;
    let (mut paused, mut mute) = (false, muted);
    engine.send(Command::Mute(mute));
    engine.send(Command::Load { path: files[0].clone(), start_secs: 0.0, gain_db: 0.0, play: true });
    let (line_tx, mut lines) = crossbeam_channel::unbounded();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let _ = line_tx.send(line);
        }
    });
    let tick = crossbeam_channel::tick(Duration::from_secs(1));
    let index = |p: &PathBuf| files.iter().position(|f| f == p).unwrap_or(0);
    loop {
        crossbeam_channel::select! {
            recv(engine.events) -> ev => match ev? {
                EngineEvent::TrackStarted { path, .. } => {
                    println!("▶ {}", path.display());
                    engine.send(Command::SetNext { path: files.get(index(&path) + 1).cloned(), gain_db: 0.0 });
                }
                EngineEvent::LoadFailed(path) => {
                    eprintln!("can't play {}", path.display());
                    let after = files.get(index(&path) + 1).cloned();
                    if engine.snapshot().serial == 0 {
                        // the first file failed: start with the one after it
                        match after {
                            Some(p) => engine.send(Command::Load { path: p, start_secs: 0.0, gain_db: 0.0, play: true }),
                            None => return Ok(()),
                        }
                    } else {
                        engine.send(Command::SetNext { path: after, gain_db: 0.0 });
                    }
                }
                EngineEvent::Ended => {
                    println!("■ end");
                    return Ok(());
                }
            },
            recv(lines) -> line => match line.as_deref().map(str::trim) {
                Ok("q") => return Ok(()),
                Ok("p") => {
                    paused = !paused;
                    engine.send(if paused { Command::Pause } else { Command::Play });
                }
                Ok("t") => engine.send(Command::Tick),
                Ok("m") => {
                    mute = !mute;
                    engine.send(Command::Mute(mute));
                }
                Ok(n) => match n.parse::<f64>() {
                    Ok(secs) => engine.send(Command::Seek(secs)),
                    Err(_) => eprintln!("p, t, m, q or a number of seconds"),
                },
                Err(_) => lines = crossbeam_channel::never(), // stdin closed: keep playing
            },
            recv(tick) -> _ => {
                let s = engine.snapshot();
                println!(
                    "{:7.1} / {:.1} s  rate {:+.2}  {}  starved {}  late {}  worst callback {} µs",
                    s.pos_secs, s.duration_secs, s.rate, if s.playing { "playing" } else { "paused" },
                    s.starved_frames, s.late_callbacks, s.worst_callback_us
                );
            }
        }
    }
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
