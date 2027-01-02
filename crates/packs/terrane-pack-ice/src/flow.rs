//! Ice Flow (`ice.ice_flow`): glaciers from a shallow ice solve (plan 3.14).
//!
//! - `prepare` at S (at most 512 pixels across the world, 256 by default) on the world plus
//!   the 5 % margin: the bed is the height input; ice grows from the mass balance (equilibrium
//!   line, balance gradient, the optional accumulation map; no accumulation on ground steeper
//!   than about 25 to 40 degrees, where snow does not stay) and flows by the shallow ice
//!   kernel [`crate::sia`] (n = 3, with sliding) for the given years. Then the surface
//!   velocity, the sliding speed and the largest extensional strain rate per cell.
//! - Tile phase on the world pixel grid, pointwise per pixel (no halo): the ice surface at S is
//!   upsampled with a cubic B-spline and laid over the fine bed (fine hollows fill, fine
//!   knobs stick through thin ice); the ice fades out over its last metres at the margin.
//!   Crevasses: where the strain rate passes the threshold, oriented stripes across the axis
//!   of extension (sparse Gabor kernels on a world lattice, oriented by the strain axis
//!   sampled at each kernel's centre), cut into the ice surface. They fade out when the
//!   spacing is less than about 4 pixels.

use crate::common::{
    field_of, finite_copy, float_unit, input, mask_on, mask_set, metres, number, onto_linear,
    onto_smooth, sample_at, sim_res_param,
};
use crate::sia::{self, Balance, Grid, SiaCfg};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::{fmath, hash, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Ice thinner than this (m) at S fades out at the margin of the tile phase.
pub const MARGIN_FADE: (f32, f32) = (0.5, 4.0);
/// Crevasses need at least this ice thickness (m), fully from the second value.
pub const CREVASSE_ICE: (f32, f32) = (8.0, 30.0);
/// Hash salt of the crevasse lattice.
const SALT_CREVASSE: u32 = 0x1CE_F10;
/// Crevasses fade in as their spacing grows from the first to the second value, in pixels:
/// closer stripes would alias.
const CREVASSE_FADE_PX: (f32, f32) = (2.5, 5.0);
/// The stripe value (-1..1) is a crevasse from the first value, fully from the second: narrow
/// cracks between wide ridges.
const CREVASSE_VALUE_BAND: (f32, f32) = (0.55, 0.85);
/// A crevasse cuts at most this share of the ice depth.
const MAX_CREVASSE_SHARE: f32 = 0.5;
/// Rows per parallel chunk of the tile phase.
const CHUNK_ROWS: usize = 32;

static PARAMS: &[ParamSpec] = &[
    metres(
        "ela",
        "Equilibrium line",
        (-10_000.0, 10_000.0),
        (500.0, 3500.0),
        1600.0,
    )
    .group("Climate")
    .help("Height where the glacier gains as much ice as it loses. Above it, ice builds up.")
    .mutation(0.15),
    float_unit(
        "balance_gradient",
        "Balance gradient",
        (0.0, 5.0),
        (0.2, 1.5),
        0.7,
        Unit::Metres,
    )
    .group("Climate")
    .help("Metres of ice gained or lost per year for every 100 m above or below the line."),
    metres(
        "max_accumulation",
        "Max accumulation",
        (0.0, 20.0),
        (0.5, 4.0),
        2.0,
    )
    .group("Climate")
    .help("Most ice that builds up per year, high above the line."),
    float_unit("years", "Years", (1.0, 5000.0), (50.0, 600.0), 300.0, Unit::Years)
        .group("Flow")
        .help("How long the glaciers grow and flow. Big glaciers need several hundred years."),
    ParamSpec::new(
        "softness",
        "Ice softness",
        ParamKind::Float {
            min: 0.05,
            max: 20.0,
            soft_min: 0.3,
            soft_max: 4.0,
            default: 1.0,
            step: 0.0,
            unit: Unit::None,
            log: true,
        },
    )
    .group("Flow")
    .help("How easily the ice deforms; 1 is ice at melting point. Softer ice gives thinner, longer glaciers."),
    number("sliding", "Sliding", (0.0, 10.0), (0.0, 2.0), 0.5)
        .group("Flow")
        .help("Speed of sliding on the bed, as a share of the speed of the ice surface from deformation."),
    float_unit(
        "crevasse_strain",
        "Crevasse strain",
        (0.0, 10.0),
        (0.005, 0.1),
        0.02,
        Unit::None,
    )
    .group("Crevasses")
    .help("Stretching per year above which the ice cracks. Lower values give more crevasses."),
    metres("crevasse_spacing", "Crevasse spacing", (2.0, 500.0), (10.0, 80.0), 30.0)
        .group("Crevasses")
        .help("Distance between crevasses."),
    metres("crevasse_depth", "Crevasse depth", (0.0, 100.0), (0.0, 15.0), 4.0)
        .group("Crevasses")
        .help("How deep crevasses cut into the ice surface. 0 leaves the surface smooth."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Crevasses")
        .help("Changes the crevasse pattern."),
    metres("mask_depth", "Mask depth", (0.01, 1000.0), (1.0, 50.0), 10.0)
        .group("Masks")
        .help("Ice thickness that gives a full ice mask."),
    sim_res_param(),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Grows glaciers on the terrain and lets them flow. Ice builds up above the \
           equilibrium line, flows down the valleys and melts below the line. Crevasses open \
           where the ice stretches.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("accumulation", "Accumulation", PortKind::Mask).optional(),
        InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("ice_depth", "Ice depth", PortKind::Height),
        OutputSpec::new("ice", "Ice", PortKind::Mask),
        OutputSpec::new("speed", "Speed", PortKind::Scalar),
        OutputSpec::new("crevasses", "Crevasses", PortKind::Mask),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: Locality::Global {
        base_res: 256,
        default_res: 256,
        max_res: 512,
    },
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 6100.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 8,
    },
    impl_version: 1,
    ..NodeSpec::new("ice.ice_flow", "Ice Flow", "ice")
};

/// Settings read from the params.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub ela: f64,
    /// Per year (metres per metre).
    pub gradient: f64,
    pub max_accumulation: f64,
    pub years: f64,
    pub softness: f64,
    pub sliding: f64,
    pub crevasse_strain: f32,
    pub crevasse_spacing: f64,
    pub crevasse_depth: f32,
    pub seed: u64,
    pub mask_depth: f32,
}

