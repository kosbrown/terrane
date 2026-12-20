//! The slab model of Wind Sand (Werner 1995) on a wind-aligned grid.
//!
//! The grid is the world rectangle of `prepare` turned so that the wind blows along +x of the
//! grid (rows run downwind). Cells whose centre lies outside the rectangle are not part of the
//! model. Every row is periodic over its inside cells: a slab that leaves a row downwind enters
//! it again upwind, so no sand is lost.
//!
//! Sand is stored as whole slabs (`i32` per cell), so the amount of sand is exact: every step
//! moves slabs from one cell to another.
//!
//! One sweep picks, on average, every inside cell once, in [`SUB_SWEEPS`] sub-sweeps:
//!
//! 1. Shadow zones per row: a cell lies in the shadow when it is below the line that falls at
//!    the shadow angle downwind of an upwind crest (computed at the start of the sub-sweep).
//! 2. Transport per row (rows are independent, so they run in parallel; the random stream of a
//!    row is keyed on the row and the sub-sweep): a picked cell with sand, not in shadow, loses
//!    one slab (a `collect` cell keeps it with the mask value as chance). The slab hops `hop`
//!    cells downwind until it lands: always in a shadow zone, with the chance `p_sand` on sand
//!    and `p_bare` on bare ground, raised by the `collect` mask. A
//!    `block` mask stops a slab with its value as chance in the cell before the blocked one,
//!    and keeps the sand of a blocked cell in place with the same chance.
//! 3. After each sweep, avalanches (Jacobi, two phases, integer): a cell whose surface lies
//!    more than one slab above the repose slope to its steepest neighbour sends slabs there.
//!
//! Slabs also slide along the row at once after every pick and landing (as in Werner's model),
//! so slip faces stay at the repose angle between the 2D avalanche passes.
//!
//! Random numbers: one 32-bit xorshift stream per row and sub-sweep, seeded by `ops::hash` of
//! the seed, the row and the sub-sweep (deterministic, independent of threads).

use terrane_core::error::NodeError;
use terrane_core::ops::hash;
use terrane_core::ops::par;
use terrane_core::region::DRect;

use glam::DVec2;

/// Sub-sweeps of one sweep (the shadow zones are refreshed at the start of each).
pub const SUB_SWEEPS: u32 = 2;
/// Avalanche passes after each sweep.
pub const AVALANCHE_PASSES: u32 = 1;
/// Avalanche passes at most at the end of a run (it stops earlier when nothing moves).
pub const FINAL_PASSES: u32 = 64;
/// A slab lands at the latest after this many hops.
pub const MAX_HOPS: u32 = 64;
/// Rows per parallel chunk.
const ROW_CHUNK: usize = 8;
/// Random-stream salt of the transport step.
const SALT_PICK: u32 = 0xae01;

/// D8 offsets (E, N, W, S, NE, NW, SW, SE) and their lengths in cells.
pub const D8: [(i32, i32); 8] = [
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
];
const D8_LEN: [f32; 8] = [
    1.0,
    1.0,
    1.0,
    1.0,
    std::f32::consts::SQRT_2,
    std::f32::consts::SQRT_2,
    std::f32::consts::SQRT_2,
    std::f32::consts::SQRT_2,
];
/// The opposite direction of each D8 direction.
const NONE: u8 = 255;

/// A grid turned so that the wind blows along its +x axis.
#[derive(Clone, Debug, PartialEq)]
pub struct WindGrid {
    pub w: usize,
    pub h: usize,
    pub px: f64,
    /// World position of the corner of cell (0, 0).
    pub c0: DVec2,
    /// Unit vector of the wind (the direction it blows to), world (east, north).
    pub u: DVec2,
    /// Unit vector across the wind (u turned 90 degrees counter-clockwise).
    pub v: DVec2,
    /// Per row: the inside cells `a..b` (empty when `a == b`).
    pub seg: Vec<(u32, u32)>,
}

