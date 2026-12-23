//! Pigment Transport (`weather.pigment_transport`, plan 3.18): colour moved by running water.
//!
//! `prepare` at the simulation resolution S (world plus 5 %), steady state, not time-stepped:
//!
//! 1. The height is flooded (`ops::flow::priority_flood`), routed (flats by the integer pass)
//!    and split over all lower neighbours with MFD weights (`ops::flow::routing::mfd_with`).
//!    Flow spread Adaptive (default since HR8): the exponent of each cell follows its steepest
//!    downslope gradient (Qin, Zhu, Pei, Li, Zhou and Yang 2007, IJGIS 21(4)); Fixed: the
//!    exponent "Flow focus" everywhere (the result before HR8). Cells are visited in Kahn's
//!    order, every cell before the cells it feeds.
//! 2. Every cell holds one unit of surface material with its colour. Water picks up the share
//!    `p = pickup * w` of it, where `w` is the `wear` input (or, without it, steepness).
//! 3. The load arriving at a cell settles with the share `d = 1 - exp(-px (1 + 9 s) / travel)`,
//!    where `s` is the `deposit` input (or flatness) and 1 in lakes. The rest, plus the cell's
//!    own pick-up, flows on. Load leaving the grid edge is counted as lost.
//!    A lake spreads what settles in it over its floor in proportion to the water depth.
//! 4. Loads carry mass and colour mass (mass times linear RGB) in f64, so colour mass is
//!    conserved exactly up to rounding: `sum((1 - p) C + D) + lost = sum(C)`.
//! 5. The visible colour of a cell is the mass-weighted mean of what lies there:
//!    `((1 - p) C + D_rgb) / ((1 - p) + D_mass)`. The state stores the share of moved material
//!    `a = D_mass / ((1 - p) + D_mass)` and `a` times its mean colour.
//!
//! Tile phase (every level): the state is brought onto the region by joint bilateral upsampling
//! guided by the full-resolution height ([`crate::jbu`]), and the input colour is blended with
//! it: `out = C (1 - k a) + k a Cd` (`k` = Strength). The input colour keeps all its detail.
//! Refine levels do the same from the state at S (the parent covers only its own region, so it
//! is not read).

