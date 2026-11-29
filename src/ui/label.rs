//! The record's pictures, rendered once into RGBA images: printed and cover labels, the grooves and the sheen.
use crate::palette::Palette;
use cosmic_text::{Attrs, Buffer, Command, Family, FontSystem, LayoutGlyph, Metrics, Shaping, SwashCache, Weight};
use image::{Rgba, RgbaImage};
use std::f32::consts::{PI, TAU};
use std::sync::{Mutex, MutexGuard, OnceLock};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// Label geometry is in units of a label 100 wide, as in the mockup's SVG.
const RING_R: f32 = 37.0;
const RING_SIZE: f32 = 11.0;
const SPACING: f32 = 0.6;
/// The ring title may fill 92 % of its circle; longer titles are cut with "…".
pub const RING_MAX: f32 = 0.92 * TAU * RING_R;
const ARTIST_MAX: f32 = 50.0;
const HOLE_R: f32 = 4.0;

struct Fonts {
    system: FontSystem,
    cache: SwashCache,
}

/// Scanning the system fonts is slow, so it happens once, on first use, off the UI thread (labels are built in tasks).
fn fonts() -> MutexGuard<'static, Fonts> {
    static FONTS: OnceLock<Mutex<Fonts>> = OnceLock::new();
    let fonts = FONTS.get_or_init(|| {
        let mut system = FontSystem::new();
        for bytes in super::FONTS {
            system.db_mut().load_font_data(bytes.to_vec());
        }
        Mutex::new(Fonts { system, cache: SwashCache::new() })
    });
    fonts.lock().unwrap_or_else(|e| e.into_inner())
}

fn shape(fonts: &mut Fonts, text: &str, size: f32, weight: Weight) -> Vec<LayoutGlyph> {
    let fs = &mut fonts.system;
    let mut b = Buffer::new(fs, Metrics::new(size, size * 1.2));
    b.set_size(fs, None, None);
    b.set_text(fs, text, &Attrs::new().family(Family::Name(super::FAMILY)).weight(weight), Shaping::Advanced, None);
    b.shape_until_scroll(fs, false);
    b.layout_runs().flat_map(|run| run.glyphs.iter().cloned()).collect()
}

/// Width of a shaped line with `spacing` after every glyph, as SVG's letter-spacing does.
fn width(glyphs: &[LayoutGlyph], spacing: f32) -> f32 {
    glyphs.last().map_or(0.0, |g| g.x + g.w) + spacing * glyphs.len() as f32
}

/// The longest start of `text` (plus "…" when cut) whose shaped width fits in `max`.
fn fit(fonts: &mut Fonts, text: &str, size: f32, weight: Weight, spacing: f32, max: f32) -> (Vec<LayoutGlyph>, String) {
    let full = shape(fonts, text, size, weight);
    if width(&full, spacing) <= max {
        return (full, text.to_string());
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).skip(1).collect();
    let cut = |end: usize| format!("{}…", text[..end].trim_end());
    // binary search for the most characters that still fit
    let (mut lo, mut hi) = (0, ends.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if width(&shape(fonts, &cut(ends[mid - 1]), size, weight), spacing) <= max { lo = mid } else { hi = mid - 1 }
    }
    let s = if lo == 0 { "…".to_string() } else { cut(ends[lo - 1]) };
    (shape(fonts, &s, size, weight), s)
}

/// The text set around the label: the title in capitals and " ·", or cut with "…". Returns it and its width.
pub fn ring_text(title: &str, size: f32) -> (String, f32) {
    let f = &mut fonts();
    let (glyphs, s) = fit(f, &format!("{} ·", title.to_uppercase()), size, Weight::BOLD, SPACING, RING_MAX);
    (s, width(&glyphs, SPACING))
}

/// `text` cut with "…" to fit `max` px at `size` and `weight` (400 regular … 700 bold), for one-line UI text.
pub fn fit_line(text: &str, size: f32, weight: u16, max: f32) -> String {
    fit(&mut fonts(), text, size, Weight(weight), 0.0, max).1
}

/// Fills each glyph's outline, placed by `place(glyph's pen x, its advance)`. Outlines are y-up; paths are y-down.
fn draw_glyphs(pm: &mut Pixmap, fonts: &mut Fonts, glyphs: &[LayoutGlyph], spacing: f32, paint: &Paint, place: impl Fn(f32, f32) -> Transform) {
    for (i, g) in glyphs.iter().enumerate() {
        let key = g.physical((-g.x, -g.y), 1.0).cache_key; // at the origin: no subpixel shift in the outline
        let Some(cmds) = fonts.cache.get_outline_commands(&mut fonts.system, key) else { continue };
        let mut pb = PathBuilder::new();
        for c in cmds {
            match *c {
                Command::MoveTo(p) => pb.move_to(p.x, -p.y),
                Command::LineTo(p) => pb.line_to(p.x, -p.y),
                Command::QuadTo(a, p) => pb.quad_to(a.x, -a.y, p.x, -p.y),
                Command::CurveTo(a, b, p) => pb.cubic_to(a.x, -a.y, b.x, -b.y, p.x, -p.y),
                Command::Close => pb.close(),
            }
        }
        if let Some(path) = pb.finish() {
            pm.fill_path(&path, paint, FillRule::Winding, place(g.x + spacing * i as f32, g.w), None);
        }
    }
}

