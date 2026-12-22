//! Tone mapping of linear render passes to display values (plan 3.20).
//!
//! Owner: L2.
//!
//! A linear RGB value is scaled by the exposure (`2^ev`), mapped by a curve to 0 ... 1 and
//! encoded with the sRGB transfer function ([`terrane_color::oklab::srgb_encode`]). The filmic
//! curve is K. Narkowicz's fit of the ACES reference rendering transform ("ACES Filmic Tone
//! Mapping Curve", 2015): `f(x) = x (a x + b) / (x (c x + d) + e)`. 8-bit output adds a 4 x 4
//! ordered (Bayer) dither of +-0.5 code values so that smooth skies do not band; 16-bit output
//! needs none. Images are [`Field`]s with row 0 at the top (see [`crate::passes`]).

use terrane_core::field::Field;
use terrane_core::ops::fmath;

use terrane_color::oklab::srgb_encode;

/// Coefficients `a, b, c, d, e` of Narkowicz's ACES fit (2015).
const ACES_FIT: [f32; 5] = [2.51, 0.03, 2.43, 0.59, 0.14];

/// The 4 x 4 Bayer matrix (Bayer 1973), values 0 ... 15.
const BAYER_4X4: [u8; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/// Largest 8-bit and 16-bit code values.
const MAX_U8: f32 = 255.0;
const MAX_U16: f32 = 65535.0;

/// The curve that maps exposed linear values to 0 ... 1.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    /// Clip at 1 (for data passes and exact checks).
    Linear,
    /// Narkowicz's ACES fit: soft shoulder, slightly raised contrast.
    #[default]
    Filmic,
}

/// Exposure and curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneMap {
    /// Exposure in stops: values are multiplied by `2^exposure_ev`.
    pub exposure_ev: f32,
    pub curve: Curve,
}

impl Default for ToneMap {
    fn default() -> Self {
        ToneMap {
            exposure_ev: 0.0,
            curve: Curve::Filmic,
        }
    }
}

impl ToneMap {
    /// Display-linear value (0 ... 1) of a linear RGB value. NaN becomes 0.
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let scale = fmath::exp2(self.exposure_ev);
        rgb.map(|v| {
            let x = if v.is_nan() {
                0.0
            } else {
                (v * scale).max(0.0)
            };
            match self.curve {
                Curve::Linear => x.min(1.0),
                Curve::Filmic => aces_fit(x),
            }
        })
    }

    /// sRGB-encoded value (0 ... 1) of a linear RGB value.
    pub fn to_srgb(&self, rgb: [f32; 3]) -> [f32; 3] {
        self.apply(rgb).map(|v| srgb_encode(v).clamp(0.0, 1.0))
    }

    /// 8-bit sRGB RGB bytes of a 3-channel image, row 0 first, with ordered dither if `dither`.
    pub fn encode_rgb8(&self, image: &Field, dither: bool) -> Vec<u8> {
        let mut out = Vec::with_capacity(image.w() as usize * image.h() as usize * 3);
        for_each_rgb(image, |x, y, rgb| {
            let offset = if dither { bayer_offset(x, y) } else { 0.0 };
            for v in self.to_srgb(rgb) {
                out.push((v * MAX_U8 + 0.5 + offset).floor().clamp(0.0, MAX_U8) as u8);
            }
        });
        out
    }

    /// 16-bit sRGB RGB values of a 3-channel image, row 0 first.
    pub fn encode_rgb16(&self, image: &Field) -> Vec<u16> {
        let mut out = Vec::with_capacity(image.w() as usize * image.h() as usize * 3);
        for_each_rgb(image, |_, _, rgb| {
            for v in self.to_srgb(rgb) {
                out.push((v * MAX_U16 + 0.5).floor().clamp(0.0, MAX_U16) as u16);
            }
        });
        out
    }
}

