//! ops::talus_fill: grow heights out from seed cells with a maximum slope.
//!
//! Owner: HL17.
//!
//! For every pixel `p` the result approximates
//!
//! ```text
//! fill(p) = min over seeds q with dist(p, q) <= reach of  h(q) + talus * dist(p, q)
//! ```
//!
//! (or `max ... h(q) - talus * dist` with [`Grow::Downward`]). It is the surface of a slope-limited
//! deposit or cut that starts at the seeds: river banks and coast profiles (combine with `min`),
//! scree aprons below a cliff foot (`Downward`, combine with `max`), valley fill.
//!
//! **Method.** `fill` is the viscosity solution of the eikonal equation `|grad u| = talus` with
//! `u = h(q)` at the seeds. It is solved by the fast marching method (Sethian 1996, "A fast
//! marching level set method for monotonically advancing fronts", PNAS 93(4)) with the
//! first-order upwind update: cells are accepted in increasing `u`, and each new trial value
//! comes from the accepted neighbours only. Ties are broken by a fixed key (`u`, then the
//! distance travelled, then the cell index), so the result is a pure function of the input. The
//! march is sequential; it runs on the calling thread and never reads the thread count, so 1 and
//! 4 threads give the same bits. (The parallel alternative of Detrixhe, Gibou and Min 2013 is not
//! needed at the tile sizes this op is meant for: the caller already runs tiles in parallel.)
//!
//! **Accuracy.** First order: exact along the grid axes and for a front parallel to an axis; it
//! overestimates `talus * dist` elsewhere, most for a single point seed near the diagonals. The
//! bound measured by the tests is [`POINT_SEED_ERROR_PX`] pixels of travel (times `talus * px`)
//! for a point seed out to 128 px.
//!
//! **Reach.** Every cell also carries the distance its front has travelled (`d`, the same
//! first-order eikonal with speed 1 through the same stencil). A front is not allowed to step
//! beyond `reach_m`: such cells stay unreached and hold `+inf` (`-inf` for `Downward`), so
//! `min(terrain, fill)` and `max(terrain, fill)` leave them untouched. The halo of a node that
//! uses the op is [`TalusFill::halo_px`] (the reach): every seed that can fill a pixel directly
//! lies within it.
//!
//! **Locality.** Where fronts of different seeds meet, a front that loses stops there (the march
//! keeps one value per cell), so a seed beyond the halo can change which front wins a pixel by
//! shadowing a nearer one. Tiles therefore equal the whole for one seed region or for fronts that
//! do not meet inside the reach, but not bit for bit in general. A node that needs exact tiles runs
//! the op in prepare (plan 2.5) over its whole input.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::error::NodeError;
use crate::field::Field;
use crate::ops::blur::check_grid;
use crate::ops::distance;
use crate::region::Region;

/// A seed pixel is one whose seed mask (channel 0) is at least this value (the usual mask cut).
pub const SEED_THRESHOLD: f32 = 0.5;

/// Measured first-order error of a single point seed, in pixels of travel: for every reached
/// pixel up to 128 px from the seed, the error `|fill - (h + talus * dist)|` is at most
/// `POINT_SEED_ERROR_PX * talus * px`. Source: the test `point_seed_gives_a_cone_of_the_set_slope`
/// (largest error measured 1.51 px, about 1.2 % at 128 px, away from the axes; the first-order
/// point-source error grows slowly with the distance). The fill never undershoots the cone.
pub const POINT_SEED_ERROR_PX: f64 = 1.6;

/// Which way the surface grows from the seeds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Grow {
    /// `min over q of h(q) + talus * dist`: the surface rises away from the seeds.
    #[default]
    Upward,
    /// `max over q of h(q) - talus * dist`: the surface falls away from the seeds.
    Downward,
}

/// Settings of one talus fill, checked once by [`TalusFill::new`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TalusFill {
    /// The slope limit, metres of rise per metre of run (`tan` of the talus angle); `>= 0`.
    pub talus: f64,
    /// The largest distance in metres a front may travel from its seed; `> 0`.
    pub reach_m: f64,
    /// Which way the surface grows.
    pub grow: Grow,
}

