//! Guided incision of the tile phase: stream power with a frozen discharge (plan 3.11 (b)).
//!
//! The drainage area `A` and the flow direction come from the simulation state at S, sampled
//! on the world lattice. Every Jacobi step lowers a cell toward its receiver at this
//! resolution: the lower neighbour with the best `slope * (1 + dot(flow, direction) / 2)`, so
//! the cut follows the drainage of the solve. The cut is `kdt * sqrt(A) * slope`, at most half
//! the drop to the receiver (no new pits). Reads a 1-pixel ring per step; rows run in bands of
//! `ops::par`, so the bits do not depend on the thread count.

use crate::common::{D8, D8_LEN};
use crate::talus::{Grid, RowHalo};
use terrane_core::error::NodeError;
use terrane_core::ops::par;

/// Name of the incision loop for the tile-phase offload (GP7, `terrane_core::node::offload`).
/// Its job: state `h`; inputs `sqrt_a`, `kdt` and `dir` (two values per cell, interleaved);
/// constants [`incise_consts`]; one step of [`incise`] per job step.
pub const INCISE_LOOP: &str = "erosion.incise";

/// Constants of the incision loop on grid `g`: the edge lengths in metres of the 8 neighbours
/// in [`D8`] order (`(px * D8_LEN[k]) as f32`), then their unit vectors (x, y), 24 values. The
/// CPU loop uses the same values.
pub fn incise_consts(g: Grid) -> Vec<f32> {
    let mut c: Vec<f32> = (0..8).map(|k| (g.px * D8_LEN[k]) as f32).collect();
    c.extend(unit_vectors().iter().flatten());
    c
}

/// Unit vectors (x, y) of the 8 neighbours in [`D8`] order.
fn unit_vectors() -> [[f32; 2]; 8] {
    let mut unit = [[0.0f32; 2]; 8];
    for (k, u) in unit.iter_mut().enumerate() {
        *u = [
            (D8[k].0 as f64 / D8_LEN[k]) as f32,
            (D8[k].1 as f64 / D8_LEN[k]) as f32,
        ];
    }
    unit
}

/// `iterations` steps of guided incision of `h`. `sqrt_a` is the square root of the drainage
/// area (m), `kdt` the erodibility per cell, `dir` the flow direction (unit, east-north).
/// Returns the new heights.
pub fn incise(
    g: Grid,
    h: &[f32],
    sqrt_a: &[f32],
    kdt: &[f32],
    dir: &[[f32; 2]],
    iterations: u32,
    mut cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Vec<f32>, NodeError> {
    let n = g.len();
    if h.len() != n || sqrt_a.len() != n || kdt.len() != n || dir.len() != n {
        return Err(NodeError::Contract("incise: input sizes differ".into()));
    }
    let w = g.w;
    let len: [f32; 8] = std::array::from_fn(|k| (g.px * D8_LEN[k]) as f32);
    let unit = unit_vectors();
    let mut cur = h.to_vec();
    let mut halo = RowHalo::new(g);
    for it in 0..iterations {
        cancel(it)?;
        if g.is_empty() {
            continue;
        }
        halo.fill(&cur);
        let band = par::BAND_ROWS as usize * w;
        let mut bands: Vec<&mut [f32]> = cur.chunks_mut(band).collect();
        par::for_each_mut(
            &mut bands,
            || [(); 3].map(|_| vec![f32::NAN; w + 2]),
            |rows, b, c| {
                let [below, above] = halo.of(b);
                rows[1][1..=w].copy_from_slice(below);
                rows[2][1..=w].copy_from_slice(&c[..w]);
                let m = c.len() / w;
                for y in 0..m {
                    rows.rotate_left(1);
                    let next = if y + 1 < m {
                        &c[(y + 1) * w..][..w]
                    } else {
                        above
                    };
                    rows[2][1..=w].copy_from_slice(next);
                    let r = b * band + y * w..b * band + (y + 1) * w;
                    let at = Cells {
                        sqrt_a: &sqrt_a[r.clone()],
                        kdt: &kdt[r.clone()],
                        dir: &dir[r],
                    };
                    incise_row(rows, &len, &unit, &at, &mut c[y * w..][..w]);
                }
            },
        );
    }
    Ok(cur)
}

/// The maps of one row.
struct Cells<'a> {
    sqrt_a: &'a [f32],
    kdt: &'a [f32],
    dir: &'a [[f32; 2]],
}

