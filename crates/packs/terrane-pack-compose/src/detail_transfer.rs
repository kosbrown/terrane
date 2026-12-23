//! `compose.detail_transfer` (Detail Transfer): moves the small-scale detail of one terrain
//! onto another (plan 3.8, transposition).
//!
//! With `LP` the Gaussian low-pass of standard deviation `scale` (`ops::blur`) and `LP2` the
//! one of `2 * scale` (the local statistics window):
//!
//! ```text
//! D_s   = S - LP(S)                                   detail of the source
//! a     = 1 + match_amplitude * (amp(T) / amp(S) - 1) amp(X) = sqrt(LP2((X - LP(X))^2)), ratio at most 16
//! M     = max(0, a * (1 + slope_adapt * (slope(T) - LP2(slope(T)))))
//! D'    = M * D_s - LP(M * D_s)                       high-passed again after the modulation
//! Add:      out = T + gain * D'
//! Replace:  out = LP(T) + gain * D'
//! ```
//!
//! `D'` is a high-pass of a field, so its integral over the plane is zero for every setting:
//! Add keeps the target's volume (mean height), whatever `match_amplitude`, `slope_adapt` and
//! `gain` are. Over a finite area only the detail within about `3 * scale` of its border can
//! move volume across it.
//!
//! Halo: `2 r(scale) + r(2 scale) + 1` pixels with `r(s) = ceil(3 s / px)` when a statistic is
//! used, `2 r(scale)` when `match_amplitude = slope_adapt = 0`. A halo above 512 pixels makes the
//! evaluator run the node on a coarser grid and add the change back with `DeltaOf(target)`.

use crate::common::{Cancel, metres, number};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::{blur, gradient, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Largest amplitude ratio `amp(T) / amp(S)` used by `match_amplitude`.
pub const MAX_AMPLITUDE_RATIO: f32 = 16.0;
/// Detail amplitudes below this (metres) count as this (no division by zero).
pub const MIN_AMPLITUDE_M: f32 = 1e-4;

/// Options of `mode`.
pub const MODE_OPTIONS: &[(&str, &str)] = &[("add", "Add"), ("replace", "Replace")];

static PARAMS: &[ParamSpec] = &[
    metres(
        "scale",
        "Detail scale",
        (0.1, 100_000.0),
        (10.0, 1000.0),
        120.0,
    )
    .help(
        "Size of the detail to move, in metres. Shapes smaller than this count as detail; \
             larger shapes stay as they are.",
    )
    .mutation(0.2),
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: MODE_OPTIONS,
            default: "add",
        },
    )
    .help(
        "Add puts the source detail on top of the target and keeps its volume. Replace takes \
         away the target's own detail first.",
    ),
    number("gain", "Gain", (-10.0, 10.0), (0.0, 2.0), 1.0)
        .help("Strength of the moved detail. 1 keeps its size; 0 adds none.")
        .mutation(0.1),
    ParamSpec::float("match_amplitude", "Match amplitude", 0.0, 1.0, 0.0)
        .help(
            "At 1 the moved detail takes the strength of the target's own detail at each place. \
             At 0 it keeps the source strength.",
        )
        .mutation(0.1),
    number("slope_adapt", "Slope adapt", (0.0, 10.0), (0.0, 2.0), 0.0)
        .help(
            "More detail on slopes steeper than their surroundings and less on flatter ground. \
             0 is off.",
        )
        .mutation(0.1),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Moves the small detail of a source terrain onto a target terrain. The large shapes of \
           the target stay. In Add mode the target keeps its volume.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("target", "Target", PortKind::Height),
        InputSpec::new("source", "Source", PortKind::Height),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::DeltaOf("target"))
    ],
    locality: Locality::Halo,
    primary: Some(("target", "height")),
    cost: NodeCost {
        ns_per_px: 400.0,
        mem_layers: 10,
    },
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("compose.detail_transfer", "Detail Transfer", "Compose")
};

/// How the detail is put on the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Add,
    Replace,
}

/// The settings of one Detail Transfer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub scale_m: f64,
    pub mode: Mode,
    pub gain: f32,
    pub match_amplitude: f32,
    pub slope_adapt: f32,
}

