//! `datamaps.terrain_metrics`: three classic local measures of the ground at a chosen radius.
//!
//! - **Position index** (topographic position index, Weiss 2001, "Topographic position and
//!   landforms analysis", ESRI User Conference poster): the height of the pixel minus the mean
//!   height of the disc of the radius around it (the pixel included). Positive on hills and
//!   ridges, negative in valleys, 0 on any plane. The disc sum runs over per-row prefix sums in
//!   f64, so a pixel costs about two reads per disc row.
//! - **Ruggedness index** (terrain ruggedness index, Riley, DeGloria and Elliot 1999, "A
//!   terrain ruggedness index that quantifies topographic heterogeneity", Intermountain
//!   Journal of Sciences 5): `sqrt(sum (z_k - z_0)^2)` over the eight neighbours `z_k`. The
//!   paper uses the 3 x 3 neighbours; here the neighbours lie at the radius (at least one
//!   pixel; between pixels they are read bilinearly), so the value keeps its meaning at every
//!   resolution. On a plane of
//!   gradient `g` it is `sqrt 6 |g| d` with `d` the neighbour distance along an axis.
//! - **Rugosity** (surface ratio, Jenness 2004, "Calculating landscape surface area from
//!   digital elevation models", Wildlife Society Bulletin 32(3)): the 3-D area of the eight
//!   triangles between the pixel and each pair of adjacent neighbours, each cut to the part
//!   inside the pixel's cell (half of every edge, a quarter of the area), over the flat area of
//!   the cell. Neighbours at the radius as for the ruggedness index. On a plane it is
//!   `sqrt(1 + |g|^2)`, one over the cosine of the slope.
//!
//! The ruggedness index and rugosity read single pixels at the radius, which aliases fine
//! detail into a checker pattern; their ground is first smoothed by a Gaussian of
//! [`SMOOTHING_OF_RADIUS`] times the neighbour distance (a plane stays a plane).
//!
//! Halo = radius in pixels (plus the reach of the smoothing). Units: metres for the two indices, a ratio for rugosity. CPU only.

use crate::common::{channel0, input, number, on_region};
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::{blur, par};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Mode ids and labels (labels: docs/names.md, "Terrain Metrics modes").
pub const MODES: &[(&str, &str)] = &[
    ("position_index", "Position index"),
    ("ruggedness_index", "Ruggedness index"),
    ("rugosity", "Rugosity"),
];

/// Gaussian sigma of the smoothing before the ruggedness index and rugosity, as a fraction of
/// the neighbour distance: half the distance removes the checker pattern of detail between the
/// neighbours and keeps features of the radius.
pub const SMOOTHING_OF_RADIUS: f64 = 0.5;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: MODES,
            default: "position_index",
        },
    )
    .ui(UiHint::Dropdown)
    .help("Position index: height above (+) or below (-) the mean of the ground around, in metres. Ruggedness index: how much the height changes to the neighbours, in metres. Rugosity: true surface area over flat area, 1 on flat ground."),
    number(
        "radius",
        "Radius",
        (1.0, 20_000.0),
        (20.0, 2000.0),
        300.0,
        Unit::Metres,
    )
    .help("Size of the neighbourhood in metres: the disc of the position index, the distance to the neighbours of the other two."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Measures the ground around each pixel. Position index: how far a pixel lies above or below the mean of its surroundings (hills and ridges positive, valleys negative). Ruggedness index: how much the height changes from a pixel to its eight neighbours. Rugosity: the true surface area over the flat area. All three use the Radius as their scale.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("metric", "Metric", PortKind::Scalar)],
    locality: Locality::Halo,
    // Measured (tests/metrics.rs `speed_table`, 1024 px of 16 m, one thread, radius 300 m):
    // position index 75 ns/px (784 at 2000 m), ruggedness index 59, rugosity 116.
    cost: NodeCost {
        ns_per_px: 100.0,
        mem_layers: 3,
    },
    ..NodeSpec::new("datamaps.terrain_metrics", "Terrain Metrics", "datamaps")
};

/// The measure of the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    PositionIndex,
    RuggednessIndex,
    Rugosity,
}