fn paint(c: iced::Color, alpha: f32) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(tiny_skia::Color::from_rgba(c.r, c.g, c.b, c.a * alpha).unwrap_or(tiny_skia::Color::BLACK));
    p.anti_alias = true;
    p
}

/// A label printed for a song without a cover: the title around the rim over the top, a thin inner ring, the artist
/// in the middle and the spindle hole, in the colourway's label colours.
pub fn render_printed(title: &str, artist: Option<&str>, pal: &Palette, px: u32) -> RgbaImage {
    let mut pm = Pixmap::new(px, px).expect("label size");
    let unit = Transform::from_scale(px as f32 / 100.0, px as f32 / 100.0);
    let circle = |r: f32| PathBuilder::from_circle(50.0, 50.0, r).expect("circle");
    pm.fill_path(&circle(50.0), &paint(pal.label, 1.0), FillRule::Winding, unit, None);
    pm.stroke_path(&circle(30.0), &paint(pal.label_ink, 0.3), &Stroke { width: 0.8, ..Stroke::default() }, unit, None);
    if title.is_empty() && artist.is_none_or(str::is_empty) {
        // a blank label (nothing loaded) never waits for the font scan
        pm.fill_path(&circle(HOLE_R), &paint(iced::Color::from_rgb8(0x0A, 0x0A, 0x0A), 1.0), FillRule::Winding, unit, None);
        return into_image(&pm);
    }
    let f = &mut fonts();
    let (title, _) = fit(f, &format!("{} ·", title.to_uppercase()), RING_SIZE, Weight::BOLD, SPACING, RING_MAX);
    // along a circle of r 37 from 180° (the left), clockwise over the top, each glyph upright to the rim
    draw_glyphs(&mut pm, f, &title, SPACING, &paint(pal.label_ink, 1.0), |x, w| {
        let a = PI + (x + w / 2.0) / RING_R;
        let (n, t) = ((a.cos(), a.sin()), (-a.sin(), a.cos())); // outward, and the way the text runs
        let at = (50.0 + RING_R * n.0 - w / 2.0 * t.0, 50.0 + RING_R * n.1 - w / 2.0 * t.1);
        unit.pre_concat(Transform::from_row(t.0, t.1, -n.0, -n.1, at.0, at.1))
    });
    if let Some(artist) = artist.filter(|a| !a.is_empty()) {
        let (glyphs, _) = fit(f, artist, 7.5, Weight::NORMAL, 0.0, ARTIST_MAX);
        let left = 50.0 - width(&glyphs, 0.0) / 2.0;
        draw_glyphs(&mut pm, f, &glyphs, 0.0, &paint(pal.label_ink, 0.75), |x, _| unit.pre_translate(left + x, 66.0));
    }
    pm.fill_path(&circle(HOLE_R), &paint(iced::Color::from_rgb8(0x0A, 0x0A, 0x0A), 1.0), FillRule::Winding, unit, None);
    into_image(&pm)
}

fn into_image(pm: &Pixmap) -> RgbaImage {
    let bytes = pm.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    });
    RgbaImage::from_raw(pm.width(), pm.height(), bytes.collect()).expect("pixmap size")
}

/// Fills a round image px wide from `colour(distance from centre in px, angle clockwise from up)`, with an antialiased rim.
fn disc(px: u32, colour: impl Fn(f32, f32) -> Rgba<u8>) -> RgbaImage {
    let r = px as f32 / 2.0;
    RgbaImage::from_fn(px, px, |x, y| {
        let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
        let d = dx.hypot(dy);
        let mut c = colour(d, dx.atan2(-dy).rem_euclid(TAU));
        c[3] = (c[3] as f32 * (r - d + 0.5).clamp(0.0, 1.0)).round() as u8;
        c
    })
}

/// A song's cover as its label: cut round, with the spindle hole.
pub fn render_cover(cover: &RgbaImage, px: u32) -> RgbaImage {
    let img = image::imageops::resize(cover, px, px, image::imageops::FilterType::Triangle);
    let hole = HOLE_R / 100.0 * px as f32;
    let r = px as f32 / 2.0;
    RgbaImage::from_fn(px, px, |x, y| {
        let d = (x as f32 + 0.5 - r).hypot(y as f32 + 0.5 - r);
        let mut c = *img.get_pixel(x, y);
        let k = (hole - d + 0.5).clamp(0.0, 1.0); // inside the hole
        for i in 0..3 {
            c[i] = (c[i] as f32 * (1.0 - k) + 10.0 * k).round() as u8;
        }
        c[3] = (c[3] as f32 * (r - d + 0.5).clamp(0.0, 1.0)).round() as u8;
        c
    })
}

