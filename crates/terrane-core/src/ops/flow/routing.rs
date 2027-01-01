//! ops::flow::routing: D8 / hashed Rho8 / MFD routing, hierarchical routing, topological order
//! and accumulation.
//!
//! Owner: E4.
//!
//! All routing works on **filled** heights (from [`super::priority_flood`]). Cells with a strictly
//! lower neighbour drain to the steepest one; cells on flats get their receiver from the integer
//! pass of [`super::flats`]. So every cell that is not an outlet has a receiver and the receiver
//! graph has no cycle.
//!
//! - **D8**: slope `dz / d` with `d` = 1 or sqrt 2 pixels; ties to the first neighbour in
//!   [`D8`] order (cardinals first).
//! - **Rho8** (Fairfield and Leymarie 1991): the diagonal distance is replaced by `2 - r` with
//!   `r` in `[0, 1)` from [`crate::ops::hash`], **keyed on the world cell of the base level**
//!   ([`HashKey`], plan 2.5 item 3), so the same cell gets the same `r` in every tile and at
//!   every level.
//! - **MFD** (Freeman 1991, contour lengths of Quinn et al. 1991): flow is split over all
//!   strictly lower neighbours with weights `tan(slope)^p * L` (`L` = 1/2 cardinal, sqrt 2 / 4
//!   diagonal); flat cells send everything to their flat receiver. The exponent `p` is either
//!   fixed ([`MfdExponent::Fixed`]) or set per cell from the cell's steepest downslope gradient
//!   ([`MfdExponent::Adaptive`], Qin, Zhu, Pei, Li, Zhou and Yang 2007): steep cells concentrate
//!   their flow, flat cells spread it.
//! - **Hierarchical routing** ([`inherit`]): a finer level inherits the receivers of its parent
//!   level. A child cell may drain only to child cells of its own parent cell or of that parent
//!   cell's receiver, so the drainage at the finer level follows the parent network and is
//!   refined only locally. Main streams therefore lie on the parent's streams: the area upstream
//!   of a child cell is never larger than the area upstream of its parent cell.
//! - **Topological order**: [`Receivers::stack`] is the Braun and Willett (2013) stack
//!   (receivers before donors); [`Mfd::order`] is Kahn's order (donors before receivers).
//! - **Accumulation**: sums in f64 in a fixed order, stored as f32.
//!
//! **Threads.** The per-cell steepest-neighbour and MFD-weight passes are independent per cell and
//! run in chunks through [`crate::ops::par`] (side work). The flood, the flat pass, the stack,
//! Kahn's order and the accumulation are **sequential by nature** (plan 2.9): they follow one
//! global order and run on the calling thread. Results are the same bits for every thread count.

use crate::error::NodeError;
use crate::ops::flow::flats::{FlatMasks, route_flats};
use crate::ops::flow::priority_flood::{
    D8, D8_DIST, Flooded, Grid, NONE, Outlets, check_heights, flood_core, is_diagonal,
};
use crate::ops::{fmath, hash, par};
use crate::region::{Region, whole_ratio};

/// Cells per chunk of the parallel side work.
const CHUNK: usize = 1 << 14;

/// Hash salt of the Rho8 random diagonal length.
pub const RHO8_SALT: u32 = 0x5248_4f38; // "RHO8"

/// MFD contour length of a cardinal neighbour, in pixels (Quinn et al. 1991).
const CONTOUR_CARDINAL: f64 = 0.5;

/// MFD contour length of a diagonal neighbour, in pixels (Quinn et al. 1991).
const CONTOUR_DIAGONAL: f64 = std::f64::consts::SQRT_2 / 4.0;

/// The largest pixel ratio of a parent level that [`inherit`] refines.
const MAX_REFINE_FACTOR: f64 = 1024.0;

/// Default MFD exponent (Freeman 1991).
pub const MFD_EXPONENT: f64 = 1.1;

/// Keys the Rho8 random numbers on world cells of the base level.
///
/// Grid cell `(x, y)` lies on world cell `(origin[0] + x, origin[1] + y)` of the grid's pixel
/// size; its base cell is that world cell divided (floor) by `base_factor`, the number of grid
/// cells per base cell along one axis (1 at the base level, 2 one level finer, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HashKey {
    pub seed: u64,
    pub origin: [i64; 2],
    pub base_factor: u32,
}

impl HashKey {
    /// The key of a grid that covers `region`, with `base_factor` grid cells per base cell.
    pub fn for_region(seed: u64, region: &Region, base_factor: u32) -> Self {
        Self {
            seed,
            origin: region.world_px(),
            base_factor: base_factor.max(1),
        }
    }

    /// The Rho8 value `r` in `[0, 1)` of grid cell `(x, y)`.
    pub fn r(&self, x: u32, y: u32) -> f64 {
        let f = self.base_factor.max(1) as i64;
        let wx = (self.origin[0] + x as i64).div_euclid(f);
        let wy = (self.origin[1] + y as i64).div_euclid(f);
        hash::hash_unit(self.seed, RHO8_SALT, wx, wy, 0) as f64
    }
}

/// How a cell picks its single receiver among strictly lower neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Router {
    /// Steepest descent over 8 neighbours.
    D8,
    /// Steepest descent with a random diagonal length `2 - r` (hashed per base cell).
    Rho8(HashKey),
}

impl Router {
    /// Inverse distance used for neighbour `k` of cell `(x, y)`.
    #[inline]
    fn inv_dist(&self, k: usize, x: u32, y: u32) -> f64 {
        if !is_diagonal(k) {
            return 1.0;
        }
        match self {
            Router::D8 => 1.0 / D8_DIST[k],
            Router::Rho8(key) => 1.0 / (2.0 - key.r(x, y)),
        }
    }
}

/// The steepest strictly lower neighbour of cell `i` among those `allowed`, [`NONE`] if none.
#[inline]
fn steepest_of(
    z: &[f32],
    grid: Grid,
    i: u32,
    router: &Router,
    allowed: &impl Fn(u32, u32) -> bool,
) -> u32 {
    let (x, y) = grid.xy(i);
    let zi = z[i as usize] as f64;
    let mut best = NONE;
    let mut best_s = 0.0f64;
    for k in 0..D8.len() {
        let Some(nb) = grid.neighbour(i, k) else {
            continue;
        };
        let dz = zi - z[nb as usize] as f64;
        if dz <= 0.0 || !allowed(i, nb) {
            continue;
        }
        let s = dz * router.inv_dist(k, x, y);
        if s > best_s {
            best_s = s;
            best = nb;
        }
    }
    best
}

/// Single receivers per cell; [`NONE`] marks an outlet (a sink of the graph).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receivers {
    pub grid: Grid,
    pub recv: Vec<u32>,
}

/// Donor lists of a receiver graph (compressed rows): the donors of cell `i` are
/// `list[offs[i]..offs[i + 1]]`, in ascending cell order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Donors {
    pub offs: Vec<u32>,
    pub list: Vec<u32>,
}

impl Donors {
    /// The donors of cell `i`.
    pub fn of(&self, i: u32) -> &[u32] {
        let a = self.offs[i as usize] as usize;
        let b = self.offs[i as usize + 1] as usize;
        &self.list[a..b]
    }
}

