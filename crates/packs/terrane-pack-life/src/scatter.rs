//! Block-wise use of the shared hash-grid Poisson scatter (`terrane_core::ops::scatter`).
//!
//! The scatter of a box is cut into square blocks of [`BLOCK_CELLS`] cells; each block is one
//! call of `scatter_grid` (which reads its own `5 r` halo), and the cancel flag is checked
//! between blocks. A point belongs to exactly one block and its state never depends on the
//! block (E3: the halo makes every window decide the same way), so the points of a box are the
//! same whatever box, block or tile they are computed in.
//!
//! Boxes are on a 1 m integer grid in world metres (`[x0, x1) x [y0, y1)`), so the set of a box
//! never depends on the pixel size of a request.

use crate::common::Cancel;
use terrane_core::error::NodeError;
use terrane_core::noise::value::{Grid, WPos};
use terrane_core::ops::scatter::{ScatterCfg, ScatterPoint, scatter_grid};
use terrane_core::region::DRect;

/// Side of a scatter block in cells (the cancel flag is checked once per block).
pub const BLOCK_CELLS: f64 = 96.0;

/// The most scatter cells (area / r^2) the whole-world `points` output may cover. Larger
/// worlds (or smaller spacings) give an empty point set with a notice.
pub const MAX_WORLD_CELLS: f64 = (1u64 << 20) as f64;

/// The largest value of the setting Spacing, metres.
pub const MAX_SPACING_M: f64 = 500.0;

/// The most scatter cells one request's stamping may cover.
pub const MAX_REQUEST_CELLS: f64 = (1u64 << 25) as f64;

/// One metre in Q32.32.
const Q: u64 = 1 << 32;

/// A box on the 1 m world grid: `[x0, x1) x [y0, y1)` metres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MBox {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
}

impl MBox {
    /// The smallest 1 m box holding `r`.
    pub fn around(r: &DRect) -> Self {
        Self {
            x0: r.min.x.floor() as i64,
            y0: r.min.y.floor() as i64,
            x1: (r.max.x.ceil() as i64).max(r.min.x.floor() as i64 + 1),
            y1: (r.max.y.ceil() as i64).max(r.min.y.floor() as i64 + 1),
        }
    }

    /// The number of scatter cells of radius `r_m` in the box.
    pub fn cells(&self, r_m: f64) -> f64 {
        let w = (self.x1 - self.x0) as f64 / r_m;
        let h = (self.y1 - self.y0) as f64 / r_m;
        w.max(1.0) * h.max(1.0)
    }

    /// The notice when the points of the box are too many at every `spacing` like this one: the
    /// smallest Spacing in whole metres that works. `None` when the points fit.
    pub fn too_many(&self, things: &str, spacing: f64) -> Option<String> {
        if self.cells(spacing) <= MAX_WORLD_CELLS {
            return None;
        }
        let area = self.cells(1.0);
        let mut enough = (area / MAX_WORLD_CELLS).sqrt().ceil();
        // rounding must not give a value that is a little too small
        while self.cells(enough) > MAX_WORLD_CELLS {
            enough += 1.0;
        }
        Some(if enough <= MAX_SPACING_M {
            format!(
                "Points: too many {things} for this world. Set Spacing to {enough:.0} m or more."
            )
        } else {
            format!("Points: this world is too large for {things} as points.")
        })
    }

    /// True if world point `p` (Q32.32) lies in the box.
    pub fn contains(&self, p: WPos) -> bool {
        let q = Q as i128;
        let (x, y) = (p.x as i128, p.y as i128);
        x >= self.x0 as i128 * q
            && x < self.x1 as i128 * q
            && y >= self.y0 as i128 * q
            && y < self.y1 as i128 * q
    }
}

