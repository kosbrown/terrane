//! `basic.mask_regions`: works on the connected areas of a mask (HR3, M2.5). Global locality:
//! these operations are not local, so they are decided once on the whole world at the
//! simulation resolution S.
//!
//! `prepare` (at S on the world plus 5 %, padded with one pixel of outside so every area has an
//! edge): the mask is cut at the threshold and
//!
//! - **Remove small areas** / **Keep largest areas**: the inside pixels are labelled into
//!   8-connected areas in a fixed scan order (two-pass union-find; Rosenfeld and Pfaltz 1966).
//!   An area is kept when it covers at least the minimum area in square kilometres, or when it
//!   is one of the N largest (ties go to the area found first in the scan). The state is a keep
//!   map at S; an outside pixel takes the decision of the nearest area pixel within
//!   [`DECISION_REACH_PX`], so the soft edge of the full-resolution mask follows its area.
//! - **Skeleton**: thinning by the two-subiteration parallel method of Zhang and Suen 1984
//!   ("A fast parallel algorithm for thinning digital patterns", CACM 27(3)). Every
//!   subiteration decides all pixels from the previous image (Jacobi), so the result is the
//!   same for every thread count. Then the corner pixels of the two-pixel staircases that
//!   Zhang-Suen leaves on diagonals are removed (four directional Jacobi passes that keep
//!   8-connectivity). The state is the distance to the skeleton.
//! - **Centre distance**: `d_edge / (d_edge + d_skeleton)` inside the mask: 0 at the edge, 1 on
//!   the skeleton. Both distances are exact Euclidean distance transforms
//!   (`ops::distance`, Felzenszwalb and Huttenlocher 2012); `d_edge` is measured to the edge
//!   half-way between an inside and an outside pixel.
//!
//! `eval` (every level and tile) samples the state from S at the world position of each pixel
//! (nearest for the keep map, bilinear for distances) and intersects it with the
//! full-resolution mask, so edges stay sharp: kept areas keep the input's values, the skeleton
//! is a line about one S pixel wide, the centre distance is cut at the threshold. Limit: areas
//! smaller than one S pixel are decided at S (they take the decision of a nearby area, else they
//! are removed). CPU only.

use crate::common::{channel0, input_on, number};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::ops::{distance, fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, framework::SIM_RES};

/// Mode ids and labels (labels: docs/names.md, "Mask Regions modes").
const MODES: &[(&str, &str)] = &[
    ("remove_small", "Remove small areas"),
    ("keep_largest", "Keep largest areas"),
    ("skeleton", "Skeleton"),
    ("centre_distance", "Centre distance"),
];

const REMOVE_SMALL: Cond = Cond::Is {
    param: "mode",
    value: CondValue::Enum("remove_small"),
};
const KEEP_LARGEST: Cond = Cond::Is {
    param: "mode",
    value: CondValue::Enum("keep_largest"),
};

/// An outside pixel at S takes the keep decision of the nearest area pixel within this many S
/// pixels (Chebyshev window), so the soft fringe of a kept area at full resolution is kept too.
pub const DECISION_REACH_PX: i64 = 2;

/// Square metres per square kilometre.
const M2_PER_KM2: f64 = 1.0e6;

/// The first distance band of the centre distance, in S pixels; it doubles until no inside
/// pixel is capped (the banded transform's work grows with the band).
const FIRST_BAND_PX: f64 = 32.0;

/// Rule 4 bound (RMS of 256 px against 512 px box-filtered, of the range): the default of the
/// local nodes (contract 5).
const COHERENCE_RMS: f32 = 0.02;

/// Largest simulation resolution: the distance transforms of Centre distance work on the grid
/// grown by their band, which can reach half the grid for one area covering the world.
const MAX_SIM_RES: u32 = 2048;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: MODES,
            default: "remove_small",
        },
    )
    .ui(UiHint::Dropdown)
    .help("Remove small areas drops areas below the minimum size. Keep largest areas keeps only the biggest ones. Skeleton draws the centre line of every area. Centre distance gives 0 at the edge of an area and 1 on its centre line."),
    number("threshold", "Threshold", (0.0, 1.0), (0.1, 0.9), 0.5, Unit::None)
        .help("Mask values at or above this level count as inside an area."),
    number(
        "min_area",
        "Minimum Area (km²)",
        (0.0, 1.0e6),
        (0.0, 20.0),
        1.0,
        Unit::None,
    )
    .visible_when(REMOVE_SMALL)
    .help("Areas smaller than this, in square kilometres, are removed."),
    ParamSpec::new(
        "keep_count",
        "Areas to Keep",
        ParamKind::Int {
            min: 1,
            max: 10_000,
            default: 1,
        },
    )
    .visible_when(KEEP_LARGEST)
    .help("How many of the largest areas are kept."),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: MAX_SIM_RES as i64,
            default: 0,
        },
    )
    .help("Grid size across the world on which the areas are found. 0 uses the project setting. Areas smaller than one pixel of this grid are decided at this grid."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Works on the connected areas of a mask: removes areas below a size, keeps only the largest areas, draws the skeleton (centre line) of every area, or gives the distance from the edge to the centre line. The areas are found on the whole world at the simulation resolution; the edges come from the full-resolution mask.",
    params: PARAMS,
    inputs: &[InputSpec::new("mask", "Mask", PortKind::Mask)],
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    locality: Locality::Global {
        base_res: 256,
        default_res: 1024,
        max_res: MAX_SIM_RES,
    },
    primary: Some(("mask", "mask")),
    // The tile phase (measured 2-3 ns/px, one thread); `prepare` at S = 1024 takes 45 ms
    // (areas) to 370 ms (skeleton).
    cost: NodeCost {
        ns_per_px: 3.0,
        mem_layers: 2,
    },
    ..NodeSpec::new("basic.mask_regions", "Mask Regions", "mask")
};

/// A mode of the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// Remove areas below this many square metres.
    RemoveSmall {
        min_area_m2: f64,
    },
    /// Keep the largest `count` areas.
    KeepLargest {
        count: usize,
    },
    Skeleton,
    CentreDistance,
}

