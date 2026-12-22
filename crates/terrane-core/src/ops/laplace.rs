//! ops::laplace: Laplace surfaces with fixed cells, solved by geometric multigrid.
//!
//! Owner: HR10. Given a grid of values and a mask of **fixed** cells, [`solve`] replaces the
//! values of the free cells by the discrete harmonic surface through the fixed ones: every free
//! cell ends up (within the tolerance) as the mean of its grid neighbours. Grid edges are
//! mirror (zero normal slope) edges, so a free region that touches the edge of the grid is
//! closed there and needs at least one fixed cell somewhere.
//!
//! Method: the correction scheme of geometric multigrid (Brandt 1977; Briggs, Henson and
//! McCormick, "A Multigrid Tutorial", 2000), on cell-centred grids:
//!
//! - smoother: red-black Gauss-Seidel (each colour reads only the other colour, so the result
//!   does not depend on the order or the thread count);
//! - restriction: the residuals of the (up to) four children are summed, which is the full
//!   right-hand side of the coarse operator for a grid of twice the spacing;
//! - prolongation: bilinear interpolation of the coarse correction (weights 9/16, 3/16, 3/16,
//!   1/16), added to the free cells only;
//! - a coarse cell is fixed (its correction is zero) when any of its children is fixed, so the
//!   coarse problem is never singular and its domain lies inside the fine one.
//!
//! V-cycles run until the largest Gauss-Seidel change of a free cell is below the tolerance or
//! the cycle limit is reached. Values are `f32`; every pass is a fixed formula per cell, so the
//! bits are the same for every thread count (plan 2.9).
//!
//! [`solve_poisson`] (added by HL21) solves the same system with a right-hand side,
//! `sum of neighbours - count * u = rhs`: the discrete Poisson equation of Poisson image
//! editing (Perez, Gangnet and Blake 2003, "Poisson Image Editing", SIGGRAPH), whose right-hand
//! side is the divergence of a guidance field ([`divergence`]). Without any fixed cell it is the
//! pure Neumann problem: the right-hand side is made to sum to zero (its compatibility
//! condition), every coarse right-hand side likewise, and after every V-cycle the surface is
//! moved so that its mean stays the mean of the first guess (the free constant).

use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::NodeError;
use crate::field::{Field, FieldKind};
use crate::ops::par;
use crate::region::Region;

/// Gauss-Seidel sweeps before and after the coarse correction of a V-cycle.
const SMOOTH_SWEEPS: u32 = 2;
/// The coarsest level has at most this many cells along its shorter side.
const COARSEST_SIDE: u32 = 4;
/// The solve stops when the largest change of a free cell in one V-cycle is below the tolerance
/// divided by this. A V-cycle here shrinks the error by a factor of about 0.4 (measured on the
/// unit-test grids), so the error left is about 0.7 times the last change; 4 leaves room for
/// slower domains.
const CHANGE_PER_ERROR: f32 = 4.0;
/// Gauss-Seidel sweeps on the coarsest level, per cell of its longer side (a small grid; this
/// many sweeps carry information across it several times).
const COARSEST_SWEEPS_PER_CELL: u32 = 4;

/// Settings of [`solve`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaplaceCfg {
    /// The error allowed in a free cell, in the unit of the values (for example metres). The
    /// solve stops when the largest change of a free cell in one V-cycle is below
    /// `tolerance / 4` (see [`LaplaceReport::change`]).
    pub tolerance: f32,
    /// Most V-cycles.
    pub max_cycles: u32,
}

impl Default for LaplaceCfg {
    /// A millimetre for heights in metres, at most 60 V-cycles.
    fn default() -> Self {
        Self {
            tolerance: 1e-3,
            max_cycles: 60,
        }
    }
}

/// What [`solve`] did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaplaceReport {
    /// V-cycles run.
    pub cycles: u32,
    /// The largest change of a free cell in the last V-cycle (infinite before the first). The
    /// solve converged when it is below `tolerance / 4`.
    pub change: f32,
    /// Free cells.
    pub free: usize,
}

