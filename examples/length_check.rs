use rayon::prelude::*;
use spindle::audio::decode::{FileSource, FrameSource};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

fn straight(path: &std::path::Path) -> Option<u64> {
    let mut hint = Hint::new();
    hint.with_extension(path.extension()?.to_str()?);
    let mss = MediaSourceStream::new(Box::new(std::fs::File::open(path).ok()?), Default::default());
    let mut reader = symphonia::default::get_probe().probe(&hint, mss, FormatOptions::default(), MetadataOptions::default()).ok()?;
    let track = reader.default_track(TrackType::Audio)?.clone();
    let mut dec = spindle::audio::decoder(&track)?;
    let (mut frames, mut v) = (0u64, Vec::<f32>::new());
    while let Ok(Some(p)) = reader.next_packet() {
        if p.track_id != track.id { continue }
        if let Ok(buf) = dec.decode(&p) {
            let ch = buf.spec().channels().count().max(1);
            buf.copy_to_vec_interleaved::<f32>(&mut v);
            frames += (v.len() / ch) as u64;
        }
    }
    Some(frames)
}

fn main() {
    let files: Vec<std::path::PathBuf> = std::env::args().skip(1).map(Into::into).collect();
    let rows: Vec<String> = files.par_iter().map(|f| {
        let src = FileSource::open(f);
        let stated = src.as_ref().map(|s| s.info().total_frames).unwrap_or(0);
        let rate = src.as_ref().map(|s| s.info().rate).unwrap_or(44_100) as f64;
        let real = straight(f).unwrap_or(0);
        let diff = (real as f64 - stated as f64) / rate;
        format!("{diff:+9.3} s  stated {:8.2} s  real {:8.2} s  {}", stated as f64 / rate, real as f64 / rate, f.file_name().unwrap().to_string_lossy())
    }).collect();
    let mut rows = rows; rows.sort_by(|a, b| b.split_whitespace().next().unwrap().parse::<f64>().unwrap().total_cmp(&a.split_whitespace().next().unwrap().parse::<f64>().unwrap()));
    println!("{} files; largest real-minus-stated first:", rows.len());
    for r in rows.iter().take(8) { println!("{r}"); }
    println!("...");
    for r in rows.iter().rev().take(4).collect::<Vec<_>>().into_iter().rev() { println!("{r}"); }
}
