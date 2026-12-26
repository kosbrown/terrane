//! `form3d.terrain_resynthesis` (Terrain Resynthesis): expands or reshuffles a height field from
//! its own patches (plan 3.10, package HL26).
//!
//! # Method
//!
//! Image quilting after Efros and Freeman 2001 ("Image Quilting for Texture Synthesis and
//! Transfer", SIGGRAPH), applied to terrain as in Guerin, Digne, Galin and Peytavie 2016
//! ("Sparse representation of terrains for procedural modeling", Computer Graphics Forum 35(2)),
//! who show that real elevation is well rebuilt from patches of a real DEM. The shared kernel is
//! `terrane_core::ops::quilt`.
//!
//! The *source* is a square-cornered part of the input (the whole world by default: a
//! reshuffle; a smaller part: an expansion of that part over the world). The world is covered by
//! a grid of square patches that overlap their neighbours. In a fixed raster order (south to
//! north, west to east) every patch takes the source window whose overlap with the patches
//! already placed differs least; a hashed pick among the near-best candidates gives variety.
//! The new patch joins the old ones along the minimum-error cut through the overlap, softened
//! by the feather. With Smooth Joins each patch is first lifted onto the terrain already placed
//! by a harmonic membrane (the differences on the old side of its cuts, spread over the patch),
//! and its large shapes are joined across the whole overlap (two bands); see `ops::quilt`.
//!
//! # Locality
//!
//! Global. `prepare` quilts at the simulation resolution S: it chooses every patch's source and
//! its cuts (the layout). `eval` (every level and tile) resamples the layout on the request
//! grid and copies the chosen source windows from the input at the request resolution, so the
//! fine detail of each source patch comes through (the coarse result at S, upsampled, plus the
//! source's own detail). The output at a world pixel depends only on that pixel and the layout:
//! tiles equal the whole.
//!
//! The source is read in full for every request (where a window lands depends on the data, and
//! `input_regions` cannot see the layout). To bound the read, the source is read at most
//! [`READ_CAP_PX`] pixels across; finer requests interpolate it (the detail above that size is
//! the source's own, smoothed). Outside the world the output repeats the nearest world edge.

use crate::common::{Cancel, int, number, seed_of};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, InputPlan, InputRequest, Node, SimState};
use terrane_core::ops::quilt::{self, Exemplar, QuiltCfg, QuiltLayout, SmoothJoins, SourceRect};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::{DRect, PX_RATIO_EPS, Region};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, framework::SIM_RES};
use terrane_core::world::WorldInfo;

/// Largest simulation resolution: the patch search grows with S squared times the candidates.
const MAX_SIM_RES: u32 = 4096;

/// The source is read at most this many pixels across its larger side (64 MiB of f32). Plan
/// 2.5 reads a Pull footprint above 8K at 8K anyway; half of that keeps a request cheap.
pub const READ_CAP_PX: f64 = 4096.0;

/// Read margin around the source, in read pixels: one for the bilinear neighbour, one for the
/// samples of a patch at the source edge, which can lie up to one pixel outside it.
const READ_MARGIN_PX: u32 = 2;

/// Smallest patch side in S pixels: below this a patch holds no shape worth matching.
const MIN_PATCH_PX: usize = 4;

/// Per cent to share.
const PERCENT: f64 = 100.0;

/// Tolerance of the membrane solves of Smooth Joins as a share of the input's height range:
/// 1e-4 of a 2 km range is 0.2 m, below what a hillshade at S shows.
const MEMBRANE_TOLERANCE: f32 = 1e-4;

/// Smallest membrane tolerance in metres (a flat input has no range).
const MIN_MEMBRANE_TOLERANCE_M: f32 = 1e-3;

/// Blur of the low band of Smooth Joins as a share of the overlap: shapes larger than about a
/// quarter of the overlap are joined across the whole overlap (`ops::quilt`, two bands).
const LOW_BAND_SHARE: f64 = 0.25;

