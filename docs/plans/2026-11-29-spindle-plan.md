# Spindle Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build Spindle, a tactile local music player for Hyprland: an anodized pocket player with a strobe-dot click wheel, a grabbable spinning record, and an expandable library screen.

**Architecture:** One Rust crate with these parts:
- a headless **library** (scan, clean titles, search, covers, loudness);
- a real-time **audio engine** (decode thread, block cache, variable-rate mixer in the cpal callback, motion physics for scrubbing and spin-down);
- an **iced UI** that draws the body, wheel and record, and talks to the engine over a command channel and atomic snapshot.

MPRIS, lyrics, playlists and Hyprland IPC are small modules on the side.

**Tech Stack:**
- Rust 1.100, iced 0.14
- Audio: symphonia 0.6 (gapless), cpal 0.18, ebur128 0.1, realfft 3.5, rtrb 0.4
- Library: lofty 0.25, image 0.25, unicode-normalization 0.1, rayon 1.12
- Storage: serde + serde_json + toml 1.2, dirs 7
- Threads: crossbeam-channel 0.5
- Integrations: mpris-server 0.11, ureq 3.5
- Text: cosmic-text (the version iced 0.14 uses) + tiny-skia for label rasterising

**Spec:** `docs/specs/2026-11-28-spindle-design.md`. Mockups: `docs/mockups/`.

## Global Constraints

- Linux, Wayland, Hyprland 0.57 (Lua config) is the primary target. App id / window class / MPRIS name: `spindle`; identity "Spindle".
- `cargo` is in `~/.cargo/bin`, which isn't on the zsh PATH: prefix commands with `PATH=$HOME/.cargo/bin:$PATH`.
- Never write inside the music root. Music files are read-only.
- Paths:
  - settings: `~/.config/spindle/config.toml`
  - resume: `~/.local/state/spindle/state.toml`
  - cache: `~/.cache/spindle/` (`library.json`, `covers/`, `lyrics/`)
  - playlists: `~/.local/share/spindle/playlists/*.m3u8`
- The audio callback never allocates, locks, blocks or does I/O.
- Speed budgets (spec table):
  - launch < 300 ms;
  - search < 2 ms (142 songs) / < 16 ms (50k);
  - 0 underruns;
  - hand-to-sound < 30 ms;
  - callback worst case < 25 % of the period;
  - RSS < 150 MB on a 40-min mix;
  - tags scan < 1 s;
  - loudness analysis < 30 s in the background.
- Constants from the spec:
  - 33⅓ rpm = **1.8 s per record turn**;
  - 60 strobe dots, one notch = 6°;
  - spin-down 0.6 s, spin-up 0.4 s;
  - leveling target −18 LUFS, capped at −1 dBTP;
  - default colourway Quartz White;
  - defaults: vinyl audio on, crackle off, clicks on, leveling on, visualizer on, online lyrics on.
- The UI type is Barlow Semi Condensed (bundled, OFL). CJK and emoji come from system fonts (Noto Sans CJK and Noto Color Emoji are installed).
- Git:
  - repo-local identity `雪風 <155559136+xuefeng1331@users.noreply.github.com>`;
  - Conventional Commits, one-line lowercase subject;
  - **no `Co-Authored-By` trailer**;
  - never commit the Gmail address.
- `library.bin` from early spec drafts is `library.json` (serde_json). bincode 3.0 is a dead release.

## Review Focus

1. **A song file deleted or moved after the scan, or a playlist entry that points nowhere.** Expected: the row shows as unplayable, playing it skips to the next song, nothing hangs. Tests: Task 13 `load_failure_emits_event_and_queue_skips`, Task 21 `missing_entries_kept_and_flagged`.
2. **A truncated or corrupt MP3.** Expected: the decodable part plays, then the next song starts, with no stall or busy loop. Test: Task 8 `truncated_file_ends_cleanly`.
3. **The 40+ minute mixes in `Nhạc của Ron`.** Expected: memory stays bounded, far seeks resume within 100 ms, and the record grab still works. Test: Task 8 `cache_window_is_bounded_on_long_track`.
4. **Audio device lost** (headphones unplugged, PipeWire restart). Expected: the stream reopens within 2 s and resumes at the same position. Test: Task 13 `stream_lost_reopens_and_resumes`.
5. **Messy scan inputs:** `.MP3` in uppercase, non-audio files, symlink loops, a missing or empty root, unreadable files. Expected: an empty library shows a message, never a crash. Test: Task 5 `scan_hygiene`.

---

## Phase 0: Risks first

### Task 1: Repo, crate, fonts, fixtures, and the risk spike

**Files:**
- Create: `Cargo.toml`, `src/main.rs` (prints `spindle` and exits), `.gitignore` (`target/`), `assets/fonts/BarlowSemiCondensed-{Regular,Medium,SemiBold,Bold}.ttf`, `assets/fonts/OFL.txt`
- Create: `tests/fixtures/make.sh` and the generated fixtures (committed)
- Create: `examples/spike_window.rs`, `examples/spike_audio.rs`, `docs/spike-results.md`

**Interfaces:**
- Produces fixtures, 44.1 kHz stereo:
  - `sine440_2s.mp3`: 2.000 s, 0.5 amplitude, LAME, tags title "Sine A", artist "Test".
  - `part_a.mp3` and `part_b.mp3`: one continuous 2 s 440 Hz sine split at exactly 1.000 s, each LAME-encoded.
  - `truncated.mp3`: the first 60 % of the bytes of `sine440_2s.mp3`.
  - `cover.mp3`: `sine440_2s` plus an embedded 64×64 solid #FF0000 JPEG cover.
  - `tagless.wav`: 0.5 s sine, no tags.

- [ ] **Step 1:** In `~/YukiApp/spindle`, run `git init`, then set the repo-local identity (Global Constraints) and confirm `git config user.email` prints the noreply address.
- [ ] **Step 2:** `cargo init --name spindle`. Add the Tech Stack dependencies at the versions listed:
  - symphonia: MP3, AAC, ALAC and MP4 are opt-in, so enable them (check the 0.6 feature list; `all` is fine);
  - iced: enable `canvas` and `image`. In `[profile.release]` set `lto = "thin"`, `codegen-units = 1`, and give `[profile.release.package."*"]` `codegen-units = 16`, the same pattern as grapher.
- [ ] **Step 3:** Download the four Barlow Semi Condensed weights and `OFL.txt` from `github.com/google/fonts/tree/main/ofl/barlowsemicondensed` into `assets/fonts/`.
- [ ] **Step 4:** Write `tests/fixtures/make.sh` (ffmpeg + libmp3lame, `-ar 44100 -ac 2`; the cover via `-map 0 -map 1 -c:v mjpeg -disposition:v attached_pic`). Run it and check that `ffprobe` reports 2.0 s for `sine440_2s.mp3`.
- [ ] **Step 5: Window spike.** `examples/spike_window.rs`, using iced 0.14:
  - transparent, undecorated window, 272×454, app id `spindle`;
  - draws one rounded #ECECE8 rectangle;
  - left-drag on it calls `window::drag`;
  - key `e` toggles the size between 272×454 and 728×454; on Hyprland it also runs `hyprctl dispatch 'hl.dsp.window.move({ x = -456, y = 0, window = "address:<own>" })'` (own address from `hyprctl -j clients` matched on pid);
  - a `text_input` for typing;
  - prints the ms from `main()` to the first frame.
- [ ] **Step 6: Audio spike.** `examples/spike_audio.rs`, using cpal 0.18:
  - opens the default output at 44100 Hz f32 with `BufferSize::Fixed(512)`, falling back to `Default`, and plays a 440 Hz sine at −20 dBFS;
  - Enter on stdin injects a 3 ms 2.5 kHz click;
  - prints the actual buffer frames, the worst callback µs, and the output latency from `OutputCallbackInfo::timestamp()` (playback minus callback).
- [ ] **Step 7:** Run both spikes. In `docs/spike-results.md`, record a measured number and a PASS/FAIL for each risk:
  1. fcitx5 Chinese and Korean typing works in `text_input`;
  2. transparent rounded window, drag to move, resize plus Hyprland move with the left edge staying put;
  3. buffer period plus output latency < 30 ms, with the worst callback < 25 % of the period;
  4. launch to first frame < 300 ms.

  Risk 4 of the spec (scrubbing backwards) is proven by Task 8 and Task 12.
- [ ] **Step 8:** If any risk fails, **stop and report to the user** with the numbers and options (for example, native `pipewire-rs` output, or IME via a different iced feature). Don't work around it silently.
- [ ] **Step 9: Commit:** `git add -A && git commit -m "chore: scaffold crate, fonts, fixtures and risk spikes"`

---

## Phase 1: Library (headless)

### Task 2: Title cleanup

**Files:**
- Create: `src/library/mod.rs` (`pub mod clean;` only for now)
- Create: `src/library/clean.rs`
- Modify: `src/main.rs` (`mod library;`)

**Interfaces:**
- Produces: `pub struct CleanName { pub title: String, pub artist: Option<String> }` and `pub fn clean_name(file_stem: &str, tag_title: Option<&str>, tag_artist: Option<&str>) -> CleanName`