/// The accepted points of `cfg` in box `b` with the density `keep`, block by block in row
/// order (blocks from the south, west to east; inside a block by cell row, column, slot).
pub fn scatter_box(
    cfg: &ScatterCfg,
    b: MBox,
    keep: impl Fn(WPos) -> f32 + Sync,
    cancel: &Cancel,
) -> Result<Vec<ScatterPoint>, NodeError> {
    let bm = ((BLOCK_CELLS * cfg.radius_m()).ceil() as i64).max(1);
    let mut out = Vec::new();
    let mut y = b.y0;
    while y < b.y1 {
        let h = (b.y1 - y).min(bm);
        let mut x = b.x0;
        while x < b.x1 {
            cancel.check()?;
            let w = (b.x1 - x).min(bm);
            let g = Grid::new(x, y, w as u32, h as u32, Q)?;
            out.extend(scatter_grid(cfg, &g, &keep)?);
            x += w;
        }
        y += h;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;
    use terrane_core::ops::scatter::scatter;
    use terrane_core::region::Region;

    /// The notice names a spacing that works, and the next smaller one does not.
    #[test]
    fn the_notice_names_the_smallest_spacing_that_fits() {
        for side in [3000.0, 16384.0, 20000.0, 100_000.0] {
            let b = MBox::around(&DRect::new(DVec2::ZERO, DVec2::splat(side)));
            let text = b.too_many("plants", 0.5).expect("too many");
            let value = text
                .split("Spacing to ")
                .nth(1)
                .and_then(|t| t.split(' ').next());
            let value: f64 = value.and_then(|v| v.parse().ok()).expect("a value");
            assert_eq!(b.too_many("plants", value), None, "{side}: {text}");
            assert!(b.too_many("plants", value - 1.0).is_some() || value == 1.0);
        }
        let world = MBox::around(&DRect::new(DVec2::ZERO, DVec2::splat(16384.0)));
        assert_eq!(
            world.too_many("plants", 8.0).as_deref(),
            Some("Points: too many plants for this world. Set Spacing to 16 m or more.")
        );
        let huge = MBox::around(&DRect::new(DVec2::ZERO, DVec2::splat(1e6)));
        assert_eq!(
            huge.too_many("rocks", 500.0).as_deref(),
            Some("Points: this world is too large for rocks as points.")
        );
    }

    fn keep(w: WPos) -> f32 {
        // a smooth density in 0..1
        let x = w.x as f64 / Q as f64;
        let y = w.y as f64 / Q as f64;
        (0.5 + 0.5 * terrane_core::ops::fmath::sin64(x * 0.05 + y * 0.03)) as f32
    }

    #[test]
    fn blocks_give_the_points_of_one_scatter() {
        let cfg = ScatterCfg::new(7, 3, 1.5, 4).unwrap();
        let b = MBox {
            x0: -40,
            y0: 13,
            x1: 300,
            y1: 290,
        };
        let mut a = scatter_box(&cfg, b, keep, &Cancel::default()).unwrap();
        let r = Region::on_grid(1.0, b.x0, b.y0, (b.x1 - b.x0) as u32, (b.y1 - b.y0) as u32);
        let mut w = scatter(&cfg, &r, keep).unwrap();
        assert!(a.len() > 1000, "{}", a.len());
        a.sort_by_key(|p| (p.cell[1], p.cell[0], p.slot));
        w.sort_by_key(|p| (p.cell[1], p.cell[0], p.slot));
        assert_eq!(a, w);
        assert!(a.iter().all(|p| b.contains(p.pos)));
    }

    #[test]
    fn sub_boxes_are_subsets() {
        let cfg = ScatterCfg::new(1, 2, 2.0, 3).unwrap();
        let big = MBox::around(&DRect::new(DVec2::new(0.0, 0.0), DVec2::new(400.0, 300.0)));
        let all = scatter_box(&cfg, big, keep, &Cancel::default()).unwrap();
        let small = MBox {
            x0: 117,
            y0: 51,
            x1: 233,
            y1: 199,
        };
        let part = scatter_box(&cfg, small, keep, &Cancel::default()).unwrap();
        let want: Vec<_> = all.iter().filter(|p| small.contains(p.pos)).collect();
        assert_eq!(part.len(), want.len());
        for p in &part {
            assert!(all.contains(p));
        }
    }

    #[test]
    fn cancel_stops_between_blocks() {
        let cfg = ScatterCfg::new(1, 2, 2.0, 3).unwrap();
        let c = Cancel(Some(std::sync::Arc::new(
            std::sync::atomic::AtomicBool::new(true),
        )));
        let b = MBox {
            x0: 0,
            y0: 0,
            x1: 10,
            y1: 10,
        };
        assert!(matches!(
            scatter_box(&cfg, b, keep, &c),
            Err(NodeError::Cancelled)
        ));
    }

    #[test]
    fn boxes_and_cells() {
        let b = MBox::around(&DRect::new(DVec2::new(-0.5, 2.2), DVec2::new(10.1, 2.3)));
        assert_eq!(
            b,
            MBox {
                x0: -1,
                y0: 2,
                x1: 11,
                y1: 3
            }
        );
        assert_eq!(b.cells(1.0), 12.0);
        assert!(b.contains(WPos::new(0, 2 << 32)));
        assert!(!b.contains(WPos::new(11 << 32, 2 << 32)));
    }
}
