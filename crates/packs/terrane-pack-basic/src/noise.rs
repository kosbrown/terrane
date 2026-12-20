//! `basic.noise`: fractal noise on world-space lattices (fBm, ridged, billow) and cellular
//! noise, with an optional domain warp. Pointwise; a source (no inputs).
//!
//! # The CPU reference (GP3 ports exactly this)
//!
//! Everything comes from `terrane_core::noise` (E3); this node adds no noise maths of its own.
//! Per pixel, with `w` the world position of the pixel centre (`noise::value::Grid`, Q32.32):
//!
//! 1. `key = NoiseKey::new(combine_seeds(ctx.seed(), seed), SALT)`.
//! 2. Warp (only when `warp > 0`): `w = Warp::new(&warp_fbm, warp, 1).apply(w)` with
//!    `warp_fbm = Fbm::new(key.with_salt(WARP_SALT), Gradient, Standard, period, WARP_OCTAVES,
//!    2, 0.5)`.
//! 3. Kinds `fbm`, `ridged`, `billow`: `n = Fbm::new(key, basis, mode, period, octaves,
//!    lacunarity, roughness).plan().eval(w)` (modes `Standard`, `Ridged`, `Billow`), about
//!    `-1..1`; `u = 0.5 * n + 0.5`.
//!    Kind `cellular`: `s = cellular2(key, lattice2(w, Freq::from_period_m(period)), jitter)`;
//!    `u = min(s.f1, 1)` (`nearest`), `min(s.f2 * CELL_F2_SCALE, 1)` (`second`) or
//!    `min(s.f2 - s.f1, 1)` (`edge`).
//! 4. `height = base + amplitude * u` (f32, this order).
//!
//! The many-positions paths (`FbmPlan::eval_many`, `cellular2_many`, `Warp::apply_many`) give
//! the same bits as the per-position forms, row by row through `ops::par`; tiles equal the whole.

use crate::common::{metres, number};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::noise::cellular::{CellSample, cellular2_many};
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan, render_many};
use terrane_core::noise::value::{Freq, NoiseKey, WPos};
use terrane_core::noise::warp::Warp;
use terrane_core::ops::hash::combine_seeds;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{Locality, NodeCost, NodeSpec, OutputSpec};

/// Salt of the noise key.
pub const SALT: u32 = 0xB0A5_1C01;
/// Salt of the warp noises (x and y then mix in `warp::SALT_X/SALT_Y`).
pub const WARP_SALT: u32 = 0xB0A5_1C02;
/// Octaves of the warp noise.
pub const WARP_OCTAVES: u32 = 4;
/// Most octaves of the sum.
pub const MAX_OCTAVES: i64 = 16;
/// Scale of F2 for the `second` cellular value (F2 is at most about 1.6 lattice units).
pub const CELL_F2_SCALE: f32 = 0.625;

const KINDS: &[(&str, &str)] = &[
    ("fbm", "fBm"),
    ("ridged", "Ridged"),
    ("billow", "Billow"),
    ("cellular", "Cellular"),
];
const BASES: &[(&str, &str)] = &[
    ("gradient", "Gradient"),
    ("value", "Value"),
    ("simplex", "Simplex"),
];
const CELL_VALUES: &[(&str, &str)] = &[
    ("nearest", "Nearest"),
    ("second", "Second nearest"),
    ("edge", "Edge"),
];

