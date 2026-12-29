//! `datamaps.coastal_fetch`: how far the wind can blow over open water to each point of a
//! coast (wave exposure).
//!
//! **Method.** For every water cell the node casts `directions` rays and walks each one until it
//! meets land or the maximum fetch. The result is the *effective fetch* of the US Army Corps of
//! Engineers, Shore Protection Manual (1984), chapter 3: with a wind direction, the
//! cosine-weighted mean `sum(F_i cos a_i) / sum(cos a_i)` of the radials `F_i` within
//! [`WIND_HALF_ARC_DEG`] of the wind (`a_i` is the angle between radial and wind); with no wind
//! direction, the plain mean of all radials. (The manual's construction weights the numerator
//! by `cos^2 a`, which gives less than the fetch on open water; this node keeps a true weighted
//! mean, so a uniform fetch `F` gives `F`.) High values mark open, wave-exposed coast; low
//! values mark sheltered bays. Land cells inside the shore band take the value of the nearest
//! water cell, so beach width, cliff erosion, sand and colour can read it on the shore.
//!
//! Water is the `water` mask (>= 0.5) when it is wired, else the ground below the world's sea
//! level.
//!
//! **Ray walk.** A ray walks a world-aligned maximum pyramid of the land map
//! ([`terrane_light::pyramid::MaxPyramid`], the structure the horizon scan of Occlusion uses):
//! at each point it takes the largest pyramid cell that is all water and jumps to that cell's
//! exit. The walk is exact (a land pixel is never skipped) and every crossing time is computed
//! from the ray origin and the crossed grid line, so the first land pixel and its entry
//! distance do not depend on which cells a tile can see.
//!
//! **Directions.** Ray `i` of `n` points at the compass bearing `(i + r) * 360 / n`, where the
//! rotation `r` is interleaved over 4 x 4 blocks of pixels with the ordered pattern of the
//! horizon scan ([`terrane_light::horizon::rotation_fraction`]), and a 5 x 5 average over the
//! water pixels (weights `[0.5, 1, 1, 1, 0.5] / 4` per axis, which averages the 4 x 4 pattern
//! exactly on open water) removes the pattern. So 16 rays per pixel act like 256 around a small
//! neighbourhood: the shadows of small islands become soft fans, not sharp lines. No ray of any
//! rotation runs along a grid axis or diagonal, where a ray from a pixel centre would pass
//! exactly through pixel corners.
//!
//! **Far field** (the scheme of Occlusion). The full-resolution walk stays inside the node's
//! halo: at most [`terrane_light::horizon::BUILD_HALO_PX`] pixels, less when the maximum fetch is
//! shorter. Beyond that reach, a ray goes on through the coarse world field
//! (`context_inputs = ["height", "water"]`, `ctx.coarse`) with the same walk. A ray that leaves
//! every known field counts as open water up to the maximum fetch (the sea goes on beyond the
//! map edge). A tile therefore equals the direct result at the same context resolution.
//!
//! Outputs: `fetch` (Scalar, metres, 0 on land outside the shore band) and `exposure` (Mask,
//! `fetch / max_fetch`). CPU only.

