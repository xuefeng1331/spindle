# Risk spike results (Task 1)

Measured 2026-11-29 on the user's machine: CachyOS, Hyprland 0.57.2, PipeWire 1.6.12 (graph at 48 kHz, quantum 1024), Rust 1.100, iced 0.14.0, cpal 0.18.2.

| # | Risk | Result | Numbers |
|---|---|---|---|
| 1 | Chinese/Korean typing via fcitx5 in iced `text_input` | **Pending user check** | iced 0.14's `text_input` has input-method support in its source. Needs a human with fcitx5: `cargo run --release --example spike_window`. |
| 2 | Transparent rounded window, drag to move, grow with the pocket part in place | **Pass** (real session confirmed) | Transparent outside the body: yes. Expand: x 89 → −367, size 272×454 → 728×454, so the right edge stays at 361; collapse returns exactly. Real session: drag works, and expand/collapse held the right edge at both positions it was tried in (see Window). |
| 3 | Hand-to-sound < 30 ms, worst callback < 25 % of the period | **Pass with native PipeWire** | See below. The default ALSA path fails. |
| 4 | Launch < 300 ms | **Pass warm, fail cold** | wgpu: 215, 221, 235, 273 ms warm; 508 ms right after a rebuild; 1937 ms on the very first run (nothing cached yet). Software renderer (`ICED_BACKEND=tiny-skia`): 17–20 ms. |

## Audio (risk 3)

`examples/spike_audio.rs --silent`, 4–8 s per run:

| Backend | Rate | Buffer | Period | Output latency | Worst callback | Late callbacks |
|---|---|---|---|---|---|---|
| ALSA (default host) | 44.1 kHz | 512 | 11.6 ms | 24–34 ms | 0.06 ms | ~8/s (bursty) |
| ALSA | 48 kHz | 512 | 10.7 ms | 32 ms | 0.02 ms | 0 |
| ALSA + `PIPEWIRE_LATENCY=256/48000` | 48 kHz | 512 | 10.7 ms | 21.3 ms | 0.04 ms | ~0 |
| ALSA + `PIPEWIRE_LATENCY=256/48000` | 48 kHz | 256 | 5.3 ms | 10.7 ms | 0.03 ms | 0 |
| **PipeWire (cpal `pipewire` feature)** | **44.1 kHz** | **256** | **5.3 ms** (235–236 frames per callback) | **10.7 ms** | **0.06 ms** | ~0 |
| PipeWire | 48 kHz | 256 | 5.3 ms | 10.7 ms | 0.18 ms (3.4 %) | ~1/s |

Hand-to-sound ≈ one period + output latency ≈ **16 ms** on native PipeWire at 256 frames.

The default ALSA path at 512 frames runs inside PipeWire's 1024-frame cycle. Callbacks arrive in pairs, so it can reach 45+ ms.

## Window (risk 2)

These were run in a nested Hyprland (`SPIKE_AUTO=1` expands and collapses on its own and prints the geometry Hyprland reports).

- `window::resize` from iced and an IPC resize both do nothing while the window is **not resizable**: winit then sets min size = max size, and Hyprland respects that. With `resizable: true`, an IPC `hl.dsp.window.resize({ x = 728, y = 454, "exact", window = … })` works.
- Hyprland reads `hl.dsp.window.move({ x = -456, y = 0, window = … })` as **absolute** (the window went to x = −456), the same way the user's dock uses it. Moving by an amount means reading `at` from `j/clients` and sending an `"exact"` move to `at.x + dx`.
- A window rule with `size = "272 454"` (tested together with `resizable: false`) kept the window at that size, so the rule shouldn't pin the size. The app can set its own size over IPC when it first appears. The user's `float-new-windows` rule (900×560 for every class) still needs checking in the real session.
- Hyprland draws its border around the transparent window, so Spindle's rule must turn off border, shadow and rounding.
- **Real session (user run):**
  - first frame 273 ms;
  - the window opened centred at (510, 274) on the 1920×1080 monitor (28 px reserved at the top), which is exactly where the `float-new-windows` rule puts a 900×560 window, so the rule forces that size and Spindle must resize itself over IPC when it first appears;
  - expand and collapse kept the right edge in place every time (510 ↔ 54);
  - after dragging the window to 979, expand and collapse still matched (979 ↔ 523), so dragging works.

## What this changes in the plan

Recorded as rulings in the plan's ledger:

- Task 13: use cpal's native PipeWire host (`features = ["pipewire"]`), `BufferSize::Fixed(256)`, and request 44.1 kHz so PipeWire's resampler handles the device rate and our unity path stays exact. Fall back to the ALSA host with `PIPEWIRE_LATENCY=256/48000`. Callbacks can deliver a varying number of frames.
- Task 15: `resizable: true`.
- Task 20: moves are exact (read `at`, send `"exact"`); resizes go through IPC too.
- Task 25: the README window rule floats the window and turns off border, shadow and rounding, without a size.
- Launch: wgpu meets the budget when warm. The cold first run (1.9 s) and the software renderer option (about 20 ms) are for the user to weigh.

## Loudness analysis (Task 7)

`analyse_missing` over the real library, release build, i3-12100F (4 cores, 8 threads): 144 songs, 18.5 h of audio (seven 43–99 minute nonstop mixes).

| Version | Time |
|---|---|
| rayon's default split | 42.0 s (a long mix could start last) |
| longest first, idle threads take the next file | **35.1–35.3 s** |

Over the 30 s budget, accepted (see ledger): it runs once in the background and is cached, so a rescan only measures new or changed songs. The 89-minute mix alone, single-threaded: decode 4.5 s, loudness filter +3.3 s, true peak +6.0 s. True peak is the largest part, but it is what keeps the boost under −1 dBTP.

Found on the way: four of the mixes have an MP3 header saying 0 frames (the encoder never filled it in). Symphonia trimmed every packet to that count and decoded them as silence, which measured −70 LUFS and earned a +52 dB boost. `audio::decoder()` now turns gapless trimming off for those files. The player (Task 8) must open files through it.

Library range: −16.4 to −5.0 LUFS; gains −1.6 to −13.0 dB. Most songs are much louder than −18 LUFS, so leveling mostly turns things down.

Update (after Phase 2): the true peak is now measured only where it can lower the gain (sample peak more than
11.5 dB above the integrated loudness; ebur128's 4x interpolator lifts a peak at most 5.41 dB). The library's 18.5 h
now takes 24.3 s (was 33.9 s; CPU 145 s, was 203 s), within the 30 s budget. Gains are identical on all 144 songs;
77 skipped the oversampled pass, where the true peak was at most 0.90 dB above the sample peak.