/// Solves Laplace's equation on a `w` x `h` row-major grid: the values of the cells where
/// `fixed` is false are replaced by the harmonic surface through the fixed cells. The free
/// values on entry are the first guess. Errors when the sizes do not match, when there are free
/// cells but no fixed cell, or when `cancel` is set.
pub fn solve(
    w: u32,
    h: u32,
    values: &mut [f32],
    fixed: &[bool],
    cfg: &LaplaceCfg,
    cancel: Option<&AtomicBool>,
) -> Result<LaplaceReport, NodeError> {
    check_sizes("laplace::solve", w, h, values.len(), fixed.len())?;
    let free = fixed.iter().filter(|f| !**f).count();
    if free == 0 {
        return Ok(LaplaceReport {
            cycles: 0,
            change: 0.0,
            free,
        });
    }
    if free == values.len() {
        return Err(NodeError::Failed(
            "laplace::solve: no fixed cell, the surface is not defined".into(),
        ));
    }
    check_finite("laplace::solve: the values", values)?;
    let problem = Problem {
        w,
        h,
        fixed,
        rhs: grid_field(w, h),
        gauge: None,
        residual: Residual::Sum,
    };
    problem.run(values, cfg, cancel)
}

/// Solves the Poisson equation `sum of neighbours - count * u = rhs` on a `w` x `h` row-major
/// grid (the operator of [`solve`], mirror edges): the values of the free cells are replaced,
/// fixed cells keep theirs. `rhs` is usually the [`divergence`] of a guidance field. Without
/// any fixed cell the problem is the pure Neumann one: `rhs` is moved to sum to zero and the
/// result keeps the mean of the first guess. Errors when the sizes do not match, when the
/// values or `rhs` hold NaN or infinity, or when `cancel` is set.
pub fn solve_poisson(
    w: u32,
    h: u32,
    values: &mut [f32],
    fixed: &[bool],
    rhs: &[f32],
    cfg: &LaplaceCfg,
    cancel: Option<&AtomicBool>,
) -> Result<LaplaceReport, NodeError> {
    check_sizes("laplace::solve_poisson", w, h, values.len(), fixed.len())?;
    check_sizes("laplace::solve_poisson", w, h, rhs.len(), fixed.len())?;
    let free = fixed.iter().filter(|f| !**f).count();
    if free == 0 {
        return Ok(LaplaceReport {
            cycles: 0,
            change: 0.0,
            free,
        });
    }
    check_finite("laplace::solve_poisson: the values", values)?;
    check_finite("laplace::solve_poisson: the right-hand side", rhs)?;
    let mut r = grid_field(w, h);
    r.data_mut().copy_from_slice(rhs);
    let gauge = if free == values.len() {
        remove_mean(&mut r);
        Some(mean(values))
    } else {
        None
    };
    let problem = Problem {
        w,
        h,
        fixed,
        rhs: r,
        gauge,
        residual: Residual::Differences,
    };
    problem.run(values, cfg, cancel)
}

/// The right-hand side of [`solve_poisson`] for a guidance field given as differences across
/// the grid faces: `gx[i]` is the wanted `u(x + 1, y) - u(x, y)` at cell `i = y * w + x` (the
/// last column is not read) and `gy[i]` the wanted `u(x, y + 1) - u(x, y)` (the last row is not
/// read). Faces on the grid edge carry nothing (mirror edges), so the sum of the result is zero
/// up to rounding: the compatibility condition of the Neumann problem.
pub fn divergence(w: u32, h: u32, gx: &[f32], gy: &[f32]) -> Result<Vec<f32>, NodeError> {
    check_sizes("laplace::divergence", w, h, gx.len(), gy.len())?;
    let (wu, hu) = (w as usize, h as usize);
    let mut out = grid_field(w, h);
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, y) in rows.enumerate() {
            let y = y as usize;
            for x in 0..wu {
                let i = y * wu + x;
                let mut d = 0.0f32;
                if x + 1 < wu {
                    d += gx[i];
                }
                if x > 0 {
                    d -= gx[i - 1];
                }
                if y + 1 < hu {
                    d += gy[i];
                }
                if y > 0 {
                    d -= gy[i - wu];
                }
                band[k * wu + x] = d;
            }
        }
    });
    Ok(out.data().to_vec())
}

/// Errors unless both lengths equal `w * h`.
fn check_sizes(what: &str, w: u32, h: u32, a: usize, b: usize) -> Result<(), NodeError> {
    let n = w as usize * h as usize;
    if a != n || b != n {
        return Err(NodeError::Contract(format!(
            "{what}: grid {w}x{h} needs {n} cells in each array, got {a} and {b}"
        )));
    }
    Ok(())
}