impl TalusFill {
    /// Upward fill with slope `talus` (rise per metre) and a reach of `reach_m` metres.
    pub fn new(talus: f64, reach_m: f64) -> Result<Self, NodeError> {
        if !(talus.is_finite() && talus >= 0.0) {
            return Err(NodeError::bad_param(
                "talus",
                format!("talus fill: the slope must be zero or positive and finite, got {talus}"),
            ));
        }
        if !(reach_m.is_finite() && reach_m > 0.0) {
            return Err(NodeError::bad_param(
                "reach",
                format!("talus fill: the reach must be positive and finite, got {reach_m} m"),
            ));
        }
        Ok(TalusFill {
            talus,
            reach_m,
            grow: Grow::Upward,
        })
    }

    /// The same settings growing the other way.
    pub fn with_grow(self, grow: Grow) -> Self {
        TalusFill { grow, ..self }
    }

    /// The halo in pixels a caller needs around its output: the reach, `ceil(reach_m / px)`.
    pub fn halo_px(&self, px: f64) -> u32 {
        distance::halo_px(self.reach_m, px)
    }

    /// The fill over `out`, marched over `out` grown by [`Self::halo_px`].
    ///
    /// `heights` gives the seed heights (channel 0) and `seeds` the seed mask (channel 0 at least
    /// [`SEED_THRESHOLD`]); both must lie on `out`'s grid. Pixels outside either field, and seeds
    /// with a non-finite height, are never seeds. The result has the kind and unit of `heights`;
    /// unreached pixels hold `+inf` (`-inf` for [`Grow::Downward`]).
    pub fn run(&self, heights: &Field, seeds: &Field, out: Region) -> Result<Field, NodeError> {
        check_grid("talus fill", heights, &out)?;
        check_grid("talus fill", seeds, &out)?;
        let work = out.expand_px(self.halo_px(out.px));
        let sign = self.grow_sign();
        let mut march = March::new(work, self.talus * out.px, self.reach_m, out.px);
        march.seed(|world_x, world_y| {
            seed_height(heights, seeds, world_x, world_y).map(|h| sign * h)
        });
        march.run();
        Ok(march.into_field(heights, out, sign))
    }

    /// `+1` for upward growth, `-1` for downward: a downward fill is the upward fill of `-h`.
    fn grow_sign(&self) -> f64 {
        match self.grow {
            Grow::Upward => 1.0,
            Grow::Downward => -1.0,
        }
    }
}

/// The height of a seed at world pixel `(world_x, world_y)`, `None` when the pixel is not a seed.
fn seed_height(heights: &Field, seeds: &Field, world_x: i64, world_y: i64) -> Option<f64> {
    let is_seed = channel0_at(seeds, world_x, world_y)? >= SEED_THRESHOLD;
    let height = channel0_at(heights, world_x, world_y)?;
    (is_seed && height.is_finite()).then_some(height as f64)
}

/// Channel 0 of `field` at a world pixel, `None` outside the field.
fn channel0_at(field: &Field, world_x: i64, world_y: i64) -> Option<f32> {
    let [origin_x, origin_y] = field.region.world_px();
    let x = u32::try_from(world_x - origin_x).ok()?;
    let y = u32::try_from(world_y - origin_y).ok()?;
    field.get(x, y, 0)
}

/// Where a cell of the march stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CellState {
    /// No value yet.
    Far,
    /// A tentative value, in the heap.
    Trial,
    /// Final.
    Accepted,
}

/// A heap entry: the fixed march order is smallest `value`, then smallest `travel`, then the
/// smallest cell index.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    value: f64,
    travel: f64,
    cell: usize,
}

impl Candidate {
    fn order(&self, other: &Self) -> Ordering {
        self.value
            .total_cmp(&other.value)
            .then(self.travel.total_cmp(&other.travel))
            .then(self.cell.cmp(&other.cell))
    }
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.order(other) == Ordering::Equal
    }
}

impl Eq for Candidate {}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Candidate {
    /// Reversed, so that `BinaryHeap` (a max-heap) pops the smallest candidate first.
    fn cmp(&self, other: &Self) -> Ordering {
        other.order(self)
    }
}

