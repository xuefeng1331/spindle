# Spindle: design

Status: approved by the user, 2026-11-28.

## Intent

A local music player for the user's Hyprland desktop (CachyOS, PipeWire) that they will use **every day**. It looks and feels like a physical object: an anodized aluminium pocket player with a click wheel, whose now-playing screen is a spinning record you can grab. It expands into a library view by growing a second screen beside the player.

Why: the user wants to build a Linux app that is very fast and is not AI slop. "Not slop" here means one object done very well, with a clear identity, and speed claims that are measured.

The library today is `~/Music/Nhạc YvY`: 142 MP3s in five folders (`china` 26, `kpop` 11, `muzik` 77, `Soundcloud` 21, `Nhạc của Ron` 7). The tags are sparse: 82 files have an artist tag, 42 an album tag and 37 a cover. Filenames are messy: YouTube IDs (`M⧸V-2ips2mM7Zqw`), "OFFICIAL MUSIC VIDEO", `｜` and emoji. Titles mix Vietnamese, Chinese (simplified and traditional), Korean and English. `Nhạc của Ron` holds 40+ minute nonstop mixes.

## Goals

- Daily driver for the local library: reliable and quick to find a song. (Changed 2026-11-29: it no longer remembers where you were; each launch starts with nothing loaded and the library closed, keeping only volume, repeat and shuffle.)
- Tactile:
  - grab the record to scrub;
  - the click wheel, driven by mouse wheel, touchpad or circular drag;
  - click sounds;
  - every action also on the keyboard.
- Vinyl audio: the pitch follows the record when you scrub, pause (spin-down) or play (spin-up). Optional light crackle.
- Gapless playback and loudness leveling.
- Time-synced lyrics.
- A visualizer.
- Shows up in YukiShell's bar and lock screen through MPRIS. Media keys already go through `playerctl` (`hypr/scripts/shell.lua`), so MPRIS covers them.
- Library: folders, playlists, and search that ignores accents and case.

## Non-goals (v1)

- Streaming services, network shares, the ESP32 player link.
- Tag editing, and browsing by Artist or Album.
- Opus (symphonia has no pure-Rust decoder). It can come later through libopus.
- Equalizer, crossfade, scrobbling.
- Other operating systems. X11 may work through winit but isn't tested.
- Watching the music folders live. The library rescans at start and has a manual Rescan.

## Anti-goals (a failure even if it works)

- Looks like a stock toolkit app, or like a copy of Apple's iPod. No Apple names or marks. The identity comes from the strobe-dot wheel and the record.
- Any audible glitch in normal playback, or stutter while scrolling, scrubbing or animating.
- Any wait the user can feel: on start, while searching, or when switching songs.
- Writing anything into a music folder. Files there are read only, ever.
- Feature creep beyond this document.

## Speed budgets (measured, not claimed)

A `--perf` flag prints them, like the ESP32 player's `PERF`.

| What | Target |
|---|---|
| Launch to first frame with library shown (library cache present) | < 300 ms |
| Search update per keystroke, 142 songs / 50k synthetic songs | < 2 ms / < 16 ms |
| Audio underruns during any UI activity | 0 |
| Hand-to-sound latency when grabbing the record or clicking the wheel | < 30 ms |
| Audio callback worst-case time | < 25 % of the buffer period |
| Spindle's own memory (RssAnon) while playing a 40-min mix | < 150 MB |
| First full scan of 142 songs: tags and durations / loudness analysis | < 1 s / background, < 30 s |

Memory is counted as Spindle's own (anonymous) memory, not total RSS (user decision, 2026-11-29): on the GPU renderer, total RSS is ~190–220 MB, mostly the NVIDIA driver's shared libraries and buffers (RssFile ~143 MB, RssShmem ~30 MB), while Spindle's own is ~43 MB. The software renderer would use 43 MB total but ~58 % of a core while the record spins, so the GPU renderer stays.

The builder measures these on the user's machine in the first milestone. If one is unrealistic, the builder reports it instead of quietly relaxing it.

## Approaches considered

**Audio engine** (decided by the user: own Rust engine)

1. **Own engine in Rust (chosen).** symphonia decodes, our own variable-speed resampler plays the music, ebur128 handles leveling, an FFT feeds the visualizer, and cpal outputs to PipeWire. It is the only option that can follow a dragging hand sample by sample, play backwards, and bend the pitch on spin-down. The cost is that the audio core is roughly a third of the app, and its bugs are ours.
2. libmpv. Robust and quick to build, but it can't scrub backwards or follow a hand. Speed changes arrive as steps, and there is no clean feed for the visualizer. Rejected.
3. GStreamer. Same limits as mpv, plus it's heavier and harder to debug. Rejected.

