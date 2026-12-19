//! Golden image comparison for scripts (`{"assert": {"golden": "x.png", "pane": "viewport"}}`).
//!
//! The frame image (or the part a pane covers) is compared with a PNG: the images must have the
//! same size, and at most `max_differ` of the pixels may differ by more than `tolerance` in a
//! colour channel (defaults: [`DEFAULT_TOLERANCE`], [`DEFAULT_MAX_DIFFER`], the values of A7's
//! viewport goldens). With [`BLESS_ENV`] set the image is written as the golden instead. When a
//! comparison fails, the image is written next to the run's other artefacts as
//! `<golden name>.actual.png`.

use std::path::{Path, PathBuf};

use egui::{Color32, ColorImage, Rect};

/// Set (to anything but empty or `0`) to write the goldens instead of comparing.
pub const BLESS_ENV: &str = "TERRANE_BLESS";
/// Default channel tolerance.
pub const DEFAULT_TOLERANCE: u8 = 12;
/// Default share of pixels that may differ by more than the tolerance.
pub const DEFAULT_MAX_DIFFER: f64 = 0.01;

/// Whether [`BLESS_ENV`] asks for writing goldens.
pub fn bless_requested() -> bool {
    std::env::var(BLESS_ENV).is_ok_and(|v| !v.is_empty() && v != "0")
}

/// The part of `img` under `rect` (points; `ppp` physical pixels per point), clipped to the
/// image. `None` when nothing of it is inside the image.
pub fn crop(img: &ColorImage, rect: Rect, ppp: f32) -> Option<ColorImage> {
    let [w, h] = img.resolution();
    let x0 = ((rect.min.x * ppp).round().max(0.0) as usize).min(w);
    let y0 = ((rect.min.y * ppp).round().max(0.0) as usize).min(h);
    let x1 = ((rect.max.x * ppp).round().max(0.0) as usize).min(w);
    let y1 = ((rect.max.y * ppp).round().max(0.0) as usize).min(h);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut px = Vec::with_capacity((x1 - x0) * (y1 - y0));
    for y in y0..y1 {
        px.extend_from_slice(&img.pixels()[y * w + x0..y * w + x1]);
    }
    Some(ColorImage::new([x1 - x0, y1 - y0], px))
}

/// Read a PNG (any 8- or 16-bit colour type) as an image.
pub fn read_png(path: &Path) -> Result<ColorImage, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut dec = png::Decoder::new(std::io::BufReader::new(file));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec
        .read_info()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| format!("{}: image too large", path.display()))?;
    let mut buf = vec![0u8; size];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let (w, h) = (info.width as usize, info.height as usize);
    let channels = match info.color_type {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        png::ColorType::Rgba => 4,
        png::ColorType::Indexed => {
            return Err(format!("{}: palette not expanded", path.display()));
        }
    };
    let line = info.line_size;
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = buf
            .get(y * line..y * line + w * channels)
            .ok_or_else(|| format!("{}: short image data", path.display()))?;
        for p in row.chunks_exact(channels) {
            px.push(match channels {
                1 => Color32::from_rgb(p[0], p[0], p[0]),
                2 => Color32::from_rgba_unmultiplied(p[0], p[0], p[0], p[1]),
                3 => Color32::from_rgb(p[0], p[1], p[2]),
                _ => Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]),
            });
        }
    }
    Ok(ColorImage::new([w, h], px))
}

/// Write `img` as an RGBA PNG (creating the folder).
pub fn write_png(path: &Path, img: &ColorImage) -> Result<(), String> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let [w, h] = img.resolution();
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc
        .write_header()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let data: Vec<u8> = img
        .pixels()
        .iter()
        .flat_map(|c| c.to_srgba_unmultiplied())
        .collect();
    wr.write_image_data(&data)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    wr.finish().map_err(|e| format!("{}: {e}", path.display()))
}

/// Pixels of `a` and `b` (same size) that differ by more than `tolerance` in R, G or B.
pub fn count_differing(a: &ColorImage, b: &ColorImage, tolerance: u8) -> usize {
    a.pixels()
        .iter()
        .zip(b.pixels())
        .filter(|(x, y)| {
            let (x, y) = (x.to_srgba_unmultiplied(), y.to_srgba_unmultiplied());
            (0..3).any(|i| x[i].abs_diff(y[i]) > tolerance)
        })
        .count()
}

/// Where a failed comparison writes the image: `<out_dir>/<golden stem>.actual.png`.
pub fn actual_path(golden: &Path, out_dir: &Path) -> PathBuf {
    let stem = golden
        .file_stem()
        .map_or("golden".into(), |s| s.to_string_lossy().into_owned());
    out_dir.join(format!("{stem}.actual.png"))
}