/// The state of one fast march over a work region.
struct March {
    work: Region,
    /// `talus * px`: the rise of the value over one pixel step.
    rise_per_px: f64,
    /// The largest travel in metres.
    reach_m: f64,
    /// The pixel size in metres: the travel over one pixel step.
    px: f64,
    /// The marched value per cell (`+inf` until reached).
    value: Vec<f64>,
    /// The distance in metres the front has travelled to each cell.
    travel: Vec<f64>,
    state: Vec<CellState>,
    heap: BinaryHeap<Candidate>,
}

impl March {
    fn new(work: Region, rise_per_px: f64, reach_m: f64, px: f64) -> Self {
        let cells = work.w as usize * work.h as usize;
        March {
            work,
            rise_per_px,
            reach_m,
            px,
            value: vec![f64::INFINITY; cells],
            travel: vec![f64::INFINITY; cells],
            state: vec![CellState::Far; cells],
            heap: BinaryHeap::new(),
        }
    }

    /// Puts every seed in the heap as a trial cell with travel 0. A seed is not final: a lower
    /// front from a neighbouring seed may still replace its own height.
    fn seed(&mut self, height_at: impl Fn(i64, i64) -> Option<f64>) {
        let [origin_x, origin_y] = self.work.world_px();
        for y in 0..self.work.h as usize {
            for x in 0..self.work.w as usize {
                if let Some(h) = height_at(origin_x + x as i64, origin_y + y as i64) {
                    self.offer(y * self.work.w as usize + x, h, 0.0);
                }
            }
        }
    }

    /// Accepts cells in the fixed order until the heap is empty.
    fn run(&mut self) {
        while let Some(next) = self.heap.pop() {
            if self.state[next.cell] == CellState::Accepted || self.is_stale(&next) {
                continue;
            }
            self.state[next.cell] = CellState::Accepted;
            for neighbour in self.neighbours(next.cell).into_iter().flatten() {
                if self.state[neighbour] != CellState::Accepted {
                    self.update(neighbour);
                }
            }
        }
    }

    /// True when a heap entry was superseded by a lower one for the same cell.
    fn is_stale(&self, entry: &Candidate) -> bool {
        entry.value != self.value[entry.cell] || entry.travel != self.travel[entry.cell]
    }

    /// The 4 neighbours of a cell inside the work region: west, east, south, north.
    fn neighbours(&self, cell: usize) -> [Option<usize>; 4] {
        let w = self.work.w as usize;
        let h = self.work.h as usize;
        let (x, y) = (cell % w, cell / w);
        [
            (x > 0).then(|| cell - 1),
            (x + 1 < w).then(|| cell + 1),
            (y > 0).then(|| cell - w),
            (y + 1 < h).then(|| cell + w),
        ]
    }

    /// Recomputes a cell from its accepted neighbours and offers the result.
    fn update(&mut self, cell: usize) {
        let [west, east, south, north] = self.neighbours(cell);
        let along_x = self.lowest_accepted(west, east);
        let along_y = self.lowest_accepted(south, north);
        let Some((value, travel)) = self.upwind(along_x, along_y) else {
            return;
        };
        self.offer(cell, value, travel);
    }

    /// The accepted neighbour with the lower value of a pair (the first on a tie), as
    /// `(value, travel)`.
    fn lowest_accepted(&self, first: Option<usize>, second: Option<usize>) -> Option<(f64, f64)> {
        let accepted = |cell: Option<usize>| {
            cell.filter(|&c| self.state[c] == CellState::Accepted)
                .map(|c| (self.value[c], self.travel[c]))
        };
        match (accepted(first), accepted(second)) {
            (Some(a), Some(b)) => Some(if b.0 < a.0 { b } else { a }),
            (a, b) => a.or(b),
        }
    }

    /// The first-order upwind update from the lowest accepted neighbour along x and along y:
    /// the value with step `rise_per_px`, the travel with step `px`, through the same pair.
    fn upwind(
        &self,
        along_x: Option<(f64, f64)>,
        along_y: Option<(f64, f64)>,
    ) -> Option<(f64, f64)> {
        match (along_x, along_y) {
            (Some((vx, tx)), Some((vy, ty))) => Some((
                eikonal_step(vx, vy, self.rise_per_px),
                eikonal_step(tx, ty, self.px),
            )),
            (Some((v, t)), None) | (None, Some((v, t))) => {
                Some((v + self.rise_per_px, t + self.px))
            }
            (None, None) => None,
        }
    }

