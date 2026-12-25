//! The open-ocean grid (Tempestarium `initPad`, `floodOpen`, `padDeep`, `pSolve`, `pDiv`,
//! `pFix`).
//!
//! The map is put in a wider sea: a ring of `pad` cells of open ocean on each side. The sea
//! floor of the ring goes smoothly from the map edge to the deep ocean. The surface drift and
//! the deep flow are made free of divergence on this grid, so the water goes round islands and
//! through straits and leaves the map at the open sea.

use terrane_core::ops::fmath;

use crate::grid::{blur, divergence};

/// Ring of open ocean round the map, in cells of the 200-cell grid (`PADW`).
pub(super) const PAD_CELLS_AT_200: usize = 40;
/// Over this many ring cells the sea floor goes to the deep ocean, at grid 200 (`d / 18`).
const RING_SLOPE_CELLS_AT_200: f64 = 18.0;
/// Depth index of the ring next to a land cell of the map edge (`initPad`).
const RING_EDGE_DEPTH: f64 = 0.35;
/// Water deeper than this depth index can carry the deep flow (`floodOpen`, `padDeep`).
pub(super) const DEEP_INDEX: f64 = 0.3;
/// Over-relaxation factor of the ocean solver (`pSolve`).
const OMEGA: f64 = 1.85;
/// A cell whose faces are all closed below this sum gets potential 0 (`pSolve`).
const CLOSED: f64 = 1e-6;
/// Sweeps of the solver for the deep flow (`padDeep`).
const DEEP_SWEEPS: usize = 700;
/// Blur radius of the sea floor for the deep flow, cells at grid 200 (`padDeep`).
const DEEP_BLUR_AT_200: usize = 3;
/// The strongest 2 % of deep flow moves at this speed, m/s (`padDeep`).
const DEEP_SPEED_MS: f64 = 0.08;
/// No deep flow is faster than this, m/s.
const DEEP_SPEED_MAX_MS: f64 = 0.12;

/// The padded grid and its fixed fields.
pub(crate) struct Pad {
    /// Ring width in cells (`PADW`) and cells along each side (`PM`).
    pub width: usize,
    pub side: usize,
    /// Map cell of each padded cell, clamped to the map edge (`pMap`).
    pub map_cell: Vec<usize>,
    /// Depth index of each padded cell, 0 on land (`pDEP`).
    pub depth: Vec<f32>,
    /// Room for the surface flow (`pPHO`) and the open faces, east and south (`pAX`, `pAY`).
    pub room: Vec<f32>,
    pub face_x: Vec<f32>,
    pub face_y: Vec<f32>,
    /// Open faces of the deep flow (`pAXD`, `pAYD`).
    pub deep_face_x: Vec<f32>,
    pub deep_face_y: Vec<f32>,
    /// Deep water that the outer ocean reaches without a sill (`OPEN`).
    pub open: Vec<bool>,
}

impl Pad {
    /// The padded grid round an `n` x `n` map (`initPad` and `floodOpen`). `ocean` and
    /// `sea_depth` are the map fields; `pad` is the ring width in cells.
    pub(crate) fn new(n: usize, pad: usize, ocean: &[bool], sea_depth: &[f32]) -> Self {
        let side = n + 2 * pad;
        let cells = side * side;
        let slope_cells = RING_SLOPE_CELLS_AT_200 * pad as f64 / PAD_CELLS_AT_200 as f64;
        let mut map_cell = vec![0; cells];
        let mut depth = vec![0.0f32; cells];
        for y in 0..side {
            for x in 0..side {
                let i = y * side + x;
                let cx = (x as isize - pad as isize).clamp(0, n as isize - 1) as usize;
                let cy = (y as isize - pad as isize).clamp(0, n as isize - 1) as usize;
                let j = cy * n + cx;
                map_cell[i] = j;
                let inside = x >= pad && y >= pad && x < pad + n && y < pad + n;
                depth[i] = if inside {
                    if ocean[j] { sea_depth[j] } else { 0.0 }
                } else {
                    let d = (x as isize - pad as isize - cx as isize)
                        .abs()
                        .max((y as isize - pad as isize - cy as isize).abs())
                        as f64;
                    let e = if ocean[j] {
                        f64::from(sea_depth[j])
                    } else {
                        RING_EDGE_DEPTH
                    };
                    (e + (1.0 - e) * (d / slope_cells).min(1.0)) as f32
                };
            }
        }
        let room: Vec<f32> = depth
            .iter()
            .map(|&d| {
                if d > 0.0 {
                    (0.3 + 0.7 * f64::from(d)) as f32
                } else {
                    0.0
                }
            })
            .collect();
        let open = flood_open(side, &depth);
        let deep_room: Vec<f32> = depth
            .iter()
            .zip(&open)
            .map(|(&d, &o)| {
                if o {
                    fmath::powf64((f64::from(d) - 0.28).max(0.0) / 0.72, 1.5) as f32
                } else {
                    0.0
                }
            })
            .collect();
        let (face_x, face_y) = faces(side, &room);
        let (deep_face_x, deep_face_y) = faces(side, &deep_room);
        Pad {
            width: pad,
            side,
            map_cell,
            depth,
            room,
            face_x,
            face_y,
            deep_face_x,
            deep_face_y,
            open,
        }
    }

