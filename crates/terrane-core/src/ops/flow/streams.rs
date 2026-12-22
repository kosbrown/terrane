//! ops::flow::streams: stream raster and stream polylines with discharge.
//!
//! Owner: E4.
//!
//! A **stream cell** is a cell whose accumulated flow (any accumulation: cell counts, area, rain
//! times area, MFD) is at least a threshold ([`stream_mask`]). [`extract`] turns the stream cells
//! of a single-receiver graph into polylines, one per **link**: a link starts at a channel head
//! (a stream cell with no stream donor) or at a confluence (a stream cell with two or more stream
//! donors) and follows the receivers until the next confluence, the last stream cell or an
//! outlet; a link of a single cell is dropped. A confluence is the last point of every link that enters it and the first point of the
//! link that leaves it, so the lines join exactly. Points are world positions of pixel centres;
//! each point carries the accumulated flow of its cell as **discharge**. Links get their
//! Strahler order and the index of the link they flow into.
//!
//! Lines come out ordered by the raster index of their first cell, so the result is deterministic.
//! The mask is computed per chunk through [`crate::ops::par`]; the tracing is sequential (it is
//! linear in the number of stream cells).

use glam::DVec2;

use crate::error::NodeError;
use crate::ops::flow::priority_flood::NONE;
use crate::ops::flow::routing::Receivers;
use crate::ops::par;
use crate::region::Region;

/// One link of the stream network.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamLine {
    /// Cell indices from upstream to downstream.
    pub cells: Vec<u32>,
    /// World positions (pixel centres) of `cells`.
    pub points: Vec<DVec2>,
    /// Accumulated flow at each point.
    pub discharge: Vec<f32>,
    /// Strahler order (1 for a link that starts at a channel head).
    pub order: u32,
    /// Index of the link this one flows into, `None` at an outlet or where the stream ends.
    pub downstream: Option<u32>,
}

/// Result of [`extract`].
#[derive(Clone, Debug, PartialEq)]
pub struct Streams {
    /// Stream cell flags.
    pub mask: Vec<bool>,
    /// The links, ordered by the raster index of their first cell.
    pub lines: Vec<StreamLine>,
}

impl Streams {
    /// The largest Strahler order (0 without streams).
    pub fn max_order(&self) -> u32 {
        self.lines.iter().map(|l| l.order).max().unwrap_or(0)
    }
}

/// Cells per parallel work item of [`stream_mask`]; any value gives equal results.
const MASK_CHUNK: usize = 1 << 16;

/// Stream cells: `acc >= threshold` (NaN is never a stream). Parallel per chunk.
pub fn stream_mask(acc: &[f32], threshold: f32) -> Vec<bool> {
    par::map_chunks(acc.len(), MASK_CHUNK, |r| {
        acc[r]
            .iter()
            .map(|&a| a >= threshold)
            .collect::<Vec<bool>>()
    })
    .concat()
}