const NOT_CELLULAR: Cond = Cond::IsNot {
    param: "kind",
    value: CondValue::Enum("cellular"),
};
const CELLULAR: Cond = Cond::Is {
    param: "kind",
    value: CondValue::Enum("cellular"),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Change it for another pattern."),
    ParamSpec::new(
        "kind",
        "Kind",
        ParamKind::Enum {
            options: KINDS,
            default: "fbm",
        },
    )
    .ui(UiHint::Dropdown)
    .help("fBm gives rolling hills. Ridged gives sharp crests. Billow gives round hills and sharp valleys. Cellular gives cells around random points."),
    ParamSpec::new(
        "basis",
        "Basis",
        ParamKind::Enum {
            options: BASES,
            default: "gradient",
        },
    )
    .visible_when(NOT_CELLULAR)
    .help("The noise inside each octave. Gradient is smooth. Value is blockier. Simplex has fewer grid lines."),
    ParamSpec::new(
        "period",
        "Period",
        ParamKind::Float {
            min: 10.0,
            max: 200_000.0,
            soft_min: 500.0,
            soft_max: 12_000.0,
            default: 4000.0,
            step: 0.0,
            unit: Unit::Metres,
            log: true,
        },
    )
    .mutation(0.2)
    .help("Size of the largest features in metres."),
    ParamSpec::new(
        "octaves",
        "Octaves",
        ParamKind::Int {
            min: 1,
            max: MAX_OCTAVES,
            default: 8,
        },
    )
    .visible_when(NOT_CELLULAR)
    .help("Number of layers of detail. Each one is smaller than the last. More octaves cost more time."),
    ParamSpec::float("lacunarity", "Lacunarity", 1.5, 4.0, 2.0)
        .visible_when(NOT_CELLULAR)
        .help("How much smaller each octave is than the one before."),
    ParamSpec::float("roughness", "Roughness", 0.0, 1.0, 0.5)
        .visible_when(NOT_CELLULAR)
        .mutation(0.2)
        .help("How strong each octave is against the one before. High values give rough ground."),
    ParamSpec::new(
        "cell_value",
        "Cell Value",
        ParamKind::Enum {
            options: CELL_VALUES,
            default: "nearest",
        },
    )
    .visible_when(CELLULAR)
    .help("Nearest gives cones that rise away from each point. Second nearest gives domes. Edge gives ridges along the cell borders."),
    ParamSpec::float("jitter", "Jitter", 0.0, 1.0, 1.0)
        .visible_when(CELLULAR)
        .help("How far the points move from a regular grid. 0 gives a grid."),
    metres(
        "warp",
        "Warp",
        (0.0, 100_000.0),
        (0.0, 3000.0),
        0.0,
    )
    .mutation(0.2)
    .help("Bends the pattern by up to this many metres. 0 is off. Warp costs extra time."),
    metres(
        "amplitude",
        "Amplitude",
        (0.0, 16_384.0),
        (100.0, 3000.0),
        1500.0,
    )
    .mutation(0.2)
    .help("Height from the lowest to the highest point of the noise, in metres."),
    number(
        "base",
        "Base",
        (-16_384.0, 16_384.0),
        (-500.0, 1000.0),
        0.0,
        Unit::Metres,
    )
    .help("Height of the lowest point, in metres."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Makes a height field from noise. Use it as the start of most terrains. The pattern is fixed to world positions, so it does not move when you change the resolution.",
    params: PARAMS,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    cost: NodeCost {
        ns_per_px: 50.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.noise", "Noise", "basic")
};

/// The noise kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseKind {
    Fbm,
    Ridged,
    Billow,
    Cellular,
}

/// Which cellular distance becomes the height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellValue {
    Nearest,
    Second,
    Edge,
}

/// The settings of one Noise node, read from its parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct NoiseSettings {
    pub kind: NoiseKind,
    /// The fractal sum (for cellular: only `key` and `freq` are used).
    pub fbm: Fbm,
    pub cell_value: CellValue,
    pub jitter: f32,
    /// The domain warp, if any.
    pub warp: Option<Warp>,
    pub amplitude: f32,
    pub base: f32,
}

fn basis(s: &str) -> Result<Basis, NodeError> {
    match s {
        "gradient" => Ok(Basis::Gradient),
        "value" => Ok(Basis::Value),
        "simplex" => Ok(Basis::Simplex),
        _ => Err(NodeError::bad_param(
            "basis",
            format!("unknown basis `{s}`"),
        )),
    }
}

impl NoiseSettings {
    /// Read the settings; `node_seed` is `ctx.seed()`.
    pub fn from_params(p: &Params, node_seed: u64) -> Result<Self, NodeError> {
        let kind = match p.choice("kind")? {
            "fbm" => NoiseKind::Fbm,
            "ridged" => NoiseKind::Ridged,
            "billow" => NoiseKind::Billow,
            "cellular" => NoiseKind::Cellular,
            k => return Err(NodeError::bad_param("kind", format!("unknown kind `{k}`"))),
        };
        let mode = match kind {
            NoiseKind::Ridged => FbmMode::Ridged,
            NoiseKind::Billow => FbmMode::Billow,
            _ => FbmMode::Standard,
        };
        let key = NoiseKey::new(combine_seeds(node_seed, p.seed("seed")?), SALT);
        let period = p.float32("period")?;
        let octaves = p.int("octaves")?.clamp(1, MAX_OCTAVES) as u32;
        let fbm = Fbm::new(
            key,
            basis(p.choice("basis")?)?,
            mode,
            period,
            octaves,
            p.float32("lacunarity")?,
            p.float32("roughness")?,
        )?;
        let cell_value = match p.choice("cell_value")? {
            "nearest" => CellValue::Nearest,
            "second" => CellValue::Second,
            "edge" => CellValue::Edge,
            c => {
                return Err(NodeError::bad_param(
                    "cell_value",
                    format!("unknown cell value `{c}`"),
                ));
            }
        };
        let warp_m = p.float32("warp")?;
        let warp = if warp_m > 0.0 {
            let wf = Fbm::new(
                key.with_salt(WARP_SALT),
                Basis::Gradient,
                FbmMode::Standard,
                period,
                WARP_OCTAVES,
                2.0,
                0.5,
            )?;
            Some(Warp::new(&wf, warp_m, 1)?)
        } else {
            None
        };
        let amplitude = p.float32("amplitude")?;
        let base = p.float32("base")?;
        if !(amplitude.is_finite() && base.is_finite()) {
            return Err(NodeError::bad_param("amplitude", "must be finite"));
        }
        Ok(Self {
            kind,
            fbm,
            cell_value,
            jitter: p.float32("jitter")?,
            warp,
            amplitude,
            base,
        })
    }