/// The settings, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    pub threshold: f32,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let mode = match p.choice("mode")? {
            "remove_small" => {
                let km2 = p.float("min_area")?;
                if !(km2.is_finite() && km2 >= 0.0) {
                    return Err(NodeError::bad_param(
                        "min_area",
                        format!("Mask Regions: the minimum area must be 0 or more km², got {km2}"),
                    ));
                }
                Mode::RemoveSmall {
                    min_area_m2: km2 * M2_PER_KM2,
                }
            }
            "keep_largest" => Mode::KeepLargest {
                count: p.int("keep_count")?.max(1) as usize,
            },
            "skeleton" => Mode::Skeleton,
            "centre_distance" => Mode::CentreDistance,
            other => {
                return Err(NodeError::bad_param(
                    "mode",
                    format!("Mask Regions: unknown mode `{other}`"),
                ));
            }
        };
        Ok(Settings {
            mode,
            threshold: p.float32("threshold")?,
        })
    }
}

/// The `prepare` result: one field at S (keep map 0/1, distance to the skeleton in metres, or
/// the centre distance 0..1) on the prepare region grown by one pixel.
pub struct RegionsState {
    pub field: Arc<Field>,
}

impl SimState for RegionsState {
    fn bytes(&self) -> u64 {
        self.field.bytes()
    }

    fn field(&self, id: &str) -> Option<&Field> {
        (id == "state").then_some(self.field.as_ref())
    }
}

/// The Mask Regions node.
pub struct MaskRegions;

