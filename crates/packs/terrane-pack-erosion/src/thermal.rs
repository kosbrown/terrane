//! Thermal Erosion and Talus Apron: Global nodes on the two-layer integer kernel
//! ([`crate::talus`], plan 3.11).
//!
//! - `prepare` runs all `iterations` at S on the CPU: bedrock and debris layers, exact mass
//!   outside removal areas. The state keeps the input and the change of the surface at S, the
//!   debris depth, the bedrock wear and the debris flux.
//! - Tile phase on the world pixel grid. At the pixel size of S (and for engine levels that are
//!   not the final one) the result is `input + change`, sampled on the world lattice. On a
//!   final level finer than S the node adds the change to its own input and runs
//!   `talus_detail` steps in a local pyramid at 1/4, 1/2 and full resolution (`align_px` 4);
//!   the change of a coarse level is carried to the next one bilinearly. GP4b attaches a GPU
//!   kernel to this tile phase; the parameter ids are stable and `impl_version` is raised on
//!   any change of the result.

use crate::common::{
    angle, box_down, compass, crop_vec, depth_on, field_of, finite_copy, flag, input, int,
    local_levels, mask_on, mask_set, metres, number, onto, onto_linear, same_px, sim_res_param,
    soft_mask, tan_deg, up_linear,
};
use crate::talus::{self, Grid, Layers, Mode, ThermalCfg, from_q};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState, StructuralTest};
use terrane_core::ops::fmath;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Local pyramid factors of the tile phase (plan 3.11: 1/4, 1/2, full).
const LEVELS: [u32; 3] = [4, 2, 1];
/// Debris mask above which a pixel counts as part of an apron (rule 4 structural test).
pub const DEBRIS_THRESHOLD: f32 = 0.5;

/// The two variants of this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Thermal,
    TalusApron,
}

static MODES: &[(&str, &str)] = &[("talus", "Talus"), ("collapse", "Collapse")];

/// Collapse does not weather the rock, and without Erode bedrock no rock breaks.
const WEATHERS: Cond = Cond::All(&[
    Cond::Is {
        param: "mode",
        value: CondValue::Enum("talus"),
    },
    Cond::Is {
        param: "erode_bedrock",
        value: CondValue::Bool(true),
    },
]);

static THERMAL_PARAMS: &[ParamSpec] = &[
    int("iterations", "Iterations", 1, 2000, 80)
        .group("Solve")
        .help("Steps at the simulation resolution. More steps let material travel further.")
        .mutation(0.3),
    angle("talus", "Talus angle", 33.0)
        .group("Solve")
        .help("Steepest slope loose material keeps.")
        .mutation(0.1),
    int("talus_detail", "Detail steps", 0, 16, 4)
        .group("Detail")
        .help("Steps at each finer level above the simulation resolution. 0 adds no detail."),
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: MODES,
            default: "talus",
        },
    )
    .group("Solve")
    .help("Talus: steep rock weathers slowly into debris. Collapse: steep rock falls at once."),
    flag("erode_bedrock", "Erode bedrock", true)
        .group("Solve")
        .help("Off: the bedrock stays as it is and only the debris input moves."),
    number("weathering", "Weathering", (0.0, 1.0), (0.05, 1.0), 0.5)
        .group("Solve")
        .visible_when(WEATHERS)
        .help("How fast steep rock turns into debris in Talus mode."),
    number("rate", "Rate", (0.01, 0.2), (0.05, 0.2), 0.15)
        .group("Solve")
        .help("Share of the extra slope that moves per step."),
    number("anisotropy", "Anisotropy", (0.0, 1.0), (0.0, 1.0), 0.0)
        .group("Direction")
        .help("How much the material prefers to move in the direction below."),
    angle("direction", "Direction", 90.0)
        .group("Direction")
        .visible_when(Cond::Greater {
            param: "anisotropy",
            value: 0.0,
        })
        .help("Preferred direction of motion, in degrees clockwise from north."),
    number("removal_rate", "Removal rate", (0.0, 1.0), (0.0, 1.0), 0.5)
        .group("Solve")
        .help("Share of the debris taken away per step where the removal mask is full."),
    metres("mask_depth", "Mask depth", (0.01, 1000.0), (0.5, 50.0), 5.0)
        .group("Masks")
        .help("Debris or wear depth that gives a full mask."),
    sim_res_param(),
];