static PARAMS: &[ParamSpec] = &[
    number(
        "patch",
        "Patch Size (%)",
        (2.0, 50.0),
        (5.0, 25.0),
        12.5,
        Unit::Percent,
    )
    .help(
        "Side of one patch in per cent of the world width. Large patches keep large landforms \
         whole; small patches mix the terrain more.",
    ),
    number(
        "overlap",
        "Overlap (%)",
        (10.0, 50.0),
        (15.0, 40.0),
        25.0,
        Unit::Percent,
    )
    .help(
        "How far neighbouring patches overlap, in per cent of the patch size. The join runs \
         inside the overlap along the path where the patches differ least; a wider overlap \
         finds a better path.",
    ),
    number(
        "feather",
        "Feather (%)",
        (0.0, 50.0),
        (0.0, 40.0),
        20.0,
        Unit::Percent,
    )
    .help(
        "Half the width of the soft join across the cut, in per cent of the overlap. 0 gives a \
         hard cut, which keeps the most detail.",
    ),
    number(
        "variety",
        "Variety",
        (0.0, 1.0),
        (0.0, 0.5),
        0.1,
        Unit::Ratio,
    )
    .help(
        "How much worse than the best match a patch may fit and still be chosen (0.1: up to \
         10 % more error). Higher values give more variety and less exact joins.",
    ),
    number(
        "height_matching",
        "Height Matching",
        (0.0, 1.0),
        (0.0, 1.0),
        0.5,
        Unit::Ratio,
    )
    .help(
        "How far a patch is moved up or down to meet its neighbours (1: by the whole mean \
         difference along the join). 0 keeps the heights of the source exactly; higher values \
         join better and may leave the input's height range.",
    ),
    ParamSpec::new(
        "smooth_joins",
        "Smooth Joins",
        ParamKind::Bool { default: true },
    )
    .help(
        "Removes the steps that remain along the joins: each patch is bent smoothly so that \
         it meets the terrain already placed, and its large shapes are blended across the \
         whole overlap. Off joins the patches by the cut alone.",
    ),
    int("candidates", "Candidates", 16, 16384, 1024).help(
        "Source places tried for each patch, spread evenly over the source; the best are then \
         refined. More candidates find better joins and take longer.",
    ),
    number(
        "source_size",
        "Source Size (%)",
        (25.0, 100.0),
        (25.0, 100.0),
        100.0,
        Unit::Percent,
    )
    .help(
        "Part of the input that patches are taken from, in per cent of the world side. 100 \
         reshuffles the whole terrain; a smaller value expands that part over the world.",
    ),
    number(
        "source_x",
        "Source Centre X (%)",
        (0.0, 100.0),
        (0.0, 100.0),
        50.0,
        Unit::Percent,
    )
    .help("East-west centre of the source part, in per cent of the world width."),
    number(
        "source_y",
        "Source Centre Y (%)",
        (0.0, 100.0),
        (0.0, 100.0),
        50.0,
        Unit::Percent,
    )
    .help("South-north centre of the source part, in per cent of the world height."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Picks another arrangement of patches."),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: MAX_SIM_RES as i64,
            default: 0,
        },
    )
    .help(
        "Grid size across the world on which the patches are chosen and joined. 0 uses the \
         project setting. The copy itself works at full resolution.",
    ),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Builds a new terrain from patches of the input terrain, for example a real DEM. \
           Patches are laid in rows; each takes the place of the source that fits its \
           neighbours best and joins them along the path where they differ least, so no seam \
           shows. With the whole input as the source the terrain is reshuffled; with a smaller \
           source that part is expanded over the world. Change the seed for another \
           arrangement.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Global {
        base_res: 256,
        default_res: 1024,
        max_res: MAX_SIM_RES,
    },
    primary: Some(("height", "height")),
    // Up to four patches, one bilinear read and the bilinear correction per pixel: 183 ns/px
    // on one thread (measured under load, handoff note HL26). `prepare` at S = 1024 with the
    // defaults takes 10 to 16 s (2 to 4 s without Smooth Joins).
    cost: NodeCost {
        ns_per_px: 180.0,
        mem_layers: 3,
    },
    ..NodeSpec::new(
        "form3d.terrain_resynthesis",
        "Terrain Resynthesis",
        "form3d",
    )
};

// ---- settings --------------------------------------------------------------------------------

/// The settings, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Patch side as a share of the world width.
    pub patch: f64,
    /// Overlap as a share of the patch.
    pub overlap: f64,
    /// Feather half-width as a share of the overlap.
    pub feather: f64,
    pub variety: f64,
    /// Share of the mean height difference along a join by which a patch is moved.
    pub height_matching: f64,
    /// Remove the steps along the joins with a gradient-domain solve at S.
    pub smooth_joins: bool,
    pub candidates: u32,
    /// Source side as a share of the world side, and its centre as a share of the world.
    pub source_size: f64,
    pub source_centre: [f64; 2],
    pub seed: u64,
}

impl Settings {
    /// Reads and checks the parameters (normalised, so in range); `world_seed` joins the seed.
    pub fn from_params(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let share = |id: &str| -> Result<f64, NodeError> {
            let v = p.float(id)?;
            if v.is_finite() && (0.0..=PERCENT).contains(&v) {
                Ok(v / PERCENT)
            } else {
                Err(NodeError::bad_param(
                    id,
                    format!("Terrain Resynthesis: `{id}` must lie in 0 to 100 %, got {v}"),
                ))
            }
        };
        let variety = p.float("variety")?;
        if !(variety.is_finite() && variety >= 0.0) {
            return Err(NodeError::bad_param(
                "variety",
                format!("Terrain Resynthesis: Variety must be 0 or more, got {variety}"),
            ));
        }
        Ok(Settings {
            patch: share("patch")?,
            overlap: share("overlap")?,
            feather: share("feather")?,
            variety,
            height_matching: p.float("height_matching")?.clamp(0.0, 1.0),
            smooth_joins: p.bool("smooth_joins")?,
            candidates: p.int("candidates")?.clamp(1, i64::from(u16::MAX)) as u32,
            source_size: share("source_size")?.max(f64::EPSILON),
            source_centre: [share("source_x")?, share("source_y")?],
            seed: seed_of(p, world_seed)?,
        })
    }