**UI toolkit** (decided by the user: Rust + iced)

1. **iced (chosen).** A Rust GUI on wgpu, the same GPU stack as the user's grapher. It provides lists, a text box and CJK text through cosmic-text. The body, record and wheel are custom-drawn widgets.
2. Raw wgpu. Smallest and fully under our control, but every list, text box and scroll would be ours to write.
3. Qt/QML. The user's YukiShell skills and the best IME support, but heavier on memory and startup, with a C++ backend.

**Expanded library layout** (decided by the user: A)

- **A (chosen):** the body widens and a library screen appears beside the unchanged pocket player.
- B: one big screen over the wheel, with folders as tabs.

## Look (decided with mockups)

Mockups: `docs/mockups/`. These are the final screens from the brainstorm. Cover art isn't copied, so those images are blank.

**Body.** Brushed anodized aluminium: a fine vertical brush texture over a 160° three-stop gradient, with an inner top highlight. Rounded corners, radius 30. The window is exactly the body, so the compositor snaps its real edges and gives it the desktop's shadow, rounded like the body. (Changed 2026-11-29: the app drew its own shadow in a transparent margin, which Hyprland counted as window, leaving a 36 px gap wherever it snapped. Telling the compositor the visible part with xdg window geometry didn't help: Hyprland 0.57 still draws and snaps the whole surface.)

**Colourways.** Eight, chosen in Settings. **Quartz White is the default.**

| Name | Body (3 stops) | Wheel (2) | Centre button (2) | Wheel ink | Accent |
|---|---|---|---|---|---|
| Quartz White | #F8F8F5 #ECECE8 #DCDCD7 | #E6E6E2 #D2D2CD | #FBFBF9 #E4E4E0 | #3A3D44 | #2C2F35 |
| Steel Blue | #A3AEBC #8592A3 #727F90 | #7C899A #66727F | #AEB8C5 #8C98A8 | #EEF2F6 | #2E5B88 |
| Titanium Black | #4C4E53 #36383C #27282B | #25262A #1A1B1E | #5A5C61 #3D3F43 | #C9CCD1 | #3A3D44 |
| Crimson Red | #BD3443 #9C1F2F #7C1523 | #86202D #691621 | #C84958 #992431 | #FCE4E7 | #A01E2F |
| Jade Green | #56A28D #358270 #256655 | #2D7060 #205545 | #62AD98 #3A8572 | #E2F4EE | #2A7462 |
| Champagne Gold | #DDCAA6 #C7AF87 #B0966E | #B49B74 #98805C | #E6D5B6 #C4AC85 | #FFF8EA | #8A6C3E |
| Lotus Pink | #EFB8C6 #DC97AB #C77C93 | #CA869B #B26B81 | #F4C8D3 #DA9CAF | #FFF2F6 | #B0526E |
| Saffron Orange | #F19A4F #DE7731 #C35E22 | #CB692B #AA5320 | #F6A866 #DB7A38 | #FFF1E3 | #B5521A |

The accent colours the progress bar, the selection bar in lists and the printed record label. Wheel ink colours the wheel symbols and the strobe dots (at 45–55 % opacity).

**Screen.** It is the same on every colourway and always light, like an LCD:
- bezel #181B20, radius 10, padding 8;
- panel gradient #E8ECEF → #D6DCE1, text #18202C.

There is no separate dark mode. The body colour is the theme.

**Type.** Barlow Semi Condensed (OFL, bundled) for all UI text. Chinese, Korean and emoji fall back to system fonts through fontconfig: Noto Sans CJK and Noto Color Emoji are installed. Times use tabular figures.

**Pocket player geometry** (logical px; the window is the body):
- body 224 × 406, padding 16, 22 px gap between screen and wheel;
- screen 192 × 200;
- record 104 px;
- wheel 152 px with a 56 px centre button.

**Click wheel (the signature detail).**
- A ring of **60 strobe dots** (one per 6°) sits near the rim, at radius about 67.5–71 px.
- One wheel "notch" equals one dot. The dots turn with every notch, so the wheel visibly moves.
- Symbols: ≡ at the top (menu/back), ⏮ on the left, ⏭ on the right, ⏯ at the bottom, plus the centre button.

