//! ops::quilt: image quilting, the synthesis of a new field from patches of an exemplar.
//!
//! Owner: HL26 (Terrain Resynthesis). Other nodes that join patches can use it.
//!
//! **Method.** Efros and Freeman 2001 ("Image Quilting for Texture Synthesis and Transfer",
//! SIGGRAPH): square patches of `patch_px` pixels are laid on a regular grid in raster order
//! (rows from south to north, west to east inside a row); neighbours overlap by `overlap_px`.
//! For each grid cell a patch of the exemplar is chosen whose overlap with the patches already
//! placed has a small squared error, and the new patch is joined to the old ones along the
//! minimum-error boundary cut through the overlap (dynamic programming over the error surface).
//! Guerin, Digne, Galin and Peytavie 2016 ("Sparse representation of terrains for procedural
//! modeling", Computer Graphics Forum 35(2)) show that terrain elevation is well described by
//! patches of a real DEM; here the patches are copied whole (no sparse coding), which keeps the
//! fine detail of the source.
//!
//! **Search.** The candidates are a lattice over the source of about `candidates` places, its
//! start moved by a hash of the grid cell. The overlap error is scanned at every lattice place
//! (on every second pixel); the best few places are refined by a local pattern search with the
//! full error, and one of those within `tolerance` of the best is picked: the one with the
//! smallest error times a hashed factor between 1 and `1 + tolerance` ([`pick_with_variety`]).
//!
//! **Joins.** A patch's weight across a cut is a smoothstep of half-width `feather_px` (0: a
//! hard cut). The patches of one grid row are joined west to east into a strip, and the strips
//! south to north (see [`QuiltLayout::composite`]), the same way in [`quilt`] (on the synthesis
//! grid) and at any finer sampling, so a caller can resample the layout at full resolution with
//! the fine detail of the source.
//!
//! **Smooth joins** (optional, [`SmoothJoins`]). Two steps hide what the cut leaves:
//!
//! - a *membrane* per band: before a patch is joined to its row's strip, the differences
//!   between the strip and the patch on the old side of the cut are spread over the patch as a
//!   harmonic surface (`ops::laplace::solve`; the membrane of Farbman, Hoffer, Lipman, Cohen-Or
//!   and Lischinski 2009, "Coordinates for instant image cloning", SIGGRAPH), so the patch meets
//!   the old surface without a step (see `Lift`). Before a finished strip is joined to the rows
//!   below, a second membrane does the same for the strip across its joined south cut. So each
//!   membrane is pinned along the cut that the composite really uses, also in the corners where
//!   a cut of the strip runs through two patches;
//! - two bands (Burt and Adelson 1983, "A multiresolution spline with application to image
//!   mosaics", ACM ToG 2(4)): the low band of the exemplar (a Gaussian blur) is joined with a
//!   wide smoothstep across the whole overlap, and the rest with the narrow one along the cut,
//!   so beyond the cut the large shapes still blend towards the old ones and a change of slope
//!   is softened.
//!
//! The result of these steps on the synthesis grid, less the plain composite, is the
//! [`Quilted::correction`]: a field as smooth as the feather, which a caller interpolates and
//! adds to the plain composite of the fine source.
//!
//! **Determinism.** The choice is a pure function of the seed, the grid cell and the data: the
//! errors of each candidate are summed in a fixed order on one thread, `ops::par::map_chunks`
//! returns them in index order, ties keep the index order, and the membrane solve gives the same
//! bits at every thread count (`ops::laplace`). So the result has the same bits at every thread
//! count.

use crate::error::NodeError;
use crate::field::{Field, FieldKind};
use crate::ops::hash::{hash, hash_unit};
use crate::ops::laplace::{self, LaplaceCfg};
use crate::ops::{blur, fmath, par};
use crate::region::Region;

/// Hash salts: the x and y start of the candidate lattice, and the pick among the good ones.
const SALT_CANDIDATE_X: u32 = 0x5155_0001;
const SALT_CANDIDATE_Y: u32 = 0x5155_0002;
const SALT_PICK: u32 = 0x5155_0003;

/// Candidates per parallel task when the overlap errors are summed.
const CANDIDATES_PER_TASK: usize = 8;

/// The best lattice candidates that a local search improves; the pick is among these (see
/// `refine_best`).
pub const REFINED_CANDIDATES: usize = 8;

/// The lattice scan sums the overlap error on every second pixel in each direction (a quarter
/// of the work); the local search and the cut use every pixel.
const SCAN_SAMPLE_STEP: usize = 2;

/// Candidates closer than this share of a patch (on both axes) to the continuation of a
/// neighbour ([`continuations`]) are left out, so the result is a new arrangement and not the
/// input in large moved pieces. Own design: with the error of the best match near 0, the
/// tolerance of Efros and Freeman 2001 would allow only that continuation.
const NEAR_CONTINUATION_SHARE: f64 = 0.5;

/// Most V-cycles of one membrane solve (a patch is small; a few cycles suffice).
const MEMBRANE_CYCLES: u32 = 30;

/// The exemplar: a dense grid, row-major, row 0 south.
#[derive(Clone, Copy, Debug)]
pub struct Exemplar<'a> {
    pub w: usize,
    pub h: usize,
    pub values: &'a [f32],
}

impl Exemplar<'_> {
    #[inline]
    fn at(&self, x: usize, y: usize) -> f32 {
        self.values[y * self.w + x]
    }
}

/// The part of the exemplar that patches are copied from, in exemplar pixels. Every patch lies
/// fully inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceRect {
    pub x0: usize,
    pub y0: usize,
    pub w: usize,
    pub h: usize,
}

/// The settings of the smooth joins (see the module docs).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmoothJoins {
    /// Blur of the low band in pixels (0: no low band, every detail is joined at the cut).
    pub low_band_sigma_px: f64,
    /// Tolerance of the membrane solve, in the unit of the values.
    pub tolerance: f32,
}

/// The settings of one synthesis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuiltCfg {
    /// Patch side in synthesis pixels (at least 2).
    pub patch_px: usize,
    /// Overlap of neighbouring patches in pixels (1 to half the patch).
    pub overlap_px: usize,
    /// Half-width of the soft join across a cut, in pixels (0: a hard cut).
    pub feather_px: f32,
    /// Candidate source positions tested per patch.
    pub candidates: u32,
    /// Candidates with an error up to `(1 + tolerance)` times the best one are equally good
    /// (Efros and Freeman use 0.1).
    pub tolerance: f64,
    /// Share (0 to 1) of the mean height difference over the overlap by which a patch is moved
    /// up or down to meet its neighbours. 0 copies heights as they are.
    pub height_matching: f64,
    /// The membrane and the two bands; `None` joins by the cut alone.
    pub smooth_joins: Option<SmoothJoins>,
    pub seed: u64,
}

