//! Dendritic noise: the distance to a branching network of downhill links, built level by
//! level from local information only, so river-network valleys (or ridges) appear with no
//! global solve. The Noise node's kind Dendritic (HL8, M3). Pointwise, CPU only.
//!
//! # Method
//!
//! After Gaillard, Benes, Guerin, Galin, Rohmer and Cani 2019, "Dendry: a procedural model for
//! dendritic patterns" (ACM I3D): a multi-resolution set of jittered points whose links follow
//! a smooth control function downhill, with the height taken from the distance to the nearest
//! link. The construction here is our own design on that idea:
//!
//! - **Levels.** Level `k` has cells of `period / 2^k` metres. The lattices are exactly nested:
//!   the level-0 lattice position of a pixel (`lattice2`, Q32.32) gives every finer cell from
//!   its fraction bits, so all levels agree on which cell holds a position.
//! - **Points.** Every cell holds one point, jittered by [`JITTER`] from the hash of the level
//!   and the cell.
//! - **Terrain so far.** The height of a point of level `k` is
//!   `T_k = CONTROL_SHARE * c + (1 - CONTROL_SHARE) * (1 - sum_{j<k} w_j profile(d_j / HALF_WIDTH))`:
//!   `c` is the control function of the paper (a smooth gradient fBm of
//!   [`CONTROL_PERIODS`] level-0 cells, mapped to `0..1`), `d_j` the distance to the nearest link
//!   of level `j` in cells of that level, `w_j` the level weights
//!   (`roughness^(LEVEL_DEPTH_EXPONENT j)`, normalised) and `profile(t) = (1 - min(t, 1))^2` a
//!   V-shaped valley with soft shoulders.
//! - **Links.** As in the paper, a point of level `k >= 1` that lies within [`ATTACH_RADIUS`]
//!   (cells of level `k`) of a link of a coarser level links straight to the nearest point of
//!   that link: tributaries join the stem along its length. Any other point links to the
//!   lowest of its 8 neighbours that is lower than itself (steepest descent on the terrain so
//!   far; ties go to the first in a fixed order). Points near a coarser valley lie low, so these
//!   chains run toward the valley and end in an attachment. Steepest-descent links fall
//!   strictly and attachments end the chains of their level, so each level's links form a
//!   forest (no loops).
//! - **Curves.** The paper smooths its segments into curves. Here a link is the cubic Hermite
//!   curve that leaves its start along the chord and arrives at its end along the end point's
//!   own outflow, so a river bends smoothly through each point and tributaries join the stem
//!   along its direction. The curve leaves the chord by at most [`MEANDER`] cells (its end
//!   tangent is shortened when needed) and is drawn as [`LINK_POINTS`] points.
//! - **Output.** At a pixel `u = T_L` (valleys) or `1 - T_L` (ridges), `L` the number of
//!   levels, in `0..1`.
//!
//! # Locality and tiles
//!
//! A steepest-descent link joins neighbouring cells and leaves its chord by at most
//! [`MEANDER`]; an attachment reaches at most [`ATTACH_RADIUS`] + [`MEANDER`] from its start.
//! So a link that starts 3 or more cells away from a cell stays at least
//! `2 - max(1, ATTACH_RADIUS) - MEANDER >= HALF_WIDTH` away from it (the constant assertions
//! below), and the links of the 5 x 5 cells around a cell are all that can come within
//! [`HALF_WIDTH`] of it. The profile only sees `min(d, HALF_WIDTH)`, which is therefore exact:
//! the value is continuous across cell borders and a pure function of the world position, so
//! tiles equal the whole bit for bit. (Choosing those links needs the heights of the points
//! around them, and attachments need the coarser links near their start: the caches below
//! fetch them on demand.)
//!
//! # Caches
//!
//! Heights, outflows, links, the per-cell lists of nearby links and, for the pixels, the
//! segments of those links that can reach each quarter of a cell are pure functions of their
//! cell, so [`DendriticCache`] keeps them while one band of rows is evaluated (bounded by
//! [`CACHE_LIMIT`] entries per map; a full map is cleared, which changes no result).

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use terrane_core::error::NodeError;
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::value::{Freq, LPos2, NoiseKey, WPos, lattice2};
use terrane_core::ops::{fmath, hash};