/// Compare `actual` with the golden at `path` (or write it when `bless`). `Ok` says what was
/// done; `Err` says why it does not match (the image is then written to [`actual_path`]).
pub fn check(
    actual: &ColorImage,
    path: &Path,
    tolerance: u8,
    max_differ: f64,
    bless: bool,
    out_dir: &Path,
) -> Result<String, String> {
    if bless {
        write_png(path, actual)?;
        return Ok(format!("wrote golden {}", path.display()));
    }
    let keep_actual = || {
        let p = actual_path(path, out_dir);
        match write_png(&p, actual) {
            Ok(()) => format!("image: {}", p.display()),
            Err(e) => format!("image not written: {e}"),
        }
    };
    let golden = read_png(path)
        .map_err(|e| format!("golden {e} ({BLESS_ENV}=1 writes it; {})", keep_actual()))?;
    if golden.resolution() != actual.resolution() {
        return Err(format!(
            "golden {} is {} x {}, the image is {} x {} ({})",
            path.display(),
            golden.resolution()[0],
            golden.resolution()[1],
            actual.resolution()[0],
            actual.resolution()[1],
            keep_actual()
        ));
    }
    let n = actual.pixels().len().max(1);
    let bad = count_differing(actual, &golden, tolerance);
    if bad as f64 > max_differ * n as f64 {
        return Err(format!(
            "{} of {n} pixels differ from {} by more than {tolerance} (at most {:.2}% may; {})",
            bad,
            path.display(),
            max_differ * 100.0,
            keep_actual()
        ));
    }
    Ok(format!(
        "matches {} ({bad} of {n} pixels differ)",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

    fn img(w: usize, h: usize, f: impl Fn(usize, usize) -> Color32) -> ColorImage {
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                px.push(f(x, y));
            }
        }
        ColorImage::new([w, h], px)
    }

    #[test]
    fn crop_takes_the_pane_in_physical_pixels() {
        let a = img(10, 8, |x, y| Color32::from_rgb(x as u8, y as u8, 0));
        let c = crop(&a, Rect::from_min_size(pos2(1.0, 1.0), vec2(2.0, 1.5)), 2.0).unwrap();
        assert_eq!(c.resolution(), [4, 3]);
        assert_eq!(c.pixels()[0], Color32::from_rgb(2, 2, 0));
        assert_eq!(c.pixels()[11], Color32::from_rgb(5, 4, 0));
        // clipped to the image; nothing inside: None
        let c = crop(&a, Rect::from_min_size(pos2(8.0, 6.0), vec2(5.0, 5.0)), 1.0).unwrap();
        assert_eq!(c.resolution(), [2, 2]);
        assert!(
            crop(
                &a,
                Rect::from_min_size(pos2(20.0, 0.0), vec2(5.0, 5.0)),
                1.0
            )
            .is_none()
        );
    }

    #[test]
    fn png_round_trip_and_differences() {
        let d = tempfile::tempdir().unwrap();
        let a = img(7, 5, |x, y| {
            Color32::from_rgb(x as u8 * 30, y as u8 * 40, 200)
        });
        let p = d.path().join("sub/a.png");
        write_png(&p, &a).unwrap();
        assert_eq!(read_png(&p).unwrap(), a);
        assert!(read_png(&d.path().join("missing.png")).is_err());
        std::fs::write(d.path().join("bad.png"), b"not a png").unwrap();
        assert!(read_png(&d.path().join("bad.png")).is_err());
        let mut b = a.clone();
        b.pixels_mut()[3] = Color32::from_rgb(255, 255, 255);
        b.pixels_mut()[4] = Color32::from_rgb(
            a.pixels()[4].r().saturating_add(5),
            a.pixels()[4].g(),
            a.pixels()[4].b(),
        );
        assert_eq!(count_differing(&a, &b, 12), 1);
        assert_eq!(count_differing(&a, &b, 2), 2);
        assert_eq!(
            actual_path(Path::new("/g/top.png"), Path::new("/o")),
            PathBuf::from("/o/top.actual.png")
        );
    }

    #[test]
    fn check_blesses_matches_and_reports() {
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("out");
        let g = d.path().join("golden/view.png");
        let a = img(20, 10, |x, _| Color32::from_rgb(x as u8 * 10, 50, 50));
        // missing golden: fails and keeps the image
        let e = check(&a, &g, 12, 0.01, false, &out).unwrap_err();
        assert!(e.contains(BLESS_ENV), "{e}");
        assert!(out.join("view.actual.png").is_file());
        // bless writes it, then it matches
        assert!(
            check(&a, &g, 12, 0.01, true, &out)
                .unwrap()
                .contains("wrote")
        );
        assert!(check(&a, &g, 12, 0.01, false, &out).is_ok());
        // 2 of 200 pixels off: within 1%, not within 0.5%
        let mut b = a.clone();
        b.pixels_mut()[0] = Color32::WHITE;
        b.pixels_mut()[1] = Color32::WHITE;
        assert!(check(&b, &g, 12, 0.01, false, &out).is_ok());
        let e = check(&b, &g, 12, 0.005, false, &out).unwrap_err();
        assert!(e.contains("2 of 200 pixels"), "{e}");
        // another size
        let c = img(10, 10, |_, _| Color32::BLACK);
        let e = check(&c, &g, 12, 0.01, false, &out).unwrap_err();
        assert!(e.contains("20 x 10"), "{e}");
    }
}
