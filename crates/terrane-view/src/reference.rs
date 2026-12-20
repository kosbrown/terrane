//! Draped reference image (plan 2.7): an image laid on the terrain from above, for example a map
//! or a sketch to model against. Owner: V2.
//!
//! The image covers a world rectangle; the terrain shader samples it by world x, y (so it
//! follows the relief) and blends it over the shaded colour with the image's alpha times
//! [`ReferenceImage::opacity`]. Images larger than the texture cap are box-filtered on the CPU
//! ([`ReferenceImage::fit`]; build in a job for large images).

use std::sync::Arc;

use terrane_core::region::DRect;
use thiserror::Error;

/// Errors of [`ReferenceImage::new`].
#[derive(Debug, Error, PartialEq)]
pub enum ReferenceError {
    #[error("the image has {got} bytes, {w} x {h} RGBA8 needs {want}")]
    Bytes {
        w: u32,
        h: u32,
        want: usize,
        got: usize,
    },
    #[error("the image is empty")]
    Empty,
    #[error("the placement rectangle is empty or not finite")]
    Rect,
}

/// A reference image placed on the terrain.
#[derive(Clone, Debug, PartialEq)]
pub struct ReferenceImage {
    rgba8: Arc<Vec<u8>>,
    size: [u32; 2],
    /// World rectangle the image covers (west, south to east, north).
    pub rect: DRect,
    /// Opacity 0 ... 1 (times the image's alpha).
    pub opacity: f32,
}

impl ReferenceImage {
    /// An sRGB RGBA8 image of `size` pixels, rows top (north) first, placed on `rect`.
    pub fn new(
        rgba8: Arc<Vec<u8>>,
        size: [u32; 2],
        rect: DRect,
        opacity: f32,
    ) -> Result<ReferenceImage, ReferenceError> {
        if size[0] == 0 || size[1] == 0 {
            return Err(ReferenceError::Empty);
        }
        let want = size[0] as usize * size[1] as usize * 4;
        if rgba8.len() != want {
            return Err(ReferenceError::Bytes {
                w: size[0],
                h: size[1],
                want,
                got: rgba8.len(),
            });
        }
        let s = rect.size();
        if !(s.x.is_finite() && s.y.is_finite() && s.x > 0.0 && s.y > 0.0) {
            return Err(ReferenceError::Rect);
        }
        Ok(ReferenceImage {
            rgba8,
            size,
            rect,
            opacity: if opacity.is_finite() {
                opacity.clamp(0.0, 1.0)
            } else {
                1.0
            },
        })
    }

    /// Image size in pixels.
    pub fn size(&self) -> [u32; 2] {
        self.size
    }

    /// The pixels (sRGB RGBA8, rows top first).
    pub fn pixels(&self) -> &[u8] {
        &self.rgba8
    }

    /// The same image with at most `cap` pixels per side (box filter over whole source pixels,
    /// in linear light; unchanged when it fits).
    pub fn fit(&self, cap: u32) -> ReferenceImage {
        let cap = cap.max(1);
        let [w, h] = self.size;
        if w <= cap && h <= cap {
            return self.clone();
        }
        let k = w.max(h).div_ceil(cap);
        let (nw, nh) = (w.div_ceil(k), h.div_ceil(k));
        let lut: Vec<f32> = (0..256).map(|i| srgb_to_linear(i as f32 / 255.0)).collect();
        let mut out = vec![0u8; nw as usize * nh as usize * 4];
        for y in 0..nh {
            for x in 0..nw {
                let mut acc = [0f32; 4];
                let mut n = 0f32;
                for sy in y * k..((y + 1) * k).min(h) {
                    for sx in x * k..((x + 1) * k).min(w) {
                        let i = (sy as usize * w as usize + sx as usize) * 4;
                        let p = &self.rgba8[i..i + 4];
                        let a = f32::from(p[3]) / 255.0;
                        for c in 0..3 {
                            acc[c] += lut[p[c] as usize] * a;
                        }
                        acc[3] += a;
                        n += 1.0;
                    }
                }
                let o = (y as usize * nw as usize + x as usize) * 4;
                let a = acc[3] / n;
                for c in 0..3 {
                    let lin = if acc[3] > 0.0 { acc[c] / acc[3] } else { 0.0 };
                    out[o + c] = (linear_to_srgb(lin) * 255.0 + 0.5) as u8;
                }
                out[o + 3] = (a * 255.0 + 0.5) as u8;
            }
        }
        ReferenceImage {
            rgba8: Arc::new(out),
            size: [nw, nh],
            rect: self.rect,
            opacity: self.opacity,
        }
    }
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// The reference image on the GPU.
pub(crate) struct ReferenceLayer {
    view: wgpu::TextureView,
    rect: Option<DRect>,
    opacity: f32,
}

impl ReferenceLayer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> ReferenceLayer {
        let t = crate::modes::texture_2d(
            device,
            queue,
            "terrane-reference",
            wgpu::TextureFormat::Rgba8UnormSrgb,
            [1, 1],
            4,
            &[0, 0, 0, 0],
        );
        ReferenceLayer {
            view: t.create_view(&wgpu::TextureViewDescriptor::default()),
            rect: None,
            opacity: 0.0,
        }
    }