/// Stream polylines of the receivers `recv` with accumulation `acc` and `threshold`, on the grid
/// of `region` (same size as the receiver grid).
pub fn extract(
    recv: &Receivers,
    acc: &[f32],
    threshold: f32,
    region: &Region,
) -> Result<Streams, NodeError> {
    let grid = recv.grid;
    if acc.len() != grid.len() || region.w != grid.w || region.h != grid.h {
        return Err(NodeError::Contract(format!(
            "streams: accumulation has {} values, region {} x {}, receiver grid {} x {}",
            acc.len(),
            region.w,
            region.h,
            grid.w,
            grid.h
        )));
    }
    if threshold.is_nan() {
        return Err(NodeError::bad_param("threshold", "stream threshold is NaN"));
    }
    let n = grid.len();
    let mask = stream_mask(acc, threshold);
    // Number of stream donors per cell.
    let mut sd = vec![0u8; n];
    for i in 0..n {
        let r = recv.recv[i];
        if mask[i] && r != NONE && mask[r as usize] {
            sd[r as usize] = sd[r as usize].saturating_add(1);
        }
    }
    let point = |c: u32| {
        let (x, y) = grid.xy(c);
        region.pixel_center(x as i64, y as i64)
    };
    // Link starts: heads and confluences that continue downstream.
    let mut lines: Vec<StreamLine> = Vec::new();
    let mut starts: Vec<(u32, u32)> = Vec::new(); // (cell, line index), ascending cell
    for i in 0..n as u32 {
        let iu = i as usize;
        if !mask[iu] || sd[iu] == 1 {
            continue;
        }
        if sd[iu] >= 2 {
            let r = recv.recv[iu];
            if r == NONE || !mask[r as usize] {
                continue; // a confluence at the end of the network: no link of one point
            }
        }
        let mut cells = vec![i];
        let mut c = i;
        loop {
            let r = recv.recv[c as usize];
            if r == NONE || !mask[r as usize] {
                break;
            }
            cells.push(r);
            if sd[r as usize] >= 2 {
                break;
            }
            c = r;
            if cells.len() > n {
                return Err(NodeError::Failed("streams: receiver cycle".into()));
            }
        }
        if cells.len() < 2 {
            continue; // a lone stream cell at an outlet: no line
        }
        starts.push((i, lines.len() as u32));
        lines.push(StreamLine {
            points: cells.iter().map(|&c| point(c)).collect(),
            discharge: cells.iter().map(|&c| acc[c as usize]).collect(),
            cells,
            order: 0,
            downstream: None,
        });
    }
    // Downstream links: the link that starts at the last cell, if the last cell is a confluence.
    for l in &mut lines {
        let last = *l.cells.last().unwrap_or(&NONE);
        if let Ok(k) = starts.binary_search_by_key(&last, |&(c, _)| c) {
            l.downstream = Some(starts[k].1);
        }
    }
    // Strahler order, upstream first: a link's inputs all end where it starts.
    let mut inputs: Vec<Vec<u32>> = vec![Vec::new(); lines.len()];
    for (li, l) in lines.iter().enumerate() {
        if let Some(d) = l.downstream {
            inputs[d as usize].push(li as u32);
        }
    }
    let mut pending: Vec<u32> = inputs.iter().map(|v| v.len() as u32).collect();
    let mut ready: Vec<u32> = (0..lines.len() as u32)
        .filter(|&l| pending[l as usize] == 0)
        .collect();
    let mut head = 0;
    while head < ready.len() {
        let li = ready[head] as usize;
        head += 1;
        let ins = &inputs[li];
        let order = if ins.is_empty() {
            1
        } else {
            let m = ins
                .iter()
                .map(|&k| lines[k as usize].order)
                .max()
                .unwrap_or(1);
            let c = ins
                .iter()
                .filter(|&&k| lines[k as usize].order == m)
                .count();
            if c >= 2 { m + 1 } else { m }
        };
        lines[li].order = order;
        if let Some(d) = lines[li].downstream {
            pending[d as usize] -= 1;
            if pending[d as usize] == 0 {
                ready.push(d);
            }
        }
    }
    Ok(Streams { mask, lines })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::flow::priority_flood::{Grid, Outlets};
    use crate::ops::flow::routing::d8;

    /// A "Y": two branches meeting and flowing south to an outlet.
    ///   column 1 and column 5 flow down-right / down-left into column 3, which flows south.
    fn y_network() -> (Region, Receivers) {
        let g = Grid::new(7, 7).expect("grid");
        let mut r = vec![NONE; g.len()];
        // trunk: (3, 3) -> (3, 2) -> (3, 1) -> (3, 0) outlet
        for y in 1..=3 {
            r[g.index(3, y) as usize] = g.index(3, y - 1);
        }
        // west branch: (1, 5) -> (2, 4) -> (3, 3); east branch: (5, 5) -> (4, 4) -> (3, 3)
        r[g.index(1, 5) as usize] = g.index(2, 4);
        r[g.index(2, 4) as usize] = g.index(3, 3);
        r[g.index(5, 5) as usize] = g.index(4, 4);
        r[g.index(4, 4) as usize] = g.index(3, 3);
        // everything else drains into the nearest network cell or is an outlet (left as NONE).
        (
            Region::on_grid(10.0, 0, 0, 7, 7),
            Receivers::new(g, r).expect("recv"),
        )
    }

    #[test]
    fn mask_threshold() {
        assert_eq!(
            stream_mask(&[0.0, 5.0, 10.0, f32::NAN], 5.0),
            vec![false, true, true, false]
        );
    }

    #[test]
    fn y_network_links_orders_and_discharge() {
        let (region, recv) = y_network();
        let st = recv.stack().expect("stack");
        let acc = recv.accumulate(&st, None).expect("acc");
        let s = extract(&recv, &acc, 1.0, &region).expect("streams");
        // Threshold 1: every cell is a stream cell; isolated cells (outlets without donors) form
        // no line of more than one point, so look only at the network lines.
        let g = recv.grid;
        let net: Vec<&StreamLine> = s.lines.iter().filter(|l| l.cells.len() > 1).collect();
        assert_eq!(net.len(), 3);
        let trunk = net
            .iter()
            .find(|l| l.cells[0] == g.index(3, 3))
            .expect("trunk");
        assert_eq!(
            trunk.cells,
            vec![g.index(3, 3), g.index(3, 2), g.index(3, 1), g.index(3, 0)]
        );
        assert_eq!(trunk.discharge, vec![5.0, 6.0, 7.0, 8.0]);
        assert_eq!(trunk.order, 2);
        assert_eq!(trunk.downstream, None);
        assert_eq!(trunk.points[0], DVec2::new(35.0, 35.0));
        let west = net
            .iter()
            .find(|l| l.cells[0] == g.index(1, 5))
            .expect("west");
        assert_eq!(west.cells.last(), Some(&g.index(3, 3)));
        assert_eq!(west.order, 1);
        assert_eq!(west.discharge, vec![1.0, 2.0, 5.0]);
        let ti = s
            .lines
            .iter()
            .position(|l| l.cells[0] == g.index(3, 3))
            .expect("trunk index") as u32;
        assert_eq!(west.downstream, Some(ti));
        assert_eq!(s.max_order(), 2);
        // A higher threshold keeps only the trunk (no confluence any more: one head).
        let s2 = extract(&recv, &acc, 5.0, &region).expect("streams");
        assert_eq!(s2.lines.len(), 1);
        assert_eq!(s2.lines[0].order, 1);
        assert_eq!(s2.lines[0].cells.len(), 4);
    }

    #[test]
    fn plane_streams_and_errors() {
        // Plane falling west: each interior row is one stream line ending at the west edge.
        let g = Grid::new(20, 10).expect("grid");
        let z: Vec<f32> = (0..g.len() as u32).map(|i| g.xy(i).0 as f32).collect();
        let r = d8(&z, g, &Outlets::EDGES).expect("d8");
        let acc = r.accumulate(&r.stack().expect("stack"), None).expect("acc");
        let region = Region::on_grid(1.0, 0, 0, 20, 10);
        let s = extract(&r, &acc, 10.0, &region).expect("streams");
        assert_eq!(s.lines.len(), 8);
        for l in &s.lines {
            assert_eq!(l.cells.len(), 10); // acc 10..=19 at x = 9..=0
            assert!(l.discharge.windows(2).all(|w| w[1] > w[0]));
            assert_eq!(l.order, 1);
        }
        assert!(extract(&r, &acc[..5], 1.0, &region).is_err());
        assert!(extract(&r, &acc, f32::NAN, &region).is_err());
        assert!(extract(&r, &acc, 1.0, &Region::on_grid(1.0, 0, 0, 5, 5)).is_err());
        let none = extract(&r, &acc, 1e9, &region).expect("streams");
        assert!(none.lines.is_empty());
        assert_eq!(none.max_order(), 0);
    }
}
