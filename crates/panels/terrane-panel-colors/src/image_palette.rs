//! New from Image: the main colours of a picture as a palette (k-means or quantiles in Oklab,
//! terrane-color's `extract_palette`, the same as `terrane palette extract` and Photo Gradient).
//! Runs on the IO threads; deterministic for the same file and settings.

use std::path::Path;

use terrane_color::kmeans::{ExtractMethod, KMeansOpts, extract_palette};
use terrane_color::oklab::{linear_to_oklab, srgb_decode};
use terrane_color::{Oklab, Palette, PaletteSource};
use terrane_core::io::image_in::{RasterImage, read_image};

/// At most this many pixels are used (a fixed stride over the picture).
pub const MAX_SAMPLES: usize = 65_536;

/// The extraction methods, as the sheet lists them.
pub const METHODS: [&str; 2] = ["K-means", "Quantiles"];

/// The method for the sheet's choice and colour count (2 to 16).
pub fn method(index: usize, count: usize) -> ExtractMethod {
    let k = count.clamp(2, 16);
    if index == 1 {
        ExtractMethod::Quantiles(k)
    } else {
        ExtractMethod::KMeans(KMeansOpts {
            k,
            ..KMeansOpts::default()
        })
    }
}

/// Oklab samples of a picture: a fixed stride to at most [`MAX_SAMPLES`] pixels, transparent
/// pixels (alpha below 0.5) and non-finite values left out. Grey pictures give grey samples.
pub fn samples(img: &RasterImage) -> Vec<Oklab> {
    let ch = usize::from(img.channels.max(1));
    let n = (img.w as usize) * (img.h as usize);
    if n == 0 || img.data.len() < n * ch {
        return Vec::new();
    }
    let step = n.div_ceil(MAX_SAMPLES).max(1);
    let decode = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        if img.srgb { srgb_decode(v) } else { v }
    };
    let mut out = Vec::with_capacity(n / step + 1);
    for i in (0..n).step_by(step) {
        let px = &img.data[i * ch..(i + 1) * ch];
        let (rgb, a) = match ch {
            1 => ([px[0]; 3], 1.0),
            2 => ([px[0]; 3], px[1]),
            3 => ([px[0], px[1], px[2]], 1.0),
            _ => ([px[0], px[1], px[2]], px[3]),
        };
        if a.is_nan() || a < 0.5 || !rgb.iter().all(|v| v.is_finite()) {
            continue;
        }
        out.push(linear_to_oklab(rgb.map(decode)));
    }
    out
}

/// Read `path` and take its colours as a palette with `id` and `name`. Errors are sentences.
pub fn extract(
    path: &Path,
    method: ExtractMethod,
    id: &str,
    name: &str,
) -> Result<Palette, String> {
    let img = read_image(path).map_err(|e| format!("Cannot read the picture: {e}"))?;
    let s = samples(&img);
    if s.is_empty() {
        return Err("The picture has no visible pixels.".into());
    }
    let mut p = extract_palette(id, name, &s, method).map_err(|e| e.to_string())?;
    p.source = PaletteSource::Extracted;
    if !p.has_tag("extracted") {
        p.tags.push("extracted".into());
    }
    if let Some(f) = path.file_name() {
        p.description = format!("Colours of {}.", f.to_string_lossy());
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::io::image_in::SampleType;

    fn fixture() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bands.png")
    }

    #[test]
    fn the_bands_picture_gives_its_colours_dark_to_light() {
        let p = extract(&fixture(), method(0, 5), "user.bands", "Bands").unwrap();
        assert_eq!(p.source, PaletteSource::Extracted);
        assert!(p.has_tag("extracted"));
        assert_eq!(p.gradient.len(), 5);
        let l: Vec<f32> = p
            .gradient
            .stops()
            .iter()
            .map(|s| s.color.to_oklab().l)
            .collect();
        assert!(l.windows(2).all(|w| w[0] <= w[1]), "{l:?}");
        // the lightest colour is the near-white band
        let last = p.gradient.stops()[4].color.to_srgb8();
        assert!(last[0] > 220 && last[2] > 220, "{last:?}");
        // deterministic
        assert_eq!(
            p,
            extract(&fixture(), method(0, 5), "user.bands", "Bands").unwrap()
        );
        let q = extract(&fixture(), method(1, 3), "user.q", "Q").unwrap();
        assert_eq!(q.gradient.len(), 3);
    }

    #[test]
    fn bad_files_and_empty_pictures_are_errors() {
        assert!(extract(Path::new("/nonexistent/x.png"), method(0, 4), "a", "A").is_err());
        let clear = RasterImage {
            w: 2,
            h: 1,
            channels: 4,
            sample: SampleType::U8,
            srgb: true,
            data: vec![1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.2],
        };
        assert!(samples(&clear).is_empty());
        let grey = RasterImage {
            channels: 1,
            data: vec![0.5, 0.25],
            ..clear
        };
        let s = samples(&grey);
        assert_eq!(s.len(), 2);
        assert!(s[0].a.abs() < 1e-4 && s[0].b.abs() < 1e-4);
        assert!(matches!(method(5, 99), ExtractMethod::KMeans(o) if o.k == 16));
        assert!(matches!(method(1, 0), ExtractMethod::Quantiles(2)));
    }
}
