//! Output thumbnails: a small sRGB image of a field (height and scalar fields normalised to their
//! range, masks 0..1, colours from linear RGBA, vectors as red/green), and a per-panel texture
//! cache so an image is uploaded once per result. An output port with a default display (plan
//! 3.16: the gradients, hues and class colours of the datamaps pack) is drawn with it, the same
//! colours the viewport shows. Owner: A5.

use std::collections::HashMap;

use egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};
use terrane_core::field::{Field, FieldKind};

/// Edge length of a thumbnail image in pixels.
pub const THUMB_PX: usize = 64;

/// The colours of an output port's default display: RGBA8 (sRGB) per pixel of the field, row by
/// row, or `None` when the port has none. The app passes `terrane_nodes::data_display::display_rgba`;
/// the inspector does not depend on the node packs.
pub type OutputColors = fn(&str, &Field) -> Option<Vec<u8>>;

/// The thumbnail of output port `port`: its default display through `colors` when it has one,
/// else [`thumb_image`].
pub fn output_thumb_image(
    port: &str,
    f: &Field,
    colors: Option<OutputColors>,
    size: usize,
) -> ColorImage {
    let (w, h) = (f.w() as usize, f.h() as usize);
    let rgba = colors
        .and_then(|display| display(port, f))
        .filter(|px| px.len() == w * h * 4);
    match rgba {
        Some(px) => rgba_thumb_image(&px, w, h, size),
        None => thumb_image(f, size),
    }
}

/// A `size` x `size` image of RGBA8 (sRGB) pixels on a `w` x `h` grid (nearest sampling, like
/// [`thumb_image`]).
fn rgba_thumb_image(rgba: &[u8], w: usize, h: usize, size: usize) -> ColorImage {
    let size = size.max(1);
    let (w, h) = (w.max(1), h.max(1));
    let mut px = Vec::with_capacity(size * size);
    for y in 0..size {
        let sy = ((y * h) / size).min(h - 1);
        for x in 0..size {
            let sx = ((x * w) / size).min(w - 1);
            let i = (sy * w + sx) * 4;
            px.push(Color32::from_rgb(rgba[i], rgba[i + 1], rgba[i + 2]));
        }
    }
    ColorImage::new([size, size], px)
}

/// A `size` x `size` image of `f` (nearest sampling; the field's aspect is stretched to square).
/// Non-finite values are drawn black.
pub fn thumb_image(f: &Field, size: usize) -> ColorImage {
    let size = size.max(1);
    let (w, h) = (f.w().max(1) as usize, f.h().max(1) as usize);
    let ch = f.channels as usize;
    let range = |c: u8| f.min_max(c).unwrap_or((0.0, 1.0));
    let (lo, hi) = range(0);
    let (lo1, hi1) = if ch > 1 { range(1) } else { (0.0, 1.0) };
    let norm = |v: f32, lo: f32, hi: f32| {
        if !v.is_finite() {
            0.0
        } else if hi > lo {
            ((v - lo) / (hi - lo)).clamp(0.0, 1.0)
        } else {
            0.5
        }
    };
    let byte = |x: f32| (x * 255.0).round().clamp(0.0, 255.0) as u8;
    let mut px = Vec::with_capacity(size * size);
    for y in 0..size {
        let sy = ((y * h) / size).min(h - 1) as u32;
        for x in 0..size {
            let sx = ((x * w) / size).min(w - 1) as u32;
            let g = |c: u8| f.get(sx, sy, c).unwrap_or(0.0);
            let c = match f.kind {
                FieldKind::Color => {
                    let lin = |c: u8| {
                        let v = g(c);
                        if v.is_finite() {
                            v.clamp(0.0, 1.0)
                        } else {
                            0.0
                        }
                    };
                    let (r, gg, b) = if ch >= 3 {
                        (lin(0), lin(1), lin(2))
                    } else {
                        (lin(0), lin(0), lin(0))
                    };
                    Color32::from_rgb(
                        egui::ecolor::gamma_u8_from_linear_f32(r),
                        egui::ecolor::gamma_u8_from_linear_f32(gg),
                        egui::ecolor::gamma_u8_from_linear_f32(b),
                    )
                }
                FieldKind::Mask => {
                    let v = g(0);
                    Color32::from_gray(byte(if v.is_finite() {
                        v.clamp(0.0, 1.0)
                    } else {
                        0.0
                    }))
                }
                FieldKind::Vector2 => {
                    Color32::from_rgb(byte(norm(g(0), lo, hi)), byte(norm(g(1), lo1, hi1)), 128)
                }
                FieldKind::Height | FieldKind::Scalar => {
                    Color32::from_gray(byte(norm(g(0), lo, hi)))
                }
            };
            px.push(c);
        }
    }
    ColorImage::new([size, size], px)
}

/// Textures of thumbnails, by a caller key, re-uploaded when the key's version changes.
#[derive(Default)]
pub struct ThumbCache {
    entries: HashMap<String, (u64, TextureHandle)>,
}

