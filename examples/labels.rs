//! Dev tool: renders record labels to PNG files for a look, using the real renderer.
//!
//! cargo run --release --example labels -- <out dir> <px> [colourway] [title | artist]…
use spindle::palette::Colourway;
use spindle::ui::label::{render_grooves, render_printed, render_sheen};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (out, px) = (std::path::PathBuf::from(&args[0]), args[1].parse().unwrap());
    let colourway = Colourway::ALL.into_iter().find(|c| c.name().replace(' ', "-").eq_ignore_ascii_case(&args[2])).unwrap_or_default();
    std::fs::create_dir_all(&out).unwrap();
    for (i, spec) in args[3..].iter().enumerate() {
        let (title, artist) = spec.split_once(" | ").map_or((spec.as_str(), None), |(t, a)| (t, Some(a)));
        render_printed(title, artist, &colourway.palette(), px).save(out.join(format!("label{i}.png"))).unwrap();
    }
    render_grooves(px).save(out.join("grooves.png")).unwrap();
    render_sheen(px).save(out.join("sheen.png")).unwrap();
}