    /// The fractal plan (host work per octave).
    pub fn plan(&self) -> Result<FbmPlan, NodeError> {
        self.fbm.plan()
    }

    /// The unit value `u` of a cellular sample (step 3).
    #[inline]
    pub fn cell_unit(&self, s: &CellSample) -> f32 {
        match self.cell_value {
            CellValue::Nearest => s.f1.min(1.0),
            CellValue::Second => (s.f2 * CELL_F2_SCALE).min(1.0),
            CellValue::Edge => (s.f2 - s.f1).min(1.0),
        }
    }

    /// Step 4: the height of a unit value.
    #[inline]
    pub fn height_of(&self, u: f32) -> f32 {
        self.base + self.amplitude * u
    }
}

/// The noise on `region` (one channel, metres). Rows run through `ops::par`.
pub fn render(region: Region, s: &NoiseSettings) -> Result<Field, NodeError> {
    let plan = s.plan()?;
    let mut out = Field::new(FieldKind::Height, region).with_unit(Unit::Metres);
    render_many(&mut out, |ps, row| {
        let mut warped;
        let ps: &[WPos] = match &s.warp {
            Some(w) => {
                warped = vec![WPos::default(); ps.len()];
                w.apply_many(ps, &mut warped);
                &warped
            }
            None => ps,
        };
        match s.kind {
            NoiseKind::Cellular => {
                let mut cs = vec![CellSample::default(); ps.len()];
                cellular2_many(s.fbm.key, s.fbm.freq, s.jitter, ps, &mut cs);
                for (v, c) in row.iter_mut().zip(&cs) {
                    *v = s.height_of(s.cell_unit(c));
                }
            }
            _ => {
                plan.eval_many(ps, row);
                for v in row.iter_mut() {
                    *v = s.height_of(0.5 * *v + 0.5);
                }
            }
        }
    })?;
    Ok(out)
}

/// The reference value of one pixel centre (the per-position forms; no caches), for tests and
/// for GPU parity checks.
pub fn value_at(s: &NoiseSettings, w: WPos) -> Result<f32, NodeError> {
    let w = match &s.warp {
        Some(wp) => wp.apply(w),
        None => w,
    };
    Ok(match s.kind {
        NoiseKind::Cellular => {
            let p = terrane_core::noise::value::lattice2(w, s.fbm.freq);
            let c = terrane_core::noise::cellular::cellular2(s.fbm.key, &p, s.jitter);
            s.height_of(s.cell_unit(&c))
        }
        _ => s.height_of(0.5 * s.plan()?.eval(w) + 0.5),
    })
}

/// The period as a frequency (for cellular use outside this module).
pub fn freq_of(period_m: f32) -> Result<Freq, NodeError> {
    Freq::from_period_m(period_m)
}

/// Rule 11 bound of the Noise node in ns per pixel and core. 100 (the guideline) in optimised
/// builds without debug assertions, where the defaults take about 55 ns. Test builds of the dev
/// profile keep overflow checks and debug assertions in terrane-core, which make the gradient
/// and simplex bases about 3x slower (defaults about 180 ns): the bound there is 250.
pub const MAX_NS_PER_PX: f32 = if cfg!(debug_assertions) { 250.0 } else { 100.0 };

/// The Noise node.
pub struct Noise;

impl Node for Noise {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            max_ns_per_px: Some(MAX_NS_PER_PX),
            ..ConformanceCfg::for_locality(Locality::Pointwise)
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let s = NoiseSettings::from_params(ctx.p(), ctx.seed())?;
        let out = render(ctx.region(), &s)?;
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::noise::value::Grid;
    use terrane_core::params::ParamValue;

    fn params(kind: &str) -> Params {
        Params::defaults(PARAMS).with("kind", ParamValue::Enum(kind.into()))
    }

