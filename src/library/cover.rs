//! Cover art: embedded pictures or a cover image in the song's folder, cut to a 256 px square PNG in the cache.
use crate::config::write_atomic;
use image::{ImageFormat, imageops::FilterType};
use lofty::picture::PictureType;
use lofty::prelude::*;
use std::io::Cursor;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Folder pictures, in order of preference, matched ignoring case.
const FOLDER_PICTURES: [&str; 3] = ["cover.jpg", "folder.jpg", "front.jpg"];
pub const SIZE: u32 = 256;

/// 16 hex characters: a 64-bit FNV-1a of the path's bytes and the mtime, so an edited file gets a new cover.
pub fn cover_key(path: &Path, mtime: i64) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in path.as_os_str().as_bytes().iter().chain(&mtime.to_le_bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// Writes `covers_dir/<key>.png` from the embedded picture (the front cover if marked) or, failing that, a folder
/// picture. None when there is no picture or it can't be decoded.
pub fn extract(track_path: &Path, covers_dir: &Path, key: &str) -> Option<PathBuf> {
    let bytes = embedded(track_path).or_else(|| folder_picture(track_path))?;
    let img = image::load_from_memory(&bytes).ok()?;
    let side = img.width().min(img.height());
    let square = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    let mut png = Vec::new();
    square.resize_exact(SIZE, SIZE, FilterType::Lanczos3).write_to(&mut Cursor::new(&mut png), ImageFormat::Png).ok()?;
    let out = covers_dir.join(format!("{key}.png"));
    write_atomic(&out, &png).ok()?;
    Some(out)
}

fn embedded(path: &Path) -> Option<Vec<u8>> {
    let file = lofty::probe::Probe::open(path).ok()?.guess_file_type().ok()?.read().ok()?;
    let pictures: Vec<_> = file.tags().iter().flat_map(|t| t.pictures()).collect();
    let front = pictures.iter().find(|p| p.pic_type() == PictureType::CoverFront).or(pictures.first())?;
    Some(front.data().to_vec())
}

fn folder_picture(track: &Path) -> Option<Vec<u8>> {
    let files: Vec<(String, PathBuf)> = std::fs::read_dir(track.parent()?)
        .ok()?
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().to_lowercase(), e.path()))
        .collect();
    FOLDER_PICTURES.iter().find_map(|want| files.iter().find(|(name, _)| name == want)).and_then(|(_, p)| std::fs::read(p).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
    }

    fn tmp(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("spindle-cover-{name}"));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn centre(png: &Path) -> [u8; 3] {
        let img = image::open(png).unwrap().to_rgb8();
        assert_eq!(img.dimensions(), (256, 256));
        img.get_pixel(128, 128).0
    }

    fn near(a: [u8; 3], b: [u8; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 8)
    }

    #[test]
    fn cover_key_is_16_hex_and_follows_mtime() {
        let a = cover_key(Path::new("/m/a.mp3"), 1);
        assert_eq!(a.len(), 16);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(a, cover_key(Path::new("/m/a.mp3"), 1));
        assert_ne!(a, cover_key(Path::new("/m/a.mp3"), 2));
        assert_ne!(a, cover_key(Path::new("/m/b.mp3"), 1));
    }

    #[test]
    fn embedded_cover_extracted() {
        let covers = tmp("embedded");
        let png = extract(&fixture("cover.mp3"), &covers, "k").unwrap();
        assert_eq!(png, covers.join("k.png"));
        assert!(near(centre(&png), [0xFF, 0, 0]), "{:?}", centre(&png));
    }

    #[test]
    fn folder_cover_fallback() {
        let dir = tmp("folder");
        fs::copy(fixture("sine440_2s.mp3"), dir.join("song.mp3")).unwrap();
        // a wide blue picture named in capitals: matched ignoring case, cropped to a square
        let blue = image::RgbImage::from_pixel(160, 90, image::Rgb([0, 0, 255]));
        blue.save_with_format(dir.join("Folder.JPG"), image::ImageFormat::Jpeg).unwrap();
        let png = extract(&dir.join("song.mp3"), &dir.join("covers"), "k").unwrap();
        assert!(near(centre(&png), [0, 0, 255]), "{:?}", centre(&png));
    }

    #[test]
    fn no_cover_none() {
        let dir = tmp("none");
        fs::copy(fixture("tagless.wav"), dir.join("tagless.wav")).unwrap();
        assert_eq!(extract(&dir.join("tagless.wav"), &dir.join("covers"), "k"), None);
        assert!(!dir.join("covers/k.png").exists());
    }
}
