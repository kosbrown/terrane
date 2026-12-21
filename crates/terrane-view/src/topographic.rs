//! The Topographic display mode: a classic topographic map draped on the terrain. Owner: V2
//! (user request, 2026-12-20).
//!
//! Per pixel (`shaders/topographic.wgsl`, `v2_topographic`):
//! 1. **Tint.** Land takes a soft hypsometric tint by height from sea level to the top; below
//!    the world sea level the sea tint by depth; a viewed water depth (View > Water) the map's
//!    water blue. The colours are the Map Sheet node's topographic style
//!    (`terrane_color::topographic`), the land tint mixed over the paper as on the sheet (a
//!    little stronger, [`TINT_MIX`]). Tints and contours follow a generalised height (a page
//!    level four times coarser than the pixel), as the lines of a printed map.
//! 2. **Relief.** The Map Sheet's soft hillshade on land: three lights 60 degrees apart around
//!    the sun's azimuth at 45 degrees elevation (flat ground keeps its tint; lit slopes brighten
//!    only a little, so pale tints do not wash out), a little sky visibility (AO) on top, so the
//!    shape still reads in 3D.
//! 3. **Contours.** Brown lines every contour interval ([`crate::modes::ContourStyle`]); every
//!    n-th line (major, index) wider and darker; depth lines in blue under the sea; the
//!    coastline at sea level.
//!
//! [`TopographicLook`] holds the colours; [`TopographicLook::uniform`] packs them with the
//! frame's height levels into the shader's `Topographic` block (bind group 1).

use terrane_color::topographic as colors;

/// Entries of the land tint table in the uniform (the shader interpolates between them).
pub const LAND_STOPS: usize = 16;
/// Opacity of depth lines under the sea (Map Sheet).
const DEPTH_ALPHA: f32 = 0.8;
/// How much of the land tint shows over the paper: more than on the printed sheet
/// (`colors::TINT_MIX`), so the height bands still read on screen under the relief shading.
pub const TINT_MIX: f32 = 0.85;

/// The colours of the Topographic mode (linear RGB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopographicLook {
    /// Land tint over the paper, lowest land first, spaced evenly over the land heights.
    pub land: [[f32; 3]; LAND_STOPS],
    pub sea_shallow: [f32; 3],
    pub sea_deep: [f32; 3],
    /// Plain contours and their opacity.
    pub contour: [f32; 4],
    /// Major (index) contours and their opacity.
    pub index: [f32; 4],
    /// Depth lines under the sea and their opacity.
    pub depth: [f32; 4],
    pub coast: [f32; 3],
    pub water: [f32; 3],
}

impl Default for TopographicLook {
    fn default() -> Self {
        Self::new()
    }
}

impl TopographicLook {
    /// The Map Sheet's topographic colours.
    pub fn new() -> Self {
        let gradient = colors::land_gradient().expect("the topographic land stops are valid");
        let paper = colors::linear(colors::PAPER);
        let land = std::array::from_fn(|i| {
            let c = gradient.sample(i as f32 / (LAND_STOPS - 1) as f32);
            mix(paper, [c.r, c.g, c.b], TINT_MIX)
        });
        let with_alpha = |c: [f32; 3], a: f32| [c[0], c[1], c[2], a];
        TopographicLook {
            land,
            sea_shallow: colors::linear(colors::SEA[0]),
            sea_deep: colors::linear(colors::SEA[1]),
            contour: with_alpha(colors::linear(colors::CONTOUR), colors::CONTOUR_ALPHA),
            index: with_alpha(
                colors::linear(colors::INDEX_CONTOUR),
                colors::INDEX_CONTOUR_ALPHA,
            ),
            depth: with_alpha(colors::linear(colors::DEPTH_CONTOUR), DEPTH_ALPHA),
            coast: colors::linear(colors::COAST),
            water: colors::linear(colors::WATER),
        }
    }

    /// Land tint at `t` (0 = lowest land, 1 = top): the shader's table look-up on the CPU.
    pub fn land_tint(&self, t: f32) -> [f32; 3] {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let x = t * (LAND_STOPS - 1) as f32;
        let i = (x.floor() as usize).min(LAND_STOPS - 2);
        mix(self.land[i], self.land[i + 1], x - i as f32)
    }

    /// The shader block for a terrain whose heights span `heights`, with the sea at
    /// `sea_level` and contours every `interval` metres.
    pub(crate) fn uniform(
        &self,
        heights: (f32, f32),
        sea_level: f32,
        interval: f32,
    ) -> TopographicUniform {
        let rgb = |c: [f32; 3]| [c[0], c[1], c[2], 1.0];
        let levels = TopographicLevels::new(heights, sea_level, interval);
        TopographicUniform {
            land: self.land.map(rgb),
            sea_shallow: rgb(self.sea_shallow),
            sea_deep: rgb(self.sea_deep),
            contour: self.contour,
            index: self.index,
            depth: self.depth,
            coast: rgb(self.coast),
            water: rgb(self.water),
            levels: [
                levels.sea_level,
                levels.land_low,
                levels.land_span,
                levels.depth_span,
            ],
        }
    }
}