    /// The source part of the world in metres: a square-cornered rectangle of `source_size`
    /// of each side, its centre moved inside the world where needed.
    pub fn source_rect(&self, world: &WorldInfo) -> DRect {
        let r = world.rect;
        let size = r.size() * self.source_size;
        let centre = |axis: usize| {
            let (lo, hi, len) = (r.min[axis], r.max[axis], size[axis]);
            (lo + self.source_centre[axis] * (hi - lo)).clamp(lo + 0.5 * len, hi - 0.5 * len)
        };
        let c = glam::DVec2::new(centre(0), centre(1));
        DRect::new(c - 0.5 * size, c + 0.5 * size)
    }

    /// The quilting settings at S, for a world `n_x` S pixels wide, a source of `src` and an
    /// input whose heights span `range` metres.
    fn quilt_cfg(&self, n_x: usize, src: &SourceRect, range: f32) -> Result<QuiltCfg, NodeError> {
        let fit = src.w.min(src.h);
        let patch_px = ((self.patch * n_x as f64).round() as usize)
            .max(MIN_PATCH_PX)
            .min(fit);
        if patch_px < 2 {
            return Err(NodeError::bad_param(
                "source_size",
                format!(
                    "Terrain Resynthesis: the source is {fit} px across at this simulation \
                     resolution; raise Source Size or the simulation resolution"
                ),
            ));
        }
        let overlap_px = ((self.overlap * patch_px as f64).round() as usize).clamp(1, patch_px / 2);
        Ok(QuiltCfg {
            patch_px,
            overlap_px,
            feather_px: (self.feather * overlap_px as f64) as f32,
            candidates: self.candidates,
            tolerance: self.variety,
            height_matching: self.height_matching,
            smooth_joins: self.smooth_joins.then(|| SmoothJoins {
                low_band_sigma_px: LOW_BAND_SHARE * overlap_px as f64,
                tolerance: (MEMBRANE_TOLERANCE * range).max(MIN_MEMBRANE_TOLERANCE_M),
            }),
            seed: self.seed,
        })
    }
}

// ---- the world grid ----------------------------------------------------------------------------

/// One axis of the world on a pixel grid: world pixel `start` is the first pixel of the world,
/// and the world is `n` pixels long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Axis {
    start: i64,
    n: i64,
}

impl Axis {
    /// The x and y axes of `world` at pixel size `px` (the rounding of `WorldInfo::grid_region`).
    fn of_world(world: &WorldInfo, px: f64) -> [Axis; 2] {
        let r = world.rect;
        let axis = |min: f64, size: f64| Axis {
            start: (min / px + PX_RATIO_EPS).floor() as i64,
            n: (size / px).round().max(1.0) as i64,
        };
        let size = r.size();
        [axis(r.min.x, size.x), axis(r.min.y, size.y)]
    }

    /// World pixel `i` moved onto the world (the nearest edge pixel outside it).
    #[inline]
    fn clamp(&self, i: i64) -> i64 {
        i.clamp(self.start, self.start + self.n - 1)
    }
}

/// The pixel size at which a request of pixel size `px` reads the source, as the `lod` of the
/// read (`px * 2^lod`, at most [`READ_CAP_PX`] pixels across the source).
fn read_lod(source: &DRect, px: f64) -> u32 {
    let side = source.size().max_element();
    let mut lod = 0;
    while side / (px * f64::from(1u32 << lod)) > READ_CAP_PX + PX_RATIO_EPS && lod < 30 {
        lod += 1;
    }
    lod
}

/// The region of the source read by a request of pixel size `px`: the source rectangle on the
/// read grid, grown by [`READ_MARGIN_PX`].
fn read_region(settings: &Settings, world: &WorldInfo, px: f64) -> (Region, u32) {
    let source = settings.source_rect(world);
    let lod = read_lod(&source, px);
    let read_px = px * f64::from(1u32 << lod);
    let x0 = (source.min.x / read_px + PX_RATIO_EPS).floor() as i64;
    let y0 = (source.min.y / read_px + PX_RATIO_EPS).floor() as i64;
    let x1 = (source.max.x / read_px - PX_RATIO_EPS).ceil() as i64;
    let y1 = (source.max.y / read_px - PX_RATIO_EPS).ceil() as i64;
    let m = i64::from(READ_MARGIN_PX);
    let region = Region::on_grid(
        read_px,
        x0 - m,
        y0 - m,
        (x1 - x0 + 2 * m).max(1) as u32,
        (y1 - y0 + 2 * m).max(1) as u32,
    );
    (region, lod)
}