static APRON_PARAMS: &[ParamSpec] = &[
    int("iterations", "Iterations", 1, 2000, 100)
        .group("Solve")
        .help("Steps at the simulation resolution.")
        .mutation(0.3),
    angle("cliff_angle", "Cliff angle", 50.0)
        .group("Solve")
        .help("Only rock steeper than this sheds debris.")
        .mutation(0.1),
    angle("talus", "Talus angle", 34.0)
        .group("Solve")
        .help("Slope of the debris aprons.")
        .mutation(0.1),
    int("talus_detail", "Detail steps", 0, 16, 4)
        .group("Detail")
        .help("Steps at each finer level above the simulation resolution."),
    number("weathering", "Weathering", (0.0, 1.0), (0.05, 1.0), 0.5)
        .group("Solve")
        .help("How fast the cliffs shed debris."),
    metres("mask_depth", "Mask depth", (0.01, 1000.0), (0.5, 50.0), 5.0)
        .group("Masks")
        .help("Debris depth that gives a full mask."),
    sim_res_param(),
];

const GLOBAL: Locality = Locality::Global {
    base_res: 512,
    default_res: 1024,
    max_res: 8192,
};

pub static THERMAL_SPEC: NodeSpec = NodeSpec {
    help: "Steep rock breaks into debris that slides down until it rests at the talus angle. \
           The rock and the debris are kept as two layers. Material is never lost, except \
           in removal areas.",
    params: THERMAL_PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("debris", "Debris", PortKind::Height)
            .optional()
            .combine(Combine::Add),
        InputSpec::new("area", "Area", PortKind::Mask).optional(),
        InputSpec::new("removal", "Removal", PortKind::Mask).optional(),
        InputSpec::new("masks", "Masks", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("debris", "Debris", PortKind::Height),
        OutputSpec::new("wear", "Wear", PortKind::Mask),
        OutputSpec::new("soil_flow", "Soil flow", PortKind::Mask),
        OutputSpec::new("masks", "Masks", PortKind::Masks),
    ],
    locality: GLOBAL,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 8100.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 10,
    },
    // 2: weathering measures the excess on the bedrock (GP4b, see `talus`)
    impl_version: 2,
    ..NodeSpec::new("erosion.thermal_erosion", "Thermal Erosion", "erosion")
};

pub static APRON_SPEC: NodeSpec = NodeSpec {
    help: "Cliffs steeper than the cliff angle shed debris. The debris piles up below them as \
           aprons at the talus angle. Gentle slopes do not change.",
    params: APRON_PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("area", "Area", PortKind::Mask).optional(),
        InputSpec::new("masks", "Masks", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("debris", "Debris", PortKind::Height),
        OutputSpec::new("masks", "Masks", PortKind::Masks),
    ],
    locality: GLOBAL,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 5700.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 8,
    },
    // 2: weathering measures the excess on the bedrock (GP4b, see `talus`)
    impl_version: 2,
    ..NodeSpec::new("erosion.talus_apron", "Talus Apron", "erosion")
};

/// The `prepare` result.
#[derive(Clone)]
pub struct ThermalState {
    /// The input at S on the prepare region.
    pub in_s: Arc<Field>,
    /// Change of the surface at S (m).
    pub delta: Arc<Field>,
    /// Debris depth at S (m).
    pub debris: Arc<Field>,
    /// Bedrock lowered (m).
    pub wear: Arc<Field>,
    /// Debris that left each cell, summed over the steps (m).
    pub soil: Arc<Field>,
    /// Mass change in quanta (0 outside removal areas) and removed quanta.
    pub mass_change_q: i128,
    pub removed_q: i64,
}

impl SimState for ThermalState {
    fn bytes(&self) -> u64 {
        [
            &self.in_s,
            &self.delta,
            &self.debris,
            &self.wear,
            &self.soil,
        ]
        .iter()
        .map(|f| f.bytes())
        .sum()
    }

    /// The state fields by name, for the GPU kernel of the tile phase (GP4b): `in_s`,
    /// `delta`, `debris`, `wear`, `soil`.
    fn field(&self, id: &str) -> Option<&Field> {
        match id {
            "in_s" => Some(&self.in_s),
            "delta" => Some(&self.delta),
            "debris" => Some(&self.debris),
            "wear" => Some(&self.wear),
            "soil" => Some(&self.soil),
            _ => None,
        }
    }
}

/// Settings read from the params.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub iterations: u32,
    pub detail: u32,
    pub cfg: ThermalCfg,
    pub mask_depth: f32,
}

