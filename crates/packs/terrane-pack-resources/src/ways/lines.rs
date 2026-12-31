//! The lines of the picture of Natural Ways: chains of work cells that many walks use. They are
//! only for the eye; Road Network makes the roads.

use crate::land::WorkGrid;
use crate::look::{Rgb, Water, WaterView, mix, rgb};
use glam::DVec2;
use terrane_core::region::Region;

/// The color of ground with easy walking, and of the lines from the weakest to the strongest one.
pub const EASY_GROUND: [u8; 3] = [185, 211, 190];
const WEAK: [u8; 3] = [120, 160, 140];
pub const STRONG: [u8; 3] = [0, 70, 75];

/// The shares of the used cells that have fewer walks than the weakest line and than the
/// strongest one.
const WEAKEST_AT: f64 = 0.8;
const STRONGEST_AT: f64 = 0.985;
/// Half the width of the weakest line, and what the strongest one has more, in shares of the side
/// of the world.
const HALF_WIDTH: (f64, f64) = (1.0 / 1600.0, 2.5 / 1600.0);
/// Connected lines with fewer cells than this are left out.
const FEWEST_CELLS: u32 = 8;
/// How often each cell of a chain moves to the middle of its neighbors.
const ROUND_PASSES: usize = 6;

/// A straight piece of a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WayLine {
    pub a: DVec2,
    pub b: DVec2,
    /// 0 is the weakest line and 1 the strongest one.
    pub strength: f32,
}

/// The lines of the cells with these uses, the strongest ones last.
pub fn lines(g: &WorkGrid, half_uses: &[u32]) -> Vec<WayLine> {
    let mut used: Vec<u32> = half_uses.iter().copied().filter(|u| *u > 0).collect();
    if used.is_empty() {
        return Vec::new();
    }
    used.sort_unstable();
    let at = |share: f64| used[((used.len() - 1) as f64 * share) as usize];
    let (low, top) = (at(WEAKEST_AT), at(STRONGEST_AT));
    let (w, h) = (i64::from(g.w), i64::from(g.h));
    let uses = |x: i64, y: i64| half_uses[(y * w + x) as usize];
    // pairs of neighbors; a diagonal only where no cell beside it makes the same connection
    let mut pairs: Vec<(u32, usize, usize)> = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let here = uses(x, y);
            if here < low {
                continue;
            }
            for (dx, dy) in [(1, 0), (0, 1), (1, 1), (-1, 1)] {
                let (a, b) = (x + dx, y + dy);
                if a < 0 || a >= w || b >= h || uses(a, b) < low {
                    continue;
                }
                let both = here.min(uses(a, b));
                if dx != 0 && dy != 0 && uses(a, y).max(uses(x, b)) >= both {
                    continue;
                }
                pairs.push((both, (y * w + x) as usize, (b * w + a) as usize));
            }
        }
    }
    without_short_ones(g.len(), &mut pairs);
    let pos = rounded(g, &pairs);
    // equal ones keep the order of the cells
    pairs.sort_by_key(|p| p.0);
    let range = f64::from(top.saturating_sub(low).max(1));
    pairs
        .iter()
        .map(|&(uses, a, b)| WayLine {
            a: pos[a],
            b: pos[b],
            strength: (f64::from(uses - low) / range).min(1.0) as f32,
        })
        .collect()
}

/// Leaves out the pairs whose connected cells are fewer than [`FEWEST_CELLS`].
fn without_short_ones(cells: usize, pairs: &mut Vec<(u32, usize, usize)>) {
    fn first(group: &mut [usize], mut i: usize) -> usize {
        while group[i] != i {
            group[i] = group[group[i]];
            i = group[i];
        }
        i
    }
    let mut group: Vec<usize> = (0..cells).collect();
    let mut size = vec![1u32; cells];
    for &(_, a, b) in pairs.iter() {
        let (a, b) = (first(&mut group, a), first(&mut group, b));
        if a != b {
            let (low, high) = (a.min(b), a.max(b));
            group[high] = low;
            size[low] += size[high];
        }
    }
    pairs.retain(|p| size[first(&mut group, p.1)] >= FEWEST_CELLS);
}