/// The settings of the node from its params.
pub fn settings(p: &Params) -> Result<Settings, NodeError> {
    Ok(Settings {
        ela: p.float("ela")?,
        gradient: p.float("balance_gradient")?.clamp(0.0, 5.0) / 100.0,
        max_accumulation: p.float("max_accumulation")?.clamp(0.0, 20.0),
        years: p.float("years")?.clamp(1.0, 5000.0),
        softness: p.float("softness")?.clamp(0.05, 20.0),
        sliding: p.float("sliding")?.clamp(0.0, 10.0),
        crevasse_strain: p.float32("crevasse_strain")?.clamp(0.0, 10.0),
        crevasse_spacing: p.float("crevasse_spacing")?.clamp(2.0, 500.0),
        crevasse_depth: p.float32("crevasse_depth")?.clamp(0.0, 100.0),
        seed: p.seed("seed")?,
        mask_depth: p.float32("mask_depth")?.max(1e-3),
    })
}

/// Snow does not stay on steep ground: the accumulation fades out between these bed slopes
/// (tangents of about 25 and 40 degrees); it slides down as avalanches (left out in v1).
pub const STEEP_SNOW: (f32, f32) = (0.47, 0.84);

/// The accumulation scale per cell: the accumulation map (or 1) times the steep-ground
/// factor of [`STEEP_SNOW`] from the bed slope (central differences).
pub fn accumulation_scale(r: Region, bed: &[f64], acc: Option<&[f32]>) -> Vec<f32> {
    let (w, h) = (r.w as usize, r.h as usize);
    let n = w * h;
    if bed.len() != n || w == 0 || h == 0 {
        return vec![0.0; n];
    }
    let parts = par::map_chunks(h, par::BAND_ROWS as usize, |rows| {
        let mut out = Vec::with_capacity(rows.len() * w);
        for j in rows {
            for i in 0..w {
                let (x0, x1) = (i.saturating_sub(1), (i + 1).min(w - 1));
                let (y0, y1) = (j.saturating_sub(1), (j + 1).min(h - 1));
                let sx = (bed[j * w + x1] - bed[j * w + x0]) / ((x1 - x0).max(1) as f64 * r.px);
                let sy = (bed[y1 * w + i] - bed[y0 * w + i]) / ((y1 - y0).max(1) as f64 * r.px);
                let slope = (sx * sx + sy * sy).sqrt() as f32;
                let steep = 1.0 - fmath::smoothstep(STEEP_SNOW.0, STEEP_SNOW.1, slope);
                let a = acc.map_or(1.0, |a| a[j * w + i]);
                out.push(steep * a);
            }
        }
        out
    });
    parts.into_iter().flatten().collect()
}

/// Largest ablation rate (m per year).
pub const MAX_ABLATION: f64 = 12.0;