    /// Uploads `r` (fitted to `cap` texels per side).
    pub fn set(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        r: Option<&ReferenceImage>,
        cap: u32,
    ) {
        match r {
            Some(r) => {
                let r = r.fit(cap);
                let t = crate::modes::texture_2d(
                    device,
                    queue,
                    "terrane-reference",
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                    r.size,
                    4,
                    &r.rgba8,
                );
                self.view = t.create_view(&wgpu::TextureViewDescriptor::default());
                self.rect = Some(r.rect);
                self.opacity = r.opacity;
            }
            None => *self = ReferenceLayer::new(device, queue),
        }
    }

    pub fn present(&self) -> bool {
        self.rect.is_some()
    }

    pub fn rect(&self) -> Option<DRect> {
        self.rect
    }

    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;

    fn rect() -> DRect {
        DRect::new(DVec2::ZERO, DVec2::new(100.0, 50.0))
    }

    #[test]
    fn new_checks_its_input() {
        let px = Arc::new(vec![255u8; 8 * 4 * 4]);
        let r = ReferenceImage::new(px.clone(), [8, 4], rect(), 2.0).expect("image");
        assert_eq!(r.opacity, 1.0);
        assert_eq!(r.size(), [8, 4]);
        assert_eq!(r.pixels().len(), 128);
        assert_eq!(
            ReferenceImage::new(px.clone(), [8, 5], rect(), 1.0),
            Err(ReferenceError::Bytes {
                w: 8,
                h: 5,
                want: 160,
                got: 128
            })
        );
        assert_eq!(
            ReferenceImage::new(px.clone(), [0, 4], rect(), 1.0),
            Err(ReferenceError::Empty)
        );
        let flat = DRect::new(DVec2::ZERO, DVec2::new(100.0, 0.0));
        assert_eq!(
            ReferenceImage::new(px.clone(), [8, 4], flat, 1.0),
            Err(ReferenceError::Rect)
        );
        let nan = ReferenceImage::new(px, [8, 4], rect(), f32::NAN).expect("image");
        assert_eq!(nan.opacity, 1.0);
    }

    #[test]
    fn fit_box_filters_in_linear_light() {
        // 4 x 2: left half black, right half white; fitted to 2 x 1.
        let mut px = Vec::new();
        for _y in 0..2 {
            for x in 0..4 {
                let v = if x < 2 { 0 } else { 255 };
                px.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let r = ReferenceImage::new(Arc::new(px), [4, 2], rect(), 0.5).expect("image");
        assert_eq!(r.fit(4), r);
        let f = r.fit(2);
        assert_eq!(f.size(), [2, 1]);
        assert_eq!(&f.pixels()[0..4], &[0, 0, 0, 255]);
        assert_eq!(&f.pixels()[4..8], &[255, 255, 255, 255]);
        assert_eq!(f.rect, r.rect);
        assert_eq!(f.opacity, 0.5);
        // Black and white mixed: linear 0.5 encodes to about 188.
        let g = r.fit(1);
        assert_eq!(g.size(), [1, 1]);
        assert!((186..=190).contains(&g.pixels()[0]), "{}", g.pixels()[0]);
        // Transparent pixels do not darken the colour.
        let mut px = vec![255u8, 0, 0, 255, 0, 0, 0, 0];
        px.truncate(8);
        let t = ReferenceImage::new(Arc::new(px), [2, 1], rect(), 1.0).expect("image");
        let tf = t.fit(1);
        assert_eq!(tf.pixels()[0], 255);
        assert!((127..=128).contains(&tf.pixels()[3]));
    }
}