/// The settings, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub metric: Metric,
    pub radius_m: f64,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let metric = match p.choice("mode")? {
            "position_index" => Metric::PositionIndex,
            "ruggedness_index" => Metric::RuggednessIndex,
            "rugosity" => Metric::Rugosity,
            other => {
                return Err(NodeError::bad_param(
                    "mode",
                    format!("Terrain Metrics: unknown mode `{other}`"),
                ));
            }
        };
        let radius_m = p.float("radius")?;
        if !(radius_m.is_finite() && radius_m > 0.0) {
            return Err(NodeError::bad_param(
                "radius",
                format!("Terrain Metrics: the radius must be above 0 m, got {radius_m}"),
            ));
        }
        Ok(Settings { metric, radius_m })
    }

    /// The radius in pixels at pixel size `px` (not rounded), at least one pixel.
    pub fn reach_px(&self, px: f64) -> f64 {
        let r = self.radius_m / px;
        if r.is_finite() { r.max(1.0) } else { 1.0 }
    }

    /// The whole pixels of margin the radius needs: [`Settings::reach_px`] rounded up (float
    /// noise below 1e-9 of a pixel is ignored).
    pub fn margin_px(&self, px: f64) -> u32 {
        (self.reach_px(px) - 1e-9)
            .ceil()
            .clamp(1.0, u32::MAX as f64) as u32
    }

    /// The Gaussian sigma of the smoothing at pixel size `px` (0 for the position index).
    pub fn smoothing_m(&self, px: f64) -> f64 {
        match self.metric {
            Metric::PositionIndex => 0.0,
            _ => SMOOTHING_OF_RADIUS * self.reach_px(px) * px,
        }
    }

    /// The halo in pixels: the radius plus the reach of the smoothing.
    pub fn halo_px(&self, px: f64) -> u32 {
        let sigma = self.smoothing_m(px);
        let blur_px = if sigma > 0.0 {
            blur::halo_px(sigma, px)
        } else {
            0
        };
        self.margin_px(px) + blur_px
    }

    /// The unit of the output.
    pub fn unit(&self) -> Unit {
        match self.metric {
            Metric::PositionIndex | Metric::RuggednessIndex => Unit::Metres,
            Metric::Rugosity => Unit::Ratio,
        }
    }
}

/// The Terrain Metrics node.
pub struct TerrainMetrics;

impl Node for TerrainMetrics {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        Settings::from_params(p)
            .map(|s| s.halo_px(px) as f64 * px)
            .unwrap_or(px)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let settings = Settings::from_params(ctx.p())?;
        let height = channel0(input(ctx, "height")?).into_owned();
        let cancel = ctx.cancel_handle();
        let metric = terrain_metric(&settings, &height, r, cancel.as_deref())?;
        ctx.cancelled()?;
        ctx.set("metric", metric);
        Ok(())
    }
}

/// The metric of `settings` on `out` from `height`, which must cover `out` grown by
/// [`Settings::halo_px`]. Stops early (the result is then incomplete) when `cancel` is set.
pub fn terrain_metric(
    settings: &Settings,
    height: &Field,
    out: Region,
    cancel: Option<&AtomicBool>,
) -> Result<Field, NodeError> {
    let reach = settings.reach_px(out.px);
    let margin = settings.margin_px(out.px);
    let grown = out.expand_px(margin);
    let sigma = settings.smoothing_m(out.px);
    let padded = if sigma > 0.0 {
        blur::gaussian(height, grown, sigma)?
    } else {
        on_region(height, &grown)?.into_owned()
    };
    let grid = Padded {
        z: padded.data(),
        w: padded.region.w as usize,
        margin: margin as usize,
    };
    let prefix = match settings.metric {
        Metric::PositionIndex => row_prefix_sums(&grid),
        _ => Vec::new(),
    };
    let disc = disc_rows(reach, margin);
    let ring = Ring::new(reach);
    let mut result = Field::new(FieldKind::Scalar, out).with_unit(settings.unit());
    let ow = out.w as usize;
    par::for_rows_mut(&mut result, |rows, band| {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return;
        }
        for (i, value) in band.iter_mut().enumerate() {
            let (x, y) = (i % ow, rows.start as usize + i / ow);
            *value = match settings.metric {
                Metric::PositionIndex => position_index(&grid, &prefix, &disc, x, y),
                Metric::RuggednessIndex => ruggedness_index(&grid, &ring, x, y),
                Metric::Rugosity => rugosity(&grid, &ring, x, y, out.px),
            };
        }
    });
    Ok(result)
}

