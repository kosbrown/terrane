//! `trial.thermal`: the Global trial node (plan 2.5).
//!
//! - `prepare` runs at the simulation resolution S on the world plus 5 %: `iterations` Jacobi
//!   steps of thermal relaxation. Between the four neighbours `i, j` the flux is
//!   `rate * g(h_i - h_j)` with `g(d) = sign(d) max(0, |d| - T)` and `T = tan(talus) * px`; it is
//!   antisymmetric, so material is only moved. Every step writes the next height and the
//!   accumulated deposit in one pass with the multi-output form `ops::par::for_rows_mut_n`.
//!   The state keeps `delta = h_final - h_input` and the deposit at S.
//! - The tile phase: at every level `height = input + delta`, with the state's delta sampled
//!   pointwise on the world lattice of S (so the input's detail is kept and every tile gets the
//!   same bits). On the first level (pixel size of S, no parent) `deposit =
//!   saturate(deposit / deposit_scale)`; on a refine level the engine gives `ctx.parent(..)`
//!   (this node's level below, upsampled `Smooth`) and the tile phase passes the deposit on,
//!   clamped to 0..1. Both outputs are written in one pass with `for_rows_mut_n`.
//!   (`height` was first declared `DeltaOf("height")`; the engine's residual transfer is not
//!   tile invariant near tile edges, see the E1b handoff, so the node does the transfer itself.)

use crate::common::{input, metres, offset_in};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState, StructuralTest};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::spec::{
    InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample, framework::SIM_RES,
};

/// Deposit (metres) that maps to a deposit mask of 1.
pub const DEPOSIT_SCALE_M: f32 = 20.0;

/// Deposit mask value above which a pixel counts as part of a deposit stream (rule 4).
pub const DEPOSIT_STREAM_THRESHOLD: f32 = 0.5;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "iterations",
        "Iterations",
        ParamKind::Int {
            min: 1,
            max: 400,
            default: 40,
        },
    ),
    ParamSpec::new("talus", "Talus angle", ParamKind::Angle { default: 30.0 }),
    ParamSpec::float("rate", "Rate", 0.01, 0.24, 0.2),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: 8192,
            default: 0,
        },
    ),
    metres("lift", "Lift", (-1000.0, 1000.0), (-50.0, 50.0), 0.0),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial Global node: thermal relaxation at the simulation resolution.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth),
        OutputSpec::new("deposit", "Deposit", PortKind::Mask),
    ],
    locality: Locality::Global {
        base_res: 64,
        default_res: 256,
        max_res: 8192,
    },
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 40.0,
        mem_layers: 4,
    },
    reads_parent: true,
    ..NodeSpec::new("trial.thermal", "Trial Thermal", "trial")
};

/// The `prepare` result: the change of height and the deposit at S.
pub struct ThermalState {
    pub delta: Arc<Field>,
    pub deposit: Arc<Field>,
}

impl SimState for ThermalState {
    fn bytes(&self) -> u64 {
        self.delta.bytes() + self.deposit.bytes()
    }
}

/// `sign(d) * max(0, |d| - t)`.
#[inline]
fn excess(d: f32, t: f32) -> f32 {
    if d > t {
        d - t
    } else if d < -t {
        d + t
    } else {
        0.0
    }
}

/// One Jacobi step from `h` (and deposit `d`) into `hn`, `dn`. Neighbours outside the grid
/// exchange nothing.
fn step(h: &Field, d: &Field, hn: &mut Field, dn: &mut Field, rate: f32, t: f32) {
    let (w, ht) = (h.w() as usize, h.h() as usize);
    let hv = h.data();
    let dv = d.data();
    par::for_rows_mut_n(&mut [hn, dn], |rows, outs| {
        for (j, y) in rows.enumerate() {
            let y = y as usize;
            for x in 0..w {
                let i = y * w + x;
                let c = hv[i];
                let mut f = 0.0f32;
                if x > 0 {
                    f += excess(c - hv[i - 1], t);
                }
                if x + 1 < w {
                    f += excess(c - hv[i + 1], t);
                }
                if y > 0 {
                    f += excess(c - hv[i - w], t);
                }
                if y + 1 < ht {
                    f += excess(c - hv[i + w], t);
                }
                let nh = c - rate * f;
                let k = j * w + x;
                outs[0][k] = nh;
                outs[1][k] = dv[i] + (nh - c).max(0.0);
            }
        }
    });
}