/// The kernel settings of a variant from its params.
pub fn settings(p: &Params, v: Variant) -> Result<Settings, NodeError> {
    let iterations = p.int("iterations")?.clamp(1, 2000) as u32;
    let detail = p.int("talus_detail")?.clamp(0, 16) as u32;
    let mask_depth = p.float32("mask_depth")?.max(1e-3);
    let cfg = match v {
        Variant::Thermal => {
            let talus = tan_deg(p.angle_deg("talus")?);
            ThermalCfg {
                talus,
                cliff: talus,
                rate: p.float("rate")?.clamp(0.0, 0.2),
                weather: p.float("weathering")?.clamp(0.0, 1.0),
                mode: if p.choice("mode")? == "collapse" {
                    Mode::Collapse
                } else {
                    Mode::Talus
                },
                erode_bedrock: p.bool("erode_bedrock")?,
                anisotropy: p.float("anisotropy")?.clamp(0.0, 1.0),
                direction: compass(p.angle_deg("direction")?),
                removal_rate: p.float("removal_rate")?.clamp(0.0, 1.0),
            }
        }
        Variant::TalusApron => {
            let talus = tan_deg(p.angle_deg("talus")?);
            let cliff = tan_deg(p.angle_deg("cliff_angle")?).max(talus);
            ThermalCfg {
                cliff,
                weather: p.float("weathering")?.clamp(0.0, 1.0),
                ..ThermalCfg::talus(talus, 0.15)
            }
        }
    };
    Ok(Settings {
        iterations,
        detail,
        cfg,
        mask_depth,
    })
}

/// Halo of the tile phase in pixels for `detail` steps per level: every step reads a 2-pixel
/// ring at its level.
pub fn halo_px(detail: u32) -> u32 {
    let sum: u32 = LEVELS.iter().sum();
    2 * detail * sum + 2 * LEVELS[0] + 8
}

fn prepare_impl(ctx: &mut PrepareCtx, v: Variant) -> Result<GlobalState, NodeError> {
    let s = settings(ctx.p(), v)?;
    if v == Variant::TalusApron && ctx.p().angle_deg("talus")? > ctx.p().angle_deg("cliff_angle")? {
        ctx.warn("Talus angle is above Cliff angle, so it is used for both.".into());
    }
    let h = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let p = h.region;
    let h_in = finite_copy(h);
    let deb0 = if v == Variant::Thermal {
        depth_on(ctx.field("debris"), p)
    } else {
        vec![0.0; h_in.len()]
    };
    let area = ctx.field("area").map(|f| mask_on(Some(f), p, 1.0));
    let removal = if v == Variant::Thermal {
        ctx.field("removal").map(|f| mask_on(Some(f), p, 0.0))
    } else {
        None
    };
    let init = Layers::from_surface(&h_in, &deb0);
    let m0 = init.total();
    let s0: Vec<i64> = (0..h_in.len()).map(|i| init.surface(i)).collect();
    let bed0 = init.bed.clone();
    let total = s.iterations.max(1) as f32;
    let run = {
        let c = &*ctx;
        talus::run(
            Grid::of(p),
            &s.cfg,
            area.as_deref(),
            removal.as_deref(),
            init,
            s.iterations,
            |i| {
                c.progress(i as f32 / total);
                c.cancelled()
            },
        )?
    };
    let l = &run.layers;
    let mass_change_q = l.total() - m0;
    let n = h_in.len();
    let delta: Vec<f32> = (0..n)
        .map(|i| from_q(l.surface(i) - s0[i]) as f32)
        .collect();
    let debris: Vec<f32> = l.deb.iter().map(|d| from_q(*d) as f32).collect();
    let wear: Vec<f32> = (0..n)
        .map(|i| from_q((bed0[i] - l.bed[i]).max(0)) as f32)
        .collect();
    let soil: Vec<f32> = run.flow.iter().map(|f| from_q(*f) as f32).collect();
    let cell = p.px * p.px;
    ctx.stat("removed_m3", from_q(run.removed) * cell);
    ctx.stat("mass_change_m3", mass_change_q as f64 / talus::Q * cell);
    Ok(GlobalState::new(ThermalState {
        in_s: Arc::new(field_of(FieldKind::Height, p, h_in)?),
        delta: Arc::new(field_of(FieldKind::Height, p, delta)?),
        debris: Arc::new(field_of(FieldKind::Height, p, debris)?),
        wear: Arc::new(field_of(FieldKind::Height, p, wear)?),
        soil: Arc::new(field_of(FieldKind::Height, p, soil)?),
        mass_change_q,
        removed_q: run.removed,
    }))
}

