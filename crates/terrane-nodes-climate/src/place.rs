//! Where the climate grid lies in the world, and how its cells are brought onto a region.
//!
//! The climate grid is square (Tempestarium maps are square): `n` x `n` cells over the longer
//! side of the world, centred on the world. Row 0 of the grid is the northern row (as in the
//! climate kernel); row 0 of a Terrane field is the southern row (node contract, section 1).
//!
//! The tile phase samples the grid with a cubic B-spline at the world position of each pixel
//! centre. The weights are not negative, so a value never leaves the range of its 16 cells
//! (no overshoot on a rain front), and the surface is smooth across cell edges. Every pixel
//! depends only on its world position, so every tile gets the same bits.

use glam::DVec2;
use terrane_core::field::Field;
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;

/// The square of the climate grid in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Cells along each side.
    pub n: usize,
    /// South-west corner of the square, world metres.
    pub min: DVec2,
    /// Side of the square, metres.
    pub side_m: f64,
}

impl Placement {
    /// The grid of `n` cells across the longer side of `world`, centred on it.
    pub fn new(world: &WorldInfo, n: usize) -> Self {
        let size = world.rect.size();
        let side_m = size.x.max(size.y);
        let centre = world.rect.center();
        Placement {
            n,
            min: centre - DVec2::splat(side_m / 2.0),
            side_m,
        }
    }

    /// Cell size, metres.
    pub fn cell_m(&self) -> f64 {
        self.side_m / self.n as f64
    }

    /// Width of the square in km (the map width the climate model reads).
    pub fn width_km(&self) -> f64 {
        self.side_m / 1000.0
    }

    /// World position of the centre of cell (`col` from the west, `row` from the north).
    pub fn cell_centre(&self, col: usize, row: usize) -> DVec2 {
        let c = self.cell_m();
        DVec2::new(
            self.min.x + (col as f64 + 0.5) * c,
            self.min.y + self.side_m - (row as f64 + 0.5) * c,
        )
    }

    /// Grid position of world point `p`: column and row with cell centres on whole numbers.
    pub fn grid_xy(&self, p: DVec2) -> (f64, f64) {
        let c = self.cell_m();
        (
            (p.x - self.min.x) / c - 0.5,
            (self.min.y + self.side_m - p.y) / c - 0.5,
        )
    }
}

/// Cubic B-spline weights of the taps at offsets -1, 0, 1, 2 for fraction `t` in `[0, 1)`.
#[inline]
fn bspline(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        (1.0 - t) * (1.0 - t) * (1.0 - t) / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    ]
}

/// The four taps (edge-clamped cell indices) and their weights around grid position `g`.
#[inline]
fn taps(g: f64, n: usize) -> ([usize; 4], [f64; 4]) {
    let i = g.floor();
    let w = bspline(g - i);
    let last = n as i64 - 1;
    let at = |k: i64| (i as i64 + k).clamp(0, last) as usize;
    ([at(-1), at(0), at(1), at(2)], w)
}

/// Taps of every pixel column and row of a region (pixel centres from the world pixel grid,
/// so the same pixel gets the same taps in every tile).
pub struct RegionTaps {
    cols: Vec<([usize; 4], [f64; 4])>,
    rows: Vec<([usize; 4], [f64; 4])>,
    n: usize,
}

impl RegionTaps {
    /// The taps of region `r` on the grid of `pl`.
    pub fn new(pl: &Placement, r: &Region) -> Self {
        let [ix, iy] = r.world_px();
        let centre = |i: i64| (i as f64 + 0.5) * r.px;
        let cols = (0..r.w as i64)
            .map(|x| {
                let (gx, _) = pl.grid_xy(DVec2::new(centre(ix + x), 0.0));
                taps(gx, pl.n)
            })
            .collect();
        let rows = (0..r.h as i64)
            .map(|y| {
                let (_, gy) = pl.grid_xy(DVec2::new(0.0, centre(iy + y)));
                taps(gy, pl.n)
            })
            .collect();
        RegionTaps {
            cols,
            rows,
            n: pl.n,
        }
    }

    /// The smooth value of `cells` (`n` x `n`, row 0 north) at pixel `(x, y)` of the region.
    #[inline]
    pub fn sample(&self, cells: &[f32], x: usize, y: usize) -> f32 {
        let (ci, cw) = &self.cols[x];
        let (ri, rw) = &self.rows[y];
        let mut sum = 0.0f64;
        for (r, wr) in ri.iter().zip(rw) {
            let row = &cells[r * self.n..(r + 1) * self.n];
            let mut s = 0.0f64;
            for (c, wc) in ci.iter().zip(cw) {
                s += f64::from(row[*c]) * wc;
            }
            sum += s * wr;
        }
        sum as f32
    }
}