Rules, applied in order:
1. Source = `tag_title` if present, else `file_stem`.
2. Replace U+29F8 `⧸` with `/`. Replace `｜` with `|`.
3. If the source is the file stem and it ends in `-` + 11 characters from `[A-Za-z0-9_-]`, cut that off and mark the name **youtube**.
4. Remove, case-insensitively, these whole phrases: "official music video", "official lyrics video", "official lyric video", "lyrics video", "lyric video", "official video", "official audio", "official mv". Also remove a trailing `M/V` or `MV` token.
5. Collapse `|` separators that are now empty (`a |  | b` → `a | b`), trim stray `|`, `-` and whitespace at the ends, and collapse runs of spaces.
6. Split on dashes outside brackets `()[]【】`, using the regex `\s+[-–—]\s*|\s*[-–—]\s+` (so `Lovey-Dovey` never splits). Drop trailing parts that are entirely one bracketed group, such as `(DJ尤宏)`.
7. Choose the artist:
   - With 2+ parts: if `tag_artist` equals one side (ignoring case), that side is the artist. Otherwise, a **youtube** name means `Artist - Title`, and anything else means `Title - Artist` with the artist being the last part.
   - With a single part: the artist is `tag_artist` (with a trailing " Official" or " - Topic" removed), or `None`.

- [ ] **Step 1: Write the failing test.** `tests_clean` in `clean.rs`, a table of `(stem, tag_title, tag_artist) → (title, artist)` from the user's library:

```rust
("BIGBANG - HARU HARU(하루하루) M⧸V-MzCbEdtNbJ0", None, None) => ("HARU HARU(하루하루)", Some("BIGBANG")),
("Dept- Van Gogh (Feat. Ashley Alisha) Official lyrics video-_EvjyXDGM5w", None, None) => ("Van Gogh (Feat. Ashley Alisha)", Some("Dept")),
("Lovey-Dovey (Lovey-Dovey) - T-Ara", Some("Lovey-Dovey (Lovey-Dovey)"), Some("T-Ara")) => ("Lovey-Dovey (Lovey-Dovey)", Some("T-Ara")),
("Đảo không người (無人之島) - 任然", Some("Đảo không người (無人之島) - 任然"), Some("jasming")) => ("Đảo không người (無人之島)", Some("任然")),
("24H  OFFICIAL MUSIC VIDEO   LYLY ft MAGAZINE - LyLy Official", Some("24H | OFFICIAL MUSIC VIDEO |  LYLY ft MAGAZINE"), Some("LyLy Official")) => ("24H | LYLY ft MAGAZINE", Some("LyLy")),
("Không đáng (不值得) - Mộng Phi Thuyền (梦飞船) - (DJ尤宏)", None, None) => ("Không đáng (不值得)", Some("Mộng Phi Thuyền (梦飞船)")),
("999 Doa Hong Remix", None, None) => ("999 Doa Hong Remix", None),
("Jumping Machine (跳楼机)", None, None) => ("Jumping Machine (跳楼机)", None),
("[달의 연인 - 보보경심 려 OST Part 6] 에픽하이 (EPIK HIGH) - 내 마음이 들리나요 Can You Hear My Heart (Feat. 이하이 LEE HI)-F_9pZv0wn9Q", None, None)
    => ("내 마음이 들리나요 Can You Hear My Heart (Feat. 이하이 LEE HI)", Some("[달의 연인 - 보보경심 려 OST Part 6] 에픽하이 (EPIK HIGH)")),
("3107-2 ｜ DuongG x NÂU x W⧸N ｜ OFFICIAL MV-AUz0JNWLt30", None, None) => ("3107-2 | DuongG x NÂU x W/N", None),
```

- [ ] **Step 2:** `PATH=$HOME/.cargo/bin:$PATH cargo test --lib library::clean`. Expected: FAIL (`clean_name` not defined).
- [ ] **Step 3:** Implement `clean_name` following the rules above.
- [ ] **Step 4:** Run the same command. Expected: PASS, 10 cases.
- [ ] **Step 5: Commit:** `feat(library): clean display titles from messy filenames`

### Task 3: Accent-folding search

**Files:**
- Create: `src/library/search.rs`

**Interfaces:**
- Produces:
  - `pub fn fold(s: &str) -> String`: NFD, drop U+0300–U+036F, map `đ`/`Đ` → `d`, lowercase, then NFC (so Hangul recomposes).
  - `pub struct SearchIndex { keys: Vec<String> }`
  - `impl SearchIndex { pub fn new<'a>(rows: impl Iterator<Item = (&'a str, Option<&'a str>, &'a str)>) -> Self; pub fn search(&self, query: &str) -> Vec<usize> }`, where each row is `(title, artist, folder)`.
- Matching: every whitespace-separated folded query term must be a substring of the row's folded `title artist folder`. Results come back in row order. An empty query returns all rows.

- [ ] **Step 1: Write the failing tests:**
  - `fold("Không Đáng") == "khong dang"`
  - `fold("Nổi gió rồi") == "noi gio roi"`
  - `fold("不值得") == "不值得"`
  - `fold("하루하루") == "하루하루"`
  - `search("khong dang")` finds the "Không đáng (不值得)" row
  - `search("值得")` finds it too
  - `search("kpop haru")` matches by folder plus title
  - `search("")` returns every index
  - `search_50k_under_16ms`: 50 000 synthetic rows, one query timed with `Instant`, assert < 16 ms in `--release` (mark `#[ignore]` in debug and run it in step 4 with `--release -- --ignored`).
- [ ] **Step 2:** `cargo test --lib library::search`. Expected: FAIL.
- [ ] **Step 3:** Implement. Fold each row once in `new()`; `search` only folds the query.
- [ ] **Step 4:** `cargo test --lib library::search && cargo test --release --lib library::search -- --ignored`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(library): accent- and case-insensitive search`

### Task 4: Config, resume state and paths

**Files:**
- Create: `src/config.rs`, `src/palette.rs` (only the `Colourway` enum for now; Task 15 adds the colours)

**Interfaces:**
- Produces:
  - `pub enum Colourway { QuartzWhite, SteelBlue, TitaniumBlack, CrimsonRed, JadeGreen, ChampagneGold, LotusPink, SaffronOrange }` (serde, kebab-case names, `Default = QuartzWhite`, `pub const ALL: [Colourway; 8]` in that order, `pub fn name(self) -> &'static str` returning e.g. "Quartz White")
  - `pub struct Settings { pub colourway: Colourway, pub music_root: PathBuf, pub vinyl_audio: bool, pub crackle: bool, pub clicks: bool, pub leveling: bool, pub visualizer: bool, pub online_lyrics: bool }`, `#[serde(default)]`, defaults from Global Constraints, `music_root` = `$HOME/Music`
  - `pub enum Repeat { Off, All, One }`
  - `pub enum QueueSource { Folder(PathBuf), Playlist(String) }`
  - `pub struct ResumeState { pub track: Option<PathBuf>, pub position_secs: f64, pub volume: f32 /* default 0.8 */, pub expanded: bool, pub source: Option<QueueSource>, pub repeat: Repeat, pub shuffle: bool }`
  - `pub struct Paths { pub config: PathBuf, pub state: PathBuf, pub cache: PathBuf, pub data: PathBuf }` with `Paths::new() -> Paths` (from `dirs`, each joined with `spindle`) and `Paths::under(root: &Path) -> Paths` (for tests)
  - `pub fn load<T: Default + DeserializeOwned>(path: &Path) -> T`: a missing file gives the default; an unparsable file is renamed to `<name>.bad` and gives the default
  - `pub fn save<T: Serialize>(path: &Path, v: &T) -> io::Result<()>`: create the parent directories, write `<name>.tmp`, then rename

- [ ] **Step 1: Write the failing tests** (tempdir via `std::env::temp_dir()` plus a unique name):
  - `settings_roundtrip`
  - `corrupt_file_gives_default_and_bad_copy` (write `"colourway = 5"`, `load` returns the default, `config.toml.bad` exists)
  - `missing_file_gives_default`
  - `default_colourway_is_quartz_white`
- [ ] **Step 2:** `cargo test --lib config`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --lib config`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: settings, resume state and paths`

### Task 5: Scan, tags and library cache

**Files:**
- Modify: `src/library/mod.rs`
- Create: `src/library/cache.rs`
- Modify: `src/main.rs` (`--print-titles` flag)

**Interfaces:**
- Consumes: `clean_name` (Task 2), `SearchIndex` (Task 3), `Paths` and `save`/`load` (Task 4)
- Produces:
  - `#[derive(Serialize, Deserialize, Clone)] pub struct Track { pub path: PathBuf, pub folder: usize, pub title: String, pub artist: Option<String>, pub duration_secs: f64, pub cover_key: Option<String>, pub loudness: Option<Loudness>, pub mtime: i64, pub size: u64 }`
  - `#[derive(Serialize, Deserialize, Clone, Copy)] pub struct Loudness { pub integrated_lufs: f32, pub true_peak_dbtp: f32 }`
  - `pub struct Folder { pub name: String, pub path: PathBuf, pub tracks: Vec<usize> }`
  - `pub struct Library { pub root: PathBuf, pub tracks: Vec<Track>, pub folders: Vec<Folder>, pub search: SearchIndex }`
  - `pub fn scan(root: &Path, previous: Option<&Library>) -> Library`
  - `cache::load(paths: &Paths) -> Option<Library>` and `cache::save(paths: &Paths, lib: &Library)` (`library.json`; `SearchIndex` is rebuilt after loading, not stored)