impl Node for MaskRegions {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        // At one S the areas are the same at every request resolution and the output follows
        // the full-resolution mask, so the plain RMS test of rule 4 applies.
        ConformanceCfg {
            coherence_rms: Some(COHERENCE_RMS),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let settings = Settings::from_params(ctx.p())?;
        let mask = ctx
            .field("mask")
            .ok_or_else(|| NodeError::MissingInput("mask".into()))?;
        let grid = InsideGrid::from_mask(&channel0(mask), settings.threshold);
        let field = solve(&settings, &grid, || ctx.cancelled())?;
        Ok(GlobalState::new(RegionsState {
            field: Arc::new(field),
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let settings = Settings::from_params(ctx.p())?;
        let state = ctx
            .global::<RegionsState>()
            .ok_or_else(|| NodeError::Contract("basic.mask_regions: no prepare state".into()))?
            .field
            .clone();
        let mask = input_on(ctx, "mask", &r)?;
        let out = refine(&settings, &state, &channel0(&mask))?;
        ctx.cancelled()?;
        ctx.set("mask", out);
        Ok(())
    }
}

/// The inside pixels of a mask at S, padded with one pixel of outside on every side.
#[derive(Clone, Debug)]
pub struct InsideGrid {
    /// The padded grid.
    pub region: Region,
    /// 1 inside, 0 outside, row-major (row 0 south).
    pub inside: Vec<u8>,
}

impl InsideGrid {
    /// Cuts channel 0 of `mask` at `threshold` (NaN is outside) and pads it by one pixel.
    pub fn from_mask(mask: &Field, threshold: f32) -> Self {
        let region = mask.region.expand_px(1);
        let (w, h) = (region.w as usize, region.h as usize);
        let mut inside = vec![0u8; w * h];
        for y in 1..h - 1 {
            let row = mask.row(y as u32 - 1);
            for x in 1..w - 1 {
                inside[y * w + x] = u8::from(row[(x - 1) * mask.channels as usize] >= threshold);
            }
        }
        InsideGrid { region, inside }
    }

    fn width(&self) -> usize {
        self.region.w as usize
    }

    fn height(&self) -> usize {
        self.region.h as usize
    }

    /// A Mask field of `values` (1 or 0 per pixel) on the grid.
    fn to_field(&self, values: &[u8]) -> Result<Field, NodeError> {
        let data: Vec<f32> = values.iter().map(|v| f32::from(*v)).collect();
        Field::from_vec(FieldKind::Mask, self.region, 1, &data)
    }
}

/// The state field of `settings` on `grid`; `cancelled` is called between the steps.
pub fn solve(
    settings: &Settings,
    grid: &InsideGrid,
    mut cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    match settings.mode {
        Mode::RemoveSmall { .. } | Mode::KeepLargest { .. } => {
            let areas = label_areas(&grid.inside, grid.width(), grid.height());
            cancelled()?;
            let px2 = grid.region.px * grid.region.px;
            let keep = choose_areas(&settings.mode, &areas.pixel_counts, px2);
            decision_map(&areas, &keep, grid)
        }
        Mode::Skeleton => {
            let depth = distance_to_edge(grid)?;
            cancelled()?;
            let skeleton = skeleton(grid, &depth, &mut cancelled)?;
            let band = 2.0 * grid.region.px;
            distance::edt_banded(&grid.to_field(&skeleton)?, grid.region, 0.5, band)
        }
        Mode::CentreDistance => {
            let depth = distance_to_edge(grid)?;
            cancelled()?;
            let skeleton = skeleton(grid, &depth, &mut cancelled)?;
            centre_distance(grid, &skeleton, &depth, &mut cancelled)
        }
    }
}

/// The output on `mask.region` from the state at S: the state sampled at every pixel's world
/// position and intersected with the full-resolution mask.
pub fn refine(settings: &Settings, state: &Field, mask: &Field) -> Result<Field, NodeError> {
    let r = mask.region;
    let window = state_window(state, &r)?;
    let threshold = settings.threshold;
    let inside = |m: f32| if m >= threshold { 1.0 } else { 0.0 };
    let out = match settings.mode {
        Mode::RemoveSmall { .. } | Mode::KeepLargest { .. } => {
            let keep = resample(&window, r, Filter::Nearest);
            crate::common::map2(FieldKind::Mask, Unit::None, mask, &keep, |m, k| {
                crate::common::unit01(m) * k
            })?
        }
        Mode::Skeleton => {
            let d = resample(&window, r, Filter::Bilinear);
            let line_m = state.region.px as f32;
            crate::common::map2(FieldKind::Mask, Unit::None, mask, &d, |m, d| {
                inside(m) * (1.0 - fmath::smoothstep(0.0, line_m, d))
            })?
        }
        Mode::CentreDistance => {
            let c = resample(&window, r, Filter::Bilinear);
            crate::common::map2(FieldKind::Mask, Unit::None, mask, &c, |m, c| {
                inside(m) * c.clamp(0.0, 1.0)
            })?
        }
    };
    Ok(out)
}

/// The part of `state` that sampling onto `r` reads: the S cells under `r` plus two cells on
/// every side (the bilinear taps), cut to the state. Cutting first keeps the work of a tile
/// small; the samples are the same as from the whole state.
fn state_window(state: &Field, r: &Region) -> Result<Field, NodeError> {
    const MARGIN_CELLS: i64 = 2;
    let spx = state.region.px;
    let rect = r.rect();
    let x0 = (rect.min.x / spx).floor() as i64 - MARGIN_CELLS;
    let y0 = (rect.min.y / spx).floor() as i64 - MARGIN_CELLS;
    let x1 = (rect.max.x / spx).ceil() as i64 + MARGIN_CELLS;
    let y1 = (rect.max.y / spx).ceil() as i64 + MARGIN_CELLS;
    let want = Region::on_grid(spx, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32);
    match state.region.intersect(&want) {
        Some(cut) => state.crop(&cut),
        // The request lies beyond the state (far outside the world): the nearest edge cells.
        None => Ok(state.clone()),
    }
}

// ---- areas ---------------------------------------------------------------------------------

/// Connected areas of a grid: a label per pixel (0 outside, areas 1.. in the scan order of
/// their first pixel) and the pixel count of every area (`pixel_counts[label - 1]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Areas {
    pub labels: Vec<u32>,
    pub pixel_counts: Vec<u64>,
}

/// Labels the 8-connected areas of the pixels with `inside != 0` (two passes with union-find,
/// scanning rows from the south). Sequential: the labels do not depend on threads.
pub fn label_areas(inside: &[u8], w: usize, h: usize) -> Areas {
    let mut parent: Vec<u32> = vec![0];
    let mut labels = vec![0u32; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if inside[i] == 0 {
                continue;
            }
            let mut own = 0u32;
            for n in scanned_neighbours(x, y, w) {
                let l = labels[n];
                if l == 0 {
                    continue;
                }
                if own == 0 {
                    own = find(&mut parent, l);
                } else {
                    own = union(&mut parent, own, l);
                }
            }
            if own == 0 {
                own = parent.len() as u32;
                parent.push(own);
            }
            labels[i] = own;
        }
    }
    // Second pass: the root of every provisional label, renumbered by first appearance.
    let mut renumber = vec![0u32; parent.len()];
    let mut pixel_counts = Vec::new();
    for l in labels.iter_mut().filter(|l| **l != 0) {
        let root = find(&mut parent, *l) as usize;
        if renumber[root] == 0 {
            pixel_counts.push(0);
            renumber[root] = pixel_counts.len() as u32;
        }
        *l = renumber[root];
        pixel_counts[*l as usize - 1] += 1;
    }
    Areas {
        labels,
        pixel_counts,
    }
}

/// The neighbours of `(x, y)` that an ordered scan has already visited (west, south-west,
/// south, south-east).
fn scanned_neighbours(x: usize, y: usize, w: usize) -> impl Iterator<Item = usize> {
    let i = y * w + x;
    let west = (x > 0).then(|| i - 1);
    let south = y > 0;
    let south_west = (south && x > 0).then(|| i - w - 1);
    let south_mid = south.then(|| i - w);
    let south_east = (south && x + 1 < w).then(|| i - w + 1);
    [west, south_west, south_mid, south_east]
        .into_iter()
        .flatten()
}

fn find(parent: &mut [u32], mut l: u32) -> u32 {
    while parent[l as usize] != l {
        let up = parent[parent[l as usize] as usize];
        parent[l as usize] = up;
        l = up;
    }
    l
}

/// Joins the sets of `a` and `b`; the smaller root survives, so the result is order-free.
fn union(parent: &mut [u32], a: u32, b: u32) -> u32 {
    let (ra, rb) = (find(parent, a), find(parent, b));
    let (keep, drop) = if ra <= rb { (ra, rb) } else { (rb, ra) };
    parent[drop as usize] = keep;
    keep
}

/// Which areas a Remove or Keep mode keeps (`keep[label - 1]`). `pixel_area_m2` is the area of
/// one pixel.
pub fn choose_areas(mode: &Mode, pixel_counts: &[u64], pixel_area_m2: f64) -> Vec<bool> {
    match *mode {
        Mode::RemoveSmall { min_area_m2 } => pixel_counts
            .iter()
            .map(|n| *n as f64 * pixel_area_m2 >= min_area_m2)
            .collect(),
        Mode::KeepLargest { count } => {
            let mut order: Vec<usize> = (0..pixel_counts.len()).collect();
            // Largest first; equal sizes keep the scan order (a stable sort).
            order.sort_by(|a, b| pixel_counts[*b].cmp(&pixel_counts[*a]));
            let mut keep = vec![false; pixel_counts.len()];
            for &k in order.iter().take(count) {
                keep[k] = true;
            }
            keep
        }
        Mode::Skeleton | Mode::CentreDistance => vec![true; pixel_counts.len()],
    }
}

/// The keep map at S: 1 for the pixels of kept areas, 0 for removed ones; an outside pixel takes
/// the decision of the nearest area pixel within [`DECISION_REACH_PX`] (the first in scan order
/// on a tie), else 0.
fn decision_map(areas: &Areas, keep: &[bool], grid: &InsideGrid) -> Result<Field, NodeError> {
    let (w, h) = (grid.width() as i64, grid.height() as i64);
    let decision = |l: u32| if keep[l as usize - 1] { 1.0 } else { 0.0 };
    let mut out = Field::new(FieldKind::Mask, grid.region);
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, y) in rows.enumerate() {
            let y = i64::from(y);
            for x in 0..w {
                let own = areas.labels[(y * w + x) as usize];
                band[k * w as usize + x as usize] = if own != 0 {
                    decision(own)
                } else {
                    nearest_label(&areas.labels, w, h, x, y).map_or(0.0, decision)
                };
            }
        }
    });
    Ok(out)
}