/// Bilinear value of channel 0 of `f` at world point `p` (edge-clamped).
pub fn bilinear(f: &Field, p: DVec2) -> f32 {
    let r = &f.region;
    let fx = (p.x - r.origin.x) / r.px - 0.5;
    let fy = (p.y - r.origin.y) / r.px - 0.5;
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let at = |x: f64, y: f64| f64::from(f.get_clamped(x as i64, y as i64, 0));
    let top = at(x0, y0) * (1.0 - tx) + at(x0 + 1.0, y0) * tx;
    let bottom = at(x0, y0 + 1.0) * (1.0 - tx) + at(x0 + 1.0, y0 + 1.0) * tx;
    (top * (1.0 - ty) + bottom * ty) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;
    use terrane_core::field::FieldKind;
    use terrane_core::region::DRect;

    fn world(w: f64, h: f64) -> WorldInfo {
        WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::new(w, h)),
            ..WorldInfo::default()
        }
    }

    #[test]
    fn placement_is_a_centred_square_with_row_0_north() {
        let pl = Placement::new(&world(200_000.0, 100_000.0), 100);
        assert_eq!(pl.side_m, 200_000.0);
        assert_eq!(pl.min, DVec2::new(0.0, -50_000.0));
        assert_eq!(pl.cell_m(), 2000.0);
        assert_eq!(pl.width_km(), 200.0);
        // north-west cell
        assert_eq!(pl.cell_centre(0, 0), DVec2::new(1000.0, 149_000.0));
        let (gx, gy) = pl.grid_xy(pl.cell_centre(7, 42));
        assert!((gx - 7.0).abs() < 1e-9 && (gy - 42.0).abs() < 1e-9);
    }

    #[test]
    fn bspline_weights_sum_to_one_and_are_not_negative() {
        for t in [0.0, 0.25, 0.5, 0.999] {
            let w = bspline(t);
            assert!((w.iter().sum::<f64>() - 1.0).abs() < 1e-12);
            assert!(w.iter().all(|v| *v >= 0.0));
        }
    }

    #[test]
    fn sampling_keeps_a_constant_and_does_not_overshoot() {
        let pl = Placement::new(&world(1000.0, 1000.0), 10);
        let r = Region::on_grid(10.0, 0, 0, 100, 100);
        let t = RegionTaps::new(&pl, &r);
        let flat = vec![3.5f32; 100];
        assert!((t.sample(&flat, 17, 63) - 3.5).abs() < 1e-6);
        // a step from 0 to 1 stays inside 0..1
        let step: Vec<f32> = (0..100)
            .map(|i| if i % 10 < 5 { 0.0 } else { 1.0 })
            .collect();
        for x in 0..100 {
            let v = t.sample(&step, x, 50);
            assert!((0.0..=1.0).contains(&v), "{v}");
        }
        // row 0 of the grid is north: a grid with 1 in its first row is high at the top of
        // the region (the last field row)
        let north: Vec<f32> = (0..100).map(|i| if i < 10 { 1.0 } else { 0.0 }).collect();
        assert!(t.sample(&north, 50, 99) > 0.5);
        assert!(t.sample(&north, 50, 0) < 1e-6);
    }

    #[test]
    fn a_pixel_has_the_same_taps_in_every_tile() {
        let pl = Placement::new(&world(1000.0, 1000.0), 10);
        let whole = Region::on_grid(5.0, 3, 5, 120, 90);
        let tile = Region::on_grid(5.0, 43, 25, 40, 30);
        let cells: Vec<f32> = (0..100).map(|i| (i * 37 % 11) as f32).collect();
        let (a, b) = (RegionTaps::new(&pl, &whole), RegionTaps::new(&pl, &tile));
        for y in 0..30 {
            for x in 0..40 {
                let va = a.sample(&cells, x + 40, y + 20);
                assert_eq!(va.to_bits(), b.sample(&cells, x, y).to_bits());
            }
        }
    }

    #[test]
    fn bilinear_reads_pixel_centres_exactly() {
        let r = Region::on_grid(2.0, 0, 0, 4, 4);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| (x + 10 * y) as f32);
        assert_eq!(bilinear(&f, DVec2::new(3.0, 5.0)), 21.0);
        assert_eq!(bilinear(&f, DVec2::new(4.0, 5.0)), 21.5);
        // outside: clamped
        assert_eq!(bilinear(&f, DVec2::new(-50.0, 1.0)), 0.0);
    }
}