/// Cells per block of [`incise_row`]: its buffers stay in the first cache.
const BLOCK: usize = 256;

/// The receivers found so far for one block: score, drop (m) and slope.
struct Best {
    score: [f32; BLOCK],
    drop: [f32; BLOCK],
    slope: [f32; BLOCK],
}

impl Best {
    /// Takes the neighbours `hj` of the cells `hi`, `len` metres away in direction `(ux, uy)`,
    /// where they are lower and score better. The first of equal scores stays.
    #[inline(never)]
    fn look(
        &mut self,
        hi: &[f32],
        hj: &[f32],
        dx: &[f32; BLOCK],
        dy: &[f32; BLOCK],
        len: f32,
        [ux, uy]: [f32; 2],
    ) {
        let m = hi.len().min(BLOCK);
        let (hi, hj, dx, dy) = (&hi[..m], &hj[..m], &dx[..m], &dy[..m]);
        let best = &mut self.score[..m];
        let (drop, slope) = (&mut self.drop[..m], &mut self.slope[..m]);
        for x in 0..m {
            let dz = hi[x] - hj[x];
            let s = dz / len;
            let score = s * (1.0 + 0.5 * (dx[x] * ux + dy[x] * uy));
            // all ones where the neighbour is taken: bit masks, because the compiler makes a
            // branch of `if`, and then no vector loop
            let t = (((dz > 0.0) & (score > best[x])) as u32).wrapping_neg();
            let take = |a: f32, b: f32| f32::from_bits((a.to_bits() & t) | (b.to_bits() & !t));
            best[x] = take(score, best[x]);
            drop[x] = take(dz, drop[x]);
            slope[x] = take(s, slope[x]);
        }
    }
}