    /// Padded index of map cell `(x, y)`.
    pub(crate) fn index(&self, x: usize, y: usize) -> usize {
        (y + self.width) * self.side + x + self.width
    }

    /// The deep flow, m/s, on the map cells (`padDeep`): dense water follows the depth contours
    /// of the open ocean with shallow water on its right, and must pass through the deep gaps.
    /// Returns east and south components; zero where the water is shallow or behind a sill.
    pub(crate) fn deep_flow(&self, n: usize, ocean: &[bool], sea_depth: &[f32]) -> DeepFlow {
        let side = self.side;
        let cells = side * side;
        let scale = self.width as f64 / PAD_CELLS_AT_200 as f64;
        let mut smooth = self.depth.clone();
        let (mut s1, mut s2) = (vec![0.0; cells], vec![0.0; cells]);
        let radius = ((DEEP_BLUR_AT_200 as f64 * scale).round() as usize).max(1);
        blur(&mut smooth, side, radius, &mut s1, &mut s2);
        let (mut u0, mut v0) = (vec![0.0f32; cells], vec![0.0f32; cells]);
        for y in 1..side - 1 {
            for x in 1..side - 1 {
                let i = y * side + x;
                if f64::from(self.depth[i]) < DEEP_INDEX {
                    continue;
                }
                let gx = (f64::from(smooth[i + 1]) - f64::from(smooth[i - 1])) / 2.0 * scale;
                let gy = (f64::from(smooth[i + side]) - f64::from(smooth[i - side])) / 2.0 * scale;
                u0[i] = (-gy * 1.6 - 0.012) as f32;
                v0[i] = (gx * 1.6 + 0.05) as f32;
            }
        }
        let mut rhs = vec![0.0f32; cells];
        divergence(
            &u0,
            &v0,
            &self.deep_face_x,
            &self.deep_face_y,
            &mut rhs,
            side,
        );
        let mut potential = vec![0.0f32; cells];
        sor(
            &mut potential,
            &rhs,
            &self.deep_face_x,
            &self.deep_face_y,
            side,
            DEEP_SWEEPS,
        );
        let (mut du, mut dv) = (vec![0.0f32; cells], vec![0.0f32; cells]);
        remove_divergence(
            (&u0, &v0),
            &potential,
            (&self.deep_face_x, &self.deep_face_y),
            (&mut du, &mut dv),
            side,
            0..side,
        );
        for i in 0..cells {
            if f64::from(self.depth[i]) < DEEP_INDEX || !self.open[i] {
                du[i] = 0.0;
                dv[i] = 0.0;
            }
        }
        let deep_cell = |i: usize| ocean[i] && f64::from(sea_depth[i]) >= DEEP_INDEX;
        let mut speeds = Vec::new();
        for y in 0..n {
            for x in 0..n {
                let (i, p) = (y * n + x, self.index(x, y));
                if deep_cell(i) && self.open[p] {
                    speeds.push(super::js_hypot(&[f64::from(du[p]), f64::from(dv[p])]));
                }
            }
        }
        speeds.sort_by(f64::total_cmp);
        let k = if speeds.is_empty() {
            0.0
        } else {
            let p98 = speeds[(speeds.len() as f64 * 0.98) as usize];
            DEEP_SPEED_MS / p98.max(1e-6)
        };
        let mut flow = DeepFlow {
            u: vec![0.0; n * n],
            v: vec![0.0; n * n],
            open: vec![false; n * n],
        };
        for y in 0..n {
            for x in 0..n {
                let (i, p) = (y * n + x, self.index(x, y));
                flow.open[i] = self.open[p];
                if !deep_cell(i) || !self.open[p] {
                    continue;
                }
                let (pu, pv) = (f64::from(du[p]), f64::from(dv[p]));
                let s = super::js_hypot(&[pu, pv]) * k;
                let c = if s > DEEP_SPEED_MAX_MS {
                    DEEP_SPEED_MAX_MS / s
                } else {
                    1.0
                };
                flow.u[i] = (pu * k * c) as f32;
                flow.v[i] = (pv * k * c) as f32;
            }
        }
        flow
    }
}