impl Receivers {
    /// Receivers from a slice; checks the length and that every receiver is [`NONE`] or a
    /// neighbour of its cell.
    pub fn new(grid: Grid, recv: Vec<u32>) -> Result<Self, NodeError> {
        if recv.len() != grid.len() {
            return Err(NodeError::Contract(format!(
                "receivers: {} values, grid needs {}",
                recv.len(),
                grid.len()
            )));
        }
        for (i, &r) in recv.iter().enumerate() {
            if r != NONE && grid.direction(i as u32, r).is_none() {
                let (x, y) = grid.xy(i as u32);
                return Err(NodeError::Contract(format!(
                    "receivers: cell ({x}, {y}) drains to a cell that is not its neighbour"
                )));
            }
        }
        Ok(Self { grid, recv })
    }

    /// True if cell `i` has no receiver.
    pub fn is_outlet(&self, i: u32) -> bool {
        self.recv[i as usize] == NONE
    }

    /// The donor lists.
    pub fn donors(&self) -> Donors {
        let n = self.recv.len();
        let mut offs = vec![0u32; n + 1];
        for &r in &self.recv {
            if r != NONE {
                offs[r as usize + 1] += 1;
            }
        }
        for i in 0..n {
            offs[i + 1] += offs[i];
        }
        let mut fill = offs.clone();
        let mut list = vec![0u32; offs[n] as usize];
        for (i, &r) in self.recv.iter().enumerate() {
            if r != NONE {
                list[fill[r as usize] as usize] = i as u32;
                fill[r as usize] += 1;
            }
        }
        Donors { offs, list }
    }

    /// The stack order of Braun and Willett (2013): every cell after its receiver (outlets in
    /// raster order, each followed by its upstream tree, depth first). Errors if some cells are in
    /// a cycle (they never reach an outlet).
    pub fn stack(&self) -> Result<Vec<u32>, NodeError> {
        let donors = self.donors();
        let n = self.recv.len();
        let mut out = Vec::with_capacity(n);
        let mut st: Vec<u32> = Vec::new();
        for o in 0..n as u32 {
            if self.recv[o as usize] != NONE {
                continue;
            }
            st.push(o);
            while let Some(c) = st.pop() {
                out.push(c);
                st.extend(donors.of(c).iter().rev());
            }
        }
        if out.len() != n {
            return Err(NodeError::Failed(format!(
                "routing: {} cells are in a receiver cycle",
                n - out.len()
            )));
        }
        Ok(out)
    }

    /// Accumulation: for each cell the sum of `weight` (1 per cell when `None`) over the cell and
    /// everything upstream of it. `stack` comes from [`Receivers::stack`].
    pub fn accumulate(&self, stack: &[u32], weight: Option<&[f32]>) -> Result<Vec<f32>, NodeError> {
        let n = self.recv.len();
        if stack.len() != n {
            return Err(NodeError::Contract(format!(
                "accumulate: stack has {} cells, grid has {n}",
                stack.len()
            )));
        }
        let mut acc: Vec<f64> = match weight {
            Some(w) if w.len() == n => w.iter().map(|&v| v as f64).collect(),
            Some(w) => {
                return Err(NodeError::Contract(format!(
                    "accumulate: weight has {} values, grid has {n}",
                    w.len()
                )));
            }
            None => vec![1.0; n],
        };
        for &c in stack.iter().rev() {
            let r = self.recv[c as usize];
            if r != NONE {
                acc[r as usize] += acc[c as usize];
            }
        }
        Ok(acc.into_iter().map(|v| v as f32).collect())
    }

    /// Follows receivers from `start` to its outlet (at most `len` steps).
    pub fn outlet_of(&self, start: u32) -> Option<u32> {
        let mut c = start;
        for _ in 0..=self.recv.len() {
            let r = *self.recv.get(c as usize)?;
            if r == NONE {
                return Some(c);
            }
            c = r;
        }
        None
    }
}

/// Steepest strictly lower neighbour of every non-outlet cell ([`NONE`] for outlets and flat
/// cells). Parallel per chunk of cells.
pub fn steepest(
    filled: &[f32],
    grid: Grid,
    outlets: &Outlets,
    router: &Router,
) -> Result<Vec<u32>, NodeError> {
    check_heights(grid, filled)?;
    outlets.check(grid)?;
    let all = |_: u32, _: u32| true;
    let chunks = par::map_chunks(grid.len(), CHUNK, |r| {
        r.map(|i| {
            let c = i as u32;
            if outlets.is_outlet(grid, c) {
                NONE
            } else {
                steepest_of(filled, grid, c, router, &all)
            }
        })
        .collect::<Vec<u32>>()
    });
    Ok(chunks.concat())
}

/// Single-receiver routing of filled heights: steepest descent, flats by the integer pass.
pub fn route(
    filled: &[f32],
    grid: Grid,
    outlets: &Outlets,
    router: &Router,
) -> Result<(Receivers, FlatMasks), NodeError> {
    let mut recv = steepest(filled, grid, outlets, router)?;
    let masks = route_flats(filled, grid, outlets, &mut recv)?;
    Ok((Receivers { grid, recv }, masks))
}

/// D8 routing of filled heights (see [`route`]).
pub fn d8(filled: &[f32], grid: Grid, outlets: &Outlets) -> Result<Receivers, NodeError> {
    Ok(route(filled, grid, outlets, &Router::D8)?.0)
}

/// Hashed Rho8 routing of filled heights (see [`route`]).
pub fn rho8(
    filled: &[f32],
    grid: Grid,
    outlets: &Outlets,
    key: HashKey,
) -> Result<Receivers, NodeError> {
    Ok(route(filled, grid, outlets, &Router::Rho8(key))?.0)
}

/// Multiple-flow-direction graph (compressed rows): cell `i` sends the fraction `weight[j]` of
/// its flow to `to[j]` for `j` in `offs[i]..offs[i + 1]`; the weights of a cell sum to 1.
#[derive(Clone, Debug, PartialEq)]
pub struct Mfd {
    pub grid: Grid,
    pub offs: Vec<u32>,
    pub to: Vec<u32>,
    pub weight: Vec<f32>,
}

/// Smallest exponent of [`MfdExponent::Adaptive`] (Qin et al. 2007), for flat ground.
pub const MFD_P_MIN: f64 = 1.1;

/// Largest exponent of [`MfdExponent::Adaptive`] (Qin et al. 2007), reached at 45 degrees.
pub const MFD_P_MAX: f64 = 10.0;

/// The exponent law of MFD routing (HR8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MfdExponent {
    /// One exponent `p` (> 0) for every cell (Freeman 1991). The result does not depend on the
    /// pixel size and is the result of [`mfd`] bit for bit.
    Fixed(f64),
    /// An exponent per cell from its steepest downslope gradient `e` (true tangent, height over
    /// horizontal distance): `p = p_min + (p_max - p_min) * min(e, 1)` (Qin, Zhu, Pei, Li, Zhou
    /// and Yang 2007, Int. J. Geographical Information Science 21(4), with `p_min` 1.1 and
    /// `p_max` 10). Steep cells send their flow to few neighbours, flat cells spread it.
    /// Needs `0 < p_min <= p_max`, both finite.
    Adaptive { p_min: f64, p_max: f64 },
}