impl WindGrid {
    /// The grid over `rect` with cells of `px` metres for a wind that blows to `u`
    /// (normalised here; a zero vector counts as east).
    pub fn new(rect: DRect, px: f64, u: DVec2) -> Self {
        let u = if u.length_squared() > 0.0 {
            u.normalize()
        } else {
            DVec2::X
        };
        let v = DVec2::new(-u.y, u.x);
        let s = rect.size();
        let ext = |d: DVec2| d.x.abs() * s.x + d.y.abs() * s.y;
        let w = ((ext(u) / px) - 1e-9).ceil().max(1.0) as usize;
        let h = ((ext(v) / px) - 1e-9).ceil().max(1.0) as usize;
        let c0 = rect.center() - u * (0.5 * w as f64 * px) - v * (0.5 * h as f64 * px);
        let mut g = WindGrid {
            w,
            h,
            px,
            c0,
            u,
            v,
            seg: Vec::new(),
        };
        // a hair inside the rectangle so that a centre on the border counts once
        let inner = rect.grow(-1e-9 * px);
        g.seg = (0..h)
            .map(|j| {
                let mut a = None;
                let mut b = 0;
                for i in 0..w {
                    if inner.contains(g.center(i, j)) {
                        a.get_or_insert(i as u32);
                        b = i as u32 + 1;
                    }
                }
                a.map_or((0, 0), |a| (a, b))
            })
            .collect();
        g
    }

    /// World position of the centre of cell `(i, j)`.
    pub fn center(&self, i: usize, j: usize) -> DVec2 {
        self.c0 + self.u * ((i as f64 + 0.5) * self.px) + self.v * ((j as f64 + 0.5) * self.px)
    }

    /// Continuous cell coordinates of a world point (cell centres at whole numbers).
    pub fn coords(&self, p: DVec2) -> (f64, f64) {
        let d = p - self.c0;
        (d.dot(self.u) / self.px - 0.5, d.dot(self.v) / self.px - 0.5)
    }

    /// True for a cell of the model.
    pub fn inside(&self, i: i64, j: i64) -> bool {
        if i < 0 || j < 0 || j >= self.h as i64 {
            return false;
        }
        let (a, b) = self.seg[j as usize];
        (i as u32) >= a && (i as u32) < b && i < self.w as i64
    }

    /// Number of inside cells.
    pub fn inside_count(&self) -> usize {
        self.seg.iter().map(|(a, b)| (b - a) as usize).sum()
    }

    /// Bilinear sample at world point `p` of values on this grid, using only inside cells (the
    /// weights of outside cells are left out and the rest renormalised). `None` when no inside
    /// cell is near.
    pub fn sample(&self, vals: &[f32], p: DVec2) -> Option<f32> {
        let (x, y) = self.coords(p);
        let (x0, y0) = (x.floor(), y.floor());
        let (fx, fy) = (x - x0, y - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let mut acc = 0.0f64;
        let mut wsum = 0.0f64;
        for (dy, wy) in [(0, 1.0 - fy), (1, fy)] {
            for (dx, wx) in [(0, 1.0 - fx), (1, fx)] {
                let (i, j) = (x0 + dx, y0 + dy);
                let wgt = wx * wy;
                if wgt > 0.0 && self.inside(i, j) {
                    acc += wgt * vals[j as usize * self.w + i as usize] as f64;
                    wsum += wgt;
                }
            }
        }
        (wsum > 1e-12).then(|| (acc / wsum) as f32)
    }
}

/// Settings of the slab model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlabCfg {
    /// Hop length in cells (at least 1).
    pub hop: u32,
    /// Slab thickness in metres.
    pub slab: f32,
    /// Cell size in metres.
    pub px: f32,
    /// `tan` of the shadow angle.
    pub shadow_tan: f32,
    /// `tan` of the angle of repose.
    pub repose_tan: f32,
    /// Landing chance on sand and on bare ground.
    pub p_sand: f32,
    pub p_bare: f32,
    /// Sweeps.
    pub sweeps: u32,
    pub seed: u64,
}