/// The `prepare` result.
#[derive(Clone)]
pub struct FlowState {
    /// The bed at S.
    pub bed: Arc<Field>,
    /// Ice thickness at S (m).
    pub ice: Arc<Field>,
    /// Ice surface at S (m).
    pub surface: Arc<Field>,
    /// Surface speed at S (m per year).
    pub speed: Arc<Field>,
    /// Sliding speed at S (m per year).
    pub sliding: Arc<Field>,
    /// Largest extensional strain rate at S (per year).
    pub strain: Arc<Field>,
    /// Doubled-angle direction of the extension axis (2 channels).
    pub axis: Arc<Field>,
    pub run: sia::Run,
    pub volume_m3: f64,
}

impl SimState for FlowState {
    fn bytes(&self) -> u64 {
        [
            &self.bed,
            &self.ice,
            &self.surface,
            &self.speed,
            &self.sliding,
            &self.strain,
            &self.axis,
        ]
        .iter()
        .map(|f| f.bytes())
        .sum()
    }
    fn field(&self, id: &str) -> Option<&Field> {
        match id {
            "bed" => Some(&self.bed),
            "ice" => Some(&self.ice),
            "surface" => Some(&self.surface),
            "speed" => Some(&self.speed),
            "sliding" => Some(&self.sliding),
            "strain" => Some(&self.strain),
            "axis" => Some(&self.axis),
            _ => None,
        }
    }
}

/// The solve of a flow on a bed: ice thickness, velocity, sliding, strain.
pub struct Solved {
    pub ice: Vec<f64>,
    pub vel: Vec<[f32; 2]>,
    pub sliding: Vec<f32>,
    pub run: sia::Run,
}

/// Grows and flows ice on `bed` (a grid on `r`), from `ice` (or none).
pub fn solve(
    r: Region,
    bed: &[f64],
    ice0: Option<Vec<f64>>,
    cfg: &SiaCfg,
    bal: &Balance,
    check: impl FnMut(f64) -> Result<(), NodeError>,
) -> Result<Solved, NodeError> {
    let g = Grid {
        w: r.w as usize,
        h: r.h as usize,
        dx: r.px,
    };
    let mut ice = ice0.unwrap_or_else(|| vec![0.0; g.len()]);
    let run = sia::run(g, bed, &mut ice, cfg, Some(bal), check)?;
    let (vel, sliding) = sia::velocity(g, bed, &ice, cfg, run.d_cap);
    Ok(Solved {
        ice,
        vel,
        sliding,
        run,
    })
}

fn prepare_impl(ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
    let s = settings(ctx.p())?;
    let hf = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let r = hf.region;
    let bed32 = finite_copy(hf);
    let bed: Vec<f64> = bed32.iter().map(|v| *v as f64).collect();
    let acc = ctx.field("accumulation").map(|f| mask_on(Some(f), r, 1.0));
    let acc = accumulation_scale(r, &bed, acc.as_deref());
    let cfg = SiaCfg::temperate(s.softness, s.sliding, s.years);
    let bal = Balance {
        ela: s.ela,
        gradient: s.gradient,
        max_accumulation: s.max_accumulation,
        max_ablation: MAX_ABLATION,
        accumulation: Some(&acc),
    };
    let solved = {
        let c = &*ctx;
        solve(r, &bed, None, &cfg, &bal, |t| {
            c.progress(t as f32);
            c.cancelled()
        })?
    };
    let g = Grid {
        w: r.w as usize,
        h: r.h as usize,
        dx: r.px,
    };
    let (e1, axis) = sia::strain(g, &solved.vel);
    let ice32: Vec<f32> = solved.ice.iter().map(|v| *v as f32).collect();
    let surface: Vec<f32> = bed
        .iter()
        .zip(&solved.ice)
        .map(|(b, h)| (b + h) as f32)
        .collect();
    let speed: Vec<f32> = solved
        .vel
        .iter()
        .map(|u| (u[0] * u[0] + u[1] * u[1]).sqrt())
        .collect();
    let axis_v: Vec<f32> = axis.iter().flat_map(|a| [a[0], a[1]]).collect();
    let volume_m3 = solved.ice.iter().sum::<f64>() * r.px * r.px;
    let run = solved.run;
    ctx.stat("ice_volume_m3", volume_m3);
    ctx.stat("steps", run.steps as f64);
    Ok(GlobalState::new(FlowState {
        bed: Arc::new(field_of(FieldKind::Height, r, bed32)?),
        ice: Arc::new(field_of(FieldKind::Height, r, ice32)?),
        surface: Arc::new(field_of(FieldKind::Height, r, surface)?),
        speed: Arc::new(field_of(FieldKind::Scalar, r, speed)?),
        sliding: Arc::new(field_of(FieldKind::Scalar, r, solved.sliding)?),
        strain: Arc::new(field_of(FieldKind::Scalar, r, e1)?),
        axis: Arc::new(Field::from_vec(FieldKind::Vector2, r, 2, &axis_v)?),
        run,
        volume_m3,
    }))
}

