//! The picture on the pocket's face (Settings › Picture): choosing it, and the knobs that place it.
//! Selecting a knob gives it the wheel (and ↑/↓/←/→) until Enter, the centre button, ≡ or Esc lets go.
use super::keys::Action;
use super::{App, Message};
use crate::config::Picture;
use iced::widget::image::Handle;
use iced::{Point, Rectangle, Size, Task, Vector};
use image::ImageDecoder;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A picture is kept at most this many pixels on its long side.
const MAX_PX: u32 = 1600;
/// The Picture screen's rows when there is a picture: choose, type, the four knobs, remove.
pub const ROWS: usize = 7;
const ZOOM: usize = 2;
const TILT: usize = 3;
const ACROSS: usize = 4;
const UP_DOWN: usize = 5;
const REMOVE: usize = 6;

/// A picture read and made small enough to keep.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub handle: Handle,
    pub size: Size,
}

/// Reads a picture file, turned the way its camera meant, at most MAX_PX on its long side.
pub fn load(path: &Path) -> Result<Loaded, String> {
    let fail = |e: image::ImageError| format!("{}: {e}", path.display());
    let mut decoder = image::ImageReader::open(path)
        .map_err(|e| fail(e.into()))?
        .with_guessed_format()
        .map_err(|e| fail(e.into()))?
        .into_decoder()
        .map_err(fail)?;
    let turn = decoder.orientation().map_err(fail)?;
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(fail)?;
    img.apply_orientation(turn);
    let img = if img.width().max(img.height()) > MAX_PX { img.thumbnail(MAX_PX, MAX_PX) } else { img }.into_rgba8();
    let (w, h) = img.dimensions();
    Ok(Loaded { handle: Handle::from_rgba(w, h, img.into_raw()), size: Size::new(w as f32, h as f32) })
}

/// Reads the picture in the background.
pub(super) fn load_task(path: PathBuf) -> Task<Message> {
    Task::perform(
        async move {
            let loaded = load(&path);
            (path, loaded)
        },
        |(p, l)| Message::PictureLoaded(p, l),
    )
}

/// Where the picture is drawn, before it is turned `tilt` about its centre, so that it covers `face`.
pub fn placement(size: Size, face: Rectangle, p: &Picture) -> Rectangle {
    let (sin, cos) = (p.tilt as f32).to_radians().sin_cos();
    // the face's outline as the turned picture sees it
    let need = Size::new(face.width * cos.abs() + face.height * sin.abs(), face.width * sin.abs() + face.height * cos.abs());
    let scale = (need.width / size.width).max(need.height / size.height) * p.zoom as f32 / 100.0;
    let drawn = Size::new(size.width * scale, size.height * scale);
    // the room left each way along the picture's own sides, and the knobs' share of it (50 centres it)
    let dx = (drawn.width - need.width) / 2.0 * (1.0 - p.x as f32 / 50.0);
    let dy = (drawn.height - need.height) / 2.0 * (1.0 - p.y as f32 / 50.0);
    let centre = face.center() + Vector::new(dx * cos - dy * sin, dx * sin + dy * cos);
    Rectangle::new(Point::new(centre.x - drawn.width / 2.0, centre.y - drawn.height / 2.0), drawn)
}

/// Opens the desktop's file chooser for a picture (xdg-desktop-portal).
fn pick() -> Task<Message> {
    Task::perform(
        async {
            let asked = Instant::now();
            let picked = rfd::AsyncFileDialog::new()
                .set_title("Choose a picture")
                .add_filter("Pictures", &["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff"])
                .pick_file()
                .await
                .map(|h| h.path().to_path_buf());
            // shortcut: as for folders, a None within half a second means no chooser could open
            (picked, asked.elapsed() < Duration::from_millis(500))
        },
        |(p, quick)| Message::PicturePicked(p, quick),
    )
}

