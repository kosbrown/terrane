//! ops::flow::flats: integer flat resolution (receivers for cells on flats, no epsilon).
//!
//! Owner: E4.
//!
//! After [`super::priority_flood`] every cell drains, but flats (lake surfaces, plateaus, a field
//! of equal heights) have cells without a strictly lower neighbour. Adding an epsilon to the
//! heights fails in f32 at high altitude (a 4096-cell flat at 4000 m; plan critic finding 17), so
//! the heights are left untouched and the flat cells get receivers from an **integer** mask
//! (Barnes, Lehman and Mulla 2014, "An efficient assignment of drainage direction over flat
//! surfaces"):
//!
//! - a **flat cell** is a non-outlet cell with no strictly lower neighbour;
//! - a **drain** is a cell that is not flat (it has a receiver or is an outlet) and touches a
//!   flat cell of the same height;
//! - `toward` = 8-connected breadth-first distance from the drains through flat cells of the
//!   same height; `away` = distance from the flat's **high edge** (flat cells next to higher
//!   terrain);
//! - `mask = 2 * toward + (max_away_of_flat - away)` (the away part is 0 in a flat without a
//!   high edge). Neighbouring cells differ by at most 1 in the away part, so the toward part
//!   always wins and every flat cell has a neighbour with a smaller mask: the cell drains to the
//!   neighbour (same flat, or a drain) with the smallest mask, ties to the first in [`D8`] order.
//!
//! Water on a flat therefore moves toward the outlet and away from higher ground, and every cell
//! gets a receiver. **Sequential by nature**: the breadth-first passes run on the calling thread.

use std::collections::VecDeque;

use crate::error::NodeError;
use crate::ops::flow::priority_flood::{D8, Grid, NONE, Outlets, check_heights};

/// The integer masks of [`resolve`], kept for inspection and tests.
#[derive(Clone, Debug, Default)]
pub struct FlatMasks {
    /// Flat id per cell, 0 for cells that are not flat cells.
    pub flat: Vec<u32>,
    /// Number of flats (ids `1..=flats`).
    pub flats: u32,
    /// The combined mask per cell (0 for cells that are not flat cells).
    pub mask: Vec<u64>,
    /// Number of flat cells.
    pub flat_cells: u64,
}

/// The BFS distance of a cell that no seed reaches.
const UNREACHED: u32 = u32::MAX;

/// Breadth-first distance through flat cells of the same height, from `seeds`. Unreached cells
/// keep [`UNREACHED`].
fn bfs(grid: Grid, z: &[f32], is_flat: &[bool], seeds: &[u32], seed_dist: u32, dist: &mut [u32]) {
    let mut q: VecDeque<u32> = VecDeque::with_capacity(seeds.len());
    for &s in seeds {
        dist[s as usize] = seed_dist;
        q.push_back(s);
    }
    while let Some(c) = q.pop_front() {
        let dc = dist[c as usize];
        for k in 0..8 {
            if let Some(nb) = grid.neighbour(c, k) {
                let ni = nb as usize;
                if is_flat[ni] && dist[ni] == UNREACHED && z[ni] == z[c as usize] {
                    dist[ni] = dc + 1;
                    q.push_back(nb);
                }
            }
        }
    }
}