/// Narkowicz's ACES fit, clamped to 0 ... 1.
fn aces_fit(x: f32) -> f32 {
    let [a, b, c, d, e] = ACES_FIT;
    (x * (a * x + b) / (x * (c * x + d) + e)).clamp(0.0, 1.0)
}

/// The dither offset of pixel `(x, y)` in code values, -0.5 ... +0.5 (exclusive).
fn bayer_offset(x: u32, y: u32) -> f32 {
    let i = (y & 3) * 4 + (x & 3);
    (BAYER_4X4[i as usize] as f32 + 0.5) / 16.0 - 0.5
}

/// Calls `f(x, y, rgb)` for every pixel of an image with at least 3 channels (a 1-channel image
/// is read as grey).
fn for_each_rgb(image: &Field, mut f: impl FnMut(u32, u32, [f32; 3])) {
    let ch = image.channels as usize;
    for y in 0..image.h() {
        for (x, px) in image.row(y).chunks_exact(ch).enumerate() {
            let rgb = if ch >= 3 {
                [px[0], px[1], px[2]]
            } else {
                [px[0]; 3]
            };
            f(x as u32, y, rgb);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::region::Region;

    fn image(w: u32, h: u32, v: f32) -> Field {
        Field::filled(FieldKind::Color, Region::on_grid(1.0, 0, 0, w, h), v)
    }

    #[test]
    fn linear_curve_clips_and_exposure_doubles_per_stop() {
        let tm = ToneMap {
            exposure_ev: 1.0,
            curve: Curve::Linear,
        };
        assert_eq!(tm.apply([0.25, 0.75, -1.0]), [0.5, 1.0, 0.0]);
        assert_eq!(tm.apply([f32::NAN; 3]), [0.0; 3]);
    }

    #[test]
    fn filmic_curve_is_monotonic_and_bounded() {
        let tm = ToneMap::default();
        let mut last = -1.0;
        for i in 0..200 {
            let v = tm.apply([i as f32 * 0.1; 3])[0];
            assert!((0.0..=1.0).contains(&v));
            assert!(v >= last);
            last = v;
        }
        assert_eq!(tm.apply([0.0; 3]), [0.0; 3]);
    }

    #[test]
    fn srgb_encoding_maps_mid_grey() {
        let tm = ToneMap {
            exposure_ev: 0.0,
            curve: Curve::Linear,
        };
        let v = tm.to_srgb([0.214_041; 3])[0];
        assert!((v - 0.5).abs() < 1e-4, "{v}");
    }

    #[test]
    fn dither_keeps_the_mean_and_breaks_bands() {
        // A value halfway between two 8-bit codes: without dither every pixel rounds the same
        // way; with dither half of a 4 x 4 block goes each way.
        let tm = ToneMap {
            exposure_ev: 0.0,
            curve: Curve::Linear,
        };
        let code = 100.5 / MAX_U8;
        let lin = terrane_color::oklab::srgb_decode(code);
        let img = image(4, 4, lin);
        let plain = tm.encode_rgb8(&img, false);
        let dithered = tm.encode_rgb8(&img, true);
        assert!(plain.windows(2).all(|w| w[0] == w[1]));
        let mean = dithered.iter().map(|&v| v as f32).sum::<f32>() / dithered.len() as f32;
        assert!((mean - 100.5).abs() < 0.2, "{mean}");
        assert!(dithered.contains(&100) && dithered.contains(&101));
    }

    #[test]
    fn sixteen_bit_output_has_three_values_per_pixel() {
        let tm = ToneMap::default();
        let out = tm.encode_rgb16(&image(3, 2, 1.0));
        assert_eq!(out.len(), 18);
        assert!(out.iter().all(|&v| v == out[0] && v > 40_000));
    }

    #[test]
    fn bayer_offsets_average_to_zero() {
        let sum: f32 = (0..4)
            .flat_map(|y| (0..4).map(move |x| bayer_offset(x, y)))
            .sum();
        assert!(sum.abs() < 1e-6);
    }
}