/// The middles of the cells; inside a chain they move towards the middle of both neighbors, so
/// the corners of the grid get round.
fn rounded(g: &WorkGrid, pairs: &[(u32, usize, usize)]) -> Vec<DVec2> {
    let mut pos: Vec<DVec2> = (0..g.len())
        .map(|i| {
            let (x, y) = (i % g.w as usize, i / g.w as usize);
            g.region.pixel_center(x as i64, y as i64)
        })
        .collect();
    let mut near: Vec<(u32, [usize; 2])> = vec![(0, [0; 2]); g.len()];
    for &(_, a, b) in pairs {
        for (i, other) in [(a, b), (b, a)] {
            let (n, list) = &mut near[i];
            if let Some(o) = list.get_mut(*n as usize) {
                *o = other;
            }
            *n += 1;
        }
    }
    for _ in 0..ROUND_PASSES {
        let before = pos.clone();
        for (p, (n, [a, b])) in pos.iter_mut().zip(&near) {
            if *n == 2 {
                *p = 0.5 * *p + 0.25 * (before[*a] + before[*b]);
            }
        }
    }
    pos
}

/// Draws the lines. They cross streams, but the sea and lakes keep their color. `side` is the
/// side of the world in meters.
pub fn draw(picture: &mut [Rgb], r: Region, lines: &[WayLine], water: &WaterView, side: f64) {
    let (weak, strong) = (rgb(WEAK), rgb(STRONG));
    let w = i64::from(r.w);
    for l in lines {
        let half = side * (HALF_WIDTH.0 + HALF_WIDTH.1 * f64::from(l.strength));
        let lo = ((l.a.min(l.b) - half - r.origin) / r.px).floor() - 1.0;
        let hi = ((l.a.max(l.b) + half - r.origin) / r.px).ceil() + 1.0;
        let (x0, x1) = ((lo.x as i64).max(0), (hi.x as i64).min(w - 1));
        let (y0, y1) = ((lo.y as i64).max(0), (hi.y as i64).min(i64::from(r.h) - 1));
        let color = mix(weak, strong, l.strength);
        let along = l.b - l.a;
        let length2 = along.length_squared().max(f64::MIN_POSITIVE);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let p = r.pixel_center(x, y);
                let t = ((p - l.a).dot(along) / length2).clamp(0.0, 1.0);
                let far = p.distance(l.a + along * t);
                let inside = ((half - far) / r.px + 0.5).clamp(0.0, 1.0) as f32;
                if inside == 0.0 {
                    continue;
                }
                let dry = match water.at(x as u32, y as u32) {
                    Water::None | Water::Stream(_) => 1.0,
                    wide => 1.0 - wide.share(),
                };
                let c = &mut picture[(y * w + x) as usize];
                *c = mix(*c, color, inside * dry);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> WorkGrid {
        WorkGrid::new(Region::on_grid(10.0, 0, 0, 40, 40))
    }

    /// A staircase of cells, a short chain, and one used cell alone.
    #[test]
    fn a_long_chain_gives_a_round_line_and_short_ones_give_none() {
        let g = grid();
        let mut uses = vec![0u32; g.len()];
        let mut set = |x: usize, y: usize| uses[y * g.w as usize + x] = 9;
        for i in 0..12 {
            set(5 + i, 5 + i);
            set(6 + i, 5 + i);
        }
        (0..4).for_each(|i| set(30 + i, 5));
        set(5, 30);
        let lines = lines(&g, &uses);
        assert_eq!(lines.len(), 23);
        let middle = |l: &WayLine| (l.a + l.b) / 2.0;
        for l in &lines {
            assert!(middle(l).max_element() < 200.0, "{l:?}");
        }
        // the steps of the stairs are gone: inside the chain all pieces go to the north-east
        for l in lines
            .iter()
            .filter(|l| middle(l).distance(DVec2::splat(115.0)) < 40.0)
        {
            let d = (l.b - l.a).abs();
            assert!((d.x - d.y).abs() < 0.2 * (d.x + d.y), "{l:?}");
        }
    }

    #[test]
    fn no_walks_give_no_lines() {
        let g = grid();
        assert!(lines(&g, &vec![0; g.len()]).is_empty());
    }
}
