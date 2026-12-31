//! The water of the boats, looked at more closely than the cells of the search grid: a strip of
//! land can be thinner than a cell, and a boat must not cross it.
//!
//! - The **spot** of a cell is a point on its largest piece of water. The routes go from spot to
//!   spot.
//! - Two cells side by side are **joined** when their largest pieces touch each other inside the
//!   two cells.

use super::{SearchGrid, chain_curve};
use glam::DVec2;
use terrane_core::field::Field;
use terrane_core::paths::PathCurve;

/// A pixel with more water than this is water. In a narrow river each wet pixel counts.
const WET: f32 = 0.5;
/// A line is looked at in steps of this many pixels.
const STEP: f64 = 0.5;
/// A piece of a curve is looked at as so many lines.
const CURVE_STEPS: i32 = 16;
const RIGHT: u8 = 1;
const UP: u8 = 2;

/// The water of the boats, in the pixels of the input.
#[derive(Clone, Debug)]
pub(super) struct FineWater {
    mask: Field,
    /// Cells of a river, where each wet pixel is water.
    narrow: Vec<bool>,
    /// The joined sides of each cell: [`RIGHT`] and [`UP`].
    joined: Vec<u8>,
    spots: Vec<DVec2>,
}

/// Pixels `x0..x1` and `y0..y1`.
#[derive(Clone, Copy)]
struct Block {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

impl Block {
    fn and(self, o: Self) -> Self {
        Self {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    fn pixels(self) -> impl Iterator<Item = (i64, i64)> {
        (self.y0..self.y1).flat_map(move |y| (self.x0..self.x1).map(move |x| (x, y)))
    }

    fn index(self, x: i64, y: i64) -> usize {
        ((y - self.y0) * (self.x1 - self.x0) + x - self.x0) as usize
    }

    fn len(self) -> usize {
        ((self.x1 - self.x0).max(0) * (self.y1 - self.y0).max(0)) as usize
    }

    fn contains(self, x: i64, y: i64) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

impl FineWater {
    /// `open`: the cells for boats; `narrow`: those that are a river.
    pub fn new(grid: &SearchGrid, mask: &Field, open: &[bool], narrow: Vec<bool>) -> Self {
        let mut out = Self {
            mask: mask.clone(),
            narrow,
            joined: vec![0; open.len()],
            spots: (0..open.len()).map(|c| grid.center(c)).collect(),
        };
        // one pixel of the largest piece of water of each cell
        let mut piece = vec![None; open.len()];
        for cell in (0..open.len()).filter(|c| open[*c]) {
            let block = out.block(grid, cell);
            let Some(pixels) = out.largest_piece(block, out.narrow[cell]) else {
                continue;
            };
            let center = grid.center(cell);
            let far = |p: &(i64, i64)| out.pixel(*p).distance_squared(center);
            let near = pixels.into_iter().min_by(|a, b| {
                let far = far(a).total_cmp(&far(b));
                far.then((a.1, a.0).cmp(&(b.1, b.0)))
            });
            if let Some(near) = near {
                out.spots[cell] = out.pixel(near);
                piece[cell] = Some(near);
            }
        }
        for cell in (0..open.len()).filter(|c| open[*c]) {
            let (x, y) = grid.xy(cell);
            for (side, next) in [(RIGHT, (x + 1, y)), (UP, (x, y + 1))] {
                let next = grid.cell_at(next.0, next.1).filter(|n| open[*n]);
                let Some(next) = next else { continue };
                let touch = match (piece[cell], piece[next]) {
                    (Some(a), Some(b)) => {
                        let both = out.block(grid, cell).and(out.block(grid, next));
                        let river = out.narrow[cell] || out.narrow[next];
                        out.fill(both, a, river, &mut vec![false; both.len()])
                            .contains(&b)
                    }
                    // cells smaller than a pixel, or a river that passes at the corner
                    _ => true,
                };
                if touch {
                    out.joined[cell] |= side;
                }
            }
        }
        out
    }

    /// The point on the water of a cell.
    pub fn spot(&self, cell: usize) -> DVec2 {
        self.spots[cell]
    }

    /// A boat can go from `cell` to the next cell in the direction `(dx, dy)`: straight, or
    /// round one of the two corners.
    pub fn is_joined(&self, grid: &SearchGrid, cell: usize, (dx, dy): (i64, i64)) -> bool {
        let straight = |cell: usize, (dx, dy): (i64, i64)| {
            let (x, y) = grid.xy(cell);
            let low = grid.cell_at(x + dx.min(0), y + dy.min(0));
            let side = if dx != 0 { RIGHT } else { UP };
            low.is_some_and(|c| self.joined[c] & side != 0)
        };
        if dx == 0 || dy == 0 {
            return straight(cell, (dx, dy));
        }
        let (x, y) = grid.xy(cell);
        let over = |a: (i64, i64), b: (i64, i64)| {
            straight(cell, a)
                && grid
                    .cell_at(x + a.0, y + a.1)
                    .is_some_and(|c| straight(c, b))
        };
        over((dx, 0), (0, dy)) || over((0, dy), (dx, 0))
    }

    /// No land on the straight line from `a` to `b`.
    pub fn is_clear(&self, grid: &SearchGrid, a: DVec2, b: DVec2) -> bool {
        let steps = (a.distance(b) / (STEP * self.mask.region.px))
            .ceil()
            .max(1.0);
        (0..=steps as i64).all(|k| {
            let p = a.lerp(b, k as f64 / steps);
            let [ix, iy] = self.mask.region.world_px();
            let q = (p / self.mask.region.px).floor();
            let (w, h) = (self.width(), self.height());
            let x = (q.x as i64 - ix).clamp(0, w - 1);
            let y = (q.y as i64 - iy).clamp(0, h - 1);
            self.is_wet((x, y), self.narrow[grid.cell_of(p)])
        })
    }

    /// A smooth curve can cut a sharp corner of the land. Then the curve goes through all of its
    /// `points`, and a piece that still touches land is straight.
    pub fn off_land(&self, grid: &SearchGrid, curve: PathCurve, points: &[DVec2]) -> PathCurve {
        let bad = |curve: &PathCurve, i: usize| {
            let (a, d) = (&curve.knots[i], &curve.knots[i + 1]);
            let (b, c) = (a.pos + a.handle_out, d.pos + d.handle_in);
            let at = |k: i32| {
                let t = f64::from(k) / f64::from(CURVE_STEPS);
                let (ab, bc, cd) = (a.pos.lerp(b, t), b.lerp(c, t), c.lerp(d.pos, t));
                ab.lerp(bc, t).lerp(bc.lerp(cd, t), t)
            };
            (0..CURVE_STEPS).any(|k| !self.is_clear(grid, at(k), at(k + 1)))
        };
        let pieces = |curve: &PathCurve| 0..curve.knots.len().saturating_sub(1);
        if !pieces(&curve).any(|i| bad(&curve, i)) {
            return curve;
        }
        let mut curve = chain_curve(points, curve.closed, 0.0);
        for i in pieces(&curve) {
            let straight = self.is_clear(grid, curve.knots[i].pos, curve.knots[i + 1].pos);
            if straight && bad(&curve, i) {
                curve.knots[i].handle_out = DVec2::ZERO;
                curve.knots[i + 1].handle_in = DVec2::ZERO;
            }
        }
        curve
    }

    fn width(&self) -> i64 {
        i64::from(self.mask.region.w)
    }

    fn height(&self) -> i64 {
        i64::from(self.mask.region.h)
    }

    fn is_wet(&self, (x, y): (i64, i64), river: bool) -> bool {
        let v = self.mask.data()[(y * self.width() + x) as usize];
        v > if river { 0.0 } else { WET }
    }

    fn pixel(&self, (x, y): (i64, i64)) -> DVec2 {
        self.mask.region.pixel_center(x, y)
    }

    /// The pixels with their middle in the cell.
    fn block(&self, grid: &SearchGrid, cell: usize) -> Block {
        let r = self.mask.region;
        let [ix, iy] = r.world_px();
        let half = DVec2::splat(0.5 * grid.region.px);
        let center = grid.center(cell);
        let first = |v: f64, i: i64, n: i64| ((v / r.px - 0.5).ceil() as i64 - i).clamp(0, n);
        let (low, high) = (center - half, center + half);
        let (w, h) = (self.width(), self.height());
        Block {
            x0: first(low.x, ix, w),
            y0: first(low.y, iy, h),
            x1: first(high.x, ix, w),
            y1: first(high.y, iy, h),
        }
    }

    /// The pixels of the largest piece of water in `block`; of equal ones the first.
    fn largest_piece(&self, block: Block, river: bool) -> Option<Vec<(i64, i64)>> {
        let mut seen = vec![false; block.len()];
        let mut best: Option<Vec<(i64, i64)>> = None;
        for (x, y) in block.pixels() {
            if !seen[block.index(x, y)] && self.is_wet((x, y), river) {
                let piece = self.fill(block, (x, y), river, &mut seen);
                if best.as_ref().is_none_or(|b| piece.len() > b.len()) {
                    best = Some(piece);
                }
            }
        }
        best
    }

    /// The water in `block` that hangs together with the pixel `start`. The pixels of a river
    /// also hang together over their corners.
    fn fill(
        &self,
        block: Block,
        start: (i64, i64),
        river: bool,
        seen: &mut [bool],
    ) -> Vec<(i64, i64)> {
        const NEXT: [(i64, i64); 8] = [
            (1, 0),
            (-1, 0),
            (0, 1),
            (0, -1),
            (1, 1),
            (1, -1),
            (-1, 1),
            (-1, -1),
        ];
        let ways = if river { 8 } else { 4 };
        let mut piece = vec![start];
        seen[block.index(start.0, start.1)] = true;
        let mut at = 0;
        while at < piece.len() {
            let (x, y) = piece[at];
            at += 1;
            for (dx, dy) in &NEXT[..ways] {
                let next = (x + dx, y + dy);
                if block.contains(next.0, next.1)
                    && !seen[block.index(next.0, next.1)]
                    && self.is_wet(next, river)
                {
                    seen[block.index(next.0, next.1)] = true;
                    piece.push(next);
                }
            }
        }
        piece
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::SIMPLIFY_CELLS;
    use terrane_core::field::FieldKind;
    use terrane_core::world::WorldInfo;

    #[test]
    fn a_curve_does_not_cut_a_corner_of_the_land() {
        let world = WorldInfo::default();
        let grid = SearchGrid::new(&world, None, 256);
        let r = world.grid_region(1024);
        // land inside the bend of a way along its two sides
        let land = |p: DVec2| p.x < 7990.0 && p.y > 8010.0;
        let mask = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            f32::from(!land(r.pixel_center(i64::from(x), i64::from(y))))
        });
        let open = vec![true; grid.len()];
        let fine = FineWater::new(&grid, &mask, &open, vec![false; grid.len()]);
        let points: Vec<DVec2> = (0..=20)
            .map(|k| match k {
                0..=10 => DVec2::new(7360.0 + 64.0 * f64::from(k), 8000.0),
                _ => DVec2::new(8000.0, 8000.0 + 64.0 * f64::from(k - 10)),
            })
            .collect();
        let on_land = |c: &PathCurve| {
            c.knots.windows(2).any(|k| {
                let (b, c) = (k[0].pos + k[0].handle_out, k[1].pos + k[1].handle_in);
                (0..=16).any(|t| {
                    let t = f64::from(t) / 16.0;
                    let (ab, bc, cd) = (k[0].pos.lerp(b, t), b.lerp(c, t), c.lerp(k[1].pos, t));
                    land(ab.lerp(bc, t).lerp(bc.lerp(cd, t), t))
                })
            })
        };
        // a rough curve that goes over the corner
        let rough = chain_curve(&[points[0], points[20]], false, SIMPLIFY_CELLS);
        assert!(on_land(&rough));
        let good = fine.off_land(&grid, rough, &points);
        assert!(!on_land(&good));
        assert_eq!(good.knots[0].pos, points[0]);
        assert_eq!(good.knots[good.knots.len() - 1].pos, points[20]);
    }
}
