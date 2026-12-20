//! Stream-power erosion with deposition on hierarchical routing: the `prepare` of Hydraulic
//! Erosion and Cut Deepen (plan 2.5 item 3, plan 3.11).
//!
//! **Levels.** The solve starts at a base level of at most `base_res` pixels across the world
//! (512) and doubles the resolution up to the simulation resolution S. The base level is the
//! same world lattice for every S that halves down to it, and its random routing numbers
//! (Rho8) are keyed on base-level world cells, so the main drainage is the same network at
//! S = 1024 and S = 4096. Every finer level starts from its own input plus the upsampled change
//! of the level below, and inherits the receivers of the level below
//! (`ops::flow::routing::inherit`): its streams are refined only locally.
//!
//! **One iteration** (Braun and Willett 2013; deposition after Davy and Lague 2009 and Yuan et
//! al. 2019, explicit in the sediment flux):
//!
//! 1. Route: base level: labelled priority-flood plus the integer flat pass (no epsilon), then
//!    Rho8 receivers of the filled surface; finer levels: inherited receivers.
//! 2. Drainage area `A` (m^2, weighted by the rain mask) by the stack accumulation.
//! 3. Implicit stream power (`n = 1`), receivers first:
//!    `h_i' = (h_i + F h_r') / (1 + F)`, `F = K dt A^m / d` when `h_i > h_r'`. `K dt` is
//!    dimensionless for `m = 0.5`, so the law does not depend on the pixel size. Standing water
//!    (a cell more than 1 cm below the flood level) does not cut.
//! 4. Deposition, donors first: the sediment flux `Qs` (m^3) arriving from the donors; the
//!    cell keeps `G Qs / A` metres of it, then adds its own wear to the flux. In lakes of the
//!    flood (cells below the flood level before the step) everything arriving settles up to
//!    the lake level; elsewhere a deposit never rises above half the way to the lowest donor
//!    (no new pits). What reaches an outlet leaves the map.
//!
//! The drainage area reported for lake cells is one cell: routing across a flat lake runs in
//! parallel lines that are not channels (the flow mask and the tile phase use this area).
//!
//! After the iterations of each level, `thermal_iterations` steps of the one-layer talus
//! relaxation. Cut Deepen sets `G = 0` and runs two collapse steps after every iteration.
//!
//! **Hillslope creep** (HR4, [`solve_with`] and [`crate::creep`]): with a creep coefficient
//! `K > 0`, every iteration ends (after the deposition, before the collapse) with the explicit
//! steps of the nonlinear creep law of Roering et al. (1999) on the cells whose drainage area is
//! below the channel area; outlets (edge and sea) take what creeps into them. With `K = 0`
//! nothing of this runs and the result is the same bits as [`solve`].
//!
//! **Bedrock floor and painted outlets** (HR9, [`solve_ext`] and [`StreamExtra`]): with a
//! bedrock field, no step cuts a cell below its floor `min(bedrock, input)` (the bedrock never
//! lifts the ground): the stream-power step clamps `h' = max(h', floor)`, the start of every
//! finer level is clamped, the creep and the relaxation move nothing out of a cell at its
//! floor and clamp after every step. Deposits may cover the bedrock. With an outlet mask,
//! cells above [`OUTLET_THRESHOLD`] are outlets of the priority-flood and of the creep,
//! together with the grid edge and the sea. Without both the result is the same bits as
//! [`solve_with`].
//!
//! **Sequential by nature** (plan 2.9): the flood, the stack and both stack passes follow one
//! global order on the calling thread; routing, the relaxation and the resampling use
//! `ops::par`. The result does not depend on the thread count.