use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{GlobalState, Node, SimState};
use terrane_core::ops::flow::priority_flood::{Flooded, Grid, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{Mfd, MfdExponent, Router, mfd_with, route};
use terrane_core::ops::gradient::slope;
use terrane_core::ops::{fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

use crate::common::{
    amount, angle, field_of, finite_copy, float_unit, guide_param, input, mask_on, metres, rgba_on,
    sim_res_param, tan_deg, values_on,
};
use crate::jbu;

static PARAMS: &[ParamSpec] = &[
    amount("pickup", "Pick-up", 0.35)
        .group("Transport")
        .mutation(0.3)
        .help("Share of the surface colour that running water takes along where wear is full."),
    metres(
        "travel",
        "Travel distance",
        (1.0, 100_000.0),
        (50.0, 5000.0),
        800.0,
    )
    .group("Transport")
    .mutation(0.3)
    .help("Mean distance pigment travels on steep ground before it settles."),
    angle("settle_slope", "Settling slope", 8.0)
        .group("Transport")
        .help("Pigment settles fast on ground flatter than this angle and in lakes."),
    ParamSpec::new(
        "flow_spread",
        "Flow spread",
        ParamKind::Enum {
            options: FLOW_SPREADS,
            default: "adaptive",
        },
    )
    .group("Transport")
    .help(
        "How water divides among the lower neighbours. Adaptive: the steeper the ground, the \
         more the flow keeps to the steepest way down; on flat ground it spreads widely. Fixed: \
         the same spread everywhere, set by Flow focus (the result before this option existed).",
    ),
    float_unit(
        "focus",
        "Flow focus",
        (0.5, 10.0),
        (0.8, 6.0),
        1.1,
        Unit::None,
    )
    .group("Transport")
    .visible_when(Cond::Is {
        param: "flow_spread",
        value: CondValue::Enum("fixed"),
    })
    .help(
        "With Flow spread Fixed: how strongly water follows the steepest way down. Higher \
         values give narrow trails.",
    ),
    amount("strength", "Strength", 1.0)
        .group("Look")
        .help("How much the moved pigment covers the colour. 0 keeps the input colour."),
    guide_param(),
    sim_res_param(),
];

/// Options of `flow_spread` (HR8; names in docs/names.md).
static FLOW_SPREADS: &[(&str, &str)] = &[("adaptive", "Adaptive"), ("fixed", "Fixed")];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Moves colour downhill the way running water moves sediment. Water picks up colour \
           where the ground wears away and lays it down on flats, in lakes and where sediment \
           settles. Works on any colour map or imported image.",
    // 2: HR8, adaptive MFD exponent by default.
    impl_version: 2,
    inputs: &[
        InputSpec::new("color", "Color", PortKind::Color),
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("wear", "Wear", PortKind::Mask).optional(),
        InputSpec::new("deposit", "Deposit", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("color", "Color", PortKind::Color),
        OutputSpec::new("pigment", "Pigment", PortKind::Mask),
    ],
    params: PARAMS,
    locality: Locality::Global {
        base_res: 512,
        default_res: 1024,
        max_res: 8192,
    },
    maskable: true,
    primary: Some(("color", "color")),
    cost: NodeCost {
        ns_per_px: 930.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 10,
    },
    ..NodeSpec::new("weather.pigment_transport", "Pigment Transport", "Weather")
};

/// Settings of the routing kernel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PigmentCfg {
    /// Share of the surface material picked up where the pick-up weight is 1.
    pub pickup: f32,
    /// Mean travel distance on steep ground (metres).
    pub travel_m: f64,
    /// `tan` of the settling slope.
    pub settle_tan: f32,
    /// MFD exponent of Flow spread Fixed.
    pub focus: f64,
}

/// The MFD exponent law of the parameters: [`MfdExponent::ADAPTIVE`], or `Fixed(focus)`.
pub fn flow_spread(p: &Params) -> Result<MfdExponent, NodeError> {
    Ok(match p.choice("flow_spread")? {
        "fixed" => MfdExponent::Fixed(PigmentCfg::of(p)?.focus),
        _ => MfdExponent::ADAPTIVE,
    })
}

impl PigmentCfg {
    /// The settings of a parameter set.
    pub fn of(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            pickup: p.float32("pickup")?.clamp(0.0, 1.0),
            travel_m: p.float("travel")?.clamp(1.0, 100_000.0),
            settle_tan: tan_deg(p.angle_deg("settle_slope")?),
            focus: p.float("focus")?.clamp(0.5, 10.0),
        })
    }
}

/// Result of [`route_pigment`].
#[derive(Clone, Debug)]
pub struct PigmentRun {
    /// Share of moved material per cell, `D_mass / ((1 - p) + D_mass)`.
    pub share: Vec<f32>,
    /// `share` times the mean colour of the moved material (linear RGB) per cell.
    pub moved_rgb: Vec<[f32; 3]>,
    /// Totals before: mass and colour mass (R, G, B) of all cells.
    pub total_in: [f64; 4],
    /// Totals after: material left in place plus material deposited.
    pub total_kept: [f64; 4],
    /// Load that left the grid at an edge.
    pub lost: [f64; 4],
}

/// The pick-up weight without a `wear` input: steepness from the settling slope up to 45°.
#[inline]
pub fn steep_weight(slope_tan: f32, settle_tan: f32) -> f32 {
    fmath::smoothstep(settle_tan, settle_tan.max(0.0) + 1.0, slope_tan)
}

/// The deposit weight without a `deposit` input: flatness below the settling slope.
#[inline]
pub fn flat_weight(slope_tan: f32, settle_tan: f32) -> f32 {
    1.0 - fmath::smoothstep(0.0, settle_tan.max(1e-4), slope_tan)
}

/// `Contract` error unless `len == n`.
pub fn check_len(what: &str, len: usize, n: usize) -> Result<(), NodeError> {
    if len == n {
        Ok(())
    } else {
        Err(NodeError::Contract(format!(
            "weather: `{what}` has {len} values, the grid needs {n}"
        )))
    }
}