/// Most levels of the network (the Noise node's octaves are clamped to it). Six levels span a
/// factor 32 in branch spacing; each level costs about as much as the first.
pub const MAX_LEVELS: u32 = 6;
/// Half width of a valley in cells of its level: the profile is 0 at this distance from a link.
/// Half a cell leaves room between the valleys of neighbouring links (0.75 made wide,
/// overlapping V-shaped facets in the 1024 px renders).
pub const HALF_WIDTH: f64 = 0.5;
/// Level weights fall by `roughness^LEVEL_DEPTH_EXPONENT` per level. With the default
/// roughness 0.5 each level's valleys are 0.35 times as deep and half as wide as the level
/// before, so their flanks are 0.7 times as steep: the main valleys stay readable (with the
/// exponent 1, all levels were equally steep and the renders looked like crumpled paper).
pub const LEVEL_DEPTH_EXPONENT: f64 = 1.5;
/// Largest distance of a link's curve from its chord, in cells of its level.
pub const MEANDER: f64 = 0.25;
/// Largest distance, in cells of its level, at which a point links straight to the nearest
/// coarser link instead of to a neighbour (the attachment of Dendry: tributaries join the
/// stem along its length). One cell: the points flanking a stem attach to it.
pub const ATTACH_RADIUS: f64 = 1.0;
/// Points of the polyline that draws a link's curve (start and end included).
pub const LINK_POINTS: usize = 4;
/// Largest value of the Hermite basis `|h11(u)| = u^2 - u^3` on `0..1` (at `u = 2/3`).
const HERMITE_H11_MAX: f64 = 4.0 / 27.0;
/// Jitter of the points inside their cells (1 = anywhere in the cell). Below 1 so that two
/// points never coincide and every link has a length.
pub const JITTER: f64 = 0.9;
/// Period of the control function in level-0 cells: many cells per slope, so that the
/// level-0 links join into long rivers before they reach a pit (with 4 cells and 3 octaves the
/// pits were 1 to 2 cells apart and each drew a star of straight links).
pub const CONTROL_PERIODS: f32 = 16.0;
/// Octaves of the control function (smooth: only the large slopes steer the rivers).
pub const CONTROL_OCTAVES: u32 = 2;
/// Share of the control function in the output; the rest is the valleys.
pub const CONTROL_SHARE: f64 = 0.35;
/// Entries per cache map before it is cleared (bounds memory for wide bands; about 3 MB).
pub const CACHE_LIMIT: usize = 1 << 15;

// The locality argument of the module doc needs these.
const _: () = assert!(HALF_WIDTH + MEANDER <= 1.0);
const _: () = assert!(ATTACH_RADIUS + MEANDER + HALF_WIDTH <= 2.0);

/// Salt of the point positions (the level is the hash round).
const POINT_SALT: u32 = 0xD3D7_0001;
/// Salt of the control function.
const CONTROL_SALT: u32 = 0xD3D7_0003;
/// Mixed into a point's hash for its y offset.
const Y_SALT: u32 = 0x68E3_1DA4;
/// Lacunarity and roughness of the control fBm.
const CONTROL_LACUNARITY: f32 = 2.0;
const CONTROL_ROUGHNESS: f32 = 0.5;
/// 2^32, the scale of Q32.32 and of the 32 fraction bits of a lattice position.
const TWO_POW_32: f64 = 4_294_967_296.0;