/// The label of the nearest labelled pixel within [`DECISION_REACH_PX`] of `(x, y)`.
fn nearest_label(labels: &[u32], w: i64, h: i64, x: i64, y: i64) -> Option<u32> {
    let reach = DECISION_REACH_PX;
    let mut best: Option<(i64, u32)> = None;
    for ny in (y - reach).max(0)..=(y + reach).min(h - 1) {
        for nx in (x - reach).max(0)..=(x + reach).min(w - 1) {
            let l = labels[(ny * w + nx) as usize];
            let d2 = (nx - x) * (nx - x) + (ny - y) * (ny - y);
            if l != 0 && best.is_none_or(|(b, _)| d2 < b) {
                best = Some((d2, l));
            }
        }
    }
    best.map(|(_, l)| l)
}

// ---- skeleton ------------------------------------------------------------------------------

/// The skeleton (1) of the inside pixels of `grid`: Zhang-Suen thinning, then staircase corners
/// and short side branches removed. `depth` is [`distance_to_edge`].
fn skeleton(
    grid: &InsideGrid,
    depth: &Field,
    cancelled: &mut impl FnMut() -> Result<(), NodeError>,
) -> Result<Vec<u8>, NodeError> {
    let mut image = grid.inside.clone();
    let w = grid.width();
    thin(&mut image, w, grid.height(), cancelled)?;
    remove_staircases(&mut image, w);
    prune_side_branches(&mut image, w, depth);
    Ok(image)
}

/// The corner directions of [`remove_staircases`]: two set 4-neighbours that keep the line
/// connected (they touch diagonally), and the three opposite neighbours that must be empty, as
/// indices into [`neighbours`] (0 north, 2 east, 4 south, 6 west; odd indices the corners).
const STAIRCASE_CORNERS: [([usize; 2], [usize; 3]); 4] = [
    ([0, 2], [4, 5, 6]), // north and east set; south, south-west, west empty
    ([2, 4], [6, 7, 0]), // east and south set; west, north-west, north empty
    ([4, 6], [0, 1, 2]), // south and west set; north, north-east, east empty
    ([6, 0], [2, 3, 4]), // west and north set; east, south-east, south empty
];

/// Removes the corner pixels of staircases that Zhang-Suen leaves (two-pixel steps along a
/// diagonal; its conditions count the two 4-neighbours of such a corner as separate parts),
/// so lines are one pixel wide in the 8-connected sense. A corner whose two set 4-neighbours
/// touch diagonally and whose opposite side is empty is not needed for connectivity. One
/// Jacobi pass per direction: the two neighbours a removed pixel relies on are never removed in
/// the same pass, so connectivity is kept, and the result does not depend on threads.
fn remove_staircases(image: &mut [u8], w: usize) {
    for (set, empty) in STAIRCASE_CORNERS {
        let pixels: Vec<usize> = (0..image.len()).filter(|&i| image[i] != 0).collect();
        let removable = {
            let img: &[u8] = image;
            par::map_chunks(pixels.len(), 4096, |range| {
                range
                    .map(|k| pixels[k])
                    .filter(|&i| {
                        let p = neighbours(img, i, w);
                        set.iter().all(|k| p[*k] != 0) && empty.iter().all(|k| p[*k] == 0)
                    })
                    .collect::<Vec<usize>>()
            })
        };
        for i in removable.into_iter().flatten() {
            image[i] = 0;
        }
    }
}

/// A side branch (from an end pixel to the first fork) is removed when it is shorter than this
/// many times the depth of the area at its fork (the distance from the fork to the edge). Every
/// branch reaches near the edge, so a branch about as long as the depth only marks a small bump
/// or a pixel step of the edge; a lobe of the area gives a branch much longer than the depth.
/// Chosen by looking at skeletons of fBm masks (1.5 keeps diagonal spurs from pixel steps).
pub const SIDE_BRANCH_DEPTHS: f32 = 2.0;

/// Removes the side branches shorter than [`SIDE_BRANCH_DEPTHS`] times the depth at their fork
/// (a pruning by branch significance). All branches are traced on the same image and removed
/// together, so the order of the end pixels does not matter; forks are never removed, so the
/// skeleton stays connected. A line without a fork is kept whole.
fn prune_side_branches(image: &mut [u8], w: usize, depth: &Field) {
    let px = depth.region.px as f32;
    let ends: Vec<usize> = (0..image.len())
        .filter(|&i| image[i] != 0 && set_neighbours(image, i, w).count() == 1)
        .collect();
    let mut remove = Vec::new();
    for &end in &ends {
        if let Some((branch, length_px, fork)) = trace_branch(image, w, end) {
            let fork_depth_px = depth.data()[fork] / px;
            if length_px < SIDE_BRANCH_DEPTHS * fork_depth_px {
                remove.extend(branch);
            }
        }
    }
    for i in remove {
        image[i] = 0;
    }
}

/// The pixels from end pixel `end` up to (not including) the first pixel with three or more
/// set neighbours, the length of that path in pixels (diagonal steps count sqrt 2) and that
/// fork. `None` for a line that ends without a fork.
fn trace_branch(image: &[u8], w: usize, end: usize) -> Option<(Vec<usize>, f32, usize)> {
    let mut branch = vec![end];
    let mut length = 0.0f32;
    let (mut previous, mut current) = (usize::MAX, end);
    loop {
        let next: Vec<usize> = set_neighbours(image, current, w)
            .filter(|&n| n != previous)
            .collect();
        if current != end && next.len() >= 2 {
            branch.pop();
            return Some((branch, length, current));
        }
        let &step = next.first()?;
        let diagonal = step.abs_diff(current) != 1 && step.abs_diff(current) != w;
        length += if diagonal {
            std::f32::consts::SQRT_2
        } else {
            1.0
        };
        previous = current;
        current = step;
        branch.push(current);
        if branch.len() > image.len() {
            return None;
        }
    }
}