/// The padded height grid: `margin` pixels around the output.
struct Padded<'a> {
    z: &'a [f32],
    w: usize,
    margin: usize,
}

impl Padded<'_> {
    /// The height at output pixel `(x, y)` moved by `(dx, dy)` whole pixels.
    #[inline]
    fn at(&self, x: usize, y: usize, dx: isize, dy: isize) -> f64 {
        let px = (x + self.margin) as isize + dx;
        let py = (y + self.margin) as isize + dy;
        self.z[py as usize * self.w + px as usize] as f64
    }

    /// The height at output pixel `(x, y)` moved by `tap`, interpolated bilinearly.
    #[inline]
    fn sample(&self, x: usize, y: usize, tap: &Tap) -> f64 {
        let row = |dy: isize| {
            let a = self.at(x, y, tap.ix, dy);
            if tap.tx > 0.0 {
                a + tap.tx * (self.at(x, y, tap.ix + 1, dy) - a)
            } else {
                a
            }
        };
        let lower = row(tap.iy);
        if tap.ty > 0.0 {
            lower + tap.ty * (row(tap.iy + 1) - lower)
        } else {
            lower
        }
    }
}

/// Inclusive prefix sums of every padded row, one leading 0 per row (`w + 1` values a row).
fn row_prefix_sums(grid: &Padded) -> Vec<f64> {
    let rows = grid.z.len() / grid.w;
    let mut out = vec![0.0f64; rows * (grid.w + 1)];
    for (src, dst) in grid
        .z
        .chunks_exact(grid.w)
        .zip(out.chunks_exact_mut(grid.w + 1))
    {
        let mut sum = 0.0f64;
        for (d, &v) in dst[1..].iter_mut().zip(src) {
            sum += v as f64;
            *d = sum;
        }
    }
    out
}

/// The rows of the disc of `reach` pixels: `(dy, half)` for every row `dy` within the
/// `margin` that the disc meets, the pixels `dx^2 + dy^2 <= reach^2` being `-half..=half`.
fn disc_rows(reach: f64, margin: u32) -> Vec<(isize, usize)> {
    let m = margin as isize;
    (-m..=m)
        .filter_map(|dy| {
            let left = reach * reach - (dy * dy) as f64;
            (left >= 0.0).then(|| (dy, (left.sqrt().floor() as usize).min(margin as usize)))
        })
        .collect()
}

/// Height minus the mean of the disc around output pixel `(x, y)`.
fn position_index(
    grid: &Padded,
    prefix: &[f64],
    disc: &[(isize, usize)],
    x: usize,
    y: usize,
) -> f32 {
    let stride = grid.w + 1;
    let cx = x + grid.margin;
    let cy = (y + grid.margin) as isize;
    let (mut sum, mut count) = (0.0f64, 0usize);
    for &(dy, half) in disc {
        let base = (cy + dy) as usize * stride;
        sum += prefix[base + cx + half + 1] - prefix[base + cx - half];
        count += 2 * half + 1;
    }
    (grid.at(x, y, 0, 0) - sum / count as f64) as f32
}

/// The eight neighbour directions in turning order (east, north-east, north, ...).
const RING: [(f64, f64); 8] = [
    (1.0, 0.0),
    (1.0, 1.0),
    (0.0, 1.0),
    (-1.0, 1.0),
    (-1.0, 0.0),
    (-1.0, -1.0),
    (0.0, -1.0),
    (1.0, -1.0),
];

/// A bilinear tap at a fractional offset: the lower whole offset and the weights of the next
/// pixel.
#[derive(Clone, Copy, Debug)]
struct Tap {
    ix: isize,
    iy: isize,
    tx: f64,
    ty: f64,
}

impl Tap {
    fn new(ox: f64, oy: f64) -> Self {
        let (fx, fy) = (ox.floor(), oy.floor());
        Tap {
            ix: fx as isize,
            iy: fy as isize,
            tx: ox - fx,
            ty: oy - fy,
        }
    }
}

/// The eight neighbours at `reach` pixels along the axes (the diagonals at `(+-reach,
/// +-reach)`), with their offsets in pixels.
struct Ring {
    taps: [Tap; 8],
    offsets: [(f64, f64); 8],
}