Scan rules:
- Walk recursively and don't follow symlinks to directories.
- Skip dot-directories.
- Extensions, ignoring case: `mp3 flac ogg m4a wav`.
- Each directory that directly contains audio becomes a `Folder` named after its last path component. Folders are sorted by name; tracks are sorted by filename with natural, case-insensitive order.
- A track whose `(path, mtime, size)` matches `previous` reuses that entry (keeping loudness and cover_key). Otherwise read tags and duration with lofty.
- If lofty fails, keep the track with its cleaned filename and `duration_secs = 0.0`. Never drop it silently.
- Read tags in parallel (rayon).

- [ ] **Step 1: Write the failing tests:**
  - `scan_fixtures`: copy `tests/fixtures/{sine440_2s,cover}.mp3` into `tmp/a/` and `tagless.wav` into `tmp/b/`. Expect 2 folders `["a","b"]`; `sine440_2s` has title "Sine A", artist "Test", duration within 0.05 of 2.0.
  - `scan_reuses_unchanged`: set a `loudness` on the previous scan's entry; rescan; it survives.
  - `cache_roundtrip`.
  - `scan_hygiene` (Review Focus 5): files `X.MP3` (uppercase, copied fixture), `notes.txt`, `.hidden/y.mp3`, a symlink loop `loop -> .`, a zero-byte `broken.mp3`, a missing root, and an empty root. Expect `X.MP3` found, `broken.mp3` present with duration 0, no `notes.txt`, no `.hidden`, termination with no panic, and the missing or empty root giving 0 tracks and 0 folders.
- [ ] **Step 2:** `cargo test --lib library::`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement `scan`, `cache::load` and `cache::save`.
- [ ] **Step 4:** Add `spindle --print-titles [root]`. It scans (default `~/Music`) and prints `filename ⇒ title — artist`, one per line.
- [ ] **Step 5:** `cargo test --lib library::`. Expected: PASS. Then run `cargo run --release -- --print-titles > /tmp/claude-titles.txt` and time it (budget < 1 s for 142 songs, with no loudness work yet).
- [ ] **Step 6: Show the user the before/after list** (spec: "shows the user the before/after list once"). Apply any fixes they ask for as new rows in the Task 2 test table, then rerun Task 2's tests.
- [ ] **Step 7: Commit:** `feat(library): scan folders, read tags, cache the index`

### Task 6: Covers

**Files:**
- Create: `src/library/cover.rs`
- Modify: `src/library/mod.rs` (fill in `cover_key` during the scan)

**Interfaces:**
- Produces:
  - `pub fn cover_key(path: &Path, mtime: i64) -> String` (16 hex characters from a 64-bit FNV-1a of the path bytes plus mtime)
  - `pub fn extract(track_path: &Path, covers_dir: &Path, key: &str) -> Option<PathBuf>`: lofty embedded picture first, then `cover.jpg` / `folder.jpg` / `front.jpg` in the track's folder (ignoring case). Decode with `image`, crop to a centred square, resize to 256×256 (Lanczos3), save `covers/<key>.png`. Return `None` when there is no source or decoding fails.

- [ ] **Step 1: Write the failing tests:**
  - `embedded_cover_extracted`: `cover.mp3` gives a 256×256 PNG whose centre pixel is within 8 of `#FF0000` per channel.
  - `folder_cover_fallback`: a copy of `sine440_2s.mp3` next to a written `folder.jpg` gives `Some`.
  - `no_cover_none`: `tagless.wav` gives `None`.
- [ ] **Step 2:** `cargo test --lib library::cover`. Expected: FAIL.
- [ ] **Step 3:** Implement. In `scan`, call `extract` only for new or changed tracks.
- [ ] **Step 4:** `cargo test --lib library::`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(library): extract and cache cover art`

### Task 7: Loudness analysis and track gain

**Files:**
- Create: `src/library/loudness.rs`

**Interfaces:**
- Consumes: `Loudness` (Task 5). Decoding uses symphonia directly here, as a plain sequential decode of the whole file. The cached block decoder of Task 8 is for playback.
- Produces:
  - `pub fn analyse_interleaved(samples: &[f32], channels: u32, rate: u32) -> Loudness` (ebur128 modes `I | TRUE_PEAK`)
  - `pub fn analyse_file(path: &Path) -> Option<Loudness>`
  - `pub fn track_gain_db(l: Loudness) -> f32 { (-18.0 - l.integrated_lufs).min(-1.0 - l.true_peak_dbtp) }`
  - `pub fn analyse_missing(lib: &mut Library, on_progress: impl Fn(usize, usize) + Sync)`: rayon over tracks with `loudness == None`

- [ ] **Step 1: Write the failing tests:**
  - `stereo_sine_minus20`: a 10 s 997 Hz stereo sine at −20 dBFS per channel (amplitude 0.1), 48 kHz. Integrated −20.0 ± 0.1 LUFS, true peak −20.0 ± 0.2 dBTP.
  - `gain_examples`: `track_gain_db({-10,-0.5}) == -8.0`, `track_gain_db({-25,-3}) == 2.0`, `track_gain_db({-18,-6}) == 0.0`.
  - `analyse_fixture_some`: `sine440_2s.mp3` gives `Some`.
- [ ] **Step 2:** `cargo test --lib library::loudness`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --lib library::loudness`. Expected: PASS. Then time `analyse_missing` over the real library in a release build (budget < 30 s) and note the number in `docs/spike-results.md`.
- [ ] **Step 5: Commit:** `feat(library): EBU R128 loudness and track gain`

---

## Phase 2: Audio engine

### Task 8: Decoder and block cache

**Files:**
- Create: `src/audio/mod.rs` (module declarations), `src/audio/decode.rs`, `src/audio/cache.rs`

**Interfaces:**
- Produces:
  - `pub const BLOCK_FRAMES: usize = 4096;`
  - `pub trait FrameSource: Send { fn info(&self) -> SourceInfo; fn decode_block(&mut self, block: usize) -> Result<Vec<f32>, DecodeEnd>; }`
    - `pub struct SourceInfo { pub rate: u32, pub channels: usize /* output is always 2 */, pub total_frames: u64 }`
    - `pub enum DecodeEnd { Eof, Error }`
    - each block is interleaved stereo f32, `BLOCK_FRAMES` frames (the last one may be shorter)
  - `pub struct FileSource` implementing `FrameSource`, with `FileSource::open(path: &Path) -> anyhow::Result<FileSource>`:
    - symphonia with `enable_gapless = true`;
    - mono is duplicated to stereo; more than 2 channels are downmixed by taking L and R;
    - `decode_block(n)` seeks only when `n` isn't the next sequential block, and seeking is frame-accurate (decode from the seek point and drop the frames before `n * BLOCK_FRAMES`);
    - a decode error mid-file sets `total_frames` to the frames decoded so far and returns `Eof` from then on.
  - `pub struct TrackBuffer` (shared through `Arc`):
    - `pub fn new(info: SourceInfo) -> Arc<TrackBuffer>`: one `arc_swap::ArcSwapOption<[f32]>` slot per block;
    - `pub fn get(&self, block: usize) -> Option<Arc<[f32]>>`: wait-free load, callback-safe;
    - `pub fn put(&self, block: usize, data: Arc<[f32]>)`;
    - `pub fn evict_outside(&self, keep: Range<usize>)`;
    - `pub fn want(&self) -> usize` and `pub fn set_want(&self, block: usize)`: an `AtomicUsize` the callback writes;
    - `pub fn info(&self) -> SourceInfo`.

  Add `arc-swap = "1.9"` and `anyhow = "1"` to `Cargo.toml`.
  - `pub fn fill(src: &mut dyn FrameSource, buf: &TrackBuffer, centre: usize, dir: i8)`: the decode thread's policy. Keep `centre-8 ..= centre+32` blocks resident when `dir >= 0` (about −0.7 s to +3 s), and `centre-32 ..= centre+8` when `dir < 0`. Evict everything else beyond ±64 blocks (about 6 s) of `centre`.

- [ ] **Step 1: Write the failing tests:**
  - `gapless_frame_count`: `sine440_2s.mp3` has `total_frames == 88200` (± 0) once every block is decoded.
  - `random_access_matches_sequential`: block 10 decoded after a seek equals block 10 from a sequential pass, sample for sample.
  - `truncated_file_ends_cleanly` (Review Focus 2): decoding `truncated.mp3` from block 0 yields at least 1.0 s of frames, then `Eof`. It returns within 1 s and never loops.
  - `cache_window_is_bounded_on_long_track` (Review Focus 3): a test `FrameSource` that synthesises a 45-minute sine. Call `fill` at centre 0, then 20 000, then 5. After each call, resident blocks ≤ 2 × 64 + 1, and `get(20000)` is `Some` right after `fill(…, 20000, 1)`.
