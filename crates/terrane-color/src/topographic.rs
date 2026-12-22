//! The colours of the topographic map look, in one place for every place that draws it: the Map
//! Sheet node's "topographic" style (terrane-pack-carto) and the viewport's Topographic display
//! mode (terrane-view).
//!
//! Colours are written as sRGB hex and read as linear RGB with [`Rgba::from_u32_rgb`]. The
//! land tint runs from a soft green-beige at the lowest land through sand and tan to a light
//! brown-grey and near-white at the top; it is mixed over the paper by [`TINT_MIX`], so the map
//! keeps the pale look of a printed sheet.

use crate::error::Result;
use crate::gradient::Gradient;
use crate::oklab::Rgba;

/// Paper: the colour under everything.
pub const PAPER: u32 = 0xf4f1e8;
/// Land tint stops by height, low to high (spaced evenly, interpolated in Oklab).
pub const LAND: [u32; 6] = [0xa9c79a, 0xd3dba3, 0xe6d6a6, 0xd2b48f, 0xc4b3a4, 0xf2f2f0];
/// How much of the land tint shows over the paper (0 = plain paper, 1 = the full tint).
pub const TINT_MIX: f32 = 0.55;
/// Sea tint stops by depth, shallow to deep.
pub const SEA: [u32; 2] = [0xbfe0f2, 0x8ec0e4];
/// Plain contour lines and their opacity.
pub const CONTOUR: u32 = 0x9b6a3c;
pub const CONTOUR_ALPHA: f32 = 0.75;
/// Index (major) contour lines, darker than the plain ones, and their opacity.
pub const INDEX_CONTOUR: u32 = 0x7a4a22;
pub const INDEX_CONTOUR_ALPHA: f32 = 0.95;
/// Contours under the sea (depth lines) and their opacity.
pub const DEPTH_CONTOUR: u32 = 0x4f8cc4;
pub const DEPTH_CONTOUR_ALPHA: f32 = 0.8;
/// The sea tint reaches its deep end at least this many contour intervals under the sea level,
/// so a shallow sea stays pale.
pub const MIN_DEPTH_SPAN_INTERVALS: f32 = 4.0;
/// The coastline (the sea-level contour).
pub const COAST: u32 = 0x2b6aa8;
/// Lakes and rivers (a water mask or depth).
pub const WATER: u32 = 0x9ec9e9;
/// The edge of the water.
pub const WATER_LINE: u32 = 0x3b7bb8;
/// The coordinate grid.
pub const GRID: u32 = 0x48698a;
/// Labels.
pub const TEXT: u32 = 0x3a2a1a;

/// A hex colour of this module as linear RGB.
pub fn linear(hex: u32) -> [f32; 3] {
    let c = Rgba::from_u32_rgb(hex);
    [c.r, c.g, c.b]
}

/// Depth (metres) at the deep end of the sea tint for a terrain whose lowest point is
/// `lowest`, with contours every `interval` metres: the deepest point, at least
/// [`MIN_DEPTH_SPAN_INTERVALS`] intervals.
pub fn depth_span(sea_level: f32, lowest: f32, interval: f32) -> f32 {
    (sea_level - lowest).max(MIN_DEPTH_SPAN_INTERVALS * interval)
}

/// The land tint as a gradient over 0 (lowest land) ... 1 (highest), before the paper mix.
pub fn land_gradient() -> Result<Gradient> {
    let colors: Vec<Rgba> = LAND.iter().map(|&h| Rgba::from_u32_rgb(h)).collect();
    Gradient::from_colors_even(&colors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn land_runs_from_green_beige_to_near_white() {
        let g = land_gradient().expect("land gradient");
        let low = g.sample(0.0);
        let high = g.sample(1.0);
        // Low land is greener than it is red; the top is the lightest colour of the tint.
        assert!(low.g > low.r);
        let lum = |c: Rgba| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        for i in 0..=10 {
            assert!(lum(g.sample(i as f32 / 10.0)) <= lum(high) + 1e-6);
        }
    }

    #[test]
    fn a_shallow_sea_spans_at_least_four_intervals() {
        assert_eq!(depth_span(0.0, -2000.0, 100.0), 2000.0);
        assert_eq!(depth_span(0.0, -50.0, 100.0), 400.0);
        assert_eq!(depth_span(10.0, 200.0, 5.0), 20.0);
    }

    #[test]
    fn linear_decodes_srgb_hex() {
        assert_eq!(linear(0xffffff), [1.0, 1.0, 1.0]);
        assert_eq!(linear(0x000000), [0.0, 0.0, 0.0]);
        let p = linear(PAPER);
        assert!(p.iter().all(|v| (0.8..=1.0).contains(v)), "{p:?}");
        // Index contours are darker than plain ones.
        let sum = |c: [f32; 3]| c[0] + c[1] + c[2];
        assert!(sum(linear(INDEX_CONTOUR)) < sum(linear(CONTOUR)));
    }
}