/// The 8 neighbours of a cell in the fixed order of the tie rule.
const NEIGHBOURS: [(i64, i64); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

/// A 2D position in cells of one level, relative to the corner of a cell.
type Vec2 = [f64; 2];

/// The dendritic noise of one Noise node, ready to evaluate.
#[derive(Clone, Debug, PartialEq)]
pub struct DendriticPlan {
    seed: u64,
    /// Frequency of the level-0 lattice.
    freq: Freq,
    /// Size of a level-0 cell in metres (`1 / freq`).
    cell_m: f64,
    /// Normalised weight of each level; the length is the number of levels.
    weights: Vec<f64>,
    control: FbmPlan,
    ridges: bool,
}

impl DendriticPlan {
    /// The plan for `key` (the Noise key), branches `period_m` metres apart at level 0,
    /// `levels` levels (clamped to `1..=MAX_LEVELS`), level weights falling by `roughness`
    /// (`0..1`) per level, valleys or ridges.
    pub fn new(
        key: NoiseKey,
        period_m: f32,
        levels: u32,
        roughness: f32,
        ridges: bool,
    ) -> Result<Self, NodeError> {
        if !(roughness.is_finite() && (0.0..=1.0).contains(&roughness)) {
            return Err(NodeError::bad_param("roughness", "must lie in 0..1"));
        }
        let freq = Freq::from_period_m(period_m)?;
        let control = Fbm::new(
            key.with_salt(CONTROL_SALT),
            Basis::Gradient,
            FbmMode::Standard,
            period_m * CONTROL_PERIODS,
            CONTROL_OCTAVES,
            CONTROL_LACUNARITY,
            CONTROL_ROUGHNESS,
        )?
        .plan()?;
        Ok(Self {
            seed: key.seed,
            freq,
            cell_m: TWO_POW_32 / freq.0 as f64,
            weights: level_weights(levels.clamp(1, MAX_LEVELS), f64::from(roughness)),
            control,
            ridges,
        })
    }

    /// The number of levels.
    pub fn levels(&self) -> u32 {
        self.weights.len() as u32
    }

    /// The unit value `u` (`0..1`) at `w` (a fresh cache: the bits of [`Self::eval_many`]).
    pub fn eval(&self, w: WPos) -> f32 {
        let mut out = [0.0];
        self.eval_many(&mut DendriticCache::default(), &[w], &mut out);
        out[0]
    }

    /// The unit values at many positions; `cache` may carry over from earlier calls of this
    /// plan (never of another plan).
    pub fn eval_many(&self, cache: &mut DendriticCache, ps: &[WPos], out: &mut [f32]) {
        let mut runs: Vec<NearRun> = (0..self.levels()).map(|_| NearRun::default()).collect();
        let mut control = vec![0.0; ps.len()];
        self.control.eval_many(ps, &mut control);
        for ((w, o), control) in ps.iter().zip(out.iter_mut()).zip(control) {
            let lattice = lattice2(*w, self.freq);
            let mut incision = 0.0;
            for (level, (weight, run)) in self.weights.iter().zip(&mut runs).enumerate() {
                let (key, pos) = pixel_cell(&lattice, level as u32);
                let segments = run.segments(cache, self, quarter_of(key, pos));
                let distance = nearest_segment_distance(segments, pos);
                incision += weight * profile(distance);
            }
            *o = self.unit_value(control_unit(control), incision);
        }
    }

    /// The output of the terrain so far.
    fn unit_value(&self, control: f64, incision: f64) -> f32 {
        let terrain = terrain(control, incision) as f32;
        if self.ridges { 1.0 - terrain } else { terrain }
    }

    /// The control function at `w`, in `0..1`.
    fn control_at(&self, w: WPos) -> f64 {
        control_unit(self.control.eval(w))
    }

    /// The world position of `pos` in cell `key`.
    fn world_of(&self, key: CellKey, pos: Vec2) -> WPos {
        let scale = self.cell_m / f64::from(1u32 << key.level) * TWO_POW_32;
        WPos::new(
            ((key.x as f64 + pos[0]) * scale) as i64,
            ((key.y as f64 + pos[1]) * scale) as i64,
        )
    }

    /// The point of cell `key`, in its cell.
    fn point(&self, key: CellKey) -> Vec2 {
        let h = hash::hash(self.seed, POINT_SALT, key.x, key.y, key.level);
        let jittered = |u: f32| 0.5 + JITTER * (f64::from(u) - 0.5);
        [
            jittered(hash::to_unit(h)),
            jittered(hash::to_unit(hash::fmix(h ^ Y_SALT))),
        ]
    }
}

/// The weights `roughness^(LEVEL_DEPTH_EXPONENT k) / sum` of `levels` levels.
fn level_weights(levels: u32, roughness: f64) -> Vec<f64> {
    let mut weights = Vec::with_capacity(levels as usize);
    let ratio = fmath::powf64(roughness, LEVEL_DEPTH_EXPONENT);
    let mut w = 1.0;
    for _ in 0..levels {
        weights.push(w);
        w *= ratio;
    }
    let sum: f64 = weights.iter().sum();
    weights.iter().map(|w| w / sum).collect()
}

/// The valley profile at `distance` cells from a link: 1 on the link, 0 from [`HALF_WIDTH`] on.
fn profile(distance: f64) -> f64 {
    let t = (distance / HALF_WIDTH).min(1.0);
    (1.0 - t) * (1.0 - t)
}

/// The control fBm value (about `-1..1`) mapped to `0..1`.
fn control_unit(n: f32) -> f64 {
    f64::from((0.5 * n + 0.5).clamp(0.0, 1.0))
}

/// The terrain so far from the control value and the weighted incision (module doc).
fn terrain(control: f64, incision: f64) -> f64 {
    CONTROL_SHARE * control + (1.0 - CONTROL_SHARE) * (1.0 - incision)
}

/// The cell of level `level` that holds a level-0 lattice position, and the position in it.
fn pixel_cell(lattice: &LPos2, level: u32) -> (CellKey, Vec2) {
    let axis = |cell: i64, frac: u32| {
        let scaled = u64::from(frac) << level;
        let cell = (cell << level) + (scaled >> 32) as i64;
        (cell, (scaled & 0xffff_ffff) as f64 / TWO_POW_32)
    };
    let (x, px) = axis(lattice.cell[0], lattice.frac[0]);
    let (y, py) = axis(lattice.cell[1], lattice.frac[1]);
    (CellKey { level, x, y }, [px, py])
}

/// The cell of the coarser level `level` that holds `pos` of cell `key`, and the position in it.
fn coarser_cell(key: CellKey, pos: Vec2, level: u32) -> (CellKey, Vec2) {
    let shift = key.level - level;
    let scale = f64::from(1u32 << shift);
    let axis = |cell: i64, p: f64| {
        let coarse = cell >> shift;
        (coarse, ((cell - (coarse << shift)) as f64 + p) / scale)
    };
    let (x, px) = axis(key.x, pos[0]);
    let (y, py) = axis(key.y, pos[1]);
    (CellKey { level, x, y }, [px, py])
}

/// The distance from `pos` to the nearest of `branches`, at most [`HALF_WIDTH`] (where the
/// profile ends).
fn nearest_distance(branches: &[Branch], pos: Vec2) -> f64 {
    branches
        .iter()
        .fold(HALF_WIDTH * HALF_WIDTH, |best, b| {
            b.distance2_below(pos, best)
        })
        .sqrt()
}

/// Where a point drains to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Outflow {
    /// To the point of the neighbour cell at this offset.
    Neighbour(i64, i64),
    /// To this point of a coarser link (in the frame of the point's cell), which runs in
    /// `direction` there.
    Attach { point: Vec2, direction: Vec2 },
    /// Nowhere: no neighbour is lower.
    Pit,
}