use crate::common::{input, number, on_region};
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::{EvalCtx, NO_SEA_NOTICE};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, FAR_FIELD_TILE_TOL, Node};
use terrane_core::ops::{distance, fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_light::horizon::{BUILD_HALO_PX, ROTATION_4X4};
use terrane_light::pyramid::MaxPyramid;

/// Half-width in degrees of the arc of radials around the wind direction that count (Shore
/// Protection Manual 1984: radials within 45 degrees on either side of the wind).
pub const WIND_HALF_ARC_DEG: f64 = 45.0;

/// Radius in pixels of the masked average that removes the interleaved rotation pattern.
pub const BLUR_RADIUS_PX: u32 = 2;

/// Weights of the 5 x 5 average per axis: `[0.5, 1, 1, 1, 0.5] / 4` sums the 4 x 4 rotation
/// pattern exactly once (the horizon scan's blur).
const BLUR_WEIGHTS: [f32; 5] = [0.125, 0.25, 0.25, 0.25, 0.125];

/// Largest shore band in pixels (the band's halo; a wider band in metres is cut to this many
/// pixels on fine grids).
pub const MAX_BAND_PX: u32 = 64;

/// Pyramid levels above the base used by the walk (cells up to 4096 pixels).
const MAX_EXTRA_LEVELS: u32 = 12;

/// A `water` mask value at or above this is water.
pub const WATER_THRESHOLD: f32 = 0.5;

/// The walk finds the cell a point is in a tiny step past the crossing (in pixels), so a point
/// on a grid line belongs to the cell the ray is entering.
const PROBE_STEP_PX: f64 = 1e-6;

/// A safety limit on the cells one ray visits (an exact walk needs far fewer).
const MAX_WALK_CELLS: u32 = 1 << 20;

const WIND_ON: Cond = Cond::Is {
    param: "use_wind",
    value: CondValue::Bool(true),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "directions",
        "Directions",
        ParamKind::Int {
            min: 8,
            max: 32,
            default: 16,
        },
    )
    .help("How many rays each water point casts, evenly spread around the compass. More rays give smoother maps behind islands, but take longer."),
    number(
        "max_fetch",
        "Max Fetch",
        (100.0, 500_000.0),
        (1000.0, 30_000.0),
        10_000.0,
        Unit::Metres,
    )
    .help("The longest distance over open water that counts, in metres. A ray that meets no land before it counts this much. Exposure is the fetch divided by this."),
    ParamSpec::new("use_wind", "Wind Direction", ParamKind::Bool { default: false })
        .help("Weights the rays around one wind direction (the effective fetch). Off: the plain mean of all directions."),
    ParamSpec::new("wind_from", "Wind From", ParamKind::Angle { default: 270.0 })
        .visible_when(WIND_ON)
        .help("Compass direction the wind comes from, in degrees: 0 north, 90 east, 180 south, 270 west. Coasts that face it get the highest values.")
        .mutation(0.5),
    number(
        "shore_band",
        "Shore Band",
        (0.0, 5000.0),
        (0.0, 1000.0),
        200.0,
        Unit::Metres,
    )
    .help("Land within this distance of the water takes the value of the nearest water point, in metres, so beaches and cliffs can use the map. 0 leaves all land at 0."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Measures how far the wind can blow over open water to each point of a coast. High values mark open, wave-exposed coast, low values sheltered bays. Water is the wired water mask, or the ground below sea level.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("water", "Water", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("fetch", "Fetch", PortKind::Scalar),
        OutputSpec::new("exposure", "Exposure", PortKind::Mask),
    ],
    // Bypassed, the node passes a wired water mask through as the exposure.
    primary: Some(("water", "exposure")),
    locality: Locality::Halo,
    context_inputs: &["height", "water"],
    // Measured 4.9 us/px on one core (16 directions, 10 km, half water; handoff note).
    cost: NodeCost {
        ns_per_px: 5000.0,
        mem_layers: 4,
    },
    ..NodeSpec::new("datamaps.coastal_fetch", "Coastal Fetch", "datamaps")
};

/// Rule 4 bound of Coastal Fetch (RMS of the range, 128 against 256 box-filtered). The map
/// steps from the fetch to 0 at every coast and at the edge of the shore band, and these edges
/// move by up to a pixel when the resolution halves; the harness's water pattern (ponds about
/// 1 km across) is all edges, and the average that removes the rotation pattern spans 4 pixels
/// at both resolutions. Measured 0.130 (0.105 before that average was added, 0.068 of it
/// without the shore band), so the bound is 0.15 (see the handoff note).
pub const FETCH_COHERENCE_RMS: f32 = 0.15;

/// The settings of one Coastal Fetch evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub directions: u32,
    pub max_fetch_m: f64,
    /// Compass bearing the wind comes from, if the rays are weighted around it.
    pub wind_from_deg: Option<f64>,
    pub shore_band_m: f64,
}

impl Settings {
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        let directions = p.int("directions")?.clamp(8, 32) as u32;
        let max_fetch_m = p.float("max_fetch")?;
        if !(max_fetch_m.is_finite() && max_fetch_m > 0.0) {
            return Err(NodeError::bad_param(
                "max_fetch",
                "Coastal Fetch: Max Fetch must be a positive distance",
            ));
        }
        let wind_from_deg = if p.bool("use_wind")? {
            Some(p.angle_deg("wind_from")?)
        } else {
            None
        };
        Ok(Settings {
            directions,
            max_fetch_m,
            wind_from_deg,
            shore_band_m: p.float("shore_band")?.max(0.0),
        })
    }

    /// The shore band in pixels at pixel size `px` (at most [`MAX_BAND_PX`]).
    pub fn band_px(&self, px: f64) -> u32 {
        if self.shore_band_m <= 0.0 {
            return 0;
        }
        distance::halo_px(self.shore_band_m, px).min(MAX_BAND_PX)
    }

    /// The pixels around the request whose own fetch the request reads: the shore band and
    /// the radius of the average.
    pub fn wet_margin_px(&self, px: f64) -> u32 {
        self.band_px(px) + BLUR_RADIUS_PX
    }

    /// The node's halo in pixels: [`Settings::wet_margin_px`], the full-resolution reach of
    /// the rays and two pixels of margin, at most [`BUILD_HALO_PX`] (and never less than the
    /// wet margin plus two).
    pub fn halo_px(&self, px: f64) -> u32 {
        if !(px > 0.0 && px.is_finite()) {
            return 0;
        }
        let wet = self.wet_margin_px(px);
        let reach = (self.max_fetch_m / px).ceil().min(1.0e6) as u32;
        wet.saturating_add(reach)
            .saturating_add(2)
            .min(BUILD_HALO_PX)
            .max(wet + 2)
    }

    /// How far (pixels) a ray walks on the full-resolution field inside a halo of `halo_px`:
    /// every pixel it can touch from a pixel of the wet margin lies inside the halo.
    pub fn fine_reach_px(&self, px: f64, halo_px: u32) -> f64 {
        halo_px.saturating_sub(self.wet_margin_px(px) + 2) as f64
    }
}