/// The deep flow on the map cells.
pub(crate) struct DeepFlow {
    /// East and south components, m/s (`DU`, `DV`).
    pub u: Vec<f32>,
    pub v: Vec<f32>,
    /// The outer ocean reaches the cell through deep water (`OPENM`).
    pub open: Vec<bool>,
}

/// Open faces east and south: the smaller value of the two cells of a face.
fn faces(side: usize, room: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let cells = side * side;
    let mut fx = vec![0.0f32; cells];
    let mut fy = vec![0.0f32; cells];
    for y in 0..side {
        for x in 0..side {
            let i = y * side + x;
            if x < side - 1 {
                fx[i] = room[i].min(room[i + 1]);
            }
            if y < side - 1 {
                fy[i] = room[i].min(room[i + side]);
            }
        }
    }
    (fx, fy)
}

/// Deep water that the outer ring reaches through cells of depth index 0.3 or more
/// (`floodOpen`). The outer ring itself always counts.
fn flood_open(side: usize, depth: &[f32]) -> Vec<bool> {
    let mut open = vec![false; side * side];
    let mut stack = Vec::new();
    for y in 0..side {
        for x in 0..side {
            if x == 0 || y == 0 || x == side - 1 || y == side - 1 {
                open[y * side + x] = true;
                stack.push(y * side + x);
            }
        }
    }
    while let Some(i) = stack.pop() {
        let (x, y) = (i % side, i / side);
        let near = [
            (x > 0).then(|| i - 1),
            (x < side - 1).then(|| i + 1),
            (y > 0).then(|| i - side),
            (y < side - 1).then(|| i + side),
        ];
        for j in near.into_iter().flatten() {
            if !open[j] && f64::from(depth[j]) >= DEEP_INDEX {
                open[j] = true;
                stack.push(j);
            }
        }
    }
    open
}

/// `sweeps` sweeps of successive over-relaxation for `div(phi grad P) = rhs` on the padded grid
/// (`pSolve`). Gauss-Seidel in row order: one thread, the bits of the source.
pub(crate) fn sor(p: &mut [f32], rhs: &[f32], ax: &[f32], ay: &[f32], side: usize, sweeps: usize) {
    for _ in 0..sweeps {
        for y in 1..side - 1 {
            for x in 1..side - 1 {
                let i = y * side + x;
                let (a, b) = (f64::from(ax[i]), f64::from(ax[i - 1]));
                let (c, d) = (f64::from(ay[i]), f64::from(ay[i - side]));
                let s = a + b + c + d;
                if s < CLOSED {
                    p[i] = 0.0;
                    continue;
                }
                let around = a * f64::from(p[i + 1])
                    + b * f64::from(p[i - 1])
                    + c * f64::from(p[i + side])
                    + d * f64::from(p[i - side]);
                let next = (around - f64::from(rhs[i])) / s;
                let old = f64::from(p[i]);
                p[i] = (old + OMEGA * (next - old)) as f32;
            }
        }
    }
}