impl QuiltCfg {
    /// Checks the sizes against `src`: a patch must fit inside the source and the overlap must
    /// leave a step of at least half a patch.
    pub fn check(&self, src: &SourceRect) -> Result<(), String> {
        if self.patch_px < 2 || self.patch_px > src.w.min(src.h) {
            return Err(format!(
                "patch of {} px does not fit in a source of {} x {} px",
                self.patch_px, src.w, src.h
            ));
        }
        if self.overlap_px == 0 || 2 * self.overlap_px > self.patch_px {
            return Err(format!(
                "overlap of {} px must lie between 1 px and half the patch ({} px)",
                self.overlap_px, self.patch_px
            ));
        }
        let at_least_zero = |v: f64| v >= 0.0 && v.is_finite();
        if self.candidates == 0
            || !at_least_zero(self.tolerance)
            || !at_least_zero(f64::from(self.feather_px))
        {
            return Err("candidates must be at least 1, tolerance and feather at least 0".into());
        }
        if !(0.0..=1.0).contains(&self.height_matching) {
            return Err("height matching must lie between 0 and 1".into());
        }
        if let Some(smooth) = self.smooth_joins {
            let tolerance_ok = smooth.tolerance > 0.0 && smooth.tolerance.is_finite();
            if !at_least_zero(smooth.low_band_sigma_px) || !tolerance_ok {
                return Err("the low band blur must be 0 or more and the tolerance above 0".into());
            }
        }
        Ok(())
    }

    /// The step between patch origins.
    pub fn step_px(&self) -> usize {
        self.patch_px - self.overlap_px
    }

    /// The feather that leaves room for a cut inside the overlap: at most `(overlap - 1) / 2`.
    fn usable_feather(&self) -> f32 {
        self.feather_px
            .min((self.overlap_px as f32 - 1.0) * 0.5)
            .max(0.0)
    }
}

/// One placed patch: where it comes from and where its joins to the earlier patches run.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// Source origin (south-west pixel) in exemplar pixels.
    pub source: [usize; 2],
    /// Height added to the source values of this patch (see `QuiltCfg::height_matching`).
    pub offset: f32,
    /// The cut against the patch to the west: the join's position across the overlap, in
    /// pixels from the patch's west edge, one per patch row. Empty in the first column.
    pub west_cut: Vec<f32>,
    /// The cut against the patch to the south, one per patch column. Empty in the first row.
    pub south_cut: Vec<f32>,
}

/// The result of [`quilt`]: the patch grid and every placement, in raster order.
#[derive(Clone, Debug, PartialEq)]
pub struct QuiltLayout {
    pub patch_px: usize,
    pub step_px: usize,
    pub feather_px: f32,
    /// Patches per row and per column.
    pub nx: usize,
    pub ny: usize,
    /// `nx * ny` placements, index `b * nx + a` for grid cell `(a, b)`.
    pub placements: Vec<Placement>,
}

/// One patch that covers a sample position, with the position in patch pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cover {
    pub index: usize,
    pub u: f64,
    pub v: f64,
}

/// The two bands of the joins: the narrow one follows the cut with the feather; the wide one
/// spans the whole overlap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Band {
    Narrow,
    Wide,
}

/// The grid cells along one axis that cover a position: `(index, position in the patch)`.
type AxisCover = [Option<(usize, f64)>; 2];

impl QuiltLayout {
    /// The origin of patch `index` on the synthesis grid, in pixels.
    pub fn origin(&self, index: usize) -> [usize; 2] {
        [
            (index % self.nx) * self.step_px,
            (index / self.nx) * self.step_px,
        ]
    }

    /// The extent of the patch grid in pixels (at least the requested output size).
    pub fn extent(&self) -> [usize; 2] {
        [
            (self.nx - 1) * self.step_px + self.patch_px,
            (self.ny - 1) * self.step_px + self.patch_px,
        ]
    }

    /// The overlap of neighbouring patches in pixels.
    pub fn overlap_px(&self) -> usize {
        self.patch_px - self.step_px
    }

    /// The patches that cover the sample position `q` (synthesis pixels, continuous; `(0.5,
    /// 0.5)` is the centre of the first pixel), in raster order: at most four. A position
    /// outside the grid is clamped onto it.
    pub fn covering(&self, q: [f64; 2]) -> impl Iterator<Item = Cover> + '_ {
        let (cols, rows) = self.axes(q);
        rows.into_iter().flatten().flat_map(move |(b, v)| {
            cols.into_iter().flatten().map(move |(a, u)| Cover {
                index: b * self.nx + a,
                u,
                v,
            })
        })
    }

    /// The covering columns and rows of `q`, each ascending.
    fn axes(&self, q: [f64; 2]) -> (AxisCover, AxisCover) {
        let [ex, ey] = self.extent();
        (
            axis_cover(
                q[0].clamp(0.0, ex as f64),
                self.step_px,
                self.patch_px,
                self.nx,
            ),
            axis_cover(
                q[1].clamp(0.0, ey as f64),
                self.step_px,
                self.patch_px,
                self.ny,
            ),
        )
    }

    /// The composite at `q` (see [`QuiltLayout::covering`]), `value(cover)` giving each patch's
    /// source value there; the patch's offset is added here.
    ///
    /// The patches of one grid row are joined first, west to east, across their west cuts (a
    /// *strip*; its south cut is the south cuts of its patches joined with the same weights);
    /// the strips are then joined south to north across their south cuts. So the join is
    /// continuous also where the corner of a patch lies in the overlap of the next row.
    pub fn composite(&self, q: [f64; 2], mut value: impl FnMut(&Cover) -> f32) -> f32 {
        self.blend_by(q, Band::Narrow, |c| {
            value(c) + self.placements[c.index].offset
        })
    }

    /// The strip-wise blend of `value` (see [`QuiltLayout::composite`]). The first covering
    /// column of a row and the first covering row lie outside the overlaps of the later ones,
    /// so they have weight 1 and the result never depends on a start value.
    fn blend_by(&self, q: [f64; 2], band: Band, mut value: impl FnMut(&Cover) -> f32) -> f32 {
        let (cols, rows) = self.axes(q);
        let mut out = 0.0f32;
        for (row, (b, v)) in rows.into_iter().flatten().enumerate() {
            let mut strip = 0.0f32;
            let mut strip_cut = 0.0f32;
            for (col, (a, u)) in cols.into_iter().flatten().enumerate() {
                let index = b * self.nx + a;
                let weight = if col == 0 {
                    1.0
                } else {
                    self.west_weight(index, u, v, band)
                };
                if weight > 0.0 {
                    strip = mix(strip, value(&Cover { index, u, v }), weight);
                    strip_cut = mix(strip_cut, self.south_cut_at(index, u), weight);
                }
            }
            let weight = if row == 0 {
                1.0
            } else {
                self.across_cut(strip_cut, v, band)
            };
            out = mix(out, strip, weight);
        }
        out
    }

    /// The weight of patch `index` across its west cut at `(u, v)` (1 in the first column).
    fn west_weight(&self, index: usize, u: f64, v: f64, band: Band) -> f32 {
        let cut = &self.placements[index].west_cut;
        if cut.is_empty() {
            return 1.0;
        }
        self.across_cut(cut_at(cut, v), u, band)
    }

    /// The south cut of patch `index` at `u` (0 in the first row, where it is never used).
    fn south_cut_at(&self, index: usize, u: f64) -> f32 {
        let cut = &self.placements[index].south_cut;
        if cut.is_empty() { 0.0 } else { cut_at(cut, u) }
    }

    /// The weight of the later side of a cut at position `cut`, `d` pixels from the overlap's
    /// start: the weight at the pixel centres ([`QuiltLayout::weight_at_centre`]), linear
    /// between them. So a sampling finer than the synthesis grid joins the patches over the
    /// same pixels as the grid does, and a correction made on the grid (see
    /// [`Quilted::correction`]), interpolated the same way, still meets its join.
    fn across_cut(&self, cut: f32, d: f64, band: Band) -> f32 {
        let s = d - 0.5;
        let below = s.floor();
        let t = (s - below) as f32;
        let w0 = self.weight_at_centre(cut, below + 0.5, band);
        if t == 0.0 {
            return w0;
        }
        let w1 = self.weight_at_centre(cut, below + 1.5, band);
        fmath::lerp(w0, w1, t)
    }

    /// The weight of the later side of a cut at position `cut` at the pixel centre `d`. The
    /// wide join does not follow the cut: it spans the whole overlap, so its weight is the same
    /// all along the overlap and a cut that moves from pixel to pixel leaves no streaks in the
    /// large shapes.
    fn weight_at_centre(&self, cut: f32, d: f64, band: Band) -> f32 {
        let d = d as f32;
        if band == Band::Wide {
            return fmath::smoothstep(0.0, self.overlap_px() as f32, d);
        }
        let half = self.feather_px;
        if half <= 0.0 {
            return if d >= cut { 1.0 } else { 0.0 };
        }
        fmath::smoothstep(cut - half, cut + half, d)
    }
}

