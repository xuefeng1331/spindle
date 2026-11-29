# Spindle

A local music player for Hyprland that looks and feels like a pocket player: an aluminium body, a click wheel, and a now-playing screen that is a spinning record you can grab to scrub. The pitch follows the record when you scrub, pause or play. It plays gaplessly, levels loudness, shows time-synced lyrics and a visualizer, and shows up in the shell's bar, lock screen and media keys through MPRIS.

## Build and install

```sh
cargo build --release
install -Dm755 target/release/spindle ~/.local/bin/spindle
install -Dm644 assets/spindle.desktop ~/.local/share/applications/spindle.desktop
cp -r assets/icons/hicolor ~/.local/share/icons/
```

Needs Rust 1.88 or newer, PipeWire, libopus, and a GPU with Vulkan or OpenGL.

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