    /// Lowers a cell to `(value, travel)` if that is within the reach and comes first in the
    /// march order.
    fn offer(&mut self, cell: usize, value: f64, travel: f64) {
        if travel > self.reach_m {
            return;
        }
        let candidate = Candidate {
            value,
            travel,
            cell,
        };
        let current = Candidate {
            value: self.value[cell],
            travel: self.travel[cell],
            cell,
        };
        if self.state[cell] != CellState::Far && candidate.order(&current) != Ordering::Less {
            return;
        }
        self.value[cell] = value;
        self.travel[cell] = travel;
        self.state[cell] = CellState::Trial;
        self.heap.push(candidate);
    }

    /// The marched values over `out`, with the kind and unit of `like`, signed back by `sign`.
    fn into_field(self, like: &Field, out: Region, sign: f64) -> Field {
        let [work_x, work_y] = self.work.world_px();
        let [out_x, out_y] = out.world_px();
        let (dx, dy) = ((out_x - work_x) as usize, (out_y - work_y) as usize);
        let work_w = self.work.w as usize;
        let mut field = Field::new(like.kind, out).with_unit(like.unit);
        for y in 0..out.h as usize {
            let start = (y + dy) * work_w + dx;
            let source = &self.value[start..start + out.w as usize];
            for (dst, &v) in field.row_mut(y as u32).iter_mut().zip(source) {
                *dst = (sign * v) as f32;
            }
        }
        field
    }
}