/// Errors when `v` holds NaN or infinity.
fn check_finite(what: &str, v: &[f32]) -> Result<(), NodeError> {
    if v.iter().any(|x| !x.is_finite()) {
        return Err(NodeError::Failed(format!("{what} hold NaN or infinity")));
    }
    Ok(())
}

/// One system `L u = rhs` with its fixed cells.
struct Problem<'a> {
    w: u32,
    h: u32,
    fixed: &'a [bool],
    rhs: Field,
    /// `Some(m)` when no cell is fixed: the surface is moved to mean `m` after every cycle.
    gauge: Option<f64>,
    residual: Residual,
}

impl Problem<'_> {
    /// V-cycles from the first guess `values` until the change is below the tolerance or the
    /// cycle limit is reached; the result is written back to `values`.
    fn run(
        &self,
        values: &mut [f32],
        cfg: &LaplaceCfg,
        cancel: Option<&AtomicBool>,
    ) -> Result<LaplaceReport, NodeError> {
        let levels = Level::pyramid(self.w, self.h, self.fixed, self.residual);
        let mut u = grid_field(self.w, self.h);
        u.data_mut().copy_from_slice(values);
        let mut report = LaplaceReport {
            cycles: 0,
            change: f32::INFINITY,
            free: self.fixed.iter().filter(|f| !**f).count(),
        };
        let mut previous = grid_field(self.w, self.h);
        let stop_change = cfg.tolerance / CHANGE_PER_ERROR;
        while report.change >= stop_change && report.cycles < cfg.max_cycles {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Err(NodeError::Cancelled);
            }
            previous.data_mut().copy_from_slice(u.data());
            v_cycle(&levels, 0, &mut u, &self.rhs);
            if let Some(m) = self.gauge {
                let shift = (m - mean(u.data())) as f32;
                u.data_mut().iter_mut().for_each(|v| *v += shift);
            }
            report.cycles += 1;
            report.change = largest_difference(&u, &previous);
        }
        values.copy_from_slice(u.data());
        Ok(report)
    }
}

/// The mean of `v`, summed in f64 in fixed chunks (the same bits for every thread count).
fn mean(v: &[f32]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let sum: f64 = par::map_chunks(v.len(), DIFFERENCE_CHUNK, |range| {
        range.fold(0.0f64, |s, i| s + f64::from(v[i]))
    })
    .into_iter()
    .sum();
    sum / v.len() as f64
}

/// Moves `f` to mean zero (the compatibility condition of a level without fixed cells).
fn remove_mean(f: &mut Field) {
    let m = mean(f.data()) as f32;
    f.data_mut().iter_mut().for_each(|v| *v -= m);
}

/// One level of the multigrid pyramid.
struct Level {
    w: u32,
    h: u32,
    fixed: Vec<bool>,
    /// No cell is fixed: the level's problem is the pure Neumann one.
    all_free: bool,
    /// The residual is summed from neighbour differences (see [`Residual`]).
    residual: Residual,
}

/// How a residual `rhs - L u` is computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Residual {
    /// `rhs - (sum of neighbours - count * u)`: the form of [`solve`] since HR10 (kept for its
    /// bits).
    Sum,
    /// `rhs - sum of (neighbour - u)`: each difference of two close values is exact in f32, so
    /// the residual keeps its precision when the values are large against it. Without it the
    /// rounding of `count * u` is summed into the coarse right-hand sides and leaves an error
    /// floor that grows with the grid (about 0.1 m on a 600 m surface at 1024 x 1024).
    Differences,
}

impl Level {
    /// The finest level and its coarser copies down to [`COARSEST_SIDE`].
    fn pyramid(w: u32, h: u32, fixed: &[bool], residual: Residual) -> Vec<Level> {
        let mut levels = vec![Level {
            w,
            h,
            fixed: fixed.to_vec(),
            all_free: !fixed.contains(&true),
            residual,
        }];
        while let Some(last) = levels.last()
            && last.w.min(last.h) > COARSEST_SIDE
        {
            let next = last.coarsened();
            levels.push(next);
        }
        levels
    }

