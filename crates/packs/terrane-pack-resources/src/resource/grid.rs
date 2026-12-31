//! Means over circles and nearest cells on the grid S.
//!
//! Both are exact in whole numbers of cells or use only sums in a fixed order, so the bits do not
//! depend on the number of threads.

use crate::land::{Cancel, NONE};
use terrane_core::error::NodeError;
use terrane_core::ops::par;

/// Rows per chunk of the parallel loops.
const ROWS: usize = 16;
/// A large circle is a stack of at most this many rectangles.
const BANDS: usize = 12;

/// Size of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub w: usize,
    pub h: usize,
}

impl Size {
    pub fn len(self) -> usize {
        self.w * self.h
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }
}

/// `i` on an axis of `n` cells whose ends are mirrors.
fn mirror(i: i64, n: usize) -> usize {
    let n = n as i64;
    let i = i.rem_euclid(2 * n);
    (if i < n { i } else { 2 * n - 1 - i }) as usize
}

/// One rectangle of a circle: rows `y0..y1` and columns `-half..=half` around the middle.
struct Band {
    y0: i64,
    y1: i64,
    half: i64,
}

/// The circle of `r` cells as rectangles. Up to 8 cells every row has its own width. In a larger
/// one the rows of a rectangle share their mean width; the cuts lie at equal angles, so the thin
/// ends of the circle keep their shape.
fn bands(r: f64) -> Vec<Band> {
    let n = r.floor() as i64;
    let half = |y: i64| ((r * r - (y * y) as f64).max(0.0)).sqrt();
    let mut cuts: Vec<i64> = if n <= 8 {
        (-n..=n + 1).collect()
    } else {
        // the sines of 15 to 90 degrees; row `y` below the middle is the mirror of row `-y`
        const SIN: [f64; BANDS / 2] = [
            0.258_819_045_102_520_74,
            0.5,
            std::f64::consts::FRAC_1_SQRT_2,
            0.866_025_403_784_438_6,
            0.965_925_826_289_068_3,
            1.0,
        ];
        let up = SIN.map(|s| (s * (n as f64 + 0.5)).round() as i64);
        let down = up.iter().rev().map(|c| 1 - c);
        down.chain(up).collect()
    };
    cuts.dedup();
    cuts.windows(2)
        .map(|c| {
            // a row of half width x has 2 floor(x) + 1 cells
            let sum: f64 = (c[0]..c[1]).map(|y| half(y).floor()).sum();
            Band {
                y0: c[0],
                y1: c[1],
                half: (sum / (c[1] - c[0]) as f64).round() as i64,
            }
        })
        .collect()
}

/// The mean of `v` over the circle of `r` cells around each cell. The edges of the map are
/// mirrors. The radius is at most the shorter side of the map; under one cell the values stay.
pub fn circle_mean(v: &[f32], size: Size, r: f64, cancel: Cancel) -> Result<Vec<f32>, NodeError> {
    let Size { w, h } = size;
    let r = r.min(w.min(h) as f64);
    if r < 1.0 || !v.iter().any(|x| *x != 0.0) {
        return Ok(v.to_vec());
    }
    cancel()?;
    let bands = bands(r);
    let pad = r.floor() as usize;
    // sums of the padded map: one more row and column than cells
    let (sw, sh) = (w + 2 * pad + 1, h + 2 * pad + 1);
    let columns: Vec<usize> = (0..sw - 1)
        .map(|x| mirror(x as i64 - pad as i64, w))
        .collect();
    let rows = par::map_chunks(sh - 1, ROWS, |ys| {
        let mut out = Vec::with_capacity(ys.len() * sw);
        for y in ys {
            let row = &v[mirror(y as i64 - pad as i64, h) * w..][..w];
            let mut sum = 0.0f64;
            out.push(sum);
            for &x in &columns {
                sum += f64::from(row[x]);
                out.push(sum);
            }
        }
        out
    });
    cancel()?;
    let mut sums = vec![0.0f64; sw];
    sums.reserve(sw * (sh - 1));
    for (y, row) in rows.iter().flat_map(|c| c.chunks_exact(sw)).enumerate() {
        for (x, s) in row.iter().enumerate() {
            sums.push(sums[y * sw + x] + s);
        }
    }
    cancel()?;
    let cells: i64 = bands.iter().map(|b| (b.y1 - b.y0) * (2 * b.half + 1)).sum();
    let share = 1.0 / cells as f64;
    let mut out = Vec::with_capacity(size.len());
    // some chunks at a time, so that a cancelled run stops soon
    for first in (0..h).step_by(8 * ROWS) {
        let part = par::map_chunks((h - first).min(8 * ROWS), ROWS, |ys| {
            let mut sum = vec![0.0f64; ys.len() * w];
            for (k, y) in ys.enumerate() {
                let line = &mut sum[k * w..][..w];
                let y = (y + first + pad) as i64;
                for b in &bands {
                    let lo = &sums[(y + b.y0) as usize * sw..][..sw];
                    let hi = &sums[(y + b.y1) as usize * sw..][..sw];
                    let left = (pad as i64 - b.half) as usize;
                    let right = pad + b.half as usize + 1;
                    let ends = lo[left..].iter().zip(&hi[left..]);
                    let ends = ends.zip(lo[right..].iter().zip(&hi[right..]));
                    for (s, ((a, c), (b, d))) in line.iter_mut().zip(ends) {
                        *s += (d - b) - (c - a);
                    }
                }
            }
            sum.into_iter()
                .map(|s| (s * share) as f32)
                .collect::<Vec<f32>>()
        });
        out.extend(part.into_iter().flatten());
        cancel()?;
    }
    Ok(out)
}