/// One row of a step. `rows` are the old heights below, here and above with one cell of NaN on
/// each side: no comparison with NaN is true, so the edge of the grid needs no test.
fn incise_row(
    rows: &[Vec<f32>; 3],
    len: &[f32; 8],
    unit: &[[f32; 2]; 8],
    at: &Cells,
    out: &mut [f32],
) {
    for (b, out) in out.chunks_mut(BLOCK).enumerate() {
        let (x0, m) = (b * BLOCK, out.len());
        let hi = &rows[1][x0 + 1..][..m];
        let dir = &at.dir[x0..][..m];
        let (mut dx, mut dy) = ([0.0f32; BLOCK], [0.0f32; BLOCK]);
        for (d, (x, y)) in dir.iter().zip(dx.iter_mut().zip(&mut dy)) {
            [*x, *y] = *d;
        }
        let mut best = Best {
            score: [0.0; BLOCK],
            drop: [0.0; BLOCK],
            slope: [0.0; BLOCK],
        };
        for k in 0..8 {
            let (ox, oy) = D8[k];
            let hj = &rows[(1 + oy) as usize][(x0 as i64 + 1 + ox as i64) as usize..][..m];
            best.look(hi, hj, &dx, &dy, len[k], unit[k]);
        }
        let (drop, slope) = (&best.drop[..m], &best.slope[..m]);
        let (kdt, sqrt_a) = (&at.kdt[x0..][..m], &at.sqrt_a[x0..][..m]);
        for x in 0..m {
            let cut = (kdt[x].max(0.0) * sqrt_a[x].max(0.0) * slope[x]).min(0.5 * drop[x]);
            out[x] = hi[x] - if drop[x] > 0.0 { cut } else { 0.0 };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`incise`] as one loop over the 8 neighbours of each cell: the reference.
    fn incise_plain(
        g: Grid,
        h: &[f32],
        sqrt_a: &[f32],
        kdt: &[f32],
        dir: &[[f32; 2]],
        iterations: u32,
        mut cancel: impl FnMut(u32) -> Result<(), NodeError>,
    ) -> Result<Vec<f32>, NodeError> {
        let w = g.w;
        let unit = unit_vectors();
        let mut cur = h.to_vec();
        for it in 0..iterations {
            cancel(it)?;
            let c = &cur;
            let next = par::map_chunks(g.h, par::BAND_ROWS as usize, |rows| {
                let mut o = Vec::with_capacity(rows.len() * w);
                for y in rows {
                    for x in 0..w {
                        let i = y * w + x;
                        let hi = c[i];
                        let mut best = 0.0f32;
                        let mut drop = 0.0f32;
                        let mut slope = 0.0f32;
                        for k in 0..8 {
                            let nx = x as i64 + D8[k].0 as i64;
                            let ny = y as i64 + D8[k].1 as i64;
                            if nx < 0 || ny < 0 || nx >= w as i64 || ny >= g.h as i64 {
                                continue;
                            }
                            let j = ny as usize * w + nx as usize;
                            let dz = hi - c[j];
                            if dz <= 0.0 {
                                continue;
                            }
                            let s = dz / (g.px * D8_LEN[k]) as f32;
                            let dot = dir[i][0] * unit[k][0] + dir[i][1] * unit[k][1];
                            let score = s * (1.0 + 0.5 * dot);
                            if score > best {
                                best = score;
                                drop = dz;
                                slope = s;
                            }
                        }
                        let cut = if drop > 0.0 {
                            (kdt[i].max(0.0) * sqrt_a[i].max(0.0) * slope).min(0.5 * drop)
                        } else {
                            0.0
                        };
                        o.push(hi - cut);
                    }
                }
                o
            });
            cur = next.concat();
        }
        Ok(cur)
    }

    /// The loop over rows gives the bits of the plain loop, for 1, 2, 4 and 7 threads.
    #[test]
    fn rows_equal_the_plain_loop() {
        use terrane_core::eval::threads::EvalPool;
        use terrane_core::ops::hash::hash_unit;
        let pools = [1, 2, 4, 7].map(|t| EvalPool::new("test", t, 0).unwrap());
        let odd = [
            0.0,
            -0.0,
            -1.0,
            f32::NAN,
            -f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1e-42,
            1e30,
        ];
        for case in 0..400u64 {
            let u = |k: u32, i: usize| hash_unit(case, k, i as i64, 0, 0);
            let g = Grid {
                w: [1, 2, 3, 30, 255, 256, 257, 258][(u(0, 0) * 7.99) as usize],
                h: [1, 2, 31, 32, 33, 34, 65][(u(0, 1) * 6.99) as usize],
                px: [0.25, 1.0, 7.3, 64.0][(u(0, 2) * 3.99) as usize],
            };
            let n = g.len();
            // maps with about one odd value in 12, in two of three cases
            let map = |k: u32, f: &dyn Fn(f32) -> f32| -> Vec<f32> {
                (0..n)
                    .map(|i| {
                        if case % 3 > 0 && u(k + 50, i) < 0.08 {
                            odd[(u(k + 70, i) * 8.99) as usize]
                        } else {
                            f(u(k, i))
                        }
                    })
                    .collect()
            };
            let steep = g.px as f32 * [0.2, 1.0, 10.0][(case % 7 % 3) as usize];
            let h = match case % 4 {
                0 => map(1, &|v| (v * 3.0).floor()),
                1 => map(1, &|v| if v < 0.5 { 0.0 } else { -0.0 }),
                _ => map(1, &|v| v * steep),
            };
            let sa = map(2, &|v| v * 3000.0);
            let kdt = map(3, &|v| v * 0.002);
            let dir: Vec<[f32; 2]> = map(4, &|v| v * 2.0 - 1.0)
                .into_iter()
                .zip(map(5, &|v| v * 2.0 - 1.0))
                .map(|(x, y)| [x, y])
                .collect();
            let it = (u(0, 3) * 7.0) as u32;
            let old = incise_plain(g, &h, &sa, &kdt, &dir, it, |_| Ok(())).unwrap();
            for p in &pools {
                let new = p.install(|| incise(g, &h, &sa, &kdt, &dir, it, |_| Ok(())).unwrap());
                let same = new
                    .iter()
                    .zip(&old)
                    .all(|(a, b)| a.to_bits() == b.to_bits());
                assert!(
                    same,
                    "case {case}, {g:?}, {it} steps, {} threads",
                    p.threads()
                );
            }
        }
    }

    /// Time of the plain and the new loop (run by hand, one thread).
    #[test]
    #[ignore]
    fn incise_speed() {
        use terrane_core::ops::hash::hash_unit;
        let n = 1024;
        let g = Grid {
            w: n,
            h: n,
            px: 16.0,
        };
        let v = |k: u32| -> Vec<f32> {
            (0..n * n)
                .map(|i| hash_unit(1, k, i as i64, 0, 0))
                .collect()
        };
        let h: Vec<f32> = v(0).iter().map(|v| v * 30.0).collect();
        let kdt = vec![0.001f32; n * n];
        let dir: Vec<[f32; 2]> = v(1).iter().zip(v(2)).map(|(x, y)| [*x, y]).collect();
        let sa: Vec<f32> = v(3).iter().map(|v| v * 900.0).collect();
        let pool = terrane_core::eval::threads::EvalPool::new("test", 1, 0).unwrap();
        pool.install(|| {
            for _ in 0..2 {
                let ns = |t: std::time::Instant| t.elapsed().as_nanos() as f64 / (n * n * 8) as f64;
                let t = std::time::Instant::now();
                let a = incise_plain(g, &h, &sa, &kdt, &dir, 8, |_| Ok(())).unwrap();
                let t1 = ns(t);
                let t = std::time::Instant::now();
                let b = incise(g, &h, &sa, &kdt, &dir, 8, |_| Ok(())).unwrap();
                let t2 = ns(t);
                assert!(a.iter().zip(&b).all(|(a, b)| a.to_bits() == b.to_bits()));
                println!("incise {t1:.1} -> {t2:.1} ns per cell and step");
            }
        });
    }

    #[test]
    fn cuts_along_the_flow_and_never_below_the_receiver() {
        let n = 24;
        let g = Grid {
            w: n,
            h: n,
            px: 10.0,
        };
        // a plane falling to the east, with a channel of large area in the middle row
        let h: Vec<f32> = (0..n * n).map(|i| (n - i % n) as f32 * 2.0).collect();
        let sa: Vec<f32> = (0..n * n)
            .map(|i| if i / n == 12 { 3000.0 } else { 10.0 })
            .collect();
        let kdt = vec![0.002f32; n * n];
        let dir = vec![[1.0f32, 0.0]; n * n];
        let o = incise(g, &h, &sa, &kdt, &dir, 8, |_| Ok(())).unwrap();
        let cut_channel = h[12 * n + 10] - o[12 * n + 10];
        let cut_slope = h[4 * n + 10] - o[4 * n + 10];
        assert!(cut_channel > 10.0 * cut_slope, "{cut_channel} {cut_slope}");
        assert!(o.iter().all(|v| v.is_finite()));
        // the lowest column does not move
        assert_eq!(o[12 * n + n - 1], h[12 * n + n - 1]);
        assert!(incise(g, &h[..3], &sa, &kdt, &dir, 1, |_| Ok(())).is_err());
    }

    #[test]
    fn consts_are_lengths_then_unit_vectors() {
        let c = incise_consts(Grid {
            w: 1,
            h: 1,
            px: 2.0,
        });
        assert_eq!(c.len(), 24);
        assert_eq!(&c[..4], &[2.0; 4]);
        assert_eq!(c[4], (2.0 * std::f64::consts::SQRT_2) as f32);
        assert_eq!(&c[8..10], &[1.0, 0.0]);
        assert_eq!(c[16], (1.0 / std::f64::consts::SQRT_2) as f32);
    }
}