impl Settings {
    /// Read the parameters.
    pub fn new(p: &Params) -> Result<Settings, NodeError> {
        let scale_m = p.float("scale")?;
        if !(scale_m.is_finite() && scale_m > 0.0) {
            return Err(NodeError::bad_param("scale", "must be above 0"));
        }
        Ok(Settings {
            scale_m,
            mode: match p.choice("mode")? {
                "add" => Mode::Add,
                "replace" => Mode::Replace,
                o => return Err(NodeError::bad_param("mode", format!("unknown mode `{o}`"))),
            },
            gain: p.float32("gain")?,
            match_amplitude: p.float32("match_amplitude")?,
            slope_adapt: p.float32("slope_adapt")?,
        })
    }

    /// True when the modulation `M` is not 1 everywhere.
    pub fn uses_statistics(&self) -> bool {
        self.match_amplitude > 0.0 || self.slope_adapt != 0.0
    }

    /// Halo in pixels at pixel size `px`.
    pub fn halo_px(&self, px: f64) -> u32 {
        let r1 = blur::halo_px(self.scale_m, px);
        if self.uses_statistics() {
            let r2 = blur::halo_px(2.0 * self.scale_m, px);
            2 * r1 + r2 + 1
        } else {
            2 * r1
        }
    }
}

/// `f(values of every input at the pixel)` on `out`. Every input covers `out`.
fn combine<const N: usize>(
    out: Region,
    kind: FieldKind,
    inputs: [&Field; N],
    f: impl Fn([f32; N]) -> f32 + Sync,
) -> Result<Field, NodeError> {
    let crops: Vec<Field> = inputs
        .iter()
        .map(|i| {
            if i.region == out {
                Ok((*i).clone())
            } else {
                i.crop(&out)
            }
        })
        .collect::<Result<_, _>>()?;
    let mut dst = Field::new(kind, out);
    let w = out.w as usize;
    par::for_rows_mut(&mut dst, |rows, vals| {
        let y0 = rows.start as usize;
        for (k, v) in vals.iter_mut().enumerate() {
            let i = y0 * w + k;
            let mut a = [0.0f32; N];
            for (s, c) in a.iter_mut().zip(&crops) {
                *s = c.data()[i];
            }
            *v = f(a);
        }
    });
    Ok(dst)
}

/// The modulated, twice high-passed detail `D'` on `out` from `source` and `target` (both
/// covering `out` grown by [`Settings::halo_px`]).
pub fn transferred_detail(
    s: &Settings,
    source: &Field,
    target: &Field,
    out: Region,
    cancel: &Cancel,
) -> Result<Field, NodeError> {
    let sigma = s.scale_m;
    let rm = out.expand_px(blur::halo_px(sigma, out.px));
    let check = || {
        if cancel.is_set() {
            Err(NodeError::Cancelled)
        } else {
            Ok(())
        }
    };
    let md = if s.uses_statistics() {
        amplitude_modulated(s, source, target, rm, &check)?
    } else {
        high_pass(source, rm, sigma)?
    };
    check()?;
    high_pass(&md, out, sigma)
}

/// `f` minus its Gaussian blur of `sigma_m` metres, on `region`.
fn high_pass(f: &Field, region: Region, sigma_m: f64) -> Result<Field, NodeError> {
    combine(
        region,
        FieldKind::Scalar,
        [f, &blur::gaussian(f, region, sigma_m)?],
        |[a, b]| a - b,
    )
}

/// The detail of `source` on `rm`, scaled to the local amplitude of the target's detail
/// (`match_amplitude`) and by the target's slope against its mean (`slope_adapt`).
fn amplitude_modulated(
    s: &Settings,
    source: &Field,
    target: &Field,
    rm: Region,
    check: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let sigma = s.scale_m;
    let rd = rm.expand_px(blur::halo_px(2.0 * sigma, rm.px));
    let ds = high_pass(source, rd, sigma)?;
    check()?;
    let dt = high_pass(target, rd, sigma)?;
    check()?;
    let sq = |d: &Field| combine(rd, FieldKind::Scalar, [d], |[v]| v * v);
    let var_s = blur::gaussian(&sq(&ds)?, rm, 2.0 * sigma)?;
    let var_t = blur::gaussian(&sq(&dt)?, rm, 2.0 * sigma)?;
    check()?;
    let slope = gradient::slope(target, rd)?;
    let mean_slope = blur::gaussian(&slope, rm, 2.0 * sigma)?;
    check()?;
    let (ma, sa) = (s.match_amplitude, s.slope_adapt);
    combine(
        rm,
        FieldKind::Scalar,
        [&ds, &var_s, &var_t, &slope, &mean_slope],
        |[d, vs, vt, sl, msl]| {
            let amp_s = vs.max(0.0).sqrt().max(MIN_AMPLITUDE_M);
            let amp_t = vt.max(0.0).sqrt();
            let ratio = (amp_t / amp_s).min(MAX_AMPLITUDE_RATIO);
            let a = 1.0 + ma * (ratio - 1.0);
            let m = (a * (1.0 + sa * (sl - msl))).max(0.0);
            m * d
        },
    )
}

