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

## Measured budgets (Task 25)

Measured 2026-11-29 with `spindle --perf <secs>`, a release build, in a nested Hyprland 0.57 on the same machine (i3-12100F, PipeWire 1.6, native PipeWire output at 256 frames). The volume was 0 so nothing was audible; the audio path runs the same either way.

| Budget | Result | Measured |
|---|---|---|
| Launch < 300 ms (to the first frame, library cache present) | **Pass warm, fail cold** | 236, 273, 282 ms warm. 1985 ms on the first run after a rebuild, and 318 ms on the run after that (the GPU driver building its shader cache). |
| Search < 2 ms (142 songs) | **Pass** | 12.5 µs, the worst of 20 (`cargo test --release --lib search -- --ignored --nocapture`). |
| Search < 16 ms (50k songs) | **Pass** | 1.54 ms, the worst of 20. |
| 0 underruns | **Pass** | `starved 0` in every run, including scrubbing, seeking, expanding and scrolling. |
| Hand-to-sound < 30 ms | **Pass awake, miss after 30 s still** | ≈ 16 ms while the sound card is running (one 5.3 ms period + 10.7 ms output latency; see Audio above). After 30 s with the record still, Spindle stops the sound card to save power, and the first sound after that comes ~21–26 ms later while the device wakes: ≈ 37–42 ms for that first click, scrub or play. `SLEEP_AFTER` in `src/audio/engine.rs` sets the 30 s; a longer wait makes this rarer but costs ~190 wakeups/s of idle CPU while it runs. |
| Callback worst case < 25 % of the period | **Pass** | 37–132 µs, 0.6–2.3 % of the 5.8 ms period. 0–1 late callbacks per run. |
| Spindle's own memory (RssAnon) < 150 MB, 40-min mix | **Pass** | 41.8 MB while playing the 52:44 mix "NST - 20k Nhạc Lộn Xộn Vol.12" for 60 s, flat (+8 kB per 10 s). Total RSS 214–230 MB, of which ~143 MB is the GPU driver's mapped libraries and ~30 MB shared memory (the budget was changed to RssAnon by the user on 2026-11-29). |
| Tags scan < 1 s | **Pass** | 34–44 ms warm for 144 songs (Task 5); first scan with covers 196 ms (Task 6). |
| Loudness analysis < 30 s, background | **Pass** | 24.3 s for the whole library, once, cached (see Loudness above). |

Not budgeted, recorded for reference:

- Frames: 60 fps while anything moves. The worst frame in each run was 43–57 ms, once: the first expand (the library's rows are laid out the first time) or an isolated stall while nothing changed (the nested compositor). One run reached 123 ms, also on the first expand.
- CPU while playing with the record turning and the visualizer on: 7.1–7.3 % of one core (the UI at 60 fps; the engine and output threads are under 1 % each, see the post-phase-2 checks in the ledger).

30 s run while playing "Chim Và Dế" (China), scrubbing the record, seeking with →, expanding, scrolling the library with the wheel and collapsing:

    launch 273 ms · fps 60 · frame worst 123.3 ms · callback worst 132 µs (2.3 % of period) · late 0 · starved 0 · rss 230 MB (own 45 MB)

60 s run on the 52-minute Nhạc của Ron mix:

    launch 236 ms · fps 60 · frame worst 47.0 ms · callback worst 48 µs (0.8 % of period) · late 0 · starved 0 · rss 214 MB (own 41 MB)