    #[test]
    fn every_kind_matches_the_per_pixel_reference() {
        let r = Region::on_grid(16.0, -37, 2001, 40, 23);
        let g = Grid::from_region(&r).unwrap();
        for kind in ["fbm", "ridged", "billow", "cellular"] {
            for warp in [0.0, 800.0] {
                let p = params(kind)
                    .with("warp", ParamValue::Float(warp))
                    .with("period", ParamValue::Float(600.0));
                let s = NoiseSettings::from_params(&p, 5).unwrap();
                assert_eq!(s.warp.is_some(), warp > 0.0);
                let f = render(r, &s).unwrap();
                for y in 0..r.h {
                    for x in 0..r.w {
                        let e = value_at(&s, g.center(x, y)).unwrap();
                        let v = f.get(x, y, 0).unwrap();
                        assert_eq!(v.to_bits(), e.to_bits(), "{kind} {warp} {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn values_stay_in_base_plus_amplitude() {
        let r = Region::on_grid(8.0, 100, -300, 128, 128);
        for kind in ["fbm", "ridged", "billow", "cellular"] {
            for cv in ["nearest", "second", "edge"] {
                let p = params(kind)
                    .with("cell_value", ParamValue::Enum(cv.into()))
                    .with("period", ParamValue::Float(300.0))
                    .with("base", ParamValue::Float(100.0))
                    .with("amplitude", ParamValue::Float(1000.0));
                let s = NoiseSettings::from_params(&p, 1).unwrap();
                let f = render(r, &s).unwrap();
                let (lo, hi) = f.min_max(0).unwrap();
                assert!(
                    lo >= 100.0 - 1e-3 && hi <= 1100.0 + 1e-3,
                    "{kind} {cv}: {lo} {hi}"
                );
                assert!(hi - lo > 200.0, "{kind} {cv}: flat {lo} {hi}");
            }
        }
    }

    #[test]
    fn tiles_equal_whole_bit_for_bit() {
        let p = params("ridged").with("warp", ParamValue::Float(500.0));
        let s = NoiseSettings::from_params(&p, 9).unwrap();
        let whole = Region::on_grid(8.0, 101, -77, 64, 48);
        let w = render(whole, &s).unwrap();
        for (x, y, tw, th) in [(0, 0, 17, 13), (17, 13, 47, 35), (5, 30, 20, 18)] {
            let t = Region::on_grid(8.0, 101 + x, -77 + y, tw, th);
            assert!(render(t, &s).unwrap().bits_eq(&w.crop(&t).unwrap()));
        }
    }

    #[test]
    fn seeds_change_the_pattern() {
        let r = Region::on_grid(32.0, 0, 0, 32, 32);
        let a = render(r, &NoiseSettings::from_params(&params("fbm"), 1).unwrap()).unwrap();
        let b = render(r, &NoiseSettings::from_params(&params("fbm"), 2).unwrap()).unwrap();
        let p = params("fbm").with("seed", ParamValue::Seed(77));
        let c = render(r, &NoiseSettings::from_params(&p, 1).unwrap()).unwrap();
        assert!(!a.bits_eq(&b));
        assert!(!a.bits_eq(&c));
    }

    #[test]
    fn bad_params_are_errors() {
        let bad = params("nonsense");
        assert!(NoiseSettings::from_params(&bad, 0).is_err());
        let bad = params("fbm").with("basis", ParamValue::Enum("x".into()));
        assert!(NoiseSettings::from_params(&bad, 0).is_err());
        let bad = params("cellular").with("cell_value", ParamValue::Enum("x".into()));
        assert!(NoiseSettings::from_params(&bad, 0).is_err());
        assert!(freq_of(0.0).is_err());
        assert!(freq_of(100.0).is_ok());
    }

    #[test]
    fn cell_units_are_clamped() {
        let s = NoiseSettings::from_params(&params("cellular"), 0).unwrap();
        let c = CellSample {
            f1: 2.0,
            f2: 3.0,
            ..CellSample::default()
        };
        assert_eq!(s.cell_unit(&c), 1.0);
        let mut e = s.clone();
        e.cell_value = CellValue::Edge;
        let c = CellSample {
            f1: 0.25,
            f2: 0.5,
            ..CellSample::default()
        };
        assert_eq!(e.cell_unit(&c), 0.25);
        e.cell_value = CellValue::Second;
        assert_eq!(e.cell_unit(&c), 0.5 * CELL_F2_SCALE);
    }

    #[test]
    fn node_runs_on_mem_backend() {
        let r = Region::on_grid(32.0, 0, 0, 16, 16);
        let mut b = MemBackend::new(&SPEC, r);
        b.run(&Noise).unwrap();
        let f = b.output_field("height").unwrap();
        assert_eq!(f.region, r);
        assert!(f.all_finite());
    }
}
