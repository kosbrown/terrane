//! Layered relaxation on the world pixel grid: a movable layer (sand or snow) on a fixed bed.
//!
//! One step is Jacobi over the 8 neighbours. The flux of an edge is a function of the two cells
//! only and is computed with the same operations from both sides (the receiver gets exactly
//! what the sender gives), so the layer volume is kept up to float rounding, a pixel depends
//! only on its neighbours (one pixel of halo per step) and the result does not depend on the
//! thread count or the tiling.
//!
//! - [`Rule::Talus`]: where the surface `bed + layer` is steeper than `tan` to a neighbour,
//!   `rate` times the excess moves down (layered relaxation at a slope limit).
//! - [`Rule::Diffuse`]: `rate` times the difference of the layer depth moves to the thinner
//!   neighbour (softness: rounds the layer without changing its volume); edges whose bed is
//!   steeper than a limit pass nothing, so steep ground stays bare.
//!
//! A cell gives at most 1/8 of its layer to each neighbour, so the layer never goes negative.

use terrane_core::error::NodeError;
use terrane_core::ops::par;
use terrane_core::region::Region;

/// The relaxation rule of one step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rule {
    /// Slope limit `tan` (rise over run) and the share of the excess moved per step.
    Talus { tan: f32, rate: f32 },
    /// Share of the depth difference moved per step, only across edges whose bed is not
    /// steeper than `tan` (use `f32::INFINITY` for no limit).
    Diffuse { rate: f32, tan: f32 },
}

/// Share of a cell's layer one edge can take at most.
const CAP: f32 = 0.125;
/// Neighbours (dx, dy) and their lengths in pixels.
const N8: [(i32, i32, f32); 8] = [
    (1, 0, 1.0),
    (0, 1, 1.0),
    (-1, 0, 1.0),
    (0, -1, 1.0),
    (1, 1, std::f32::consts::SQRT_2),
    (-1, 1, std::f32::consts::SQRT_2),
    (-1, -1, std::f32::consts::SQRT_2),
    (1, -1, std::f32::consts::SQRT_2),
];
/// Rows per parallel chunk.
const ROW_CHUNK: usize = 16;

/// Flux from cell `i` to cell `j` (negative: from `j` to `i`). `d` is the edge length in
/// metres. Antisymmetric: `flux(j, i) == -flux(i, j)` bit for bit.
#[inline]
pub fn flux(bi: f32, li: f32, bj: f32, lj: f32, d: f32, rule: Rule) -> f32 {
    match rule {
        Rule::Talus { tan, rate } => {
            let dh = (bi + li) - (bj + lj);
            let lim = tan * d;
            if dh > 0.0 {
                let e = dh - lim;
                if e > 0.0 {
                    (rate * e).min(li * CAP)
                } else {
                    0.0
                }
            } else {
                let e = -dh - lim;
                if e > 0.0 {
                    -(rate * e).min(lj * CAP)
                } else {
                    0.0
                }
            }
        }
        Rule::Diffuse { rate, tan } => {
            if (bi - bj).abs() > tan * d {
                return 0.0;
            }
            let dl = li - lj;
            if dl > 0.0 {
                (rate * dl).min(li * CAP)
            } else {
                -(rate * -dl).min(lj * CAP)
            }
        }
    }
}

/// Size of a grid: `w x h` cells of `px` metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// Cells across.
    pub w: usize,
    /// Cells up.
    pub h: usize,
    /// Cell size in metres.
    pub px: f32,
}

impl Grid {
    /// The grid of the pixels of `r`.
    pub fn of(r: &Region) -> Grid {
        Grid {
            w: r.w as usize,
            h: r.h as usize,
            px: r.px as f32,
        }
    }
}

/// `steps` steps of `rule` on `grid`. `bed` is fixed; `layer` (at least
/// 0) is updated. `check` runs before each step (cancel).
pub fn relax(
    grid: Grid,
    bed: &[f32],
    layer: &mut [f32],
    rule: Rule,
    steps: u32,
    check: impl Fn() -> Result<(), NodeError>,
) -> Result<(), NodeError> {
    let Grid { w, h, px } = grid;
    if w == 0 || h == 0 || bed.len() != w * h || layer.len() != w * h {
        return Err(NodeError::Contract(format!(
            "relax: {} bed and {} layer values for {w} x {h}",
            bed.len(),
            layer.len()
        )));
    }
    let lens: [f32; 8] = N8.map(|(_, _, l)| l * px);
    for _ in 0..steps {
        check()?;
        let cur: &[f32] = layer;
        let rows: Vec<Vec<f32>> = par::map_chunks(h, ROW_CHUNK, |rows| {
            let mut out = Vec::with_capacity(rows.len() * w);
            for y in rows {
                for x in 0..w {
                    let i = y * w + x;
                    let (bi, li) = (bed[i], cur[i]);
                    let mut v = li;
                    for (k, (dx, dy, _)) in N8.iter().enumerate() {
                        let (nx, ny) = (x as i64 + *dx as i64, y as i64 + *dy as i64);
                        if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                            continue;
                        }
                        let j = ny as usize * w + nx as usize;
                        v -= flux(bi, li, bed[j], cur[j], lens[k], rule);
                    }
                    out.push(v.max(0.0));
                }
            }
            out
        });
        let mut o = 0;
        for r in rows {
            layer[o..o + r.len()].copy_from_slice(&r);
            o += r.len();
        }
    }
    Ok(())
}