// ---- prepare: the layout -----------------------------------------------------------------------

/// The `prepare` result: the patch layout on the S grid of the world, with S's pixel size.
#[derive(Clone, Debug, PartialEq)]
pub struct ResynthesisState {
    pub layout: QuiltLayout,
    /// The correction of the joins (`ops::quilt::Quilted::correction`), added to the copied
    /// patches; empty without Smooth Joins.
    pub correction: CorrectionPyramid,
    /// Pixel size of the S grid, metres.
    pub sim_px: f64,
}

impl SimState for ResynthesisState {
    fn bytes(&self) -> u64 {
        let cuts: usize = self
            .layout
            .placements
            .iter()
            .map(|p| p.west_cut.len() + p.south_cut.len())
            .sum();
        ((cuts + self.correction.len()) * std::mem::size_of::<f32>()
            + self.layout.placements.len() * std::mem::size_of::<quilt::Placement>()) as u64
    }
}

/// One level of the [`CorrectionPyramid`]: a dense grid, row-major, row 0 south.
#[derive(Clone, Debug, PartialEq)]
struct Level {
    w: usize,
    h: usize,
    values: Vec<f32>,
}

impl Level {
    /// The value at `q` (level pixels, continuous), bilinear between the cell centres, held at
    /// the grid edge.
    #[inline]
    fn at(&self, q: [f64; 2]) -> f32 {
        let fx = (q[0] - 0.5).clamp(0.0, (self.w - 1) as f64);
        let fy = (q[1] - 0.5).clamp(0.0, (self.h - 1) as f64);
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
        let c = &self.values;
        let south = fmath::lerp(c[y0 * self.w + x0], c[y0 * self.w + x1], tx);
        let north = fmath::lerp(c[y1 * self.w + x0], c[y1 * self.w + x1], tx);
        fmath::lerp(south, north, ty)
    }

    /// The level of twice the pixel size: each cell the mean of its (up to four) children.
    fn halve(&self) -> Level {
        let (w, h) = (self.w.div_ceil(2), self.h.div_ceil(2));
        let mut values = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let children: Vec<f32> = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .iter()
                    .map(|(dx, dy)| (2 * x + dx, 2 * y + dy))
                    .filter(|&(cx, cy)| cx < self.w && cy < self.h)
                    .map(|(cx, cy)| self.values[cy * self.w + cx])
                    .collect();
                values.push(children.iter().sum::<f32>() / children.len() as f32);
            }
        }
        Level { w, h, values }
    }
}

/// The correction of the joins on the S grid (level 0, the layout's extent) and box-filtered
/// levels of 2, 4, 8, ... S pixels. A request coarser than S samples the level of its own pixel
/// size, so it gets the box filter of the correction (rule 4), as the source it copies is the
/// box filter of the input.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CorrectionPyramid {
    levels: Vec<Level>,
}

impl CorrectionPyramid {
    /// The pyramid of `values` (`w x h`, row 0 south); empty when `values` is.
    pub fn new(values: Vec<f32>, w: usize, h: usize) -> Self {
        if values.is_empty() {
            return Self::default();
        }
        let mut levels = vec![Level { w, h, values }];
        while let Some(last) = levels.last().filter(|l| l.w > 1 || l.h > 1) {
            let next = last.halve();
            levels.push(next);
        }
        CorrectionPyramid { levels }
    }