impl MfdExponent {
    /// The adaptive law with the values of the paper ([`MFD_P_MIN`], [`MFD_P_MAX`]).
    pub const ADAPTIVE: Self = Self::Adaptive {
        p_min: MFD_P_MIN,
        p_max: MFD_P_MAX,
    };

    /// The exponent of a cell whose steepest downslope gradient is `tan_max` (true tangent).
    /// `Fixed` ignores the slope; a non-finite or negative gradient counts as 0.
    pub fn at(&self, tan_max: f64) -> f64 {
        match *self {
            Self::Fixed(p) => p,
            Self::Adaptive { p_min, p_max } => {
                let e = if tan_max.is_finite() && tan_max > 0.0 {
                    tan_max.min(1.0)
                } else {
                    0.0
                };
                p_min + (p_max - p_min) * e
            }
        }
    }

    /// Checks the exponent values.
    pub fn check(&self) -> Result<(), NodeError> {
        let ok = |p: f64| p.is_finite() && p > 0.0;
        let good = match *self {
            Self::Fixed(p) => ok(p),
            Self::Adaptive { p_min, p_max } => ok(p_min) && ok(p_max) && p_min <= p_max,
        };
        if good {
            Ok(())
        } else {
            Err(NodeError::bad_param(
                "exponent",
                format!("MFD exponent must be positive (and p_min <= p_max), got {self:?}"),
            ))
        }
    }
}

/// MFD graph of filled heights with exponent `p` (> 0; [`MFD_EXPONENT`] is the usual value).
/// `flat` holds single receivers (from [`route`]); a cell without a strictly lower neighbour sends
/// everything to its receiver there. The same as [`mfd_with`] with [`MfdExponent::Fixed`].
pub fn mfd(filled: &[f32], flat: &Receivers, outlets: &Outlets, p: f64) -> Result<Mfd, NodeError> {
    mfd_with(filled, flat, outlets, MfdExponent::Fixed(p), 1.0)
}

/// MFD graph of filled heights (metres) on pixels of `px` metres with the exponent law
/// `exponent`. `flat` holds single receivers (from [`route`]); a cell without a strictly lower
/// neighbour sends everything to its receiver there. `px` (> 0) only matters for
/// [`MfdExponent::Adaptive`], whose exponent depends on the true slope.
pub fn mfd_with(
    filled: &[f32],
    flat: &Receivers,
    outlets: &Outlets,
    exponent: MfdExponent,
    px: f64,
) -> Result<Mfd, NodeError> {
    let grid = flat.grid;
    check_heights(grid, filled)?;
    outlets.check(grid)?;
    exponent.check()?;
    if !(px.is_finite() && px > 0.0) {
        return Err(NodeError::Contract(format!("MFD: pixel size {px}")));
    }
    let parts = par::map_chunks(grid.len(), CHUNK, |r| {
        let mut counts: Vec<u8> = Vec::with_capacity(r.len());
        let mut to: Vec<u32> = Vec::new();
        let mut wt: Vec<f32> = Vec::new();
        for i in r {
            let c = i as u32;
            if outlets.is_outlet(grid, c) {
                counts.push(0);
                continue;
            }
            let zi = filled[i] as f64;
            // (neighbour, tan in height per pixel, contour length)
            let mut local: [(u32, f64, f64); 8] = [(NONE, 0.0, 0.0); 8];
            let mut m = 0usize;
            let mut tan_max = 0.0f64;
            #[allow(clippy::needless_range_loop)] // `k` is also the neighbour direction
            for k in 0..D8.len() {
                let Some(nb) = grid.neighbour(c, k) else {
                    continue;
                };
                let dz = zi - filled[nb as usize] as f64;
                if dz <= 0.0 {
                    continue;
                }
                let (tan, l) = if is_diagonal(k) {
                    (dz / D8_DIST[k], CONTOUR_DIAGONAL)
                } else {
                    (dz, CONTOUR_CARDINAL)
                };
                local[m] = (nb, tan, l);
                m += 1;
                tan_max = tan_max.max(tan);
            }
            let mut ws = [0.0f64; 8];
            let mut sum = 0.0f64;
            match exponent {
                MfdExponent::Fixed(p) => {
                    for (w, &(_, tan, l)) in ws.iter_mut().zip(&local[..m]) {
                        *w = fmath::powf64(tan, p) * l;
                        sum += *w;
                    }
                }
                MfdExponent::Adaptive { .. } => {
                    // Weights relative to the steepest neighbour (the scale cancels in the
                    // normalisation) so that large exponents cannot overflow.
                    let p = exponent.at(tan_max / px);
                    for (w, &(_, tan, l)) in ws.iter_mut().zip(&local[..m]) {
                        *w = fmath::powf64(tan / tan_max, p) * l;
                        sum += *w;
                    }
                }
            }
            if m == 0 || !(sum > 0.0 && sum.is_finite()) {
                let r = flat.recv[i];
                if r == NONE {
                    counts.push(0);
                } else {
                    counts.push(1);
                    to.push(r);
                    wt.push(1.0);
                }
                continue;
            }
            counts.push(m as u8);
            for (&(nb, _, _), &w) in local[..m].iter().zip(&ws) {
                to.push(nb);
                wt.push((w / sum) as f32);
            }
        }
        (counts, to, wt)
    });
    let n = grid.len();
    let mut offs = Vec::with_capacity(n + 1);
    offs.push(0u32);
    let total: usize = parts.iter().map(|p| p.1.len()).sum();
    let mut to = Vec::with_capacity(total);
    let mut weight = Vec::with_capacity(total);
    for (counts, t, w) in parts {
        for c in counts {
            let last = offs[offs.len() - 1];
            offs.push(last + c as u32);
        }
        to.extend(t);
        weight.extend(w);
    }
    Ok(Mfd {
        grid,
        offs,
        to,
        weight,
    })
}

impl Mfd {
    /// Targets and weights of cell `i`.
    pub fn of(&self, i: u32) -> (&[u32], &[f32]) {
        let a = self.offs[i as usize] as usize;
        let b = self.offs[i as usize + 1] as usize;
        (&self.to[a..b], &self.weight[a..b])
    }

    /// Kahn's topological order: every cell before all cells it sends flow to (sources first, in
    /// raster order, then first in first out). Errors on a cycle.
    pub fn order(&self) -> Result<Vec<u32>, NodeError> {
        let n = self.grid.len();
        let mut indeg = vec![0u32; n];
        for &t in &self.to {
            indeg[t as usize] += 1;
        }
        let mut out: Vec<u32> = (0..n as u32).filter(|&i| indeg[i as usize] == 0).collect();
        let mut head = 0;
        while head < out.len() {
            let c = out[head];
            head += 1;
            let (to, _) = self.of(c);
            for &t in to {
                indeg[t as usize] -= 1;
                if indeg[t as usize] == 0 {
                    out.push(t);
                }
            }
        }
        if out.len() != n {
            return Err(NodeError::Failed(format!(
                "MFD: {} cells are in a flow cycle",
                n - out.len()
            )));
        }
        Ok(out)
    }