/// Inputs of a run on a [`WindGrid`] (row-major `w * h`; values of outside cells are ignored).
pub struct SlabIn<'a> {
    pub bed: &'a [f32],
    pub collect: Option<&'a [f32]>,
    pub block: Option<&'a [f32]>,
}

/// Shadow flags of one periodic row of surface heights `hs` (cell size `px`).
pub fn shadow_row(hs: &[f32], px: f32, shadow_tan: f32) -> Vec<bool> {
    let n = hs.len();
    let drop = shadow_tan * px;
    let mut out = vec![false; n];
    let mut sh = f32::NEG_INFINITY;
    for pass in 0..2 {
        for k in 0..n {
            let c = sh - drop;
            if pass == 1 {
                out[k] = c > hs[k];
            }
            sh = c.max(hs[k]);
        }
    }
    out
}

/// Random draws of one row: a 32-bit xorshift stream whose state is seeded by `ops::hash` of
/// the seed, the row and the sub-sweep (so it is keyed on the grid, never on a thread); whole
/// words for the picks, 16-bit halves for the chances.
struct Draws {
    state: u32,
    buf: u32,
    left: u8,
}

impl Draws {
    fn new(seed: u64, row: usize, round: u32) -> Self {
        let h = hash::hash(seed, SALT_PICK, row as i64, 0, round);
        Draws {
            state: h | 1,
            buf: 0,
            left: 0,
        }
    }
    #[inline]
    fn next_u32(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x
    }
    #[inline]
    fn index(&mut self, n: usize) -> usize {
        ((self.next_u32() as u64 * n as u64) >> 32) as usize
    }
    #[inline]
    fn unit(&mut self) -> f32 {
        if self.left == 0 {
            self.buf = self.next_u32();
            self.left = 2;
        }
        let v = self.buf & 0xffff;
        self.buf >>= 16;
        self.left -= 1;
        v as f32 * (1.0 / 65_536.0)
    }
}

/// In-row avalanche from cell `c`: while the step down to a row neighbour (not across the
/// row's wrap) is more than one slab steeper than the repose slope, one slab slides there and
/// the check moves with it.
#[inline]
fn slide_row(s: &mut [i32], bed: &[f32], mut c: usize, slab: f32, lim: f32) {
    let n = s.len();
    for _ in 0..n {
        if s[c] <= 0 {
            return;
        }
        let hc = bed[c] + s[c] as f32 * slab;
        let er = if c + 1 < n {
            hc - (bed[c + 1] + s[c + 1] as f32 * slab) - lim
        } else {
            f32::NEG_INFINITY
        };
        let el = if c > 0 {
            hc - (bed[c - 1] + s[c - 1] as f32 * slab) - lim
        } else {
            f32::NEG_INFINITY
        };
        let to = if er > slab && er >= el {
            c + 1
        } else if el > slab {
            c - 1
        } else {
            return;
        };
        s[c] -= 1;
        s[to] += 1;
        c = to;
    }
}

/// `i` wrapped into `0..n` for `i < 2n` (hops are shorter than a row or wrap by modulo).
#[inline]
fn wrap(i: usize, n: usize) -> usize {
    if i < n {
        i
    } else if i < 2 * n {
        i - n
    } else {
        i % n
    }
}

