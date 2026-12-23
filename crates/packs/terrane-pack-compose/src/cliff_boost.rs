//! `compose.cliff_boost` (Cliff Boost): makes steep slopes steeper and integrates the terrain
//! again, so that steep ground becomes real cliffs (plan 3.8, package HL21).
//!
//! # Method
//!
//! Gradient-domain editing after Perez, Gangnet and Blake 2003 ("Poisson Image Editing",
//! SIGGRAPH): the gradient field of the terrain is changed and the terrain is rebuilt as the
//! surface whose gradient is closest to it in the least-squares sense (a Poisson equation).
//! Here every gradient whose slope is above *Slope threshold* is multiplied by *Gain*:
//! `g = f(s) grad H` with `f(s) = 1 + (gain - 1) smoothstep(tan(t - soft), tan(t), s)`, where
//! `s` is the slope (rise over run, central differences) and `t` the threshold. Slopes at or
//! above the threshold get the full gain; within *Softness* below it the gain fades in, so the
//! edge of a cliff is not a crease.
//!
//! The node solves for the correction `delta` with `laplace(delta) = div((f - 1) grad H)`
//! (on the grid faces `(f_i + f_j) / 2 - 1` times the face difference of H). The terrain has no
//! fixed height anywhere, so this is the pure Neumann problem: the correction has mean zero and
//! the mean height of the terrain is kept (cliff tops rise, cliff feet sink).
//!
//! # Locality and resolutions
//!
//! Global. `prepare` measures the slopes and solves at the simulation resolution S
//! (`ops::laplace::solve_poisson`, multigrid); the state is the correction at S. The tile phase
//! adds the bilinear interpolation of the correction to the full-resolution input, so detail
//! finer than S is kept as it is. The slopes are measured at S: a cliff narrower than a few S
//! pixels is seen less steep than it is at full resolution.

use crate::common::{Cancel, number};
use crate::gradient_blend::{
    SOLVE_MAX_CYCLES, input_on, sim_field, sim_values, smooth_onto, solve_cfg,
};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::laplace::{self, LaplaceReport};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, framework::SIM_RES};

/// Steepest threshold in degrees (a vertical slope has no finite gradient).
pub const MAX_THRESHOLD_DEG: f64 = 85.0;

/// Widest softness in degrees.
pub const MAX_SOFTNESS_DEG: f64 = 30.0;

/// Gain range: below 1 flattens steep slopes, above 1 steepens them.
pub const GAIN_RANGE: (f64, f64) = (0.25, 8.0);

/// Largest simulation resolution: the solve holds about ten S-sized f32 grids.
pub const MAX_SIM_RES: u32 = 4096;

/// Rule 4 bound (RMS of the half resolution against the full one, of the range): the default of
/// contract 5. Both resolutions read the same S solution.
const COHERENCE_RMS: f32 = 0.02;

/// An angle parameter in degrees with a hard range `0..max` and a soft range.
const fn degrees(
    id: &'static str,
    label: &'static str,
    max: f64,
    soft: (f64, f64),
    default: f64,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min: 0.0,
            max,
            soft_min: soft.0,
            soft_max: soft.1,
            default,
            step: 0.0,
            unit: Unit::Degrees,
            log: false,
        },
    )
}

static PARAMS: &[ParamSpec] = &[
    degrees(
        "threshold",
        "Slope threshold",
        MAX_THRESHOLD_DEG,
        (20.0, 60.0),
        35.0,
    )
    .help(
        "Slopes at least this steep, in degrees, are multiplied by the gain. Flatter ground \
         keeps its slope.",
    ),
    number("gain", "Gain", GAIN_RANGE, (1.0, 4.0), 2.0).help(
        "How much steeper the steep slopes become: 2 doubles their rise per metre. Below 1 they \
         become gentler.",
    ),
    degrees("softness", "Softness", MAX_SOFTNESS_DEG, (0.0, 15.0), 5.0).help(
        "The gain fades in over this many degrees below the threshold, so the top and the foot \
         of a cliff are rounded instead of creased. 0 gives a hard edge.",
    ),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: MAX_SIM_RES as i64,
            default: 0,
        },
    )
    .help(
        "Grid size across the world on which the slopes are measured and the terrain is \
         rebuilt. 0 uses the project setting. Finer detail is kept as it is.",
    ),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Makes steep slopes steeper and rebuilds the terrain from them, so that steep ground \
           turns into real cliffs: the top of a cliff rises and its foot sinks, while gentle \
           ground keeps its shape. The mean height of the terrain stays the same.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Global {
        base_res: 256,
        default_res: 1024,
        max_res: MAX_SIM_RES,
    },
    maskable: true,
    primary: Some(("height", "height")),
    // One read and one bilinear lookup per pixel; `prepare` is a multigrid solve at S.
    cost: NodeCost {
        ns_per_px: 8.0,
        mem_layers: 3,
    },
    ..NodeSpec::new("compose.cliff_boost", "Cliff Boost", "Compose")
};