**Now-playing screen.**
- The spinning record at 33⅓ rpm (1.8 s per turn), with its title, artist and progress bar below, and elapsed and remaining time.
- A fixed light sheen sits over the record. It doesn't rotate, so the record reads as spinning under a light.

**Record labels.**
- Song with a cover: the cover, cropped round, is the label (44 % of the record's diameter). Sources: embedded art, then `cover.jpg`, `folder.jpg` or `front.jpg` in the folder.
- Song without a cover: a **printed label**. The title runs in uppercase around the rim, with a thin inner ring, the artist in the middle and a spindle hole.
  - Label colour = the colourway's accent, with white type.
  - **On Quartz White: label #F4F3EF with black type (#1A1C20).**

**Expanded (library) view.**
- The body widens to the right and a library screen (440 × 374) slides out beside the unchanged pocket player. (Changed 2026-11-29 from "to the left": growing left meant moving the window, and Hyprland shows the old picture in the new place for a frame or two before the app's new one arrives.)
- The library screen holds:
  - a search field ("Search 142 songs");
  - a sidebar with **Folders** (name and count) and **Playlists** (+ New playlist);
  - the song list: cleaned title on top, artist below, duration on the right.
- The song that is playing has a tiny spinning record by its name. The wheel's cursor is the accent-coloured full-width selection bar.
- Collapsing returns to the pocket player.

## Behaviour

**Wheel and buttons.**
- Mouse wheel, touchpad scroll and a circular pointer drag on the drawn wheel all produce notches. A touchpad accumulates smoothly; fast spins accelerate.
- In lists, notches move the selection. On the now-playing screen, notches change the volume.
- Centre button: open or play; held on the now-playing screen, it cycles repeat (once per hold). ≡: back. ⏮ / ⏭: previous / next on press, and seek with acceleration while held.

**Pocket menu.**
- ≡ on the now-playing screen opens a short list on the pocket screen, browsed with the wheel: Library (expands), Folders, Playlists, Shuffle all, Settings.
- Folders and Playlists can be browsed right there without expanding.
- With a mouse, a small grip on the body's right edge also expands or collapses the library.

**Grabbing the record.**
- Pointer down on the record grabs it. Its angle maps to the play position: one turn = 1.8 s of audio. Moving it as fast as it spins plays at normal speed, and backwards plays in reverse.
- Releasing with a flick keeps momentum and eases back to normal speed. Releasing without one eases back from wherever it was.
- With vinyl audio off, grabbing is silent and simply seeks.
- Long jumps (40-min mixes) go through the progress bar, which you can click or drag, or by holding ⏮ / ⏭.

**Vinyl audio.**
- On by default.
- Pause ramps the speed from 1 to 0 over about 0.6 s, so the pitch falls. Play ramps from 0 to 1 over about 0.4 s.
- Crackle is a quiet procedural layer of sparse pops and low hiss. Off by default.

**Click sounds.** A short tick per notch and a soft clack per button, mixed into the audio output. On by default, with a switch in Settings.

**Keyboard.**
- ↑/↓ or j/k: move.
- Enter: play.
- Space: play/pause.
- ←/→: ±5 s.
- Esc or Backspace: back.
- /: search.
- Tab: expand or collapse.
- +/−: volume.
- m: mute.
- r: repeat, Off → All → One (added 2026-11-29, with the ↻ icon in the now-playing screen's top-right corner, which does the same on a click and shows the mode: faint when off, the accent when on, a 1 inside for One; the mode shows in place of the title for a moment, as the volume does).
- l: lyrics.

Every action works without a mouse.

**Playback.**
- Playing a song queues its folder or playlist, in order.
- Repeat (off / all / one) and Shuffle.
- On restart it restores the song, position, volume, colourway and expanded state.
- A file that fails to open is skipped and shown as unplayable.

**Library.**
- The music folders start as `~/Music`. Settings › Music folders lists them with their song counts; "+ Add folder" opens the desktop's folder chooser, "+ Type a path" takes a typed one, and selecting a folder opens a card over the list asking "Remove" or "Keep" (Keep highlighted first; the wheel, ↑/↓/←/→ and Enter, or a click answer it; ≡, Esc or a click beside the card keeps it; its files stay). Every folder that directly contains audio, from all of them, is listed flat in one list by its own name, as in the mockup; two of the same name each add their parent's: "kpop · Downloads". A song under two music folders shows once. (Changed 2026-11-29: there was one music root.)
- Formats: everything symphonia decodes (MP3, FLAC, OGG Vorbis, M4A AAC/ALAC, WAV).
- Index cache at `~/.cache/spindle/library.json`, keyed by path, mtime and size. It is shown immediately at start, then refreshed in the background.

**Title cleanup.**
- Display only; files are never renamed.
- Prefer tags when a title tag exists. Otherwise clean the filename:
  - drop a trailing YouTube ID (`-` + 11 characters from `[A-Za-z0-9_-]`);
  - drop `M⧸V`, "Official MV/Music Video/Audio/lyrics video" and similar tails;
  - normalise `｜` and repeated spaces.
- Then split "A - B" into title and artist, using the artist tag when it matches one side.
- The builder runs the rules over the real 142 filenames and shows the user the before/after list once.

**Search.**
- Searches title, artist and folder.
- Ignores case and Vietnamese diacritics (including đ → d), so "khong dang" finds "Không đáng".
- Han and Hangul match as substrings.
- Results update on every keystroke.

**Playlists.**
- `.m3u8` files in `~/.local/share/spindle/playlists/`.
- Create, rename and delete playlists; add the selected song (key `a`, or right-click → Add to playlist); reorder; remove.

**Lyrics.**
- Sources, in order:
  1. an `.lrc` file with the same name next to the song;
  2. the cache `~/.cache/spindle/lyrics/`;
  3. LRCLIB (`lrclib.net/api/get` with title, artist and duration), fetched once in the background and cached. "Not found" is also cached.
- Online lookup can be turned off in Settings. When it's on, the song's title, artist and duration go to lrclib.net.
- Display: the current line under the artist in the pocket view; the full scrolling lyrics in the library screen with `l`.

**Visualizer.** A thin ring of spectrum bars around the record on the now-playing screen. On by default, with a switch.

**Leveling.**
- EBU R128 integrated loudness per track, analysed in the background and cached.
- Gain toward −18 LUFS, capped so the true peak stays under −1 dBTP.
- On by default.

**Gapless.** symphonia's gapless mode trims encoder delay and padding. The next track is opened and decoded before the current one ends.

**Settings** (reached with ≡ from the pocket view): colourway, picture, music folders, vinyl audio, crackle, click sounds, leveling, visualizer, online lyrics, Rescan.

**Picture** (added 2026-11-29). A picture of the user's on the pocket's face in place of the aluminium, like a decal: the screen's bezel, the wheel, the edge light and shade and the library's grip stay on top, and the wheel, accent and the frame around the library keep the colourway. The picture always covers the face: 100% zoom is the smallest scale that covers it at the current tilt, and Left–right and Up–down choose which part shows within the room that leaves (0% one end, 100% the other). Settings › Picture: Choose a picture (the desktop's file chooser), Type a path, Zoom (100–400%, 2% a step), Tilt (−180° to 180°, 1° a step), Left–right and Up–down (0–100%, 1% a step), Remove picture. Selecting a knob gives it the wheel and the arrow keys until Enter, the centre button, ≡ or Esc lets go; each turn is saved. The picture is read in the background, turned as its camera recorded, and kept at most 1600 px on its long side. Liquid glass was considered and dropped.

## Structure

Single binary, one crate with modules:

| Module | Thread | Job |
|---|---|---|
| `audio::output` | cpal callback (real-time) | Pulls from the player. No allocation, locks or I/O. Mixes music, ticks and crackle, then applies volume and gain. Pushes a mono tap to an SPSC ring for the visualizer. |
| `audio::player` | inside the callback | Variable-rate playhead over decoded blocks, with interpolation. Rate comes from the UI, smoothed per block. At rate 1 with matching sample rates, samples pass straight through. |
| `audio::decode` | decode thread | Decodes blocks around the playhead in the direction of travel, into a block cache (enough for at least ±10 s around a grab). Pre-opens the next track for gapless playback. |
| `library` | scan pool (rayon) | Walks the root, reads tags, durations and covers (lofty), analyses loudness (ebur128), downsizes covers to 256 px and caches them. |
| `mpris` | async (zbus, `mpris-server`) | Player and metadata, including a `file://` art URL to the cached cover, plus position and controls. |
| `lyrics` | worker thread | `.lrc` parsing, cache, LRCLIB fetch. |
| `ui` | main (iced) | Body, record, wheel and library widgets; animation; input; settings. |
| `config` | any | `~/.config/spindle/config.toml` (settings) and `~/.local/state/spindle/state.toml` (volume, repeat, shuffle). |

UI → engine: commands on a channel (Play, Pause, Resume, Seek, SetRate, Volume, Next, Prev, Tick, ...). Engine → UI: a state snapshot (position, rate, track, levels) the UI reads each frame. The UI animates only while something moves; a playing record counts as moving.

**Hyprland window.**
- Set an app id so the user can add `windowrule = float` for it; ship the rule in the README.
- No title bar. Dragging the body moves the window (`xdg_toplevel.move`).
- When expanding, the window grows to the right with its top-left corner held (on Hyprland through the IPC socket, whose resize otherwise keeps the centre). Near the monitor's right edge it first moves left just far enough for the library to fit, and moves back when the library closes. (Changed 2026-11-29: the window is resized on every frame of the 240 ms slide, so it is always the body and keeps its shadow. While it slides the body is painted past its edge, so a frame where the compositor stretches an older, narrower picture shows only more aluminium, and closing never shrinks the window past the picture already drawn. Before, the window grew first and the body slid inside it with the shadow hidden, which flickered.)

## Testing

- **Unit tests:**
  - title cleanup, as a snapshot over the user's real filenames;
  - accent folding;
  - LRC parsing;
  - playhead math (rate 1 passes through unchanged, rate −1 reverses, a ramp produces no discontinuity);
  - gapless (a sine wave split across two files rejoins with no gap or click);
  - loudness against reference files.
- **Benchmarks:** search on 50k synthetic entries, audio callback worst case, launch time. `--perf` reports underruns, the worst callback time and frame times.
- **Visual:** screenshots in the nested-Hyprland test sandbox, compared with the mockups.
- **Integration:** `playerctl -p spindle metadata` shows the song, and YukiShell's bar and lock screen show it and control it.

## Decided by the user

- Linux desktop app.
- Mini player plus full library.
- Pocket player with a vinyl now-playing screen.
- Used every day as the main player.
- All four tactile interactions.
- Rust + iced.
- Folders + playlists.
- Synced lyrics, vinyl audio, gapless + leveling, visualizer.
- Own Rust audio engine.
- Anodized aluminium look, with Quartz White as the default and seven more colourways.
- Printed labels for songs without a cover, black type on Quartz White.
- Cover as the label for songs with one.
- Expanded view A.

## Calls made in design (not asked; the user can overrule)

- Strobe-dot wheel, ≡ instead of a "MENU" label, 60 notches per turn.
- Colourway names and hex values: Titanium Black, Crimson Red, Jade Green, Champagne Gold, Lotus Pink, Saffron Orange, plus the original Steel Blue.
- The screen is always light; no separate dark mode.
- On the now-playing screen the wheel controls volume.
- Pocket menu (Library, Folders, Playlists, Shuffle all, Settings) and an edge grip to expand.
- Leveling applies only once a track is analysed; the gain never changes in the middle of a song.
- One record turn = 1.8 s of audio; long jumps use the progress bar or holding ⏮ / ⏭.
- Defaults: vinyl audio, click sounds, leveling and visualizer on; crackle off.
- Repeat and Shuffle included. No resume on restart (changed 2026-11-29).
- Music folders (`~/Music` to start), folders listed flat. No live folder watching.
- Playlists as `.m3u8` in the app's data folder, not in `~/Music`.
- Lyrics: local `.lrc` first, then LRCLIB online (can be switched off); cached in `~/.cache`.
- Leveling target −18 LUFS with a −1 dBTP cap.
- Bundled Barlow Semi Condensed; CJK and emoji from system fonts.
- cpal for output (PipeWire through its ALSA/Pulse layer). Switch to native `pipewire-rs` only if latency or underrun budgets fail.
- Keeping the window in place on expand uses Hyprland IPC.

## Left to the builder

Module internals, crate versions, the block size and cache size of the decode cache, the interpolation method (rate-1 playback must stay clean; scrubbing may use cheaper interpolation), the visualizer's band layout, the crackle and tick synthesis, the Settings screen layout within the pocket screen, animation curves (follow the mockups' feel), and the title-cleanup details beyond the rules above.

## Risks to check first (first milestone)

1. **IME in iced.** Typing Chinese or Korean in search through fcitx5. Vietnamese works without an IME thanks to accent folding.
2. **Transparent rounded window, drag to move, and resize on expand** under Hyprland with iced/winit.
3. **cpal latency on PipeWire:** hand-to-sound under 30 ms with no underruns.
4. **Scrubbing backwards** over the block cache without stalls.
5. **Launch under 300 ms** with wgpu initialisation.