/// `lerp(a, b, t)` that gives `a` at `t <= 0` and `b` at `t >= 1` exactly, so a patch with
/// weight 1 replaces what lies under it bit for bit.
#[inline]
fn mix(a: f32, b: f32, t: f32) -> f32 {
    if t >= 1.0 {
        b
    } else if t <= 0.0 {
        a
    } else {
        fmath::lerp(a, b, t)
    }
}

/// The patches along one axis that cover `q`: `(grid index, position in the patch)`, ascending.
fn axis_cover(q: f64, step: usize, patch: usize, n: usize) -> AxisCover {
    let last = ((q / step as f64).floor().max(0.0) as usize).min(n - 1);
    let inside = |a: usize| {
        let u = q - (a * step) as f64;
        (u >= 0.0 && u < patch as f64).then_some((a, u))
    };
    let before = last.checked_sub(1).and_then(inside);
    match inside(last) {
        Some(c) => [before, Some(c)],
        // Only at the far end of the grid (q clamped to its extent): the last patch's edge.
        None => [
            before,
            Some((last, (q - (last * step) as f64).min(patch as f64))),
        ],
    }
}

/// The cut position at `along` patch pixels (continuous): linear between the per-pixel values
/// (pixel `t` at `t + 0.5`), held at the ends.
#[inline]
fn cut_at(cut: &[f32], along: f64) -> f32 {
    let s = (along - 0.5).clamp(0.0, (cut.len() - 1) as f64);
    let i0 = s.floor() as usize;
    let i1 = (i0 + 1).min(cut.len() - 1);
    fmath::lerp(cut[i0], cut[i1], (s - i0 as f64) as f32)
}

/// The result of [`quilt`] on the layout's grid (`extent` pixels, row-major, row 0 south).
#[derive(Clone, Debug, PartialEq)]
pub struct Quilted {
    pub layout: QuiltLayout,
    /// The synthesis.
    pub canvas: Vec<f32>,
    /// The synthesis less the plain composite ([`QuiltLayout::composite`] of the exemplar):
    /// what the smooth joins add. Empty without smooth joins.
    pub correction: Vec<f32>,
}

/// Quilts an output of at least `out_w x out_h` pixels from patches of `src` in `ex`.
/// `cancelled` is called once per patch.
pub fn quilt(
    ex: &Exemplar,
    src: SourceRect,
    out_w: usize,
    out_h: usize,
    cfg: &QuiltCfg,
    mut cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<Quilted, NodeError> {
    cfg.check(&src)
        .map_err(|msg| NodeError::Failed(format!("ops::quilt: {msg}")))?;
    if src.x0 + src.w > ex.w || src.y0 + src.h > ex.h || ex.values.len() != ex.w * ex.h {
        return Err(NodeError::Failed(format!(
            "ops::quilt: source {src:?} reaches beyond the exemplar ({} x {} px)",
            ex.w, ex.h
        )));
    }
    let step = cfg.step_px();
    let count = |n: usize| n.saturating_sub(cfg.overlap_px).div_ceil(step).max(1);
    let mut layout = QuiltLayout {
        patch_px: cfg.patch_px,
        step_px: step,
        feather_px: cfg.usable_feather(),
        nx: count(out_w),
        ny: count(out_h),
        placements: Vec::new(),
    };
    let bands = Bands::new(ex, cfg.smooth_joins)?;
    let mut canvas = Canvas::new(layout.extent());
    for b in 0..layout.ny {
        for a in 0..layout.nx {
            cancelled()?;
            let placement = place_patch(ex, &src, &canvas, &layout, cfg, [a, b]);
            layout.placements.push(placement);
            let index = layout.placements.len() - 1;
            let lift = match cfg.smooth_joins {
                Some(smooth) => patch_lift(ex, &bands, &canvas, &layout, index, smooth.tolerance)?,
                None => None,
            };
            canvas.paint_strip(ex, &bands, &layout, index, lift.as_ref());
        }
        if let Some(smooth) = cfg.smooth_joins {
            canvas.lift_strip(&layout, b, smooth.tolerance)?;
        }
        canvas.finish_row(&layout, b, bands.low_weight_band());
    }
    let surface = canvas.surface();
    let correction = match cfg.smooth_joins {
        Some(_) => correction(ex, &layout, &surface),
        None => Vec::new(),
    };
    Ok(Quilted {
        layout,
        canvas: surface,
        correction,
    })
}

/// The synthesis less the plain composite of `ex`, on the layout's grid.
fn correction(ex: &Exemplar, layout: &QuiltLayout, surface: &[f32]) -> Vec<f32> {
    let [w, _] = layout.extent();
    surface
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let q = [(i % w) as f64 + 0.5, (i / w) as f64 + 0.5];
            f - layout.composite(q, |c| source_value(ex, layout, c, ex.values))
        })
        .collect()
}

/// The value of `grid` (exemplar-sized) under cover `c`: the source pixel of that patch.
#[inline]
fn source_value(ex: &Exemplar, layout: &QuiltLayout, c: &Cover, grid: &[f32]) -> f32 {
    let [sx, sy] = layout.placements[c.index].source;
    let x = (sx + c.u as usize).min(ex.w - 1);
    let y = (sy + c.v as usize).min(ex.h - 1);
    grid[y * ex.w + x]
}

/// The two bands of the exemplar: the low band (blurred) and the band of the narrow join.
struct Bands {
    /// The low band, exemplar-sized; empty without smooth joins (then everything is joined at
    /// the cut).
    low: Vec<f32>,
}

impl Bands {
    fn new(ex: &Exemplar, smooth: Option<SmoothJoins>) -> Result<Self, NodeError> {
        let low = match smooth {
            Some(s) if s.low_band_sigma_px > 0.0 => {
                let region = Region::on_grid(1.0, 0, 0, ex.w as u32, ex.h as u32);
                let mut f = Field::new(FieldKind::Height, region);
                f.data_mut().copy_from_slice(ex.values);
                blur::gaussian(&f, region, s.low_band_sigma_px)?
                    .data()
                    .to_vec()
            }
            _ => Vec::new(),
        };
        Ok(Bands { low })
    }

