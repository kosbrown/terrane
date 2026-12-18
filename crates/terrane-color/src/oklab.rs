//! Oklab/Oklch/sRGB maths and gamut clip. Owner: E8.
//!
//! Colours in Terrane are linear Rec.709 (sRGB primaries) RGBA with straight alpha (plan 2.2).
//! sRGB encoding happens only at export and in the viewport; gradients interpolate in Oklab.
//! All transcendental maths goes through `libm` in `f64`, so results are the same bits on
//! every platform and thread count.

use crate::error::{ColorError, Result};

/// Linear Rec.709 RGBA, straight (not premultiplied) alpha. Channels are nominally 0..1.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rgba {
    /// Red, linear.
    pub r: f32,
    /// Green, linear.
    pub g: f32,
    /// Blue, linear.
    pub b: f32,
    /// Alpha, 0 transparent .. 1 opaque.
    pub a: f32,
}

/// A colour in Oklab: `l` lightness 0..1, `a` green-red, `b` blue-yellow.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Oklab {
    /// Lightness, 0 black .. 1 white.
    pub l: f32,
    /// Green (-) to red (+).
    pub a: f32,
    /// Blue (-) to yellow (+).
    pub b: f32,
}

/// A colour in Oklch: lightness, chroma and hue in degrees `[0, 360)`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Oklch {
    /// Lightness, 0..1.
    pub l: f32,
    /// Chroma, 0 (grey) upwards; about 0.32 is the largest in sRGB.
    pub c: f32,
    /// Hue angle in degrees, `[0, 360)`.
    pub h: f32,
}

/// Decode one sRGB-encoded channel (0..1) to linear.
pub fn srgb_decode(c: f32) -> f32 {
    let c = f64::from(c);
    let v = if c <= 0.04045 {
        c / 12.92
    } else {
        libm::pow((c + 0.055) / 1.055, 2.4)
    };
    v as f32
}

/// Encode one linear channel to sRGB (0..1 in, 0..1 out; values outside are extended by the curve).
pub fn srgb_encode(c: f32) -> f32 {
    let c = f64::from(c);
    let v = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * libm::pow(c, 1.0 / 2.4) - 0.055
    };
    v as f32
}