/// Computes the flat masks of the filled heights `z`. `recv` holds the receivers of the
/// non-flat cells ([`NONE`] for outlets and flat cells). Errors if a flat has no drain (the
/// surface was not filled).
pub fn resolve(
    z: &[f32],
    grid: Grid,
    outlets: &Outlets,
    recv: &[u32],
) -> Result<FlatMasks, NodeError> {
    check_heights(grid, z)?;
    outlets.check(grid)?;
    if recv.len() != grid.len() {
        return Err(NodeError::Contract(format!(
            "flats: receivers have {} values, grid needs {}",
            recv.len(),
            grid.len()
        )));
    }
    let n = grid.len();
    let is_outlet: Vec<bool> = (0..n as u32).map(|i| outlets.is_outlet(grid, i)).collect();
    let is_flat: Vec<bool> = (0..n).map(|i| !is_outlet[i] && recv[i] == NONE).collect();
    let flat_cells = is_flat.iter().filter(|&&f| f).count() as u64;
    let mut out = FlatMasks {
        flat: vec![0; n],
        flats: 0,
        mask: vec![0; n],
        flat_cells,
    };
    if flat_cells == 0 {
        return Ok(out);
    }
    // Drains and high edges, in raster order.
    let mut drains = Vec::new();
    let mut high = Vec::new();
    for i in 0..n as u32 {
        let iu = i as usize;
        let mut touches_flat = false;
        let mut touches_higher = false;
        for k in 0..8 {
            if let Some(nb) = grid.neighbour(i, k) {
                let ni = nb as usize;
                if is_flat[ni] && z[ni] == z[iu] {
                    touches_flat = true;
                }
                if z[ni] > z[iu] {
                    touches_higher = true;
                }
            }
        }
        if is_flat[iu] {
            if touches_higher {
                high.push(i);
            }
        } else if touches_flat {
            drains.push(i);
        }
    }
    let mut toward = vec![UNREACHED; n];
    bfs(grid, z, &is_flat, &drains, 0, &mut toward);
    if let Some(i) = (0..n).find(|&i| is_flat[i] && toward[i] == UNREACHED) {
        let (x, y) = grid.xy(i as u32);
        return Err(NodeError::Failed(format!(
            "flats: the flat at ({x}, {y}) has no drain; fill the surface first"
        )));
    }
    // Label the flats (connected flat cells of one height).
    let mut q: VecDeque<u32> = VecDeque::new();
    for i in 0..n as u32 {
        if !is_flat[i as usize] || out.flat[i as usize] != 0 {
            continue;
        }
        out.flats += 1;
        let id = out.flats;
        out.flat[i as usize] = id;
        q.push_back(i);
        while let Some(c) = q.pop_front() {
            for k in 0..8 {
                if let Some(nb) = grid.neighbour(c, k) {
                    let ni = nb as usize;
                    if is_flat[ni] && out.flat[ni] == 0 && z[ni] == z[c as usize] {
                        out.flat[ni] = id;
                        q.push_back(nb);
                    }
                }
            }
        }
    }
    let mut away = vec![UNREACHED; n];
    bfs(grid, z, &is_flat, &high, 0, &mut away);
    let mut max_away = vec![0u32; out.flats as usize + 1];
    for i in 0..n {
        if is_flat[i] && away[i] != UNREACHED {
            let f = out.flat[i] as usize;
            max_away[f] = max_away[f].max(away[i]);
        }
    }
    for i in 0..n {
        if is_flat[i] {
            let a = if away[i] == UNREACHED {
                0
            } else {
                (max_away[out.flat[i] as usize] - away[i]) as u64
            };
            out.mask[i] = 2 * toward[i] as u64 + a;
        }
    }
    Ok(out)
}