/// Result of the tile phase: work region, height, debris and local change.
type Local = (Region, Vec<f32>, Vec<f32>, Vec<f32>);

/// The local pyramid of the tile phase on the input's padded region; `None` when the fast
/// path applies.
fn local_passes(
    ctx: &EvalCtx,
    st: &ThermalState,
    s: &Settings,
    v: Variant,
    hin: &Field,
) -> Result<Option<Local>, NodeError> {
    let r = ctx.region();
    let px_s = st.delta.region.px;
    if s.detail == 0 || same_px(r.px, px_s) || r.px > px_s || !ctx.level().is_final {
        return Ok(None);
    }
    let w = hin.region;
    if !w.contains_region(&r) || !w.is_aligned(LEVELS[0]) {
        return Err(NodeError::Contract(format!(
            "{}: input region {w:?} is not aligned to {} around {r:?}",
            label(v),
            LEVELS[0]
        )));
    }
    let levels = local_levels(r.px, px_s, &LEVELS);
    let in_w = finite_copy(hin);
    let area_w = ctx.field("area").map(|f| mask_on(Some(f), w, 1.0));
    let rem_w = if v == Variant::Thermal {
        ctx.field("removal").map(|f| mask_on(Some(f), w, 0.0))
    } else {
        None
    };
    let mut prev: Option<(Region, Vec<f32>, Vec<f32>)> = None;
    let mut last = None;
    for (li, &f) in levels.iter().enumerate() {
        ctx.cancelled()?;
        let (in_j, wj) = box_down(&in_w, w, f)?;
        let area_j = area_w
            .as_ref()
            .map(|a| box_down(a, w, f))
            .transpose()?
            .map(|x| x.0);
        let rem_j = rem_w
            .as_ref()
            .map(|a| box_down(a, w, f))
            .transpose()?
            .map(|x| x.0);
        let delta = onto(&st.delta, wj);
        let deb_s = onto_linear(&st.debris, wj);
        let n = wj.pixel_count() as usize;
        let base: Vec<f32> = (0..n).map(|i| in_j[i] + delta.data()[i]).collect();
        let mut start = base.clone();
        let mut deb: Vec<f32> = deb_s.data().iter().map(|d| d.max(0.0)).collect();
        if let Some((pr, pl, pd)) = &prev {
            let up = up_linear(pl, *pr, wj)?;
            let upd = up_linear(pd, *pr, wj)?;
            for i in 0..n {
                start[i] += up[i];
                deb[i] = (deb[i] + upd[i]).max(0.0);
            }
        }
        let init = Layers::from_surface(&start, &deb);
        let s0: Vec<i64> = (0..n).map(|i| init.surface(i)).collect();
        let run = talus::run(
            Grid::of(wj),
            &s.cfg,
            area_j.as_deref(),
            rem_j.as_deref(),
            init,
            s.detail,
            |_| ctx.cancelled(),
        )?;
        let h: Vec<f32> = (0..n)
            .map(|i| start[i] + from_q(run.layers.surface(i) - s0[i]) as f32)
            .collect();
        let d: Vec<f32> = run.layers.deb.iter().map(|q| from_q(*q) as f32).collect();
        let local: Vec<f32> = h.iter().zip(&base).map(|(a, b)| a - b).collect();
        let local_deb: Vec<f32> = d
            .iter()
            .zip(deb_s.data())
            .map(|(a, b)| a - b.max(0.0))
            .collect();
        if li + 1 == levels.len() {
            last = Some((wj, h, d, local));
        } else {
            prev = Some((wj, local, local_deb));
        }
    }
    Ok(last)
}

fn label(v: Variant) -> &'static str {
    match v {
        Variant::Thermal => THERMAL_SPEC.type_id,
        Variant::TalusApron => APRON_SPEC.type_id,
    }
}

