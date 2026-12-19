//! Reading photos and bitmaps for Lookup Map and Photo Gradient: any image format of
//! `terrane_core::io::image_in` (PNG, JPEG, TIFF, EXR, WebP, SVG), as linear RGBA with the top
//! row first, and resampling to a fixed size.
//!
//! The nodes read their file on every evaluation (nodes keep no state between calls). Paths are
//! used as given: absolute, or relative to the working directory of the process.

use std::path::Path;
use terrane_color::oklab::srgb_decode;
use terrane_core::error::NodeError;
use terrane_core::io::image_in::read_image;

/// An image in linear RGBA, row 0 at the top.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Vec<[f32; 4]>,
}

impl Image {
    /// A `w x h` image from a function of `(x, y)`.
    pub fn from_fn(w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 4]) -> Self {
        let mut px = Vec::with_capacity(w as usize * h as usize);
        for y in 0..h {
            for x in 0..w {
                px.push(f(x, y));
            }
        }
        Self { w, h, px }
    }

    /// Pixel `(x, y)`, clamped to the edges.
    #[inline]
    pub fn at(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, self.w as i64 - 1) as usize;
        let y = y.clamp(0, self.h as i64 - 1) as usize;
        self.px[y * self.w as usize + x]
    }

    /// The image resampled to `w x h`: the mean of the source pixels under each target pixel
    /// when shrinking, bilinear when growing (per axis).
    pub fn resized(&self, w: u32, h: u32) -> Image {
        let (sw, sh) = (self.w as f64, self.h as f64);
        let span = |d: u32, n: u32, s: f64| -> (i64, i64) {
            let a = (d as f64 * s / n as f64).floor() as i64;
            let b = (((d + 1) as f64 * s / n as f64).ceil() as i64).max(a + 1);
            (a, b)
        };
        Image::from_fn(w, h, |x, y| {
            if self.w >= w && self.h >= h {
                let (x0, x1) = span(x, w, sw);
                let (y0, y1) = span(y, h, sh);
                let mut acc = [0.0f64; 4];
                for yy in y0..y1 {
                    for xx in x0..x1 {
                        let p = self.at(xx, yy);
                        for c in 0..4 {
                            acc[c] += p[c] as f64;
                        }
                    }
                }
                let n = ((x1 - x0) * (y1 - y0)) as f64;
                acc.map(|v| (v / n) as f32)
            } else {
                // centre-aligned bilinear
                let fx = ((x as f64 + 0.5) * sw / w as f64 - 0.5).max(0.0);
                let fy = ((y as f64 + 0.5) * sh / h as f64 - 0.5).max(0.0);
                let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
                let (tx, ty) = ((fx - ix as f64) as f32, (fy - iy as f64) as f32);
                let (a, b) = (self.at(ix, iy), self.at(ix + 1, iy));
                let (c, d) = (self.at(ix, iy + 1), self.at(ix + 1, iy + 1));
                std::array::from_fn(|k| {
                    let top = a[k] + (b[k] - a[k]) * tx;
                    let bot = c[k] + (d[k] - c[k]) * tx;
                    top + (bot - top) * ty
                })
            }
        })
    }
}

/// Read an image file as linear RGBA (sRGB-encoded files are decoded). An empty path is
/// `Ok(None)`; a file that cannot be read is an `Io` error.
pub fn load(path: &str) -> Result<Option<Image>, NodeError> {
    let path = path.trim();
    if path.is_empty() {
        return Ok(None);
    }
    let img = read_image(Path::new(path))?;
    let ch = img.channels as usize;
    if img.w == 0 || img.h == 0 || ch == 0 {
        return Err(NodeError::Io(format!("{path}: empty image")));
    }
    let dec = |v: f32| {
        let v = if v.is_finite() { v } else { 0.0 };
        if img.srgb {
            srgb_decode(v.clamp(0.0, 1.0))
        } else {
            v.max(0.0)
        }
    };
    let px = img
        .data
        .chunks_exact(ch)
        .map(|p| match ch {
            1 => [dec(p[0]), dec(p[0]), dec(p[0]), 1.0],
            2 => [dec(p[0]), dec(p[0]), dec(p[0]), p[1].clamp(0.0, 1.0)],
            3 => [dec(p[0]), dec(p[1]), dec(p[2]), 1.0],
            _ => [dec(p[0]), dec(p[1]), dec(p[2]), p[3].clamp(0.0, 1.0)],
        })
        .collect();
    Ok(Some(Image {
        w: img.w,
        h: img.h,
        px,
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::needless_range_loop)]
    use super::*;
    use terrane_core::io::image_out::write_png_rgba8;

    #[test]
    fn resize_box_and_bilinear() {
        let img = Image::from_fn(4, 2, |x, y| [x as f32, y as f32, 0.0, 1.0]);
        let small = img.resized(2, 1);
        assert_eq!(small.px, vec![[0.5, 0.5, 0.0, 1.0], [2.5, 0.5, 0.0, 1.0]]);
        let same = img.resized(4, 2);
        assert_eq!(same, img);
        let big = Image::from_fn(2, 1, |x, _| [x as f32; 4]).resized(4, 1);
        let r: Vec<f32> = big.px.iter().map(|p| p[0]).collect();
        assert_eq!(r, vec![0.0, 0.25, 0.75, 1.0]);
        assert_eq!(img.at(-3, 9), img.at(0, 1));
    }

    #[test]
    fn load_png_decodes_srgb() {
        assert!(load("  ").unwrap().is_none());
        assert!(matches!(load("/nonexistent/x.png"), Err(NodeError::Io(_))));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        let data = [255u8, 128, 0, 255, 0, 0, 0, 128];
        let mut bytes = Vec::new();
        write_png_rgba8(&mut bytes, 2, 1, &data).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let img = load(path.to_str().unwrap()).unwrap().unwrap();
        assert_eq!((img.w, img.h), (2, 1));
        assert!((img.px[0][0] - 1.0).abs() < 1e-6);
        assert!((img.px[0][1] - srgb_decode(128.0 / 255.0)).abs() < 1e-6);
        assert!((img.px[1][3] - 128.0 / 255.0).abs() < 1e-6);
    }
}