/// The set 8-neighbours of interior pixel `i`.
fn set_neighbours(image: &[u8], i: usize, w: usize) -> impl Iterator<Item = usize> + '_ {
    [
        i + w - 1,
        i + w,
        i + w + 1,
        i - 1,
        i + 1,
        i - w - 1,
        i - w,
        i - w + 1,
    ]
    .into_iter()
    .filter(move |&n| image[n] != 0)
}

/// Zhang-Suen thinning of `image` (1 inside, 0 outside; the outermost rows and columns must be
/// 0) in place. Only edge pixels can be removed, so each subiteration looks at the edge pixels
/// of the image left by the one before; the decisions of one subiteration all read the same
/// image. `cancelled` is called once per subiteration.
pub fn thin(
    image: &mut [u8],
    w: usize,
    h: usize,
    cancelled: &mut impl FnMut() -> Result<(), NodeError>,
) -> Result<(), NodeError> {
    let interior = |i: usize| {
        let (x, y) = (i % w, i / w);
        x > 0 && y > 0 && x + 1 < w && y + 1 < h
    };
    for (i, v) in image.iter_mut().enumerate() {
        if !interior(i) {
            *v = 0;
        }
    }
    let mut candidates: Vec<usize> = (0..image.len())
        .filter(|&i| image[i] != 0 && neighbours(image, i, w).contains(&0))
        .collect();
    let mut marked = vec![false; image.len()];
    loop {
        let mut changed = false;
        for pass in [Subiteration::First, Subiteration::Second] {
            cancelled()?;
            let removable = {
                let img: &[u8] = image;
                par::map_chunks(candidates.len(), 4096, |range| {
                    range
                        .filter(|&k| removable_at(img, candidates[k], w, pass))
                        .map(|k| candidates[k])
                        .collect::<Vec<usize>>()
                })
            };
            let removed: Vec<usize> = removable.into_iter().flatten().collect();
            changed |= !removed.is_empty();
            for &i in &removed {
                image[i] = 0;
            }
            candidates = next_candidates(image, w, &candidates, &removed, &mut marked);
        }
        if !changed {
            return Ok(());
        }
    }
}

/// The two subiterations of Zhang and Suen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Subiteration {
    First,
    Second,
}

/// The eight neighbours P2..P9 of Zhang and Suen: north, north-east, east, south-east, south,
/// south-west, west, north-west (north is +y, row 0 is south).
fn neighbours(image: &[u8], i: usize, w: usize) -> [u8; 8] {
    let (n, s) = (i + w, i - w);
    [
        image[n],
        image[n + 1],
        image[i + 1],
        image[s + 1],
        image[s],
        image[s - 1],
        image[i - 1],
        image[n - 1],
    ]
}

/// Whether pixel `i` is removed in subiteration `pass` (Zhang and Suen 1984, conditions (a)-(d)).
fn removable_at(image: &[u8], i: usize, w: usize, pass: Subiteration) -> bool {
    if image[i] == 0 {
        return false;
    }
    let p = neighbours(image, i, w);
    let [p2, _, p4, _, p6, _, p8, _] = p;
    let filled = p.iter().filter(|v| **v != 0).count();
    let transitions = (0..8).filter(|&k| p[k] == 0 && p[(k + 1) % 8] != 0).count();
    let (c, d) = match pass {
        Subiteration::First => (p2 & p4 & p6, p4 & p6 & p8),
        Subiteration::Second => (p2 & p4 & p8, p2 & p6 & p8),
    };
    (2..=6).contains(&filled) && transitions == 1 && c == 0 && d == 0
}

/// The edge pixels to look at next: the candidates still inside and the inside neighbours of
/// the removed pixels, each once, in index order.
fn next_candidates(
    image: &[u8],
    w: usize,
    candidates: &[usize],
    removed: &[usize],
    marked: &mut [bool],
) -> Vec<usize> {
    let mut next = Vec::with_capacity(candidates.len());
    let mut add = |i: usize, next: &mut Vec<usize>| {
        if image[i] != 0 && !marked[i] {
            marked[i] = true;
            next.push(i);
        }
    };
    for &i in candidates {
        add(i, &mut next);
    }
    for &i in removed {
        for n in [
            i + w - 1,
            i + w,
            i + w + 1,
            i - 1,
            i + 1,
            i - w - 1,
            i - w,
            i - w + 1,
        ] {
            add(n, &mut next);
        }
    }
    for &i in &next {
        marked[i] = false;
    }
    next.sort_unstable();
    next
}

// ---- centre distance -----------------------------------------------------------------------

/// The distance from every pixel to the nearest outside pixel centre, exact inside.
fn distance_to_edge(grid: &InsideGrid) -> Result<Field, NodeError> {
    let outside: Vec<u8> = grid.inside.iter().map(|v| 1 - v.min(&1)).collect();
    distance_inside(grid, &grid.to_field(&outside)?, None)
}

/// `d_edge / (d_edge + d_skeleton)` inside, 0 outside; `d_edge` to the edge half-way between an
/// inside and an outside pixel centre. `to_edge` is [`distance_to_edge`].
fn centre_distance(
    grid: &InsideGrid,
    skeleton: &[u8],
    to_edge: &Field,
    cancelled: &mut impl FnMut() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let deepest = to_edge
        .data()
        .iter()
        .zip(&grid.inside)
        .filter(|(_, i)| **i != 0)
        .fold(0.0f32, |m, (d, _)| m.max(*d));
    // A pixel's own centre line is rarely farther than twice the deepest point; a cap there
    // keeps the band of an area without a skeleton (a 2 x 2 block thins away) bounded.
    let cap = 2.0 * f64::from(deepest) + 2.0 * grid.region.px;
    let to_skeleton = if skeleton.contains(&1) {
        distance_inside(grid, &grid.to_field(skeleton)?, Some(cap))?
    } else {
        Field::filled(FieldKind::Scalar, grid.region, cap as f32)
    };
    cancelled()?;
    let half = 0.5 * grid.region.px as f32;
    let mut out = Field::new(FieldKind::Mask, grid.region);
    let w = grid.width();
    let (edge, skel) = (to_edge.data(), to_skeleton.data());
    par::for_rows_mut(&mut out, |rows, band| {
        let first = rows.start as usize * w;
        for (k, v) in band.iter_mut().enumerate() {
            let i = first + k;
            *v = if grid.inside[i] == 0 {
                0.0
            } else {
                let e = (edge[i] - half).max(0.0);
                let s = skel[i];
                if e + s > 0.0 { e / (e + s) } else { 1.0 }
            };
        }
    });
    Ok(out)
}