    /// Half the size (rounded up); a cell is fixed when any of its children is.
    fn coarsened(&self) -> Level {
        let (cw, ch) = (self.w.div_ceil(2), self.h.div_ceil(2));
        let mut fixed = vec![false; cw as usize * ch as usize];
        for y in 0..self.h {
            for x in 0..self.w {
                if self.fixed[self.at(x, y)] {
                    fixed[((y / 2) * cw + x / 2) as usize] = true;
                }
            }
        }
        Level {
            w: cw,
            h: ch,
            all_free: !fixed.contains(&true),
            fixed,
            residual: self.residual,
        }
    }

    #[inline]
    fn at(&self, x: u32, y: u32) -> usize {
        (y * self.w + x) as usize
    }

    /// Sum of the in-grid neighbours of `(x, y)` in `u` and their number.
    #[inline]
    fn neighbours(&self, u: &[f32], x: u32, y: u32) -> (f32, f32) {
        let mut sum = 0.0f32;
        let mut count = 0.0f32;
        if x > 0 {
            sum += u[self.at(x - 1, y)];
            count += 1.0;
        }
        if x + 1 < self.w {
            sum += u[self.at(x + 1, y)];
            count += 1.0;
        }
        if y > 0 {
            sum += u[self.at(x, y - 1)];
            count += 1.0;
        }
        if y + 1 < self.h {
            sum += u[self.at(x, y + 1)];
            count += 1.0;
        }
        (sum, count)
    }

    /// Sum of `neighbour - u(x, y)` over the in-grid neighbours of `(x, y)`.
    #[inline]
    fn difference_sum(&self, u: &[f32], x: u32, y: u32) -> f32 {
        let c = u[self.at(x, y)];
        let mut sum = 0.0f32;
        if x > 0 {
            sum += u[self.at(x - 1, y)] - c;
        }
        if x + 1 < self.w {
            sum += u[self.at(x + 1, y)] - c;
        }
        if y > 0 {
            sum += u[self.at(x, y - 1)] - c;
        }
        if y + 1 < self.h {
            sum += u[self.at(x, y + 1)] - c;
        }
        sum
    }

    /// The Gauss-Seidel value of free cell `(x, y)` for `L u = rhs`, where
    /// `L u = sum of neighbours - count * u`.
    #[inline]
    fn relaxed(&self, u: &[f32], rhs: &[f32], x: u32, y: u32) -> f32 {
        let (sum, count) = self.neighbours(u, x, y);
        (sum - rhs[self.at(x, y)]) / count
    }
}

fn grid_field(w: u32, h: u32) -> Field {
    Field::new(FieldKind::Scalar, Region::on_grid(1.0, 0, 0, w, h))
}

/// One red-black Gauss-Seidel sweep: free cells with `(x + y) % 2 == 0`, then the others.
fn smooth(level: &Level, u: &mut Field, rhs: &Field, next: &mut Field) {
    for colour in 0..2u32 {
        let (src, r) = (u.data(), rhs.data());
        let w = level.w as usize;
        par::for_rows_mut(next, |rows, band| {
            for (k, y) in rows.enumerate() {
                for x in 0..level.w {
                    let i = level.at(x, y);
                    band[k * w + x as usize] = if !level.fixed[i] && (x + y) % 2 == colour {
                        level.relaxed(src, r, x, y)
                    } else {
                        src[i]
                    };
                }
            }
        });
        std::mem::swap(u, next);
    }
}

/// `rhs - L u` on free cells, 0 on fixed cells.
fn residual(level: &Level, u: &Field, rhs: &Field) -> Field {
    let mut out = grid_field(level.w, level.h);
    let (src, r) = (u.data(), rhs.data());
    let w = level.w as usize;
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, y) in rows.enumerate() {
            for x in 0..level.w {
                let i = level.at(x, y);
                band[k * w + x as usize] = if level.fixed[i] {
                    0.0
                } else {
                    match level.residual {
                        Residual::Sum => {
                            let (sum, count) = level.neighbours(src, x, y);
                            r[i] - (sum - count * src[i])
                        }
                        Residual::Differences => r[i] - level.difference_sum(src, x, y),
                    }
                };
            }
        }
    });
    out
}

/// Values per chunk of [`largest_difference`].
const DIFFERENCE_CHUNK: usize = 1 << 16;

/// The largest absolute difference of two fields of the same size.
fn largest_difference(a: &Field, b: &Field) -> f32 {
    let (a, b) = (a.data(), b.data());
    par::map_chunks(a.len(), DIFFERENCE_CHUNK, |range| {
        range.fold(0.0f32, |m, i| m.max((a[i] - b[i]).abs()))
    })
    .into_iter()
    .fold(0.0, f32::max)
}