    /// MFD accumulation in the order of [`Mfd::order`]: each cell's own `weight` (1 when `None`)
    /// plus all flow received.
    pub fn accumulate(&self, order: &[u32], weight: Option<&[f32]>) -> Result<Vec<f32>, NodeError> {
        let n = self.grid.len();
        if order.len() != n {
            return Err(NodeError::Contract(format!(
                "MFD accumulate: order has {} cells, grid has {n}",
                order.len()
            )));
        }
        let mut acc: Vec<f64> = match weight {
            Some(w) if w.len() == n => w.iter().map(|&v| v as f64).collect(),
            Some(w) => {
                return Err(NodeError::Contract(format!(
                    "MFD accumulate: weight has {} values, grid has {n}",
                    w.len()
                )));
            }
            None => vec![1.0; n],
        };
        for &c in order {
            let a = acc[c as usize];
            let (to, wt) = self.of(c);
            for (&t, &w) in to.iter().zip(wt) {
                acc[t as usize] += a * w as f64;
            }
        }
        Ok(acc.into_iter().map(|v| v as f32).collect())
    }
}

/// Result of [`inherit`].
#[derive(Clone, Debug)]
pub struct Inherited {
    /// Receivers at the child level.
    pub receivers: Receivers,
    /// The constrained flood at the child level (filled heights, lakes, parents).
    pub flood: Flooded,
    /// Child cells per parent cell along one axis.
    pub factor: u32,
}