impl App {
    /// The Picture screen's rows: what each says, and its value.
    pub(super) fn picture_row(&self, i: usize) -> (&'static str, String) {
        let knob = |v: String| if self.adjusting && self.cursor().sel == i { format!("‹ {v} ›") } else { v };
        match (i, self.settings.picture.as_ref()) {
            (0, _) if self.picture_failed => ("Choose a picture", "Can't open it".into()),
            (0, p) => ("Choose a picture", p.map(|p| file_name(&p.path)).unwrap_or_default()),
            (1, _) => ("Type a path", String::new()),
            (ZOOM, Some(p)) => ("Zoom", knob(format!("{}%", p.zoom))),
            (TILT, Some(p)) => ("Tilt", knob(format!("{}°", p.tilt))),
            (ACROSS, Some(p)) => ("Left–right", knob(format!("{}%", p.x))),
            (UP_DOWN, Some(p)) => ("Up–down", knob(format!("{}%", p.y))),
            _ => ("Remove picture", String::new()),
        }
    }

    /// Select on the Picture screen.
    pub(super) fn select_picture_row(&mut self, sel: usize) -> Task<Message> {
        match sel {
            0 => pick(),
            1 => self.type_path(),
            REMOVE => {
                self.settings.picture = None;
                self.skin = None;
                self.picture_failed = false;
                self.save_settings();
                self.move_cursor(0); // the list is shorter now
                Task::none()
            }
            // a second click on the knob lets go of it
            _ => {
                self.adjusting = !self.adjusting;
                Task::none()
            }
        }
    }

    /// Takes a picture someone chose: read it, then show it.
    pub(super) fn use_picture(&mut self, path: PathBuf) -> Task<Message> {
        self.picture_failed = false;
        load_task(path)
    }

    /// A picture was read (or couldn't be). A new one starts centred, as it is.
    pub(super) fn picture_loaded(&mut self, path: PathBuf, loaded: Result<Loaded, String>) {
        match loaded {
            Ok(l) => {
                // shortcut: a picture removed while it was still being read comes back; reading takes well under a second
                if self.settings.picture.as_ref().map(|p| &p.path) != Some(&path) {
                    self.settings.picture = Some(Picture { path, ..Picture::default() });
                    self.save_settings();
                }
                self.skin = Some(l);
                self.picture_failed = false;
            }
            Err(e) => {
                eprintln!("spindle: can't open the picture {e}");
                self.picture_failed = true;
            }
        }
    }

    /// Turns the knob that has the wheel by `n` steps, and saves it.
    pub(super) fn nudge(&mut self, n: i32) {
        let sel = self.cursor().sel;
        let Some(p) = self.settings.picture.as_mut() else { return };
        match sel {
            ZOOM => p.zoom = (p.zoom as i32 + 2 * n).clamp(100, 400) as u16,
            TILT => p.tilt = (p.tilt as i32 + n).clamp(-180, 180) as i16,
            ACROSS => p.x = (p.x as i32 + n).clamp(0, 100) as u8,
            UP_DOWN => p.y = (p.y as i32 + n).clamp(0, 100) as u8,
            _ => return,
        }
        self.save_settings();
    }

    /// A key while a knob has the wheel: Some(what it did), or None when the key works as usual.
    pub(super) fn adjust_key(&mut self, a: Action) -> Option<Task<Message>> {
        if !self.adjusting {
            return None;
        }
        let up = if self.cursor().sel == UP_DOWN { -1 } else { 1 }; // on Up–down, ↑ shows more of the top
        match a {
            Action::Up => self.nudge(up),
            Action::Down => self.nudge(-up),
            Action::SeekFwd5 => self.nudge(1),
            Action::SeekBack5 => self.nudge(-1),
            Action::Select | Action::Back => self.adjusting = false,
            Action::PlayPause | Action::VolUp | Action::VolDown | Action::Mute => return None,
            _ => {}
        }
        Some(Task::none())
    }

    pub(super) fn picture_rows(&self) -> usize {
        if self.settings.picture.is_some() { ROWS } else { 2 }
    }