/// The sum of `v` over the cells of the map in the circle of `r` cells around each cell. Outside
/// the map there is nothing, so a sum is never more than the sum of the whole map. Under one cell
/// it is the share of the cell that the circle covers.
pub fn circle_sum(v: &[f32], size: Size, r: f64, cancel: Cancel) -> Result<Vec<f64>, NodeError> {
    let Size { w, h } = size;
    if r < 1.0 {
        let share = (std::f64::consts::PI * r * r).min(1.0);
        return Ok(v.iter().map(|x| f64::from(*x) * share).collect());
    }
    if !v.iter().any(|x| *x != 0.0) {
        return Ok(vec![0.0; v.len()]);
    }
    cancel()?;
    // a circle over the whole map from every cell
    let r = r.min(2.0 * w.max(h) as f64);
    let bands = bands(r);
    let mut sums = vec![0.0f64; (w + 1) * (h + 1)];
    for y in 0..h {
        let mut line = 0.0f64;
        for x in 0..w {
            line += f64::from(v[y * w + x]);
            sums[(y + 1) * (w + 1) + x + 1] = sums[y * (w + 1) + x + 1] + line;
        }
    }
    let mut out = Vec::with_capacity(size.len());
    for first in (0..h).step_by(8 * ROWS) {
        cancel()?;
        let part = par::map_chunks((h - first).min(8 * ROWS), ROWS, |ys| {
            let mut sum = vec![0.0f64; ys.len() * w];
            for (k, y) in ys.enumerate() {
                let line = &mut sum[k * w..][..w];
                let row = |d: i64| ((y + first) as i64 + d).clamp(0, h as i64) as usize * (w + 1);
                for b in &bands {
                    let (lo, hi) = (row(b.y0), row(b.y1));
                    if lo == hi {
                        continue;
                    }
                    let (lo, hi) = (&sums[lo..][..=w], &sums[hi..][..=w]);
                    for (x, s) in line.iter_mut().enumerate() {
                        let left = (x as i64 - b.half).max(0) as usize;
                        let right = (x as i64 + b.half + 1).min(w as i64) as usize;
                        *s += (hi[right] - lo[right]) - (hi[left] - lo[left]);
                    }
                }
            }
            sum
        });
        out.extend(part.into_iter().flatten());
    }
    Ok(out)
}

/// The nearest seed of each cell.
pub struct Nearest {
    size: Size,
    px: f64,
    /// The cell of the seed; [`NONE`] without any seed.
    from: Vec<u32>,
}