/// Hierarchical routing: receivers at a finer level that inherit the receivers of `parent`.
///
/// `child` must be `parent_region.refine(f)` for an integer `f >= 1` (the same area, `f` times
/// finer). Child cell `c` in parent cell `p` may drain only to child cells of `p` or of
/// `parent.recv[p]`. Within that corridor a constrained priority-flood fills the child heights
/// `child_z`; each cell then takes the steepest strictly lower allowed neighbour (by `router`) or,
/// on a flat, its flood parent. Child outlets are the cells `outlets` marks; in a parent outlet
/// cell without any such cell every child cell is an outlet.
pub fn inherit(
    child_z: &[f32],
    child: &Region,
    outlets: &Outlets,
    parent: &Receivers,
    parent_region: &Region,
    router: &Router,
) -> Result<Inherited, NodeError> {
    let grid = Grid::of(child)?;
    check_heights(grid, child_z)?;
    if let Some(m) = outlets.mask
        && m.len() != grid.len()
    {
        return Err(NodeError::Contract("inherit: outlet mask size".into()));
    }
    if parent.grid != Grid::of(parent_region)? {
        return Err(NodeError::Contract(
            "inherit: parent receivers do not match the parent region".into(),
        ));
    }
    let ratio = parent_region.px / child.px;
    let Some(f) = whole_ratio(ratio).filter(|f| *f <= MAX_REFINE_FACTOR) else {
        return Err(NodeError::Contract(format!(
            "inherit: pixel ratio {ratio} is not a whole number >= 1"
        )));
    };
    let f = f as u32;
    let want = parent_region.refine(f);
    if want.world_px() != child.world_px() || want.w != child.w || want.h != child.h {
        return Err(NodeError::Contract(
            "inherit: the child region must be the parent region refined".into(),
        ));
    }
    let pg = parent.grid;
    // the parent cell of every cell, once: the flood asks for it for each edge
    let block = par::collect(grid.len(), |i| {
        let (x, y) = grid.xy(i as u32);
        pg.index(x / f, y / f)
    });
    let mut block_has_outlet = vec![false; pg.len()];
    let own: Vec<bool> = (0..grid.len() as u32)
        .map(|i| outlets.is_outlet(grid, i))
        .collect();
    for (i, &o) in own.iter().enumerate() {
        if o {
            block_has_outlet[block[i] as usize] = true;
        }
    }
    let outlet: Vec<bool> = (0..grid.len() as u32)
        .map(|i| {
            let b = block[i as usize] as usize;
            own[i as usize] || (parent.recv[b] == NONE && !block_has_outlet[b])
        })
        .collect();
    // `n` may drain to `c` when both lie in one parent cell or `c` lies in the receiver of `n`'s.
    let drains_to = |n: u32, c: u32| -> bool {
        let bn = block[n as usize];
        let bc = block[c as usize];
        bn == bc || parent.recv[bn as usize] == bc
    };
    let flood = flood_core(child_z, grid, outlet, |c, n| drains_to(n, c))?;
    let chunks = par::map_chunks(grid.len(), CHUNK, |r| {
        r.map(|i| {
            let c = i as u32;
            if flood.outlet[i] {
                return NONE;
            }
            let s = steepest_of(&flood.filled, grid, c, router, &drains_to);
            if s == NONE { flood.parent[i] } else { s }
        })
        .collect::<Vec<u32>>()
    });
    Ok(Inherited {
        receivers: Receivers {
            grid,
            recv: chunks.concat(),
        },
        flood,
        factor: f,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::threads::EvalPool;
    use crate::field::{Field, FieldKind};
    use crate::ops::flow::priority_flood::priority_flood;
    use crate::ops::flow::streams::stream_mask;
    use crate::ops::hash::hash_unit;
    use crate::ops::pyramid::downsample;
    use proptest::prelude::*;

    fn plane(w: u32, h: u32, sx: f32, sy: f32) -> (Grid, Vec<f32>) {
        let g = Grid::new(w, h).expect("grid");
        let z = (0..g.len() as u32)
            .map(|i| {
                let (x, y) = g.xy(i);
                1000.0 + x as f32 * sx + y as f32 * sy
            })
            .collect();
        (g, z)
    }

    /// Smooth value noise plus a tilt, in world pixel coordinates of a 1 m grid at `res`.
    fn terrain(res: u32, seed: u64) -> Field {
        let region = Region::on_grid(1.0, 0, 0, res, res);
        Field::from_fn(FieldKind::Height, region, |x, y, _| {
            let mut v = 0.0f64;
            let mut amp = 60.0f64;
            let mut cell = 128.0f64;
            for o in 0..5 {
                let fx = (x as f64 + 0.5) / cell;
                let fy = (y as f64 + 0.5) / cell;
                let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
                let (tx, ty) = (fx - ix as f64, fy - iy as f64);
                let sm = |t: f64| t * t * (3.0 - 2.0 * t);
                let (ux, uy) = (sm(tx), sm(ty));
                let h = |a: i64, b: i64| hash_unit(seed, o, a, b, 0) as f64;
                let a = h(ix, iy) * (1.0 - ux) + h(ix + 1, iy) * ux;
                let b = h(ix, iy + 1) * (1.0 - ux) + h(ix + 1, iy + 1) * ux;
                v += amp * (a * (1.0 - uy) + b * uy);
                amp *= 0.5;
                cell *= 0.5;
            }
            (v + y as f64 * 0.05) as f32
        })
    }

    #[test]
    fn d8_on_tilted_plane_accumulates_cell_count() {
        let (g, z) = plane(40, 30, 1.0, 0.0);
        let f = priority_flood(&z, g, &Outlets::EDGES).expect("flood");
        assert!(f.lakes.is_empty());
        let r = d8(&f.filled, g, &Outlets::EDGES).expect("d8");
        let st = r.stack().expect("stack");
        let acc = r.accumulate(&st, None).expect("acc");
        // Every interior cell drains west; cell (x, y) collects the interior cells x..w-2.
        for y in 1..29 {
            for x in 1..39 {
                let i = g.index(x, y);
                assert_eq!(r.recv[i as usize], g.index(x - 1, y));
                assert_eq!(acc[i as usize], (39 - x) as f32);
            }
            assert_eq!(acc[g.index(0, y) as usize], 39.0);
        }
        let total: f64 = (0..g.len() as u32)
            .filter(|&i| r.is_outlet(i))
            .map(|i| acc[i as usize] as f64)
            .sum();
        assert_eq!(
            total,
            g.len() as f64,
            "accumulation at the outlets = cell count"
        );
        // Weighted: twice the weight, twice the sum.
        let w = vec![2.0f32; g.len()];
        let acc2 = r.accumulate(&st, Some(&w)).expect("acc");
        assert_eq!(acc2[g.index(0, 5) as usize], 78.0);
        assert!(r.accumulate(&st, Some(&w[..3])).is_err());
        assert!(r.accumulate(&st[..3], None).is_err());
    }

    #[test]
    fn mfd_on_tilted_plane_conserves_cell_count() {
        let (g, z) = plane(33, 21, 0.7, 0.3);
        let (r, _) = route(&z, g, &Outlets::EDGES, &Router::D8).expect("route");
        let m = mfd(&z, &r, &Outlets::EDGES, MFD_EXPONENT).expect("mfd");
        for i in 0..g.len() as u32 {
            let (to, wt) = m.of(i);
            if !Outlets::EDGES.is_outlet(g, i) {
                let s: f64 = wt.iter().map(|&w| w as f64).sum();
                assert!((s - 1.0).abs() < 1e-6);
                assert!(to.iter().all(|&t| z[t as usize] < z[i as usize]));
            } else {
                assert!(to.is_empty());
            }
        }
        let order = m.order().expect("order");
        let acc = m.accumulate(&order, None).expect("acc");
        let total: f64 = (0..g.len() as u32)
            .filter(|&i| Outlets::EDGES.is_outlet(g, i))
            .map(|i| acc[i as usize] as f64)
            .sum();
        assert!((total - g.len() as f64).abs() < 1e-3, "{total}");
        assert!(mfd(&z, &r, &Outlets::EDGES, 0.0).is_err());
        assert!(m.accumulate(&order[..2], None).is_err());
    }

    #[test]
    fn mfd_freeman_weights_analytic() {
        // A 3x3 cone: centre 10 m, cardinals 9 m, diagonals 9 m. tan: cardinal 1, diagonal
        // 1/sqrt 2; weights cardinal 0.5, diagonal (1/sqrt 2)^p * sqrt 2 / 4.
        let g = Grid::new(3, 3).expect("grid");
        let mut z = vec![9.0f32; 9];
        z[4] = 10.0;
        let r = Receivers::new(g, vec![NONE; 9]).expect("recv");
        let m = mfd(&z, &r, &Outlets::EDGES, 1.0).expect("mfd");
        let (to, wt) = m.of(4);
        assert_eq!(to.len(), 8);
        let wc = 0.5f64;
        let wd = (1.0 / 2f64.sqrt()) * 2f64.sqrt() / 4.0;
        let sum = 4.0 * wc + 4.0 * wd;
        for (k, &w) in wt.iter().enumerate() {
            let e = if is_diagonal(k) { wd } else { wc } / sum;
            assert!((w as f64 - e).abs() < 1e-6);
        }
    }

    #[test]
    fn rho8_is_keyed_on_base_cells_and_drains() {
        let key = HashKey {
            seed: 7,
            origin: [10, -4],
            base_factor: 2,
        };
        // Cells sharing a base cell share r; r in [0, 1).
        assert_eq!(key.r(0, 0), key.r(1, 1));
        assert_ne!(key.r(0, 0), key.r(2, 0));
        for x in 0..20 {
            let v = key.r(x, 3);
            assert!((0.0..1.0).contains(&v));
        }
        let region = Region::on_grid(2.0, 10, -4, 8, 8);
        assert_eq!(HashKey::for_region(7, &region, 2), key);
        // On a plane falling 1 m per pixel to the west and 0.5 m to the south, D8 always takes
        // the south-west diagonal (1.5 / sqrt 2 > 1); Rho8 takes it only when 1.5 / (2 - r) > 1,
        // i.e. for r > 0.5, so it mixes diagonal and cardinal receivers. All drain.
        let (g, z) = plane(64, 64, 1.0, 0.5);
        let k1 = HashKey {
            seed: 3,
            origin: [0, 0],
            base_factor: 1,
        };
        let r = rho8(&z, g, &Outlets::EDGES, k1).expect("rho8");
        let d = d8(&z, g, &Outlets::EDGES).expect("d8");
        let mut diag = 0;
        let mut card = 0;
        for i in 0..g.len() as u32 {
            if g.is_edge(i) {
                continue;
            }
            let (x, y) = g.xy(i);
            assert_eq!(d.recv[i as usize], g.index(x - 1, y - 1));
            let rr = r.recv[i as usize];
            if k1.r(x, y) > 0.5 {
                assert_eq!(rr, g.index(x - 1, y - 1));
                diag += 1;
            } else {
                assert_eq!(rr, g.index(x - 1, y));
                card += 1;
            }
        }
        assert!(diag > 1000 && card > 1000, "{diag} {card}");
        assert!(r.stack().is_ok());
        let st = r.stack().expect("stack");
        let acc = r.accumulate(&st, None).expect("acc");
        let total: f64 = (0..g.len() as u32)
            .filter(|&i| r.is_outlet(i))
            .map(|i| acc[i as usize] as f64)
            .sum();
        assert_eq!(total, g.len() as f64);
    }

    #[test]
    fn receivers_checks_and_cycles() {
        let g = Grid::new(3, 1).expect("grid");
        assert!(Receivers::new(g, vec![NONE; 2]).is_err());
        assert!(
            Receivers::new(
                Grid::new(3, 3).expect("g"),
                vec![8, NONE, NONE, NONE, NONE, NONE, NONE, NONE, NONE]
            )
            .is_err()
        );
        let cyc = Receivers::new(g, vec![1, 0, NONE]).expect("recv");
        assert!(cyc.stack().is_err());
        assert_eq!(cyc.outlet_of(0), None);
        let ok = Receivers::new(g, vec![1, 2, NONE]).expect("recv");
        assert_eq!(ok.stack().expect("stack"), vec![2, 1, 0]);
        assert_eq!(ok.outlet_of(0), Some(2));
        let d = ok.donors();
        assert_eq!(d.of(2), &[1]);
        assert_eq!(d.of(0), &[] as &[u32]);
        assert!(!ok.is_outlet(0) && ok.is_outlet(2));
        let m = Mfd {
            grid: g,
            offs: vec![0, 1, 2, 2],
            to: vec![1, 0],
            weight: vec![1.0, 1.0],
        };
        assert!(m.order().is_err());
    }

    #[test]
    fn route_through_lakes_reaches_outlets() {
        let t = terrain(96, 11);
        let g = Grid::of(&t.region).expect("grid");
        let f = priority_flood(t.data(), g, &Outlets::EDGES).expect("flood");
        assert!(!f.lakes.is_empty(), "noise terrain has lakes");
        for router in [
            Router::D8,
            Router::Rho8(HashKey::for_region(5, &t.region, 1)),
        ] {
            let (r, _) = route(&f.filled, g, &Outlets::EDGES, &router).expect("route");
            for i in 0..g.len() as u32 {
                let o = r.outlet_of(i).expect("drains");
                assert!(g.is_edge(o));
                let rc = r.recv[i as usize];
                if rc != NONE {
                    assert!(f.filled[rc as usize] <= f.filled[i as usize]);
                }
            }
            // Water leaves a lake only at the lake's level.
            for i in 0..g.len() {
                let l = f.lake[i];
                let rc = r.recv[i];
                if l != 0 && rc != NONE && f.lake[rc as usize] != l {
                    assert_eq!(f.filled[rc as usize], f.lakes[l as usize - 1].level);
                }
            }
        }
    }

    #[test]
    fn deterministic_for_1_and_4_threads() {
        let t = terrain(128, 2);
        let g = Grid::of(&t.region).expect("grid");
        let run = || {
            let f = priority_flood(t.data(), g, &Outlets::EDGES).expect("flood");
            let (r, _) = route(
                &f.filled,
                g,
                &Outlets::EDGES,
                &Router::Rho8(HashKey::for_region(1, &t.region, 1)),
            )
            .expect("route");
            let st = r.stack().expect("stack");
            let acc = r.accumulate(&st, None).expect("acc");
            let m = mfd(&f.filled, &r, &Outlets::EDGES, MFD_EXPONENT).expect("mfd");
            let macc = m.accumulate(&m.order().expect("order"), None).expect("acc");
            (
                f.filled,
                r.recv,
                acc.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                macc.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            )
        };
        let p1 = EvalPool::new("flow-test", 1, 0).expect("pool");
        let p4 = EvalPool::new("flow-test", 4, 0).expect("pool");
        let a = p1.install(run);
        let b = p4.install(run);
        assert!(a == b);
    }

    #[test]
    fn main_streams_at_1024_lie_on_streams_at_512() {
        let fine = terrain(1024, 9);
        let coarse = downsample(&fine, 2).expect("downsample");
        let pg = Grid::of(&coarse.region).expect("grid");
        let pf = priority_flood(coarse.data(), pg, &Outlets::EDGES).expect("flood");
        let key = |region: &Region, f| Router::Rho8(HashKey::for_region(4, region, f));
        let (pr, _) =
            route(&pf.filled, pg, &Outlets::EDGES, &key(&coarse.region, 1)).expect("route");
        let pacc = pr
            .accumulate(&pr.stack().expect("stack"), None)
            .expect("acc");
        let inh = inherit(
            fine.data(),
            &fine.region,
            &Outlets::EDGES,
            &pr,
            &coarse.region,
            &key(&fine.region, 2),
        )
        .expect("inherit");
        assert_eq!(inh.factor, 2);
        let cr = &inh.receivers;
        let cacc = cr
            .accumulate(&cr.stack().expect("stack"), None)
            .expect("acc");
        // Main streams: at least 2000 parent cells = 8000 child cells upstream.
        let pmask = stream_mask(&pacc, 2000.0);
        let cmask = stream_mask(&cacc, 8000.0);
        let cg = cr.grid;
        let mut n = 0;
        for i in 0..cg.len() as u32 {
            if cmask[i as usize] {
                n += 1;
                let (x, y) = cg.xy(i);
                assert!(
                    pmask[pg.index(x / 2, y / 2) as usize],
                    "child stream off the parent network"
                );
            }
            // Every child receiver lies in the parent cell or in its receiver.
            let r = cr.recv[i as usize];
            if r != NONE {
                let (x, y) = cg.xy(i);
                let (rx, ry) = cg.xy(r);
                let b = pg.index(x / 2, y / 2);
                let rb = pg.index(rx / 2, ry / 2);
                assert!(b == rb || pr.recv[b as usize] == rb);
            }
        }
        assert!(n > 1000, "there are main streams ({n} cells)");
        // Upstream area of a child cell never exceeds that of its parent cell.
        for i in 0..cg.len() as u32 {
            let (x, y) = cg.xy(i);
            assert!(cacc[i as usize] <= 4.0 * pacc[pg.index(x / 2, y / 2) as usize]);
        }
    }

    /// [`inherit`] with the parent cell calculated at each use, as it was before the table: the
    /// reference. Gives the receivers and the flood.
    fn inherit_plain(
        child_z: &[f32],
        child: &Region,
        outlets: &Outlets,
        parent: &Receivers,
        f: u32,
        router: &Router,
    ) -> (Vec<u32>, Flooded) {
        let grid = Grid::of(child).expect("grid");
        let pg = parent.grid;
        let block = |i: u32| -> u32 {
            let (x, y) = grid.xy(i);
            pg.index(x / f, y / f)
        };
        let cells = 0..grid.len() as u32;
        let own: Vec<bool> = cells.clone().map(|i| outlets.is_outlet(grid, i)).collect();
        let mut block_has_outlet = vec![false; pg.len()];
        for i in cells.clone().filter(|i| own[*i as usize]) {
            block_has_outlet[block(i) as usize] = true;
        }
        let outlet = cells
            .clone()
            .map(|i| {
                let b = block(i) as usize;
                own[i as usize] || (parent.recv[b] == NONE && !block_has_outlet[b])
            })
            .collect();
        let drains_to = |n: u32, c: u32| -> bool {
            let (bn, bc) = (block(n), block(c));
            bn == bc || parent.recv[bn as usize] == bc
        };
        let flood = flood_core(child_z, grid, outlet, |c, n| drains_to(n, c)).expect("flood");
        let recv = cells
            .map(|c| {
                if flood.outlet[c as usize] {
                    return NONE;
                }
                match steepest_of(&flood.filled, grid, c, router, &drains_to) {
                    NONE => flood.parent[c as usize],
                    s => s,
                }
            })
            .collect();
        (recv, flood)
    }

    #[test]
    fn inherit_equals_the_plain_form() {
        let pools = [1, 2, 4, 7].map(|t| EvalPool::new("flow-test", t, 0).expect("pool"));
        for case in 0..200u64 {
            let u = |k: u32, i: u64| hash_unit(case, k, i as i64, 0, 0);
            let size = |k| 1 + (u(0, k) * 23.0) as u32;
            let f = 1 + (u(0, 2) * 4.0) as u32;
            let pr = Region::on_grid(f as f64, 3, -5, size(0), size(1));
            let child = pr.refine(f);
            let z = |k: u32, n: usize| -> Vec<f32> {
                (0..n as u64)
                    .map(|i| match case % 3 {
                        0 => u(k, i) * 100.0,
                        1 => (u(k, i) * 4.0).floor() - 1.0,
                        _ => [0.0, -0.0, 2.0][(u(k, i) * 2.99) as usize],
                    })
                    .collect()
            };
            let pg = Grid::of(&pr).expect("grid");
            let pz = z(1, pg.len());
            let pf = priority_flood(&pz, pg, &Outlets::EDGES).expect("flood");
            let key = |r: &Region, f| match case % 2 {
                0 => Router::D8,
                _ => Router::Rho8(HashKey::for_region(case, r, f)),
            };
            let (recv, _) = route(&pf.filled, pg, &Outlets::EDGES, &key(&pr, 1)).expect("route");
            let n = child.pixel_count() as usize;
            let cz = z(2, n);
            let mask: Vec<bool> = (0..n as u64).map(|i| u(3, i) < 0.03).collect();
            let outlets = match case % 5 {
                0 => Outlets::edges_and_mask(&mask),
                _ => Outlets::EDGES,
            };
            let router = key(&child, f);
            let (old, flood) = inherit_plain(&cz, &child, &outlets, &recv, f, &router);
            for p in &pools {
                let new = p
                    .install(|| inherit(&cz, &child, &outlets, &recv, &pr, &router))
                    .expect("inherit");
                let bits = |v: &[f32]| v.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
                assert!(new.receivers.recv == old, "case {case}: receivers");
                assert!(
                    new.flood.order == flood.order
                        && new.flood.parent == flood.parent
                        && new.flood.lake == flood.lake
                        && new.flood.outlet == flood.outlet
                        && bits(&new.flood.filled) == bits(&flood.filled),
                    "case {case}: flood"
                );
            }
        }
    }

    #[test]
    fn inherit_checks_regions() {
        let pr_region = Region::on_grid(2.0, 0, 0, 4, 4);
        let pg = Grid::of(&pr_region).expect("grid");
        let (_, z) = plane(4, 4, 1.0, 0.0);
        let pr = d8(&z, pg, &Outlets::EDGES).expect("d8");
        let child = Region::on_grid(1.0, 0, 0, 8, 8);
        let cz = vec![1.0f32; 64];
        let inh =
            inherit(&cz, &child, &Outlets::EDGES, &pr, &pr_region, &Router::D8).expect("inherit");
        assert!(inh.receivers.stack().is_ok());
        let bad = Region::on_grid(1.0, 0, 0, 6, 8);
        assert!(
            inherit(
                &cz[..48],
                &bad,
                &Outlets::EDGES,
                &pr,
                &pr_region,
                &Router::D8
            )
            .is_err()
        );
        let odd = Region::on_grid(0.75, 0, 0, 8, 8);
        assert!(inherit(&cz, &odd, &Outlets::EDGES, &pr, &pr_region, &Router::D8).is_err());
        // Same level (f = 1) is allowed and reproduces a valid routing.
        let same = inherit(
            &z,
            &pr_region,
            &Outlets::EDGES,
            &pr,
            &pr_region,
            &Router::D8,
        )
        .expect("same");
        assert_eq!(same.factor, 1);
        assert!(same.receivers.stack().is_ok());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]
        #[test]
        fn every_cell_drains_after_routing(seed in any::<u64>(), w in 2u32..20, h in 2u32..20, q in 1.0f32..20.0) {
            let g = Grid::new(w, h).expect("grid");
            let z: Vec<f32> = (0..g.len() as i64).map(|i| (hash_unit(seed, 2, i, 0, 0) * q).floor()).collect();
            let f = priority_flood(&z, g, &Outlets::EDGES).expect("flood");
            let (r, _) = route(&f.filled, g, &Outlets::EDGES, &Router::D8).expect("route");
            let st = r.stack().expect("no cycle");
            prop_assert_eq!(st.len(), g.len());
            for i in 0..g.len() as u32 {
                prop_assert_eq!(r.is_outlet(i), g.is_edge(i));
            }
            let acc = r.accumulate(&st, None).expect("acc");
            let total: f64 = (0..g.len() as u32).filter(|&i| r.is_outlet(i)).map(|i| acc[i as usize] as f64).sum();
            prop_assert_eq!(total, g.len() as f64);
        }
    }

    /// The MFD weight pass as it was before HR8 (E4), kept as the reference for Fixed.
    fn mfd_before_hr8(filled: &[f32], flat: &Receivers, outlets: &Outlets, p: f64) -> Mfd {
        let grid = flat.grid;
        let len_card = CONTOUR_CARDINAL;
        let len_diag = CONTOUR_DIAGONAL;
        let mut offs = vec![0u32];
        let mut to = Vec::new();
        let mut weight = Vec::new();
        for i in 0..grid.len() {
            let c = i as u32;
            let mut m = 0u32;
            if !outlets.is_outlet(grid, c) {
                let zi = filled[i] as f64;
                let mut local: Vec<(u32, f64)> = Vec::new();
                let mut sum = 0.0f64;
                #[allow(clippy::needless_range_loop)] // `k` is also the neighbour direction
                for k in 0..D8.len() {
                    let Some(nb) = grid.neighbour(c, k) else {
                        continue;
                    };
                    let dz = zi - filled[nb as usize] as f64;
                    if dz <= 0.0 {
                        continue;
                    }
                    let (tan, l) = if is_diagonal(k) {
                        (dz / D8_DIST[k], len_diag)
                    } else {
                        (dz, len_card)
                    };
                    let w = fmath::powf64(tan, p) * l;
                    local.push((nb, w));
                    sum += w;
                }
                if local.is_empty() || !(sum > 0.0 && sum.is_finite()) {
                    if flat.recv[i] != NONE {
                        to.push(flat.recv[i]);
                        weight.push(1.0f32);
                        m = 1;
                    }
                } else {
                    for &(nb, w) in &local {
                        to.push(nb);
                        weight.push((w / sum) as f32);
                    }
                    m = local.len() as u32;
                }
            }
            let last = offs[offs.len() - 1];
            offs.push(last + m);
        }
        Mfd {
            grid,
            offs,
            to,
            weight,
        }
    }

    fn weight_bits(m: &Mfd) -> Vec<u32> {
        m.weight.iter().map(|w| w.to_bits()).collect()
    }

    #[test]
    fn mfd_fixed_is_the_old_result_bit_for_bit() {
        let t = terrain(160, 4);
        let g = Grid::of(&t.region).expect("grid");
        let f = priority_flood(t.data(), g, &Outlets::EDGES).expect("flood");
        let (r, _) = route(&f.filled, g, &Outlets::EDGES, &Router::D8).expect("route");
        for p in [MFD_EXPONENT, 0.7, 4.0] {
            let old = mfd_before_hr8(&f.filled, &r, &Outlets::EDGES, p);
            for px in [1.0, 7.5] {
                let new = mfd_with(&f.filled, &r, &Outlets::EDGES, MfdExponent::Fixed(p), px)
                    .expect("mfd");
                assert_eq!(new.offs, old.offs);
                assert_eq!(new.to, old.to);
                assert_eq!(weight_bits(&new), weight_bits(&old), "p {p}, px {px}");
            }
            let plain = mfd(&f.filled, &r, &Outlets::EDGES, p).expect("mfd");
            assert_eq!(weight_bits(&plain), weight_bits(&old));
        }
    }

    #[test]
    fn mfd_exponent_law_of_qin_et_al() {
        let a = MfdExponent::ADAPTIVE;
        assert_eq!(a.at(0.0), MFD_P_MIN);
        assert_eq!(a.at(1.0), MFD_P_MAX);
        assert_eq!(a.at(5.0), MFD_P_MAX);
        assert!((a.at(0.5) - (1.1 + 8.9 * 0.5)).abs() < 1e-12);
        assert_eq!(a.at(f64::NAN), MFD_P_MIN);
        assert_eq!(a.at(-1.0), MFD_P_MIN);
        assert_eq!(MfdExponent::Fixed(2.0).at(0.7), 2.0);
        assert!(a.check().is_ok());
        assert!(MfdExponent::Fixed(0.0).check().is_err());
        assert!(MfdExponent::Fixed(f64::NAN).check().is_err());
        let bad = MfdExponent::Adaptive {
            p_min: 3.0,
            p_max: 2.0,
        };
        assert!(bad.check().is_err());
        let (g, z) = plane(9, 9, 1.0, 0.0);
        let (r, _) = route(&z, g, &Outlets::EDGES, &Router::D8).expect("route");
        assert!(mfd_with(&z, &r, &Outlets::EDGES, bad, 1.0).is_err());
        assert!(mfd_with(&z, &r, &Outlets::EDGES, a, 0.0).is_err());
        assert!(mfd_with(&z, &r, &Outlets::EDGES, a, f64::NAN).is_err());
    }

    #[test]
    fn mfd_adaptive_weights_analytic() {
        // 3x3: centre 10 m, cardinals 10 - d, diagonals 10 - d on pixels of `px` m. Cardinal tan
        // d / px, diagonal tan d / (sqrt 2 px). The exponent is p = 1.1 + 8.9 min(d / px, 1).
        let g = Grid::new(3, 3).expect("grid");
        let r = Receivers::new(g, vec![NONE; 9]).expect("recv");
        for (d, px) in [(0.2f32, 10.0f64), (5.0, 10.0), (30.0, 10.0)] {
            let mut z = vec![10.0 - d; 9];
            z[4] = 10.0;
            let m = mfd_with(&z, &r, &Outlets::EDGES, MfdExponent::ADAPTIVE, px).expect("mfd");
            let dz = 10.0f64 - (10.0f32 - d) as f64;
            let p = 1.1 + 8.9 * (dz / px).min(1.0);
            let wc = 0.5f64;
            let wd = fmath::powf64(1.0 / 2f64.sqrt(), p) * 2f64.sqrt() / 4.0;
            let sum = 4.0 * wc + 4.0 * wd;
            let (to, wt) = m.of(4);
            assert_eq!(to.len(), 8);
            for (k, &w) in wt.iter().enumerate() {
                let e = if is_diagonal(k) { wd } else { wc } / sum;
                assert!((w as f64 - e).abs() < 1e-6, "d {d}: {w} vs {e}");
            }
        }
    }

    /// Mean largest weight (how concentrated the flow is) over the cells selected by `pick`.
    fn mean_top_weight(m: &Mfd, pick: impl Fn(u32) -> bool) -> f64 {
        let mut s = 0.0;
        let mut n = 0;
        for i in 0..m.grid.len() as u32 {
            let (to, wt) = m.of(i);
            if to.len() > 1 && pick(i) {
                s += wt.iter().fold(0.0f32, |a, &b| a.max(b)) as f64;
                n += 1;
            }
        }
        assert!(n > 0);
        s / n as f64
    }

    #[test]
    fn mfd_adaptive_on_a_cone_concentrates_on_flanks_and_spreads_on_top() {
        // A cone with a flat-ish rounded top: tan about 0.02 near the summit, 1.5 on the flanks
        // (pixels of 10 m).
        let n = 101u32;
        let px = 10.0f64;
        let g = Grid::new(n, n).expect("grid");
        let c = (n as f64 - 1.0) / 2.0;
        let z: Vec<f32> = (0..g.len() as u32)
            .map(|i| {
                let (x, y) = g.xy(i);
                let rr =
                    ((x as f64 - c) * (x as f64 - c) + (y as f64 - c) * (y as f64 - c)).sqrt() * px;
                let h = if rr < 100.0 {
                    1000.0 - 0.02 * rr
                } else {
                    998.0 - 1.5 * (rr - 100.0)
                };
                h as f32
            })
            .collect();
        let (r, _) = route(&z, g, &Outlets::EDGES, &Router::D8).expect("route");
        let fixed =
            mfd_with(&z, &r, &Outlets::EDGES, MfdExponent::Fixed(MFD_P_MIN), px).expect("fixed");
        let adapt = mfd_with(&z, &r, &Outlets::EDGES, MfdExponent::ADAPTIVE, px).expect("adapt");
        let dist = |i: u32| {
            let (x, y) = g.xy(i);
            ((x as f64 - c) * (x as f64 - c) + (y as f64 - c) * (y as f64 - c)).sqrt() * px
        };
        let flank = |i: u32| (200.0..400.0).contains(&dist(i));
        let top = |i: u32| (20.0..80.0).contains(&dist(i));
        let (ff, af) = (
            mean_top_weight(&fixed, flank),
            mean_top_weight(&adapt, flank),
        );
        let (ft, at) = (mean_top_weight(&fixed, top), mean_top_weight(&adapt, top));
        assert!(af > ff + 0.1, "flanks: adaptive {af} vs fixed {ff}");
        // On the top (tan 0.02) p is 1.28, close to 1.1: the spread is about that of
        // Fixed(1.1) (the adaptive exponent is never below p_min, so it cannot spread more than
        // Fixed(1.1)), and far more than on the flanks.
        assert!(
            at + 0.2 < af,
            "top more spread than the flanks: {at} vs {af}"
        );
        assert!(
            at >= ft && at - ft < 0.02,
            "top: adaptive {at} vs fixed {ft}"
        );
        // Against a steep fixed exponent the adaptive top is clearly more spread.
        let steep =
            mfd_with(&z, &r, &Outlets::EDGES, MfdExponent::Fixed(MFD_P_MAX), px).expect("p10");
        let st = mean_top_weight(&steep, top);
        assert!(at + 0.1 < st, "top: adaptive {at} vs Fixed(10) {st}");
        // Mass is conserved.
        let acc = adapt
            .accumulate(&adapt.order().expect("order"), None)
            .expect("acc");
        let total: f64 = (0..g.len() as u32)
            .filter(|&i| Outlets::EDGES.is_outlet(g, i))
            .map(|i| acc[i as usize] as f64)
            .sum();
        assert!((total - g.len() as f64).abs() < 1e-2, "{total}");
    }

    #[test]
    fn mfd_adaptive_same_bits_for_1_and_4_threads() {
        let t = terrain(200, 6);
        let g = Grid::of(&t.region).expect("grid");
        let f = priority_flood(t.data(), g, &Outlets::EDGES).expect("flood");
        let (r, _) = route(&f.filled, g, &Outlets::EDGES, &Router::D8).expect("route");
        let run = |threads: u32| {
            EvalPool::new("t-mfd", threads, 0)
                .expect("pool")
                .install(|| {
                    let m = mfd_with(&f.filled, &r, &Outlets::EDGES, MfdExponent::ADAPTIVE, 3.0)
                        .expect("mfd");
                    let acc = m.accumulate(&m.order().expect("order"), None).expect("acc");
                    (m, acc.iter().map(|v| v.to_bits()).collect::<Vec<_>>())
                })
        };
        let (m1, a1) = run(1);
        let (m4, a4) = run(4);
        assert_eq!(m1.offs, m4.offs);
        assert_eq!(m1.to, m4.to);
        assert_eq!(weight_bits(&m1), weight_bits(&m4));
        assert_eq!(a1, a4);
    }
}