    /// Values held over all levels.
    pub fn len(&self) -> usize {
        self.levels.iter().map(|l| l.values.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    /// The correction at `q` (S pixels, continuous) for a request of `ratio` S pixels per
    /// request pixel: the level of the largest power of two not above `ratio`. 0 without
    /// Smooth Joins.
    #[inline]
    fn at(&self, q: [f64; 2], ratio: f64) -> f32 {
        let Some(top) = self.levels.len().checked_sub(1) else {
            return 0.0;
        };
        let ratio = ratio * (1.0 + PX_RATIO_EPS);
        let mut k = 0;
        while k < top && f64::from(2u32 << k) <= ratio {
            k += 1;
        }
        let scale = f64::from(1u32 << k);
        self.levels[k].at([q[0] / scale, q[1] / scale])
    }
}

/// The world part of `f` as a dense grid (row 0 south), with its width and height.
fn world_grid(f: &Field, world: &WorldInfo) -> Result<(Vec<f32>, usize, usize), NodeError> {
    let [ax, ay] = Axis::of_world(world, f.region.px);
    let [fx, fy] = f.region.world_px();
    let (dx, dy) = (ax.start - fx, ay.start - fy);
    let fits = dx >= 0
        && dy >= 0
        && dx + ax.n <= i64::from(f.region.w)
        && dy + ay.n <= i64::from(f.region.h);
    if !fits {
        return Err(NodeError::Contract(
            "form3d.terrain_resynthesis: the prepare input does not cover the world".into(),
        ));
    }
    let (w, h) = (ax.n as usize, ay.n as usize);
    let mut values = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = f.row((dy as usize + y) as u32);
        values.extend_from_slice(&row[dx as usize..dx as usize + w]);
    }
    Ok((values, w, h))
}

/// The source rectangle in pixels of a world grid of pixel size `px` (`w x h` pixels): the
/// pixels whose centres lie inside it.
fn source_pixels(
    settings: &Settings,
    world: &WorldInfo,
    px: f64,
    w: usize,
    h: usize,
) -> SourceRect {
    let s = settings.source_rect(world);
    let origin = world.rect.min;
    let first = |m: f64, o: f64, n: usize| (((m - o) / px - 0.5).ceil().max(0.0) as usize).min(n);
    let end = |m: f64, o: f64, n: usize| (((m - o) / px - 0.5).floor() as usize + 1).min(n);
    let (x0, x1) = (first(s.min.x, origin.x, w), end(s.max.x, origin.x, w));
    let (y0, y1) = (first(s.min.y, origin.y, h), end(s.max.y, origin.y, h));
    SourceRect {
        x0,
        y0,
        w: x1.saturating_sub(x0),
        h: y1.saturating_sub(y0),
    }
}

/// Quilts the layout from the input at S (`f`, the world plus a margin); with Smooth Joins the
/// correction of the joins comes with it.
pub fn layout_from(
    settings: &Settings,
    f: &Field,
    world: &WorldInfo,
    cancel: &Cancel,
) -> Result<ResynthesisState, NodeError> {
    let (values, w, h) = world_grid(f, world)?;
    let src = source_pixels(settings, world, f.region.px, w, h);
    let cfg = settings.quilt_cfg(w, &src, height_range(&values))?;
    let ex = Exemplar {
        w,
        h,
        values: &values,
    };
    let quilted = quilt::quilt(&ex, src, w, h, &cfg, || cancel.check())?;
    let [extent_w, extent_h] = quilted.layout.extent();
    Ok(ResynthesisState {
        correction: CorrectionPyramid::new(quilted.correction, extent_w, extent_h),
        layout: quilted.layout,
        sim_px: f.region.px,
    })
}

/// The height range of `values` in metres.
fn height_range(values: &[f32]) -> f32 {
    let (lo, hi) = values
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
    (hi - lo).max(0.0)
}

// ---- eval: the copy ----------------------------------------------------------------------------

/// The source as read for one request: the field on the read grid and the request's pixel size.
struct SourceRead {
    field: Arc<Field>,
    /// Read pixels per request pixel (`2^lod`).
    scale: f64,
    /// The read region's first pixel in request pixels.
    origin: [f64; 2],
}

impl SourceRead {
    /// The source at the centre of request pixel `(x, y)` (world pixel index) moved by `shift`
    /// request pixels, interpolated bilinearly on the read grid; positions beyond the read are
    /// held at its edge.
    #[inline]
    fn at(&self, x: i64, y: i64, shift: [f64; 2]) -> f32 {
        let r = &self.field.region;
        let read_px = |i: i64, axis: usize| {
            (i as f64 + 0.5 + shift[axis]) / self.scale - self.origin[axis] - 0.5
        };
        let fx = read_px(x, 0).clamp(0.0, f64::from(r.w - 1));
        let fy = read_px(y, 1).clamp(0.0, f64::from(r.h - 1));
        let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
        let (x1, y1) = (
            (x0 + 1).min(r.w as usize - 1),
            (y0 + 1).min(r.h as usize - 1),
        );
        let (tx, ty) = ((fx - x0 as f64) as f32, (fy - y0 as f64) as f32);
        let w = r.w as usize;
        let v = self.field.data();
        let south = fmath::lerp(v[y0 * w + x0], v[y0 * w + x1], tx);
        let north = fmath::lerp(v[y1 * w + x0], v[y1 * w + x1], tx);
        fmath::lerp(south, north, ty)
    }
}

/// Every patch's shift from the output to its source, in request pixels. The shift is not
/// rounded: a request coarser than S then reads each patch at the place chosen at S, so the
/// joins and the correction of the joins stay where they were made (a rounded shift moves a
/// patch by up to half a request pixel and leaves a step at its cut on steep slopes).
fn shifts(state: &ResynthesisState, px: f64) -> Vec<[f64; 2]> {
    let layout = &state.layout;
    (0..layout.placements.len())
        .map(|i| {
            let origin = layout.origin(i);
            let source = layout.placements[i].source;
            let shift = |axis: usize| {
                let d = source[axis] as f64 - origin[axis] as f64;
                d * state.sim_px / px
            };
            [shift(0), shift(1)]
        })
        .collect()
}

/// One axis of a request: the clamped world pixel and its position on the S grid, per pixel.
fn axis_samples(axis: &Axis, first: i64, len: u32, px: f64, sim_px: f64) -> Vec<(i64, f64)> {
    (0..i64::from(len))
        .map(|k| {
            let i = axis.clamp(first + k);
            (i, ((i - axis.start) as f64 + 0.5) * px / sim_px)
        })
        .collect()
}

/// The resynthesised height on `out`.
fn copy_patches(
    out: Region,
    world: &WorldInfo,
    state: &ResynthesisState,
    source: &SourceRead,
    cancel: &Cancel,
) -> Field {
    let [ax, ay] = Axis::of_world(world, out.px);
    let [ix, iy] = out.world_px();
    let xs = axis_samples(&ax, ix, out.w, out.px, state.sim_px);
    let ys = axis_samples(&ay, iy, out.h, out.px, state.sim_px);
    let shift = shifts(state, out.px);
    let ratio = out.px / state.sim_px;
    let layout = &state.layout;
    let mut f = Field::new(FieldKind::Height, out).with_unit(source.field.unit);
    let w = out.w as usize;
    par::for_rows_mut(&mut f, |rows, vals| {
        if cancel.is_set() {
            return;
        }
        for (j, y) in rows.enumerate() {
            let (wy, qy) = ys[y as usize];
            for (x, &(wx, qx)) in xs.iter().enumerate() {
                let patches = layout.composite([qx, qy], |c| source.at(wx, wy, shift[c.index]));
                vals[j * w + x] = patches + state.correction.at([qx, qy], ratio);
            }
        }
    });
    f
}

// ---- the node ----------------------------------------------------------------------------------

/// The Terrain Resynthesis node.
pub struct TerrainResynthesis;

impl Node for TerrainResynthesis {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        // No harness rule 4: a request finer than S gets its prepare input from the engine's
        // supersample, and the choice of a patch is discrete, so a slightly different input can
        // pick another source for some patches. The structural test
        // `half_resolution_is_the_full_one_box_filtered_at_one_layout` checks the coherence of
        // the copy at one layout instead.
        ConformanceCfg::for_locality(SPEC.locality)
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        match Settings::from_params(p, w.seed) {
            Ok(settings) => {
                let (region, lod) = read_region(&settings, w, out.px);
                InputPlan::Explicit(vec![InputRequest {
                    input: "height",
                    region,
                    lod,
                }])
            }
            Err(_) => InputPlan::FromHalo,
        }
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let settings = Settings::from_params(ctx.p(), ctx.world().seed)?;
        let world = ctx.world().clone();
        let input = ctx
            .field("height")
            .ok_or_else(|| NodeError::MissingInput("height".into()))?;
        let state = layout_from(&settings, input, &world, &Cancel(ctx.cancel_handle()))?;
        Ok(GlobalState::new(state))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let settings = Settings::from_params(ctx.p(), ctx.world().seed)?;
        let out = ctx.region();
        let state = ctx
            .global::<ResynthesisState>()
            .ok_or_else(|| {
                NodeError::Contract("form3d.terrain_resynthesis: no prepare state".into())
            })?
            .clone();
        let (region, lod) = read_region(&settings, ctx.world(), out.px);
        let field = ctx.fetch("height", region)?;
        let [rx, ry] = region.world_px();
        let source = SourceRead {
            field,
            scale: f64::from(1u32 << lod),
            origin: [rx as f64, ry as f64],
        };
        let cancel = Cancel(ctx.cancel_handle());
        let f = copy_patches(out, ctx.world(), &state, &source, &cancel);
        cancel.check()?;
        ctx.set("height", f);
        ctx.cancelled()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;
    use terrane_core::params::ParamValue;