- [ ] **Step 2:** `cargo test --lib audio::`. Expected: FAIL.
- [ ] **Step 3:** Implement `FileSource`, `TrackBuffer` and `fill`.
- [ ] **Step 4:** `cargo test --lib audio::`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(audio): gapless block decoder with bounded cache`

### Task 9: Variable-rate playhead

**Files:**
- Create: `src/audio/playhead.rs`

**Interfaces:**
- Consumes: `TrackBuffer::get` (Task 8)
- Produces:
  - `pub struct Playhead { pub pos: f64 /* source frames */ }`
  - `pub enum Render { Ok, Starved, End }`
  - `impl Playhead { pub fn render(&mut self, buf: &TrackBuffer, rate: f64, ratio: f64, out: &mut [f32]) -> Render }`, where `out` is interleaved stereo; each output frame advances `pos` by `rate * ratio`, and `ratio = src_rate / device_rate`.
- Rules:
  - When `rate == 1.0 && ratio == 1.0 && pos.fract() == 0.0`, copy samples directly (bit-exact).
  - Otherwise use 4-point cubic Hermite interpolation.
  - Reading before frame 0 clamps at 0 and outputs silence.
  - A missing block outputs silence for that frame, sets the buffer's `want` to the needed block, and returns `Starved`.
  - Reaching `total_frames` while moving forward returns `End`, leaving `pos == total_frames` and the rest of `out` zeroed.

- [ ] **Step 1: Write the failing tests** (on a `TrackBuffer` filled with a ramp `x[i] = i as f32 / 1e5`):
  - `unity_is_bit_exact`
  - `reverse_plays_backwards` (rate −1 from pos 1000 gives 999, 998, …)
  - `half_speed_interpolates` (output at pos 10.5 is within 1e-6 of 10.5e-5)
  - `ramp_has_no_jumps` (rate goes linearly from 1 to 0 across 4096 frames; max |Δ| between neighbouring output samples ≤ 2e-5)
  - `starved_reports_and_requests` (block 3 missing; `want() == 3`)
  - `end_reported`
- [ ] **Step 2:** `cargo test --lib audio::playhead`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --lib audio::playhead`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(audio): variable-rate playhead with exact unity path`

### Task 10: Motion (spin-down, spin-up, grab, flick)

**Files:**
- Create: `src/audio/motion.rs`

**Interfaces:**
- Produces:
  - `pub enum Mode { Playing, Paused, Held { target: f64 }, Coasting }`
  - `pub struct Motion { pub mode: Mode, pub rate: f64, pub vinyl: bool }`, with `Motion::new(vinyl: bool) -> Motion` (Paused, rate 0)
  - `impl Motion { pub fn play(&mut self); pub fn pause(&mut self); pub fn grab(&mut self, target_secs: f64); pub fn release(&mut self, velocity: f64, resume_playing: bool); pub fn step(&mut self, dt: f64, pos_secs: f64) -> f64 }`
  - `step` returns the rate for the next `dt` seconds.
- Constants:
  - `SPIN_DOWN = 0.6` and `SPIN_UP = 0.4` (seconds, linear ramps of rate, instant when `vinyl == false`);
  - `MAX_RATE = 8.0` (|rate| clamp);
  - `FOLLOW = 0.03` (Held: `rate = (target - pos) / FOLLOW`, clamped);
  - `COAST_TAU = 0.5` (Coasting: rate decays exponentially toward 1.0 if `resume_playing`, else 0.0; within 0.01 of the goal it switches to Playing or Paused).

  With vinyl off, the UI never sends Grab (it sends Seek). `release` with vinyl off goes straight to Playing or Paused.

- [ ] **Step 1: Write the failing tests** (step in 1/1000 s increments, integrating `pos += rate*dt`):
  - `spin_down`: playing, `pause()`; at 0.3 s the rate is 0.5 ± 0.01; at 0.6 s it is 0.0.
  - `spin_up`: paused, `play()`; at 0.4 s the rate is 1.0.
  - `vinyl_off_is_instant`.
  - `held_follows_target`: grab with the target 0.1 s ahead; after 0.2 s, |pos − target| < 0.005, and no step had |rate| > 8.
  - `flick_coasts_back`: `release(3.0, true)`; the rate starts at 3.0, is within 0.05 of 1.0 after 2 s, and the mode is Playing.
  - `flick_when_paused_stops`: `release(3.0, false)` ends in Paused.
- [ ] **Step 2:** `cargo test --lib audio::motion`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --lib audio::motion`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(audio): record motion physics`

### Task 11: Sound effects and gain

**Files:**
- Create: `src/audio/fx.rs`

**Interfaces:**
- Produces:
  - `pub fn db_to_lin(db: f32) -> f32`
  - `pub struct Clicks`: `trigger_tick()`, `trigger_clack()`, `fn next(&mut self) -> f32` (mono, summed into both channels). Constructed with `Clicks::new(rate: u32)`.
    - Tick: 3 ms, 2.5 kHz sine, exp decay, peak 0.25.
    - Clack: 12 ms, 900 Hz, peak 0.3.
    - Up to 4 overlapping voices. The tables are precomputed in `new`, so triggering never allocates.
  - `pub struct Crackle`: `Crackle::new(rate: u32, seed: u64)` and `next(&mut self) -> f32`.
    - xorshift64; pops at Poisson rate 8/s, each 0.2–1 ms, amplitude 0.05–0.15.
    - Hiss at −54 dBFS RMS, low-passed at 4 kHz.

- [ ] **Step 1: Write the failing tests:**
  - `tick_shape`: length 132 ± 1 samples at 44.1 kHz, peak in 0.2..=0.25.
  - `clack_shape`: length 529 ± 1, peak ≤ 0.3.
  - `crackle_stats`: over 10 s, pops (samples with |x| > 0.04) counted as rising edges fall in 50..=110, and the total RMS is < 0.01.
  - `db_to_lin(-6.0)` is within 1e-3 of 0.501.
- [ ] **Step 2:** `cargo test --lib audio::fx`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --lib audio::fx`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(audio): click sounds and vinyl crackle`

### Task 12: Mixer (the callback's brain, testable offline)

**Files:**
- Create: `src/audio/mixer.rs`

**Interfaces:**
- Consumes: `Playhead` (9), `Motion` (10), `Clicks` and `Crackle` (11), `TrackBuffer` (8)
- Produces:
  - `pub enum MixerMsg { Load { buf: Arc<TrackBuffer>, serial: u64, start_frame: f64, gain_db: f32, play: bool }, Next { buf: Option<Arc<TrackBuffer>>, serial: u64, gain_db: f32 }, Play, Pause, Seek(f64 /*secs*/), Grab(f64 /*secs*/), Release { velocity: f64, resume: bool }, Volume(f32), Mute(bool), Tick, Clack, Fx { vinyl: bool, crackle: bool, clicks: bool } }`
  - `pub struct Shared`, all atomics:
    - `pos_bits: AtomicU64` (f64 seconds)
    - `rate_bits: AtomicU64`
    - `serial: AtomicU64`
    - `playing: AtomicBool`
    - `starved_frames: AtomicU64`
    - `late_callbacks: AtomicU64`
    - `worst_callback_us: AtomicU32`
    - `ended: AtomicBool` (the last track ended with no next)
  - `pub struct Mixer`: `Mixer::new(device_rate: u32, msgs: rtrb::Consumer<MixerMsg>, shared: Arc<Shared>, vis: rtrb::Producer<f32>, old_bufs: rtrb::Producer<Arc<TrackBuffer>>) -> Mixer`. `old_bufs` returns buffers the callback has finished with to the control thread, which drops them, so no deallocation happens in the callback. and `pub fn render(&mut self, out: &mut [f32])` (interleaved stereo; at most one `Motion::step` per 64 frames).
- Behaviour:
  - Music gain is `db_to_lin(gain_db) * volume`; mute zeroes the music only, so clicks stay audible.
  - Clicks and crackle are added after the gain. Crackle only plays while vinyl and crackle are on and the rate isn't 0.
  - The visualizer tap pushes the mono music mix with non-blocking `push`, dropping samples when the ring is full.
  - On `Render::End`, if `Next` is set, swap to it **in the same buffer**, continuing to fill `out` from the new track's frame 0, then bump `serial`. Otherwise set `ended` and pause.
  - The previous `Arc<TrackBuffer>` is moved out through `old_bufs`, never dropped in the callback.

- [ ] **Step 1: Write the failing tests** (fully decoded `TrackBuffer`s from `part_a.mp3` and `part_b.mp3`, device rate 44 100):
  - `gapless_join`:
    - `Load(a, play)` with vinyl off, plus `Next(b)`;
    - render 2.1 s in 512-frame chunks;
    - the output from 0.5 s to 1.5 s has no run of more than 4 consecutive samples with |x| < 1e-4;
    - the max |Δ| between neighbouring samples across the join is < 0.1;
    - `serial` increments exactly once.
  - `pause_spins_down`: playing with vinyl on, send `Pause`; within 0.65 s the rate reaches 0 and the output there is silent.
  - `mute_keeps_clicks`.
  - `volume_and_gain_apply`: gain −6 dB at volume 0.5 gives a peak within 2 % of 0.5 × 0.501 × the source peak.
  - `no_alloc_in_render`: wrap the global allocator with a counter; after warm-up, 1000 `render` calls with messages flowing do 0 allocations.
- [ ] **Step 2:** `cargo test --lib audio::mixer`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --lib audio::mixer`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat(audio): offline-testable mixer with gapless handover`

### Task 13: Output, engine control thread, `--play`

**Files:**
- Create: `src/audio/output.rs`, `src/audio/engine.rs`
- Modify: `src/audio/mod.rs`, `src/main.rs`

**Interfaces:**
- Consumes: `Mixer`, `MixerMsg`, `Shared` (12); `FileSource`, `TrackBuffer`, `fill` (8)
- Produces:
  - `pub enum Command { Load { path: PathBuf, start_secs: f64, gain_db: f32, play: bool }, SetNext { path: Option<PathBuf>, gain_db: f32 }, Play, Pause, Seek(f64), Grab(f64), Release { velocity: f64, resume: bool }, Volume(f32), Mute(bool), Tick, Clack, Fx { vinyl: bool, crackle: bool, clicks: bool } }`
  - `pub enum EngineEvent { TrackStarted { path: PathBuf, serial: u64 }, LoadFailed(PathBuf), Ended }`
  - `#[derive(Clone, Copy)] pub struct Snapshot { pub serial: u64, pub pos_secs: f64, pub duration_secs: f64, pub rate: f64, pub playing: bool, pub starved_frames: u64, pub late_callbacks: u64, pub worst_callback_us: u32 }`
  - `pub struct Engine { pub events: crossbeam_channel::Receiver<EngineEvent>, pub vis: rtrb::Consumer<f32> /* capacity 8192 */, .. }` with:
    - `Engine::start() -> anyhow::Result<Engine>`
    - `fn send(&self, c: Command)`
    - `fn snapshot(&self) -> Snapshot`
  - `output::open(mixer: Mixer) -> anyhow::Result<cpal::Stream>`:
    - default device, f32, prefer 44 100 Hz, `BufferSize::Fixed(512)`, falling back to `Default`;
    - the callback measures its own time into `worst_callback_us`, and counts `late_callbacks` when the gap between callbacks exceeds 1.5 × the period;
    - the error callback sends `Ctl::StreamLost` to the control thread.