impl Ring {
    fn new(reach: f64) -> Self {
        let offsets = RING.map(|(dx, dy)| (dx * reach, dy * reach));
        Ring {
            taps: offsets.map(|(ox, oy)| Tap::new(ox, oy)),
            offsets,
        }
    }
}

/// `sqrt(sum (z_k - z_0)^2)` over the eight neighbours at the radius.
fn ruggedness_index(grid: &Padded, ring: &Ring, x: usize, y: usize) -> f32 {
    let z0 = grid.at(x, y, 0, 0);
    let sum: f64 = ring
        .taps
        .iter()
        .map(|tap| {
            let d = grid.sample(x, y, tap) - z0;
            d * d
        })
        .sum();
    sum.sqrt() as f32
}

/// Jenness' surface ratio with the neighbours of `ring` on a grid of `px_m` metres.
fn rugosity(grid: &Padded, ring: &Ring, x: usize, y: usize, px_m: f64) -> f32 {
    let z0 = grid.at(x, y, 0, 0);
    let corner = |k: usize| {
        let (ox, oy) = ring.offsets[k % 8];
        [
            ox * px_m,
            oy * px_m,
            grid.sample(x, y, &ring.taps[k % 8]) - z0,
        ]
    };
    let mut area = 0.0f64;
    for k in 0..8 {
        area += triangle_area(corner(k), corner(k + 1));
    }
    // Each triangle cut to the centre cell keeps a quarter of its area; the cell is the square
    // of the neighbour distance.
    let spacing_m = ring.offsets[0].0 * px_m;
    (0.25 * area / (spacing_m * spacing_m)) as f32
}

/// The area of the triangle between the origin and the points `a` and `b`.
fn triangle_area(a: [f64; 3], b: [f64; 3]) -> f64 {
    let c = [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ];
    0.5 * (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn pixels(disc: &[(isize, usize)]) -> usize {
        disc.iter().map(|(_, h)| 2 * h + 1).sum()
    }

    #[test]
    fn disc_rows_cover_the_disc() {
        assert_eq!(disc_rows(1.0, 1), vec![(-1, 0), (0, 1), (1, 0)]);
        // Gauss circle problem: N(10) = 317.
        assert_eq!(pixels(&disc_rows(10.0, 10)), 317);
        // A fractional reach: rows beyond it are left out.
        assert_eq!(pixels(&disc_rows(1.5, 2)), 9);
    }

    #[test]
    fn level_ground_has_ratio_one_and_no_ruggedness() {
        let z = vec![5.0f32; 25];
        let grid = Padded {
            z: &z,
            w: 5,
            margin: 2,
        };
        let ring = Ring::new(1.7);
        assert!((rugosity(&grid, &ring, 0, 0, 7.0) - 1.0).abs() < 1e-6);
        assert_eq!(ruggedness_index(&grid, &ring, 0, 0), 0.0);
    }

    #[test]
    fn bilinear_taps_are_exact_on_a_plane() {
        let z: Vec<f32> = (0..25)
            .map(|i| ((i % 5) * 2 + (i / 5) * 3) as f32)
            .collect();
        let grid = Padded {
            z: &z,
            w: 5,
            margin: 2,
        };
        // Centre (2, 2) has 10; 1.5 px east adds 3, 1.5 px north adds 4.5.
        let v = grid.sample(0, 0, &Tap::new(1.5, 1.5));
        assert!((v - 17.5).abs() < 1e-9, "{v}");
        let v = grid.sample(0, 0, &Tap::new(-2.0, 0.0));
        assert!((v - 6.0).abs() < 1e-9, "{v}");
    }

    #[test]
    fn reach_and_margin_follow_the_radius() {
        let s = Settings {
            metric: Metric::Rugosity,
            radius_m: 100.0,
        };
        assert_eq!(s.reach_px(40.0), 2.5);
        assert_eq!(s.margin_px(40.0), 3);
        assert_eq!(s.margin_px(10.0), 10);
        assert_eq!(s.reach_px(1000.0), 1.0);
        assert_eq!(s.margin_px(1000.0), 1);
        assert_eq!(s.unit(), Unit::Ratio);
    }
}