use crate::common::{D8_LEN, bedrock_on, clamp_to_floor, finite_copy, floor_of, relax_floored};
use crate::creep::{self, CreepCfg, CreepGrid};
use crate::talus;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::flow::priority_flood::{Grid, NONE, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{HashKey, Receivers, Router, inherit, route};
use terrane_core::ops::fmath;
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::region::Region;

/// Settings of the solve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamCfg {
    /// `K dt` per iteration (dimensionless for `m = 0.5`).
    pub kdt: f64,
    /// Area exponent `m`.
    pub m: f64,
    /// Deposition coefficient `G` (0: no deposition).
    pub deposition: f64,
    /// Iterations at the base level.
    pub iterations: u32,
    /// Iterations at every finer level.
    pub fine_iterations: u32,
    /// Rest slope (tan) of the relaxation after each level.
    pub talus: f64,
    /// Relaxation steps after each level.
    pub thermal_iterations: u32,
    /// Cut Deepen: two collapse steps at `talus` after every iteration.
    pub collapse: bool,
    /// Seed of the Rho8 numbers.
    pub seed: u64,
    /// Resolution of the base level (pixels across the world).
    pub base_res: u32,
    /// Simulation resolution S (pixels across the world) of the input grid.
    pub sim_res: u32,
    /// Cells at or below this height are outlets (the sea).
    pub sea_level: f32,
}

/// Inputs of the solve, all on the prepare region at S.
#[derive(Clone, Copy)]
pub struct StreamIn<'a> {
    pub height: &'a Field,
    pub hardness: Option<&'a Field>,
    pub rain: Option<&'a Field>,
    pub area: Option<&'a Field>,
    pub loose: Option<&'a Field>,
}

/// Mask value above which a cell of the outlet mask is an outlet (HR9).
pub const OUTLET_THRESHOLD: f32 = 0.5;

/// Optional extras of the solve (HR9), on the prepare region at S or any grid that covers it.
#[derive(Clone, Copy, Default)]
pub struct StreamExtra<'a> {
    /// Bedrock heights (m): no step cuts below `min(bedrock, input)`. Non-finite: no floor.
    pub bedrock: Option<&'a Field>,
    /// Outlet mask: cells above [`OUTLET_THRESHOLD`] are outlets.
    pub outlets: Option<&'a Field>,
}

/// Result of the solve on the prepare region.
#[derive(Clone, Debug)]
pub struct StreamOut {
    pub region: Region,
    pub height: Vec<f32>,
    /// Natural log of the drainage area in m^2.
    pub ln_area: Vec<f32>,
    /// Unit vector (east, north) to the receiver; 0 at outlets.
    pub dir: Vec<[f32; 2]>,
    /// Sediment flux leaving each cell in the last iteration (m^3).
    pub sediment: Vec<f64>,
    /// Material moved by the relaxation (m).
    pub soil: Vec<f32>,
    /// Sediment that left through outlets over all iterations (m^3).
    pub exported: f64,
    /// Soil that crept into outlets over all iterations (m^3; 0 without creep).
    pub creep_exported: f64,
    /// True when the creep ran with fewer steps than its coefficient asks (see
    /// [`crate::creep::CreepPlan::saturated`]).
    pub creep_saturated: bool,
    /// Number of levels.
    pub levels: u32,
}

/// The factor between the base level and S: the largest power of two `f <= 64` with
/// `sim_res / f >= base_res` not exceeded by more than a factor 2.
pub fn base_factor(sim_res: u32, base_res: u32) -> u32 {
    let mut f = 1u32;
    while f < 64 && sim_res / f > base_res.max(1) {
        f *= 2;
    }
    f
}

/// The base region: the cells of the coarse grid (pixel size `p.px * f`) that lie wholly
/// inside `p`.
pub fn inner_coarse(p: &Region, f: u32) -> Region {
    let fi = f.max(1) as i64;
    let [ix, iy] = p.world_px();
    let x0 = -((-ix).div_euclid(fi));
    let y0 = -((-iy).div_euclid(fi));
    let x1 = (ix + p.w as i64).div_euclid(fi);
    let y1 = (iy + p.h as i64).div_euclid(fi);
    Region::on_grid(
        p.px * fi as f64,
        x0,
        y0,
        (x1 - x0).max(1) as u32,
        (y1 - y0).max(1) as u32,
    )
}

fn values_on(f: &Field, r: Region) -> Vec<f32> {
    finite_copy(&resample(f, r, Filter::Area))
}

/// Bedrock values on a level region (area average, as the input); non-finite: no floor.
fn bedrock_on_area(f: &Field, r: Region) -> Vec<f32> {
    bedrock_on(&resample(f, r, Filter::Area), r)
}

fn mask_or(f: Option<&Field>, r: Region, d: f32) -> Vec<f32> {
    match f {
        Some(f) => values_on(f, r).iter().map(|v| v.clamp(0.0, 1.0)).collect(),
        None => vec![d; r.pixel_count() as usize],
    }
}