/// Crevasse pattern settings.
#[derive(Clone, Copy, Debug)]
pub struct Crevasses {
    pub spacing: f64,
    pub seed: u64,
}

/// Oriented stripe value in -1..1 at world point `(x, y)`: sparse Gabor kernels on a world
/// lattice of `2 x spacing`, each oriented across the extension axis sampled at its centre.
pub fn crevasse_value(c: &Crevasses, axis: &Field, x: f64, y: f64) -> f32 {
    let cell = 2.0 * c.spacing;
    let (cx, cy) = ((x / cell).floor() as i64, (y / cell).floor() as i64);
    let (mut sum, mut norm) = (0.0f64, 0.0f64);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (kx, ky) = (cx + dx, cy + dy);
            let jx = hash::hash_unit(c.seed, SALT_CREVASSE, kx, ky, 0) as f64;
            let jy = hash::hash_unit(c.seed, SALT_CREVASSE, kx, ky, 1) as f64;
            let ph = hash::hash_unit(c.seed, SALT_CREVASSE, kx, ky, 2) as f64;
            let px = (kx as f64 + 0.25 + 0.5 * jx) * cell;
            let py = (ky as f64 + 0.25 + 0.5 * jy) * cell;
            let (c2, s2) = (
                sample_at(axis, px, py, 0) as f64,
                sample_at(axis, px, py, 1) as f64,
            );
            let l = (c2 * c2 + s2 * s2).sqrt();
            let (c2, s2) = if l > 1e-6 {
                (c2 / l, s2 / l)
            } else {
                (1.0, 0.0)
            };
            let ex = (0.5 * (1.0 + c2)).max(0.0).sqrt();
            let ey = (0.5 * (1.0 - c2)).max(0.0).sqrt() * if s2 < 0.0 { -1.0 } else { 1.0 };
            let (ddx, ddy) = (x - px, y - py);
            let wgt = fmath::exp64(-2.0 * (ddx * ddx + ddy * ddy) / (cell * cell));
            let phase = std::f64::consts::TAU * ((ddx * ex + ddy * ey) / c.spacing + ph);
            sum += wgt * fmath::cos64(phase);
            norm += wgt;
        }
    }
    if norm > 0.0 { (sum / norm) as f32 } else { 0.0 }
}

fn eval_impl(ctx: &mut EvalCtx) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let s = settings(ctx.p())?;
    let st = ctx
        .global::<FlowState>()
        .ok_or_else(|| NodeError::Contract("ice.ice_flow: no prepare state".into()))?
        .clone();
    let hin = input(ctx, "height")?;
    let bed = onto_linear(hin, r);
    let bed = finite_copy(&bed);
    let speed = onto_linear(&st.speed, r);
    ctx.cancelled()?;
    let (ice, crev) = ice_and_crevasses(&s, &st, r, &bed);
    ctx.cancelled()?;
    let n = r.pixel_count() as usize;
    let height: Vec<f32> = (0..n)
        .map(|i| {
            let cut = crevasse_cut(s.crevasse_depth, crev[i], ice[i]);
            bed[i] + ice[i] - cut
        })
        .collect();
    let depth: Vec<f32> = (0..n)
        .map(|i| (ice[i] - crevasse_cut(s.crevasse_depth, crev[i], ice[i])).max(0.0))
        .collect();
    let mask: Vec<f32> = depth
        .iter()
        .map(|d| fmath::saturate(d / s.mask_depth))
        .collect();
    let speed: Vec<f32> = speed
        .data()
        .iter()
        .zip(&ice)
        .map(|(v, d)| {
            if *d > 0.0 && v.is_finite() {
                v.max(0.0)
            } else {
                0.0
            }
        })
        .collect();
    let depth_f = field_of(FieldKind::Height, r, depth)?;
    let mask_f = field_of(FieldKind::Mask, r, mask)?;
    let masks = mask_set(
        ctx.masks("masks"),
        r,
        vec![("ice", mask_f.clone()), ("ice_depth", depth_f.clone())],
    )?;
    ctx.stat("ice_volume_m3", st.volume_m3);
    ctx.set("height", field_of(FieldKind::Height, r, height)?);
    ctx.set("ice_depth", depth_f);
    ctx.set("ice", mask_f);
    ctx.set("speed", field_of(FieldKind::Scalar, r, speed)?);
    ctx.set("crevasses", field_of(FieldKind::Mask, r, crev)?);
    ctx.set("masks", masks);
    Ok(())
}