fn to_u8(enc: f32) -> u8 {
    if enc.is_nan() {
        return 0;
    }
    (enc.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl Rgba {
    /// Opaque black.
    pub const BLACK: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };
    /// Opaque white.
    pub const WHITE: Rgba = Rgba {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };
    /// Transparent black.
    pub const TRANSPARENT: Rgba = Rgba {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    /// Linear RGBA from components.
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Opaque linear RGB.
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    /// From 8-bit sRGB-encoded RGBA (alpha is linear 0..255).
    pub fn from_srgb8(c: [u8; 4]) -> Self {
        let d = |v: u8| srgb_decode(f32::from(v) / 255.0);
        Self {
            r: d(c[0]),
            g: d(c[1]),
            b: d(c[2]),
            a: f32::from(c[3]) / 255.0,
        }
    }

    /// To 8-bit sRGB-encoded RGBA; channels are clamped to 0..1 first, NaN becomes 0.
    pub fn to_srgb8(self) -> [u8; 4] {
        [
            to_u8(srgb_encode(self.r)),
            to_u8(srgb_encode(self.g)),
            to_u8(srgb_encode(self.b)),
            to_u8(self.a),
        ]
    }

    /// Parse `#RGB`, `#RRGGBB` or `#RRGGBBAA` (the `#` is optional; case-insensitive) as sRGB.
    pub fn from_hex(s: &str) -> Result<Self> {
        let t = s.trim();
        let h = t.strip_prefix('#').unwrap_or(t);
        let bad = || ColorError::BadHex(s.to_string());
        if !h.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let nib = |i: usize| -> Result<u8> {
            h.get(i..i + 1)
                .and_then(|x| u8::from_str_radix(x, 16).ok())
                .ok_or_else(bad)
        };
        let byte = |i: usize| -> Result<u8> {
            h.get(i..i + 2)
                .and_then(|x| u8::from_str_radix(x, 16).ok())
                .ok_or_else(bad)
        };
        let c = match h.len() {
            3 => [nib(0)? * 17, nib(1)? * 17, nib(2)? * 17, 255],
            6 => [byte(0)?, byte(2)?, byte(4)?, 255],
            8 => [byte(0)?, byte(2)?, byte(4)?, byte(6)?],
            _ => return Err(bad()),
        };
        Ok(Self::from_srgb8(c))
    }

    /// `#rrggbb` (opaque) or `#rrggbbaa`, lower case, sRGB-encoded.
    pub fn to_hex(self) -> String {
        let [r, g, b, a] = self.to_srgb8();
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }

    /// From a packed `0xRRGGBB` sRGB value, opaque.
    pub fn from_u32_rgb(v: u32) -> Self {
        Self::from_srgb8([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255])
    }

    /// True when the colour equals its own 8-bit sRGB quantisation bit for bit.
    pub fn is_srgb8_exact(self) -> bool {
        let q = Self::from_srgb8(self.to_srgb8());
        q.r.to_bits() == self.r.to_bits()
            && q.g.to_bits() == self.g.to_bits()
            && q.b.to_bits() == self.b.to_bits()
            && q.a.to_bits() == self.a.to_bits()
    }

    /// All four channels are finite.
    pub fn is_finite(self) -> bool {
        self.r.is_finite() && self.g.is_finite() && self.b.is_finite() && self.a.is_finite()
    }

    /// Each channel clamped to 0..1 (NaN becomes 0).
    pub fn clamped(self) -> Self {
        let c = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        Self {
            r: c(self.r),
            g: c(self.g),
            b: c(self.b),
            a: c(self.a),
        }
    }

    /// Oklab of the RGB part (alpha is dropped).
    pub fn to_oklab(self) -> Oklab {
        linear_to_oklab([self.r, self.g, self.b])
    }

    /// Linear RGBA from Oklab plus alpha (no clamping; see [`gamut_clip`]).
    pub fn from_oklab(lab: Oklab, alpha: f32) -> Self {
        let [r, g, b] = oklab_to_linear(lab);
        Self { r, g, b, a: alpha }
    }

    /// Component-wise linear interpolation (in linear light).
    pub fn lerp(self, other: Rgba, t: f32) -> Rgba {
        Rgba {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }
}

/// Linear sRGB to Oklab (Ottosson 2020 matrices, computed in f64).
pub fn linear_to_oklab(rgb: [f32; 3]) -> Oklab {
    let [r, g, b] = rgb.map(f64::from);
    let l = 0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b;
    let m = 0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b;
    let s = 0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b;
    let (l, m, s) = (libm::cbrt(l), libm::cbrt(m), libm::cbrt(s));
    Oklab {
        l: (0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s) as f32,
        a: (1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s) as f32,
        b: (0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s) as f32,
    }
}

/// Oklab to linear sRGB (may leave 0..1 for colours outside the sRGB gamut).
pub fn oklab_to_linear(lab: Oklab) -> [f32; 3] {
    let (ll, a, b) = (f64::from(lab.l), f64::from(lab.a), f64::from(lab.b));
    let l = ll + 0.396_337_777_4 * a + 0.215_803_757_3 * b;
    let m = ll - 0.105_561_345_8 * a - 0.063_854_172_8 * b;
    let s = ll - 0.089_484_177_5 * a - 1.291_485_548_0 * b;
    let (l, m, s) = (l * l * l, m * m * m, s * s * s);
    [
        (4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s) as f32,
        (-1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s) as f32,
        (-0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s) as f32,
    ]
}

impl Oklab {
    /// Oklab from components.
    pub const fn new(l: f32, a: f32, b: f32) -> Self {
        Self { l, a, b }
    }

    /// Polar form.
    pub fn to_oklch(self) -> Oklch {
        let (a, b) = (f64::from(self.a), f64::from(self.b));
        let c = libm::sqrt(a * a + b * b);
        let mut h = libm::atan2(b, a).to_degrees();
        if h < 0.0 {
            h += 360.0;
        }
        if h >= 360.0 {
            h -= 360.0;
        }
        Oklch {
            l: self.l,
            c: c as f32,
            h: h as f32,
        }
    }

    /// Linear interpolation in Oklab.
    pub fn lerp(self, o: Oklab, t: f32) -> Oklab {
        Oklab {
            l: self.l + (o.l - self.l) * t,
            a: self.a + (o.a - self.a) * t,
            b: self.b + (o.b - self.b) * t,
        }
    }

    /// Squared Euclidean distance (deltaE-ok squared).
    pub fn distance_sq(self, o: Oklab) -> f32 {
        let (dl, da, db) = (self.l - o.l, self.a - o.a, self.b - o.b);
        dl * dl + da * da + db * db
    }

    /// Euclidean distance (deltaE-ok).
    pub fn distance(self, o: Oklab) -> f32 {
        self.distance_sq(o).sqrt()
    }

    /// True when the colour lies inside the sRGB gamut (each linear channel in
    /// `[-eps, 1 + eps]`, `eps = 1e-5`).
    pub fn in_gamut(self) -> bool {
        const EPS: f32 = 1e-5;
        oklab_to_linear(self)
            .iter()
            .all(|&c| (-EPS..=1.0 + EPS).contains(&c))
    }
}

impl Oklch {
    /// Oklch from components (hue in degrees, any range; it is wrapped).
    pub fn new(l: f32, c: f32, h: f32) -> Self {
        Self {
            l,
            c,
            h: wrap_hue(h),
        }
    }

    /// Cartesian form.
    pub fn to_oklab(self) -> Oklab {
        let h = f64::from(self.h).to_radians();
        let c = f64::from(self.c);
        Oklab {
            l: self.l,
            a: (c * libm::cos(h)) as f32,
            b: (c * libm::sin(h)) as f32,
        }
    }
}

/// Wrap a hue in degrees into `[0, 360)`; NaN becomes 0.
pub fn wrap_hue(h: f32) -> f32 {
    if !h.is_finite() {
        return 0.0;
    }
    let w = h.rem_euclid(360.0);
    if w >= 360.0 { 0.0 } else { w }
}

/// Map a colour into the sRGB gamut keeping its lightness and hue and lowering its chroma
/// (bisection, 32 steps). Lightness is clamped to 0..1 first; non-finite input becomes black.
/// Colours already in gamut are returned unchanged.
pub fn gamut_clip(lab: Oklab) -> Oklab {
    if !(lab.l.is_finite() && lab.a.is_finite() && lab.b.is_finite()) {
        return Oklab::new(0.0, 0.0, 0.0);
    }
    if lab.l <= 0.0 {
        return Oklab::new(0.0, 0.0, 0.0);
    }
    if lab.l >= 1.0 {
        return Oklab::new(1.0, 0.0, 0.0);
    }
    if lab.in_gamut() {
        return lab;
    }
    let lch = lab.to_oklch();
    let (mut lo, mut hi) = (0.0f32, lch.c);
    for _ in 0..32 {
        let mid = 0.5 * (lo + hi);
        if (Oklch { c: mid, ..lch }).to_oklab().in_gamut() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Oklch { c: lo, ..lch }.to_oklab()
}

/// Gamut-clip an Oklab colour and return it as linear RGBA with every channel in 0..1.
pub fn oklab_to_rgba_clipped(lab: Oklab, alpha: f32) -> Rgba {
    Rgba::from_oklab(gamut_clip(lab), alpha).clamped()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn srgb8_round_trip_is_exact_for_every_code() {
        for v in 0..=255u8 {
            let c = Rgba::from_srgb8([v, v, v, v]);
            assert_eq!(c.to_srgb8(), [v, v, v, v]);
            assert!(c.is_srgb8_exact());
        }
    }

    #[test]
    fn transfer_endpoints_and_midpoint() {
        assert_eq!(srgb_decode(0.0), 0.0);
        assert!((srgb_decode(1.0) - 1.0).abs() < 1e-6);
        assert!((srgb_encode(1.0) - 1.0).abs() < 1e-6);
        // sRGB 0.5 is linear 0.21404
        assert!((srgb_decode(0.5) - 0.214_041).abs() < 1e-5);
        assert!((srgb_encode(0.214_041) - 0.5).abs() < 1e-5);
    }

    #[test]
    fn oklab_reference_values() {
        // White, black and the primaries from Ottosson's reference table.
        let w = linear_to_oklab([1.0, 1.0, 1.0]);
        assert!((w.l - 1.0).abs() < 1e-4 && w.a.abs() < 1e-4 && w.b.abs() < 1e-4);
        let k = linear_to_oklab([0.0, 0.0, 0.0]);
        assert_eq!(k, Oklab::new(0.0, 0.0, 0.0));
        let r = linear_to_oklab([1.0, 0.0, 0.0]);
        assert!((r.l - 0.627_955).abs() < 1e-4, "{r:?}");
        assert!((r.a - 0.224_863).abs() < 1e-4);
        assert!((r.b - 0.125_846).abs() < 1e-4);
        let b = linear_to_oklab([0.0, 0.0, 1.0]);
        assert!((b.l - 0.452_014).abs() < 1e-4, "{b:?}");
        assert!((b.b + 0.311_528).abs() < 1e-4);
    }

    #[test]
    fn hex_parse_and_format() {
        assert_eq!(Rgba::from_hex("#ffffff").ok(), Some(Rgba::WHITE));
        assert_eq!(Rgba::from_hex("000").ok(), Some(Rgba::BLACK));
        let c = Rgba::from_hex("#3D8BFD").expect("hex");
        assert_eq!(c.to_hex(), "#3d8bfd");
        assert_eq!(
            Rgba::from_hex("#11223344").expect("hex").to_hex(),
            "#11223344"
        );
        assert_eq!(Rgba::from_u32_rgb(0x3d8bfd), c);
        for bad in ["", "#12", "#12345", "#gggggg", "#1234567", "#ééé", "#+12"] {
            assert!(Rgba::from_hex(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn clamp_lerp_finite() {
        let c = Rgba::new(-1.0, 2.0, f32::NAN, 0.5).clamped();
        assert_eq!(c, Rgba::new(0.0, 1.0, 0.0, 0.5));
        assert!(!Rgba::new(f32::INFINITY, 0.0, 0.0, 1.0).is_finite());
        assert_eq!(
            Rgba::BLACK.lerp(Rgba::WHITE, 0.25),
            Rgba::new(0.25, 0.25, 0.25, 1.0)
        );
        assert_eq!(Rgba::rgb(0.1, 0.2, 0.3).a, 1.0);
        let m = Oklab::new(0.0, 0.0, 0.0).lerp(Oklab::new(1.0, 0.2, -0.2), 0.5);
        assert_eq!(m, Oklab::new(0.5, 0.1, -0.1));
        assert!((Oklab::new(0.0, 0.0, 0.0).distance(Oklab::new(0.0, 0.3, 0.4)) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn hue_wrapping() {
        assert_eq!(wrap_hue(370.0), 10.0);
        assert_eq!(wrap_hue(-10.0), 350.0);
        assert_eq!(wrap_hue(f32::NAN), 0.0);
        assert_eq!(Oklch::new(0.5, 0.1, 720.0).h, 0.0);
    }

    #[test]
    fn gamut_clip_cases() {
        let inside = Rgba::rgb(0.2, 0.4, 0.6).to_oklab();
        assert_eq!(gamut_clip(inside), inside);
        let out = Oklch::new(0.7, 0.4, 140.0).to_oklab();
        assert!(!out.in_gamut());
        let c = gamut_clip(out);
        assert!(c.in_gamut());
        let (a, b) = (out.to_oklch(), c.to_oklch());
        assert_eq!(a.l, b.l);
        assert!((a.h - b.h).abs() < 1e-3 && b.c < a.c && b.c > 0.05);
        assert_eq!(
            gamut_clip(Oklab::new(1.5, 0.1, 0.1)),
            Oklab::new(1.0, 0.0, 0.0)
        );
        assert_eq!(
            gamut_clip(Oklab::new(-0.5, 0.1, 0.1)),
            Oklab::new(0.0, 0.0, 0.0)
        );
        assert_eq!(
            gamut_clip(Oklab::new(f32::NAN, 0.0, 0.0)),
            Oklab::new(0.0, 0.0, 0.0)
        );
        let rgba = oklab_to_rgba_clipped(out, 0.5);
        assert!(
            [rgba.r, rgba.g, rgba.b]
                .iter()
                .all(|v| (0.0..=1.0).contains(v))
        );
        assert_eq!(rgba.a, 0.5);
    }

    proptest! {
        #[test]
        fn linear_oklab_round_trip(r in 0.0f32..1.0, g in 0.0f32..1.0, b in 0.0f32..1.0) {
            let lab = Rgba::rgb(r, g, b).to_oklab();
            prop_assert!(lab.in_gamut());
            let back = Rgba::from_oklab(lab, 1.0);
            prop_assert!((back.r - r).abs() < 2e-5 && (back.g - g).abs() < 2e-5 && (back.b - b).abs() < 2e-5);
        }

        #[test]
        fn oklch_round_trip(r in 0.0f32..1.0, g in 0.0f32..1.0, b in 0.0f32..1.0) {
            let lab = Rgba::rgb(r, g, b).to_oklab();
            let lch = lab.to_oklch();
            prop_assert!((0.0..360.0).contains(&lch.h));
            let back = lch.to_oklab();
            prop_assert!(back.distance(lab) < 1e-6);
        }

        #[test]
        fn srgb8_hex_round_trip(r: u8, g: u8, b: u8, a: u8) {
            let c = Rgba::from_srgb8([r, g, b, a]);
            prop_assert_eq!(c.to_srgb8(), [r, g, b, a]);
            prop_assert_eq!(Rgba::from_hex(&c.to_hex()).ok(), Some(c));
        }

        #[test]
        fn gamut_clip_always_in_gamut(l in -0.2f32..1.2, c in 0.0f32..0.5, h in 0.0f32..360.0) {
            let lab = gamut_clip(Oklch::new(l, c, h).to_oklab());
            prop_assert!(lab.in_gamut());
        }
    }
}