- The control thread loop:
  - receive commands (2 ms timeout);
  - translate them to `MixerMsg`;
  - for `Load` and `SetNext`, open `FileSource` and build `TrackBuffer`s; on failure send `LoadFailed`;
  - each iteration, `fill` around the playing buffer's `want()` in the direction of the rate's sign, then the next buffer's blocks 0..8;
  - send `TrackStarted` when `serial` changes, and `Ended` when `ended` flips.

  The control loop takes `open_output: impl FnMut(Mixer) -> anyhow::Result<Stream>`, so tests can inject a fake.
- On `StreamLost`, rebuild the `Mixer` and stream, reload the current track at the last `pos_secs` with the same play state, and retry every 500 ms until it works.

- [ ] **Step 1: Write the failing tests** (in `engine.rs`, with an injected `open_output` that runs `Mixer::render` on a test thread instead of cpal):
  - `load_failure_emits_event_and_queue_skips` (Review Focus 1): `Load` of a nonexistent path yields `LoadFailed(path)` within 500 ms.
  - `stream_lost_reopens_and_resumes` (Review Focus 4): playing `sine440_2s.mp3` at 0.8 s, inject `StreamLost`; `open_output` is called a second time within 2 s and `pos_secs` resumes within 0.1 of 0.8.
  - `track_started_on_load`.
- [ ] **Step 2:** `cargo test --lib audio::engine`. Expected: FAIL.
- [ ] **Step 3:** Implement `output.rs` and `engine.rs`.
- [ ] **Step 4:** Add `spindle --play <file> [<file>…]`: headless. It plays the files gaplessly. stdin `p` pauses or resumes, `t` ticks, and a number seeks to that many seconds. Every second it prints the snapshot.
- [ ] **Step 5:** `cargo test --lib audio::`. Expected: PASS.
- [ ] **Step 6:** Manual check: `cargo run --release -- --play "$HOME/Music/Nhạc YvY/china/Jumping Machine (跳楼机).mp3"`. Expected: clean sound, `starved 0`, `late 0`, worst callback < 25 % of the period, and pause audibly spins down.
- [ ] **Step 7: Commit:** `feat(audio): cpal output, control thread and --play`

### Task 14: Queue, repeat and shuffle

**Files:**
- Create: `src/queue.rs`

**Interfaces:**
- Consumes: `Repeat` (Task 4)
- Produces:
  - `pub struct Queue`
  - `Queue::new(items: Vec<usize>, start: usize, shuffle: bool, repeat: Repeat, seed: u64) -> Queue`
  - `current() -> Option<usize>`
  - `advance() -> Option<usize>` (automatic end of track)
  - `skip_next() -> Option<usize>` (the user pressed ⏭; wraps like Repeat All even when Repeat is Off; with Repeat One it moves on to the next item)
  - `prev() -> Option<usize>`
  - `peek_next() -> Option<usize>` (what `advance` would return, for gapless preload)
  - `set_shuffle(bool)` and `set_repeat(Repeat)`
  - `remove_unplayable(item: usize)`
- Shuffle uses a Fisher–Yates permutation from an xorshift seed, with the current item placed first.

- [ ] **Step 1: Write the failing tests:**
  - `off_stops_at_end`
  - `all_wraps`
  - `one_repeats_on_advance_but_skip_moves`
  - `shuffle_keeps_current_first_and_is_permutation`
  - `shuffle_deterministic_for_seed`
  - `prev_at_start_stays`
  - `unplayable_is_skipped` (Review Focus 1: after `remove_unplayable(x)`, `advance` never returns `x`)
- [ ] **Step 2:** `cargo test --lib queue`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --lib queue`. Expected: PASS.
- [ ] **Step 5: Commit:** `feat: play queue with repeat and shuffle`

---

## Phase 3: UI

Every UI task ends with a visual check: run the app in the nested-Hyprland sandbox (memory note "UI testing sandbox": nested `start-hyprland`, `grim -o WAYLAND-1`) and compare the screenshot with `docs/mockups/`. Don't use the user's real session for automated input.

### Task 15: App shell, palette, body and window

**Files:**
- Create: `src/ui/mod.rs` (`App`, `Message`, `update`, `view`, `subscription`), `src/ui/geometry.rs`, `src/ui/body.rs`
- Modify: `src/palette.rs`, `src/main.rs` (no flags means launch the UI)

**Interfaces:**
- Produces:
  - `pub struct Palette { pub body: [Color; 3], pub wheel: [Color; 2], pub hub: [Color; 2], pub ink: Color, pub accent: Color, pub label: Color, pub label_ink: Color }`
  - `impl Colourway { pub fn palette(self) -> Palette }`:
    - values copied from the spec's colourway table;
    - `label = accent` and `label_ink = #FFFFFF`, **except** Quartz White: `label = #F4F3EF`, `label_ink = #1A1C20`;
    - `pub const SCREEN_BEZEL = #181B20`, `SCREEN_TOP = #E8ECEF`, `SCREEN_BOTTOM = #D6DCE1`, `SCREEN_TEXT = #18202C`.
  - Geometry constants (logical px), in `geometry.rs`:
    - `BODY_W 224`, `BODY_H 406`, `PAD 16`, `SCREEN_W 192`, `SCREEN_H 200`, `GAP 22`, `WHEEL 152`, `HUB 56`, `RECORD 104`, `LABEL_FRAC 0.44`;
    - `LIB_W 440`, `LIB_H 374`, `MARGIN 24` (shadow);
    - `pocket_window() = (BODY_W + 2*MARGIN, BODY_H + 2*MARGIN)`, i.e. (272, 454);
    - `expanded_window() = (PAD + LIB_W + PAD + SCREEN_W + PAD + 2*MARGIN, 454)`, i.e. (728, 454).
  - `body::BodyCanvas { colourway, expanded }`: an iced `canvas::Program` with a `canvas::Cache`, invalidated only when the colourway or the expanded state changes. It draws:
    - the rounded body (radius 30) with the 160° three-stop gradient;
    - vertical brush lines 1 px every 3 px (white at 6 % on dark colourways, black at 2.2 % on Quartz White);
    - an inner top highlight and a drop shadow inside the margin;
    - the dark screen bezels.
- Window:
  - transparent, `decorations: false`, not resizable, app id `spindle`, size `pocket_window()`;
  - a left-press on the body outside any control sends `window::drag`;
  - the default font is Barlow Semi Condensed Medium, loaded from bytes with `include_bytes!`.

- [ ] **Step 1: Write the failing tests** (`palette` tests):
  - `eight_colourways`
  - `quartz_label_is_white_with_black_ink`
  - `crimson_label_is_accent_with_white_ink`
  - `steel_blue_hexes_match_spec` (all 11 values of the Steel Blue row)
  - `window_sizes` (`pocket_window() == (272, 454)`, `expanded_window() == (728, 454)`)
