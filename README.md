# Spindle

A local music player for Hyprland that looks and feels like a pocket player: an aluminium body, a click wheel, and a now-playing screen that is a spinning record you can grab to scrub. The pitch follows the record when you scrub, pause or play. It plays gaplessly, levels loudness, shows time-synced lyrics and a visualizer, and shows up in the shell's bar, lock screen and media keys through MPRIS.

## Specs

Measured on Spindle 0.1.1 with a 144-song library, on an Intel i3-12100F (4 cores, 8 threads) under Hyprland 0.57 on CachyOS. Measure your own machine with `spindle --perf 30` (see [Measuring it](#measuring-it)).

### What it needs

- **OS:** Linux, 64-bit (i use arch btw)
- **Desktop:** Wayland, with Hyprland 0.57 or newer for the full window behaviour (rounded body, sliding library, always floating). Other compositors are untested.
- **Sound:** PipeWire, plus the ALSA and libopus libraries
- **Graphics:** a GPU with Vulkan or OpenGL is recommended. Without a GPU it still runs, but your CPU then does the spinning (software drawing with `ICED_BACKEND=tiny-skia`; see the CPU numbers below).
- **Screen space:** 336 × 609 px for the player, 1020 × 609 px with the library open
- **Optional:**
  - a D-Bus session, for your bar, lock screen and media keys
  - xdg-desktop-portal, for the folder and picture choosers (without it you type the path)
  - CJK and emoji fonts, such as Noto, for titles that use them
  - internet, only for online lyrics
- **To build it:** Rust 1.88 or newer, a C compiler, pkg-config, clang (for the PipeWire bindings), and the PipeWire and libopus development files. A rebuild after a change takes about 1 min 40 s.

### What it costs

- **Price:** free, under the MIT License. ₫0, $0, ¥0.
- **Strings attached:** none. No ads, no account, no tracking.
- **Network:** nothing, unless Online lyrics is on. Then [LRCLIB](https://lrclib.net) gets each song's title, artist and length, once per song.

### How much space it takes

- **The app:** 41.8 MB, plus 184 KB of icons and a 4 KB launcher entry. Lighter than most albums in FLAC.
- **Its data:** about 3.7 MB for 144 songs: about 100 KB of cover art per song that has some, about 0.3 KB of library index per song, and a few KB of settings, state and lyrics
- **Building from source:** a 2.4 GB build folder, which you can delete after installing, and 575 packages downloaded into `~/.cargo`

### How much it uses (least → most)

- **CPU, as a share of one core:**
  - paused, nothing moving: 0.6–1.1 % (it only draws while something moves)
  - playing, with the record and visualizer turning: about 5 %
  - playing with the library open: about 5.5 %
  - scrubbing the record: about 6 %
  - without a GPU: 26 % playing, 76 % playing with the library open
  - the first scan of new music: every core for about 24 s per 18.5 hours of audio, once (after that, only new songs)
- **Memory:**
  - 34–51 MB of its own: less than a Chrome tab. That's 34 MB just opened, 43 MB playing with the library open and 51 MB with a picture on its face; its budget is under 150 MB.
  - in total, including about 143 MB of graphics-driver libraries: 207–271 MB
  - in total without a GPU: 37–60 MB
- **Startup:** 236–282 ms. About 2 s the first time after an install or rebuild, while the graphics driver builds its cache.
- **Sound delay:** about 16 ms from your hand to the sound, quicker than a blink. After 30 s still, the sound card sleeps, and the first sound takes 37–42 ms.

## Build and install

```sh
cargo build --release
install -Dm755 target/release/spindle ~/.local/bin/spindle
install -Dm644 assets/spindle.desktop ~/.local/share/applications/spindle.desktop
cp -r assets/icons/hicolor ~/.local/share/icons/
```

What it needs is under [Specs](#what-it-needs).

Spindle then shows in your app launcher, and in your bar or dock, with its icon. If your launcher doesn't look in `~/.local/bin`, put the full path on the entry's `Exec=` line. The icon's source is `assets/icons/hicolor/scalable/apps/spindle.svg`, with a bolder drawing for 16–32 px in `assets/icons/spindle-small.svg`.

## Hyprland

Add this to your window rules (Hyprland 0.57, Lua config). The window is exactly the player's body, so it snaps to screen edges and other windows like any window and gets your usual shadow. It must float and have no border, blur, dimming or open/close animation, and stay fully opaque when unfocused:

```lua
hl.window_rule({
    name  = "spindle",
    match = { class = "^(spindle)$" },
    float = true,
    border_size = 0,
    no_blur = true,
    no_dim = true,
    opacity = "1.0 override 1.0 override",
    no_anim = true,
})
```

Leave the size and rounding out: Spindle sets its own size (336×609, or 1020×609 expanded) once its window appears, rounds the window like its body, resizes it with the body as the library slides (so it keeps its shadow), and opens the library to the right so the pocket part stays where you put it. Without the rule, Spindle sets the same things for its own window over IPC, but you may see Hyprland's border for a moment when it opens.

The window only floats, at its own size. A toggle-floating, fullscreen or maximize bind puts it straight back where it was, its border can't be dragged, and a keyboard resize bind springs back.

## Using it

Grab the record and turn it to scrub. The click wheel scrolls with the mouse wheel, the touchpad or a circular drag on its ring; its four buttons are Menu, previous, next and play/pause, and the centre button opens or plays. The ↻ in the now-playing screen's corner is repeat: click it, press r, or hold the centre button on that screen to go Off → All → One (faint when off, a 1 inside for one song). The ⏻ in the other corner quits Spindle. Right-click a song to add it to a playlist.

| Key | Does |
|---|---|
| Space | Play / pause |
| ← / → | Back / forward 5 s |
| ↑ / ↓ or k / j | Move in lists |
| Enter | Open / play |
| Esc or Backspace | Back |
| Tab | Expand / collapse the library |
| / | Search (ignores accents and case) |
| + / − | Volume |
| m | Mute |
| r | Repeat: off → all → one |
| l | Lyrics |
| a | Add the song to a playlist |
| Shift+↑ / Shift+↓ | Move a playlist's song up / down |
| Delete | Remove the song from the playlist |
| Shift+Delete | Delete the playlist (a card asks Delete or Keep, by wheel, keys or mouse) |
| F2 | Rename the playlist |

Settings (on the pocket menu): colourway, picture (a picture of yours on the pocket's face instead of the aluminium: choose it or type its path, then select Zoom, Tilt, Left–right or Up–down and turn the wheel or press the arrow keys; Enter, ≡ or Esc lets go), music folders (add with the folder chooser or a typed path; select one to remove it: a card asks Remove or Keep, by wheel, keys or mouse), repeat, shuffle, vinyl audio, crackle, click sounds, loudness leveling, visualizer, online lyrics, and rescan the library.

## Where the files live

| What | Where |
|---|---|
| Settings | `~/.config/spindle/config.toml` |
| Volume, repeat and shuffle (each launch starts with nothing loaded and the library closed) | `~/.local/state/spindle/state.toml` |
| Library, covers, lyrics | `~/.cache/spindle/` (`library.json`, `covers/`, `lyrics/`); safe to delete |
| Playlists | `~/.local/share/spindle/playlists/*.m3u8` |

Spindle never writes inside your music folders. A settings or state file it can't read is moved aside as `*.bad` and replaced with defaults.

## Lyrics and privacy

Lyrics come from a `.lrc` file next to the song first, then from [LRCLIB](https://lrclib.net). For an online lookup Spindle sends only the song's title, artist and duration, once per song; the answer, including "not found", is cached. Turn **Online lyrics** off in Settings and nothing leaves your machine.

## Measuring it

`spindle --perf 30` runs the player normally and prints one line after 30 s: launch time, frame rate, the worst frame, the worst audio callback, late callbacks, underruns and memory. The measured budgets are in `docs/spike-results.md`.

## Licence

Spindle is under the MIT License (`LICENSE`), © 2026 雪風 / xuefeng1331.

The UI typeface is Barlow Semi Condensed by Jeremy Tribby, under the SIL Open Font License 1.1 (`assets/fonts/OFL.txt`). Chinese, Japanese, Korean and emoji come from your system fonts.