/// Mass-weighted colour routing on the grid `w` x `h` with pixel size `px` (see the module
/// docs) with the fixed MFD exponent `cfg.focus` (Flow spread Fixed). `color` is linear RGBA
/// per cell; `wear` and `deposit` are optional 0..1 weights. Checks `cancelled` between the
/// stages and every 65,536 cells of the routing pass.
#[allow(clippy::too_many_arguments)]
pub fn route_pigment(
    height: &[f32],
    color: &[[f32; 4]],
    wear: Option<&[f32]>,
    deposit: Option<&[f32]>,
    w: u32,
    h: u32,
    px: f64,
    cfg: &PigmentCfg,
    cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<PigmentRun, NodeError> {
    let spread = MfdExponent::Fixed(cfg.focus);
    route_pigment_with(
        height, color, wear, deposit, w, h, px, cfg, spread, cancelled,
    )
}

/// [`route_pigment`] with the MFD exponent law `spread` (`cfg.focus` is not used).
#[allow(clippy::too_many_arguments)]
pub fn route_pigment_with(
    height: &[f32],
    color: &[[f32; 4]],
    wear: Option<&[f32]>,
    deposit: Option<&[f32]>,
    w: u32,
    h: u32,
    px: f64,
    cfg: &PigmentCfg,
    spread: MfdExponent,
    mut cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<PigmentRun, NodeError> {
    let grid = Grid::new(w, h)?;
    let n = grid.len();
    check_len("colour", color.len(), n)?;
    for (name, v) in [("wear", wear), ("deposit", deposit)] {
        if let Some(v) = v {
            check_len(name, v.len(), n)?;
        }
    }
    if !(px.is_finite() && px > 0.0) {
        return Err(NodeError::Contract(format!("pigment: pixel size {px}")));
    }
    let flood = priority_flood(height, grid, &Outlets::EDGES)?;
    cancelled()?;
    let (recv, _) = route(&flood.filled, grid, &Outlets::EDGES, &Router::D8)?;
    let graph = mfd_with(&flood.filled, &recv, &Outlets::EDGES, spread, px)?;
    let order = graph.order()?;
    cancelled()?;
    let region = Region::on_grid(px, 0, 0, w, h);
    let hf = Field::from_vec(FieldKind::Height, region, 1, height)?;
    let sl = slope(&hf, region)?;
    let pd = pickup_settle_shares(sl.data(), wear, deposit, &flood.lake, cfg, px);
    cancelled()?;
    let (mut dep, lost) = transport(&order, &graph, &pd, color, &mut cancelled)?;
    settle_lakes(&mut dep, &flood, height);
    cancelled()?;
    Ok(blend_shares(&dep, &pd, color, lost))
}

/// Settle rate gain on full deposit ground: the settle rate there is `1 + DEPOSIT_SETTLE_BOOST`
/// times the rate on bare slopes.
const DEPOSIT_SETTLE_BOOST: f64 = 9.0;

/// Cells of the routing pass between two cancel checks.
const CANCEL_STRIDE: usize = 65_536;

/// Cells per parallel chunk of the share pass.
const CHUNK: usize = 1 << 14;

/// The pick-up share `p` and the settle share `d` of every cell (step 2 and 3 of the module
/// doc). `slope` is the slope (tan) per cell, `lake` the lake id of the flood.
fn pickup_settle_shares(
    slope: &[f32],
    wear: Option<&[f32]>,
    deposit: Option<&[f32]>,
    lake: &[u32],
    cfg: &PigmentCfg,
    px: f64,
) -> Vec<(f32, f64)> {
    let rate0 = px / cfg.travel_m;
    let parts = par::map_chunks(slope.len(), CHUNK, |r| {
        r.map(|i| {
            let s = if slope[i].is_finite() { slope[i] } else { 0.0 };
            let wp = match wear {
                Some(v) => v[i].clamp(0.0, 1.0),
                None => steep_weight(s, cfg.settle_tan),
            };
            let wd = if lake[i] != 0 {
                1.0
            } else {
                match deposit {
                    Some(v) => v[i].clamp(0.0, 1.0),
                    None => flat_weight(s, cfg.settle_tan),
                }
            };
            let p = (cfg.pickup * wp).clamp(0.0, 1.0);
            let d = 1.0 - fmath::exp64(-rate0 * (1.0 + DEPOSIT_SETTLE_BOOST * wd as f64));
            (p, d)
        })
        .collect::<Vec<(f32, f64)>>()
    });
    parts.concat()
}

/// Linear RGB of a colour in f64; non-finite channels count as 0.
fn rgb(c: [f32; 4]) -> [f64; 3] {
    let f = |v: f32| if v.is_finite() { v as f64 } else { 0.0 };
    [f(c[0]), f(c[1]), f(c[2])]
}

/// Carry the loads (mass and colour mass) down the MFD graph in its order. Returns the
/// settled load per cell and the load lost over the grid edge.
fn transport(
    order: &[u32],
    graph: &Mfd,
    pd: &[(f32, f64)],
    color: &[[f32; 4]],
    cancelled: &mut impl FnMut() -> Result<(), NodeError>,
) -> Result<(Vec<[f64; 4]>, [f64; 4]), NodeError> {
    let n = pd.len();
    let mut load = vec![[0.0f64; 4]; n];
    let mut dep = vec![[0.0f64; 4]; n];
    let mut lost = [0.0f64; 4];
    for (k, &c) in order.iter().enumerate() {
        if k % CANCEL_STRIDE == 0 {
            cancelled()?;
        }
        let ci = c as usize;
        let (p, d) = pd[ci];
        let inn = load[ci];
        let col = rgb(color[ci]);
        let own = [
            p as f64,
            p as f64 * col[0],
            p as f64 * col[1],
            p as f64 * col[2],
        ];
        let mut out = [0.0f64; 4];
        for j in 0..4 {
            let settle = inn[j] * d;
            dep[ci][j] = settle;
            out[j] = inn[j] - settle + own[j];
        }
        let (to, wt) = graph.of(c);
        if to.is_empty() {
            for j in 0..4 {
                lost[j] += out[j];
            }
        } else {
            // the last receiver takes what is left, so no rounding of the f32 weights
            // makes or loses mass
            let mut sent = [0.0f64; 4];
            let last = to.len() - 1;
            for (k, (&t, &wv)) in to.iter().zip(wt).enumerate() {
                let l = &mut load[t as usize];
                for j in 0..4 {
                    let v = if k == last {
                        out[j] - sent[j]
                    } else {
                        out[j] * wv as f64
                    };
                    sent[j] += v;
                    l[j] += v;
                }
            }
        }
    }
    Ok((dep, lost))
}

/// A lake settles what it receives over its floor, in proportion to the water depth (the flat
/// routing inside a lake runs in parallel lines, which would show as hatching).
fn settle_lakes(dep: &mut [[f64; 4]], flood: &Flooded, height: &[f32]) {
    if flood.lakes.is_empty() {
        return;
    }
    let depth = |i: usize| (flood.filled[i] as f64 - height[i] as f64).max(0.0);
    let mut sum = vec![[0.0f64; 4]; flood.lakes.len()];
    let mut dsum = vec![0.0f64; flood.lakes.len()];
    for (i, d) in dep.iter().enumerate() {
        let id = flood.lake[i] as usize;
        if id != 0 {
            for j in 0..4 {
                sum[id - 1][j] += d[j];
            }
            dsum[id - 1] += depth(i);
        }
    }
    for (i, d) in dep.iter_mut().enumerate() {
        let id = flood.lake[i] as usize;
        if id != 0 && dsum[id - 1] > 0.0 {
            let f = depth(i) / dsum[id - 1];
            for j in 0..4 {
                d[j] = sum[id - 1][j] * f;
            }
        }
    }
}

/// The visible result (step 5 of the module doc): the share of moved material and its mean
/// colour per cell, with the mass totals.
fn blend_shares(
    dep: &[[f64; 4]],
    pd: &[(f32, f64)],
    color: &[[f32; 4]],
    lost: [f64; 4],
) -> PigmentRun {
    let n = dep.len();
    let mut share = vec![0.0f32; n];
    let mut moved_rgb = vec![[0.0f32; 3]; n];
    let mut total_in = [0.0f64; 4];
    let mut total_kept = [0.0f64; 4];
    for i in 0..n {
        let col = rgb(color[i]);
        let keep = 1.0 - pd[i].0 as f64;
        let d = dep[i];
        let cin = [1.0, col[0], col[1], col[2]];
        for j in 0..4 {
            total_in[j] += cin[j];
            total_kept[j] += keep * cin[j] + d[j];
        }
        let denom = keep + d[0];
        if denom > 0.0 && d[0] > 0.0 {
            share[i] = (d[0] / denom) as f32;
            moved_rgb[i] = [
                (d[1] / denom) as f32,
                (d[2] / denom) as f32,
                (d[3] / denom) as f32,
            ];
        }
    }
    PigmentRun {
        share,
        moved_rgb,
        total_in,
        total_kept,
        lost,
    }
}

/// The `prepare` result: share and moved colour at S (4 channels) and the height they were
/// computed on.
pub struct PigmentState {
    pub moved: Arc<Field>,
    pub guide: Arc<Field>,
}

impl SimState for PigmentState {
    fn bytes(&self) -> u64 {
        self.moved.bytes() + self.guide.bytes()
    }
    fn field(&self, id: &str) -> Option<&Field> {
        match id {
            "moved" => Some(&self.moved),
            "guide" => Some(&self.guide),
            _ => None,
        }
    }
}

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let cfg = PigmentCfg::of(ctx.p())?;
    let spread = flow_spread(ctx.p())?;
    let hf = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let r = hf.region;
    let h = finite_copy(hf);
    let col = rgba_on(
        ctx.field("color")
            .ok_or_else(|| NodeError::MissingInput("color".into()))?,
        r,
    );
    let wear = mask_on(ctx.field("wear"), r);
    let dep = mask_on(ctx.field("deposit"), r);
    let run = route_pigment_with(
        &h,
        &col,
        wear.as_deref(),
        dep.as_deref(),
        r.w,
        r.h,
        r.px,
        &cfg,
        spread,
        || ctx.cancelled(),
    )?;
    let mut moved = Field::with_channels(FieldKind::Color, r, 4);
    for (i, px) in moved.data_mut().chunks_exact_mut(4).enumerate() {
        px[0] = run.share[i];
        px[1..4].copy_from_slice(&run.moved_rgb[i]);
    }
    ctx.stat("pigment_lost_share", run.lost[0] / run.total_in[0].max(1.0));
    Ok(GlobalState::new(PigmentState {
        moved: Arc::new(moved),
        guide: Arc::new(field_of(FieldKind::Height, r, h)?),
    }))
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let strength = ctx.p().float32("strength")?.clamp(0.0, 1.0);
    let guide_m = ctx.p().float32("guide")?;
    let st = ctx
        .global::<PigmentState>()
        .ok_or_else(|| NodeError::Contract("weather.pigment_transport: no prepare state".into()))?;
    let (moved, guide) = (st.moved.clone(), st.guide.clone());
    let fine = values_on(input(ctx, "height")?, r);
    let base = rgba_on(input(ctx, "color")?, r);
    let up = jbu::upsample(&moved, &guide, &fine, r, guide_m)?;
    ctx.cancelled()?;
    let ud = up.data();
    let mut color = Field::with_channels(FieldKind::Color, r, 4);
    let mut pig = Field::new(FieldKind::Mask, r);
    let w = r.w as usize;
    par::for_rows_mut_n(&mut [&mut color, &mut pig], |rows, outs| {
        for (k, y) in rows.enumerate() {
            for x in 0..w {
                let i = y as usize * w + x;
                let a = ud[i * 4].clamp(0.0, 1.0);
                let ka = strength * a;
                let c = base[i];
                let o = (k * w + x) * 4;
                for j in 0..3 {
                    outs[0][o + j] = c[j] * (1.0 - ka) + strength * ud[i * 4 + 1 + j].max(0.0);
                }
                outs[0][o + 3] = c[3];
                outs[1][k * w + x] = a;
            }
        }
    });
    ctx.cancelled()?;
    ctx.set("color", color);
    ctx.set("pigment", pig);
    Ok(())
}

/// Pigment Transport.
pub struct PigmentTransport;

impl Node for PigmentTransport {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        prepare_impl(ctx)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::params::ParamKind;

    fn never() -> Result<(), NodeError> {
        Ok(())
    }

    fn cfg() -> PigmentCfg {
        PigmentCfg {
            pickup: 0.5,
            travel_m: 200.0,
            settle_tan: tan_deg(8.0),
            focus: 1.1,
        }
    }

    #[test]
    fn weights() {
        assert_eq!(steep_weight(0.0, 0.14), 0.0);
        assert_eq!(steep_weight(2.0, 0.14), 1.0);
        assert_eq!(flat_weight(0.0, 0.14), 1.0);
        assert_eq!(flat_weight(0.5, 0.14), 0.0);
        assert!(matches!(
            PARAMS.iter().find(|p| p.id == "guide").map(|p| p.kind),
            Some(ParamKind::Float {
                unit: Unit::Metres,
                ..
            })
        ));
        assert!(check_len("x", 3, 4).is_err());
        let c = PigmentCfg::of(&Params::defaults(PARAMS)).unwrap();
        assert_eq!(c.pickup, 0.35);
    }

    #[test]
    fn flow_spread_is_read() {
        use terrane_core::params::ParamValue;
        let p = Params::defaults(PARAMS);
        assert_eq!(flow_spread(&p).unwrap(), MfdExponent::ADAPTIVE);
        let raw = Params::new()
            .with("flow_spread", ParamValue::Enum("fixed".into()))
            .with("focus", ParamValue::Float(3.0));
        let p = Params::normalize(PARAMS, &raw).unwrap();
        assert_eq!(flow_spread(&p).unwrap(), MfdExponent::Fixed(3.0));
    }

    #[test]
    fn fixed_spread_is_route_pigment_bit_for_bit_and_adaptive_differs() {
        let (w, h) = (40u32, 36u32);
        let n = (w * h) as usize;
        let z: Vec<f32> = (0..n)
            .map(|i| {
                let (x, y) = ((i % w as usize) as f32, (i / w as usize) as f32);
                300.0 - 4.0 * ((x - 20.0).abs() + 0.5 * (y - 18.0).abs())
                    + ((x as u32 * 7 + y as u32) % 3) as f32 * 0.3
            })
            .collect();
        let col: Vec<[f32; 4]> = (0..n)
            .map(|i| [(i % 7) as f32 / 7.0, (i % 5) as f32 / 5.0, 0.3, 1.0])
            .collect();
        let bits = |r: &PigmentRun| -> Vec<u32> { r.share.iter().map(|v| v.to_bits()).collect() };
        let old = route_pigment(&z, &col, None, None, w, h, 10.0, &cfg(), never).unwrap();
        let fixed = route_pigment_with(
            &z,
            &col,
            None,
            None,
            w,
            h,
            10.0,
            &cfg(),
            MfdExponent::Fixed(cfg().focus),
            never,
        )
        .unwrap();
        assert_eq!(bits(&old), bits(&fixed));
        let adapt = route_pigment_with(
            &z,
            &col,
            None,
            None,
            w,
            h,
            10.0,
            &cfg(),
            MfdExponent::ADAPTIVE,
            never,
        )
        .unwrap();
        assert_ne!(bits(&old), bits(&adapt));
        for j in 0..4 {
            let after = adapt.total_kept[j] + adapt.lost[j];
            assert!((after - adapt.total_in[j]).abs() / adapt.total_in[j] < 1e-12);
        }
    }

    #[test]
    fn colour_mass_is_conserved_on_a_cone() {
        let (w, h) = (48u32, 40u32);
        let n = (w * h) as usize;
        let z: Vec<f32> = (0..n)
            .map(|i| {
                let (x, y) = (
                    (i % w as usize) as f32 - 20.0,
                    (i / w as usize) as f32 - 18.0,
                );
                400.0 - (x * x + y * y).sqrt() * 9.0 + ((i * 7919) % 13) as f32
            })
            .collect();
        let col: Vec<[f32; 4]> = (0..n)
            .map(|i| [(i % 7) as f32 / 7.0, (i % 5) as f32 / 5.0, 0.3, 1.0])
            .collect();
        let run = route_pigment(&z, &col, None, None, w, h, 10.0, &cfg(), never).unwrap();
        for j in 0..4 {
            let after = run.total_kept[j] + run.lost[j];
            assert!(
                (after - run.total_in[j]).abs() <= 1e-9 * run.total_in[j].max(1.0),
                "channel {j}: {} -> {after}",
                run.total_in[j]
            );
        }
        assert!(run.lost[0] > 0.0);
        assert!(run.share.iter().all(|v| (0.0..=1.0).contains(v)));
        // almost nothing is deposited on the summit, more at the foot
        let top = (18 * w + 20) as usize;
        assert!(run.share[top] < 0.01, "{}", run.share[top]);
        assert!(run.share.iter().any(|v| *v > 0.05));
    }

    #[test]
    fn bad_sizes_and_cancel() {
        let z = vec![0.0f32; 16];
        let col = vec![[0.0f32; 4]; 15];
        assert!(route_pigment(&z, &col, None, None, 4, 4, 1.0, &cfg(), never).is_err());
        let col = vec![[0.0f32; 4]; 16];
        assert!(route_pigment(&z, &col, Some(&[0.0; 3]), None, 4, 4, 1.0, &cfg(), never).is_err());
        assert!(route_pigment(&z, &col, None, None, 4, 4, 0.0, &cfg(), never).is_err());
        let r = route_pigment(&z, &col, None, None, 4, 4, 1.0, &cfg(), || {
            Err(NodeError::Cancelled)
        });
        assert!(matches!(r, Err(NodeError::Cancelled)));
    }
}