    /// The low band at exemplar pixel `(x, y)` (0 without one).
    #[inline]
    fn low_at(&self, ex: &Exemplar, x: usize, y: usize) -> f32 {
        if self.low.is_empty() {
            0.0
        } else {
            self.low[y * ex.w + x]
        }
    }

    /// The join of the low layer: wide with a low band, else narrow (the low layer then holds
    /// only the offset and its lift).
    fn low_weight_band(&self) -> Band {
        if self.low.is_empty() {
            Band::Narrow
        } else {
            Band::Wide
        }
    }
}

/// The synthesis so far on the grid of the whole layout (row-major, row 0 south), in two layers
/// (the low band with the offsets, joined wide; the rest, joined narrow; each with its lift), each as
/// the finished grid rows (`below`) and the strip of the current row; and the strip's joined
/// south cut (the incremental form of [`QuiltLayout::composite`]).
struct Canvas {
    w: usize,
    low: Layer,
    high: Layer,
    strip_cut: Vec<f32>,
}

/// One layer of the [`Canvas`].
struct Layer {
    below: Vec<f32>,
    strip: Vec<f32>,
}

impl Layer {
    fn new(n: usize) -> Self {
        Layer {
            below: vec![0.0; n],
            strip: vec![0.0; n],
        }
    }
}

impl Canvas {
    fn new([w, h]: [usize; 2]) -> Self {
        Canvas {
            w,
            low: Layer::new(w * h),
            high: Layer::new(w * h),
            strip_cut: vec![0.0; w * h],
        }
    }

    /// The synthesis of the current row's strip at canvas pixel `i`.
    #[inline]
    fn strip_at(&self, i: usize) -> f32 {
        self.low.strip[i] + self.high.strip[i]
    }

    /// The synthesis of the finished rows at canvas pixel `i`.
    #[inline]
    fn below_at(&self, i: usize) -> f32 {
        self.low.below[i] + self.high.below[i]
    }

    /// The finished synthesis.
    fn surface(&self) -> Vec<f32> {
        (0..self.low.below.len())
            .map(|i| self.below_at(i))
            .collect()
    }

    /// Joins patch `index` onto the strip of its row across its west cut; `lift` (patch sized,
    /// see [`patch_lift`]) is added to the patch's layers.
    fn paint_strip(
        &mut self,
        ex: &Exemplar,
        bands: &Bands,
        layout: &QuiltLayout,
        index: usize,
        lift: Option<&Lift>,
    ) {
        let [ox, oy] = layout.origin(index);
        let placement = &layout.placements[index];
        let n = layout.patch_px;
        let low_band = bands.low_weight_band();
        for v in 0..n {
            for u in 0..n {
                let (pu, pv) = (u as f64 + 0.5, v as f64 + 0.5);
                let i = (oy + v) * self.w + ox + u;
                let [lift_low, lift_high] = lift.map_or([0.0; 2], |l| l.at(v * n + u));
                let [low, high] = patch_layers(ex, bands, placement, u, v);
                let narrow = layout.west_weight(index, pu, pv, Band::Narrow);
                let wide = layout.west_weight(index, pu, pv, low_band);
                self.high.strip[i] = mix(self.high.strip[i], high + lift_high, narrow);
                self.low.strip[i] = mix(self.low.strip[i], low + lift_low, wide);
                let cut = layout.south_cut_at(index, pu);
                self.strip_cut[i] = mix(self.strip_cut[i], cut, narrow);
            }
        }
    }

    /// Lifts the strip of grid row `b` onto the rows below: on the old side of the strip's
    /// joined south cut each layer of the strip takes the value of the rows below, and the
    /// differences spread over the strip as a harmonic surface (mirror edges). Nothing to do in
    /// the first row.
    fn lift_strip(
        &mut self,
        layout: &QuiltLayout,
        b: usize,
        tolerance: f32,
    ) -> Result<(), NodeError> {
        if b == 0 {
            return Ok(());
        }
        let first = b * layout.step_px * self.w;
        let n = layout.patch_px * self.w;
        let pins: Vec<Option<[f32; 2]>> = (0..n)
            .map(|k| {
                let i = first + k;
                let old_side = ((k / self.w) as f32 + 0.5) < self.strip_cut[i];
                old_side.then(|| {
                    [
                        self.low.below[i] - self.low.strip[i],
                        self.high.below[i] - self.high.strip[i],
                    ]
                })
            })
            .collect();
        let Some(lift) = Lift::solve(self.w, layout.patch_px, &pins, tolerance)? else {
            return Ok(());
        };
        for k in 0..n {
            let [low, high] = lift.at(k);
            self.low.strip[first + k] += low;
            self.high.strip[first + k] += high;
        }
        Ok(())
    }

    /// Joins the strip of grid row `b` onto the finished rows across its south cut.
    fn finish_row(&mut self, layout: &QuiltLayout, b: usize, low_band: Band) {
        let oy = b * layout.step_px;
        for v in 0..layout.patch_px {
            let row = (oy + v) * self.w;
            let pv = v as f64 + 0.5;
            for i in row..row + self.w {
                let (narrow, wide) = if b == 0 {
                    (1.0, 1.0)
                } else {
                    let cut = self.strip_cut[i];
                    (
                        layout.across_cut(cut, pv, Band::Narrow),
                        layout.across_cut(cut, pv, low_band),
                    )
                };
                self.high.below[i] = mix(self.high.below[i], self.high.strip[i], narrow);
                self.low.below[i] = mix(self.low.below[i], self.low.strip[i], wide);
            }
        }
    }
}

/// The two layers of the patch's source at patch pixel `(u, v)`: the low band with the
/// patch's offset, and the rest.
#[inline]
fn patch_layers(
    ex: &Exemplar,
    bands: &Bands,
    placement: &Placement,
    u: usize,
    v: usize,
) -> [f32; 2] {
    let [sx, sy] = placement.source;
    let low = bands.low_at(ex, sx + u, sy + v);
    [low + placement.offset, ex.at(sx + u, sy + v) - low]
}

/// The membrane of a patch or a strip, one harmonic surface per layer of the [`Canvas`]. Both
/// layers are pinned to the old ones on the whole old side of the cut, so neither join changes
/// the old surface and the new one meets it without a step. Beyond the cut the wide join of the
/// low layer still blends towards the old large shapes, which softens the change of slope
/// there.
struct Lift {
    low: Vec<f32>,
    high: Vec<f32>,
}

impl Lift {
    /// Solves the membranes of a `w x h` area: `pins[k]` holds the differences of the two
    /// layers where they are fixed. `None` when nothing is pinned.
    fn solve(
        w: usize,
        h: usize,
        pins: &[Option<[f32; 2]>],
        tolerance: f32,
    ) -> Result<Option<Lift>, NodeError> {
        let fixed: Vec<bool> = pins.iter().map(Option::is_some).collect();
        if !fixed.contains(&true) {
            return Ok(None);
        }
        let solve = LaplaceCfg {
            tolerance,
            max_cycles: MEMBRANE_CYCLES,
        };
        let layer = |band: usize| -> Result<Vec<f32>, NodeError> {
            let mut values: Vec<f32> = pins.iter().map(|p| p.map_or(0.0, |d| d[band])).collect();
            laplace::solve(w as u32, h as u32, &mut values, &fixed, &solve, None)?;
            Ok(values)
        };
        Ok(Some(Lift {
            low: layer(0)?,
            high: layer(1)?,
        }))
    }