// ---- settings ----------------------------------------------------------------------------------

/// The settings, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Slope (rise over run) at and above which the full gain applies.
    pub full_slope: f32,
    /// Slope below which there is no gain.
    pub start_slope: f32,
    pub gain: f32,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let threshold = checked(p, "threshold", (0.0, MAX_THRESHOLD_DEG))?;
        let softness = checked(p, "softness", (0.0, MAX_SOFTNESS_DEG))?;
        let gain = checked(p, "gain", GAIN_RANGE)?;
        let slope = |deg: f64| fmath::tan64(fmath::to_radians64(deg.max(0.0))) as f32;
        Ok(Settings {
            full_slope: slope(threshold),
            start_slope: slope(threshold - softness),
            gain: gain as f32,
        })
    }

    /// The factor of a gradient whose slope is `s`.
    #[inline]
    pub fn factor(&self, s: f32) -> f32 {
        let t = if self.start_slope < self.full_slope {
            fmath::smoothstep(self.start_slope, self.full_slope, s)
        } else if s >= self.full_slope {
            1.0
        } else {
            0.0
        };
        1.0 + (self.gain - 1.0) * t
    }
}

/// The float parameter `id`, checked to lie in `min..=max`.
fn checked(p: &Params, id: &str, (min, max): (f64, f64)) -> Result<f64, NodeError> {
    let v = p.float(id)?;
    if !(v.is_finite() && (min..=max).contains(&v)) {
        return Err(NodeError::bad_param(
            id,
            format!("Cliff Boost: `{id}` must lie in {min}..{max}, got {v}"),
        ));
    }
    Ok(v)
}

// ---- prepare: slopes and the solve at S --------------------------------------------------------

/// The `prepare` result: the correction at S.
#[derive(Clone, Debug)]
pub struct BoostState {
    pub delta: Arc<Field>,
}

impl SimState for BoostState {
    fn bytes(&self) -> u64 {
        std::mem::size_of_val(self.delta.data()) as u64
    }
}

/// The slope (rise over run) of every cell of a `w` x `h` grid of `px` metres: central
/// differences inside, one-sided ones at the grid edge.
pub fn slopes(w: u32, h: u32, px: f64, v: &[f32]) -> Vec<f32> {
    let (wu, hu) = (w as usize, h as usize);
    let diff = |lo: usize, hi: usize, steps: usize| {
        if steps == 0 {
            0.0
        } else {
            (v[hi] - v[lo]) / (steps as f64 * px) as f32
        }
    };
    let mut out = vec![0.0f32; wu * hu];
    for y in 0..hu {
        for x in 0..wu {
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(wu - 1));
            let (y0, y1) = (y.saturating_sub(1), (y + 1).min(hu - 1));
            let sx = diff(y * wu + x0, y * wu + x1, x1 - x0);
            let sy = diff(y0 * wu + x, y1 * wu + x, y1 - y0);
            out[y * wu + x] = (sx * sx + sy * sy).sqrt();
        }
    }
    out
}

/// The correction's guidance across the faces: `((f_i + f_j) / 2 - 1) (H_j - H_i)`.
pub fn correction_guidance(w: u32, h: u32, v: &[f32], f: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let (wu, hu) = (w as usize, h as usize);
    let face = |i: usize, j: usize| (0.5 * (f[i] + f[j]) - 1.0) * (v[j] - v[i]);
    let mut gx = vec![0.0f32; wu * hu];
    let mut gy = vec![0.0f32; wu * hu];
    for y in 0..hu {
        for x in 0..wu {
            let i = y * wu + x;
            if x + 1 < wu {
                gx[i] = face(i, i + 1);
            }
            if y + 1 < hu {
                gy[i] = face(i, i + wu);
            }
        }
    }
    (gx, gy)
}

