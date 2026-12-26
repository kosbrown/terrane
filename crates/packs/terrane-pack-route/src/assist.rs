//! The action "Assist route" of Route Grade (plan 3.4): a least-cost path between two knots of a
//! route curve on the 1024 grid of the input height, simplified into editable knots.
//!
//! **Search.** A* over the cells of the input height (one cell = one pixel of the 1024 grid),
//! 16 neighbours (the 8 next cells and the 8 knight moves), in a window around the two knots
//! (their bounding box grown by half their distance and at least 32 cells). The cost of a move of
//! length `l` with grade `g` (height difference over `l`, from the cell heights) is, after
//! Galin et al. 2010:
//! - `l (1 + 4 (g / max_grade)^2)` (gentle ground is cheap),
//! - plus `50 l (g / max_grade - 1)` for the part of a move steeper than Max grade,
//! - plus `20 l` when the move ends below sea level (water),
//! - plus a turn cost `2 px (a / 90 deg)^2` for the angle `a` between this move and the move that
//!   reached the cell (turns over 90 degrees cost 20 cells).
//!
//! The turn cost reads the direction of the best path to each cell (a common simplification: the
//! state is the cell, not cell and direction). The heuristic is the straight distance, which never
//! overestimates. Ties break on the cell index, so the result is deterministic.
//!
//! **Knots.** The path of cell centres (with the exact knot positions at both ends) is simplified
//! by Douglas-Peucker within 0.75 cells, and the new knots get smooth Bezier handles (Catmull-Rom
//! tangents / 3 of the neighbouring pieces). The result is the route with the knots between the
//! two chosen knots replaced by the new ones (`ActionResult::Paths`).

use crate::grade::GradeSettings;
use glam::DVec2;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use terrane_core::ctx::ActionCtx;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::node::ActionResult;
use terrane_core::paths::{CurveKind, Knot, PathCurve};

/// Action id.
pub const ACTION_ID: &str = "assist_route";
/// The grid resolution of the search (pixels across the world).
pub const ASSIST_RES: u32 = 1024;
/// Weight of the grade term.
pub const GRADE_WEIGHT: f64 = 4.0;
/// Extra cost per metre and per unit of grade above the limit.
pub const STEEP_WEIGHT: f64 = 50.0;
/// Extra cost per metre below sea level.
pub const WATER_WEIGHT: f64 = 20.0;
/// Turn cost in cells for a right angle.
pub const TURN_WEIGHT: f64 = 2.0;
/// Turn cost in cells for a turn above 90 degrees.
pub const SHARP_TURN_CELLS: f64 = 20.0;
/// Douglas-Peucker tolerance in cells.
pub const SIMPLIFY_CELLS: f64 = 0.75;
/// Smallest margin of the search window in cells.
pub const MIN_MARGIN_CELLS: i64 = 32;
/// Margin of the search window, as a share of the distance between the two knots.
pub const SEARCH_MARGIN_SHARE: f64 = 0.5;
/// The search checks for cancel every this many expanded cells.
const CANCEL_EVERY_STEPS: u64 = 4096;

/// The 16 moves, in angle order.
pub const MOVES: [(i64, i64); 16] = [
    (1, 0),
    (2, 1),
    (1, 1),
    (1, 2),
    (0, 1),
    (-1, 2),
    (-1, 1),
    (-2, 1),
    (-1, 0),
    (-2, -1),
    (-1, -1),
    (-1, -2),
    (0, -1),
    (1, -2),
    (1, -1),
    (2, -1),
];

/// Search settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssistSettings {
    /// Grade limit as a ratio.
    pub max_grade: f64,
    /// Height of the water surface.
    pub sea_level: f64,
}