    /// The lifts of the two layers at index `k`.
    #[inline]
    fn at(&self, k: usize) -> [f32; 2] {
        [self.low[k], self.high[k]]
    }
}

/// The membrane of patch `index` (patch-sized): on the old side of its west cut, the difference
/// between the strip's layers there and the patch's; elsewhere the harmonic surface through
/// those values. `None` in the first column, where the patch has no west cut. The south cut is
/// the strip's ([`Canvas::lift_strip`]).
fn patch_lift(
    ex: &Exemplar,
    bands: &Bands,
    canvas: &Canvas,
    layout: &QuiltLayout,
    index: usize,
    tolerance: f32,
) -> Result<Option<Lift>, NodeError> {
    let n = layout.patch_px;
    let [ox, oy] = layout.origin(index);
    let placement = &layout.placements[index];
    if placement.west_cut.is_empty() {
        return Ok(None);
    }
    let pins: Vec<Option<[f32; 2]>> = (0..n * n)
        .map(|k| {
            let (u, v) = (k % n, k / n);
            let old_side = (u as f32 + 0.5) < cut_at(&placement.west_cut, v as f64 + 0.5);
            old_side.then(|| {
                let i = (oy + v) * canvas.w + ox + u;
                let [low, high] = patch_layers(ex, bands, placement, u, v);
                [canvas.low.strip[i] - low, canvas.high.strip[i] - high]
            })
        })
        .collect();
    Lift::solve(n, n, &pins, tolerance)
}

/// The overlap regions of the patch at grid cell `(a, b)` against the earlier patches.
#[derive(Clone, Copy)]
struct Overlaps {
    west: bool,
    south: bool,
}

/// Chooses the source of the patch at grid cell `cell` and finds its cuts.
fn place_patch(
    ex: &Exemplar,
    src: &SourceRect,
    canvas: &Canvas,
    layout: &QuiltLayout,
    cfg: &QuiltCfg,
    cell: [usize; 2],
) -> Placement {
    let [a, b] = cell;
    let origin = [a * layout.step_px, b * layout.step_px];
    let overlaps = Overlaps {
        west: a > 0,
        south: b > 0,
    };
    let lattice = candidate_lattice(cfg, src, cell);
    let sums_at =
        |s: [usize; 2], step: usize| overlap_sums(ex, canvas, cfg, origin, s, overlaps, step);
    let continuations = continuations(layout, cell);
    let near = (layout.patch_px as f64 * NEAR_CONTINUATION_SHARE) as usize;
    let (candidates, errors) = if overlaps.west || overlaps.south {
        let error_at = |s: [usize; 2], step: usize| {
            if continuations
                .iter()
                .any(|c| s[0].abs_diff(c[0]) < near && s[1].abs_diff(c[1]) < near)
            {
                f64::INFINITY
            } else {
                sums_at(s, step).error(cfg)
            }
        };
        let scan: Vec<f64> = par::map_chunks(lattice.len(), CANDIDATES_PER_TASK, |range| {
            range
                .map(|i| error_at(lattice[i], SCAN_SAMPLE_STEP))
                .collect::<Vec<f64>>()
        })
        .concat();
        refine_best(src, cfg, &lattice, &scan, &|s| error_at(s, 1))
    } else {
        // The first patch has nothing to match: every lattice place is as good.
        let zeros = vec![0.0; lattice.len()];
        (lattice, zeros)
    };
    // The jitter of a candidate is a hash of its place and of the grid cell, so a candidate
    // keeps its jitter when the errors change.
    let cell_round = (b * layout.nx + a) as u32;
    let jitter: Vec<f64> = candidates
        .iter()
        .map(|&[x, y]| {
            f64::from(hash_unit(
                cfg.seed, SALT_PICK, x as i64, y as i64, cell_round,
            ))
        })
        .collect();
    let source = candidates[pick_with_variety(&errors, &jitter, cfg.tolerance)];
    let offset = sums_at(source, 1).offset(cfg) as f32;
    // The west cut runs against the strip of this row, the south cut against the rows below.
    let surface = |across: usize, along: usize, west: bool| {
        let (u, v) = if west {
            (across, along)
        } else {
            (along, across)
        };
        let i = (origin[1] + v) * canvas.w + origin[0] + u;
        let under = if west {
            canvas.strip_at(i)
        } else {
            canvas.below_at(i)
        };
        let d = ex.at(source[0] + u, source[1] + v) + offset - under;
        f64::from(d) * f64::from(d)
    };
    let cut = |present: bool, west: bool| {
        if present {
            boundary_cut(cfg, layout.feather_px, |k, t| surface(k, t, west))
        } else {
            Vec::new()
        }
    };
    Placement {
        source,
        offset,
        west_cut: cut(overlaps.west, true),
        south_cut: cut(overlaps.south, false),
    }
}

/// The source places that continue the west and the south neighbour of grid cell `cell` (the
/// neighbour's source moved by one step): a patch from there fits without error, so the input
/// would come through in large unchanged pieces.
fn continuations(layout: &QuiltLayout, cell: [usize; 2]) -> Vec<[usize; 2]> {
    let [a, b] = cell;
    let step = layout.step_px;
    let mut places = Vec::with_capacity(2);
    if a > 0 {
        let [x, y] = layout.placements[b * layout.nx + a - 1].source;
        places.push([x + step, y]);
    }
    if b > 0 {
        let [x, y] = layout.placements[(b - 1) * layout.nx + a].source;
        places.push([x, y + step]);
    }
    places
}

/// The candidate patch origins of grid cell `cell`: a lattice over the source with about
/// `cfg.candidates` places, its stride the same on both axes and its start moved by a hash of
/// the cell (so the places differ from patch to patch), in row-major order.
fn candidate_lattice(cfg: &QuiltCfg, src: &SourceRect, cell: [usize; 2]) -> Vec<[usize; 2]> {
    let [a, b] = [cell[0] as i64, cell[1] as i64];
    let span = [src.w - cfg.patch_px + 1, src.h - cfg.patch_px + 1];
    let area = (span[0] * span[1]) as f64;
    let stride = ((area / f64::from(cfg.candidates)).sqrt().floor() as usize).max(1);
    let start = |salt: u32, len: usize| hash(cfg.seed, salt, a, b, 0) as usize % stride.min(len);
    let (x0, y0) = (
        start(SALT_CANDIDATE_X, span[0]),
        start(SALT_CANDIDATE_Y, span[1]),
    );
    (y0..span[1])
        .step_by(stride)
        .flat_map(|y| (x0..span[0]).step_by(stride).map(move |x| [x, y]))
        .map(|[x, y]| [src.x0 + x, src.y0 + y])
        .collect()
}