/// The vinyl: rings alternating #121212 and #222222 every logical pixel of the 104 px record.
pub fn render_grooves(px: u32) -> RgbaImage {
    let ring = px as f32 / super::geometry::RECORD;
    disc(px, |d, _| if (d / ring) as u32 % 2 == 0 { Rgba([0x12, 0x12, 0x12, 255]) } else { Rgba([0x22, 0x22, 0x22, 255]) })
}

/// The fixed light on the record: the mockup's conic gradient from 20°, white at 16 % around 13 % of the turn and
/// at 12 % around 63 %.
pub fn render_sheen(px: u32) -> RgbaImage {
    const STOPS: [(f32, f32); 8] = [(0.0, 0.0), (0.08, 0.0), (0.13, 0.16), (0.19, 0.0), (0.58, 0.0), (0.63, 0.12), (0.69, 0.0), (1.0, 0.0)];
    disc(px, |_, a| {
        let f = (a / TAU - 20.0 / 360.0).rem_euclid(1.0);
        let i = STOPS.iter().rposition(|s| s.0 <= f).unwrap_or(0).min(STOPS.len() - 2);
        let ((f0, a0), (f1, a1)) = (STOPS[i], STOPS[i + 1]);
        let alpha = a0 + (a1 - a0) * (f - f0) / (f1 - f0);
        Rgba([255, 255, 255, (alpha * 255.0).round() as u8])
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Colourway;

    fn near(p: &image::Rgba<u8>, hex: u32, tol: i32) -> bool {
        let want = [(hex >> 16) as i32 & 255, (hex >> 8) as i32 & 255, hex as i32 & 255];
        (0..3).all(|i| (p[i] as i32 - want[i]).abs() <= tol)
    }

    fn top_half(img: &RgbaImage, f: impl Fn(&image::Rgba<u8>) -> bool) -> usize {
        img.enumerate_pixels().filter(|(_, y, p)| *y < img.height() / 2 && p[3] == 255 && f(p)).count()
    }

    #[test]
    fn printed_label_quartz() {
        let img = render_printed("Không đáng · 不值得", Some("Mộng Phi Thuyền"), &Colourway::QuartzWhite.palette(), 256);
        assert_eq!(img.dimensions(), (256, 256));
        assert!(near(img.get_pixel(128, 128), 0x0A0A0A, 10), "spindle hole");
        assert!(near(img.get_pixel(128, 40), 0xF4F3EF, 6), "label between ring and text: {:?}", img.get_pixel(128, 40));
        let ink = top_half(&img, |p| near(p, 0x1A1C20, 40));
        assert!(ink >= 200, "title ink pixels: {ink}");
    }

    #[test]
    fn printed_label_crimson() {
        let img = render_printed("Không đáng · 不值得", Some("Mộng Phi Thuyền"), &Colourway::CrimsonRed.palette(), 256);
        assert!(near(img.get_pixel(128, 40), 0xA01E2F, 6), "{:?}", img.get_pixel(128, 40));
        let ink = top_half(&img, |p| p[0] > 230 && p[1] > 230 && p[2] > 230);
        assert!(ink >= 200, "white title pixels: {ink}");
    }

    #[test]
    fn long_titles_are_cut_with_an_ellipsis() {
        let (fits, _) = ring_text("Không đáng · 不值得", 11.0);
        assert!(!fits.contains('…'));
        let (cut, width) = ring_text(&"Nonstop Việt Mix ".repeat(8), 11.0);
        assert!(cut.ends_with('…'), "{cut}");
        assert!(width <= RING_MAX, "{width}");
    }

    #[test]
    fn cover_label_is_round_with_a_hole() {
        let cover = RgbaImage::from_pixel(300, 300, image::Rgba([0, 90, 200, 255]));
        let img = render_cover(&cover, 100);
        assert_eq!(img.get_pixel(2, 2)[3], 0, "outside the circle is clear");
        assert!(near(img.get_pixel(50, 20), 0x005AC8, 2));
        assert!(near(img.get_pixel(50, 50), 0x0A0A0A, 2));
    }

    #[test]
    fn grooves_alternate_and_sheen_is_fixed_light() {
        let g = render_grooves(104);
        let (a, b) = (g.get_pixel(52 + 30, 52), g.get_pixel(52 + 31, 52));
        assert!(near(a, 0x121212, 0) && near(b, 0x222222, 0) || near(a, 0x222222, 0) && near(b, 0x121212, 0), "{a:?} {b:?}");
        assert_eq!(g.get_pixel(0, 0)[3], 0);
        let s = render_sheen(104);
        let alpha = |deg: f32| {
            let a = (deg - 90.0).to_radians(); // degrees clockwise from straight up
            s.get_pixel((52.0 + 40.0 * a.cos()) as u32, (52.0 + 40.0 * a.sin()) as u32)[3]
        };
        assert!(alpha(20.0 + 0.13 * 360.0) > 35, "the bright band near 67°");
        assert_eq!(alpha(20.0 + 0.40 * 360.0), 0);
    }
}