/// Water depth (m) of a filled depression from which a cell counts as a lake.
const LAKE_DEPTH: f32 = 0.01;

/// One level's working data.
struct Level {
    region: Region,
    input: Vec<f32>,
    h: Vec<f32>,
    recv: Receivers,
    soil: Vec<f32>,
}

/// Run the solve. `cancel(progress)` is called before every iteration and between its steps
/// (route, drainage area, stream power, deposition, collapse), so a cancel stops within one step.
pub fn solve(
    inp: &StreamIn,
    cfg: &StreamCfg,
    cancel: &mut dyn FnMut(f32) -> Result<(), NodeError>,
) -> Result<StreamOut, NodeError> {
    solve_with(inp, cfg, &CreepCfg::OFF, cancel)
}

/// Soil creep above a floor: [`creep::run`] step by step, where a cell at its floor (bare
/// rock) neither gives nor takes soil, and `h = max(h, floor)` after every step.
#[allow(clippy::too_many_arguments)]
fn creep_floored(
    g: CreepGrid,
    h: &mut [f32],
    hill: &[bool],
    fixed: &[bool],
    area: &[f32],
    cfg: &CreepCfg,
    floor: &[f32],
    mut cancel: impl FnMut() -> Result<(), NodeError>,
) -> Result<f64, NodeError> {
    let plan = cfg.plan(g.px);
    if plan.steps == 0 || plan.c0 <= 0.0 {
        return Ok(0.0);
    }
    let mut hd: Vec<f64> = h.iter().map(|v| *v as f64).collect();
    let mut exported = 0.0;
    for _ in 0..plan.steps {
        cancel()?;
        let wt: Vec<f32> = (0..hd.len())
            .map(|i| {
                if hd[i] > floor[i] as f64 {
                    area[i]
                } else {
                    0.0
                }
            })
            .collect();
        let (n, e) = creep::step(g, &hd, hill, fixed, Some(&wt), plan.c0, cfg.critical)?;
        hd = n;
        for (v, f) in hd.iter_mut().zip(floor) {
            let f = *f as f64;
            if *v < f {
                *v = f;
            }
        }
        exported += e;
    }
    for (o, v) in h.iter_mut().zip(&hd) {
        *o = *v as f32;
    }
    Ok(exported)
}

/// [`solve`] with nonlinear hillslope creep between the channels (`creep`; off with `K = 0`).
/// `cancel` is also asked before every creep step.
pub fn solve_with(
    inp: &StreamIn,
    cfg: &StreamCfg,
    creep_cfg: &CreepCfg,
    cancel: &mut dyn FnMut(f32) -> Result<(), NodeError>,
) -> Result<StreamOut, NodeError> {
    solve_ext(inp, cfg, creep_cfg, &StreamExtra::default(), cancel)
}