fn eval_impl(ctx: &mut EvalCtx, v: Variant) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = settings(ctx.p(), v)?;
    let st = ctx
        .global::<ThermalState>()
        .ok_or_else(|| NodeError::Contract(format!("{}: no prepare state", label(v))))?
        .clone();
    let hin = input(ctx, "height")?;
    let n = r.pixel_count() as usize;
    let (height, debris, local) = match local_passes(ctx, &st, &s, v, hin)? {
        Some((w, h, d, l)) => (
            crop_vec(&h, w, r)?,
            crop_vec(&d, w, r)?,
            crop_vec(&l, w, r)?,
        ),
        None => {
            let a = onto(hin, r);
            let d = onto(&st.delta, r);
            let h: Vec<f32> = a
                .data()
                .iter()
                .zip(d.data())
                .map(|(x, y)| if x.is_finite() { x + y } else { *y })
                .collect();
            let deb = onto_linear(&st.debris, r);
            let deb: Vec<f32> = deb.data().iter().map(|v| v.max(0.0)).collect();
            (h, deb, vec![0.0; n])
        }
    };
    let deb_mask: Vec<f32> = debris
        .iter()
        .map(|d| fmath::saturate(d / s.mask_depth))
        .collect();
    let deb_f = field_of(FieldKind::Height, r, debris)?;
    let deb_mask_f = field_of(FieldKind::Mask, r, deb_mask)?;
    let height_f = field_of(FieldKind::Height, r, height)?;
    ctx.stat(
        "mass_change_m3",
        st.mass_change_q as f64 / talus::Q * (st.delta.region.px * st.delta.region.px),
    );
    match v {
        Variant::Thermal => {
            let wear_s = onto_linear(&st.wear, r);
            let wear: Vec<f32> = (0..n)
                .map(|i| {
                    fmath::saturate(
                        (wear_s.data()[i].max(0.0) + (-local[i]).max(0.0)) / s.mask_depth,
                    )
                })
                .collect();
            let soil = onto_linear(&st.soil, r);
            let soil: Vec<f32> = soil
                .data()
                .iter()
                .map(|v| soft_mask(*v, s.mask_depth))
                .collect();
            let masks = mask_set(
                ctx.masks("masks"),
                r,
                vec![("debris", deb_mask_f), ("debris_depth", deb_f.clone())],
            )?;
            ctx.cancelled()?;
            ctx.set("height", height_f);
            ctx.set("debris", deb_f);
            ctx.set("wear", field_of(FieldKind::Mask, r, wear)?);
            ctx.set("soil_flow", field_of(FieldKind::Mask, r, soil)?);
            ctx.set("masks", masks);
        }
        Variant::TalusApron => {
            let masks = mask_set(
                ctx.masks("masks"),
                r,
                vec![("debris", deb_mask_f), ("debris_depth", deb_f.clone())],
            )?;
            ctx.cancelled()?;
            ctx.set("height", height_f);
            ctx.set("debris", deb_f);
            ctx.set("masks", masks);
        }
    }
    Ok(())
}

fn conformance_cfg(spec: &'static NodeSpec) -> ConformanceCfg {
    ConformanceCfg {
        size: 128,
        structural: Some(StructuralTest::stream_overlap("debris", DEBRIS_THRESHOLD)),
        ..ConformanceCfg::for_locality(spec.locality)
    }
}

fn detail_of(p: &Params) -> u32 {
    p.int("talus_detail").map_or(16, |d| d.clamp(0, 16) as u32)
}

/// Thermal Erosion.
pub struct ThermalErosion;

impl Node for ThermalErosion {
    fn spec(&self) -> &'static NodeSpec {
        &THERMAL_SPEC
    }
    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        halo_px(detail_of(p)) as f64 * px
    }
    fn align_px(&self, _p: &Params) -> u32 {
        LEVELS[0]
    }
    fn conformance(&self) -> ConformanceCfg {
        conformance_cfg(&THERMAL_SPEC)
    }
    fn eval_only_params(&self) -> &'static [&'static str] {
        &["mask_depth"]
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        prepare_impl(ctx, Variant::Thermal)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx, Variant::Thermal)
    }
}

/// Talus Apron.
pub struct TalusApron;

impl Node for TalusApron {
    fn spec(&self) -> &'static NodeSpec {
        &APRON_SPEC
    }
    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        halo_px(detail_of(p)) as f64 * px
    }
    fn align_px(&self, _p: &Params) -> u32 {
        LEVELS[0]
    }
    fn conformance(&self) -> ConformanceCfg {
        conformance_cfg(&APRON_SPEC)
    }
    fn eval_only_params(&self) -> &'static [&'static str] {
        &["mask_depth"]
    }
    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        prepare_impl(ctx, Variant::TalusApron)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        eval_impl(ctx, Variant::TalusApron)
    }
}