/// The depth a crevasse of strength `crev` (0..1) cuts into ice `ice` metres thick.
#[inline]
fn crevasse_cut(crevasse_depth: f32, crev: f32, ice: f32) -> f32 {
    (crevasse_depth * crev).min(MAX_CREVASSE_SHARE * ice)
}

/// Per pixel of `r`: the ice depth over the fine `bed` (faded out at the margin) and the
/// crevasse mask.
fn ice_and_crevasses(s: &Settings, st: &FlowState, r: Region, bed: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let ice_s = onto_smooth(&st.ice, r);
    let surf = onto_smooth(&st.surface, r);
    let strain = onto_linear(&st.strain, r);
    let n = r.pixel_count() as usize;
    let w = r.w as usize;
    let [ix, iy] = r.world_px();
    let fade = fmath::smoothstep(
        CREVASSE_FADE_PX.0,
        CREVASSE_FADE_PX.1,
        (s.crevasse_spacing / r.px) as f32,
    );
    let thr = s.crevasse_strain.max(1e-9);
    let cv = Crevasses {
        spacing: s.crevasse_spacing,
        seed: s.seed,
    };
    let parts: Vec<(Vec<f32>, Vec<f32>)> = par::map_chunks(r.h as usize, CHUNK_ROWS, |rows| {
        let mut ice = Vec::with_capacity(rows.len() * w);
        let mut crev = Vec::with_capacity(rows.len() * w);
        for y in rows {
            for x in 0..w {
                let i = y * w + x;
                let hs = ice_s.data()[i].max(0.0);
                let wgt = fmath::smoothstep(MARGIN_FADE.0, MARGIN_FADE.1, hs);
                let d = wgt * (surf.data()[i] - bed[i]).max(0.0);
                let d = if d.is_finite() { d } else { 0.0 };
                let mut m = 0.0f32;
                if fade > 0.0 && d > CREVASSE_ICE.0 {
                    let e = strain.data()[i];
                    let k = fmath::smoothstep(thr, 2.0 * thr, e)
                        * fmath::smoothstep(CREVASSE_ICE.0, CREVASSE_ICE.1, d)
                        * fade;
                    if k > 0.0 {
                        let px = (ix + x as i64) as f64 * r.px + 0.5 * r.px;
                        let py = (iy + y as i64) as f64 * r.px + 0.5 * r.px;
                        let v = crevasse_value(&cv, &st.axis, px, py);
                        m = k * fmath::smoothstep(CREVASSE_VALUE_BAND.0, CREVASSE_VALUE_BAND.1, v);
                    }
                }
                ice.push(d);
                crev.push(m);
            }
        }
        (ice, crev)
    });
    let mut ice = Vec::with_capacity(n);
    let mut crev = Vec::with_capacity(n);
    for (a, b) in parts {
        ice.extend(a);
        crev.extend(b);
    }
    (ice, crev)
}

/// Ice Flow.
pub struct IceFlow;

impl Node for IceFlow {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: 128,
            sim_res: (32, 64),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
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

    #[test]
    fn settings_from_defaults() {
        let s = settings(&Params::defaults(SPEC.params)).unwrap();
        assert_eq!(s.years, 300.0);
        assert!((s.gradient - 0.007).abs() < 1e-12);
        assert!(SPEC.validate().is_ok());
    }

    #[test]
    fn crevasses_follow_the_axis() {
        // extension along x everywhere: stripes vary along x, not along y
        let r = Region::on_grid(50.0, -4, -4, 40, 40);
        let axis = Field::from_fn(
            FieldKind::Vector2,
            r,
            |_, _, c| if c == 0 { 1.0 } else { 0.0 },
        );
        let c = Crevasses {
            spacing: 20.0,
            seed: 3,
        };
        let (mut along_x, mut along_y) = (0.0f64, 0.0f64);
        for k in 0..200 {
            let (x, y) = (300.0 + k as f64 * 0.7, 410.0 + (k % 7) as f64);
            let a = crevasse_value(&c, &axis, x, y);
            let b = crevasse_value(&c, &axis, x + 2.0, y);
            let d = crevasse_value(&c, &axis, x, y + 2.0);
            assert!((-1.0..=1.0).contains(&a));
            along_x += ((a - b) as f64).abs();
            along_y += ((a - d) as f64).abs();
        }
        assert!(along_x > 3.0 * along_y, "{along_x} {along_y}");
    }
}