/// The coarse right-hand side: the sum of the children's residuals.
fn restrict(fine: &Level, coarse: &Level, r: &Field) -> Field {
    let mut out = grid_field(coarse.w, coarse.h);
    let src = r.data();
    let cw = coarse.w as usize;
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, cy) in rows.enumerate() {
            for cx in 0..coarse.w {
                let mut sum = 0.0f32;
                for y in 2 * cy..(2 * cy + 2).min(fine.h) {
                    for x in 2 * cx..(2 * cx + 2).min(fine.w) {
                        sum += src[fine.at(x, y)];
                    }
                }
                band[k * cw + cx as usize] = sum;
            }
        }
    });
    out
}

/// Lower coarse index and the weight of the upper one for fine index `i` (cell centres).
#[inline]
fn bilinear_index(i: u32, coarse_len: u32) -> (u32, u32, f32) {
    // Fine centre (i + 0.5) / 2 in coarse cells, minus the coarse centre offset 0.5.
    let (lo, t) = if i.is_multiple_of(2) {
        (i as i64 / 2 - 1, 0.75)
    } else {
        (i as i64 / 2, 0.25)
    };
    let last = coarse_len as i64 - 1;
    (lo.clamp(0, last) as u32, (lo + 1).clamp(0, last) as u32, t)
}

/// Adds the bilinear interpolation of the coarse correction `e` to the free cells of `u`.
fn prolong_add(fine: &Level, coarse: &Level, e: &Field, u: &mut Field) {
    let src = e.data();
    let w = fine.w as usize;
    par::for_rows_mut(u, |rows, band| {
        for (k, y) in rows.enumerate() {
            let (y0, y1, ty) = bilinear_index(y, coarse.h);
            for x in 0..fine.w {
                if fine.fixed[fine.at(x, y)] {
                    continue;
                }
                let (x0, x1, tx) = bilinear_index(x, coarse.w);
                let a = src[coarse.at(x0, y0)] * (1.0 - tx) + src[coarse.at(x1, y0)] * tx;
                let b = src[coarse.at(x0, y1)] * (1.0 - tx) + src[coarse.at(x1, y1)] * tx;
                band[k * w + x as usize] += a * (1.0 - ty) + b * ty;
            }
        }
    });
}