impl ThumbCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// The texture for `key` at `version`; `make` builds the image when the cache has another
    /// version (or none).
    pub fn get(
        &mut self,
        ctx: &Context,
        key: &str,
        version: u64,
        make: impl FnOnce() -> Option<ColorImage>,
    ) -> Option<egui::TextureId> {
        if let Some((v, t)) = self.entries.get(key)
            && *v == version
        {
            return Some(t.id());
        }
        let img = make()?;
        let tex = ctx.load_texture(
            format!("inspector-thumb-{key}"),
            img,
            TextureOptions::LINEAR,
        );
        let id = tex.id();
        self.entries.insert(key.to_string(), (version, tex));
        Some(id)
    }

    /// Drop every texture whose key does not satisfy `keep`.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.entries.retain(|k, _| keep(k));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::region::Region;

    fn region() -> Region {
        Region::on_grid(1.0, 0, 0, 8, 4)
    }

    #[test]
    fn an_output_with_a_default_display_is_drawn_with_it() {
        fn red_display(port: &str, f: &Field) -> Option<Vec<u8>> {
            (port == "class").then(|| [200, 10, 20, 255].repeat(f.data().len()))
        }
        let f = Field::filled(FieldKind::Scalar, region(), 3.0);
        let img = output_thumb_image("class", &f, Some(red_display), 4);
        assert_eq!(img.resolution(), [4, 4]);
        assert!(
            img.pixels()
                .iter()
                .all(|p| *p == Color32::from_rgb(200, 10, 20))
        );
        // another port, or no display at all, keeps the plain image
        let plain = thumb_image(&f, 4);
        assert_eq!(
            output_thumb_image("height", &f, Some(red_display), 4).pixels(),
            plain.pixels()
        );
        assert_eq!(
            output_thumb_image("class", &f, None, 4).pixels(),
            plain.pixels()
        );
    }

    #[test]
    fn heights_are_normalised_to_their_range() {
        let f = Field::from_fn(FieldKind::Height, region(), |x, _, _| {
            100.0 + 10.0 * x as f32
        });
        let img = thumb_image(&f, 8);
        assert_eq!(img.resolution(), [8, 8]);
        assert_eq!(img.pixels()[0], Color32::from_gray(0));
        assert_eq!(img.pixels()[7], Color32::from_gray(255));
        // a flat field is mid grey; NaN is black
        let flat = Field::filled(FieldKind::Scalar, region(), 3.0);
        assert_eq!(thumb_image(&flat, 2).pixels()[0], Color32::from_gray(128));
        let nan = Field::filled(FieldKind::Mask, region(), f32::NAN);
        assert_eq!(thumb_image(&nan, 2).pixels()[0], Color32::from_gray(0));
    }

    #[test]
    fn masks_colours_and_vectors() {
        let m = Field::filled(FieldKind::Mask, region(), 0.5);
        assert_eq!(thumb_image(&m, 2).pixels()[3], Color32::from_gray(128));
        let mut c = Field::with_channels(FieldKind::Color, region(), 4);
        for y in 0..4 {
            for x in 0..8 {
                c.set(x, y, 0, 1.0);
                c.set(x, y, 3, 1.0);
            }
        }
        assert_eq!(thumb_image(&c, 2).pixels()[0], Color32::from_rgb(255, 0, 0));
        let v = Field::from_fn(FieldKind::Vector2, region(), |x, _, ch| {
            if ch == 0 { x as f32 } else { 0.0 }
        });
        let img = thumb_image(&v, 8);
        assert_eq!(img.pixels()[7].r(), 255);
        assert_eq!(img.pixels()[0].b(), 128);
        // size 0 is clamped to 1
        assert_eq!(thumb_image(&m, 0).resolution(), [1, 1]);
    }

    #[test]
    fn the_cache_uploads_once_per_version() {
        let ctx = Context::default();
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
        let ctx2 = ctx.clone();
        ctx2.run_ui(egui::RawInput::default(), move |_| cache_checks(&ctx))
            .textures_delta
            .clear();
        ctx2.run_ui(egui::RawInput::default(), |_| {})
            .textures_delta
            .clear();
    }

    fn cache_checks(ctx: &Context) {
        let ctx = ctx.clone();
        let mut cache = ThumbCache::new();
        let mut made = 0;
        let img = || ColorImage::new([1, 1], vec![Color32::RED]);
        let a = cache.get(&ctx, "a", 1, || {
            made += 1;
            Some(img())
        });
        let b = cache.get(&ctx, "a", 1, || {
            made += 1;
            Some(img())
        });
        assert_eq!(a, b);
        assert_eq!(made, 1);
        let c = cache.get(&ctx, "a", 2, || Some(img()));
        assert!(c.is_some());
        assert!(cache.get(&ctx, "b", 1, || None).is_none());
        assert_eq!(cache.len(), 1);
        cache.retain(|k| k != "a");
        assert!(cache.is_empty());
    }
}