/// The node.
pub struct CoastalFetch;

impl Node for CoastalFetch {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        Settings::read(p)
            .map(|s| crate::common::halo_m_of(s.halo_px(px), px))
            .unwrap_or(0.0)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let out = ctx.region();
        let s = Settings::read(ctx.p())?;
        let sea_level = ctx.world().sea_level;
        let halo = s.halo_px(out.px);
        let fine_region = out.expand_px(halo);
        let wired_water = ctx.field("water").is_some();
        let land = land_map(
            input(ctx, "height")?,
            ctx.field("water"),
            sea_level,
            fine_region,
        )?;
        if !wired_water && ctx.has_no_sea(input(ctx, "height")?.data()) {
            ctx.warn(NO_SEA_NOTICE.into());
        }
        let coarse_land = if wired_water {
            ctx.coarse("water")
                .map(|w| land_map(w, Some(w), sea_level, w.region))
        } else {
            ctx.coarse("height")
                .map(|h| land_map(h, None, sea_level, h.region))
        }
        .transpose()?;
        ctx.cancelled()?;
        let cancel = ctx.cancel_handle();
        let walker = FetchWalker::new(&s, &land, coarse_land.as_ref(), halo)?;
        let fetch = coastal_fetch(&walker, &land, out, s.band_px(out.px), cancel.as_deref())?;
        ctx.cancelled()?;
        let inv_max = 1.0 / s.max_fetch_m;
        let exposure = crate::common::map1(FieldKind::Mask, Unit::None, &fetch, |f| {
            crate::common::unit01((f as f64 * inv_max) as f32)
        });
        ctx.set("fetch", fetch);
        ctx.set("exposure", exposure);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: crate::occlusion::FAR_FIELD_TEST_SIZE,
            far_field: true,
            coherence_rms: Some(FETCH_COHERENCE_RMS),
            tile_tol: FAR_FIELD_TILE_TOL,
            ..ConformanceCfg::for_locality(Locality::Halo)
        }
    }
}

/// The land map on `region`: 1 for land, 0 for water. Water is `water >= WATER_THRESHOLD` when
/// a water field is given, else `height < sea_level`. Non-finite values count as land.
pub fn land_map(
    height: &Field,
    water: Option<&Field>,
    sea_level: f32,
    region: Region,
) -> Result<Field, NodeError> {
    let (src, is_water): (&Field, fn(f32, f32) -> bool) = match water {
        Some(w) => (w, |v, _| v >= WATER_THRESHOLD),
        None => (height, |v, level| v < level),
    };
    let src = on_region(src, &region)?;
    let ch = src.channels as usize;
    let data = src.data();
    let mut land = Field::new(FieldKind::Mask, region);
    let w = region.w as usize;
    par::for_rows_mut(&mut land, |rows, band| {
        let start = rows.start as usize * w;
        for (i, o) in band.iter_mut().enumerate() {
            let v = data[(start + i) * ch];
            *o = if v.is_finite() && is_water(v, sea_level) {
                0.0
            } else {
                1.0
            };
        }
    });
    Ok(land)
}

/// Where a walk ended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WalkEnd {
    /// The ray entered a land cell at this distance (cells of the walked grid).
    Land(f64),
    /// The ray reached the end of the walk over water.
    Open,
    /// The ray left the known part of the grid.
    Unknown,
}

/// A land map with its world-aligned maximum pyramid, flattened for the walk: each level holds
/// one [`Cell`] state per pyramid cell.
pub struct LandGrid {
    px: f64,
    levels: Vec<Level>,
}

/// The state of a pyramid cell for the walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Cell {
    /// Every pixel of the cell is water.
    Water,
    /// The cell holds land.
    Land,
    /// The cell is not fully inside the land map.
    Unknown,
}

/// One pyramid level: cell states, the world cell index of its first cell, and its size.
struct Level {
    cells: Vec<Cell>,
    origin: [i64; 2],
    size: [i64; 2],
}

impl Level {
    /// The state of the level-`level` cell that holds world pixel `(wx, wy)`.
    #[inline]
    fn at(&self, level: usize, wx: i64, wy: i64) -> Cell {
        let x = (wx >> level) - self.origin[0];
        let y = (wy >> level) - self.origin[1];
        if x < 0 || y < 0 || x >= self.size[0] || y >= self.size[1] {
            return Cell::Unknown;
        }
        self.cells[(y * self.size[0] + x) as usize]
    }
}

impl LandGrid {
    /// The walk grid of a land map (1 land, 0 water): its world-aligned maximum pyramid, where
    /// only cells fully inside the map are known.
    pub fn new(land: &Field) -> Result<Self, NodeError> {
        let pyramid = MaxPyramid::build_levels(land, 0, MAX_EXTRA_LEVELS)?;
        let levels = (0..pyramid.len())
            .filter_map(|l| {
                let f = pyramid.level(l)?;
                let origin = f.region.world_px();
                let size = [f.region.w as i64, f.region.h as i64];
                let cells = (0..size[1])
                    .flat_map(|y| (0..size[0]).map(move |x| (x, y)))
                    .map(|(x, y)| {
                        let (cx, cy) = (origin[0] + x, origin[1] + y);
                        match pyramid.cell_max(l, cx, cy) {
                            Some(_) if !pyramid.full_cell(l, cx, cy) => Cell::Unknown,
                            Some(0.0) => Cell::Water,
                            Some(_) => Cell::Land,
                            None => Cell::Unknown,
                        }
                    })
                    .collect();
                Some(Level {
                    cells,
                    origin,
                    size,
                })
            })
            .collect();
        Ok(LandGrid {
            px: land.region.px,
            levels,
        })
    }