/// The Detail Transfer node.
pub struct DetailTransfer;

impl Node for DetailTransfer {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        match Settings::new(p) {
            Ok(s) => f64::from(s.halo_px(px)) * px,
            Err(_) => 0.0,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let p = ctx.p().clone();
        eval_with(ctx, &p)
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            volume: true,
            ..ConformanceCfg::for_locality(Locality::Halo)
        }
    }
}

/// [`DetailTransfer`]'s eval with the parameters `p` (normalised) instead of `ctx.p()`.
pub fn eval_with(ctx: &mut EvalCtx, p: &Params) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let out = ctx.region();
    let s = Settings::new(p)?;
    let target = ctx
        .field("target")
        .ok_or_else(|| NodeError::MissingInput("target".into()))?;
    let source = ctx
        .field("source")
        .ok_or_else(|| NodeError::MissingInput("source".into()))?;
    let cancel = Cancel::of(ctx);
    let d = transferred_detail(&s, source, target, out, &cancel)?;
    ctx.cancelled()?;
    let base = match s.mode {
        Mode::Add => target.crop(&out)?,
        Mode::Replace => blur::gaussian(target, out, s.scale_m)?,
    };
    let g = s.gain;
    let h =
        combine(out, FieldKind::Height, [&base, &d], |[b, d]| b + g * d)?.with_unit(target.unit);
    ctx.cancelled()?;
    ctx.set("height", h);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;
    use terrane_core::ops::hash::hash_unit;
    use terrane_core::params::ParamValue;
    use terrane_core::world::WorldInfo;

    fn params(set: &[(&str, ParamValue)]) -> Params {
        let mut p = Params::defaults(PARAMS);
        for (k, v) in set {
            p.set(*k, v.clone());
        }
        p
    }

    #[test]
    fn halo_follows_the_statistics() {
        let s = Settings::new(&params(&[])).unwrap();
        assert!(!s.uses_statistics());
        assert_eq!(s.halo_px(10.0), 2 * 36);
        let s = Settings::new(&params(&[("slope_adapt", ParamValue::Float(1.0))])).unwrap();
        assert_eq!(s.halo_px(10.0), 2 * 36 + 72 + 1);
        assert_eq!(DetailTransfer.halo_m(&params(&[]), 10.0, "source"), 720.0);
        assert!(Settings::new(&params(&[("mode", ParamValue::Enum("x".into()))])).is_err());
    }

    /// A hill with noise detail inside a disc (zero outside), on `r`.
    fn detailed(r: Region, salt: u32, centre: [f64; 2], radius: f64, amp: f32) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let [ix, iy] = r.world_px();
            let p = r.pixel_center(x as i64, y as i64);
            let d = (p - glam::DVec2::from(centre)).length() / radius;
            let hill = (1.0 - d).max(0.0) as f32 * 300.0;
            let n = hash_unit(9, salt, ix + x as i64, iy + y as i64, 0) - 0.5;
            let inside = (1.0 - d).clamp(0.0, 0.2) as f32 * 5.0;
            hill + amp * n * inside
        })
    }

    fn run(p: &Params, out: Region, target: Field, source: Field) -> Field {
        let w = WorldInfo::default();
        let plan = plan_inputs(&DetailTransfer, p, out, &w);
        let mut b = MemBackend::new(&SPEC, out)
            .with_params(p)
            .unwrap()
            .input("target", target.crop(&plan[0].region).unwrap())
            .input("source", source.crop(&plan[1].region).unwrap());
        b.run(&DetailTransfer).unwrap();
        b.output_field("height").unwrap().as_ref().clone()
    }

    fn mean(f: &Field) -> f64 {
        f.data().iter().map(|v| f64::from(*v)).sum::<f64>() / f.data().len() as f64
    }

    /// The definition of done: Add keeps the target mean with match_amplitude 1 and
    /// slope_adapt 1 (and for other settings).
    #[test]
    fn add_keeps_the_target_mean() {
        let out = Region::on_grid(8.0, 0, 0, 256, 256);
        let big = out.expand_px(400);
        let target = detailed(big, 1, [1024.0, 1024.0], 700.0, 40.0);
        let source = detailed(big, 2, [900.0, 1100.0], 600.0, 120.0);
        for (ma, sa, gain) in [
            (1.0, 1.0, 1.0),
            (0.0, 0.0, 1.0),
            (0.5, 2.0, 3.0),
            (1.0, 1.0, -1.5),
        ] {
            let p = params(&[
                ("scale", ParamValue::Float(40.0)),
                ("match_amplitude", ParamValue::Float(ma)),
                ("slope_adapt", ParamValue::Float(sa)),
                ("gain", ParamValue::Float(gain)),
            ]);
            let o = run(&p, out, target.clone(), source.clone());
            let t = target.crop(&out).unwrap();
            let dm = mean(&o) - mean(&t);
            let ma_abs = o
                .data()
                .iter()
                .zip(t.data())
                .map(|(a, b)| f64::from((a - b).abs()))
                .sum::<f64>()
                / o.data().len() as f64;
            assert!(ma_abs > 0.5, "the node changed nothing ({ma_abs})");
            assert!(
                dm.abs() <= 1e-3 * ma_abs,
                "ma {ma} sa {sa}: mean change {dm} vs mean |change| {ma_abs}"
            );
        }
    }

    #[test]
    fn replace_takes_the_source_detail() {
        let out = Region::on_grid(8.0, 0, 0, 128, 128);
        let big = out.expand_px(200);
        // a flat target with its own detail and a source with detail: Replace with gain 1 and
        // no statistics gives LP(T) + D_s - LP(D_s)
        let target = detailed(big, 3, [512.0, 512.0], 5000.0, 60.0);
        let source = Field::filled(FieldKind::Height, big, 100.0);
        let p = params(&[
            ("scale", ParamValue::Float(30.0)),
            ("mode", ParamValue::Enum("replace".into())),
        ]);
        let o = run(&p, out, target.clone(), source);
        // source without detail: the result is the low-passed target
        let lp = blur::gaussian(&target, out, 30.0).unwrap();
        for (a, b) in o.data().iter().zip(lp.data()) {
            assert!((a - b).abs() < 1e-3);
        }
    }

    #[test]
    fn identical_terrains_with_gain_zero_are_unchanged() {
        let out = Region::on_grid(8.0, 0, 0, 64, 64);
        let big = out.expand_px(200);
        let t = detailed(big, 4, [256.0, 256.0], 400.0, 50.0);
        let p = params(&[("gain", ParamValue::Float(0.0))]);
        let o = run(&p, out, t.clone(), t.clone());
        assert!(o.bits_eq(&t.crop(&out).unwrap()));
    }

    #[test]
    fn match_amplitude_scales_the_detail_to_the_target() {
        let out = Region::on_grid(8.0, 0, 0, 128, 128);
        let big = out.expand_px(300);
        // noise everywhere: target detail amplitude 10, source 100
        let noise = |salt: u32, amp: f32| {
            Field::from_fn(FieldKind::Height, big, |x, y, _| {
                let [ix, iy] = big.world_px();
                amp * (hash_unit(5, salt, ix + x as i64, iy + y as i64, 0) - 0.5)
            })
        };
        let t = noise(1, 10.0);
        let s = noise(2, 100.0);
        let rms = |f: &Field, g: &Field| {
            (f.data()
                .iter()
                .zip(g.data())
                .map(|(a, b)| f64::from((a - b) * (a - b)))
                .sum::<f64>()
                / f.data().len() as f64)
                .sqrt()
        };
        let tc = t.crop(&out).unwrap();
        let off = run(&params(&[]), out, t.clone(), s.clone());
        let on = run(
            &params(&[("match_amplitude", ParamValue::Float(1.0))]),
            out,
            t.clone(),
            s.clone(),
        );
        let (a, b) = (rms(&off, &tc), rms(&on, &tc));
        assert!(b < 0.2 * a, "matched {b} vs unmatched {a}");
    }
}