/// A cell of one level.
#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
struct CellKey {
    level: u32,
    x: i64,
    y: i64,
}

impl CellKey {
    fn offset(self, dx: i64, dy: i64) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }
}

/// A link drawn as a polyline of [`LINK_POINTS`] points (so `LINK_POINTS - 1` segments), in
/// cells of its level, with its bounding box (to skip far links quickly).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Branch {
    segments: [Segment; LINK_POINTS - 1],
    lo: Vec2,
    hi: Vec2,
}

impl Branch {
    /// The Hermite curve from `start` to `end` that leaves along the chord and arrives along
    /// `end_direction` (a unit vector, or `None` to arrive along the chord), its end tangent
    /// shortened so that the curve stays within [`MEANDER`] of the chord (module doc, Curves).
    fn new(start: Vec2, end: Vec2, end_direction: Option<Vec2>) -> Self {
        let chord = sub(end, start);
        let bulge = match end_direction {
            Some(d) => {
                let length = norm(chord);
                let bulge = sub([d[0] * length, d[1] * length], chord);
                clamp_length(bulge, MEANDER / HERMITE_H11_MAX)
            }
            None => [0.0, 0.0],
        };
        // With the start tangent equal to the chord, the Hermite curve is the chord plus
        // h11(u) times the difference of the end tangent and the chord.
        let points: [Vec2; LINK_POINTS] = std::array::from_fn(|i| {
            let u = i as f64 / (LINK_POINTS - 1) as f64;
            let h11 = u * u * u - u * u;
            [
                start[0] + u * chord[0] + h11 * bulge[0],
                start[1] + u * chord[1] + h11 * bulge[1],
            ]
        });
        Self::from_segments(std::array::from_fn(|i| {
            Segment::new(points[i], points[i + 1])
        }))
    }

    fn from_segments(segments: [Segment; LINK_POINTS - 1]) -> Self {
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for s in &segments {
            let (slo, shi) = s.bounds();
            lo = [lo[0].min(slo[0]), lo[1].min(slo[1])];
            hi = [hi[0].max(shi[0]), hi[1].max(shi[1])];
        }
        Self { segments, lo, hi }
    }

    /// The squared distance from `p` to the nearest point of the link, that point, and the
    /// direction of the link there (a unit vector).
    fn nearest(&self, p: Vec2) -> (f64, Vec2, Vec2) {
        let mut best = (f64::MAX, p, [1.0, 0.0]);
        for s in &self.segments {
            let (t, distance2) = s.projection(p);
            if distance2 < best.0 {
                let point = [s.a[0] + t * s.ab[0], s.a[1] + t * s.ab[1]];
                best = (distance2, point, unit(s.ab).unwrap_or(best.2));
            }
        }
        best
    }

    /// The link moved by `d` cells (into the frame of another cell).
    fn shifted(self, d: Vec2) -> Self {
        Self::from_segments(self.segments.map(|s| s.shifted(d)))
    }

    /// The least of `best` and the squared distance from `p` to the link (the link is skipped
    /// when its bounding box is already as far as `best`; the result is the same).
    fn distance2_below(&self, p: Vec2, best: f64) -> f64 {
        if box_gap2(self.lo, self.hi, p, p) >= best {
            return best;
        }
        self.segments
            .iter()
            .fold(best, |b, s| b.min(s.distance2(p)))
    }

    /// True when the link may come within [`HALF_WIDTH`] of the unit cell `[0, 1]^2` (the gap
    /// between its bounding box and the cell is less).
    fn may_reach_unit_cell(&self) -> bool {
        box_gap2(self.lo, self.hi, [0.0, 0.0], [1.0, 1.0]) < HALF_WIDTH * HALF_WIDTH
    }
}

/// One straight piece of a link: its start `a`, the offset `ab` to its end and `1 / |ab|^2`
/// (0 for a piece of no length).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Segment {
    a: Vec2,
    ab: Vec2,
    inv_len2: f64,
}

impl Segment {
    fn new(a: Vec2, b: Vec2) -> Self {
        let ab = sub(b, a);
        let len2 = ab[0] * ab[0] + ab[1] * ab[1];
        Self {
            a,
            ab,
            inv_len2: if len2 > 0.0 { 1.0 / len2 } else { 0.0 },
        }
    }

    /// The parameter `t` (`0..1`) of the point nearest to `p`, and the squared distance to it.
    fn projection(&self, p: Vec2) -> (f64, f64) {
        let ap = sub(p, self.a);
        let t = ((ap[0] * self.ab[0] + ap[1] * self.ab[1]) * self.inv_len2).clamp(0.0, 1.0);
        let d = [ap[0] - t * self.ab[0], ap[1] - t * self.ab[1]];
        (t, d[0] * d[0] + d[1] * d[1])
    }

    /// The squared distance from `p` to the segment.
    fn distance2(&self, p: Vec2) -> f64 {
        self.projection(p).1
    }

    fn shifted(self, d: Vec2) -> Self {
        Self {
            a: [self.a[0] + d[0], self.a[1] + d[1]],
            ..self
        }
    }

