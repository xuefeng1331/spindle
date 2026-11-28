use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
fn main() {
    let f = std::env::args().nth(1).unwrap();
    let mss = MediaSourceStream::new(Box::new(std::fs::File::open(&f).unwrap()), Default::default());
    let mut h = Hint::new(); h.with_extension("mp3");
    let mut r = symphonia::default::get_probe().probe(&h, mss, FormatOptions::default(), Default::default()).unwrap();
    let t = r.default_track(TrackType::Audio).unwrap().clone();
    let p = t.codec_params.as_ref().unwrap().audio().unwrap().clone();
    println!("start {} dur {:?} frames {:?} delay {:?} padding {:?}", t.start_ts.get(), t.duration, t.num_frames, t.delay, t.padding);
    println!("tracks {} params rate {:?} ch {:?}", r.tracks().len(), p.sample_rate, p.channels);
    let mut d = spindle::audio::codecs().make_audio_decoder(&p, &AudioDecoderOptions::default()).unwrap();
    let (mut last, mut n, mut errs, mut other, mut peak, mut frames) = (None, 0u64, 0, 0, 0f32, 0usize);
    let mut v: Vec<f32> = Vec::new();
    loop {
        let pk = match r.next_packet() { Ok(Some(p)) => p, Ok(None) => { println!("end of stream"); break } Err(e) => { println!("next_packet error after {n} packets: {e}"); break } };
        if pk.track_id != t.id { other += 1; continue }
        n += 1;
        if n <= 3 || n == 1000 { println!("packet {n}: pts {} dur {} trim_start {} trim_end {} bytes {}", pk.pts.get(), pk.dur.get(), pk.trim_start.get(), pk.trim_end.get(), pk.data.len()); }
        match d.decode(&pk) {
            Err(e) => { errs += 1; if errs < 4 { println!("decode error at packet {n}: {e}") } }
            Ok(b) => {
                let s = (b.spec().channels().count(), b.spec().rate());
                if Some(s) != last { println!("packet {n}: shape {s:?} frames {}", b.frames()); last = Some(s); }
                b.copy_to_vec_interleaved::<f32>(&mut v);
                frames += b.frames();
                peak = v.iter().fold(peak, |a, x| a.max(x.abs()));
            }
        }
    }
    println!("{n} packets, {other} other-track, {errs} decode errors, {frames} frames, peak {peak}");
}