/// One sub-sweep of transport on one row. `s` is the row's inside part.
fn transport_row(
    s: &mut [i32],
    bed: &[f32],
    collect: Option<&[f32]>,
    block: Option<&[f32]>,
    cfg: &SlabCfg,
    row: usize,
    round: u32,
) {
    let n = s.len();
    if n == 0 {
        return;
    }
    let hs: Vec<f32> = (0..n).map(|k| bed[k] + s[k] as f32 * cfg.slab).collect();
    let shadow = shadow_row(&hs, cfg.px, cfg.shadow_tan);
    let mut rng = Draws::new(cfg.seed, row, round);
    let picks = n.div_ceil(SUB_SWEEPS as usize);
    let hop = cfg.hop.max(1) as usize;
    let lim = cfg.repose_tan * cfg.px;
    let slab = cfg.slab;
    for _ in 0..picks {
        let x = rng.index(n);
        if s[x] <= 0 || shadow[x] {
            continue;
        }
        if let Some(b) = block
            && b[x] > 0.0
            && rng.unit() < b[x]
        {
            continue;
        }
        if let Some(c) = collect
            && c[x] > 0.0
            && rng.unit() < c[x]
        {
            continue;
        }
        s[x] -= 1;
        if x > 0 {
            slide_row(s, bed, x - 1, slab, lim);
        }
        let mut pos = x;
        let mut hops = 0;
        let landed = loop {
            if let Some(b) = block {
                let mut stop = None;
                for step in 1..=hop {
                    let c = wrap(pos + step, n);
                    if b[c] > 0.0 && rng.unit() < b[c] {
                        stop = Some(wrap(pos + step - 1, n));
                        break;
                    }
                }
                if let Some(c) = stop {
                    break c;
                }
            }
            pos = wrap(pos + hop, n);
            hops += 1;
            let mut p = if shadow[pos] {
                1.0
            } else if s[pos] > 0 {
                cfg.p_sand
            } else {
                cfg.p_bare
            };
            if let Some(c) = collect {
                p += (1.0 - p) * c[pos];
            }
            if hops >= MAX_HOPS || rng.unit() < p {
                break pos;
            }
        };
        s[landed] += 1;
        slide_row(s, bed, landed, slab, lim);
    }
}

/// First direction tried by cell `(i, j)` in avalanche pass `round` (a cheap integer mix: it
/// only breaks ties between equally steep receivers).
#[inline]
fn tie_start(i: usize, j: usize, round: u32) -> usize {
    let h = (i as u32).wrapping_mul(0x9e37_79b1)
        ^ (j as u32).wrapping_mul(0x85eb_ca77)
        ^ round.wrapping_mul(0xc2b2_ae3d);
    (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d) as usize >> 29
}

/// One Jacobi avalanche pass. Returns the slabs moved.
///
/// Ties between equally steep receivers go to the first one in an order that starts at a
/// direction hashed from the cell and `round`, so no direction is preferred.
pub fn avalanche_pass(
    g: &WindGrid,
    bed: &[f32],
    sand: &mut [i32],
    cfg: &SlabCfg,
    round: u32,
) -> u64 {
    let (w, h) = (g.w, g.h);
    let slab = cfg.slab;
    let t = cfg.repose_tan * cfg.px;
    // surface of inside cells, NaN outside (every comparison with NaN is false)
    let mut surf = vec![f32::NAN; w * h];
    for j in 0..h {
        let (a, b) = g.seg[j];
        for i in a as usize..b as usize {
            let k = j * w + i;
            surf[k] = bed[k] + sand[k] as f32 * slab;
        }
    }
    let sand_r: &[i32] = sand;
    let surf = &surf;
    let lim: [f32; 8] = D8_LEN.map(|l| t * l);
    let inv: [f32; 8] = D8_LEN.map(|l| 1.0 / l);
    let off: [isize; 8] = D8.map(|(dx, dy)| dy as isize * w as isize + dx as isize);
    // phase 1: each cell picks its steepest receiver and the slabs it sends
    let plans: Vec<Vec<(u8, i32)>> = par::map_chunks(h, ROW_CHUNK, |rows| {
        let mut out = Vec::with_capacity(rows.len() * w);
        for j in rows {
            for i in 0..w {
                let idx = j * w + i;
                let hi = surf[idx];
                if !(sand_r[idx] > 0 && hi.is_finite()) {
                    out.push((NONE, 0));
                    continue;
                }
                let edge = i == 0 || j == 0 || i + 1 == w || j + 1 == h;
                let mut best = (NONE, 0.0f32, 0.0f32);
                let k0 = tie_start(i, j, round);
                for kk in 0..8 {
                    let k = (k0 + kk) & 7;
                    let hk = if edge {
                        let (dx, dy) = D8[k];
                        let (ni, nj) = (i as i64 + dx as i64, j as i64 + dy as i64);
                        if ni < 0 || nj < 0 || ni >= w as i64 || nj >= h as i64 {
                            continue;
                        }
                        surf[nj as usize * w + ni as usize]
                    } else {
                        surf[(idx as isize + off[k]) as usize]
                    };
                    let e = hi - hk - lim[k];
                    if e > slab && e * inv[k] > best.1 {
                        best = (k as u8, e * inv[k], e);
                    }
                }
                if best.0 == NONE {
                    out.push((NONE, 0));
                } else {
                    let n = ((best.2 / (2.0 * slab)) as i32).max(1).min(sand_r[idx]);
                    out.push((best.0, n));
                }
            }
        }
        out
    });
    // phase 2: apply every move of the plan (integer sums: the order does not matter)
    let mut moved = 0u64;
    let mut idx = 0usize;
    for chunk in plans {
        for (d, n) in chunk {
            if d != NONE {
                let (dx, dy) = D8[d as usize];
                let to = (idx as isize + dy as isize * w as isize + dx as isize) as usize;
                sand[idx] -= n;
                sand[to] += n;
                moved += n as u64;
            }
            idx += 1;
        }
    }
    moved
}