    /// The bounding box `(lo, hi)`.
    fn bounds(&self) -> (Vec2, Vec2) {
        let b = [self.a[0] + self.ab[0], self.a[1] + self.ab[1]];
        (
            [self.a[0].min(b[0]), self.a[1].min(b[1])],
            [self.a[0].max(b[0]), self.a[1].max(b[1])],
        )
    }
}

/// The squared gap between the boxes `lo..hi` and `box_lo..box_hi` (0 when they meet).
fn box_gap2(lo: Vec2, hi: Vec2, box_lo: Vec2, box_hi: Vec2) -> f64 {
    let gap = |axis: usize| {
        (lo[axis] - box_hi[axis])
            .max(box_lo[axis] - hi[axis])
            .max(0.0)
    };
    let (gx, gy) = (gap(0), gap(1));
    gx * gx + gy * gy
}

/// `p` moved by whole cells.
fn add(p: Vec2, dx: i64, dy: i64) -> Vec2 {
    [p[0] + dx as f64, p[1] + dy as f64]
}

fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn norm(v: Vec2) -> f64 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

/// `v` divided by its length; `None` for the zero vector (a point that lies exactly on a
/// coarser link).
fn unit(v: Vec2) -> Option<Vec2> {
    let length = norm(v);
    (length > 0.0).then(|| [v[0] / length, v[1] / length])
}

/// `v`, shortened to `max_length` if it is longer.
fn clamp_length(v: Vec2, max_length: f64) -> Vec2 {
    let length = norm(v);
    if length <= max_length {
        v
    } else {
        let s = max_length / length;
        [v[0] * s, v[1] * s]
    }
}

/// The nearby segments of the quarter cell the last pixels of a row were in, for one level
/// (saves a cache lookup per pixel while a row stays in one quarter).
#[derive(Default)]
struct NearRun {
    key: Option<CellKey>,
    segments: Vec<Segment>,
}

impl NearRun {
    fn segments(
        &mut self,
        cache: &mut DendriticCache,
        plan: &DendriticPlan,
        quarter: CellKey,
    ) -> &[Segment] {
        if self.key != Some(quarter) {
            self.segments.clear();
            self.segments
                .extend_from_slice(cache.quarter_segments(plan, quarter));
            self.key = Some(quarter);
        }
        &self.segments
    }
}

/// The quarter of its cell that holds `pos` (a position in cell `key`): a key on the lattice
/// of half cells, with the level of `key`.
fn quarter_of(key: CellKey, pos: Vec2) -> CellKey {
    let half = |p: f64| i64::from(p >= 0.5);
    CellKey {
        level: key.level,
        x: 2 * key.x + half(pos[0]),
        y: 2 * key.y + half(pos[1]),
    }
}

/// The distance from `pos` to the nearest of `segments`, at most [`HALF_WIDTH`].
fn nearest_segment_distance(segments: &[Segment], pos: Vec2) -> f64 {
    segments
        .iter()
        .fold(HALF_WIDTH * HALF_WIDTH, |best, s| {
            best.min(s.distance2(pos))
        })
        .sqrt()
}

/// A fast hasher for cell keys (multiply and rotate; the keys are not chosen by an attacker).
#[derive(Default)]
struct CellHasher(u64);

/// Odd multiplier of [`CellHasher`] (from the FxHash family of hashers).
const CELL_HASH_MULTIPLIER: u64 = 0x517c_c1b7_2722_0a95;

impl Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(CELL_HASH_MULTIPLIER);
    }
    fn write_u32(&mut self, v: u32) {
        self.write_u64(u64::from(v));
    }
    fn write_i64(&mut self, v: i64) {
        self.write_u64(v as u64);
    }
}

type CellMap<V> = HashMap<CellKey, V, BuildHasherDefault<CellHasher>>;

/// Inserts into a cache map, clearing it first when it is full.
fn insert_bounded<V>(map: &mut CellMap<V>, key: CellKey, value: V) {
    if map.len() >= CACHE_LIMIT {
        map.clear();
    }
    map.insert(key, value);
}

/// Heights, links and nearby-link lists of the cells met so far (module doc, Caches). Use one
/// per band of rows and per plan.
#[derive(Default)]
pub struct DendriticCache {
    heights: CellMap<f64>,
    outflows: CellMap<Outflow>,
    links: CellMap<Option<Branch>>,
    near: CellMap<Vec<Branch>>,
    /// Keyed by quarter cells (`quarter_of`).
    quarter_segments: CellMap<Vec<Segment>>,
}

impl DendriticCache {
    /// The links that may come within [`HALF_WIDTH`] of cell `key`, in its frame.
    fn near(&mut self, plan: &DendriticPlan, key: CellKey) -> &[Branch] {
        if !self.near.contains_key(&key) {
            let list = self.collect_near(plan, key);
            insert_bounded(&mut self.near, key, list);
        }
        &self.near[&key]
    }