/// Steps of [`Rule::Diffuse`] at `rate` for a softening radius of `radius_px` pixels (the
/// spread of the diffusion grows by about `2 rate` square pixels per step), at most `max`.
pub fn diffuse_steps(radius_px: f64, rate: f32, max: u32) -> u32 {
    if !(radius_px.is_finite() && radius_px > 0.0 && rate > 0.0) {
        return 0;
    }
    let s = (radius_px * radius_px / (2.0 * rate as f64)).round();
    s.min(max as f64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flux_is_antisymmetric() {
        let rules = [
            Rule::Talus {
                tan: 0.7,
                rate: 0.125,
            },
            Rule::Diffuse {
                rate: 0.1,
                tan: f32::INFINITY,
            },
        ];
        for r in rules {
            for (bi, li, bj, lj) in [
                (10.0f32, 3.0f32, 2.0f32, 0.5f32),
                (0.3, 0.0, 9.1, 4.4),
                (1.0, 1.0, 1.0, 1.0),
                (100.0, 0.01, -3.0, 0.0),
            ] {
                let a = flux(bi, li, bj, lj, 1.5, r);
                let b = flux(bj, lj, bi, li, 1.5, r);
                assert_eq!(a, -b, "{r:?}");
                assert!(a <= li * CAP + 1e-9 && -a <= lj * CAP + 1e-9);
            }
        }
    }

    fn pile(n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; n * n];
        l[(n / 2) * n + n / 2] = 50.0;
        (vec![0.0; n * n], l)
    }

    #[test]
    fn talus_relaxes_a_pile_and_keeps_volume() {
        let n = 31;
        let (bed, mut l) = pile(n);
        let rule = Rule::Talus {
            tan: 0.6,
            rate: 0.125,
        };
        relax(
            Grid {
                w: n,
                h: n,
                px: 1.0,
            },
            &bed,
            &mut l,
            rule,
            2000,
            || Ok(()),
        )
        .unwrap();
        let sum: f64 = l.iter().map(|v| *v as f64).sum();
        assert!((sum - 50.0).abs() < 1e-3, "{sum}");
        assert!(l.iter().all(|v| *v >= 0.0));
        let mut steepest = 0.0f32;
        for y in 0..n - 1 {
            for x in 0..n - 1 {
                let a = l[y * n + x];
                steepest = steepest.max((a - l[y * n + x + 1]).abs());
                steepest = steepest.max((a - l[(y + 1) * n + x]).abs());
            }
        }
        assert!(steepest < 0.6 * 1.1, "{steepest}");
    }

    #[test]
    fn diffuse_keeps_volume_and_spreads() {
        let n = 21;
        let (bed, mut l) = pile(n);
        relax(
            Grid {
                w: n,
                h: n,
                px: 1.0,
            },
            &bed,
            &mut l,
            Rule::Diffuse {
                rate: 0.1,
                tan: f32::INFINITY,
            },
            40,
            || Ok(()),
        )
        .unwrap();
        let sum: f64 = l.iter().map(|v| *v as f64).sum();
        assert!((sum - 50.0).abs() < 1e-3, "{sum}");
        assert!(l[(n / 2) * n + n / 2] < 10.0);
        assert!(l[(n / 2) * n + n / 2 + 3] > 0.0);
    }

    #[test]
    fn relax_checks_sizes_and_cancel() {
        let mut l = vec![0.0; 4];
        assert!(
            relax(
                Grid {
                    w: 3,
                    h: 1,
                    px: 1.0
                },
                &[0.0; 3],
                &mut l,
                Rule::Diffuse {
                    rate: 0.1,
                    tan: f32::INFINITY
                },
                1,
                || Ok(())
            )
            .is_err()
        );
        let mut l = vec![1.0; 4];
        let r = relax(
            Grid {
                w: 2,
                h: 2,
                px: 1.0,
            },
            &[0.0; 4],
            &mut l,
            Rule::Diffuse {
                rate: 0.1,
                tan: f32::INFINITY,
            },
            1,
            || Err(NodeError::Cancelled),
        );
        assert!(matches!(r, Err(NodeError::Cancelled)));
        assert_eq!(diffuse_steps(0.0, 0.1, 10), 0);
        assert_eq!(diffuse_steps(2.0, 0.1, 100), 20);
        assert_eq!(diffuse_steps(100.0, 0.1, 100), 100);
    }
}