- [ ] **Step 2:** `cargo test --lib palette ui::geometry`. Expected: FAIL.
- [ ] **Step 3:** Implement the palette and geometry, then `App` with only the body drawn. Settings come from `config::load`.
- [ ] **Step 4:** `cargo test --lib`. Expected: PASS. `cargo run --release` shows a Quartz White body that can be dragged. Do the visual check against `docs/mockups/3-quartz-and-library.html` (left device).
- [ ] **Step 5: Commit:** `feat(ui): window, palette and aluminium body`

### Task 16: Click wheel

**Files:**
- Create: `src/ui/wheel.rs`

**Interfaces:**
- Consumes: `Palette` (15)
- Produces:
  - `pub struct Notches`: `scroll_lines(&mut self, lines: f32) -> i32` (1 line = 1 notch), `scroll_pixels(&mut self, px: f32) -> i32` (24 px = 1 notch, remainder kept), `drag(&mut self, angle: f64) -> i32` (6° = 1 notch; clockwise positive with screen y down; deltas normalised to (−π, π]), `release(&mut self)`
  - `pub fn accel(notches_per_sec: f64) -> i32`: 1 below 12/s, 3 at or above 24/s, linear and rounded in between (lists only)
  - `pub enum WheelButton { Menu, Prev, Next, PlayPause, Centre }`
  - `pub fn hit(x: f32, y: f32) -> Option<WheelButton>` (relative to the wheel centre):
    - `Centre` when r ≤ 28;
    - in the ring (28 < r ≤ 76), the 90° sector at the top is `Menu`, left is `Prev`, right is `Next`, bottom is `PlayPause`;
    - returns `None` outside r ≤ 76.
  - `pub struct WheelWidget` (iced canvas `Program`) emitting `Message::Wheel(i32)`, `Message::WheelPress(WheelButton)` and `Message::WheelHold(WheelButton)` (after 350 ms, repeating every 150 ms).
    - It draws the wheel gradient, the 60 dots in `ink` at 50 % alpha between radius 67.5 and 71 (dot arc 1.7°), the symbols ≡ ⏮ ⏭ ⏯ at 15 px, and the hub.
    - The dots' rotation offset = `total_notches * 6°`, eased over 80 ms.
    - A drag that starts in the ring area turns into notches; a press with less than 4 px of travel is a button press.

- [ ] **Step 1: Write the failing tests:**
  - `pixels_accumulate` (10 + 10 → 0, then +10 → 1)
  - `lines_are_notches`
  - `drag_wraps_across_pi` (3.10 then −3.10 → 0; then −3.06 → 1)
  - `drag_ccw_negative`
  - `accel_curve` (5 → 1, 18 → 2, 30 → 3)
  - `hit_sectors` (0,−50 → Menu; −50,0 → Prev; 50,0 → Next; 0,50 → PlayPause; 0,0 → Centre; 80,0 → None)
- [ ] **Step 2:** `cargo test --lib ui::wheel`. Expected: FAIL.
- [ ] **Step 3:** Implement. On the now-playing screen notches change the volume by ±2 % each (the clicks sound only if enabled). Every notch sends `Command::Tick` and every button sends `Command::Clack`.
- [ ] **Step 4:** `cargo test --lib ui::wheel`. Expected: PASS. Visual check: the dots step with the mouse wheel and with a circular drag.
- [ ] **Step 5: Commit:** `feat(ui): strobe-dot click wheel`

### Task 17: Record and labels

**Files:**
- Create: `src/ui/label.rs`, `src/ui/record.rs`

**Interfaces:**
- Consumes: `Palette` (15), `Track.cover_key` (5, 6), `Snapshot` (13)
- Produces:
  - `pub fn render_printed(title: &str, artist: Option<&str>, pal: &Palette, px: u32) -> image::RgbaImage`. Geometry is in label units (diameter = 100):
    - fill `pal.label`;
    - inner ring at r 30, stroke 0.8, `label_ink` at 30 %;
    - title uppercased, followed by " ·", set at font size 11 with letter spacing 0.6, along a circle of r 37 starting at 180° and running clockwise over the top. If it's longer than 92 % of the circumference, cut it with "…".
    - artist centred at y 66, size 7.5, `label_ink` at 75 %;
    - spindle hole r 4, #0A0A0A.

    Shape with cosmic-text (system font fallback for Han, Hangul and emoji), take glyph outlines from swash, and fill each with tiny-skia under a per-glyph rotate-and-translate transform.
  - `pub fn render_cover(cover: &image::RgbaImage, px: u32) -> image::RgbaImage`: circular crop plus spindle hole.
  - `pub fn render_grooves(px: u32) -> image::RgbaImage`: concentric rings alternating #121212 and #222222 every 1 px, rendered once.
  - `pub fn render_sheen(px: u32) -> image::RgbaImage`: a fixed conic highlight (white at 16 % around 13 % and white at 12 % around 63 % of the turn, from 20°), rendered once.
  - `pub fn record_angle(pos_secs: f64) -> f32 { ((pos_secs / 1.8).rem_euclid(1.0) * TAU) as f32 }`
  - `pub struct GrabTracker`: `start(pos: f64, angle: f64)`, `move_to(angle_unwrapped: f64, t: f64) -> f64 /* target secs = start_pos + Δangle/TAU * 1.8 */`, `velocity(t: f64) -> f64` (Δpos/Δt over the last 50 ms; 0 when only one sample).
  - `pub fn unwrap_angle(prev: f64, now: f64) -> f64`
  - `RecordWidget` stacks four layers:
    1. the grooves image (static);
    2. the label image rotated by `record_angle(snapshot.pos_secs)` (iced `image` rotation);
    3. the sheen (static);
    4. a canvas for the visualizer ring (Task 22).

    A press within the record radius starts a grab: with vinyl on it sends `Command::Grab(target)` on every move; with vinyl off it sends `Command::Seek(target)`. Release sends `Command::Release { velocity, resume: was_playing }`.

    Label images are cached per `(track, colourway)` and built off the UI thread with `Task::perform`. The cosmic-text `FontSystem` scans system fonts, which is slow, so create it once, lazily, on that background task and never on the launch path.

  Add `tiny-skia` and `cosmic-text` (the version iced 0.14 depends on) to `Cargo.toml`.

- [ ] **Step 1: Write the failing tests:**
  - `printed_label_quartz` (`render_printed("Không đáng · 不值得", Some("Mộng Phi Thuyền"), QuartzWhite, 256)`):
    - 256×256;
    - pixel (128, 128) is within 10 of #0A0A0A;
    - pixel (128, 40) (inside the label, between the ring and the text band) is within 6 of #F4F3EF;
    - at least 200 pixels in the top half are within 40 of #1A1C20.
  - `printed_label_crimson`: background within 6 of #A01E2F; at least 200 near-white pixels in the top half.
  - `record_angle_turn`: `record_angle(1.8)` ≈ 0 and `record_angle(0.9)` ≈ π.
  - `grab_full_turn_is_1_8s`: start(10.0, 0.0), move_to(TAU, …) → 11.8.
  - `unwrap_crosses_pi`.
  - `velocity_from_samples`: 0.9 s over 50 ms → 18.0 ± 0.5.