/// `iterations` steps of thermal relaxation of `h0` with talus angle `talus_deg`; returns the
/// final height and the deposit. Checks `cancelled` once per step.
pub fn relax(
    h0: &Field,
    iterations: u32,
    talus_deg: f64,
    rate: f32,
    mut cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<(Field, Field), NodeError> {
    let t = (fmath::tan64(fmath::to_radians64(talus_deg.clamp(0.0, 89.0))) * h0.region.px) as f32;
    let mut h = h0.clone();
    let mut d = Field::new(FieldKind::Height, h0.region);
    let mut hn = h.clone();
    let mut dn = d.clone();
    for _ in 0..iterations {
        cancelled()?;
        step(&h, &d, &mut hn, &mut dn, rate, t);
        std::mem::swap(&mut h, &mut hn);
        std::mem::swap(&mut d, &mut dn);
    }
    Ok((h, d))
}

/// The Global trial node.
pub struct TrialThermal;

impl Node for TrialThermal {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        // `height` is the input plus a smooth delta, so the RMS test holds for it; the deposit
        // is a stream-like mask whose RMS between two S is large, so it uses the structural
        // stream-overlap test (contract 6.4) instead of the RMS bound.
        ConformanceCfg {
            coherence_rms: None,
            structural: Some(StructuralTest::stream_overlap(
                "deposit",
                DEPOSIT_STREAM_THRESHOLD,
            )),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let iterations = ctx.p().int("iterations")?.clamp(1, 400) as u32;
        let talus = ctx.p().angle_deg("talus")?;
        let rate = ctx.p().float32("rate")?.clamp(0.0, 0.24);
        let h0 = ctx
            .field("height")
            .ok_or_else(|| NodeError::MissingInput("height".into()))?
            .clone();
        let total = iterations as f32;
        let mut n = 0u32;
        let (h, d) = relax(&h0, iterations, talus, rate, || {
            ctx.progress(n as f32 / total);
            n += 1;
            ctx.cancelled()
        })?;
        let mut delta = h;
        for (a, b) in delta.data_mut().iter_mut().zip(h0.data()) {
            *a -= *b;
        }
        Ok(GlobalState::new(ThermalState {
            delta: Arc::new(delta),
            deposit: Arc::new(d),
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let lift = ctx.p().float32("lift")?;
        let st = ctx
            .global::<ThermalState>()
            .ok_or_else(|| NodeError::Contract("trial.thermal: no prepare state".into()))?;
        let (delta, dep) = (st.delta.clone(), st.deposit.clone());
        let a = input(ctx, "height")?.crop(&r)?;
        // The input's detail is kept: height = input + delta, with the state's delta sampled
        // pointwise (bilinear on the world lattice of S), so every tile gets the same bits.
        let dl = if (delta.region.px - r.px).abs() <= 1e-9 * r.px {
            let _ = offset_in(&delta.region, &r, "trial.thermal state")?;
            delta.crop(&r)?
        } else {
            resample(&delta, r, Filter::Bilinear)
        };
        let mut height = Field::new(FieldKind::Height, r);
        let mut deposit = Field::new(FieldKind::Mask, r);
        let w = r.w as usize;
        let (av, dv) = (a.data(), dl.data());
        let refine = ctx.parent("deposit").map(|pd| pd.crop(&r)).transpose()?;
        let first = match refine {
            Some(_) => None,
            None => {
                if (dep.region.px - r.px).abs() > 1e-9 * r.px {
                    return Err(NodeError::Contract(format!(
                        "trial.thermal: first level at {} m, state at {} m",
                        r.px, dep.region.px
                    )));
                }
                Some(dep.crop(&r)?)
            }
        };
        // refine level: the parent deposit (Smooth) is passed on; first level: the state's.
        let (ev, scale) = match (&refine, &first) {
            (Some(p), _) => (p.data(), 1.0),
            (None, Some(f)) => (f.data(), 1.0 / DEPOSIT_SCALE_M),
            (None, None) => return Err(NodeError::Contract("trial.thermal: no deposit".into())),
        };
        par::for_rows_mut_n(&mut [&mut height, &mut deposit], |rows, outs| {
            for (j, y) in rows.enumerate() {
                for x in 0..w {
                    let i = y as usize * w + x;
                    outs[0][j * w + x] = av[i] + dv[i] + lift;
                    outs[1][j * w + x] = fmath::saturate(ev[i] * scale);
                }
            }
        });
        if refine.is_some() {
            ctx.stat("level_ratio", ctx.level().ratio_to_parent as f64);
        }
        ctx.cancelled()?;
        ctx.set("height", height);
        ctx.set("deposit", deposit);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::{LevelInfo, MemBackend};
    use terrane_core::params::{ParamValue, Params};
    use terrane_core::region::Region;

    fn never() -> Result<(), NodeError> {
        Ok(())
    }

    #[test]
    fn excess_is_antisymmetric() {
        for (d, t) in [(3.0, 1.0), (-3.0, 1.0), (0.5, 1.0), (-0.5, 1.0), (2.0, 0.0)] {
            assert_eq!(excess(d, t), -excess(-d, t));
        }
        assert_eq!(excess(3.0, 1.0), 2.0);
        assert_eq!(excess(0.5, 1.0), 0.0);
    }

    #[test]
    fn relax_keeps_volume_and_lowers_a_spike() {
        let r = Region::on_grid(10.0, 0, 0, 33, 29);
        let mut h = Field::new(FieldKind::Height, r);
        h.set(16, 14, 0, 500.0);
        let (out, dep) = relax(&h, 50, 30.0, 0.2, never).unwrap();
        let s0: f64 = h.data().iter().map(|v| *v as f64).sum();
        let s1: f64 = out.data().iter().map(|v| *v as f64).sum();
        assert!((s0 - s1).abs() < 1e-2, "volume {s0} -> {s1}");
        assert!(out.get(16, 14, 0).unwrap() < 100.0);
        assert!(dep.data().iter().all(|v| *v >= 0.0));
        assert!(dep.get(15, 14, 0).unwrap() > 0.0);
        // a slope below the talus does not move
        let flat = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32);
        let (o, _) = relax(&flat, 10, 30.0, 0.2, never).unwrap();
        assert!(o.bits_eq(&flat));
    }

    #[test]
    fn relax_checks_cancel_every_step() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let h = Field::new(FieldKind::Height, r);
        let mut calls = 0;
        let res = relax(&h, 10, 30.0, 0.2, || {
            calls += 1;
            if calls == 3 {
                Err(NodeError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert!(matches!(res, Err(NodeError::Cancelled)));
        assert_eq!(calls, 3);
    }

    #[test]
    fn prepare_then_two_regions_at_the_same_time() {
        let s = Region::on_grid(64.0, -4, -4, 72, 72);
        let h = Field::from_fn(FieldKind::Height, s, |x, y, _| {
            if (30..40).contains(&x) && (30..40).contains(&y) {
                800.0
            } else {
                0.0
            }
        });
        let mut b = MemBackend::new(&SPEC, s).input("height", h.clone());
        let g = b.run_prepare(&TrialThermal).unwrap();
        let st = g.get::<ThermalState>().unwrap();
        assert_eq!(st.delta.region, s);
        let run = |r: Region| {
            let mut b = MemBackend::new(&SPEC, r)
                .input("height", h.crop(&r).unwrap())
                .global(g.clone());
            b.run(&TrialThermal).map(|()| {
                (
                    b.output_field("height").unwrap().clone(),
                    b.output_field("deposit").unwrap().clone(),
                )
            })
        };
        let (ra, rb) = (
            Region::on_grid(64.0, 0, 0, 40, 36),
            Region::on_grid(64.0, 20, 30, 40, 30),
        );
        let (a, bb) = par::join(|| run(ra), || run(rb));
        let (a, bb) = (a.unwrap(), bb.unwrap());
        let (sa, sb) = (run(ra).unwrap(), run(rb).unwrap());
        assert!(a.0.bits_eq(&sa.0) && a.1.bits_eq(&sa.1));
        assert!(bb.0.bits_eq(&sb.0) && bb.1.bits_eq(&sb.1));
        // the overlap agrees
        let o = Region::on_grid(64.0, 20, 30, 20, 6);
        assert!(a.0.crop(&o).unwrap().bits_eq(&bb.0.crop(&o).unwrap()));
        assert!(a.1.data().iter().any(|v| *v > 0.0));
    }

    #[test]
    fn refine_level_passes_the_parent_on() {
        let r = Region::on_grid(16.0, 0, 0, 8, 8);
        let s = Region::on_grid(64.0, 0, 0, 2, 2);
        let state = || {
            GlobalState::new(ThermalState {
                delta: Arc::new(Field::filled(FieldKind::Height, s, 2.0)),
                deposit: Arc::new(Field::filled(FieldKind::Mask, s, 0.0)),
            })
        };
        let pd = Field::filled(FieldKind::Mask, r, 1.5);
        let mut b = MemBackend::new(&SPEC, r)
            .with_level(LevelInfo {
                ratio_to_parent: 4,
                is_final: true,
            })
            .global(state())
            .input("height", Field::filled(FieldKind::Height, r, 10.0))
            .parent_output("deposit", pd);
        b.run(&TrialThermal).unwrap();
        // height = input + delta (sampled from the state), deposit = the parent's, clamped
        assert!(
            b.output_field("height")
                .unwrap()
                .data()
                .iter()
                .all(|v| *v == 12.0)
        );
        assert!(
            b.output_field("deposit")
                .unwrap()
                .data()
                .iter()
                .all(|v| *v == 1.0)
        );
        // a level without a state is a contract error
        let mut b = MemBackend::new(&SPEC, r).input("height", Field::new(FieldKind::Height, r));
        assert!(matches!(b.run(&TrialThermal), Err(NodeError::Contract(_))));
        // a first level off the state's pixel size is a contract error
        let mut b = MemBackend::new(&SPEC, r)
            .global(state())
            .input("height", Field::new(FieldKind::Height, r));
        assert!(matches!(b.run(&TrialThermal), Err(NodeError::Contract(_))));
        let p = Params::defaults(PARAMS).with("iterations", ParamValue::Int(3));
        assert!(Params::normalize(PARAMS, &p).is_ok());
    }
}