    /// Where the body draws the picture: the image, where it goes on the pocket's face, and its tilt in degrees.
    pub(super) fn skin_placed(&self) -> Option<(Handle, Rectangle, f32)> {
        let (s, p) = (self.skin.as_ref()?, self.settings.picture.as_ref()?);
        Some((s.handle.clone(), placement(s.size, super::geometry::body(0.0), p), p.tilt as f32))
    }
}

/// A picture's file name, cut to fit a row.
pub fn file_name(path: &Path) -> String {
    super::settings::tail(&path.file_name().unwrap_or_default().to_string_lossy(), 14)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Picture;
    use iced::{Point, Rectangle, Size};

    fn face() -> Rectangle {
        Rectangle::new(Point::ORIGIN, Size::new(224.0, 406.0))
    }

    /// Whether `p` lies in the image drawn in `bounds` turned `tilt` degrees about its centre.
    fn inside(p: Point, bounds: Rectangle, tilt: f32) -> bool {
        let c = bounds.center();
        let (s, co) = (-tilt.to_radians()).sin_cos();
        let (dx, dy) = (p.x - c.x, p.y - c.y);
        let (x, y) = (dx * co - dy * s, dx * s + dy * co);
        x.abs() <= bounds.width / 2.0 + 0.01 && y.abs() <= bounds.height / 2.0 + 0.01
    }

    #[test]
    fn the_picture_always_covers_the_face() {
        let f = face();
        let corners = [Point::new(f.x, f.y), Point::new(f.x + f.width, f.y), Point::new(f.x, f.y + f.height), Point::new(f.x + f.width, f.y + f.height)];
        for size in [Size::new(1000.0, 500.0), Size::new(300.0, 900.0), Size::new(224.0, 406.0)] {
            for zoom in [100, 250] {
                for tilt in [-180, -37, 0, 15, 90, 180] {
                    for (x, y) in [(0, 0), (50, 50), (100, 30), (20, 100)] {
                        let p = Picture { zoom, tilt, x, y, ..Picture::default() };
                        let b = placement(size, f, &p);
                        assert!((b.width / b.height - size.width / size.height).abs() < 1e-3, "keeps its shape");
                        assert!(corners.iter().all(|&c| inside(c, b, tilt as f32)), "{size:?} {p:?}: {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_ends_of_the_knobs_line_up_with_the_face() {
        let (f, wide) = (face(), Size::new(1000.0, 500.0));
        let at = |x, y| placement(wide, f, &Picture { x, y, ..Picture::default() });
        assert_eq!((at(0, 50).x, at(0, 50).height), (0.0, 406.0), "0%: its left edge on the face's, as tall as the face");
        assert!((at(100, 50).x + at(100, 50).width - f.width).abs() < 1e-3, "100%: its right edge on the face's");
        assert!((at(50, 50).center().x - f.center().x).abs() < 1e-3, "50%: centred");
        assert_eq!(at(50, 0), at(50, 100), "no room up or down: y does nothing");
        let tall = placement(wide, f, &Picture { zoom: 200, y: 0, ..Picture::default() });
        assert_eq!(tall.y, 0.0, "zoomed in, 0% shows its top");
    }

    #[test]
    fn a_big_picture_is_made_smaller_and_anything_else_is_refused() {
        let dir = std::env::temp_dir().join("spindle-picture-load");
        std::fs::create_dir_all(&dir).unwrap();
        let (big, text) = (dir.join("big.png"), dir.join("notes.png"));
        image::RgbaImage::new(2400, 1200).save(&big).unwrap();
        std::fs::write(&text, "not a picture").unwrap();
        let l = load(&big).unwrap();
        assert_eq!(l.size, Size::new(1600.0, 800.0), "kept under 1600 px, same shape");
        assert!(load(&text).is_err());
        assert!(load(&dir.join("gone.png")).is_err());
    }
}