/// Removes the divergent part of a flow: `out = flow - grad P`, through open faces only
/// (`pFix`), on the rows and columns of `span`.
pub(crate) fn remove_divergence(
    flow: (&[f32], &[f32]),
    p: &[f32],
    faces: (&[f32], &[f32]),
    out: (&mut [f32], &mut [f32]),
    side: usize,
    span: std::ops::Range<usize>,
) {
    let (u0, v0) = flow;
    let (ax, ay) = faces;
    let (ou, ov) = out;
    let at = |i: usize| f64::from(p[i]);
    for y in span.clone() {
        for x in span.clone() {
            let i = y * side + x;
            let (mut gx, mut nx, mut gy, mut ny) = (0.0, 0u32, 0.0, 0u32);
            if x < side - 1 && ax[i] > 0.0 {
                gx += at(i + 1) - at(i);
                nx += 1;
            }
            if x > 0 && ax[i - 1] > 0.0 {
                gx += at(i) - at(i - 1);
                nx += 1;
            }
            if y < side - 1 && ay[i] > 0.0 {
                gy += at(i + side) - at(i);
                ny += 1;
            }
            if y > 0 && ay[i - side] > 0.0 {
                gy += at(i) - at(i - side);
                ny += 1;
            }
            if nx + ny == 0 {
                ou[i] = 0.0;
                ov[i] = 0.0;
                continue;
            }
            let mx = if nx > 0 { gx / f64::from(nx) } else { 0.0 };
            let my = if ny > 0 { gy / f64::from(ny) } else { 0.0 };
            ou[i] = (f64::from(u0[i]) - mx) as f32;
            ov[i] = (f64::from(v0[i]) - my) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn basin(n: usize) -> (Vec<bool>, Vec<f32>) {
        // sea everywhere, an island in the middle
        let mut ocean = vec![true; n * n];
        let depth = vec![0.8f32; n * n];
        for y in n / 2 - 3..n / 2 + 3 {
            for x in n / 2 - 3..n / 2 + 3 {
                ocean[y * n + x] = false;
            }
        }
        (ocean, depth)
    }

    #[test]
    fn ring_goes_to_the_deep_ocean() {
        let (ocean, depth) = basin(20);
        let pad = Pad::new(20, 8, &ocean, &depth);
        assert_eq!(pad.side, 36);
        assert_eq!(pad.depth[0], 1.0);
        let island = pad.index(10, 10);
        assert_eq!(pad.depth[island], 0.0);
        assert_eq!(pad.room[island], 0.0);
        assert!(pad.open[pad.index(0, 0)]);
        assert!(!pad.open[island]);
    }

    #[test]
    fn a_closed_basin_behind_a_sill_is_not_open() {
        let n = 20;
        let mut ocean = vec![false; n * n];
        let mut depth = vec![0.0f32; n * n];
        for y in 5..15 {
            for x in 5..15 {
                ocean[y * n + x] = true;
                depth[y * n + x] = 0.9;
            }
        }
        let pad = Pad::new(n, 8, &ocean, &depth);
        assert!(!pad.open[pad.index(10, 10)]);
        let flow = pad.deep_flow(n, &ocean, &depth);
        assert!(flow.u.iter().chain(&flow.v).all(|&v| v == 0.0));
    }

    #[test]
    fn deep_flow_has_the_scaled_speed() {
        let n = 30;
        let ocean = vec![true; n * n];
        let depth: Vec<f32> = (0..n * n)
            .map(|i| 0.35 + 0.6 * (i % n) as f32 / n as f32)
            .collect();
        let pad = Pad::new(n, 10, &ocean, &depth);
        let flow = pad.deep_flow(n, &ocean, &depth);
        let fastest = flow
            .u
            .iter()
            .zip(&flow.v)
            .map(|(&u, &v)| fmath::hypot64(f64::from(u), f64::from(v)))
            .fold(0.0, f64::max);
        assert!(
            fastest > 0.05 && fastest <= DEEP_SPEED_MAX_MS + 1e-6,
            "{fastest}"
        );
    }

    #[test]
    fn removing_the_divergence_keeps_a_free_flow() {
        let side = 12;
        let u = vec![1.0f32; side * side];
        let v = vec![0.0f32; side * side];
        let faces = vec![1.0f32; side * side];
        let p = vec![0.0f32; side * side];
        let (mut ou, mut ov) = (vec![0.0; side * side], vec![0.0; side * side]);
        remove_divergence(
            (&u, &v),
            &p,
            (&faces, &faces),
            (&mut ou, &mut ov),
            side,
            0..side,
        );
        assert!(ou.iter().all(|&x| x == 1.0));
        assert!(ov.iter().all(|&x| x == 0.0));
    }
}