/// The correction of the heights `v` on a `w` x `h` grid of `px` metres, and the solve report.
pub fn solve_boost(
    settings: &Settings,
    w: u32,
    h: u32,
    px: f64,
    v: &[f32],
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(Vec<f32>, LaplaceReport), NodeError> {
    let f: Vec<f32> = slopes(w, h, px, v)
        .into_iter()
        .map(|s| settings.factor(s))
        .collect();
    let (gx, gy) = correction_guidance(w, h, v, &f);
    let rhs = laplace::divergence(w, h, &gx, &gy)?;
    let fixed = vec![false; v.len()];
    let mut delta = vec![0.0f32; v.len()];
    // The rebuilt heights reach about the gain times the height range away from the mean.
    let mean = v.iter().map(|x| f64::from(*x)).sum::<f64>() / v.len().max(1) as f64;
    let spread = v.iter().fold(0.0f32, |m, x| m.max((x - mean as f32).abs()));
    let cfg = solve_cfg(spread * settings.gain.max(1.0));
    let report = laplace::solve_poisson(w, h, &mut delta, &fixed, &rhs, &cfg, cancel)?;
    Ok((delta, report))
}

// ---- the node ----------------------------------------------------------------------------------

/// The Cliff Boost node.
pub struct CliffBoost;

impl Node for CliffBoost {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            coherence_rms: Some(COHERENCE_RMS),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let settings = Settings::from_params(ctx.p())?;
        let (r, v) = sim_values(ctx, "height")?;
        ctx.cancelled()?;
        let cancel = ctx.cancel_handle();
        let (delta, report) = solve_boost(&settings, r.w, r.h, r.px, &v, cancel.as_deref())?;
        ctx.stat("cliff_boost_cycles", f64::from(report.cycles));
        if report.cycles >= SOLVE_MAX_CYCLES {
            ctx.warn(format!(
                "Cliff Boost: the solve did not settle within {} cycles (last change {:.3} m)",
                report.cycles, report.change
            ));
        }
        Ok(GlobalState::new(BoostState {
            delta: Arc::new(sim_field(r, &delta)?),
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let st = ctx
            .global::<BoostState>()
            .ok_or_else(|| NodeError::Contract("compose.cliff_boost: no prepare state".into()))?
            .clone();
        let h = input_on(ctx, "height", &r)?;
        let delta = smooth_onto(&st.delta, r);
        let cancel = Cancel::of(ctx);
        let mut out = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
        let w = r.w as usize;
        let d = delta.data();
        par::for_rows_mut(&mut out, |rows, band| {
            if cancel.is_set() {
                return;
            }
            for (k, y) in rows.enumerate() {
                for x in 0..w {
                    let i = y as usize * w + x;
                    band[k * w + x] = h[i] + d[i];
                }
            }
        });
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;
    use terrane_core::world::WorldInfo;

    /// World side in metres of the tests.
    const WORLD: f64 = 4096.0;

    fn world() -> WorldInfo {
        let mut w = WorldInfo::default();
        w.rect.max = glam::DVec2::splat(WORLD);
        w
    }

    fn params(threshold: f64, gain: f64, softness: f64) -> Params {
        let mut p = Params::defaults(PARAMS);
        p.set("threshold", ParamValue::Float(threshold));
        p.set("gain", ParamValue::Float(gain));
        p.set("softness", ParamValue::Float(softness));
        p
    }

    /// A cliff across x: 400 m high, its steepest slope about 1.0 (45 degrees) at x = 2048 m,
    /// gentle (under 0.25) more than 450 m from it; plus a small slope in y.
    fn cliff(x: f64, y: f64) -> f32 {
        (200.0 * fmath::tanh64((x - 2048.0) / 200.0) + 0.02 * y) as f32
    }

    fn field_of(r: Region, f: fn(f64, f64) -> f32) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(i64::from(x), i64::from(y));
            f(p.x, p.y)
        })
    }

    /// Prepare at `s`, then eval on `out`.
    fn run(p: &Params, s: u32, out: Region) -> (GlobalState, Field) {
        let w = world();
        let sim = w.grid_region(s);
        let mut pb = MemBackend::new(&SPEC, sim)
            .with_world(w.clone())
            .with_params(p)
            .unwrap()
            .input("height", field_of(sim, cliff));
        let g = pb.run_prepare(&CliffBoost).unwrap();
        let mut b = MemBackend::new(&SPEC, out)
            .with_world(w)
            .with_params(p)
            .unwrap()
            .global(g.clone())
            .input("height", field_of(out, cliff));
        b.run(&CliffBoost).unwrap();
        (g, b.output_field("height").unwrap().as_ref().clone())
    }

    /// Definition of done: at S the slope above the threshold rises by the gain within 5 %,
    /// and gentle ground keeps its slope.
    #[test]
    fn slope_above_the_threshold_rises_by_the_gain_at_s() {
        let (s, gain) = (256u32, 2.0f32);
        let p = params(30.0, f64::from(gain), 5.0);
        let settings = Settings::from_params(&p).unwrap();
        let sim = world().grid_region(s);
        let before = field_of(sim, cliff);
        let (_, after) = run(&p, s, sim);
        let px = sim.px as f32;
        let y = sim.h / 2;
        let slope = |f: &Field, x: u32| {
            (f.get(x + 1, y, 0).unwrap() - f.get(x - 1, y, 0).unwrap()) / (2.0 * px)
        };
        let (mut steep, mut gentle) = (0, 0);
        for x in 3..sim.w - 3 {
            let (s0, s1) = (slope(&before, x), slope(&after, x));
            // Cells whose neighbours are all above the threshold get the full gain.
            let all_steep = (x - 2..=x + 2).all(|k| slope(&before, k) >= settings.full_slope);
            if all_steep {
                assert!((s1 / s0 - gain).abs() <= 0.05 * gain, "x {x}: {s0} -> {s1}");
                steep += 1;
            }
            if (x - 2..=x + 2).all(|k| slope(&before, k).abs() < 0.5 * settings.start_slope) {
                assert!(
                    (s1 - s0).abs() <= 0.05 * s0.abs().max(1e-3),
                    "x {x}: {s0} -> {s1}"
                );
                gentle += 1;
            }
        }
        assert!(steep >= 5 && gentle >= 50, "steep {steep} gentle {gentle}");
    }

    #[test]
    fn the_mean_height_is_kept_and_the_cliff_grows() {
        let p = params(30.0, 2.0, 5.0);
        let sim = world().grid_region(128);
        let (_, after) = run(&p, 128, sim);
        let before = field_of(sim, cliff);
        let mean =
            |f: &Field| f.data().iter().map(|v| f64::from(*v)).sum::<f64>() / f.data().len() as f64;
        assert!((mean(&after) - mean(&before)).abs() < 1e-2);
        let drop = |f: &Field| f.get(127, 64, 0).unwrap() - f.get(0, 64, 0).unwrap();
        assert!(
            drop(&after) > drop(&before) + 100.0,
            "{} {}",
            drop(&before),
            drop(&after)
        );
    }

    #[test]
    fn gain_one_changes_nothing() {
        let p = params(30.0, 1.0, 5.0);
        let out = Region::on_grid(16.0, 10, 20, 64, 48);
        let (g, f) = run(&p, 128, out);
        let st = g.get::<BoostState>().unwrap();
        assert!(st.delta.data().iter().all(|v| *v == 0.0));
        assert!(f.bits_eq(&field_of(out, cliff)));
    }

    #[test]
    fn tiles_equal_the_whole() {
        let p = params(25.0, 3.0, 10.0);
        let whole = Region::on_grid(8.0, 0, 0, 300, 280);
        let (_, f) = run(&p, 128, whole);
        let tile = Region::on_grid(8.0, 131, 47, 71, 90);
        let (_, t) = run(&p, 128, tile);
        assert!(f.crop(&tile).unwrap().bits_eq(&t));
    }

    #[test]
    fn factor_fades_in_below_the_threshold() {
        let s = Settings::from_params(&params(45.0, 3.0, 15.0)).unwrap();
        assert_eq!(s.factor(1.0), 3.0);
        assert_eq!(s.factor(2.0), 3.0);
        assert_eq!(s.factor(0.5), 1.0);
        let mid = s.factor(0.75);
        assert!(mid > 1.0 && mid < 3.0, "{mid}");
        let hard = Settings::from_params(&params(45.0, 3.0, 0.0)).unwrap();
        assert_eq!(hard.factor(0.99), 1.0);
        assert_eq!(hard.factor(1.0), 3.0);
    }

    #[test]
    fn slopes_of_a_plane() {
        let (w, h) = (5u32, 4u32);
        let v: Vec<f32> = (0..w * h)
            .map(|i| 3.0 * (i % w) as f32 + 4.0 * (i / w) as f32)
            .collect();
        // 3 m and 4 m per 2 m pixel: slope 2.5 everywhere, edges included.
        for s in slopes(w, h, 2.0, &v) {
            assert!((s - 2.5).abs() < 1e-6, "{s}");
        }
    }

    #[test]
    fn bad_params_are_errors() {
        assert!(Settings::from_params(&params(89.0, 2.0, 5.0)).is_err());
        assert!(Settings::from_params(&params(30.0, 20.0, 5.0)).is_err());
        assert!(Settings::from_params(&params(30.0, 2.0, -1.0)).is_err());
    }
}
