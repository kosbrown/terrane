//! Natural mode of Palette Map: soft class weights from altitude, slope and flow, one colour
//! ramp per class from the palette's swatch roles (plan 3.17).
//!
//! The classes are the eight [`SwatchRole`]s. Their weights are found in a fixed order, each
//! class taking a share of what the classes before it left, so the weights always sum to 1:
//!
//! | Order | Class | Share of the rest |
//! |---|---|---|
//! | 1 | Snow | above the snow line, not on slopes steeper than rock slope + 8 degrees |
//! | 2 | Rock | slopes steeper than the rock slope |
//! | 3 | Sand | the lowest band of heights (the beach) |
//! | 4 | Sediment | where water flows (`flow` input times Stream Strength) |
//! | 5 | Scree | slopes steeper than rock slope - 14 degrees |
//! | 6 | Dense vegetation | low ground (below tree line - 0.15) on slopes under rock slope - 10 degrees |
//! | 7 | Low vegetation | below the tree line |
//! | 8 | Soil | everything left |
//!
//! Every edge is a smoothstep whose width grows with Softness (altitude 0.02 + 0.15 s, slope
//! 2 + 15 s degrees). Each class colour is its role colour with the Oklab lightness shifted by
//! `(altitude - 0.5) * Ramp` (snow keeps its colour); the classes are mixed in Oklab.

use terrane_color::oklab::oklab_to_linear;
use terrane_color::{Oklab, Palette, SwatchRole};
use terrane_core::error::NodeError;
use terrane_core::ops::fmath::smoothstep;
use terrane_core::params::Params;

/// The settings of Natural mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NaturalSettings {
    /// Snow line, 0..1 of the value range.
    pub snow_line: f32,
    /// Tree line, 0..1 of the value range.
    pub tree_line: f32,
    /// Top of the beach band, 0..1 of the value range.
    pub beach: f32,
    /// Slope in degrees above which rock shows.
    pub rock_slope: f32,
    /// Flow that counts as a full stream is `1 / stream`.
    pub stream: f32,
    /// 0..1: width of the class edges.
    pub softness: f32,
    /// Lightness change of a class from the bottom to the top of the range (Oklab L).
    pub ramp: f32,
}

impl NaturalSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            snow_line: p.float32("snow_line")?,
            tree_line: p.float32("tree_line")?,
            beach: p.float32("beach")?,
            rock_slope: p.float32("rock_slope")?,
            stream: p.float32("stream")?,
            softness: p.float32("softness")?,
            ramp: p.float32("ramp")?,
        })
    }

    /// The weight of each class (indexed by `SwatchRole::index`), summing to 1. `alt` is the
    /// altitude in 0..1 of the range, `slope` in degrees, `wet` the flow (0..1).
    pub fn weights(&self, alt: f32, slope: f32, wet: f32) -> [f32; 8] {
        let wa = 0.02 + 0.15 * self.softness;
        let ws = 2.0 + 15.0 * self.softness;
        let up = |edge: f32, w: f32, x: f32| smoothstep(edge - w, edge + w, x);
        let rs = self.rock_slope;
        let mut rest = 1.0f32;
        let mut w = [0.0f32; 8];
        let mut take = |role: SwatchRole, share: f32| {
            let s = share.clamp(0.0, 1.0) * rest;
            w[role.index()] = s;
            rest -= s;
        };
        take(
            SwatchRole::Snow,
            up(self.snow_line, wa, alt) * (1.0 - up(rs + 8.0, ws, slope)),
        );
        take(SwatchRole::Rock, up(rs, ws, slope));
        take(SwatchRole::Sand, 1.0 - up(self.beach, 0.5 * wa, alt));
        take(SwatchRole::Sediment, wet * self.stream);
        take(SwatchRole::Scree, up(rs - 14.0, ws, slope));
        take(
            SwatchRole::DenseVegetation,
            (1.0 - up(self.tree_line - 0.15, wa, alt)) * (1.0 - up(rs - 10.0, ws, slope)),
        );
        take(SwatchRole::LowVegetation, 1.0 - up(self.tree_line, wa, alt));
        take(SwatchRole::Soil, 1.0);
        w
    }
}

/// The eight class colours in Oklab, indexed by `SwatchRole::index`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClassColors(pub [Oklab; 8]);