    /// The pixel size of the grid in metres.
    pub fn px(&self) -> f64 {
        self.px
    }

    /// Walks the ray `origin + frac + t * dir` (grid pixels; `origin` the world pixel index,
    /// `frac` the start point inside it, `dir` a unit vector) from `t0` to `t1`.
    pub fn walk(
        &self,
        origin: [i64; 2],
        frac: [f64; 2],
        dir: [f64; 2],
        t0: f64,
        t1: f64,
    ) -> WalkEnd {
        let mut t = t0;
        let mut level = 0usize;
        let top = self.levels.len().saturating_sub(1);
        for _ in 0..MAX_WALK_CELLS {
            if t >= t1 {
                return WalkEnd::Open;
            }
            let probe = t + PROBE_STEP_PX;
            let wx = origin[0] + (frac[0] + probe * dir[0]).floor() as i64;
            let wy = origin[1] + (frac[1] + probe * dir[1]).floor() as i64;
            match self
                .levels
                .first()
                .map_or(Cell::Unknown, |l| l.at(0, wx, wy))
            {
                Cell::Unknown => return WalkEnd::Unknown,
                Cell::Land => return WalkEnd::Land(t),
                Cell::Water => {}
            }
            level = self.largest_water_cell(wx, wy, level, top);
            let next = cell_exit(origin, frac, dir, wx, wy, level);
            // A crossing time never goes back; a degenerate step still moves on.
            t = if next > t { next } else { t + PROBE_STEP_PX };
        }
        WalkEnd::Open
    }

    /// The largest pyramid level whose cell around world pixel `(wx, wy)` (a water pixel) is
    /// all water, searched from the level of the previous step (`hint`).
    fn largest_water_cell(&self, wx: i64, wy: i64, hint: usize, top: usize) -> usize {
        let all_water = |l: usize| self.levels[l].at(l, wx, wy) == Cell::Water;
        let mut level = hint.min(top);
        while level > 0 && !all_water(level) {
            level -= 1;
        }
        while level < top && all_water(level + 1) {
            level += 1;
        }
        level
    }
}

/// The distance along the ray at which it leaves the level-`level` cell that holds world pixel
/// `(wx, wy)`: the nearer of the two crossings with the cell's far grid lines, each computed from
/// the ray origin and the line alone.
fn cell_exit(
    origin: [i64; 2],
    frac: [f64; 2],
    dir: [f64; 2],
    wx: i64,
    wy: i64,
    level: usize,
) -> f64 {
    let size = 1i64 << level;
    let axis = |w: i64, o: i64, f: f64, d: f64| -> f64 {
        let lo = ((w >> level) << level) - o;
        if d > 0.0 {
            ((lo + size) as f64 - f) / d
        } else if d < 0.0 {
            (lo as f64 - f) / d
        } else {
            f64::INFINITY
        }
    };
    axis(wx, origin[0], frac[0], dir[0]).min(axis(wy, origin[1], frac[1], dir[1]))
}

/// One ray: its unit direction (x east, y north) and its weight in the mean.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub dir: [f64; 2],
    pub weight: f64,
}

/// The rays of `directions` around the compass with rotation fraction `rotation` (0..1 of a
/// step), weighted for the wind (or all with weight 1). Rays with weight 0 are left out.
pub fn rays(directions: u32, wind_from_deg: Option<f64>, rotation: f64) -> Vec<Ray> {
    let n = directions.max(1);
    let step = 360.0 / n as f64;
    (0..n)
        .filter_map(|i| {
            let bearing = (i as f64 + rotation) * step;
            let (s, c) = fmath::sin_cos64(fmath::to_radians64(bearing));
            let weight = match wind_from_deg {
                None => 1.0,
                Some(wind) => {
                    let off =
                        ((bearing - wind).rem_euclid(360.0) + 180.0).rem_euclid(360.0) - 180.0;
                    if off.abs() <= WIND_HALF_ARC_DEG {
                        fmath::cos64(fmath::to_radians64(off))
                    } else {
                        0.0
                    }
                }
            };
            (weight > 0.0).then_some(Ray {
                dir: [s, c],
                weight,
            })
        })
        .collect()
}

/// The rays of one rotation and the sum of their weights.
struct RaySet {
    rays: Vec<Ray>,
    weight_sum: f64,
}

/// Everything one evaluation needs to measure the fetch of a water cell.
pub struct FetchWalker {
    fine: LandGrid,
    coarse: Option<LandGrid>,
    /// One ray set per entry of [`ROTATION_4X4`].
    ray_sets: Vec<RaySet>,
    max_fetch_m: f64,
    /// Full-resolution reach of a ray in fine pixels.
    fine_reach_px: f64,
}