/// Turn cost in cells for the turn from move `a` to move `b` (indices into [`MOVES`]).
pub fn turn_cost(a: usize, b: usize) -> f64 {
    let (ax, ay) = MOVES[a];
    let (bx, by) = MOVES[b];
    let (ua, ub) = (
        DVec2::new(ax as f64, ay as f64),
        DVec2::new(bx as f64, by as f64),
    );
    let c = (ua.dot(ub) / (ua.length() * ub.length())).clamp(-1.0, 1.0);
    if c < -1e-12 {
        return SHARP_TURN_CELLS;
    }
    let ang = terrane_core::ops::fmath::acos64(c) / std::f64::consts::FRAC_PI_2;
    TURN_WEIGHT * ang * ang
}

/// Least-cost path of cells from `a` to `b` on `h` (cell indices `(x, y)`), checking `cancel`
/// every [`CANCEL_EVERY_STEPS`] steps. `None` if `b` cannot be reached.
pub fn search(
    h: &Field,
    a: (i64, i64),
    b: (i64, i64),
    s: &AssistSettings,
    cancel: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Option<Vec<(i64, i64)>>, NodeError> {
    let px = h.region.px;
    let win = Window::new(a, b, h.w() as i64, h.h() as i64);
    let n = win.len();
    let mut cost = vec![f64::INFINITY; n];
    let mut from = vec![u32::MAX; n];
    let mut dir = vec![u8::MAX; n];
    let mut done = vec![false; n];
    let heur =
        |x: i64, y: i64| (((x - b.0) * (x - b.0) + (y - b.1) * (y - b.1)) as f64).sqrt() * px;
    let mut heap = BinaryHeap::new();
    let start = win.id(a.0, a.1);
    let goal = win.id(b.0, b.1);
    cost[start] = 0.0;
    heap.push(Reverse((heur(a.0, a.1).to_bits(), start as u32)));
    let mut steps = 0u64;
    cancel()?;
    while let Some(Reverse((_, ci))) = heap.pop() {
        let ci = ci as usize;
        if done[ci] {
            continue;
        }
        done[ci] = true;
        if ci == goal {
            break;
        }
        steps += 1;
        if steps.is_multiple_of(CANCEL_EVERY_STEPS) {
            cancel()?;
        }
        let (cx, cy) = win.cell(ci);
        let hc = h.get_clamped(cx, cy, 0) as f64;
        for (k, &(dx, dy)) in MOVES.iter().enumerate() {
            let (nx, ny) = (cx + dx, cy + dy);
            if !win.contains(nx, ny) {
                continue;
            }
            let ni = win.id(nx, ny);
            if done[ni] {
                continue;
            }
            let hn = h.get_clamped(nx, ny, 0) as f64;
            if !(hn.is_finite() && hc.is_finite()) {
                continue;
            }
            let l = (((dx * dx + dy * dy) as f64).sqrt()) * px;
            let mut c = step_cost(hc, hn, l, s);
            if dir[ci] != u8::MAX {
                c += turn_cost(dir[ci] as usize, k) * px;
            }
            let nc = cost[ci] + c;
            if nc < cost[ni] {
                cost[ni] = nc;
                from[ni] = ci as u32;
                dir[ni] = k as u8;
                heap.push(Reverse(((nc + heur(nx, ny)).to_bits(), ni as u32)));
            }
        }
    }
    if !cost[goal].is_finite() {
        return Ok(None);
    }
    Ok(trace_back(&from, start, goal, &win, b))
}

/// The search window: the bounding box of the two knots grown by a margin, inside the grid.
struct Window {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
    /// Width in cells.
    ww: i64,
}

impl Window {
    fn new(a: (i64, i64), b: (i64, i64), w: i64, h: i64) -> Self {
        let dist = (((b.0 - a.0).pow(2) + (b.1 - a.1).pow(2)) as f64).sqrt();
        let m = ((dist * SEARCH_MARGIN_SHARE).ceil() as i64).max(MIN_MARGIN_CELLS);
        let x0 = (a.0.min(b.0) - m).max(0);
        let y0 = (a.1.min(b.1) - m).max(0);
        let x1 = (a.0.max(b.0) + m).min(w - 1);
        let y1 = (a.1.max(b.1) + m).min(h - 1);
        Window {
            x0,
            y0,
            x1,
            y1,
            ww: x1 - x0 + 1,
        }
    }

    fn len(&self) -> usize {
        (self.ww * (self.y1 - self.y0 + 1)) as usize
    }

    fn contains(&self, x: i64, y: i64) -> bool {
        !(x < self.x0 || y < self.y0 || x > self.x1 || y > self.y1)
    }

    /// The index of cell `(x, y)` in the window.
    fn id(&self, x: i64, y: i64) -> usize {
        ((y - self.y0) * self.ww + (x - self.x0)) as usize
    }

    /// The cell `(x, y)` of window index `i`.
    fn cell(&self, i: usize) -> (i64, i64) {
        (
            self.x0 + (i as i64 % self.ww),
            self.y0 + (i as i64 / self.ww),
        )
    }
}

/// The cost of a move of length `l` metres from height `hc` to `hn` (module docs), without the
/// turn cost.
pub fn step_cost(hc: f64, hn: f64, l: f64, s: &AssistSettings) -> f64 {
    let g = (hn - hc).abs() / l / s.max_grade;
    let mut c = l * (1.0 + GRADE_WEIGHT * g * g);
    if g > 1.0 {
        c += STEEP_WEIGHT * l * (g - 1.0);
    }
    if hn < s.sea_level {
        c += WATER_WEIGHT * l;
    }
    c
}

/// The path of cells from `start` to `goal` (cell `b`) along `from`; `None` on a broken chain.
fn trace_back(
    from: &[u32],
    start: usize,
    goal: usize,
    win: &Window,
    b: (i64, i64),
) -> Option<Vec<(i64, i64)>> {
    let mut path = vec![b];
    let mut c = goal;
    while c != start {
        let p = from[c] as usize;
        if p == u32::MAX as usize {
            return None;
        }
        path.push(win.cell(p));
        c = p;
    }
    path.reverse();
    Some(path)
}

/// Douglas-Peucker in 2D: indices of the points kept (first and last always).
pub fn simplify2(pts: &[DVec2], tol: f64) -> Vec<usize> {
    let n = pts.len();
    if n <= 2 {
        return (0..n).collect();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0usize, n - 1)];
    while let Some((i, j)) = stack.pop() {
        if j <= i + 1 {
            continue;
        }
        let (a, b) = (pts[i], pts[j]);
        let ab = b - a;
        let l2 = ab.length_squared();
        let (mut worst, mut wi) = (-1.0, i);
        for (k, p) in pts.iter().enumerate().take(j).skip(i + 1) {
            let t = if l2 > 0.0 {
                ((*p - a).dot(ab) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let d = p.distance(a + ab * t);
            if d > worst {
                worst = d;
                wi = k;
            }
        }
        if worst > tol {
            keep[wi] = true;
            stack.push((i, wi));
            stack.push((wi, j));
        }
    }
    (0..n).filter(|&i| keep[i]).collect()
}

/// Smooth Bezier handles on the inner knots of `knots` (Catmull-Rom tangents: a third of the
/// shorter neighbouring piece along the direction from the previous to the next knot).
pub fn smooth_handles(knots: &mut [Knot]) {
    let n = knots.len();
    for i in 1..n.saturating_sub(1) {
        let (p, q, r) = (knots[i - 1].pos, knots[i].pos, knots[i + 1].pos);
        let dir = (r - p).normalize_or_zero();
        let l = q.distance(p).min(q.distance(r)) / 3.0;
        knots[i].handle_in = -dir * l;
        knots[i].handle_out = dir * l;
    }
}

/// Inner handles of the two end knots: a third of the first and the last piece, along it.
pub fn straight_end_handles(knots: &mut [Knot]) {
    let n = knots.len();
    if n >= 2 {
        let d0 = (knots[1].pos - knots[0].pos) / 3.0;
        knots[0].handle_out = d0;
        let d1 = (knots[n - 2].pos - knots[n - 1].pos) / 3.0;
        knots[n - 1].handle_in = d1;
    }
}

/// Cell of world point `p` on `h`, `None` outside.
fn cell_of(h: &Field, p: DVec2) -> Option<(i64, i64)> {
    let [ix, iy] = h.region.world_px();
    let c = (p / h.region.px).floor();
    if !(c.x.is_finite() && c.y.is_finite()) {
        return None;
    }
    let (x, y) = (c.x as i64 - ix, c.y as i64 - iy);
    (x >= 0 && y >= 0 && x < h.w() as i64 && y < h.h() as i64).then_some((x, y))
}

/// The new knots from knot `a` to knot `b` (both included, with their own values) along the
/// least-cost path on `h`.
pub fn assist_knots(
    h: &Field,
    a: &Knot,
    b: &Knot,
    s: &AssistSettings,
    cancel: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Vec<Knot>, NodeError> {
    let ca = cell_of(h, a.pos)
        .ok_or_else(|| NodeError::bad_param("assist_from", "the From knot is outside the world"))?;
    let cb = cell_of(h, b.pos)
        .ok_or_else(|| NodeError::bad_param("assist_to", "the To knot is outside the world"))?;
    let path = search(h, ca, cb, s, cancel)?
        .ok_or_else(|| NodeError::Failed("Assist route: no way found between the knots".into()))?;
    let mut pts: Vec<DVec2> = path
        .iter()
        .map(|&(x, y)| h.region.pixel_center(x, y))
        .collect();
    if let Some(p) = pts.first_mut() {
        *p = a.pos;
    }
    if let Some(p) = pts.last_mut() {
        *p = b.pos;
    }
    if pts.len() == 1 {
        pts.push(b.pos);
    }
    let keep = simplify2(&pts, SIMPLIFY_CELLS * h.region.px);
    let mut knots: Vec<Knot> = keep.iter().map(|&i| Knot::at(pts[i])).collect();
    if let Some(k) = knots.first_mut() {
        *k = *a;
    }
    if let Some(k) = knots.last_mut() {
        *k = *b;
    }
    smooth_handles(&mut knots);
    // the end knots keep their outer handles and get an inner one along the path
    straight_end_handles(&mut knots);
    Ok(knots)
}

/// Replace the knots between `from` and `to` (0-based, `from < to`) of curve `c` by `new`
/// (which starts with knot `from` and ends with knot `to`).
pub fn splice(c: &PathCurve, from: usize, to: usize, new: &[Knot]) -> PathCurve {
    let mut knots: Vec<Knot> = c.knots[..from].to_vec();
    knots.extend_from_slice(new);
    knots.extend_from_slice(&c.knots[to + 1..]);
    PathCurve {
        knots,
        closed: c.closed,
        kind: CurveKind::Bezier,
    }
}

/// Run the action (module docs).
pub fn run(ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
    let p = ctx.p().clone();
    let s = GradeSettings::from_params(&p)?;
    let ci = (p.int("assist_curve")?.max(1) - 1) as usize;
    let mut from = (p.int("assist_from")?.max(1) - 1) as usize;
    let mut to = (p.int("assist_to")?.max(1) - 1) as usize;
    if from > to {
        std::mem::swap(&mut from, &mut to);
    }
    let set = ctx
        .paths("route")
        .cloned()
        .ok_or_else(|| NodeError::MissingInput("route".into()))?;
    let curve = set
        .paths
        .get(ci)
        .ok_or_else(|| NodeError::bad_param("assist_curve", "the route has no such curve"))?;
    if from == to {
        return Err(NodeError::bad_param(
            "assist_to",
            "From and To must be different knots",
        ));
    }
    if to >= curve.knots.len() {
        return Err(NodeError::bad_param(
            "assist_to",
            format!("the curve has {} knots", curve.knots.len()),
        ));
    }
    let h = ctx
        .field("height")
        .cloned()
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let settings = AssistSettings {
        max_grade: s.profile.max_grade,
        sea_level: ctx.world().sea_level as f64,
    };
    let new = {
        let c: &ActionCtx = ctx;
        assist_knots(&h, &curve.knots[from], &curve.knots[to], &settings, &|| {
            c.cancelled()
        })?
    };
    let mut out = set.clone();
    out.paths[ci] = splice(curve, from, to, &new);
    ctx.stat("assist_knots", new.len() as f64);
    Ok(ActionResult::Paths(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::region::Region;

    fn ok() -> Result<(), NodeError> {
        Ok(())
    }

    #[test]
    fn flat_ground_gives_a_straight_simplified_path() {
        let r = Region::on_grid(10.0, 0, 0, 100, 100);
        let h = Field::filled(FieldKind::Height, r, 50.0);
        let s = AssistSettings {
            max_grade: 0.08,
            sea_level: 0.0,
        };
        let a = Knot::at(DVec2::new(55.0, 55.0));
        let b = Knot::at(DVec2::new(855.0, 455.0));
        let k = assist_knots(&h, &a, &b, &s, &ok).unwrap();
        assert_eq!(k.first().unwrap().pos, a.pos);
        assert_eq!(k.last().unwrap().pos, b.pos);
        assert!(k.len() <= 4, "{}", k.len());
    }

    #[test]
    fn path_goes_around_a_steep_hill_and_avoids_water() {
        let r = Region::on_grid(10.0, 0, 0, 120, 80);
        // a tall cone in the middle of the straight line, water to the south
        let h = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (dx, dy) = (x as f64 - 60.0, y as f64 - 40.0);
            let d = (dx * dx + dy * dy).sqrt();
            if y < 15 {
                -5.0
            } else {
                (400.0 - 20.0 * d).max(10.0) as f32
            }
        });
        let s = AssistSettings {
            max_grade: 0.08,
            sea_level: 0.0,
        };
        let path = search(&h, (10, 40), (110, 40), &s, &ok).unwrap().unwrap();
        assert_eq!(path.first(), Some(&(10, 40)));
        assert_eq!(path.last(), Some(&(110, 40)));
        // never climbs the cone and never enters the water
        for &(x, y) in &path {
            assert!(h.get_clamped(x, y, 0) <= 10.0 + 1e-3, "({x}, {y})");
            assert!(y >= 15);
        }
        // deterministic
        assert_eq!(
            search(&h, (10, 40), (110, 40), &s, &ok).unwrap().unwrap(),
            path
        );
    }

    #[test]
    fn splice_and_simplify() {
        let pts: Vec<DVec2> = (0..10).map(|i| DVec2::new(i as f64, 0.0)).collect();
        assert_eq!(simplify2(&pts, 0.1), vec![0, 9]);
        let c = PathCurve {
            knots: (0..4)
                .map(|i| Knot::at(DVec2::new(i as f64, 0.0)))
                .collect(),
            closed: false,
            kind: CurveKind::Polyline,
        };
        let new = vec![c.knots[1], Knot::at(DVec2::new(1.5, 1.0)), c.knots[2]];
        let s = splice(&c, 1, 2, &new);
        assert_eq!(s.knots.len(), 5);
        assert_eq!(s.knots[2].pos, DVec2::new(1.5, 1.0));
        assert!(turn_cost(0, 0) == 0.0 && turn_cost(0, 4) == TURN_WEIGHT);
        assert_eq!(turn_cost(0, 8), SHARP_TURN_CELLS);
    }

    #[test]
    fn cancel_is_honoured() {
        let r = Region::on_grid(10.0, 0, 0, 200, 200);
        let h = Field::filled(FieldKind::Height, r, 0.0);
        let s = AssistSettings {
            max_grade: 0.08,
            sea_level: -1.0,
        };
        let stop = || Err(NodeError::Cancelled);
        assert!(matches!(
            search(&h, (0, 0), (199, 199), &s, &stop),
            Err(NodeError::Cancelled)
        ));
    }
}