    /// The segments of the links near the cell of `quarter` that may come within
    /// [`HALF_WIDTH`] of that quarter of the cell, in the frame of the cell. The nearest of
    /// them is as near as the nearest link (for distances below [`HALF_WIDTH`]).
    fn quarter_segments(&mut self, plan: &DendriticPlan, quarter: CellKey) -> &[Segment] {
        if !self.quarter_segments.contains_key(&quarter) {
            let cell = CellKey {
                x: quarter.x >> 1,
                y: quarter.y >> 1,
                ..quarter
            };
            let lo = [0.5 * (quarter.x & 1) as f64, 0.5 * (quarter.y & 1) as f64];
            let hi = [lo[0] + 0.5, lo[1] + 0.5];
            let list = self
                .near(plan, cell)
                .iter()
                .flat_map(|b| b.segments)
                .filter(|s| {
                    let (slo, shi) = s.bounds();
                    box_gap2(slo, shi, lo, hi) < HALF_WIDTH * HALF_WIDTH
                })
                .collect();
            insert_bounded(&mut self.quarter_segments, quarter, list);
        }
        &self.quarter_segments[&quarter]
    }

    /// The links of the 5 x 5 cells around `key` that may reach it (module doc, Locality).
    fn collect_near(&mut self, plan: &DendriticPlan, key: CellKey) -> Vec<Branch> {
        let mut list = Vec::new();
        for dy in -2..=2 {
            for dx in -2..=2 {
                let Some(link) = self.link(plan, key.offset(dx, dy)) else {
                    continue;
                };
                let link = link.shifted([dx as f64, dy as f64]);
                if link.may_reach_unit_cell() {
                    list.push(link);
                }
            }
        }
        list
    }

    /// The link of the point of `key` to its outflow, in the frame of `key`; `None` for a pit.
    fn link(&mut self, plan: &DendriticPlan, key: CellKey) -> Option<Branch> {
        if let Some(link) = self.links.get(&key) {
            return *link;
        }
        let link = self.curved_link(plan, key);
        insert_bounded(&mut self.links, key, link);
        link
    }

    /// The curve of the link of `key` (module doc, Curves): it arrives along the outflow of
    /// its end point, or along the coarser link it attaches to.
    fn curved_link(&mut self, plan: &DendriticPlan, key: CellKey) -> Option<Branch> {
        let start = plan.point(key);
        match self.outflow(plan, key) {
            Outflow::Pit => None,
            Outflow::Attach { point, direction } => {
                Some(Branch::new(start, point, Some(direction)))
            }
            Outflow::Neighbour(dx, dy) => {
                let end_key = key.offset(dx, dy);
                let end = plan.point(end_key);
                let end_direction = match self.outflow(plan, end_key) {
                    Outflow::Pit => None,
                    Outflow::Attach { point, .. } => unit(sub(point, end)),
                    Outflow::Neighbour(ex, ey) => {
                        unit(sub(add(plan.point(end_key.offset(ex, ey)), ex, ey), end))
                    }
                };
                Some(Branch::new(start, add(end, dx, dy), end_direction))
            }
        }
    }

    /// Where the point of `key` drains to (module doc, Links).
    fn outflow(&mut self, plan: &DendriticPlan, key: CellKey) -> Outflow {
        if let Some(outflow) = self.outflows.get(&key) {
            return *outflow;
        }
        let outflow = match self.nearest_coarser_link(plan, key) {
            Some((point, direction)) => Outflow::Attach { point, direction },
            None => self.steepest_neighbour(plan, key),
        };
        insert_bounded(&mut self.outflows, key, outflow);
        outflow
    }

    /// The lowest of the 8 neighbours of `key` that is lower than it.
    fn steepest_neighbour(&mut self, plan: &DendriticPlan, key: CellKey) -> Outflow {
        let mut lowest = self.height(plan, key);
        let mut outflow = Outflow::Pit;
        for (dx, dy) in NEIGHBOURS {
            let h = self.height(plan, key.offset(dx, dy));
            if h < lowest {
                lowest = h;
                outflow = Outflow::Neighbour(dx, dy);
            }
        }
        outflow
    }

    /// The nearest point of the links of the coarser levels, if it lies within
    /// [`ATTACH_RADIUS`] of the point of `key`, and the direction of that link there; both in
    /// the frame of `key`.
    fn nearest_coarser_link(&mut self, plan: &DendriticPlan, key: CellKey) -> Option<(Vec2, Vec2)> {
        let pos = plan.point(key);
        let mut best: Option<(f64, Vec2, Vec2)> = None;
        for level in 0..key.level {
            let (coarse, coarse_pos) = coarser_cell(key, pos, level);
            let scale = f64::from(1u32 << (key.level - level));
            for link in self.near(plan, coarse) {
                let (distance2, point, direction) = link.nearest(coarse_pos);
                let distance = distance2.sqrt() * scale;
                if distance <= ATTACH_RADIUS && best.is_none_or(|(d, ..)| distance < d) {
                    let corner = [
                        (key.x - (coarse.x << (key.level - level))) as f64,
                        (key.y - (coarse.y << (key.level - level))) as f64,
                    ];
                    let point = [point[0] * scale - corner[0], point[1] * scale - corner[1]];
                    best = Some((distance, point, direction));
                }
            }
        }
        best.map(|(_, point, direction)| (point, direction))
    }