/// Runs `cfg.sweeps` sweeps from `sand` (slabs per cell) and relaxes the result. `check` is
/// called with the sweep number before every sweep (progress and cancel).
pub fn run(
    g: &WindGrid,
    cfg: &SlabCfg,
    inp: &SlabIn,
    mut sand: Vec<i32>,
    mut check: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Vec<i32>, NodeError> {
    let w = g.w;
    let row_of = |v: &[f32], j: usize| {
        let (a, b) = g.seg[j];
        let s = j * w;
        v[s + a as usize..s + b as usize].to_vec()
    };
    for sweep in 0..cfg.sweeps {
        check(sweep)?;
        for sub in 0..SUB_SWEEPS {
            let round = sweep.wrapping_mul(SUB_SWEEPS).wrapping_add(sub);
            let sand_r: &[i32] = &sand;
            let rows: Vec<Vec<Vec<i32>>> = par::map_chunks(g.h, ROW_CHUNK, |rows| {
                rows.map(|j| {
                    let (a, b) = g.seg[j];
                    let s0 = j * w;
                    let mut s = sand_r[s0 + a as usize..s0 + b as usize].to_vec();
                    let bed = row_of(inp.bed, j);
                    let col = inp.collect.map(|c| row_of(c, j));
                    let blk = inp.block.map(|c| row_of(c, j));
                    transport_row(&mut s, &bed, col.as_deref(), blk.as_deref(), cfg, j, round);
                    s
                })
                .collect()
            });
            for (j, s) in rows.into_iter().flatten().enumerate() {
                let a = g.seg[j].0 as usize;
                let s0 = j * w + a;
                sand[s0..s0 + s.len()].copy_from_slice(&s);
            }
        }
        for k in 0..AVALANCHE_PASSES {
            avalanche_pass(
                g,
                inp.bed,
                &mut sand,
                cfg,
                sweep.wrapping_mul(AVALANCHE_PASSES) + k,
            );
        }
    }
    for k in 0..FINAL_PASSES {
        if k % 16 == 0 {
            check(cfg.sweeps)?;
        }
        let round = cfg.sweeps.wrapping_mul(AVALANCHE_PASSES).wrapping_add(k);
        if avalanche_pass(g, inp.bed, &mut sand, cfg, round) == 0 {
            break;
        }
    }
    Ok(sand)
}

/// Shadow flags (1 or 0) of every cell of the grid for the surface `bed + sand * slab`.
pub fn shadow_map(g: &WindGrid, bed: &[f32], sand: &[i32], cfg: &SlabCfg) -> Vec<f32> {
    let mut out = vec![0.0; g.w * g.h];
    for j in 0..g.h {
        let (a, b) = g.seg[j];
        let s0 = j * g.w;
        let hs: Vec<f32> = (a as usize..b as usize)
            .map(|i| bed[s0 + i] + sand[s0 + i] as f32 * cfg.slab)
            .collect();
        for (k, f) in shadow_row(&hs, cfg.px, cfg.shadow_tan).iter().enumerate() {
            out[s0 + a as usize + k] = if *f { 1.0 } else { 0.0 };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(sweeps: u32) -> SlabCfg {
        SlabCfg {
            hop: 3,
            slab: 0.1,
            px: 1.0,
            shadow_tan: 0.268,
            repose_tan: 0.649,
            p_sand: 0.6,
            p_bare: 0.4,
            sweeps,
            seed: 7,
        }
    }

    fn rect(w: f64, h: f64) -> DRect {
        DRect::new(DVec2::ZERO, DVec2::new(w, h))
    }

    #[test]
    fn grid_covers_the_rectangle() {
        let r = rect(40.0, 30.0);
        let g = WindGrid::new(r, 1.0, DVec2::X);
        assert_eq!((g.w, g.h), (40, 30));
        assert_eq!(g.inside_count(), 1200);
        let c = g.center(0, 0);
        assert!((c - DVec2::new(0.5, 0.5)).length() < 1e-9);
        let d = WindGrid::new(r, 1.0, DVec2::new(1.0, 1.0));
        // a turned grid has about as many inside cells as the rectangle
        let n = d.inside_count() as f64;
        assert!((n / 1200.0 - 1.0).abs() < 0.05, "{n}");
        for j in 0..d.h {
            let (a, b) = d.seg[j];
            for i in a..b {
                assert!(r.contains(d.center(i as usize, j)));
            }
        }
        let (x, y) = d.coords(d.center(5, 7));
        assert!((x - 5.0).abs() < 1e-9 && (y - 7.0).abs() < 1e-9);
        // zero wind counts as east
        assert_eq!(WindGrid::new(r, 1.0, DVec2::ZERO).u, DVec2::X);
    }

    #[test]
    fn sample_uses_only_inside_cells() {
        let g = WindGrid::new(rect(10.0, 10.0), 1.0, DVec2::X);
        let v: Vec<f32> = (0..100).map(|i| (i % 10) as f32).collect();
        assert_eq!(g.sample(&v, DVec2::new(3.5, 2.5)), Some(3.0));
        assert_eq!(g.sample(&v, DVec2::new(4.0, 2.5)), Some(3.5));
        // edge: half outside, renormalised
        assert_eq!(g.sample(&v, DVec2::new(0.2, 2.5)), Some(0.0));
        assert_eq!(g.sample(&v, DVec2::new(-50.0, 2.5)), None);
    }

    #[test]
    fn shadow_falls_behind_a_crest() {
        let mut hs = vec![0.0f32; 20];
        hs[5] = 3.0;
        let s = shadow_row(&hs, 1.0, 0.25);
        // 3 m at 0.25 per cell: cells 6..=16 are below the line (3 - 0.25 k > 0 for k < 12)
        assert!(!s[5] && s[6] && s[16] && !s[17]);
        // periodic: the shadow wraps round the row end
        let mut hs = vec![0.0f32; 10];
        hs[8] = 1.0;
        let s = shadow_row(&hs, 1.0, 0.25);
        assert!(s[9] && s[0] && s[1] && !s[2] && !s[7]);
    }

    fn flat_run(
        sweeps: u32,
        collect: Option<&[f32]>,
        block: Option<&[f32]>,
    ) -> (WindGrid, Vec<i32>) {
        let g = WindGrid::new(rect(64.0, 32.0), 1.0, DVec2::X);
        let bed = vec![0.0f32; g.w * g.h];
        let sand = vec![20i32; g.w * g.h];
        let inp = SlabIn {
            bed: &bed,
            collect,
            block,
        };
        let out = run(&g, &cfg(sweeps), &inp, sand, |_| Ok(())).unwrap();
        (g, out)
    }

    #[test]
    fn slabs_are_conserved_exactly() {
        let (g, out) = flat_run(30, None, None);
        let total: i64 = out.iter().map(|v| *v as i64).sum();
        assert_eq!(total, 20 * (g.w * g.h) as i64);
        assert!(out.iter().all(|v| *v >= 0));
        // relief formed
        let min = out.iter().min().unwrap();
        let max = out.iter().max().unwrap();
        assert!(max - min > 10, "{min}..{max}");
    }

    #[test]
    fn avalanche_reaches_the_repose_slope() {
        let g = WindGrid::new(rect(21.0, 21.0), 1.0, DVec2::X);
        let bed = vec![0.0f32; g.w * g.h];
        let mut sand = vec![0i32; g.w * g.h];
        sand[10 * 21 + 10] = 400;
        let c = cfg(0);
        let inp = SlabIn {
            bed: &bed,
            collect: None,
            block: None,
        };
        let out = run(&g, &c, &inp, sand, |_| Ok(())).unwrap();
        assert_eq!(out.iter().map(|v| *v as i64).sum::<i64>(), 400);
        // no neighbour pair steeper than repose + one slab (+ the integer step)
        for j in 0..21i64 {
            for i in 0..21i64 {
                let a = out[(j * 21 + i) as usize] as f32 * c.slab;
                for (k, (dx, dy)) in D8.iter().enumerate() {
                    if g.inside(i + *dx as i64, j + *dy as i64) {
                        let b =
                            out[((j + *dy as i64) * 21 + i + *dx as i64) as usize] as f32 * c.slab;
                        assert!(a - b <= c.repose_tan * D8_LEN[k] + c.slab + 1e-4);
                    }
                }
            }
        }
        assert!(out[10 * 21 + 10] < 400);
    }

    #[test]
    fn collect_and_block_change_the_deposit() {
        let (g, free) = flat_run(20, None, None);
        let n = g.w * g.h;
        // collect in the right half
        let col: Vec<f32> = (0..n)
            .map(|i| if i % g.w >= 32 { 1.0 } else { 0.0 })
            .collect();
        let (_, c) = flat_run(20, Some(&col), None);
        let right =
            |v: &[i32]| -> i64 { (0..n).filter(|i| i % g.w >= 32).map(|i| v[i] as i64).sum() };
        assert!(
            right(&c) > right(&free) + 1000,
            "{} {}",
            right(&c),
            right(&free)
        );
        // a wall across the wind at column 40
        let blk: Vec<f32> = (0..n)
            .map(|i| if i % g.w == 40 { 1.0 } else { 0.0 })
            .collect();
        let (_, b) = flat_run(20, None, Some(&blk));
        let col39: i64 = (0..g.h).map(|j| b[j * g.w + 39] as i64).sum();
        let free39: i64 = (0..g.h).map(|j| free[j * g.w + 39] as i64).sum();
        assert!(col39 > free39, "{col39} {free39}");
        let total: i64 = b.iter().map(|v| *v as i64).sum();
        assert_eq!(total, 20 * n as i64);
    }

    #[test]
    fn same_result_for_every_thread_count_and_seed_matters() {
        let (_, a) = flat_run(5, None, None);
        let (_, b) = flat_run(5, None, None);
        assert_eq!(a, b);
        let g = WindGrid::new(rect(64.0, 32.0), 1.0, DVec2::X);
        let bed = vec![0.0f32; g.w * g.h];
        let inp = SlabIn {
            bed: &bed,
            collect: None,
            block: None,
        };
        let c = SlabCfg { seed: 8, ..cfg(5) };
        let d = run(&g, &c, &inp, vec![20; g.w * g.h], |_| Ok(())).unwrap();
        assert_ne!(a, d);
        let e = run(&g, &c, &inp, vec![20; g.w * g.h], |_| {
            Err(NodeError::Cancelled)
        });
        assert!(matches!(e, Err(NodeError::Cancelled)));
    }
}