impl FetchWalker {
    /// `land` is the fine land map (the request plus `halo_px`); `coarse_land` the coarse world
    /// land map, if any.
    pub fn new(
        s: &Settings,
        land: &Field,
        coarse_land: Option<&Field>,
        halo_px: u32,
    ) -> Result<Self, NodeError> {
        let mut ray_sets = Vec::with_capacity(ROTATION_4X4.len());
        for &k in &ROTATION_4X4 {
            let rays = rays(s.directions, s.wind_from_deg, (k as f64 + 0.5) / 16.0);
            let weight_sum = rays.iter().map(|r| r.weight).sum::<f64>();
            if weight_sum <= 0.0 {
                return Err(NodeError::bad_param(
                    "directions",
                    "Coastal Fetch: no ray lies near the wind direction; use more directions",
                ));
            }
            ray_sets.push(RaySet { rays, weight_sum });
        }
        Ok(FetchWalker {
            fine: LandGrid::new(land)?,
            coarse: coarse_land.map(LandGrid::new).transpose()?,
            ray_sets,
            max_fetch_m: s.max_fetch_m,
            fine_reach_px: s.fine_reach_px(land.region.px, halo_px),
        })
    }

    /// The effective fetch in metres of the water cell at world pixel `(wx, wy)` of the fine
    /// grid, with the rays of that pixel's rotation (before the average that removes the
    /// rotation pattern).
    pub fn fetch_at(&self, wx: i64, wy: i64) -> f32 {
        let set = &self.ray_sets[(wy & 3) as usize * 4 + (wx & 3) as usize];
        let sum: f64 = set
            .rays
            .iter()
            .map(|r| r.weight * self.ray_fetch(wx, wy, r.dir))
            .sum();
        (sum / set.weight_sum) as f32
    }

    /// The fetch of one ray in metres: the full-resolution walk, then the coarse field.
    fn ray_fetch(&self, wx: i64, wy: i64, dir: [f64; 2]) -> f64 {
        let px = self.fine.px();
        let max_px = self.max_fetch_m / px;
        let fine_end = self.fine_reach_px.min(max_px);
        match self.fine.walk([wx, wy], [0.5, 0.5], dir, 0.0, fine_end) {
            WalkEnd::Land(t) => return t * px,
            WalkEnd::Open if fine_end >= max_px => return self.max_fetch_m,
            WalkEnd::Open | WalkEnd::Unknown => {}
        }
        let Some(coarse) = &self.coarse else {
            return self.max_fetch_m;
        };
        let cpx = coarse.px();
        let ux = (wx as f64 + 0.5) * px / cpx;
        let uy = (wy as f64 + 0.5) * px / cpx;
        let (ox, oy) = (ux.floor(), uy.floor());
        let t0 = fine_end * px / cpx;
        let t1 = self.max_fetch_m / cpx;
        match coarse.walk([ox as i64, oy as i64], [ux - ox, uy - oy], dir, t0, t1) {
            WalkEnd::Land(t) => t * cpx,
            WalkEnd::Open | WalkEnd::Unknown => self.max_fetch_m,
        }
    }
}

/// The fetch map on `out` (Scalar, metres). Water cells get their effective fetch, averaged
/// over the water cells around them to remove the rotation pattern; land cells within
/// `band_px` pixels of water take the value of the nearest water cell (ties: the first in a
/// fixed order of offsets), other land 0. `land` must cover `out` grown by the halo.
pub fn coastal_fetch(
    walker: &FetchWalker,
    land: &Field,
    out: Region,
    band_px: u32,
    cancel: Option<&AtomicBool>,
) -> Result<Field, NodeError> {
    let wet_region = out.expand_px(band_px);
    let raw = raw_fetch(walker, land, wet_region.expand_px(BLUR_RADIUS_PX), cancel)?;
    let wet = masked_average(&raw, wet_region);
    if is_cancelled(cancel) {
        return Err(NodeError::Cancelled);
    }
    let shore = if band_px > 0 {
        Some(shore_distance(
            on_region(land, &wet_region)?.as_ref(),
            out,
            band_px,
        )?)
    } else {
        None
    };
    let offsets = band_offsets(band_px);
    let band_m = band_px as f32 * out.px as f32;
    let mut fetch = Field::new(FieldKind::Scalar, out).with_unit(Unit::Metres);
    let (ow, ww) = (out.w as usize, wet_region.w as usize);
    let wet_data = wet.data();
    par::for_rows_mut(&mut fetch, |rows, band| {
        for (r, y) in rows.enumerate() {
            if is_cancelled(cancel) {
                return;
            }
            for x in 0..ow {
                let at = (x as i64 + band_px as i64, y as i64 + band_px as i64);
                let own = wet_data[at.1 as usize * ww + at.0 as usize];
                let near_water = || {
                    shore
                        .as_ref()
                        .is_some_and(|d| d.data()[y as usize * ow + x] < band_m)
                };
                band[r * ow + x] = if own.is_finite() {
                    own
                } else if near_water() {
                    nearest_water_value(wet_data, ww, at, &offsets)
                } else {
                    0.0
                };
            }
        }
    });
    if is_cancelled(cancel) {
        return Err(NodeError::Cancelled);
    }
    Ok(fetch)
}

fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

/// The fetch of every water cell of `region` before the average (NaN on land).
fn raw_fetch(
    walker: &FetchWalker,
    land: &Field,
    region: Region,
    cancel: Option<&AtomicBool>,
) -> Result<Field, NodeError> {
    let land = on_region(land, &region)?;
    let land_data = land.data();
    let mut raw = Field::new(FieldKind::Scalar, region);
    let [x0, y0] = region.world_px();
    let w = region.w as usize;
    par::for_rows_mut(&mut raw, |rows, band| {
        for (r, y) in rows.enumerate() {
            if is_cancelled(cancel) {
                return;
            }
            for x in 0..w {
                band[r * w + x] = if land_data[y as usize * w + x] > 0.0 {
                    f32::NAN
                } else {
                    walker.fetch_at(x0 + x as i64, y0 + y as i64)
                };
            }
        }
    });
    if is_cancelled(cancel) {
        return Err(NodeError::Cancelled);
    }
    Ok(raw)
}

/// The 5 x 5 average ([`BLUR_WEIGHTS`]) of the finite values of `raw` around each finite cell
/// of `out` (`raw` covers `out` grown by [`BLUR_RADIUS_PX`]); non-finite cells (land) stay NaN.
fn masked_average(raw: &Field, out: Region) -> Field {
    let r = BLUR_RADIUS_PX as usize;
    let rw = raw.region.w as usize;
    let src = raw.data();
    let mut avg = Field::new(FieldKind::Scalar, out);
    let w = out.w as usize;
    par::for_rows_mut(&mut avg, |rows, band| {
        for (row, y) in rows.enumerate() {
            for x in 0..w {
                let centre = src[(y as usize + r) * rw + x + r];
                band[row * w + x] = if centre.is_finite() {
                    let (mut sum, mut weight) = (0.0f32, 0.0f32);
                    for (dy, wy) in BLUR_WEIGHTS.iter().enumerate() {
                        let line = &src[(y as usize + dy) * rw + x..][..BLUR_WEIGHTS.len()];
                        for (v, wx) in line.iter().zip(&BLUR_WEIGHTS) {
                            if v.is_finite() {
                                sum += wx * wy * v;
                                weight += wx * wy;
                            }
                        }
                    }
                    sum / weight
                } else {
                    f32::NAN
                };
            }
        }
    });
    avg
}

/// Distance in metres from each pixel of `out` to the nearest water pixel, capped at the band
/// (`land` is 0 on water and covers `out` grown by `band_px`).
fn shore_distance(land: &Field, out: Region, band_px: u32) -> Result<Field, NodeError> {
    let water = crate::common::map1(FieldKind::Mask, Unit::None, land, |v| 1.0 - v);
    distance::edt_banded(&water, out, 0.5, band_px as f64 * out.px)
}

/// The offsets `(dx, dy)` with `dx^2 + dy^2 < band_px^2`, nearest first; ties in a fixed order
/// (then by `dy`, then by `dx`).
fn band_offsets(band_px: u32) -> Vec<(i64, i64)> {
    let b = band_px as i64;
    let mut v: Vec<(i64, i64)> = (-b..=b)
        .flat_map(|dy| (-b..=b).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| dx * dx + dy * dy < b * b)
        .collect();
    v.sort_by_key(|&(dx, dy)| (dx * dx + dy * dy, dy, dx));
    v
}