/// One first-order eikonal step from the upwind values `a` (along x) and `b` (along y) with a
/// step of `step` per pixel (Sethian 1996, eq. 4): the larger root of
/// `(u - a)^2 + (u - b)^2 = step^2`, or `min(a, b) + step` where the two-sided root does not
/// exist.
fn eikonal_step(a: f64, b: f64, step: f64) -> f64 {
    let gap = a - b;
    if gap.abs() >= step {
        return a.min(b) + step;
    }
    (a + b + (2.0 * step * step - gap * gap).sqrt()) / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::threads::EvalPool;
    use crate::field::FieldKind;
    use crate::ops::hash::hash_unit;

    /// Pixel size of the test grids, metres.
    const PX: f64 = 2.0;

    fn grid(x0: i64, y0: i64, w: u32, h: u32) -> Region {
        Region::on_grid(PX, x0, y0, w, h)
    }

    fn flat(region: Region, height: f32) -> Field {
        Field::filled(FieldKind::Height, region, height)
    }

    fn mask_of(region: Region, is_seed: impl Fn(i64, i64) -> bool) -> Field {
        let [x0, y0] = region.world_px();
        Field::from_fn(FieldKind::Mask, region, |x, y, _| {
            if is_seed(x0 + x as i64, y0 + y as i64) {
                1.0
            } else {
                0.0
            }
        })
    }

    /// A field with a few random seeds at random heights over `region`.
    fn scattered(region: Region) -> (Field, Field) {
        let [x0, y0] = region.world_px();
        let heights = Field::from_fn(FieldKind::Height, region, |x, y, _| {
            50.0 * hash_unit(7, 1, x0 + x as i64, y0 + y as i64, 0)
        });
        let seeds = mask_of(region, |x, y| hash_unit(7, 2, x, y, 0) > 0.997);
        (heights, seeds)
    }

    #[test]
    fn point_seed_gives_a_cone_of_the_set_slope() {
        let region = grid(-130, -130, 261, 261);
        let seeds = mask_of(region, |x, y| x == 0 && y == 0);
        let fill = TalusFill::new(0.5, 128.0 * PX).unwrap();
        let out = fill.run(&flat(region, 10.0), &seeds, region).unwrap();
        let mut worst_px = 0.0f64;
        for y in -128i64..=128 {
            for x in -128i64..=128 {
                let dist_px = ((x * x + y * y) as f64).sqrt();
                let got = out.get((x + 130) as u32, (y + 130) as u32, 0).unwrap() as f64;
                if got.is_finite() {
                    let expected = 10.0 + 0.5 * dist_px * PX;
                    worst_px = worst_px.max((got - expected).abs() / (0.5 * PX));
                    assert!(
                        got >= expected - 1e-3,
                        "first order never undershoots ({x}, {y})"
                    );
                }
            }
        }
        assert!(worst_px <= POINT_SEED_ERROR_PX, "worst error {worst_px} px");
    }

    #[test]
    fn cone_is_exact_along_the_axes() {
        let region = grid(-40, -40, 81, 81);
        let seeds = mask_of(region, |x, y| x == 0 && y == 0);
        let out = TalusFill::new(0.25, 200.0)
            .unwrap()
            .run(&flat(region, 3.0), &seeds, region)
            .unwrap();
        for step in 0..=40u32 {
            let expected = 3.0 + 0.25 * step as f64 * PX;
            let east = out.get(40 + step, 40, 0).unwrap() as f64;
            let north = out.get(40, 40 + step, 0).unwrap() as f64;
            assert!((east - expected).abs() < 1e-4 && (north - expected).abs() < 1e-4);
        }
    }

    #[test]
    fn straight_seed_line_gives_an_exact_plane() {
        let region = grid(0, 0, 64, 48);
        let seeds = mask_of(region, |x, _| x == 0);
        let out = TalusFill::new(0.3, 1000.0)
            .unwrap()
            .run(&flat(region, 5.0), &seeds, region)
            .unwrap();
        for y in 0..48 {
            for x in 0..64 {
                let expected = 5.0 + 0.3 * x as f64 * PX;
                assert!((out.get(x, y, 0).unwrap() as f64 - expected).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn reach_is_respected() {
        let region = grid(-60, -60, 121, 121);
        let seeds = mask_of(region, |x, y| x == 0 && y == 0);
        let reach_m = 40.0 * PX;
        let out = TalusFill::new(1.0, reach_m)
            .unwrap()
            .run(&flat(region, 0.0), &seeds, region)
            .unwrap();
        for y in -60i64..=60 {
            for x in -60i64..=60 {
                let dist_m = ((x * x + y * y) as f64).sqrt() * PX;
                let got = out.get((x + 60) as u32, (y + 60) as u32, 0).unwrap();
                if dist_m > reach_m {
                    assert_eq!(got, f32::INFINITY, "({x}, {y}) lies beyond the reach");
                }
                if dist_m <= 0.9 * reach_m {
                    assert!(got.is_finite(), "({x}, {y}) lies well inside the reach");
                }
            }
        }
    }

    #[test]
    fn lower_seed_wins_and_lowers_a_higher_seed() {
        let region = grid(0, 0, 40, 1);
        let seeds = mask_of(region, |x, _| x == 5 || x == 10);
        let heights = Field::from_fn(
            FieldKind::Height,
            region,
            |x, _, _| {
                if x == 10 { 100.0 } else { 1.0 }
            },
        );
        let out = TalusFill::new(0.5, 1000.0)
            .unwrap()
            .run(&heights, &seeds, region)
            .unwrap();
        assert_eq!(out.get(5, 0, 0), Some(1.0));
        assert_eq!(out.get(10, 0, 0), Some(1.0 + 0.5 * 5.0 * PX as f32));
        assert_eq!(out.get(0, 0, 0), Some(1.0 + 0.5 * 5.0 * PX as f32));
    }

    #[test]
    fn zero_talus_spreads_the_lowest_seed_height_within_the_reach() {
        let region = grid(0, 0, 30, 30);
        let seeds = mask_of(region, |x, y| (x, y) == (3, 3) || (x, y) == (20, 20));
        let heights = Field::from_fn(
            FieldKind::Height,
            region,
            |x, _, _| {
                if x == 3 { 2.0 } else { 7.0 }
            },
        );
        let out = TalusFill::new(0.0, 1000.0)
            .unwrap()
            .run(&heights, &seeds, region)
            .unwrap();
        assert!(out.data().iter().all(|&v| v == 2.0));
    }

    #[test]
    fn downward_fill_mirrors_the_upward_fill() {
        let region = grid(-20, -10, 50, 40);
        let (heights, seeds) = scattered(region);
        let negated = Field::from_fn(FieldKind::Height, region, |x, y, _| {
            -heights.get(x, y, 0).unwrap()
        });
        let upward = TalusFill::new(0.4, 30.0).unwrap();
        let down = upward
            .with_grow(Grow::Downward)
            .run(&heights, &seeds, region)
            .unwrap();
        let up = upward.run(&negated, &seeds, region).unwrap();
        for (d, u) in down.data().iter().zip(up.data()) {
            assert_eq!(d.to_bits(), (-u).to_bits());
        }
    }

    #[test]
    fn one_and_four_threads_give_the_same_bits() {
        let region = grid(0, 0, 200, 150);
        let (heights, seeds) = scattered(region);
        let fill = TalusFill::new(0.6, 24.0).unwrap();
        let run = |threads| {
            EvalPool::new("talus-test", threads, 0)
                .unwrap()
                .install(|| fill.run(&heights, &seeds, region).unwrap())
        };
        assert!(run(1).bits_eq(&run(4)));
    }

    #[test]
    fn seeds_in_the_halo_reach_into_the_output() {
        let source = grid(-20, 0, 60, 10);
        let out = grid(0, 0, 20, 10);
        let seeds = mask_of(source, |x, _| x == -5);
        let fill = TalusFill::new(1.0, 20.0 * PX).unwrap();
        let tile = fill.run(&flat(source, 0.0), &seeds, out).unwrap();
        assert_eq!(tile.get(0, 0, 0), Some(5.0 * PX as f32));
        assert_eq!(tile.get(15, 0, 0), Some(20.0 * PX as f32));
        assert_eq!(tile.get(16, 0, 0), Some(f32::INFINITY));
    }

    #[test]
    fn tiles_equal_the_whole_for_a_single_seed_region() {
        let whole = grid(0, 0, 96, 96);
        let heights = Field::from_fn(FieldKind::Height, whole, |x, y, _| (x + y) as f32 * 0.1);
        let seeds = mask_of(whole, |x, y| (x - 40).abs() + (y - 50).abs() < 6);
        let fill = TalusFill::new(0.7, 30.0 * PX).unwrap();
        let reference = fill.run(&heights, &seeds, whole).unwrap();
        for (tx, ty) in [(0, 0), (32, 32), (64, 32), (32, 64)] {
            let tile = grid(tx, ty, 32, 32);
            let got = fill.run(&heights, &seeds, tile).unwrap();
            assert!(
                got.bits_eq(&reference.crop(&tile).unwrap()),
                "tile ({tx}, {ty})"
            );
        }
    }

    #[test]
    fn non_finite_heights_and_pixels_outside_the_source_are_not_seeds() {
        let region = grid(0, 0, 8, 1);
        let seeds = mask_of(region, |_, _| true);
        let heights = Field::from_fn(FieldKind::Height, region, |x, _, _| {
            if x == 0 { 1.0 } else { f32::NAN }
        });
        let out = TalusFill::new(1.0, 100.0)
            .unwrap()
            .run(&heights, &seeds, grid(-4, 0, 16, 1))
            .unwrap();
        assert_eq!(out.get(4, 0, 0), Some(1.0));
        assert_eq!(out.get(5, 0, 0), Some(1.0 + PX as f32));
        assert_eq!(out.get(0, 0, 0), Some(1.0 + 4.0 * PX as f32));
    }

    #[test]
    fn bad_settings_and_grids_are_errors() {
        assert!(TalusFill::new(-0.1, 10.0).is_err());
        assert!(TalusFill::new(f64::NAN, 10.0).is_err());
        assert!(TalusFill::new(0.5, 0.0).is_err());
        assert!(TalusFill::new(0.5, f64::INFINITY).is_err());
        let region = grid(0, 0, 4, 4);
        let other = Region::on_grid(PX * 2.0, 0, 0, 4, 4);
        let fill = TalusFill::new(0.5, 10.0).unwrap();
        assert!(
            fill.run(&flat(other, 0.0), &flat(region, 1.0), region)
                .is_err()
        );
        assert!(
            fill.run(&flat(region, 0.0), &flat(other, 1.0), region)
                .is_err()
        );
    }

    #[test]
    fn eikonal_step_takes_the_two_sided_root_only_where_it_exists() {
        assert_eq!(eikonal_step(0.0, 5.0, 1.0), 1.0);
        let diagonal = eikonal_step(0.0, 0.0, 1.0);
        assert!((diagonal - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-15);
    }
}