    /// The terrain so far at the point of `key` (module doc): the control function and the
    /// valleys of the coarser levels.
    fn height(&mut self, plan: &DendriticPlan, key: CellKey) -> f64 {
        if let Some(h) = self.heights.get(&key) {
            return *h;
        }
        let pos = plan.point(key);
        let mut incision = 0.0;
        for level in 0..key.level {
            let (coarse, coarse_pos) = coarser_cell(key, pos, level);
            let distance = nearest_distance(self.near(plan, coarse), coarse_pos);
            incision += plan.weights[level as usize] * profile(distance);
        }
        let h = terrain(plan.control_at(plan.world_of(key, pos)), incision);
        insert_bounded(&mut self.heights, key, h);
        h
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn plan(levels: u32, ridges: bool) -> DendriticPlan {
        DendriticPlan::new(NoiseKey::new(7, 0x1234), 1000.0, levels, 0.5, ridges).unwrap()
    }

    /// Pixel centres of a `w x h` grid of `px_m` metre pixels from `(x0, y0)` metres.
    fn grid(x0: f64, y0: f64, px_m: f64, w: usize, h: usize) -> Vec<WPos> {
        let q = |m: f64| (m * TWO_POW_32) as i64;
        (0..h)
            .flat_map(|y| {
                (0..w).map(move |x| {
                    WPos::new(
                        q(x0 + (x as f64 + 0.5) * px_m),
                        q(y0 + (y as f64 + 0.5) * px_m),
                    )
                })
            })
            .collect()
    }

    fn values(p: &DendriticPlan, ps: &[WPos]) -> Vec<f32> {
        let mut out = vec![0.0; ps.len()];
        p.eval_many(&mut DendriticCache::default(), ps, &mut out);
        out
    }

    #[test]
    fn eval_and_eval_many_give_the_same_bits() {
        let p = plan(4, false);
        let ps = grid(-3000.0, 1700.0, 37.0, 40, 30);
        for (w, v) in ps.iter().zip(values(&p, &ps)) {
            assert_eq!(p.eval(*w).to_bits(), v.to_bits());
        }
    }

    #[test]
    fn a_cache_carried_over_changes_no_bits() {
        let p = plan(5, false);
        let a = grid(0.0, 0.0, 20.0, 64, 8);
        let b = grid(500.0, 90.0, 20.0, 64, 8);
        let mut cache = DendriticCache::default();
        let mut out = vec![0.0; a.len()];
        p.eval_many(&mut cache, &a, &mut out);
        p.eval_many(&mut cache, &b, &mut out);
        let fresh = values(&p, &b);
        assert!(
            out.iter()
                .zip(&fresh)
                .all(|(x, y)| x.to_bits() == y.to_bits())
        );
    }

    #[test]
    fn values_stay_in_the_unit_range_and_vary() {
        for ridges in [false, true] {
            let v = values(&plan(6, ridges), &grid(-5000.0, -5000.0, 40.0, 128, 128));
            let lo = v.iter().copied().fold(f32::MAX, f32::min);
            let hi = v.iter().copied().fold(f32::MIN, f32::max);
            assert!(lo >= 0.0 && hi <= 1.0, "{lo} {hi}");
            assert!(hi - lo > 0.4, "{lo} {hi}");
        }
    }

    #[test]
    fn ridges_are_the_valleys_turned_over() {
        let ps = grid(100.0, 200.0, 30.0, 32, 32);
        let valleys = values(&plan(3, false), &ps);
        let ridges = values(&plan(3, true), &ps);
        for (v, r) in valleys.iter().zip(&ridges) {
            assert_eq!(r.to_bits(), (1.0 - v).to_bits());
        }
    }

    /// The value is continuous: neighbouring pixels 1 m apart differ by at most the steepest
    /// valley flank (profile slope 2 / HALF_WIDTH per cell of the finest level, times its
    /// weight and the valley share) plus the control slope, with a margin. A missing link
    /// (a hole in the locality argument) would show as a step of up to the full valley depth.
    #[test]
    fn values_are_continuous_across_cell_borders() {
        let p = plan(4, false);
        let px = 1.0;
        let (w, h) = (600, 40);
        let v = values(&p, &grid(-310.0, 920.0, px, w, h));
        // the control fBm rises by at most about 10 units of 0..1 per period
        let control_slope = CONTROL_SHARE * 10.0 / (1000.0 * f64::from(CONTROL_PERIODS));
        let valley_slope: f64 = (0..4)
            .map(|k| p.weights[k] * 2.0 / HALF_WIDTH / (1000.0 / f64::from(1u32 << k)))
            .sum::<f64>()
            * (1.0 - CONTROL_SHARE);
        let bound = (valley_slope + control_slope) * px;
        let mut steepest = 0.0f64;
        for y in 0..h {
            for x in 1..w {
                let d = f64::from((v[y * w + x] - v[y * w + x - 1]).abs());
                steepest = steepest.max(d);
            }
        }
        assert!(steepest < 1.5 * bound, "{steepest} vs {bound}");
    }

    /// The nearby-link list gives the same clamped distance as all links of the 9 x 9 cells
    /// around (the locality argument of the module doc).
    #[test]
    fn nearby_links_hold_every_link_that_matters() {
        let p = plan(3, false);
        let mut cache = DendriticCache::default();
        for level in 0..3 {
            for (cx, cy) in [(0, 0), (-3, 5), (11, -7), (2, 2)] {
                let key = CellKey {
                    level,
                    x: cx,
                    y: cy,
                };
                let mut all = Vec::new();
                for dy in -4..=4 {
                    for dx in -4..=4 {
                        if let Some(l) = cache.link(&p, key.offset(dx, dy)) {
                            all.push(l.shifted([dx as f64, dy as f64]));
                        }
                    }
                }
                let near = cache.near(&p, key).to_vec();
                for i in 0..=20 {
                    for j in 0..=20 {
                        let pos = [f64::from(i) / 20.0, f64::from(j) / 20.0];
                        assert_eq!(
                            nearest_distance(&near, pos).to_bits(),
                            nearest_distance(&all, pos).to_bits(),
                            "level {level} cell {cx},{cy} at {pos:?}"
                        );
                    }
                }
            }
        }
    }

    /// Steepest-descent links run strictly downhill, so following them from any point ends
    /// in an attachment or a pit: each level's links form a forest of trees.
    #[test]
    fn links_run_downhill_and_form_trees() {
        let p = plan(3, false);
        let mut cache = DendriticCache::default();
        for level in 0..3 {
            for start in 0..20 {
                let mut key = CellKey {
                    level,
                    x: start * 3 - 30,
                    y: 17 - start,
                };
                let mut steps = 0;
                while let Outflow::Neighbour(dx, dy) = cache.outflow(&p, key) {
                    let next = key.offset(dx, dy);
                    assert!(cache.height(&p, next) < cache.height(&p, key));
                    key = next;
                    steps += 1;
                    assert!(steps < 1000, "no end within 1000 links");
                }
            }
        }
    }

    /// The finer levels are tributaries: the chains of links from most level-2 points end on
    /// a coarser link (an attachment), not in a pit of their own.
    #[test]
    fn finer_chains_end_on_the_coarser_network() {
        let p = plan(3, false);
        let mut cache = DendriticCache::default();
        let (mut attached, mut total) = (0, 0);
        for y in -20..20 {
            for x in -20..20 {
                let mut key = CellKey { level: 2, x, y };
                let end = loop {
                    match cache.outflow(&p, key) {
                        Outflow::Neighbour(dx, dy) => key = key.offset(dx, dy),
                        end => break end,
                    }
                };
                total += 1;
                if matches!(end, Outflow::Attach { .. }) {
                    attached += 1;
                }
            }
        }
        println!("{attached} of {total} chains end on a coarser link");
        assert!(attached * 10 >= total * 9, "{attached} of {total}");
    }

    /// An attachment ends on the nearest coarser link, within the attach radius.
    #[test]
    fn attachments_end_on_a_coarser_link() {
        let p = plan(2, false);
        let mut cache = DendriticCache::default();
        let mut seen = 0;
        for y in -15..15 {
            for x in -15..15 {
                let key = CellKey { level: 1, x, y };
                let Outflow::Attach { point, direction } = cache.outflow(&p, key) else {
                    continue;
                };
                seen += 1;
                let start = p.point(key);
                assert!(norm(sub(point, start)) <= ATTACH_RADIUS + 1e-12);
                assert!((norm(direction) - 1.0).abs() < 1e-12);
                let (coarse, coarse_pos) = coarser_cell(key, point, 0);
                let on_link = nearest_distance(cache.near(&p, coarse), coarse_pos);
                assert!(on_link < 1e-9, "{on_link}");
            }
        }
        assert!(seen > 100, "{seen}");
    }

    #[test]
    fn level_weights_fall_by_roughness_and_sum_to_one() {
        // 0.25^1.5 = 0.125
        let w = level_weights(3, 0.25);
        assert!((w[1] / w[0] - 0.125).abs() < 1e-12 && (w[2] / w[1] - 0.125).abs() < 1e-12);
        assert!((w.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert_eq!(level_weights(3, 0.0), vec![1.0, 0.0, 0.0]);
        assert_eq!(level_weights(2, 1.0), vec![0.5, 0.5]);
        assert_eq!(plan(99, false).levels(), MAX_LEVELS);
    }

    #[test]
    fn pixel_cells_nest_across_levels() {
        let lattice = LPos2 {
            cell: [-3, 5],
            frac: [0xC000_0000, 0x4000_0000],
        };
        let (k0, p0) = pixel_cell(&lattice, 0);
        assert_eq!((k0.x, k0.y, p0), (-3, 5, [0.75, 0.25]));
        let (k2, p2) = pixel_cell(&lattice, 2);
        assert_eq!((k2.x, k2.y, p2), (-12 + 3, 20 + 1, [0.0, 0.0]));
        let (back, pos) = coarser_cell(k2, p2, 0);
        assert_eq!((back, pos), (k0, p0));
    }

    #[test]
    fn bad_roughness_is_an_error() {
        let key = NoiseKey::new(1, 2);
        assert!(DendriticPlan::new(key, 1000.0, 3, f32::NAN, false).is_err());
        assert!(DendriticPlan::new(key, 1000.0, 3, 1.5, false).is_err());
        assert!(DendriticPlan::new(key, 0.0, 3, 0.5, false).is_err());
    }
}