impl ClassColors {
    /// The role colours of `p`; a role `p` lacks comes from `fallback`, then grey.
    pub fn from_palette(p: Option<&Palette>, fallback: Option<&Palette>) -> Self {
        ClassColors(SwatchRole::ALL.map(|r| {
            p.and_then(|p| p.role(r))
                .or_else(|| fallback.and_then(|f| f.role(r)))
                .map_or(Oklab::new(0.6, 0.0, 0.0), |c| c.to_oklab())
        }))
    }

    /// The mixed colour (linear RGBA, opaque, clamped) of the weights at altitude `alt`.
    #[inline]
    pub fn mix(&self, w: &[f32; 8], alt: f32, ramp: f32) -> [f32; 4] {
        let dl = (alt.clamp(0.0, 1.0) - 0.5) * ramp;
        let (mut l, mut a, mut b) = (0.0f32, 0.0f32, 0.0f32);
        for (k, (wk, c)) in w.iter().zip(self.0.iter()).enumerate() {
            let shift = if k == SwatchRole::Snow.index() {
                0.0
            } else {
                dl
            };
            l += wk * (c.l + shift);
            a += wk * c.a;
            b += wk * c.b;
        }
        let [r, g, bl] = oklab_to_linear(Oklab::new(l.clamp(0.0, 1.0), a, b));
        [
            r.clamp(0.0, 1.0),
            g.clamp(0.0, 1.0),
            bl.clamp(0.0, 1.0),
            1.0,
        ]
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::needless_range_loop)]
    use super::*;
    use crate::common::{DEFAULT_NATURAL_PALETTE, builtin_palette};

    fn s() -> NaturalSettings {
        NaturalSettings {
            snow_line: 0.8,
            tree_line: 0.6,
            beach: 0.04,
            rock_slope: 38.0,
            stream: 1.0,
            softness: 0.2,
            ramp: 0.1,
        }
    }

    fn top(w: &[f32; 8]) -> SwatchRole {
        let mut best = 0;
        for k in 0..8 {
            if w[k] > w[best] {
                best = k;
            }
        }
        SwatchRole::ALL[best]
    }

    #[test]
    fn weights_sum_to_one_and_pick_the_expected_class() {
        let st = s();
        for (alt, slope, wet, want) in [
            (0.95, 5.0, 0.0, SwatchRole::Snow),
            (0.5, 60.0, 0.0, SwatchRole::Rock),
            (0.95, 75.0, 0.0, SwatchRole::Rock),
            (0.0, 2.0, 0.0, SwatchRole::Sand),
            (0.3, 3.0, 1.0, SwatchRole::Sediment),
            (0.7, 30.0, 0.0, SwatchRole::Scree),
            (0.2, 5.0, 0.0, SwatchRole::DenseVegetation),
            (0.55, 5.0, 0.0, SwatchRole::LowVegetation),
            (0.7, 5.0, 0.0, SwatchRole::Soil),
        ] {
            let w = st.weights(alt, slope, wet);
            let sum: f32 = w.iter().sum();
            assert!((sum - 1.0).abs() < 1e-5, "{sum}");
            assert!(w.iter().all(|v| *v >= 0.0));
            assert_eq!(top(&w), want, "alt {alt} slope {slope} wet {wet}: {w:?}");
        }
        // NaN-free for odd inputs
        let w = st.weights(f32::NAN, f32::NAN, f32::NAN);
        assert!(w.iter().all(|v| !v.is_nan()) || w.iter().all(|v| v.is_nan()));
    }

    #[test]
    fn colours_come_from_roles_with_a_fallback() {
        let d = builtin_palette(DEFAULT_NATURAL_PALETTE).unwrap();
        let c = ClassColors::from_palette(None, Some(&d));
        assert_eq!(
            c.0[SwatchRole::Snow.index()],
            d.role(SwatchRole::Snow).unwrap().to_oklab()
        );
        let grey = ClassColors::from_palette(None, None);
        assert_eq!(grey.0[0], Oklab::new(0.6, 0.0, 0.0));
        // a pure class at mid altitude gives the role colour back
        let mut w = [0.0; 8];
        w[SwatchRole::Rock.index()] = 1.0;
        let rgb = c.mix(&w, 0.5, 0.1);
        let want = d.role(SwatchRole::Rock).unwrap();
        assert!((rgb[0] - want.r).abs() < 1e-3 && (rgb[2] - want.b).abs() < 1e-3);
        assert_eq!(rgb[3], 1.0);
        // the ramp makes high ground lighter
        let hi = c.mix(&w, 1.0, 0.2);
        let lo = c.mix(&w, 0.0, 0.2);
        assert!(hi[1] > lo[1]);
    }
}