/// The fetch of the nearest water cell of `wet` (row width `w`) around `(cx, cy)`, 0 if none
/// lies within the offsets.
fn nearest_water_value(wet: &[f32], w: usize, (cx, cy): (i64, i64), offsets: &[(i64, i64)]) -> f32 {
    let h = (wet.len() / w.max(1)) as i64;
    for &(dx, dy) in offsets {
        let (x, y) = (cx + dx, cy + dy);
        if x < 0 || y < 0 || x >= w as i64 || y >= h {
            continue;
        }
        let v = wet[y as usize * w + x as usize];
        if v.is_finite() {
            return v;
        }
    }
    0.0
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;

    fn defaults() -> Params {
        Params::normalize(PARAMS, &Params::new()).unwrap()
    }

    /// Runs the node on `r` with a height field from `height(wx, wy)` (world pixel centres in
    /// metres) over the region plus halo; returns (fetch, exposure).
    fn run(p: &Params, r: Region, height: impl Fn(f64, f64) -> f32) -> (Field, Field) {
        let s = Settings::read(p).unwrap();
        let hr = r.expand_px(s.halo_px(r.px));
        let h = Field::from_fn(FieldKind::Height, hr, |x, y, _| {
            let c = hr.pixel_center(x as i64, y as i64);
            height(c.x, c.y)
        });
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", h);
        b.run(&CoastalFetch).unwrap();
        (
            b.output_field("fetch").unwrap().as_ref().clone(),
            b.output_field("exposure").unwrap().as_ref().clone(),
        )
    }

    #[test]
    fn the_centre_of_a_round_lake_has_the_radius_as_fetch() {
        // Lake of radius 300 m on 10 m pixels, centred on a pixel centre; the rays end at the
        // first land pixel, so the mean is the radius within a pixel.
        let px = 10.0;
        let radius = 300.0;
        let (cx, cy) = (105.0, 105.0);
        let r = Region::on_grid(px, 0, 0, 21, 21);
        for dirs in [8, 16, 32] {
            let p = defaults()
                .with("directions", ParamValue::Int(dirs))
                .with("max_fetch", ParamValue::Float(2000.0));
            let (fetch, exposure) = run(&p, r, |x, y| {
                let d = ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt();
                if d < radius { -5.0 } else { 20.0 }
            });
            let f = fetch.get(10, 10, 0).unwrap() as f64;
            assert!((f - radius).abs() <= px, "{dirs} rays: {f} m");
            let e = exposure.get(10, 10, 0).unwrap() as f64;
            assert!((e - f / 2000.0).abs() < 1e-6, "{e}");
        }
    }

    #[test]
    fn open_water_reaches_the_maximum_and_dry_land_is_zero() {
        let r = Region::on_grid(20.0, 3, -4, 12, 10);
        let p = defaults().with("max_fetch", ParamValue::Float(500.0));
        let (fetch, exposure) = run(&p, r, |_, _| -1.0);
        assert!(fetch.data().iter().all(|v| *v == 500.0));
        assert!(exposure.data().iter().all(|v| *v == 1.0));
        let (fetch, _) = run(&p, r, |_, _| 1.0);
        assert!(fetch.data().iter().all(|v| *v == 0.0));
        assert_eq!(fetch.unit, Unit::Metres);
    }

    /// A coast with the sea in the south (y < 0), a narrow headland reaching 400 m out to sea
    /// at x = 0 .. 60 m and a bay cut 400 m into the land at x = 600 .. 800 m.
    fn headland_and_bay(x: f64, y: f64) -> f32 {
        let headland = (0.0..60.0).contains(&x) && y > -400.0;
        let bay = (600.0..800.0).contains(&x) && y < 400.0;
        let land = (y >= 0.0 && !bay) || headland;
        if land { 10.0 } else { -10.0 }
    }

    #[test]
    fn a_headland_is_more_exposed_than_a_bay() {
        let px = 10.0;
        let r = Region::on_grid(px, -20, -60, 110, 110);
        let p = defaults().with("max_fetch", ParamValue::Float(3000.0));
        let (_, exposure) = run(&p, r, headland_and_bay);
        let at = |x: f64, y: f64| {
            let (ix, iy) = ((x / px) as i64 + 20, (y / px) as i64 + 60);
            exposure.get(ix as u32, iy as u32, 0).unwrap()
        };
        // Water just off the headland tip against water at the head of the bay.
        let tip = at(30.0, -415.0);
        let bay_head = at(700.0, 385.0);
        assert!(tip > bay_head + 0.2, "tip {tip}, bay {bay_head}");
        // Land inside the shore band takes the value of the nearest water.
        let tip_land = at(30.0, -385.0);
        let bay_land = at(700.0, 415.0);
        assert!(tip_land > 0.0 && bay_land > 0.0);
        assert!(tip_land > bay_land + 0.2, "tip {tip_land}, bay {bay_land}");
        // Land beyond the band is 0.
        assert_eq!(at(300.0, 400.0), 0.0);
    }

    #[test]
    fn the_wind_direction_weights_the_rays_around_it() {
        // An east-west channel 100 m wide: the fetch is long towards the west and east, short
        // towards the north and south.
        let px = 10.0;
        let r = Region::on_grid(px, 0, -1, 4, 2);
        let channel = |_: f64, y: f64| if y.abs() < 50.0 { -3.0 } else { 3.0 };
        let base = defaults().with("max_fetch", ParamValue::Float(2000.0));
        let west = base
            .clone()
            .with("use_wind", ParamValue::Bool(true))
            .with("wind_from", ParamValue::Angle(270.0));
        let north = west.clone().with("wind_from", ParamValue::Angle(0.0));
        let f = |p: &Params| run(p, r, channel).0.get(1, 1, 0).unwrap();
        let (all, w, n) = (f(&base), f(&west), f(&north));
        assert!(w > 3.0 * n, "west {w}, north {n}");
        assert!(w > all && all > n, "west {w}, all {all}, north {n}");
    }

    #[test]
    fn rays_avoid_the_diagonals_and_weight_by_the_cosine() {
        // Every direction count and every rotation of the 4 x 4 pattern.
        for n in 8..=32 {
            for k in 0..16 {
                let rs = rays(n, None, (k as f64 + 0.5) / 16.0);
                assert_eq!(rs.len(), n as usize);
                for r in &rs {
                    assert!((r.dir[0].abs() - r.dir[1].abs()).abs() > 1e-3, "{n}: {r:?}");
                    assert!(r.dir[0].abs() > 1e-3 && r.dir[1].abs() > 1e-3, "{n}: {r:?}");
                }
            }
        }
        // 16 rays at 11.25 + 22.5 k degrees; wind from 0: the rays at +-11.25 and +-33.75.
        let rs = rays(16, Some(0.0), 0.5);
        assert_eq!(rs.len(), 4);
        let w: Vec<f64> = rs.iter().map(|r| r.weight).collect();
        assert!(w.iter().all(|w| *w > 0.8 && *w <= 1.0));
        // The ray towards the wind points north (+y).
        assert!(rs.iter().all(|r| r.dir[1] > 0.0));
    }

    #[test]
    fn the_walk_is_exact_through_large_water_cells() {
        // One land pixel far out on a 512 px water grid, hit by an axis-near ray: the walk
        // jumps through big cells and still stops at that pixel's edge.
        let r = Region::on_grid(1.0, 0, 0, 512, 512);
        let land = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            if x == 400 && y == 10 { 1.0 } else { 0.0 }
        });
        let g = LandGrid::new(&land).unwrap();
        let dir = [1.0, 0.0];
        match g.walk([3, 10], [0.5, 0.5], dir, 0.0, 1000.0) {
            WalkEnd::Land(t) => assert!((t - 396.5).abs() < 1e-9, "{t}"),
            e => panic!("{e:?}"),
        }
        assert_eq!(
            g.walk([3, 11], [0.5, 0.5], dir, 0.0, 1000.0),
            WalkEnd::Unknown
        );
        assert_eq!(g.walk([3, 11], [0.5, 0.5], dir, 0.0, 100.0), WalkEnd::Open);
    }

    #[test]
    fn halo_and_reach() {
        let s = Settings {
            directions: 16,
            max_fetch_m: 1000.0,
            wind_from_deg: None,
            shore_band_m: 100.0,
        };
        assert_eq!(s.band_px(10.0), 10);
        assert_eq!(s.wet_margin_px(10.0), 10 + BLUR_RADIUS_PX);
        assert_eq!(s.halo_px(10.0), 10 + BLUR_RADIUS_PX + 100 + 2);
        assert_eq!(s.fine_reach_px(10.0, s.halo_px(10.0)), 100.0);
        assert_eq!(s.halo_px(1.0), BUILD_HALO_PX);
        assert_eq!(s.band_px(1.0), MAX_BAND_PX);
        assert_eq!(s.halo_px(0.0), 0);
        let no_band = Settings {
            shore_band_m: 0.0,
            ..s
        };
        assert_eq!(no_band.band_px(10.0), 0);
        // A coarse grid needs only a few pixels.
        assert!(s.halo_px(512.0) <= 8);
    }

    #[test]
    fn a_wired_water_mask_replaces_the_sea_level() {
        let r = Region::on_grid(10.0, 0, 0, 8, 8);
        let p = defaults().with("max_fetch", ParamValue::Float(300.0));
        let s = Settings::read(&p).unwrap();
        let hr = r.expand_px(s.halo_px(10.0));
        // Dry ground everywhere, but the mask says water: open water.
        let h = Field::filled(FieldKind::Height, hr, 50.0);
        let w = Field::filled(FieldKind::Mask, hr, 0.8);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", h)
            .input("water", w);
        b.run(&CoastalFetch).unwrap();
        let f = b.output_field("fetch").unwrap();
        assert!(f.data().iter().all(|v| *v == 300.0));
    }

    #[test]
    fn the_coarse_field_reaches_beyond_the_halo() {
        // Water everywhere near; a coarse land wall 3 km east. Without the coarse field the
        // eastward rays run to the maximum; with it they stop at the wall.
        let px = 10.0;
        let r = Region::on_grid(px, 0, 0, 4, 4);
        let p = defaults()
            .with("max_fetch", ParamValue::Float(8000.0))
            .with("use_wind", ParamValue::Bool(true))
            .with("wind_from", ParamValue::Angle(90.0));
        let s = Settings::read(&p).unwrap();
        let hr = r.expand_px(s.halo_px(px));
        assert!(s.fine_reach_px(px, s.halo_px(px)) * px < 3000.0);
        let h = Field::filled(FieldKind::Height, hr, -20.0);
        let cr = Region::on_grid(80.0, -100, -100, 200, 200);
        let coarse = Field::from_fn(FieldKind::Height, cr, |x, _, _| {
            let wx = (x as f64 - 100.0 + 0.5) * 80.0;
            if wx > 3000.0 { 50.0 } else { -20.0 }
        });
        let eval = |c: Option<Field>| {
            let mut b = MemBackend::new(&SPEC, r)
                .with_params(&p)
                .unwrap()
                .input("height", h.clone());
            if let Some(c) = c {
                b = b.coarse_input("height", c);
            }
            b.run(&CoastalFetch).unwrap();
            b.output_field("fetch").unwrap().get(1, 1, 0).unwrap()
        };
        assert_eq!(eval(None), 8000.0);
        let near = eval(Some(coarse));
        assert!(near > 3000.0 && near < 4500.0, "{near}");
    }
}
