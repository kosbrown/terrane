//! Guided incision of the tile phase: stream power with a frozen discharge (plan 3.11 (b)).
//!
//! The drainage area `A` and the flow direction come from the simulation state at S, sampled
//! on the world lattice. Every Jacobi step lowers a cell toward its receiver at this
//! resolution: the lower neighbour with the best `slope * (1 + dot(flow, direction) / 2)`, so
//! the cut follows the drainage of the solve. The cut is `kdt * sqrt(A) * slope`, at most half
//! the drop to the receiver (no new pits). Reads a 1-pixel ring per step; rows run in bands of
//! `ops::par`, so the bits do not depend on the thread count.

use crate::common::{D8, D8_LEN};
use crate::talus::Grid;
use terrane_core::error::NodeError;
use terrane_core::ops::par;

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
    let mut unit = [[0.0f32; 2]; 8];
    for k in 0..8 {
        unit[k] = [
            (D8[k].0 as f64 / D8_LEN[k]) as f32,
            (D8[k].1 as f64 / D8_LEN[k]) as f32,
        ];
    }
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