/// The distance from every pixel of the grid to the nearest seed (value 1 of `seeds`), exact
/// for every inside pixel: the band starts at [`FIRST_BAND_PX`] pixels and doubles while an
/// inside pixel is capped, up to `cap` metres (default: the grid's diagonal).
fn distance_inside(grid: &InsideGrid, seeds: &Field, cap: Option<f64>) -> Result<Field, NodeError> {
    let r = grid.region;
    let diagonal = fmath::hypot64(f64::from(r.w), f64::from(r.h)) * r.px;
    let cap = cap.unwrap_or(diagonal).min(diagonal).max(r.px);
    let mut band = (FIRST_BAND_PX * r.px).min(cap);
    loop {
        let d = distance::edt_banded(seeds, r, 0.5, band)?;
        let capped = d
            .data()
            .iter()
            .zip(&grid.inside)
            .any(|(v, i)| *i != 0 && f64::from(*v) >= band);
        if !capped || band >= cap {
            return Ok(d);
        }
        band = (2.0 * band).min(cap);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_testkit::cfg::Tier;

    fn never() -> Result<(), NodeError> {
        Ok(())
    }

    /// A grid of `w x h` pixels of `px` metres (before padding) from rows of `#` and `.`,
    /// the first string the northern row.
    fn grid_from(px: f64, rows: &[&str]) -> InsideGrid {
        let h = rows.len() as u32;
        let w = rows[0].len() as u32;
        let r = Region::on_grid(px, 0, 0, w, h);
        let mask = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            let row = rows[(h - 1 - y) as usize].as_bytes();
            if row[x as usize] == b'#' { 1.0 } else { 0.0 }
        });
        InsideGrid::from_mask(&mask, 0.5)
    }

    fn rect_grid(w: u32, h: u32, x0: u32, y0: u32, rw: u32, rh: u32) -> InsideGrid {
        let r = Region::on_grid(1.0, 0, 0, w, h);
        let mask = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            if (x0..x0 + rw).contains(&x) && (y0..y0 + rh).contains(&y) {
                1.0
            } else {
                0.0
            }
        });
        InsideGrid::from_mask(&mask, 0.5)
    }

    #[test]
    fn areas_are_counted_in_scan_order_with_diagonal_links() {
        let g = grid_from(
            10.0,
            &[
                "##....#", //
                "##...#.", //
                "......#", //
                "###....", //
                "...#...",
            ],
        );
        let a = label_areas(&g.inside, g.width(), g.height());
        // Scan from the south: the L of 4 (diagonal link), then the diagonal chain of 3 on the
        // east, then the 2 x 2 block.
        let mut counts = a.pixel_counts.clone();
        counts.sort_unstable();
        assert_eq!(counts, vec![3, 4, 4]);
        assert_eq!(a.pixel_counts[0], 4); // first pixel at the south row
        assert_eq!(a.pixel_counts, vec![4, 3, 4]);
        assert_eq!(a.labels.iter().filter(|l| **l != 0).count(), 11);
    }

    #[test]
    fn removal_and_keeping_choose_by_size() {
        let counts = [5, 50, 20, 50];
        let remove = choose_areas(
            &Mode::RemoveSmall {
                min_area_m2: 2000.0,
            },
            &counts,
            100.0,
        );
        assert_eq!(remove, vec![false, true, true, true]);
        let keep = choose_areas(&Mode::KeepLargest { count: 1 }, &counts, 100.0);
        assert_eq!(keep, vec![false, true, false, false]);
        let keep3 = choose_areas(&Mode::KeepLargest { count: 3 }, &counts, 100.0);
        assert_eq!(keep3, vec![false, true, true, true]);
    }

    #[test]
    fn the_skeleton_of_a_rectangle_is_its_centre_line() {
        // 61 x 13 rectangle: centre row 6 of the rectangle
        let g = rect_grid(80, 30, 10, 8, 61, 13);
        let skel = skeleton(&g, &distance_to_edge(&g).unwrap(), &mut never).unwrap();
        let w = g.width();
        let centre_y = 8 + 6 + 1; // padded grid
        for x in (10 + 13)..(10 + 61 - 13) {
            let col: Vec<usize> = (0..g.height())
                .filter(|&y| skel[y * w + x + 1] != 0)
                .collect();
            assert_eq!(col, vec![centre_y], "column {x}");
        }
        // thinning keeps the area connected and inside the rectangle
        assert!(skel.iter().zip(&g.inside).all(|(s, i)| *s <= *i));
        let a = label_areas(&skel, w, g.height());
        assert_eq!(a.pixel_counts.len(), 1);
    }

    #[test]
    fn staircase_corners_go_and_lines_stay_connected() {
        // blobs of a hashed coarse pattern: many diagonal edges
        let r = Region::on_grid(1.0, 0, 0, 160, 120);
        let mask = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            let v =
                terrane_core::ops::hash::hash_unit(8, 3, i64::from(x / 11), i64::from(y / 9), 0);
            let ring = (x + 2 * y) % 23 < 3;
            if v > 0.45 && !ring { 1.0 } else { 0.0 }
        });
        let g = InsideGrid::from_mask(&mask, 0.5);
        let w = g.width();
        let mut thinned = g.inside.clone();
        thin(&mut thinned, w, g.height(), &mut never).unwrap();
        let before = label_areas(&thinned, w, g.height()).pixel_counts.len();
        let skel = skeleton(&g, &distance_to_edge(&g).unwrap(), &mut never).unwrap();
        assert_eq!(label_areas(&skel, w, g.height()).pixel_counts.len(), before);
        assert!(
            skel.iter().filter(|v| **v != 0).count() < thinned.iter().filter(|v| **v != 0).count()
        );
        for i in (0..skel.len()).filter(|&i| skel[i] != 0) {
            let p = neighbours(&skel, i, w);
            for (set, empty) in STAIRCASE_CORNERS {
                assert!(
                    !(set.iter().all(|k| p[*k] != 0) && empty.iter().all(|k| p[*k] == 0)),
                    "staircase corner at {i}"
                );
            }
        }
    }

    #[test]
    fn centre_distance_is_zero_at_the_edge_and_one_on_the_centre_line() {
        let g = rect_grid(80, 30, 10, 8, 61, 13);
        let s = Settings {
            mode: Mode::CentreDistance,
            threshold: 0.5,
        };
        let c = solve(&s, &g, never).unwrap();
        let at = |x: u32, y: u32| c.get(x + 1, y + 1, 0).unwrap();
        assert_eq!(at(40, 14), 1.0);
        assert!(at(40, 8) < 0.1, "{}", at(40, 8));
        assert_eq!(at(40, 7), 0.0);
        // it rises from the edge to the centre
        let column: Vec<f32> = (8..=14).map(|y| at(40, y)).collect();
        assert!(column.windows(2).all(|p| p[0] < p[1]), "{column:?}");
    }

    #[test]
    fn eval_keeps_the_large_area_with_its_soft_edge() {
        // S = 10 m; full resolution 2.5 m. A large square and a small one.
        let world = Region::on_grid(10.0, 0, 0, 40, 20);
        let mask_at = |x: f64, y: f64| -> f32 {
            let big = (20.0..200.0).contains(&x) && (20.0..180.0).contains(&y);
            let small = (300.0..330.0).contains(&x) && (50.0..80.0).contains(&y);
            if big || small { 1.0 } else { 0.0 }
        };
        let coarse = Field::from_fn(FieldKind::Mask, world, |x, y, _| {
            let p = world.pixel_center(i64::from(x), i64::from(y));
            mask_at(p.x, p.y)
        });
        let s = Settings {
            mode: Mode::KeepLargest { count: 1 },
            threshold: 0.5,
        };
        let state = solve(&s, &InsideGrid::from_mask(&coarse, 0.5), never).unwrap();
        let fine_r = Region::on_grid(2.5, 0, 0, 160, 80);
        let fine = Field::from_fn(FieldKind::Mask, fine_r, |x, y, _| {
            let p = fine_r.pixel_center(i64::from(x), i64::from(y));
            // a soft fringe of 0.3 just outside the big square
            if (200.0..205.0).contains(&p.x) && (20.0..180.0).contains(&p.y) {
                0.3
            } else {
                mask_at(p.x, p.y)
            }
        });
        let out = refine(&s, &state, &fine).unwrap();
        let at = |x: f64, y: f64| out.get((x / 2.5) as u32, (y / 2.5) as u32, 0).unwrap();
        assert_eq!(at(100.0, 100.0), 1.0);
        assert_eq!(at(201.0, 100.0), 0.3);
        assert_eq!(at(310.0, 60.0), 0.0);
        assert_eq!(at(250.0, 100.0), 0.0);
    }

    #[test]
    fn one_and_four_threads_give_the_same_bits() {
        let r = Region::on_grid(8.0, -3, 5, 300, 200);
        let [ix, iy] = r.world_px();
        let mask = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            terrane_core::ops::hash::hash_unit(
                4,
                2,
                (ix + i64::from(x)) / 9,
                (iy + i64::from(y)) / 7,
                0,
            )
        });
        let grid = InsideGrid::from_mask(&mask, 0.55);
        for mode in [
            Mode::RemoveSmall {
                min_area_m2: 20_000.0,
            },
            Mode::KeepLargest { count: 3 },
            Mode::Skeleton,
            Mode::CentreDistance,
        ] {
            let s = Settings {
                mode,
                threshold: 0.55,
            };
            let at = |threads| {
                let pool = terrane_core::eval::threads::EvalPool::new("t", threads, 0).unwrap();
                pool.install(|| solve(&s, &grid, never).unwrap())
            };
            assert!(at(1).bits_eq(&at(4)), "{mode:?}");
        }
    }

    #[test]
    fn prepare_then_tiles_equal_the_whole() {
        let s_region = Region::on_grid(16.0, -4, -4, 72, 72);
        let mask = Field::from_fn(FieldKind::Mask, s_region, |x, y, _| {
            let dx = x as f32 - 30.0;
            let dy = y as f32 - 36.0;
            if dx * dx + dy * dy < 300.0 || ((50..60).contains(&x) && (10..14).contains(&y)) {
                1.0
            } else {
                0.0
            }
        });
        let p = Params::defaults(PARAMS).with("mode", ParamValue::Enum("centre_distance".into()));
        let mut b = MemBackend::new(&SPEC, s_region)
            .with_params(&p)
            .unwrap()
            .input("mask", mask.clone());
        let g = b.run_prepare(&MaskRegions).unwrap();
        let fine_mask = |r: Region| resample(&mask, r, Filter::Nearest);
        let run = |r: Region| {
            let mut b = MemBackend::new(&SPEC, r)
                .with_params(&p)
                .unwrap()
                .input("mask", fine_mask(r))
                .global(g.clone());
            b.run(&MaskRegions).unwrap();
            b.output_field("mask").unwrap().clone()
        };
        let whole = run(Region::on_grid(4.0, 0, 0, 256, 256));
        let tile = Region::on_grid(4.0, 37, 101, 61, 47);
        assert!(run(tile).bits_eq(&whole.crop(&tile).unwrap()));
        assert!(whole.data().iter().any(|v| *v > 0.9));
        // a missing state is a contract error
        let mut b = MemBackend::new(&SPEC, tile).input("mask", fine_mask(tile));
        assert!(matches!(b.run(&MaskRegions), Err(NodeError::Contract(_))));
    }

    #[test]
    fn bad_params_are_errors_not_panics() {
        let p = Params::defaults(PARAMS).with("min_area", ParamValue::Float(f64::NAN));
        assert!(Settings::from_params(&p).is_err());
        let p = Params::defaults(PARAMS).with("mode", ParamValue::Enum("melt".into()));
        assert!(Settings::from_params(&p).is_err());
    }

    #[test]
    fn thinning_stops_on_cancel() {
        let g = rect_grid(40, 40, 5, 5, 30, 30);
        let mut image = g.inside.clone();
        let mut calls = 0;
        let res = thin(&mut image, g.width(), g.height(), &mut || {
            calls += 1;
            if calls == 3 {
                Err(NodeError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert!(matches!(res, Err(NodeError::Cancelled)));
    }

    // ----- through the evaluator -----

    /// Goldens at 256 px on the default world (S = 256, 64 m) of three modes on the highlands of
    /// fBm noise. `TERRANE_BLESS=1` rewrites them.
    #[test]
    fn goldens_of_removal_skeleton_and_centre_distance() {
        use crate::mask_morphology::test_graphs;
        let e = test_graphs::engine();
        let r = terrane_core::world::WorldInfo::default().grid_region(256);
        for (dir, label) in [
            ("mask_regions_remove_small", "Small Areas Removed"),
            ("mask_regions_skeleton", "Skeleton"),
            ("mask_regions_centre_distance", "Centre Distance"),
        ] {
            let (mut g, source) = test_graphs::source_graph();
            let (_, type_id, p) = test_graphs::fixture_nodes()
                .into_iter()
                .find(|(l, _, _)| *l == label)
                .unwrap();
            let n = test_graphs::add_mask_node(&mut g, source, type_id, label, &p);
            let mask = test_graphs::evaluate(&e, &g, n, "mask", r);
            assert!(mask.all_finite(), "{label}");
            assert!(mask.data().iter().any(|v| *v > 0.5), "{label} is empty");
            test_graphs::check_golden(dir, &mask);
        }
    }

    /// Keep largest at 1024 px (S = 1024) in tiles of 512 px equals the whole, and keeps fewer
    /// inside pixels than the input.
    #[test]
    fn tiles_of_512_equal_the_whole_at_1024() {
        use crate::mask_morphology::test_graphs;
        let e = test_graphs::engine();
        let w = terrane_core::world::WorldInfo::default();
        let (mut g, source) = test_graphs::source_graph();
        let p = Params::defaults(PARAMS)
            .with("mode", ParamValue::Enum("keep_largest".into()))
            .with("keep_count", ParamValue::Int(2));
        let n = test_graphs::add_mask_node(&mut g, source, SPEC.type_id, "Under Test", &p);
        let whole_region = w.grid_region(1024);
        let whole = test_graphs::evaluate(&e, &g, n, "mask", whole_region);
        let input = test_graphs::evaluate(&e, &g, source, "mask", whole_region);
        let inside = |f: &Field| f.data().iter().filter(|v| **v >= 0.5).count();
        assert!(inside(&whole) > 0 && inside(&whole) < inside(&input));
        let [ox, oy] = whole_region.world_px();
        for (tx, ty) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let t = Region::on_grid(whole_region.px, ox + 512 * tx, oy + 512 * ty, 512, 512);
            let part = test_graphs::evaluate(&e, &g, n, "mask", t);
            assert!(part.bits_eq(&whole.crop(&t).unwrap()), "tile {tx}, {ty}");
        }
    }

    /// Speed (`cargo test -p terrane-pack-basic --lib mask_regions_speed -- --ignored
    /// --nocapture`): single thread, best of 3. `prepare` at S = 1024 (the grid of the default
    /// world plus 5 %) and the tile phase on 1024 x 1024 pixels of 4 m (4x finer than S).
    #[test]
    #[ignore]
    fn mask_regions_speed() {
        let pool = terrane_core::eval::threads::EvalPool::new("speed", 1, 0).unwrap();
        let s_region = Region::on_grid(16.0, -52, -52, 1128, 1128);
        let blobs = |r: Region| {
            let [ix, iy] = r.world_px();
            let scale = (16.0 / r.px) as i64;
            Field::from_fn(FieldKind::Mask, r, |x, y, _| {
                let cell = |v: i64| v.div_euclid(24 * scale);
                terrane_core::ops::hash::hash_unit(
                    6,
                    0,
                    cell(ix + i64::from(x)),
                    cell(iy + i64::from(y)),
                    0,
                )
            })
        };
        let coarse = blobs(s_region);
        let fine_r = Region::on_grid(4.0, 1000, 1000, 1024, 1024);
        let fine = blobs(fine_r);
        let best_of_3 = |f: &(dyn Fn() + Sync)| {
            let mut best = f64::MAX;
            for _ in 0..3 {
                let t = std::time::Instant::now();
                pool.install(f);
                best = best.min(t.elapsed().as_secs_f64());
            }
            best
        };
        for mode in [
            Mode::RemoveSmall { min_area_m2: 1.0e6 },
            Mode::KeepLargest { count: 5 },
            Mode::Skeleton,
            Mode::CentreDistance,
        ] {
            let s = Settings {
                mode,
                threshold: 0.5,
            };
            let grid = InsideGrid::from_mask(&coarse, 0.5);
            let state = solve(&s, &grid, never).unwrap();
            let prepare = best_of_3(&|| {
                let g = InsideGrid::from_mask(&coarse, 0.5);
                assert!(solve(&s, &g, never).is_ok());
            });
            let tile = best_of_3(&|| {
                assert!(refine(&s, &state, &fine).is_ok());
            });
            println!(
                "{mode:?}: prepare at S = 1024 {:.0} ms, tile phase {:.1} ns/px",
                prepare * 1e3,
                tile * 1e9 / fine_r.pixel_count() as f64
            );
        }
    }

    #[test]
    fn conformance_of_this_node() {
        let report =
            terrane_testkit::conformance::check_node(Arc::new(MaskRegions), Tier::from_env());
        println!("{}", report.summary());
        assert!(report.is_ok(), "{}", report.summary());
    }
}