/// The [`REFINED_CANDIDATES`] best scanned candidates, each improved by a local pattern search
/// with the full `error`, with those errors (in rank order). On a smooth field the error falls
/// smoothly towards the best match, so a few steps of halving size from the best lattice
/// places find it (the idea of PatchMatch, Barnes et al. 2009, "PatchMatch: a randomized
/// correspondence algorithm for structural image editing", SIGGRAPH).
fn refine_best(
    src: &SourceRect,
    cfg: &QuiltCfg,
    candidates: &[[usize; 2]],
    scan_errors: &[f64],
    error: &(impl Fn([usize; 2]) -> f64 + Sync),
) -> (Vec<[usize; 2]>, Vec<f64>) {
    let mut rank: Vec<usize> = (0..candidates.len()).collect();
    // Stable sort: equal errors keep the index order.
    rank.sort_by(|&i, &j| scan_errors[i].total_cmp(&scan_errors[j]));
    rank.truncate(REFINED_CANDIDATES);
    par::map_chunks(rank.len(), 1, |range| {
        range
            .map(|r| {
                let start = candidates[rank[r]];
                pattern_search(src, cfg, start, error(start), error)
            })
            .collect::<Vec<_>>()
    })
    .concat()
    .into_iter()
    .unzip()
}

/// Moves `start` (error `start_error`) step by step to a neighbour with a smaller error, with
/// steps from a quarter patch down to one pixel, staying inside the source.
fn pattern_search(
    src: &SourceRect,
    cfg: &QuiltCfg,
    start: [usize; 2],
    start_error: f64,
    error: &impl Fn([usize; 2]) -> f64,
) -> ([usize; 2], f64) {
    let max = [src.x0 + src.w - cfg.patch_px, src.y0 + src.h - cfg.patch_px];
    let min = [src.x0, src.y0];
    let (mut best, mut best_error) = (start, start_error);
    let mut step = (cfg.patch_px / 4).max(1);
    while step > 0 {
        let mut moved = false;
        for (axis, sign) in [(0, -1i64), (0, 1), (1, -1), (1, 1)] {
            let mut s = best;
            let p = s[axis] as i64 + sign * step as i64;
            if p < min[axis] as i64 || p > max[axis] as i64 {
                continue;
            }
            s[axis] = p as usize;
            let e = error(s);
            if e < best_error {
                (best, best_error, moved) = (s, e, true);
            }
        }
        if !moved {
            step /= 2;
        }
    }
    (best, best_error)
}

/// The sums of the differences `d = synthesis - candidate` over the overlaps.
#[derive(Clone, Copy, Default)]
struct OverlapSums {
    sum: f64,
    sum_sq: f64,
    count: f64,
}

impl OverlapSums {
    /// The height offset `k * mean(d)` with `k = cfg.height_matching`.
    fn offset(&self, cfg: &QuiltCfg) -> f64 {
        if self.count > 0.0 {
            cfg.height_matching * self.sum / self.count
        } else {
            0.0
        }
    }

    /// The summed squared difference after the offset `o = k * mean(d)`:
    /// `sum (d - o)^2 = sum d^2 - n mean^2 (2k - k^2)`, never below 0.
    fn error(&self, cfg: &QuiltCfg) -> f64 {
        if self.count <= 0.0 {
            return 0.0;
        }
        let k = cfg.height_matching;
        let mean = self.sum / self.count;
        (self.sum_sq - self.count * mean * mean * (2.0 * k - k * k)).max(0.0)
    }
}

/// The sums of the differences over the overlaps, on every `step`-th pixel in each direction:
/// the west overlap against the strip of this row, the south overlap against the rows below
/// (the corner counts in both).
fn overlap_sums(
    ex: &Exemplar,
    canvas: &Canvas,
    cfg: &QuiltCfg,
    origin: [usize; 2],
    source: [usize; 2],
    overlaps: Overlaps,
    step: usize,
) -> OverlapSums {
    let n = cfg.patch_px;
    let o = cfg.overlap_px;
    let mut sums = OverlapSums::default();
    let mut add = |under: f32, u: usize, v: usize| {
        let d = f64::from(under) - f64::from(ex.at(source[0] + u, source[1] + v));
        sums.sum += d;
        sums.sum_sq += d * d;
        sums.count += 1.0;
    };
    let index = |u: usize, v: usize| (origin[1] + v) * canvas.w + origin[0] + u;
    if overlaps.west {
        for v in (0..n).step_by(step) {
            (0..o)
                .step_by(step)
                .for_each(|u| add(canvas.strip_at(index(u, v)), u, v));
        }
    }
    if overlaps.south {
        for v in (0..o).step_by(step) {
            (0..n)
                .step_by(step)
                .for_each(|u| add(canvas.below_at(index(u, v)), u, v));
        }
    }
    sums
}

/// The minimum-error cut through one overlap strip: `error(k, t)` is the squared difference at
/// `k` pixels across the strip and `t` pixels along it. The cut stays one feather inside the
/// strip; the result is the join position (pixel centre `k + 0.5`) per step along the strip.
fn boundary_cut(cfg: &QuiltCfg, feather: f32, error: impl Fn(usize, usize) -> f64) -> Vec<f32> {
    let feather = f64::from(feather);
    let first = (feather - 0.5).ceil().max(0.0) as usize;
    let last = ((cfg.overlap_px as f64 - feather - 0.5).floor() as usize).max(first);
    let kc = last - first + 1;
    let steps = cfg.patch_px;
    let mut cost = vec![0.0f64; steps * kc];
    for t in 0..steps {
        for k in 0..kc {
            cost[t * kc + k] = error(first + k, t);
        }
    }
    min_error_path(&cost, steps, kc)
        .into_iter()
        .map(|k| (first + k) as f32 + 0.5)
        .collect()
}

/// The path of least summed cost through `cost` (`steps` rows of `kc` candidates) that moves at
/// most one candidate per step (Efros and Freeman 2001, dynamic programming). Ties prefer a
/// straight step, then the lower candidate, so the path is a pure function of the costs.
pub fn min_error_path(cost: &[f64], steps: usize, kc: usize) -> Vec<usize> {
    if steps == 0 || kc == 0 {
        return Vec::new();
    }
    let mut acc: Vec<f64> = cost[..kc].to_vec();
    let mut next = vec![0.0f64; kc];
    // from[t * kc + k]: the candidate of step t - 1 that the best path to (t, k) came from.
    let mut from = vec![0usize; steps * kc];
    for t in 1..steps {
        for k in 0..kc {
            let mut best = (acc[k], k);
            for j in [k.wrapping_sub(1), k + 1] {
                if j < kc && acc[j] < best.0 {
                    best = (acc[j], j);
                }
            }
            next[k] = best.0 + cost[t * kc + k];
            from[t * kc + k] = best.1;
        }
        std::mem::swap(&mut acc, &mut next);
    }
    let end = (0..kc).fold(0, |b, k| if acc[k] < acc[b] { k } else { b });
    let mut path = vec![0usize; steps];
    path[steps - 1] = end;
    for t in (1..steps).rev() {
        path[t - 1] = from[t * kc + path[t]];
    }
    path
}