/// [`solve_with`] with a bedrock floor and painted outlets (HR9, [`StreamExtra`]).
pub fn solve_ext(
    inp: &StreamIn,
    cfg: &StreamCfg,
    creep_cfg: &CreepCfg,
    extra: &StreamExtra,
    cancel: &mut dyn FnMut(f32) -> Result<(), NodeError>,
) -> Result<StreamOut, NodeError> {
    let p = inp.height.region;
    let f = base_factor(cfg.sim_res, cfg.base_res);
    let mut k = f.trailing_zeros();
    let mut base = inner_coarse(&p, f);
    if base.w < 4 || base.h < 4 {
        k = 0;
        base = p;
    }
    let total = (cfg.iterations + k * cfg.fine_iterations).max(1) as f32;
    let mut done = 0u32;
    let mut prev: Option<Level> = None;
    let mut exported = 0.0f64;
    let mut creep_exported = 0.0f64;
    let mut creep_saturated = false;
    let mut sediment = Vec::new();
    let mut last_area = Vec::new();
    for l in 0..=k {
        let region = base.refine(1 << l);
        let grid = Grid::of(&region)?;
        let n = grid.len();
        let px = region.px;
        let cell = px * px;
        let input = values_on(inp.height, region);
        let mut h = match &prev {
            None => input.clone(),
            Some(pl) => {
                let d: Vec<f32> = pl.h.iter().zip(&pl.input).map(|(a, b)| a - b).collect();
                let df = Field::from_vec(FieldKind::Scalar, pl.region, 1, &d)?;
                let up = resample(&df, region, Filter::CatmullRom);
                input.iter().zip(up.data()).map(|(a, b)| a + b).collect()
            }
        };
        // the floor of this level (HR9): the upsampled change never starts below it
        let floor: Option<Vec<f32>> = extra
            .bedrock
            .map(|b| floor_of(&bedrock_on_area(b, region), &input));
        if let Some(fl) = &floor {
            clamp_to_floor(&mut h, fl);
        }
        let hard = mask_or(inp.hardness, region, 0.0);
        let rain = mask_or(inp.rain, region, 1.0);
        let area = mask_or(inp.area, region, 1.0);
        let loose: Vec<f32> = match inp.loose {
            Some(f) => values_on(f, region).iter().map(|v| v.max(0.0)).collect(),
            None => vec![0.0; n],
        };
        let kdt: Vec<f64> = (0..n)
            .map(|i| {
                let ls = fmath::saturate(loose[i] / 10.0) as f64;
                cfg.kdt.max(0.0) * (1.0 - 0.8 * hard[i] as f64) * area[i] as f64 * (1.0 + 2.0 * ls)
            })
            .collect();
        let weight: Vec<f32> = rain.iter().map(|r| (*r as f64 * cell) as f32).collect();
        let mut sea: Vec<bool> = input.iter().map(|v| *v <= cfg.sea_level).collect();
        if let Some(o) = extra.outlets {
            // painted outlets (HR9) join the sea
            for (s, v) in sea.iter_mut().zip(values_on(o, region)) {
                *s |= v > OUTLET_THRESHOLD;
            }
        }
        let outlets = Outlets::edges_and_mask(&sea);
        let key = HashKey::for_region(cfg.seed, &region, 1 << l);
        let iters = if l == 0 {
            cfg.iterations
        } else {
            cfg.fine_iterations
        };
        let mut recv = Receivers {
            grid,
            recv: vec![NONE; n],
        };
        let mut soil = match &prev {
            None => vec![0.0f32; n],
            Some(pl) => {
                let sf = Field::from_vec(FieldKind::Scalar, pl.region, 1, &pl.soil)?;
                finite_copy(&resample(&sf, region, Filter::Bilinear))
            }
        };
        let tg = talus::Grid {
            w: grid.w as usize,
            h: grid.h as usize,
            px,
        };
        let cg = CreepGrid {
            w: grid.w as usize,
            h: grid.h as usize,
            px,
        };
        let creep_on = creep_cfg.is_on();
        // outlets of the creep: the grid edge and the sea (as the routing's outlets)
        let creep_fixed: Vec<bool> = if creep_on {
            (0..n)
                .map(|i| {
                    let (x, y) = (i % cg.w, i / cg.w);
                    sea[i] || x == 0 || y == 0 || x + 1 == cg.w || y + 1 == cg.h
                })
                .collect()
        } else {
            Vec::new()
        };
        creep_saturated |= creep_on && creep_cfg.plan(px).saturated;
        for it in 0..iters.max(1) {
            cancel(done as f32 / total)?;
            done += 1;
            // 1. route
            let filled = match &prev {
                None => {
                    let fl = priority_flood(&h, grid, &outlets)?;
                    recv = route(&fl.filled, grid, &outlets, &Router::Rho8(key))?.0;
                    fl.filled
                }
                Some(pl) => {
                    let inh = inherit(
                        &h,
                        &region,
                        &outlets,
                        &pl.recv,
                        &pl.region,
                        &Router::Rho8(key),
                    )?;
                    recv = inh.receivers;
                    inh.flood.filled
                }
            };
            if it >= iters {
                break;
            }
            cancel(done as f32 / total)?;
            // 2. drainage area
            let stack = recv.stack()?;
            let acc = recv.accumulate(&stack, Some(&weight))?;
            cancel(done as f32 / total)?;
            // 3. implicit stream power, receivers first
            let mut hn = h.clone();
            for &c in &stack {
                let c = c as usize;
                let r = recv.recv[c];
                if r == NONE {
                    continue;
                }
                let hc = h[c] as f64;
                let hr = hn[r as usize] as f64;
                // standing water in a lake does not cut
                if hc <= hr || kdt[c] <= 0.0 || filled[c] > h[c] + LAKE_DEPTH {
                    continue;
                }
                let kdir = grid.direction(c as u32, r).unwrap_or(0);
                let d = px * D8_LEN[kdir];
                let a = acc[c].max(0.0) as f64;
                let am = if cfg.m == 0.5 {
                    a.sqrt()
                } else {
                    fmath::powf64(a, cfg.m)
                };
                let fk = kdt[c] * am / d;
                hn[c] = ((hc + fk * hr) / (1.0 + fk)) as f32;
                if let Some(fl) = &floor {
                    // no cut below the bedrock (HR9)
                    hn[c] = hn[c].max(fl[c]);
                }
            }
            cancel(done as f32 / total)?;
            // 4. deposition, donors first
            let mut qs_in = vec![0.0f64; n];
            let mut sed = vec![0.0f64; n];
            for &c in stack.iter().rev() {
                let c = c as usize;
                let e = (h[c] - hn[c]).max(0.0) as f64;
                // only the arriving sediment settles here; the cell's own wear leaves
                let mut qs = qs_in[c];
                if cfg.deposition > 0.0 && qs > 0.0 && area[c] > 0.0 {
                    let lake = filled[c] > h[c] + LAKE_DEPTH;
                    let cap = if lake {
                        (filled[c] - hn[c]) as f64
                    } else {
                        let mut md = f32::INFINITY;
                        for kk in 0..8 {
                            if let Some(j) = grid.neighbour(c as u32, kk)
                                && recv.recv[j as usize] == c as u32
                            {
                                md = md.min(hn[j as usize]);
                            }
                        }
                        if md.is_finite() {
                            ((md - hn[c]) as f64 * 0.5).max(0.0)
                        } else {
                            0.0
                        }
                    };
                    let frac = if lake {
                        1.0
                    } else {
                        (cfg.deposition * area[c] as f64 * cell / (acc[c] as f64).max(cell))
                            .min(1.0)
                    };
                    let dep = (frac * qs / cell).min(cap).max(0.0);
                    hn[c] += dep as f32;
                    qs = (qs - dep * cell).max(0.0);
                }
                qs += e * cell;
                sed[c] = qs;
                let r = recv.recv[c];
                if r == NONE {
                    exported += qs;
                } else {
                    qs_in[r as usize] += qs;
                }
            }
            // 5. nonlinear hillslope creep between the channels (HR4)
            if creep_on {
                let hill: Vec<bool> = acc
                    .iter()
                    .map(|a| (*a as f64) < creep_cfg.channel_area)
                    .collect();
                creep_exported += match &floor {
                    None => creep::run(
                        cg,
                        &mut hn,
                        &hill,
                        &creep_fixed,
                        Some(&area),
                        creep_cfg,
                        || cancel(done as f32 / total),
                    )?,
                    Some(fl) => creep_floored(
                        cg,
                        &mut hn,
                        &hill,
                        &creep_fixed,
                        &area,
                        creep_cfg,
                        fl,
                        || cancel(done as f32 / total),
                    )?,
                };
            }
            // lakes route in parallel lines: they carry no channel downstream of here
            let mut acc = acc;
            for (c, a) in acc.iter_mut().enumerate() {
                if filled[c] > h[c] + LAKE_DEPTH {
                    *a = a.min(cell as f32);
                }
            }
            h = hn;
            if cfg.collapse {
                cancel(done as f32 / total)?;
                h = match &floor {
                    None => talus::relax(
                        tg,
                        &h,
                        cfg.talus,
                        0.2,
                        Some(&area),
                        2,
                        Some(&mut soil),
                        |_| cancel(done as f32 / total),
                    )?,
                    Some(fl) => relax_floored(
                        tg,
                        &h,
                        cfg.talus,
                        0.2,
                        Some(&area),
                        2,
                        fl,
                        Some(&mut soil),
                        |_| cancel(done as f32 / total),
                    )?,
                };
            }
            sediment = sed;
            last_area = acc;
        }
        if cfg.thermal_iterations > 0 {
            h = match &floor {
                None => talus::relax(
                    tg,
                    &h,
                    cfg.talus,
                    0.2,
                    None,
                    cfg.thermal_iterations,
                    Some(&mut soil),
                    |_| cancel(done as f32 / total),
                )?,
                Some(fl) => relax_floored(
                    tg,
                    &h,
                    cfg.talus,
                    0.2,
                    None,
                    cfg.thermal_iterations,
                    fl,
                    Some(&mut soil),
                    |_| cancel(done as f32 / total),
                )?,
            };
        }
        prev = Some(Level {
            region,
            input,
            h,
            recv,
            soil,
        });
    }
    let fin = prev.ok_or_else(|| NodeError::Failed("stream: no level".into()))?;
    // onto the prepare region: unchanged outside the finest level
    let n = p.pixel_count() as usize;
    let mut height = finite_copy(inp.height);
    let mut ln_area = vec![fmath::ln64(p.px * p.px) as f32; n];
    let mut dir = vec![[0.0f32; 2]; n];
    let mut sed_out = vec![0.0f64; n];
    let mut soil = vec![0.0f32; n];
    let [ox, oy] = p.offset_of(&fin.region).ok_or_else(|| {
        NodeError::Contract("stream: the finest level is not inside the prepare region".into())
    })?;
    let fw = fin.region.w as usize;
    let grid = fin.recv.grid;
    for (i, hv) in fin.h.iter().enumerate() {
        let (x, y) = (i % fw, i / fw);
        let o = (oy as usize + y) * p.w as usize + ox as usize + x;
        height[o] = *hv;
        if let Some(a) = last_area.get(i) {
            ln_area[o] = fmath::ln64((*a as f64).max(1e-6)) as f32;
        }
        if let Some(s) = sediment.get(i) {
            sed_out[o] = *s;
        }
        soil[o] = fin.soil[i];
        let r = fin.recv.recv[i];
        if r != NONE
            && let Some(k) = grid.direction(i as u32, r)
        {
            let d = crate::common::D8[k];
            let l = D8_LEN[k] as f32;
            dir[o] = [d.0 as f32 / l, d.1 as f32 / l];
        }
    }
    Ok(StreamOut {
        region: p,
        height,
        ln_area,
        dir,
        sediment: sed_out,
        soil,
        exported,
        creep_exported,
        creep_saturated,
        levels: k + 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn never(_: f32) -> Result<(), NodeError> {
        Ok(())
    }

    /// A tilted, bumpy plane: valleys form along the slope.
    pub fn terrain(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (xf, yf) = (x as f32, y as f32);
            200.0
                + yf * 3.0
                + 25.0 * fmath::sin(xf * 0.31) * fmath::cos(yf * 0.17)
                + 10.0 * fmath::sin(xf * 0.07 + yf * 0.11)
        })
    }

    fn cfg(sim_res: u32) -> StreamCfg {
        StreamCfg {
            kdt: 0.003,
            m: 0.5,
            deposition: 1.0,
            iterations: 12,
            fine_iterations: 3,
            talus: 0.8,
            thermal_iterations: 2,
            collapse: false,
            seed: 7,
            base_res: 32,
            sim_res,
            sea_level: -1e9,
        }
    }

    #[test]
    fn base_factor_and_inner_region() {
        assert_eq!(base_factor(512, 512), 1);
        assert_eq!(base_factor(1024, 512), 2);
        assert_eq!(base_factor(4096, 512), 8);
        assert_eq!(base_factor(100, 512), 1);
        let p = Region::on_grid(1.0, -5, -3, 70, 66);
        let b = inner_coarse(&p, 4);
        assert_eq!(b.world_px(), [-1, 0]);
        assert!(p.contains_region(&b.refine(4)));
    }

    #[test]
    fn erodes_valleys_and_deposits_with_levels() {
        let p = Region::on_grid(8.0, -3, -3, 70, 70);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let out = solve(&inp, &cfg(64), &mut never).unwrap();
        assert_eq!(out.levels, 2);
        assert_eq!(out.height.len(), 70 * 70);
        assert!(out.height.iter().all(|v| v.is_finite()));
        let wear: f64 = out
            .height
            .iter()
            .zip(h.data())
            .map(|(a, b)| (*b - *a).max(0.0) as f64)
            .sum();
        let dep: f64 = out
            .height
            .iter()
            .zip(h.data())
            .map(|(a, b)| (*a - *b).max(0.0) as f64)
            .sum();
        assert!(wear > 10.0, "wear {wear}");
        assert!(dep > 0.0, "deposit {dep}");
        let big = out.ln_area.iter().cloned().fold(f32::MIN, f32::max);
        assert!(big > fmath::ln(500.0 * 8.0 * 8.0), "largest area {big}");
        assert!(out.dir.iter().any(|d| d[0] != 0.0 || d[1] != 0.0));
        // no deposition (one level, so no upsampled change): only wear
        let c = StreamCfg {
            deposition: 0.0,
            thermal_iterations: 0,
            ..cfg(32)
        };
        let o2 = solve(&inp, &c, &mut never).unwrap();
        assert!(
            o2.height.iter().zip(h.data()).all(|(a, b)| *a <= *b + 1e-3),
            "no deposit without deposition"
        );
    }

    /// The solve asks `cancel` between the steps of every iteration (route, drainage area,
    /// stream power, deposition, collapse), not only once per iteration.
    #[test]
    fn cancel_is_asked_between_the_steps_of_an_iteration() {
        let p = Region::on_grid(8.0, 0, 0, 66, 66);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let count = |c: &StreamCfg| {
            let mut n = 0u32;
            solve(&inp, c, &mut |_| {
                n += 1;
                Ok(())
            })
            .unwrap();
            n
        };
        let plain = StreamCfg {
            thermal_iterations: 0,
            ..cfg(64)
        };
        let collapse = StreamCfg {
            collapse: true,
            ..plain
        };
        let iters = plain.iterations.max(1);
        // 4 checks per plain iteration, 5 (+ one per collapse step) with the collapse
        assert!(count(&plain) >= 4 * iters, "{}", count(&plain));
        assert!(count(&collapse) >= 7 * iters, "{}", count(&collapse));
    }

    /// HR4: creep off gives the bits of `solve`; creep on smooths the hillslopes (smaller
    /// Laplacian roughness away from the channels), exports soil at the edge, and gives the same
    /// bits for 1 and 4 threads.
    #[test]
    fn creep_off_is_the_same_bits_and_creep_on_smooths_hillslopes() {
        let p = Region::on_grid(8.0, -3, -3, 70, 70);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let c = cfg(64);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        let plain = solve(&inp, &c, &mut never).unwrap();
        let off = solve_with(&inp, &c, &CreepCfg::OFF, &mut never).unwrap();
        assert_eq!(bits(&plain.height), bits(&off.height));
        assert_eq!(off.creep_exported, 0.0);
        let cc = CreepCfg {
            k: 0.02,
            critical: 0.7,
            years: 10_000.0,
            channel_area: 50.0 * 64.0,
            max_steps: 32,
        };
        let go = || solve_with(&inp, &c, &cc, &mut never).unwrap();
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let on = pool(1).install(go);
        let on4 = pool(4).install(go);
        assert_eq!(bits(&on.height), bits(&on4.height));
        assert!(on.height.iter().all(|v| v.is_finite()));
        assert!(on.creep_exported > 0.0, "{}", on.creep_exported);
        let rough = |v: &[f32]| {
            let w = 70usize;
            let mut s = 0.0f64;
            let mut n = 0;
            for y in 2..68 {
                for x in 2..68 {
                    let i = y * w + x;
                    if (on.ln_area[i] as f64) < fmath::ln64(cc.channel_area) {
                        let l = v[i - 1] + v[i + 1] + v[i - w] + v[i + w] - 4.0 * v[i];
                        s += l.abs() as f64;
                        n += 1;
                    }
                }
            }
            s / n.max(1) as f64
        };
        let (r_off, r_on) = (rough(&off.height), rough(&on.height));
        assert!(r_on < 0.8 * r_off, "roughness {r_on} vs {r_off}");
    }

    #[test]
    fn same_bits_for_1_and_4_threads_and_cancel() {
        let p = Region::on_grid(8.0, 0, 0, 66, 66);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let go = || solve(&inp, &cfg(64), &mut never).unwrap();
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let a = pool(1).install(go);
        let b = pool(4).install(go);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&a.height), bits(&b.height));
        assert_eq!(bits(&a.ln_area), bits(&b.ln_area));
        let mut n = 0;
        let r = solve(&inp, &cfg(64), &mut |_| {
            n += 1;
            if n > 3 {
                Err(NodeError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert!(matches!(r, Err(NodeError::Cancelled)));
    }

    /// HR9: with a bedrock 3 m below the input no cell drops more than 3 m (without it some
    /// do), and deposits still rise above it.
    #[test]
    fn bedrock_floor_holds() {
        let p = Region::on_grid(8.0, -3, -3, 70, 70);
        let h = terrain(p);
        let inp = StreamIn {
            height: &h,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let c = StreamCfg {
            kdt: 0.01,
            ..cfg(64)
        };
        let bed = Field::from_fn(FieldKind::Height, p, |x, y, _| {
            h.get(x, y, 0).unwrap_or(0.0) - 3.0
        });
        let extra = StreamExtra {
            bedrock: Some(&bed),
            outlets: None,
        };
        let cc = CreepCfg {
            k: 0.02,
            critical: 0.7,
            years: 10_000.0,
            channel_area: 50.0 * 64.0,
            max_steps: 32,
        };
        let drop = |o: &StreamOut| {
            o.height
                .iter()
                .zip(h.data())
                .map(|(a, b)| b - a)
                .fold(f32::MIN, f32::max)
        };
        let free = solve_with(&inp, &c, &cc, &mut never).unwrap();
        assert!(
            drop(&free) > 3.5,
            "the test needs deeper cuts: {}",
            drop(&free)
        );
        let go = || solve_ext(&inp, &c, &cc, &extra, &mut never).unwrap();
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let held = pool(1).install(go);
        let held4 = pool(4).install(go);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&held.height), bits(&held4.height));
        assert!(drop(&held) <= 3.0 + 1e-3, "dropped {}", drop(&held));
        assert!(held.height.iter().zip(h.data()).any(|(a, b)| a > b));
        // the default extras give the bits of solve_with
        let none = solve_ext(&inp, &c, &cc, &StreamExtra::default(), &mut never).unwrap();
        assert_eq!(bits(&none.height), bits(&free.height));
    }

    /// HR9: a closed bowl drains into a painted outlet in its centre: the drainage area there
    /// becomes large, where without the outlet the bowl is a lake.
    #[test]
    fn painted_outlet_drains_a_closed_basin() {
        let p = Region::on_grid(8.0, 0, 0, 64, 64);
        let bowl = Field::from_fn(FieldKind::Height, p, |x, y, _| {
            let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
            100.0 + 0.05 * (dx * dx + dy * dy) + 2.0 * fmath::sin(x as f32 * 0.9)
        });
        let mask = Field::from_fn(FieldKind::Mask, p, |x, y, _| {
            let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
            if dx * dx + dy * dy < 9.0 { 1.0 } else { 0.0 }
        });
        let inp = StreamIn {
            height: &bowl,
            hardness: None,
            rain: None,
            area: None,
            loose: None,
        };
        let c = StreamCfg {
            iterations: 4,
            thermal_iterations: 0,
            ..cfg(32)
        };
        let extra = StreamExtra {
            bedrock: None,
            outlets: Some(&mask),
        };
        let closed = solve(&inp, &c, &mut never).unwrap();
        let open = solve_ext(&inp, &c, &CreepCfg::OFF, &extra, &mut never).unwrap();
        // the largest area of the cells next to the outlet
        let ring = |o: &StreamOut| {
            (0..64 * 64)
                .filter(|i| {
                    let (dx, dy) = ((i % 64) as f32 - 31.5, (i / 64) as f32 - 31.5);
                    let r2 = dx * dx + dy * dy;
                    (9.0..30.0).contains(&r2)
                })
                .map(|i| o.ln_area[i])
                .fold(f32::MIN, f32::max)
        };
        let cell = fmath::ln(64.0);
        assert!(ring(&closed) <= cell + 1e-3, "closed: {}", ring(&closed));
        assert!(ring(&open) > cell + 3.0, "open: {}", ring(&open));
        // directions point into the outlet, which has none
        let centre = 32 * 64 + 32;
        assert_eq!(open.dir[centre], [0.0, 0.0]);
    }
}
