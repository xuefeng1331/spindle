//! Risk spike (throwaway): can cpal 0.18 on PipeWire give hand-to-sound under 30 ms with a quiet callback?
//!
//! cargo run --release --example spike_audio [-- --silent] [-- --secs N] [-- --rate 48000] [-- --pipewire]
//! (`--pipewire` uses the native PipeWire host, enabled in Cargo.toml)
//! Enter plays a click, q + Enter quits. `--silent` plays no sine (timing is measured all the same).
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::io::BufRead;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};


#[derive(Default)]
struct Stats {
    frames: AtomicU32,
    callbacks: AtomicU64,
    worst_us: AtomicU32,
    latency_us: AtomicU32,
    worst_latency_us: AtomicU32,
    late: AtomicU64,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let silent = args.iter().any(|a| a == "--silent");
    let secs: u64 = args.iter().position(|a| a == "--secs").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(0);

    let rate: u32 = args.iter().position(|a| a == "--rate").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(44_100);
    let host = if args.iter().any(|a| a == "--pipewire") {
        cpal::host_from_id(cpal::available_hosts().into_iter().find(|h| format!("{h:?}").to_lowercase().contains("pipewire")).expect("no pipewire host (build with --features cpal/pipewire)")).expect("pipewire host")
    } else {
        cpal::default_host()
    };
    let dev = host.default_output_device().expect("no default output device");
    let channels = dev.default_output_config().map(|c| c.channels()).unwrap_or(2);
    println!("host {:?}, {channels} channels, {rate} Hz", host.id());

    let stats = Arc::new(Stats::default());
    let click = Arc::new(AtomicBool::new(false));
    let mut stream = None;
    let frames: u32 = args.iter().position(|a| a == "--frames").and_then(|i| args.get(i + 1)?.parse().ok()).unwrap_or(512);
    for buffer_size in [cpal::BufferSize::Fixed(frames), cpal::BufferSize::Default] {
        let config = cpal::StreamConfig { channels, sample_rate: rate, buffer_size };
        let (s, c) = (stats.clone(), click.clone());
        let mut phase = 0f32;
        let mut click_left = 0usize;
        let click_len = (rate as f32 * 0.003) as usize;
        let mut last: Option<Instant> = None;
        let built = dev.build_output_stream::<f32, _, _>(
            config,
            move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
                let t0 = Instant::now();
                let frames = out.len() / channels as usize;
                let period = Duration::from_secs_f64(frames as f64 / rate as f64);
                if let Some(prev) = last {
                    if t0.duration_since(prev) > period.mul_f32(1.5) {
                        s.late.fetch_add(1, Relaxed);
                    }
                }
                last = Some(t0);
                if c.swap(false, Relaxed) {
                    click_left = click_len;
                }
                for frame in out.chunks_mut(channels as usize) {
                    let mut x = if silent { 0.0 } else { 0.1 * (phase * std::f32::consts::TAU).sin() };
                    phase = (phase + 440.0 / rate as f32).fract();
                    if click_left > 0 {
                        let i = (click_len - click_left) as f32;
                        x += 0.25 * (i / rate as f32 * 2500.0 * std::f32::consts::TAU).sin() * (-i / (click_len as f32 / 4.0)).exp();
                        click_left -= 1;
                    }
                    frame.fill(x);
                }
                let ts = info.timestamp();
                let lat = ts.playback.duration_since(ts.callback).as_micros() as u32;
                s.latency_us.store(lat, Relaxed);
                s.worst_latency_us.fetch_max(lat, Relaxed);
                s.frames.store(frames as u32, Relaxed);
                s.callbacks.fetch_add(1, Relaxed);
                s.worst_us.fetch_max(t0.elapsed().as_micros() as u32, Relaxed);
            },
            |e| eprintln!("stream error: {e}"),
            None,
        );
        match built {
            Ok(st) => {
                println!("buffer request {buffer_size:?}: ok");
                stream = Some(st);
                break;
            }
            Err(e) => println!("buffer request {buffer_size:?}: {e}"),
        }
    }
    let stream = stream.expect("could not open an output stream");
    stream.play().expect("play failed");

    let quit = Arc::new(AtomicBool::new(false));
    {
        let (click, quit) = (click.clone(), quit.clone());
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                match line.as_deref() {
                    Ok("q") | Err(_) => break,
                    _ => click.store(true, Relaxed),
                }
            }
            quit.store(true, Relaxed);
        });
    }
    let start = Instant::now();
    while !quit.load(Relaxed) && (secs == 0 || start.elapsed().as_secs() < secs) {
        std::thread::sleep(Duration::from_secs(1));
        let frames = stats.frames.load(Relaxed);
        let period_ms = frames as f64 / rate as f64 * 1000.0;
        let worst_ms = stats.worst_us.load(Relaxed) as f64 / 1000.0;
        println!(
            "frames/callback {frames} (period {period_ms:.1} ms) · output latency {:.1} ms (worst {:.1}) · worst callback {worst_ms:.3} ms ({:.1} % of period) · late {} · callbacks {}",
            stats.latency_us.load(Relaxed) as f64 / 1000.0,
            stats.worst_latency_us.load(Relaxed) as f64 / 1000.0,
            worst_ms / period_ms * 100.0,
            stats.late.load(Relaxed),
            stats.callbacks.load(Relaxed),
        );
    }
}