impl Nearest {
    /// The nearest cell with `seed`, over the whole map (Meijster, 2000). The distances are whole
    /// numbers, so the result is exact.
    pub fn new(
        seed: impl Fn(usize) -> bool,
        size: Size,
        px: f64,
        cancel: Cancel,
    ) -> Result<Self, NodeError> {
        let Size { w, h } = size;
        cancel()?;
        // the row of the nearest seed in the same column; of two equal ones the lower row
        let mut row = vec![NONE; size.len()];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if seed(i) {
                    row[i] = y as u32;
                } else if y > 0 {
                    row[i] = row[i - w];
                }
            }
        }
        cancel()?;
        for y in (0..h.saturating_sub(1)).rev() {
            for x in 0..w {
                let i = y * w + x;
                let above = row[i + w];
                if above != NONE && above as usize > y {
                    let near = row[i] != NONE && y - row[i] as usize <= above as usize - y;
                    if !near {
                        row[i] = above;
                    }
                }
            }
        }
        cancel()?;
        let from = par::map_chunks(h, ROWS, |ys| {
            let mut out = Vec::with_capacity(ys.len() * w);
            // columns of the lower hull, and the first cell where each one is the nearest
            let mut hull: Vec<(i64, i64)> = Vec::with_capacity(w);
            for y in ys {
                let line = &row[y * w..][..w];
                let g2 = |x: i64| {
                    let d = i64::from(line[x as usize]) - y as i64;
                    d * d
                };
                let f = |x: i64, c: i64| (x - c) * (x - c) + g2(c);
                hull.clear();
                for u in 0..w as i64 {
                    if line[u as usize] == NONE {
                        continue;
                    }
                    while let Some(&(c, start)) = hull.last() {
                        if f(start, c) > f(start, u) {
                            hull.pop();
                        } else {
                            break;
                        }
                    }
                    match hull.last() {
                        None => hull.push((u, 0)),
                        Some(&(c, _)) => {
                            let cut = (u * u - c * c + g2(u) - g2(c)).div_euclid(2 * (u - c)) + 1;
                            if cut < w as i64 {
                                hull.push((u, cut));
                            }
                        }
                    }
                }
                let mut k = 0;
                for x in 0..w as i64 {
                    while k + 1 < hull.len() && hull[k + 1].1 <= x {
                        k += 1;
                    }
                    out.push(match hull.get(k) {
                        Some(&(c, _)) => line[c as usize] * w as u32 + c as u32,
                        None => NONE,
                    });
                }
            }
            out
        });
        cancel()?;
        Ok(Self {
            size,
            px,
            from: from.into_iter().flatten().collect(),
        })
    }

    /// The nearest seed of cell `i` and the distance (m) between the middles.
    pub fn get(&self, i: usize) -> Option<(usize, f64)> {
        let s = self.from[i];
        if s == NONE {
            return None;
        }
        let (s, w) = (s as usize, self.size.w);
        let dx = (s % w) as f64 - (i % w) as f64;
        let dy = (s / w) as f64 - (i / w) as f64;
        Some((s, (dx * dx + dy * dy).sqrt() * self.px))
    }

    /// The distance (m) of cell `i`; infinite without any seed.
    pub fn distance(&self, i: usize) -> f64 {
        self.get(i).map_or(f64::INFINITY, |(_, d)| d)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use terrane_core::ops::hash::hash_unit;

    const GO: Cancel = &|| Ok(());

    fn noise(size: Size, seed: u64) -> Vec<f32> {
        (0..size.len())
            .map(|i| hash_unit(seed, 1, (i % size.w) as i64, (i / size.w) as i64, 0))
            .collect()
    }

    /// The mean over the real circle, cell by cell.
    fn slow_mean(v: &[f32], s: Size, r: f64, i: usize) -> f64 {
        let (x, y) = ((i % s.w) as i64, (i / s.w) as i64);
        let n = r.floor() as i64;
        let (mut sum, mut k) = (0.0, 0);
        for dy in -n..=n {
            for dx in -n..=n {
                if (dx * dx + dy * dy) as f64 <= r * r {
                    sum += f64::from(v[mirror(y + dy, s.h) * s.w + mirror(x + dx, s.w)]);
                    k += 1;
                }
            }
        }
        sum / f64::from(k)
    }

    #[test]
    fn small_circles_are_exact() {
        let s = Size { w: 23, h: 17 };
        let v = noise(s, 3);
        for r in [1.0, 1.5, 2.3, 4.0, 8.9] {
            let got = circle_mean(&v, s, r, GO).unwrap();
            for (i, got) in got.iter().enumerate() {
                let want = slow_mean(&v, s, r, i);
                assert!((f64::from(*got) - want).abs() < 1e-6, "{r} {i}");
            }
        }
        assert_eq!(circle_mean(&v, s, 0.9, GO).unwrap(), v);
    }

    #[test]
    fn a_sum_counts_only_the_cells_of_the_map() {
        let s = Size { w: 23, h: 17 };
        let v = noise(s, 3);
        for r in [1.0, 4.0, 8.9] {
            let got = circle_sum(&v, s, r, GO).unwrap();
            for (i, got) in got.iter().enumerate() {
                let (x, y) = ((i % s.w) as i64, (i / s.w) as i64);
                let far = |j: usize| {
                    let (dx, dy) = ((j % s.w) as i64 - x, (j / s.w) as i64 - y);
                    (dx * dx + dy * dy) as f64
                };
                let inside = (0..s.len()).filter(|j| far(*j) <= r * r);
                let want: f64 = inside.map(|j| f64::from(v[j])).sum();
                assert!((got - want).abs() < 1e-6, "{r} {i}");
            }
        }
        let all: f64 = v.iter().map(|x| f64::from(*x)).sum();
        for r in [40.0, 1e7] {
            let got = circle_sum(&v, s, r, GO).unwrap();
            assert!(got.iter().all(|g| (g - all).abs() < 1e-6), "{r}");
        }
    }

    #[test]
    fn large_circles_have_the_area_and_the_shape_of_a_circle() {
        for r in [6.0, 9.4, 31.0, 125.0] {
            let cells: i64 = bands(r)
                .iter()
                .map(|b| (b.y1 - b.y0) * (2 * b.half + 1))
                .sum();
            let area = std::f64::consts::PI * r * r;
            assert!(
                (cells as f64 / area - 1.0).abs() < 0.04,
                "{r} {cells} {area}"
            );
            assert!(r < 9.0 || bands(r).len() <= BANDS);
            let rows: i64 = bands(r).iter().map(|b| b.y1 - b.y0).sum();
            assert_eq!(rows, 2 * r.floor() as i64 + 1);
        }
        // a ramp and a step, against the real circle
        let s = Size { w: 90, h: 70 };
        let step: Vec<f32> = (0..s.len())
            .map(|i| f32::from(i % s.w + i / s.w > 80))
            .collect();
        let got = circle_mean(&step, s, 20.0, GO).unwrap();
        for i in (0..s.len()).step_by(37) {
            let want = slow_mean(&step, s, 20.0, i);
            assert!(
                (f64::from(got[i]) - want).abs() < 0.02,
                "{i} {} {want}",
                got[i]
            );
        }
    }

    #[test]
    fn a_constant_stays_and_a_huge_radius_works() {
        let s = Size { w: 40, h: 12 };
        for r in [3.0, 11.0, 1e6] {
            let got = circle_mean(&vec![0.7; s.len()], s, r, GO).unwrap();
            assert!(got.iter().all(|v| (v - 0.7).abs() < 1e-6));
        }
    }

    #[test]
    fn nearest_is_the_nearest() {
        let s = Size { w: 31, h: 19 };
        for share in [0.0, 0.004, 0.05, 0.5] {
            let v = noise(s, 9);
            let seed = |i: usize| v[i] < share;
            let near = Nearest::new(seed, s, 2.0, GO).unwrap();
            for i in 0..s.len() {
                let want = (0..s.len())
                    .filter(|&j| seed(j))
                    .map(|j| {
                        let dx = (j % s.w) as f64 - (i % s.w) as f64;
                        let dy = (j / s.w) as f64 - (i / s.w) as f64;
                        (dx * dx + dy * dy).sqrt() * 2.0
                    })
                    .fold(f64::INFINITY, f64::min);
                assert_eq!(near.distance(i), want, "{share} {i}");
                assert!(near.get(i).is_none_or(|(c, _)| seed(c)));
            }
        }
    }
}