/// The index of the candidate with the smallest `error * (1 + tolerance * jitter)`, `jitter[i]`
/// in `[0, 1)` a hash of the candidate (ties: the smaller jitter, then the lower index). So a
/// candidate up to `(1 + tolerance)` times worse than the best can win: the random pick among
/// the good matches of Efros and Freeman 2001. Unlike a pick by rank among the good ones, a
/// small change of the errors changes the pick only where two scores nearly tie, so a slightly
/// different input (a supersampled one, for example) mostly gives the same layout. Non-finite
/// errors are never chosen unless all are; an empty list gives 0.
pub fn pick_with_variety(errors: &[f64], jitter: &[f64], tolerance: f64) -> usize {
    let score = |i: usize| {
        let e = errors[i];
        let s = if e.is_finite() {
            e * (1.0 + tolerance * jitter[i])
        } else {
            f64::INFINITY
        };
        (s, jitter[i])
    };
    (0..errors.len().min(jitter.len()))
        .min_by(|&i, &j| {
            let (si, ji) = score(i);
            let (sj, jj) = score(j);
            si.total_cmp(&sj).then(ji.total_cmp(&jj))
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::eval::threads::EvalPool;

    /// Stripes along x with a period of `period` px: a pattern quilting can continue exactly.
    fn stripes(w: usize, h: usize, period: f32) -> Vec<f32> {
        (0..w * h)
            .map(|i| fmath::sin((i % w) as f32 * std::f32::consts::TAU / period))
            .collect()
    }

    fn cfg() -> QuiltCfg {
        QuiltCfg {
            patch_px: 16,
            overlap_px: 4,
            feather_px: 1.0,
            candidates: 64,
            tolerance: 0.1,
            height_matching: 0.0,
            smooth_joins: None,
            seed: 7,
        }
    }

    fn smooth() -> QuiltCfg {
        QuiltCfg {
            smooth_joins: Some(SmoothJoins {
                low_band_sigma_px: 1.0,
                tolerance: 1e-4,
            }),
            ..cfg()
        }
    }

    fn whole(w: usize, h: usize) -> SourceRect {
        SourceRect { x0: 0, y0: 0, w, h }
    }

    fn quilted(values: &[f32], w: usize, h: usize, out: usize, cfg: &QuiltCfg) -> Quilted {
        let ex = Exemplar { w, h, values };
        quilt(&ex, whole(w, h), out, out, cfg, || Ok(())).unwrap()
    }

    fn run(values: &[f32], w: usize, h: usize, out: usize, cfg: &QuiltCfg) -> QuiltLayout {
        quilted(values, w, h, out, cfg).layout
    }

    /// The largest step between x neighbours of an `n x n` image, less `slope`.
    fn max_x_step(img: &[f32], n: usize, slope: f32) -> f32 {
        (0..n)
            .flat_map(|y| (1..n).map(move |x| (y, x)))
            .map(|(y, x)| (img[y * n + x] - img[y * n + x - 1] - slope).abs())
            .fold(0.0f32, f32::max)
    }

    /// The layout resampled on its own grid.
    fn render(layout: &QuiltLayout, values: &[f32], w: usize, out: usize) -> Vec<f32> {
        let mut img = vec![0.0; out * out];
        for y in 0..out {
            for x in 0..out {
                let q = [x as f64 + 0.5, y as f64 + 0.5];
                img[y * out + x] = layout.composite(q, |c| {
                    let [sx, sy] = layout.placements[c.index].source;
                    values[(sy + c.v as usize) * w + sx + c.u as usize]
                });
            }
        }
        img
    }

    #[test]
    fn min_error_path_follows_the_cheap_column() {
        let (steps, kc) = (6, 4);
        let mut cost = vec![1.0; steps * kc];
        for t in 0..steps {
            cost[t * kc + 1] = 0.0;
        }
        cost[3 * kc + 1] = 5.0;
        cost[3 * kc + 2] = 0.0;
        let p = min_error_path(&cost, steps, kc);
        assert_eq!(p, vec![1, 1, 1, 2, 1, 1]);
        assert!(min_error_path(&[], 0, 0).is_empty());
    }

    #[test]
    fn pick_chooses_only_good_candidates() {
        let errors = [5.0, 1.0, 1.05, 3.0, f64::NAN];
        let mut chosen = [false; 5];
        for h in 0..64u32 {
            let jitter: Vec<f64> = (0..5)
                .map(|i| f64::from(hash_unit(7, 1, i, 0, h)))
                .collect();
            let i = pick_with_variety(&errors, &jitter, 0.1);
            assert!(i == 1 || i == 2, "{i}");
            chosen[i] = true;
            assert_eq!(pick_with_variety(&errors, &jitter, 0.0), 1);
        }
        assert!(chosen[1] && chosen[2], "both good candidates win sometimes");
        assert_eq!(pick_with_variety(&[], &[], 0.1), 0);
        // Equal errors (the first patch): the smallest jitter wins.
        assert_eq!(pick_with_variety(&[0.0; 3], &[0.5, 0.2, 0.9], 0.1), 1);
    }

    #[test]
    fn a_small_change_of_the_errors_keeps_the_pick() {
        let errors = [3.0, 1.0, 1.04, 1.2, 1.09];
        let jitter = [0.1, 0.9, 0.3, 0.0, 0.5];
        let pick = pick_with_variety(&errors, &jitter, 0.1);
        let nudged: Vec<f64> = errors.iter().map(|e| e * 1.001).collect();
        assert_eq!(pick_with_variety(&nudged, &jitter, 0.1), pick);
    }

    #[test]
    fn bad_sizes_are_refused() {
        let src = whole(32, 32);
        let mut c = cfg();
        assert!(c.check(&src).is_ok());
        c.patch_px = 40;
        assert!(c.check(&src).is_err());
        let mut c = cfg();
        c.overlap_px = 9;
        assert!(c.check(&src).is_err());
        c.overlap_px = 0;
        assert!(c.check(&src).is_err());
    }

    #[test]
    fn layout_covers_the_output_and_every_sample_has_a_first_patch() {
        let values = stripes(48, 48, 12.0);
        let layout = run(&values, 48, 48, 100, &cfg());
        let [ex, ey] = layout.extent();
        assert!(ex >= 100 && ey >= 100);
        assert_eq!(layout.placements.len(), layout.nx * layout.ny);
        for q in [[0.5, 0.5], [13.5, 2.5], [99.5, 99.5], [-4.0, 500.0]] {
            let covers: Vec<Cover> = layout.covering(q).collect();
            assert!(!covers.is_empty() && covers.len() <= 4, "{q:?}");
            assert!(covers.windows(2).all(|w| w[0].index < w[1].index));
        }
    }

    #[test]
    fn quilted_stripes_have_no_visible_seam() {
        // The cut seeks the path where the patches agree; with stripes a matching phase exists,
        // so every step between neighbours stays near the pattern's own steepest step.
        let period = 12.0;
        let values = stripes(64, 64, period);
        let layout = run(&values, 64, 64, 96, &cfg());
        let img = render(&layout, &values, 64, 96);
        let own_step = std::f32::consts::TAU / period;
        let max_step = (0..96)
            .flat_map(|y| (1..96).map(move |x| (y, x)))
            .map(|(y, x)| (img[y * 96 + x] - img[y * 96 + x - 1]).abs())
            .fold(0.0f32, f32::max);
        assert!(max_step <= own_step * 1.25, "{max_step} vs {own_step}");
        // Rows stay copies of the stripe pattern: no step along y beyond rounding.
        let max_y_step = (1..96)
            .flat_map(|y| (0..96).map(move |x| (y, x)))
            .map(|(y, x)| (img[y * 96 + x] - img[(y - 1) * 96 + x]).abs())
            .fold(0.0f32, f32::max);
        assert!(max_y_step <= own_step * 0.25, "{max_y_step}");
    }

    #[test]
    fn height_matching_continues_a_ramp() {
        // A ramp along x: a moved patch meets its neighbours exactly once it is lifted by the
        // mean difference, so the quilt is a ramp too, longer than the exemplar.
        let (w, out) = (40, 120);
        let values: Vec<f32> = (0..w * w).map(|i| (i % w) as f32).collect();
        let matched = QuiltCfg {
            height_matching: 1.0,
            ..cfg()
        };
        let layout = run(&values, w, w, out, &matched);
        let img = render(&layout, &values, w, out);
        let max_step = max_x_step(&img, out, 1.0);
        assert!(max_step < 1e-3, "{max_step}");
        let top = img.iter().copied().fold(f32::MIN, f32::max);
        assert!(top > w as f32, "{top}");
    }

    #[test]
    fn the_canvas_equals_the_composite_of_the_layout() {
        let values: Vec<f32> = (0..48 * 48).map(|i| fmath::sin(i as f32 * 0.11)).collect();
        let q = quilted(&values, 48, 48, 70, &cfg());
        let [w, h] = q.layout.extent();
        assert_eq!(q.canvas.len(), w * h);
        let img = render(&q.layout, &values, 48, w.min(h));
        for y in 0..h.min(w) {
            for x in 0..w.min(h) {
                assert_eq!(img[y * w.min(h) + x], q.canvas[y * w + x], "{x} {y}");
            }
        }
    }

    #[test]
    fn smooth_joins_remove_the_steps_of_the_joins() {
        // A ramp quilted without height matching: every hard join is a step. With smooth joins
        // each patch is lifted onto the synthesis by its membrane, so the ramp's slope stays.
        let (w, out) = (40, 64);
        let values: Vec<f32> = (0..w * w).map(|i| (i % w) as f32).collect();
        let plain = quilted(&values, w, w, out, &cfg());
        let smoothed = quilted(&values, w, w, out, &smooth());
        let [ew, _] = smoothed.layout.extent();
        let before = max_x_step(&plain.canvas, ew, 1.0);
        let after = max_x_step(&smoothed.canvas, ew, 1.0);
        assert!(before > 3.0, "{before}");
        assert!(after < 0.05, "{after}");
        assert!(plain.correction.is_empty());
    }

    #[test]
    fn smooth_joins_leave_no_step_in_the_corners() {
        // Rough, non-repeating terrain: no patch continues its neighbours exactly, so every
        // join, the corners where four patches meet included, must be hidden by the membranes
        // (an overlap of 8 px: half of this small patch, about the 32 px that the default of
        // 25 % gives at S = 1024).
        let n = 64;
        let values: Vec<f32> = (0..n * n)
            .map(|i| {
                let (x, y) = ((i % n) as f32, (i / n) as f32);
                9.0 * fmath::sin(x * 0.21 + 2.0 * fmath::sin(y * 0.13))
                    + 5.0 * fmath::cos(y * 0.29 - x * 0.07)
            })
            .collect();
        let q = quilted(
            &values,
            n,
            n,
            100,
            &QuiltCfg {
                overlap_px: 8,
                ..smooth()
            },
        );
        let [w, h] = q.layout.extent();
        let steepest = |img: &[f32], w: usize, h: usize| {
            let mut most = 0.0f32;
            for y in 1..h {
                for x in 1..w {
                    let here = img[y * w + x];
                    most = most
                        .max((here - img[y * w + x - 1]).abs())
                        .max((here - img[(y - 1) * w + x]).abs());
                }
            }
            most
        };
        let own = steepest(&values, n, n);
        let got = steepest(&q.canvas, w, h);
        let plain = quilted(
            &values,
            n,
            n,
            100,
            &QuiltCfg {
                overlap_px: 8,
                ..cfg()
            },
        );
        let plain_steepest = steepest(&plain.canvas, w, h);
        assert!(got <= own * 1.25, "{got} vs {own}");
        // The check can see a seam: the cut alone leaves steps far beyond the terrain's own.
        assert!(plain_steepest > own * 1.5, "{plain_steepest} vs {own}");
    }

    #[test]
    fn no_patch_continues_its_neighbour() {
        // A smooth ramp-like field: the continuation of a neighbour would fit best.
        let values: Vec<f32> = (0..64 * 64)
            .map(|i| fmath::sin((i % 64) as f32 * 0.05) * 10.0 + (i / 64) as f32 * 0.2)
            .collect();
        let layout = run(&values, 64, 64, 90, &cfg());
        let near = (layout.patch_px as f64 * NEAR_CONTINUATION_SHARE) as usize;
        for b in 0..layout.ny {
            for a in 0..layout.nx {
                let [x, y] = layout.placements[b * layout.nx + a].source;
                for [cx, cy] in continuations(&layout, [a, b]) {
                    let close = x.abs_diff(cx) < near && y.abs_diff(cy) < near;
                    assert!(!close, "patch ({a}, {b}) continues its neighbour");
                }
            }
        }
    }

    #[test]
    fn the_correction_is_the_synthesis_less_the_plain_composite() {
        let values: Vec<f32> = (0..48 * 48).map(|i| fmath::sin(i as f32 * 0.11)).collect();
        let q = quilted(&values, 48, 48, 70, &smooth());
        let [w, h] = q.layout.extent();
        let n = w.min(h);
        let img = render(&q.layout, &values, 48, n);
        for y in 0..n {
            for x in 0..n {
                let i = y * w + x;
                let d = (img[y * n + x] + q.correction[i] - q.canvas[i]).abs();
                assert!(d < 1e-5, "{x} {y}: {d}");
            }
        }
    }

    #[test]
    fn the_layout_is_the_same_at_every_thread_count() {
        let values: Vec<f32> = (0..64 * 64)
            .map(|i| fmath::sin(i as f32 * 0.37) * fmath::cos((i / 64) as f32 * 0.21))
            .collect();
        let at = |threads: u32| {
            let pool = EvalPool::new("quilt", threads, 0).unwrap();
            pool.install(|| quilted(&values, 64, 64, 80, &smooth()))
        };
        let one = at(1);
        for threads in [2, 4, 7] {
            assert_eq!(at(threads), one, "{threads} threads");
        }
    }

    #[test]
    fn another_seed_gives_another_layout() {
        let values = stripes(64, 64, 10.0);
        let a = run(&values, 64, 64, 64, &cfg());
        let b = run(&values, 64, 64, 64, &QuiltCfg { seed: 8, ..cfg() });
        assert_ne!(a.placements, b.placements);
    }

    #[test]
    fn a_hard_cut_copies_exemplar_values() {
        let values: Vec<f32> = (0..48 * 48).map(|i| fmath::sin(i as f32 * 0.37)).collect();
        let hard = QuiltCfg {
            feather_px: 0.0,
            ..cfg()
        };
        let q = quilted(&values, 48, 48, 64, &hard);
        assert!(q.canvas.iter().all(|v| values.contains(v)));
    }

    #[test]
    fn cancel_stops_the_synthesis() {
        let values = stripes(32, 32, 8.0);
        let ex = Exemplar {
            w: 32,
            h: 32,
            values: &values,
        };
        let mut calls = 0;
        let r = quilt(&ex, whole(32, 32), 64, 64, &cfg(), || {
            calls += 1;
            if calls > 2 {
                Err(NodeError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert!(matches!(r, Err(NodeError::Cancelled)));
    }
}