/// One V-cycle for `L u = rhs` on level `k`.
fn v_cycle(levels: &[Level], k: usize, u: &mut Field, rhs: &Field) {
    let level = &levels[k];
    let mut scratch = grid_field(level.w, level.h);
    let Some(coarse) = levels.get(k + 1) else {
        let sweeps = COARSEST_SWEEPS_PER_CELL * level.w.max(level.h);
        for _ in 0..sweeps {
            smooth(level, u, rhs, &mut scratch);
        }
        return;
    };
    for _ in 0..SMOOTH_SWEEPS {
        smooth(level, u, rhs, &mut scratch);
    }
    let mut coarse_rhs = restrict(level, coarse, &residual(level, u, rhs));
    if coarse.all_free {
        remove_mean(&mut coarse_rhs);
    }
    let mut correction = grid_field(coarse.w, coarse.h);
    v_cycle(levels, k + 1, &mut correction, &coarse_rhs);
    prolong_add(level, coarse, &correction, u);
    for _ in 0..SMOOTH_SWEEPS {
        smooth(level, u, rhs, &mut scratch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `w` x `h` grid whose border cells are fixed to `border(x, y)` and whose inside starts at 0.
    fn framed(w: u32, h: u32, border: impl Fn(u32, u32) -> f32) -> (Vec<f32>, Vec<bool>) {
        let mut values = vec![0.0; (w * h) as usize];
        let mut fixed = vec![false; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                    let i = (y * w + x) as usize;
                    fixed[i] = true;
                    values[i] = border(x, y);
                }
            }
        }
        (values, fixed)
    }

    #[test]
    fn a_ring_of_constant_height_gives_a_constant_surface() {
        // A ring (annulus) of fixed cells at 37 m; inside and outside the ring are free.
        let (w, h) = (97u32, 80u32);
        let mut values = vec![0.0f32; (w * h) as usize];
        let mut fixed = vec![false; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let (dx, dy) = (x as f32 - 48.0, y as f32 - 40.0);
                let r = (dx * dx + dy * dy).sqrt();
                if (25.0..28.0).contains(&r) {
                    let i = (y * w + x) as usize;
                    fixed[i] = true;
                    values[i] = 37.0;
                }
            }
        }
        let rep = solve(w, h, &mut values, &fixed, &LaplaceCfg::default(), None).unwrap();
        assert!(rep.change < 1e-3 / CHANGE_PER_ERROR, "{rep:?}");
        for v in &values {
            assert!((v - 37.0).abs() < 1e-3, "{v}");
        }
    }

    #[test]
    fn a_linear_border_gives_a_linear_surface() {
        let (w, h) = (130u32, 75u32);
        let plane = |x: u32, y: u32| 0.5 * x as f32 - 0.25 * y as f32 + 10.0;
        let (mut values, fixed) = framed(w, h, plane);
        let rep = solve(w, h, &mut values, &fixed, &LaplaceCfg::default(), None).unwrap();
        assert!(rep.cycles > 0 && rep.cycles < 30, "{rep:?}");
        for y in 0..h {
            for x in 0..w {
                let v = values[(y * w + x) as usize];
                assert!((v - plane(x, y)).abs() < 1e-3, "{x},{y}: {v}");
            }
        }
    }

    #[test]
    fn fixed_cells_keep_their_values() {
        let (w, h) = (40u32, 33u32);
        let (mut values, fixed) = framed(w, h, |x, y| ((x * 7 + y * 3) % 11) as f32);
        let before = values.clone();
        solve(w, h, &mut values, &fixed, &LaplaceCfg::default(), None).unwrap();
        for i in 0..values.len() {
            if fixed[i] {
                assert_eq!(values[i].to_bits(), before[i].to_bits());
            }
        }
    }

    #[test]
    fn mirror_edges_extend_a_single_fixed_column() {
        // Only column 0 is fixed: the free cells see mirror edges and become that column's value.
        let (w, h) = (64u32, 20u32);
        let mut values = vec![0.0f32; (w * h) as usize];
        let mut fixed = vec![false; (w * h) as usize];
        for y in 0..h {
            fixed[(y * w) as usize] = true;
            values[(y * w) as usize] = 5.0;
        }
        solve(w, h, &mut values, &fixed, &LaplaceCfg::default(), None).unwrap();
        assert!(values.iter().all(|v| (v - 5.0).abs() < 1e-3));
    }

    #[test]
    fn the_surface_is_harmonic_and_within_the_border_range() {
        let (w, h) = (101u32, 67u32);
        let (mut values, fixed) = framed(w, h, |x, y| {
            if x < 20 {
                100.0
            } else if y < 10 {
                -50.0
            } else {
                3.0
            }
        });
        let cfg = LaplaceCfg {
            tolerance: 1e-4,
            max_cycles: 100,
        };
        let rep = solve(w, h, &mut values, &fixed, &cfg, None).unwrap();
        assert!(rep.change < 1e-4 / CHANGE_PER_ERROR, "{rep:?}");
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let at = |x: u32, y: u32| values[(y * w + x) as usize];
                let mean = 0.25 * (at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1));
                assert!((at(x, y) - mean).abs() < 2e-4);
                assert!((-50.0..=100.0).contains(&at(x, y)));
            }
        }
    }

    #[test]
    fn same_bits_for_every_thread_count() {
        use crate::eval::threads::EvalPool;
        let (w, h) = (150u32, 117u32);
        let (values, fixed) = framed(w, h, |x, y| ((x * 13 + y * 29) % 17) as f32 * 3.0);
        let run = |threads: u32| {
            let mut v = values.clone();
            EvalPool::new("t-laplace", threads, 0)
                .unwrap()
                .install(|| solve(w, h, &mut v, &fixed, &LaplaceCfg::default(), None).unwrap());
            v
        };
        let base = run(1);
        for n in [2, 4, 7] {
            let got = run(n);
            assert!(
                got.iter()
                    .zip(&base)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{n} threads"
            );
        }
    }

    #[test]
    fn errors_and_trivial_cases() {
        let mut v = vec![1.0f32; 16];
        // Size mismatch.
        assert!(solve(4, 5, &mut v, &[false; 16], &LaplaceCfg::default(), None).is_err());
        // No fixed cell.
        assert!(solve(4, 4, &mut v, &[false; 16], &LaplaceCfg::default(), None).is_err());
        // All fixed: nothing to do.
        let rep = solve(4, 4, &mut v, &[true; 16], &LaplaceCfg::default(), None).unwrap();
        assert_eq!(rep.cycles, 0);
        // NaN input.
        let mut bad = vec![f32::NAN; 16];
        let mut fixed = [false; 16];
        fixed[0] = true;
        assert!(solve(4, 4, &mut bad, &fixed, &LaplaceCfg::default(), None).is_err());
    }

    #[test]
    fn cancel_stops_the_solve() {
        let (w, h) = (64u32, 64u32);
        let (mut values, fixed) = framed(w, h, |x, _| x as f32);
        let cancel = AtomicBool::new(true);
        let r = solve(
            w,
            h,
            &mut values,
            &fixed,
            &LaplaceCfg::default(),
            Some(&cancel),
        );
        assert_eq!(r, Err(NodeError::Cancelled));
    }

    #[test]
    fn bilinear_index_weights() {
        assert_eq!(bilinear_index(0, 5), (0, 0, 0.75));
        assert_eq!(bilinear_index(1, 5), (0, 1, 0.25));
        assert_eq!(bilinear_index(2, 5), (0, 1, 0.75));
        assert_eq!(bilinear_index(9, 5), (4, 4, 0.25));
    }

    /// A smooth test surface with curvature (not harmonic).
    fn bowl(x: u32, y: u32) -> f32 {
        let (fx, fy) = (x as f32 - 40.0, y as f32 - 25.0);
        0.02 * fx * fx - 0.01 * fy * fy + 0.3 * fx * fy / 50.0 + 0.7 * x as f32
    }

    /// The face differences of `f` on a `w` x `h` grid: `(gx, gy)` for [`divergence`].
    fn face_differences(w: u32, h: u32, f: impl Fn(u32, u32) -> f32) -> (Vec<f32>, Vec<f32>) {
        let n = (w * h) as usize;
        let (mut gx, mut gy) = (vec![0.0; n], vec![0.0; n]);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if x + 1 < w {
                    gx[i] = f(x + 1, y) - f(x, y);
                }
                if y + 1 < h {
                    gy[i] = f(x, y + 1) - f(x, y);
                }
            }
        }
        (gx, gy)
    }

    #[test]
    fn poisson_with_a_fixed_border_rebuilds_the_surface_of_its_divergence() {
        let (w, h) = (90u32, 61u32);
        let (gx, gy) = face_differences(w, h, bowl);
        let rhs = divergence(w, h, &gx, &gy).unwrap();
        let (mut values, fixed) = framed(w, h, bowl);
        let rep = solve_poisson(
            w,
            h,
            &mut values,
            &fixed,
            &rhs,
            &LaplaceCfg::default(),
            None,
        )
        .unwrap();
        assert!(rep.change < 1e-3 / CHANGE_PER_ERROR, "{rep:?}");
        for y in 0..h {
            for x in 0..w {
                let v = values[(y * w + x) as usize];
                assert!(
                    (v - bowl(x, y)).abs() < 2e-3,
                    "{x},{y}: {v} vs {}",
                    bowl(x, y)
                );
            }
        }
    }

    #[test]
    fn neumann_poisson_rebuilds_the_surface_up_to_the_mean_of_the_first_guess() {
        let (w, h) = (77u32, 52u32);
        let (gx, gy) = face_differences(w, h, bowl);
        let rhs = divergence(w, h, &gx, &gy).unwrap();
        assert!(rhs.iter().map(|v| f64::from(*v)).sum::<f64>().abs() < 1e-2);
        let mut values = vec![3.0f32; (w * h) as usize];
        let fixed = vec![false; (w * h) as usize];
        let cfg = LaplaceCfg {
            tolerance: 1e-4,
            max_cycles: 200,
        };
        let rep = solve_poisson(w, h, &mut values, &fixed, &rhs, &cfg, None).unwrap();
        assert!(rep.change < 1e-4 / CHANGE_PER_ERROR, "{rep:?}");
        let truth: Vec<f32> = (0..h)
            .flat_map(|y| (0..w).map(move |x| bowl(x, y)))
            .collect();
        let offset = 3.0 - mean(&truth) as f32;
        assert!((mean(&values) - 3.0).abs() < 1e-4);
        for (v, t) in values.iter().zip(&truth) {
            assert!((v - (t + offset)).abs() < 5e-3, "{v} vs {}", t + offset);
        }
    }

    #[test]
    fn zero_right_hand_side_matches_the_laplace_solve() {
        let (w, h) = (66u32, 41u32);
        let (values, fixed) = framed(w, h, |x, y| ((x * 5 + y * 3) % 13) as f32);
        let mut a = values.clone();
        let mut b = values;
        solve(w, h, &mut a, &fixed, &LaplaceCfg::default(), None).unwrap();
        let zero = vec![0.0f32; a.len()];
        solve_poisson(w, h, &mut b, &fixed, &zero, &LaplaceCfg::default(), None).unwrap();
        assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-3));
    }

    #[test]
    fn large_neumann_surface_has_no_rounding_floor() {
        // A 300 m cliff on 512 x 512 cells: the difference-form residual reaches millimetres.
        let n = 512u32;
        let cliff = |x: u32, y: u32| {
            300.0 * crate::ops::fmath::tanh((x as f32 - 256.0) / 25.0) + 0.1 * y as f32
        };
        let (gx, gy) = face_differences(n, n, cliff);
        let rhs = divergence(n, n, &gx, &gy).unwrap();
        let mut v = vec![0.0f32; (n * n) as usize];
        let fixed = vec![false; v.len()];
        let rep = solve_poisson(n, n, &mut v, &fixed, &rhs, &LaplaceCfg::default(), None).unwrap();
        assert!(rep.change < 1e-3 / CHANGE_PER_ERROR, "{rep:?}");
        let truth: Vec<f32> = (0..n)
            .flat_map(|y| (0..n).map(move |x| cliff(x, y)))
            .collect();
        let offset = (mean(&v) - mean(&truth)) as f32;
        let err = v
            .iter()
            .zip(&truth)
            .map(|(a, t)| (a - t - offset).abs())
            .fold(0.0, f32::max);
        assert!(
            err < 5e-3,
            "largest error {err} m after {} cycles",
            rep.cycles
        );
    }

    #[test]
    fn neumann_poisson_has_the_same_bits_for_every_thread_count() {
        use crate::eval::threads::EvalPool;
        let (w, h) = (131u32, 97u32);
        let (gx, gy) = face_differences(w, h, |x, y| ((x * 7 + y * 11) % 19) as f32);
        let rhs = divergence(w, h, &gx, &gy).unwrap();
        let fixed = vec![false; (w * h) as usize];
        let run = |threads: u32| {
            let mut v = vec![0.0f32; (w * h) as usize];
            EvalPool::new("t-poisson", threads, 0).unwrap().install(|| {
                solve_poisson(w, h, &mut v, &fixed, &rhs, &LaplaceCfg::default(), None).unwrap()
            });
            v
        };
        let base = run(1);
        for n in [2, 4, 7] {
            assert!(
                run(n)
                    .iter()
                    .zip(&base)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{n} threads"
            );
        }
    }

    #[test]
    fn poisson_errors() {
        let mut v = vec![0.0f32; 16];
        let fixed = [false; 16];
        let cfg = LaplaceCfg::default();
        assert!(solve_poisson(4, 4, &mut v, &fixed, &[0.0; 15], &cfg, None).is_err());
        let mut rhs = [0.0f32; 16];
        rhs[3] = f32::NAN;
        assert!(solve_poisson(4, 4, &mut v, &fixed, &rhs, &cfg, None).is_err());
        assert!(divergence(4, 4, &[0.0; 16], &[0.0; 12]).is_err());
        let cancel = AtomicBool::new(true);
        let r = solve_poisson(4, 4, &mut v, &fixed, &[0.0; 16], &cfg, Some(&cancel));
        assert_eq!(r, Err(NodeError::Cancelled));
    }

    #[test]
    fn divergence_of_a_plane_is_zero_inside_and_balanced_at_the_edges() {
        let (w, h) = (6u32, 5u32);
        let (gx, gy) = face_differences(w, h, |x, y| 2.0 * x as f32 + y as f32);
        let d = divergence(w, h, &gx, &gy).unwrap();
        assert_eq!(d[(2 * w + 2) as usize], 0.0);
        // Left edge: only the face to the right (+2); right edge: only the one to the left (-2).
        assert_eq!(d[(2 * w) as usize], 2.0);
        assert_eq!(d[(2 * w + w - 1) as usize], -2.0);
        assert_eq!(d.iter().sum::<f32>(), 0.0);
    }
}