- [ ] **Step 2:** `cargo test --lib ui::label ui::record`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --lib ui::`. Expected: PASS. Visual check against `docs/mockups/3-quartz-and-library.html`: the printed Quartz label, the cover label, and the sheen staying put while the label turns.
- [ ] **Step 5: Commit:** `feat(ui): spinning record with printed and cover labels`

### Task 18: Now-playing screen, keyboard, engine wiring, resume

**Files:**
- Create: `src/ui/nowplaying.rs`, `src/ui/keys.rs`, `src/ui/pocket.rs` (only the `PocketScreen` enum for now; Task 19 fills it in)
- Modify: `src/ui/mod.rs`

**Interfaces:**
- Consumes: `Engine` (13), `Queue` (14), `Library` (5), `track_gain_db` (7), `config` (4), `RecordWidget` (17), `WheelWidget` (16)
- Produces:
  - `pub enum Action { Up, Down, Select, PlayPause, SeekBack5, SeekFwd5, Back, Search, ToggleExpand, VolUp, VolDown, Mute, Lyrics, AddToPlaylist }`
  - `pub fn key_action(key: &iced::keyboard::Key, mods: iced::keyboard::Modifiers, typing: bool) -> Option<Action>`, with the spec's map:
    - ↑ / k → Up; ↓ / j → Down;
    - Enter → Select; Space → PlayPause;
    - ← / → → SeekBack5 / SeekFwd5;
    - Esc / Backspace → Back; `/` → Search; Tab → ToggleExpand;
    - `+` / `=` → VolUp; `-` → VolDown;
    - `m` → Mute; `l` → Lyrics; `a` → AddToPlaylist.

    While `typing`, only Esc, Enter, ↑ and ↓ map.
  - `pub enum PocketScreen { NowPlaying, Menu, Folders, Folder(usize), Playlists, Playlist(usize), Settings }` in `src/ui/pocket.rs`.
  - `App` holds `engine: Engine`, `queue: Option<Queue>`, `library: Library`, `settings: Settings`, `resume: ResumeState`, `screen: PocketScreen`, `expanded: bool`, `volume: f32`.
- Behaviour:
  - A `window::frames()` subscription refreshes the snapshot while playing; when paused and nothing is animating, there is no redraw subscription.
  - Now-playing layout:
    - record 104 px, then title 13 px SemiBold and artist 11 px at 70 % (both with an ellipsis);
    - a 3 px progress bar in `accent`; clicking or dragging it sends `Seek`;
    - times at 9 px tabular, elapsed on the left and `-remaining` on the right;
    - a volume bar overlay for 1.2 s after any volume change.
  - ⏮ restarts the current song if the position is > 3 s, otherwise goes to the previous one. Holding ⏮ or ⏭ seeks ±5 s per repeat, accelerating to ±30 s after 2 s.
  - On `TrackStarted`, preload the next song with `SetNext(queue.peek_next())`. `LoadFailed(path)` marks the track unplayable (a `HashSet<usize>`), calls `queue.remove_unplayable`, and advances.
  - Leveling: `gain_db = track_gain_db(loudness)` when leveling is on and the track has been analysed, else 0.0, fixed at load time (spec: the gain never changes in the middle of a song).
  - Resume: on start, load `ResumeState`; if its track exists, `Load` it at `position_secs`, paused. Save the state when quitting and every 10 s while playing.
  - Library: show `cache::load` at once, rescan in a background `Task`, then run `analyse_missing`, saving the cache after each.
  - On first launch with an empty library, the screen says "No songs in ~/Music. Change the folder in Settings."

- [ ] **Step 1: Write the failing tests** (`keys`): each spec binding maps; with `typing = true`, `j` maps to nothing and Esc maps to Back.
- [ ] **Step 2:** `cargo test --lib ui::keys`. Expected: FAIL.
- [ ] **Step 3:** Implement `keys.rs`, `nowplaying.rs` and the wiring in `mod.rs`.
- [ ] **Step 4:** `cargo test --lib`. Expected: PASS. Manual check:
  - play a song from the resume state;
  - Space spins down and up;
  - grabbing the record scratches forwards and backwards;
  - a flick coasts back to normal speed;
  - the wheel changes the volume with ticks;
  - quit and relaunch resumes the position.
- [ ] **Step 5: Commit:** `feat(ui): now-playing screen, keys and engine wiring`

### Task 19: Pocket menu, pocket browsing, settings

**Files:**
- Modify: `src/ui/pocket.rs`
- Create: `src/ui/settings.rs`

**Interfaces:**
- Consumes: `App` state and `PocketScreen` (18), `Colourway::ALL` (4), `Settings`, `Repeat` (4), `Queue::set_repeat` / `set_shuffle` (14)
- Produces:
  - `pub fn menu_items() -> [&'static str; 5]` = `["Library", "Folders", "Playlists", "Shuffle all", "Settings"]`
  - `pub struct ListCursor { pub sel: usize, pub top: usize }` with `fn moved(self, delta: i32, len: usize, visible: usize) -> ListCursor` (clamped, keeps the selection visible)
- Behaviour:
  - ≡ (or Back) on now-playing opens the Menu; Back from the Menu returns to now-playing.
  - Lists on the 192×200 screen: rows 22 px, with the selection drawn as a full-width `accent` bar with white text.
  - Selecting a song plays it with that folder or playlist as the queue.
  - "Library" toggles the expanded view. "Shuffle all" queues every track shuffled.
  - Settings rows:
    - Colour (cycles through the 8 colourways with a live preview);
    - Music folder (shows the path; Select opens `xdg-desktop-portal` folder choosing via `rfd`, or as a fallback asks for the path in a text field);
    - Repeat (cycles Off → All → One) and Shuffle (toggle), saved in `ResumeState` and applied to the current queue;
    - Vinyl audio, Crackle, Click sounds, Leveling, Visualizer, Online lyrics (toggles);
    - Rescan.

    Changes save immediately and send `Command::Fx` where relevant.

- [ ] **Step 1: Write the failing tests:**
  - `cursor_clamps`
  - `cursor_scrolls_to_keep_visible` (len 30, visible 8, moving down 10 → sel 10, top 3)
  - `menu_items_exact`
- [ ] **Step 2:** `cargo test --lib ui::pocket`. Expected: FAIL.
- [ ] **Step 3:** Implement. If you add `rfd`, enable only its `xdg-portal` feature.
- [ ] **Step 4:** `cargo test --lib`. Expected: PASS. Visual check: browse the Folders → china list with the wheel; change the colour to Crimson and see the body, wheel and labels update.
- [ ] **Step 5: Commit:** `feat(ui): pocket menu, browsing and settings`

### Task 20: Expanded library screen and Hyprland IPC

**Files:**
- Create: `src/ui/library_view.rs`, `src/hypr.rs`

**Interfaces:**
- Consumes: `SearchIndex` (3), `ListCursor` (19), `expanded_window()` (15)
- Produces:
  - `hypr::available() -> bool` (`HYPRLAND_INSTANCE_SIGNATURE` is set)
  - `hypr::request(cmd: &str) -> io::Result<String>`: the Unix socket `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock`; write `cmd`, read to EOF
  - `hypr::own_address() -> Option<String>`: `request("j/clients")`, parse JSON, pick the entry whose `pid == std::process::id()`
  - `hypr::move_cmd(addr: &str, dx: i32, dy: i32) -> String`, returning exactly `dispatch hl.dsp.window.move({ x = <dx>, y = <dy>, window = "address:<addr>" })`
  - `hypr::resize_cmd(addr: &str, w: u32, h: u32) -> String`, returning exactly `dispatch hl.dsp.window.resize({ x = <w>, y = <h>, "exact", window = "address:<addr>" })`
  - `hypr::move_by(dx: i32, dy: i32) -> io::Result<()>` and `hypr::resize_exact(w: u32, h: u32) -> io::Result<()>`: look up `own_address()` and `request` the command; return `Ok(())` and do nothing when not on Hyprland
- Library screen (440×374, left of the pocket player):
  - a search field ("Search N songs") that filters on every keystroke;
  - a 112 px sidebar with "Folders" (name plus count, the selected one tinted) and "Playlists" (+ New playlist);
  - the song list (title 12 px Medium, artist 10.5 px at 60 %, duration on the right), drawn only for visible rows.

  The wheel and ↑ / ↓ move the selection; Enter plays. The track that is playing shows an 11 px spinning record. Unplayable tracks are drawn at 40 % with "Can't play".
- Expand and collapse:
  - set `expanded`, `window::resize` to `expanded_window()` or `pocket_window()`;
  - on Hyprland, also `move_by(-456, 0)` when expanding and `move_by(+456, 0)` when collapsing, so the pocket player stays where it is on screen;
  - a 10 × 60 px grip centred on the body's left edge toggles it too.

  On the first map on Hyprland, if the window isn't at `pocket_window()`, send `resize_cmd`: the user's `float-new-windows` rule forces 900×560.

- [ ] **Step 1: Write the failing tests:**
  - `move_cmd_exact` and `resize_cmd_exact` (the exact strings for addr `0xabc`, dx −456, w 272, h 454)
  - `own_address_parses_clients_json` (feed a fixture JSON string through an extracted `fn pick_own(json: &str, pid: u32) -> Option<String>`)
- [ ] **Step 2:** `cargo test --lib hypr`. Expected: FAIL.
- [ ] **Step 3:** Implement. First confirm by hand that `hyprctl dispatch 'hl.dsp.window.move({ x = -10, y = 0, window = "address:<addr>" })'` moves a window, since the strings must match what `hyprctl` sends.
- [ ] **Step 4:** `cargo test --lib`. Expected: PASS. Visual check against `docs/mockups/3-quartz-and-library.html` (option A); the pocket player must not jump by more than one frame when expanding.
- [ ] **Step 5: Commit:** `feat(ui): expanded library screen and hyprland window moves`

---

## Phase 4: Integrations

### Task 21: Playlists

**Files:**
- Create: `src/playlist.rs`
- Modify: `src/ui/library_view.rs`, `src/ui/pocket.rs`

**Interfaces:**
- Produces:
  - `pub struct Playlist { pub name: String, pub paths: Vec<PathBuf> }`
  - `pub fn list(dir: &Path) -> Vec<Playlist>` (sorted by name)
  - `pub fn save(dir: &Path, p: &Playlist) -> io::Result<()>`
  - `pub fn delete(dir: &Path, name: &str) -> io::Result<()>`
  - `pub fn rename(dir: &Path, old: &str, new: &str) -> io::Result<()>`
  - `pub fn file_name(name: &str) -> String`: replace `/` and NUL with `_`, then append `.m3u8`
- Format:
  - `#EXTM3U`, then for each entry `#EXTINF:<secs>,<artist> - <title>` and the absolute path;
  - reading skips `#` lines and resolves relative paths against the playlist's folder;
  - saving writes `.tmp` and renames.
- UI:
  - "+ New playlist" asks for a name inline.
  - `a` or right-click → "Add to playlist" opens a picker of playlists.
  - Inside a playlist: `Shift+↑/↓` reorders, Delete removes the entry, F2 renames, and `Shift+Delete` deletes the playlist after a confirm row ("Delete playlist? Enter to confirm").

- [ ] **Step 1: Write the failing tests:**
  - `roundtrip_unicode_names` (playlist "Nhạc đêm 夜" with 3 paths)
  - `relative_paths_resolved`
  - `missing_entries_kept_and_flagged` (Review Focus 1: `list` keeps paths that don't exist; the UI maps them to unplayable)
  - `rename_moves_file`
  - `slash_in_name_sanitised`
- [ ] **Step 2:** `cargo test --lib playlist`. Expected: FAIL.
- [ ] **Step 3:** Implement the module, then the UI actions.
- [ ] **Step 4:** `cargo test --lib`. Expected: PASS. Manual check: create a playlist, add 3 songs, reorder them, play it, restart, and it's still there.
- [ ] **Step 5: Commit:** `feat: m3u8 playlists`

### Task 22: Visualizer ring

**Files:**
- Create: `src/ui/vis.rs`
- Modify: `src/ui/record.rs` (draw the ring)

**Interfaces:**
- Consumes: `Engine.vis` (13)
- Produces: `pub struct Spectrum`, with `Spectrum::new(rate: u32)` and `fn update(&mut self, samples: &[f32]) -> &[f32; 48]`:
  - a 2048-point realfft with a Hann window over the latest 2048 samples;
  - 48 log-spaced bands from 40 Hz to 16 kHz;
  - each band's dB mapped from −60..0 to 0..1;
  - smoothing per update: `v = max(new, old * 0.85)`.
- Ring: 48 bars around the record, from radius 54 to 54 + 10·v, 2 px wide, in `accent` at 70 %. Hidden when the visualizer is off or nothing is playing.

- [ ] **Step 1: Write the failing tests:**
  - `sine_1k_peaks_in_its_band` (the max band contains 1 kHz)
  - `silence_is_low` (all < 0.05)
  - `decays` (after a tone stops, the band falls to ≤ 0.85× per update)
- [ ] **Step 2:** `cargo test --lib ui::vis`. Expected: FAIL.
- [ ] **Step 3:** Implement. The UI drains `engine.vis` each frame into a 2048-sample ring.
- [ ] **Step 4:** `cargo test --lib`. Expected: PASS. Visual check.
- [ ] **Step 5: Commit:** `feat(ui): spectrum ring around the record`

### Task 23: Lyrics

**Files:**
- Create: `src/lyrics/mod.rs`, `src/lyrics/lrclib.rs`
- Modify: `src/ui/nowplaying.rs`, `src/ui/library_view.rs`

**Interfaces:**
- Produces:
  - `pub struct Lyrics { pub lines: Vec<(f64, String)> }`
  - `pub fn parse_lrc(s: &str) -> Lyrics`:
    - handles `[mm:ss.xx]` and `[mm:ss]`, and several time tags on one line;
    - applies `[offset:±ms]`;
    - ignores other `[xx:...]` metadata tags and empty text lines;
    - sorts by time.
  - `impl Lyrics { pub fn line_at(&self, secs: f64) -> Option<usize> }`: the last line whose time ≤ secs.
  - `pub enum Found { Lyrics(Lyrics), None }`
  - `pub fn lookup(track_path: &Path, title: &str, artist: Option<&str>, duration: f64, cache_dir: &Path, online: bool, fetch: &dyn Fn(&str, Option<&str>, f64) -> anyhow::Result<Option<String>>) -> Found`. The chain:
    1. the sidecar `<stem>.lrc`;
    2. `cache_dir/lyrics/<cover_key-style hash>.lrc`;
    3. a `.none` marker, which means `None`;
    4. if online, `fetch`; save the result to the cache, or a `.none` marker when nothing is found.

    A fetch *error* is not cached, so it is retried next time.
  - `lrclib::fetch(title, artist, duration)`:
    - with an artist: `GET https://lrclib.net/api/get?track_name=…&artist_name=…&duration=<rounded secs>`. On 200, use `syncedLyrics` (null means `Ok(None)`); 404 means `Ok(None)`.
    - without an artist: `GET /api/search?track_name=…`, then the first result with |duration − d| ≤ 3 and a non-null `syncedLyrics`.
    - `User-Agent: spindle/0.1`, 5 s timeout, ureq.
- UI:
  - the current line at 10 px under the artist on now-playing;
  - `l` shows the full lyrics in the library screen, with the current line highlighted and auto-scrolled;
  - the lookup runs in a background `Task` when a track starts.

- [ ] **Step 1: Write the failing tests:**
  - `parse_multi_tags_and_offset`
  - `line_at_boundaries`
  - `sidecar_wins` (fetch never called)
  - `none_marker_prevents_fetch`
  - `fetch_error_not_cached`
  - `offline_never_fetches`

  These use a counting closure as `fetch`. No test touches the network.
- [ ] **Step 2:** `cargo test --lib lyrics`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --lib`. Expected: PASS. Manual check: a song with known synced lyrics shows them in time.
- [ ] **Step 5: Commit:** `feat: synced lyrics from lrc files and lrclib`

### Task 24: MPRIS

**Files:**
- Create: `src/mpris.rs`
- Modify: `src/ui/mod.rs`

**Interfaces:**
- Produces:
  - `pub struct MprisMeta { pub title: String, pub artist: Option<String>, pub art: Option<PathBuf>, pub length_secs: f64, pub track_id: u64 }`
  - `pub enum MprisCmd { PlayPause, Play, Pause, Next, Previous, Seek(f64 /*relative secs*/), SetPosition(f64) }`
  - `pub fn spawn(to_ui: crossbeam_channel::Sender<MprisCmd>) -> MprisHandle`: its own thread running mpris-server 0.11's `Player` on a local async executor; bus name `org.mpris.MediaPlayer2.spindle`, identity "Spindle", `desktop_entry` "spindle"
  - `impl MprisHandle { pub fn set_meta(&self, m: MprisMeta); pub fn set_playing(&self, playing: bool); pub fn set_position(&self, secs: f64) }`
- Notes:
  - `art` becomes `mpris:artUrl` = `file://` + the cached cover PNG.
  - The position is sent on every seek, and otherwise once per second.
  - A UI subscription drains `MprisCmd`.

- [ ] **Step 1: Write the failing test** `playerctl_sees_spindle` (`#[ignore]`; needs a session bus): spawn, `set_meta({title:"Sine A", ...})`, wait 300 ms, `playerctl -p spindle metadata title` prints `Sine A`, and `playerctl -p spindle pause` delivers `MprisCmd::Pause` within 500 ms.
- [ ] **Step 2:** `cargo test --lib mpris -- --ignored`. Expected: FAIL.
- [ ] **Step 3:** Implement and wire it up.
- [ ] **Step 4:** `cargo test --lib mpris -- --ignored`. Expected: PASS. Manual check: YukiShell's bar and lock screen show the song, and the media keys (playerctl binds) control it.
- [ ] **Step 5: Commit:** `feat: mpris player for yukishell and media keys`

### Task 25: Perf report, README, window rule, final check

**Files:**
- Create: `src/perf.rs`, `README.md`
- Modify: `src/main.rs` (`--perf <secs>`)

**Interfaces:**
- Consumes: `Snapshot` (13), the UI frame timings
- Produces: `spindle --perf 30` runs the normal UI and prints one line after 30 s:

  `launch <ms> · fps <n> · frame worst <ms> · callback worst <µs> (<% of period>) · late <n> · starved <n> · rss <MB>`

  Launch time runs from `main()` to the first `view()`. RSS comes from `/proc/self/statm`.

- [ ] **Step 1:** Implement `perf.rs` with a unit test `format_line` on fixed numbers (exact string).
- [ ] **Step 2:** `cargo test --lib perf`. Expected: PASS.
- [ ] **Step 3:** Measure every budget from Global Constraints:
  - a 30 s perf run while playing a china song and scrolling, scrubbing and expanding;
  - a 60 s run on a `Nhạc của Ron` mix (RSS < 150 MB).

  Record the numbers in `docs/spike-results.md`. **Report any missed budget to the user** with the numbers. Don't relax a budget.
- [ ] **Step 4:** Write `README.md`:
  - what Spindle is;
  - build with `cargo build --release`, install to `~/.local/bin`;
  - a `.desktop` file (`Name=Spindle`, `Exec=spindle`, `StartupWMClass=spindle`);
  - the keys;
  - where the files live;
  - the Hyprland Lua rule to add (`hl.window_rule({ name = "spindle", match = { class = "^(spindle)$" }, float = true, size = "272 454" })`, plus whatever turns off border, shadow and rounding for that class in Hyprland 0.57; verify each property name against the user's `rules.lua` style before writing it);
  - the LRCLIB privacy note;
  - the font license.
- [ ] **Step 5:** Ask the user before adding the rule to `~/hypr-yukishell/hypr/scripts/rules.lua`. It's their dotfiles repo.
- [ ] **Step 6:** Final visual check: screenshots of pocket, expanded, Crimson, and a no-cover vs cover song, side by side with `docs/mockups/`. Show them to the user.
- [ ] **Step 7: Commit:** `docs: readme, perf report and measured budgets`
