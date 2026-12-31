//! Places with a least distance between them: the best first.

use crate::land::Land;
use glam::DVec2;

/// A cell of S that can be a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub cell: u32,
    /// Higher is better. Whole numbers, so that small float differences make no other map.
    pub rank: u32,
    /// Decides between equal ranks: the lower one wins, then the lower cell.
    pub tie: u32,
}

/// The best of `candidates`, at most `most`, with `spacing` m or more between all of them and
/// from `taken`.
pub fn spaced(
    land: &Land,
    mut candidates: Vec<Candidate>,
    taken: &[DVec2],
    spacing: f64,
    most: usize,
) -> Vec<Candidate> {
    candidates.sort_unstable_by_key(|c| (std::cmp::Reverse(c.rank), c.tie, c.cell));
    let mut near = Buckets::new(land, spacing);
    for p in taken {
        near.add(*p);
    }
    let mut out = Vec::new();
    for c in candidates {
        if out.len() == most {
            break;
        }
        let p = land.center(c.cell as usize);
        if near.is_free(p) {
            near.add(p);
            out.push(c);
        }
    }
    out
}

/// Points in squares of the size of the spacing: only the 9 squares around a point count.
struct Buckets {
    origin: DVec2,
    size: f64,
    w: i64,
    h: i64,
    points: Vec<Vec<DVec2>>,
}

impl Buckets {
    fn new(land: &Land, spacing: f64) -> Self {
        let size = spacing.max(land.px);
        let count = |cells: u32| (f64::from(cells) * land.px / size) as i64 + 1;
        let (w, h) = (count(land.region.w), count(land.region.h));
        Self {
            origin: land.region.origin,
            size,
            w,
            h,
            points: vec![Vec::new(); (w * h) as usize],
        }
    }

    fn square(&self, p: DVec2) -> (i64, i64) {
        let q = ((p - self.origin) / self.size).floor();
        (
            (q.x as i64).clamp(0, self.w - 1),
            (q.y as i64).clamp(0, self.h - 1),
        )
    }

    fn add(&mut self, p: DVec2) {
        let (x, y) = self.square(p);
        self.points[(y * self.w + x) as usize].push(p);
    }

    fn is_free(&self, p: DVec2) -> bool {
        let (x, y) = self.square(p);
        let near = |v: i64, n: i64| (v - 1).max(0)..=(v + 1).min(n - 1);
        near(y, self.h).all(|y| {
            near(x, self.w).all(|x| {
                let points = &self.points[(y * self.w + x) as usize];
                points.iter().all(|o| o.distance(p) >= self.size)
            })
        })
    }
}