/// Gives every flat cell a receiver: the neighbour with the smallest mask among cells of the
/// same flat and drains of the same height (drains count as mask 0); ties to the first in [`D8`]
/// order. Returns the masks.
pub fn route_flats(
    z: &[f32],
    grid: Grid,
    outlets: &Outlets,
    recv: &mut [u32],
) -> Result<FlatMasks, NodeError> {
    let m = resolve(z, grid, outlets, recv)?;
    if m.flat_cells == 0 {
        return Ok(m);
    }
    let n = grid.len();
    let assigned: Vec<(usize, u32)> = (0..n)
        .filter(|&i| m.flat[i] != 0)
        .map(|i| {
            let c = i as u32;
            let mut best = NONE;
            let mut best_m = m.mask[i];
            for k in 0..D8.len() {
                if let Some(nb) = grid.neighbour(c, k) {
                    let ni = nb as usize;
                    if z[ni] != z[i] {
                        continue;
                    }
                    let nm = if m.flat[ni] == m.flat[i] {
                        m.mask[ni]
                    } else if m.flat[ni] == 0 {
                        0 // a drain of the same height
                    } else {
                        continue;
                    };
                    if nm < best_m {
                        best_m = nm;
                        best = nb;
                    }
                }
            }
            (i, best)
        })
        .collect();
    for (i, r) in assigned {
        if r == NONE {
            let (x, y) = grid.xy(i as u32);
            return Err(NodeError::Failed(format!(
                "flats: no receiver for the flat cell ({x}, {y})"
            )));
        }
        recv[i] = r;
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::flow::priority_flood::priority_flood;

    /// Receivers to strictly lower neighbours only (the steepest), NONE elsewhere.
    fn lower_only(z: &[f32], g: Grid, o: &Outlets) -> Vec<u32> {
        (0..g.len() as u32)
            .map(|i| {
                if o.is_outlet(g, i) {
                    return NONE;
                }
                let mut best = NONE;
                let mut bs = 0.0f64;
                for k in 0..8 {
                    if let Some(nb) = g.neighbour(i, k) {
                        let s = (z[i as usize] - z[nb as usize]) as f64
                            / crate::ops::flow::priority_flood::D8_DIST[k];
                        if s > bs {
                            bs = s;
                            best = nb;
                        }
                    }
                }
                best
            })
            .collect()
    }

    fn reaches_outlet(recv: &[u32], g: Grid, o: &Outlets, start: u32) -> Option<u32> {
        let mut c = start;
        for _ in 0..=g.len() {
            if o.is_outlet(g, c) {
                return Some(c);
            }
            let r = recv[c as usize];
            if r == NONE {
                return None;
            }
            c = r;
        }
        None
    }

    #[test]
    fn big_flat_at_4000_m_drains_to_its_outlet() {
        // 64 x 64 = 4096 flat cells at 4000 m, surrounded by a wall at 4100 m, with one outlet
        // gap at 4000 m in the south wall; the outer ring is the grid edge.
        let w = 68u32;
        let g = Grid::new(w, w).expect("grid");
        let mut z = vec![4100.0f32; g.len()];
        for y in 2..66 {
            for x in 2..66 {
                z[g.index(x, y) as usize] = 4000.0;
            }
        }
        let gap = g.index(30, 1);
        z[gap as usize] = 4000.0;
        let outlet = g.index(30, 0);
        z[outlet as usize] = 3990.0;
        // Only that one edge cell is an outlet.
        let mut m = vec![false; g.len()];
        m[outlet as usize] = true;
        let o = Outlets::mask(&m);
        let f = priority_flood(&z, g, &o).expect("flood");
        assert!(f.lakes.is_empty(), "nothing is below 4000 m inside");
        let mut recv = lower_only(&f.filled, g, &o);
        let masks = route_flats(&f.filled, g, &o, &mut recv).expect("flats");
        // The interior flat (4096 cells) plus the gap's neighbours: the wall has a lower neighbour
        // everywhere except where it is boxed in; count the interior flat explicitly.
        let interior: Vec<u32> = (2..66)
            .flat_map(|y| (2..66).map(move |x| g.index(x, y)))
            .collect();
        assert_eq!(interior.len(), 4096);
        for &c in &interior {
            assert_ne!(masks.flat[c as usize], 0);
            assert_ne!(recv[c as usize], NONE, "every cell has a receiver");
            assert_eq!(reaches_outlet(&recv, g, &o, c), Some(outlet));
        }
        for i in 0..g.len() as u32 {
            if i != outlet {
                assert_ne!(recv[i as usize], NONE);
                assert_eq!(reaches_outlet(&recv, g, &o, i), Some(outlet));
            }
        }
        // The heights were not touched.
        assert!(interior.iter().all(|&c| f.filled[c as usize] == 4000.0));
    }

    #[test]
    fn flat_flows_toward_low_edge_and_away_from_high_edge() {
        // A 1-row flat strip at 10 m between 50 m walls, drained at its east end.
        let w = 9u32;
        let g = Grid::new(w, 3).expect("grid");
        let mut z = vec![50.0f32; g.len()];
        for x in 1..8 {
            z[g.index(x, 1) as usize] = 10.0;
        }
        z[g.index(0, 1) as usize] = 20.0;
        z[g.index(8, 1) as usize] = 5.0;
        let mut m = vec![false; g.len()];
        m[g.index(8, 1) as usize] = true;
        let o = Outlets::mask(&m);
        let mut recv = lower_only(&z, g, &o);
        // (7,1) has the lower neighbour (8,1): it is a drain; (1..7,1) are flat.
        let masks = route_flats(&z, g, &o, &mut recv).expect("flats");
        assert_eq!(masks.flats, 1);
        assert_eq!(masks.flat_cells, 6);
        for x in 1..7 {
            let c = g.index(x, 1);
            assert_eq!(recv[c as usize], g.index(x + 1, 1));
            // Every strip cell touches the walls, so all are high edges: the mask is 2 * toward.
            assert_eq!(masks.mask[c as usize], 2 * (7 - x) as u64);
        }

        // A 2-D flat: high ground on the west side only, outlet in the east.
        let g = Grid::new(9, 7).expect("grid");
        let mut z = vec![10.0f32; g.len()];
        for y in 0..7 {
            z[g.index(0, y) as usize] = 20.0;
        }
        let out = g.index(8, 3);
        z[out as usize] = 5.0;
        let mut m = vec![false; g.len()];
        m[out as usize] = true;
        let o = Outlets::mask(&m);
        let mut recv = lower_only(&z, g, &o);
        let masks = route_flats(&z, g, &o, &mut recv).expect("flats");
        for i in 0..g.len() as u32 {
            if i == out {
                continue;
            }
            assert_eq!(reaches_outlet(&recv, g, &o, i), Some(out));
            if masks.flat[i as usize] != 0 {
                let r = recv[i as usize];
                let rm = if masks.flat[r as usize] == 0 {
                    0
                } else {
                    masks.mask[r as usize]
                };
                assert!(rm < masks.mask[i as usize], "masks fall along receivers");
            }
        }
        // Row 3: toward = 7 - x (drains at x = 7), away = x - 1 (high edge at x = 1), largest
        // away distance 7, so mask = 2 * (7 - x) + (7 - (x - 1)) = 22 - 3x.
        for x in 1..=6u32 {
            assert_eq!(masks.mask[g.index(x, 3) as usize], 22 - 3 * x as u64);
        }
    }

    #[test]
    fn no_flats_and_errors() {
        let g = Grid::new(3, 3).expect("grid");
        let z = [9.0, 9.0, 9.0, 9.0, 5.0, 9.0, 9.0, 9.0, 0.0f32];
        let mut m = vec![false; 9];
        m[8] = true;
        let o = Outlets::mask(&m);
        // Unfilled: the cells around keep NONE where nothing is lower... the centre has a lower
        // neighbour (the outlet), the 9 m cells have the 5 m centre: no flats at all.
        let mut recv = lower_only(&z, g, &o);
        let masks = route_flats(&z, g, &o, &mut recv).expect("flats");
        assert_eq!(masks.flat_cells, 0);
        // A pit: an undrained flat is an error.
        let zp = [9.0, 9.0, 9.0, 9.0, 1.0, 9.0, 9.0, 9.0, 5.0f32];
        let mut recv = lower_only(&zp, g, &o);
        // Every 9 m cell has a lower neighbour; the 1 m centre has none: a one-cell flat with no
        // drain.
        assert!(route_flats(&zp, g, &o, &mut recv).is_err());
        assert!(resolve(&zp, g, &o, &[NONE; 4]).is_err());
    }
}