    const WORLD: f64 = 1024.0;

    fn world() -> WorldInfo {
        let mut w = WorldInfo::default();
        w.rect.max = glam::DVec2::splat(WORLD);
        w
    }

    fn params() -> Params {
        Params::defaults(PARAMS)
    }

    /// Rough terrain that does not repeat: crossing waves plus a fine ripple.
    fn terrain(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(i64::from(x), i64::from(y));
            let (px, py) = (p.x as f32, p.y as f32);
            200.0
                + 60.0 * fmath::sin(px * 0.013 + 0.7 * fmath::sin(py * 0.011))
                + 40.0 * fmath::cos(py * 0.017 - px * 0.004)
                + 3.0 * fmath::sin(px * 0.31) * fmath::cos(py * 0.27)
        })
    }

    fn state_at(p: &Params, s: u32) -> ResynthesisState {
        let w = world();
        let settings = Settings::from_params(p, w.seed).unwrap();
        layout_from(
            &settings,
            &terrain(w.grid_region(s)),
            &w,
            &Cancel::default(),
        )
        .unwrap()
    }

    /// Runs eval on `out` with the layout of S = `s`.
    fn run(p: &Params, s: u32, out: Region) -> Field {
        let w = world();
        let state = state_at(p, s);
        let (region, _) = read_region(&Settings::from_params(p, w.seed).unwrap(), &w, out.px);
        let mut b = MemBackend::new(&SPEC, out)
            .with_world(w.clone())
            .with_params(p)
            .unwrap()
            .global(GlobalState::new(state))
            .fetch_source("height", terrain(region))
            .declare_plan(&TerrainResynthesis);
        b.run(&TerrainResynthesis).unwrap();
        b.output_field("height").unwrap().as_ref().clone()
    }

    #[test]
    fn tiles_equal_the_whole() {
        let p = params();
        let whole = Region::on_grid(2.0, -12, -12, 300, 300);
        let f = run(&p, 128, whole);
        for tile in [
            Region::on_grid(2.0, 57, 33, 61, 77),
            Region::on_grid(2.0, 250, 1, 38, 120),
        ] {
            let t = run(&p, 128, tile);
            assert!(f.crop(&tile).unwrap().bits_eq(&t), "{tile:?}");
        }
    }

    #[test]
    fn output_values_come_from_the_source() {
        // A hard cut without height matching copies source pixels: every output lies within
        // the input's range.
        let mut p = params();
        p.set("feather", ParamValue::Float(0.0));
        p.set("height_matching", ParamValue::Float(0.0));
        p.set("smooth_joins", ParamValue::Bool(false));
        let w = world();
        let out = w.grid_region(256);
        let f = run(&p, 128, out);
        let input = terrain(out);
        let lo = input.data().iter().copied().fold(f32::MAX, f32::min);
        let hi = input.data().iter().copied().fold(f32::MIN, f32::max);
        assert!(f.data().iter().all(|v| (lo..=hi).contains(v)));
        assert!(!f.bits_eq(&input), "the terrain was not reshuffled");
    }

    /// The steps between x and y neighbours of `g` (n x n), sorted.
    fn sorted_steps(g: &Field, n: u32) -> Vec<f32> {
        let mut steps = Vec::new();
        for y in 0..n {
            for x in 1..n {
                steps.push((g.get(x, y, 0).unwrap() - g.get(x - 1, y, 0).unwrap()).abs());
                steps.push((g.get(y, x, 0).unwrap() - g.get(y, x - 1, 0).unwrap()).abs());
            }
        }
        steps.sort_by(f32::total_cmp);
        steps
    }

    #[test]
    fn joins_are_no_steeper_than_the_terrain() {
        let p = params();
        let w = world();
        let out = w.grid_region(256);
        let f = run(&p, 128, out);
        let (got, want) = (sorted_steps(&f, 256), sorted_steps(&terrain(out), 256));
        // A visible join is a line of steps steeper than the terrain's own: the steepest
        // thousandth of the result stays near that of the input, and no step is far beyond.
        let quantile = |v: &[f32], q: f64| v[((v.len() - 1) as f64 * q) as usize];
        assert!(quantile(&got, 0.999) <= quantile(&want, 0.999) * 1.25);
        assert!(quantile(&got, 1.0) <= quantile(&want, 1.0) * 1.5);
        assert!((quantile(&got, 0.5) / quantile(&want, 0.5) - 1.0).abs() < 0.1);
    }

    #[test]
    fn a_small_source_is_expanded_over_the_world() {
        let mut p = params();
        p.set("source_size", ParamValue::Float(25.0));
        p.set("source_x", ParamValue::Float(0.0));
        p.set("source_y", ParamValue::Float(100.0));
        let w = world();
        let settings = Settings::from_params(&p, 0).unwrap();
        let rect = settings.source_rect(&w);
        assert_eq!(rect.min, glam::DVec2::new(0.0, 768.0));
        let state = state_at(&p, 128);
        for placement in &state.layout.placements {
            let [sx, sy] = placement.source;
            assert!(sx + state.layout.patch_px <= 32, "{sx}");
            assert!(sy >= 96, "{sy}");
        }
    }

    #[test]
    fn declared_read_is_bounded_and_covers_the_source() {
        let w = world();
        let p = params();
        let settings = Settings::from_params(&p, 0).unwrap();
        // Request at 1/16 m: the source would be 16384 px across; it is read at 4096.
        let out = Region::on_grid(1.0 / 16.0, 16_000, 16_000, 64, 64);
        let plan = plan_inputs(&TerrainResynthesis, &p, out, &w);
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].lod, 2);
        assert!(plan[0].region.w <= READ_CAP_PX as u32 + 2 * READ_MARGIN_PX);
        let r = plan[0].region.rect();
        let s = settings.source_rect(&w);
        assert!(r.min.x <= s.min.x && r.max.x >= s.max.x);
    }

    #[test]
    fn outside_the_world_the_edge_repeats() {
        let p = params();
        let f = run(&p, 64, Region::on_grid(4.0, -8, 0, 16, 4));
        for y in 0..4 {
            let edge = f.get(8, y, 0).unwrap();
            for x in 0..8 {
                assert_eq!(f.get(x, y, 0).unwrap(), edge);
            }
        }
    }

    #[test]
    fn a_coarse_request_reads_the_box_filtered_correction() {
        let values: Vec<f32> = (0..16).map(|i| i as f32).collect();
        let pyramid = CorrectionPyramid::new(values, 4, 4);
        assert_eq!(pyramid.len(), 16 + 4 + 1);
        assert_eq!(pyramid.at([0.5, 0.5], 1.0), 0.0);
        // At 2 S pixels per request pixel, the first request pixel is the mean of 2 x 2.
        assert_eq!(pyramid.at([1.0, 1.0], 2.0), (0.0 + 1.0 + 4.0 + 5.0) / 4.0);
        assert_eq!(pyramid.at([2.0, 2.0], 4.0), 7.5);
        assert_eq!(pyramid.at([2.0, 2.0], 64.0), 7.5);
        assert!(CorrectionPyramid::new(Vec::new(), 0, 0).is_empty());
        assert_eq!(CorrectionPyramid::default().at([1.0, 1.0], 1.0), 0.0);
    }

    #[test]
    fn half_resolution_is_the_full_one_box_filtered_at_one_layout() {
        // Rule 4 at one prepare state (see `conformance`), with the harness bound of the local
        // nodes: 0.02 of the range.
        let p = params();
        let w = world();
        let half = run(&p, 128, w.grid_region(128));
        let full = run(&p, 128, w.grid_region(256));
        let down = terrane_testkit::metrics::box_down(&full, 2).unwrap();
        let d = terrane_testkit::metrics::field_diff(&half, &down).unwrap();
        assert!(d.rel_rms() < 0.02, "{}", d.rel_rms());
        let coarse = run(&p, 128, w.grid_region(64));
        let down = terrane_testkit::metrics::box_down(&half, 2).unwrap();
        let d = terrane_testkit::metrics::field_diff(&coarse, &down).unwrap();
        assert!(d.rel_rms() < 0.02, "coarser than S: {}", d.rel_rms());
    }

    #[test]
    fn bad_params_are_errors() {
        let mut p = params();
        p.set("variety", ParamValue::Float(f64::NAN));
        assert!(Settings::from_params(&p, 0).is_err());
        let mut p = params();
        p.set("patch", ParamValue::Float(300.0));
        assert!(Settings::from_params(&p, 0).is_err());
    }

    /// Speed of `prepare` and of the tile phase (timings for the handoff note, not checks):
    /// `cargo test -p terrane-pack-form3d --release --lib resynthesis_speed -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn resynthesis_speed() {
        use std::time::Instant;
        use terrane_core::eval::threads::EvalPool;
        let w = world();
        let p = params();
        for threads in [1, 4] {
            let pool = EvalPool::new("speed", threads, 0).unwrap();
            let t = Instant::now();
            let state = pool.install(|| state_at(&p, 1024));
            println!(
                "prepare at S = 1024, {threads} threads: {:.0} ms ({} patches)",
                t.elapsed().as_secs_f64() * 1e3,
                state.layout.placements.len()
            );
        }
        let state = state_at(&p, 1024);
        let out = w.grid_region(1024);
        let (region, _) = read_region(&Settings::from_params(&p, 0).unwrap(), &w, out.px);
        let source = terrain(region);
        let pool = EvalPool::new("speed", 1, 0).unwrap();
        let mut best = f64::MAX;
        for _ in 0..3 {
            let mut b = MemBackend::new(&SPEC, out)
                .with_world(w.clone())
                .with_params(&p)
                .unwrap()
                .global(GlobalState::new(state.clone()))
                .fetch_source("height", source.clone())
                .declare_plan(&TerrainResynthesis);
            let t = Instant::now();
            pool.install(|| b.run(&TerrainResynthesis).unwrap());
            best = best.min(t.elapsed().as_secs_f64());
        }
        println!(
            "eval, 1 thread: {:.1} ns/px",
            best * 1e9 / out.pixel_count() as f64
        );
    }
}
