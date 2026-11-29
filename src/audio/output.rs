//! The sound card: a cpal stream (native PipeWire first) that runs the mixer in its callback.
use super::engine::Lost;
use super::mixer::Mixer;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

/// The mixer's rate; PipeWire converts to the device's.
pub const RATE: u32 = 44_100;
/// Frames per callback: about 16 ms from hand to sound on PipeWire (measured in the Task 1 spike).
pub const FRAMES: u32 = 256;

/// Puts the calling thread (the callback's) on real-time scheduling, once, so decoding and the rest of the desktop
/// can't delay it. Without the right (`ulimit -r` is 0 and no rtkit grant) it stays as it was.
fn make_realtime() {
    let param = libc::sched_param { sched_priority: 40 };
    // SAFETY: plain syscall on the current thread with a valid parameter struct.
    unsafe { libc::pthread_setschedparam(libc::pthread_self(), libc::SCHED_FIFO, &param) };
}

/// A sound card the engine can stop while the record is still, so the process and the device can sleep.
pub trait Output {
    fn set_running(&self, on: bool);
}

impl Output for cpal::Stream {
    fn set_running(&self, on: bool) {
        // a failure here reaches the error callback as a lost output, which rebuilds the stream
        let _ = if on { self.play() } else { self.pause() };
    }
}

/// Whether an error from the stream means it is gone and must be rebuilt.
fn ends_the_stream(kind: cpal::ErrorKind) -> bool {
    use cpal::ErrorKind::*;
    // cpal: an xrun is one late cycle, and DeviceChanged means the stream already follows the new default device
    !matches!(kind, Xrun | DeviceChanged | RealtimeDenied)
}

pub fn open(mixer: Mixer, lost: Lost) -> anyhow::Result<cpal::Stream> {
    let shared = mixer.shared();
    let mut mixer = Some(mixer);
    let pipewire = cpal::available_hosts().into_iter().find(|h| format!("{h:?}").to_lowercase().contains("pipewire"));
    let hosts = pipewire.and_then(|id| cpal::host_from_id(id).ok()).into_iter().chain([cpal::default_host()]);
    let mut last_err = anyhow::anyhow!("no audio output device");
    for host in hosts {
        let Some(device) = host.default_output_device() else { continue };
        for buffer_size in [cpal::BufferSize::Fixed(FRAMES), cpal::BufferSize::Default] {
            // The mixer reaches the callback through a one-slot ring once the stream exists, so a configuration that
            // fails to build doesn't take the mixer down with it, and the callback never locks.
            let (mut hand, mut take) = rtrb::RingBuffer::<Mixer>::new(1);
            let (shared, lost) = (shared.clone(), lost.clone());
            let (mut held, mut last): (Option<Mixer>, Option<Instant>) = (None, None);
            let config = cpal::StreamConfig { channels: 2, sample_rate: RATE, buffer_size };
            let built = device.build_output_stream::<f32, _, _>(
                config,
                move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                    let start = Instant::now();
                    if held.is_none() {
                        held = take.pop().ok();
                        if held.is_some() {
                            make_realtime();
                        }
                    }
                    let Some(m) = held.as_mut() else { return out.fill(0.0) };
                    let period = out.len() as f64 / 2.0 / RATE as f64;
                    if shared.resumed.swap(false, Relaxed) {
                        last = None;
                    }
                    if last.is_some_and(|l| start.duration_since(l).as_secs_f64() > 1.5 * period) {
                        shared.late_callbacks.fetch_add(1, Relaxed);
                    }
                    last = Some(start);
                    m.render(out);
                    shared.worst_callback_us.fetch_max(start.elapsed().as_micros() as u32, Relaxed);
                },
                move |e: cpal::Error| {
                    if ends_the_stream(e.kind()) {
                        lost()
                    }
                },
                None,
            );
            match built {
                Ok(stream) => {
                    let _ = hand.push(mixer.take().expect("handed over once"));
                    stream.play()?;
                    return Ok(stream);
                }
                Err(e) => last_err = e.into(),
            }
        }
    }
    Err(last_err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpal::ErrorKind;

    #[test]
    fn xruns_and_route_changes_keep_the_stream() {
        // PipeWire reports these on a stream that keeps playing; rebuilding it would cut the sound and spin the record up again
        for kind in [ErrorKind::Xrun, ErrorKind::DeviceChanged, ErrorKind::RealtimeDenied] {
            assert!(!ends_the_stream(kind), "{kind:?}");
        }
        for kind in [ErrorKind::DeviceNotAvailable, ErrorKind::StreamInvalidated, ErrorKind::HostUnavailable, ErrorKind::BackendError] {
            assert!(ends_the_stream(kind), "{kind:?}");
        }
    }
}