/// The heights the tints run over (metres).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TopographicLevels {
    pub sea_level: f32,
    /// Lowest land: sea level, or the lowest height when the terrain is all above the sea.
    pub land_low: f32,
    /// From the lowest land to the top (at least 1 mm).
    pub land_span: f32,
    /// Depth at the deep end of the sea tint: the deepest point, at least four contour
    /// intervals (Map Sheet), so a shallow sea stays pale.
    pub depth_span: f32,
}

impl TopographicLevels {
    /// The levels of a terrain whose heights span `heights`.
    pub fn new(heights: (f32, f32), sea_level: f32, interval: f32) -> Self {
        let (low, high) = heights;
        let land_low = low.max(sea_level);
        TopographicLevels {
            sea_level,
            land_low,
            land_span: (high - land_low).max(1e-3),
            depth_span: (sea_level - low).max(4.0 * interval).max(1e-3),
        }
    }
}

/// The `Topographic` block of overlay.wgsl `Features` (every member 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct TopographicUniform {
    pub land: [[f32; 4]; LAND_STOPS],
    pub sea_shallow: [f32; 4],
    pub sea_deep: [f32; 4],
    pub contour: [f32; 4],
    pub index: [f32; 4],
    pub depth: [f32; 4],
    pub coast: [f32; 4],
    pub water: [f32; 4],
    pub levels: [f32; 4],
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
    }

    #[test]
    fn land_tint_is_the_map_sheet_tint_over_the_paper() {
        let look = TopographicLook::new();
        let gradient = colors::land_gradient().expect("gradient");
        let paper = colors::linear(colors::PAPER);
        for t in [0.0, 1.0 / 15.0, 0.4, 1.0] {
            let c = gradient.sample(t);
            let want = mix(paper, [c.r, c.g, c.b], TINT_MIX);
            // Exact on the table's stops, within a hair between them.
            let tol = if (t * 15.0).fract() == 0.0 {
                1e-6
            } else {
                5e-3
            };
            let got = look.land_tint(t);
            assert!(
                got.iter().zip(want).all(|(x, y)| (x - y).abs() < tol),
                "{t}: {got:?} vs {want:?}"
            );
        }
    }

    #[test]
    fn land_tint_clamps_outside_the_range() {
        let look = TopographicLook::new();
        assert!(close(look.land_tint(-3.0), look.land[0]));
        assert!(close(look.land_tint(7.0), look.land[LAND_STOPS - 1]));
        assert!(close(look.land_tint(f32::NAN), look.land[0]));
    }

    #[test]
    fn index_contours_are_darker_than_plain_ones() {
        let look = TopographicLook::new();
        let sum = |c: [f32; 4]| c[0] + c[1] + c[2];
        assert!(sum(look.index) < sum(look.contour));
        assert!(look.index[3] > look.contour[3]);
        // Brown: more red than blue.
        assert!(look.contour[0] > look.contour[2] && look.index[0] > look.index[2]);
    }

    #[test]
    fn land_starts_at_sea_level_when_the_terrain_reaches_below_it() {
        let l = TopographicLevels::new((-200.0, 1800.0), 0.0, 100.0);
        assert_eq!(l.land_low, 0.0);
        assert_eq!(l.land_span, 1800.0);
        assert_eq!(l.depth_span, 400.0);
        let deep = TopographicLevels::new((-2000.0, 100.0), 0.0, 100.0);
        assert_eq!(deep.depth_span, 2000.0);
    }

    #[test]
    fn a_terrain_above_the_sea_uses_its_own_range() {
        let l = TopographicLevels::new((300.0, 1300.0), 0.0, 50.0);
        assert_eq!(l.land_low, 300.0);
        assert_eq!(l.land_span, 1000.0);
        // Flat or all-sea terrains keep a positive span.
        let flat = TopographicLevels::new((5.0, 5.0), 0.0, 1.0);
        assert!(flat.land_span > 0.0);
        let sunk = TopographicLevels::new((-50.0, -10.0), 0.0, 1.0);
        assert!(sunk.land_span > 0.0 && sunk.depth_span == 50.0);
    }

    #[test]
    fn uniform_packs_colours_and_levels() {
        let look = TopographicLook::new();
        let u = look.uniform((-100.0, 900.0), 0.0, 50.0);
        assert_eq!(u.levels, [0.0, 0.0, 900.0, 200.0]);
        assert_eq!(u.land[0][3], 1.0);
        assert_eq!(u.contour, look.contour);
        assert_eq!(
            std::mem::size_of::<TopographicUniform>(),
            (LAND_STOPS + 8) * 16
        );
    }
}
