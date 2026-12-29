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
//!    `min(s.f2 - s.f1, 1)` (`edge`); cell value `exact_edge` (HR12):
//!    `u = min(EXACT_EDGE_SCALE * edge_distance2(key, lattice2(..), jitter), 1)`.
//!    Kinds of HR12, from the same `Fbm` (mode `Standard`, its plan gives keys, frequencies,
//!    offsets and amplitudes): `damped_ridged` and `damped_turbulence`:
//!    `n = DampedPlan::new(&plan, Ridged | Turbulence).eval(w)`; `exponential`:
//!    `n = ExponentialPlan::new(&plan).eval(w)` (the basis parameter is not used); `u = 0.5 n + 0.5`.
//!    These kinds and the exact edge run on the CPU only (the GPU kernel declines them).
//!    Kind `dendritic` (HL8): `u = DendriticPlan::new(key, period, min(octaves, 6), roughness,
//!    ridges).eval(w)` (`crate::dendritic`: the distance to a branching network of downhill
//!    links, after Gaillard et al. 2019, "Dendry"); basis and lacunarity are not used. CPU only.
//!    Kinds of HL22, from the same `Fbm` plan (keys, frequencies, offsets, amplitudes; the
//!    basis is not used): `gabor`: `n = GaborPlan::new(&plan, shape).eval(w)` (Lagae et al.
//!    2009); `phasor`: `n = PhasorPlan::new(&plan, shape).eval(w)` (Tricard et al. 2019), with
//!    `shape = WaveShape::new(direction, anisotropy, bandwidth)`; `wavelet`:
//!    `n = WaveletPlan::new(&plan, tile).eval(w)` with `tile = WaveletTile::new(key)` (Cook and
//!    DeRose 2005; built once per settings); `u = 0.5 n + 0.5`. CPU only.
//! 4. `height = base + amplitude * u` (f32, this order).
//!
//! Octave fade (HR7, parameter `octave_fade`, off by default): before step 3 the plan of the
//! non-cellular kinds becomes `plan.faded(px_q)` (`terrane_core::noise::fbm`), with `px_q` the
//! pixel size of the request (`Grid::from_region(region).px_q`). An octave whose period is
//! below 2 pixels fades out (`smoothstep(1, 2, period in pixels)`), one of 1 pixel or less is
//! skipped, and the faded part of a ridged or billow term is replaced by its mean (Norton,
//! Rockwood and Skolmoski 1982, clamping). Kinds `fbm`, `ridged`, `billow` and `exponential`
//! (which builds on the faded plan); the cellular and damped kinds ignore the setting
//! (`NoiseKind::fades`). With the fade off nothing changes, so old projects keep their bits.
//!
//! The many-positions paths (`FbmPlan::eval_many`, `cellular2_many`, `Warp::apply_many`) give
//! the same bits as the per-position forms, row by row through `ops::par`; tiles equal the whole.
//! The dendritic kind keeps one `DendriticCache` per band of rows (no effect on the bits).

use crate::common::{metres, number};
use crate::dendritic::{DendriticCache, DendriticPlan, MAX_LEVELS};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::noise::cellular::{CellSample, cellular2_many, edge_distance2_many};
use terrane_core::noise::damped::{DampedForm, DampedPlan};
use terrane_core::noise::exponential::ExponentialPlan;
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan, render_many};
use terrane_core::noise::gabor::{GaborPlan, MAX_BANDWIDTH, MIN_BANDWIDTH, WaveShape};
use terrane_core::noise::phasor::PhasorPlan;
use terrane_core::noise::value::{Freq, Grid, NoiseKey, WPos};
use terrane_core::noise::warp::Warp;
use terrane_core::noise::wavelet::{WaveletPlan, WaveletTile};
use terrane_core::ops::hash::combine_seeds;
use terrane_core::ops::par;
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
/// Scale of the exact edge distance (lattice units) for the `exact_edge` cell value. Near an
/// edge F2 - F1 grows about twice as fast as the distance; 1.5 keeps the slopes of the two edge
/// values alike while the centres of large cells (distance above 2/3) rarely reach the clamp at
/// 1: 0.03% of the pixels of the 1024 px fixture render, against 1.1% with 2.
pub const EXACT_EDGE_SCALE: f32 = 1.5;
/// Default Anisotropy of the wave kinds (HL22): stripes that keep to the direction within
/// +-18 degrees, so they read as one grain but still wander.
pub const DEFAULT_ANISOTROPY: f32 = 0.8;
/// Default Bandwidth of the wave kinds (HL22): wave trains about two periods long either side
/// of each impulse (bell radius `period / 0.5`).
pub const DEFAULT_BANDWIDTH: f32 = 0.5;

const KINDS: &[(&str, &str)] = &[
    ("fbm", "fBm"),
    ("ridged", "Ridged"),
    ("billow", "Billow"),
    ("cellular", "Cellular"),
    ("damped_ridged", "Damped ridged"),
    ("damped_turbulence", "Damped turbulence"),
    ("exponential", "Exponential"),
    ("dendritic", "Dendritic"),
    ("gabor", "Gabor"),
    ("phasor", "Phasor"),
    ("wavelet", "Wavelet"),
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
    ("exact_edge", "Exact edge"),
];

const NOT_CELLULAR: Cond = Cond::IsNot {
    param: "kind",
    value: CondValue::Enum("cellular"),
};
const NOT_EXPONENTIAL: Cond = Cond::IsNot {
    param: "kind",
    value: CondValue::Enum("exponential"),
};
const NOT_DENDRITIC: Cond = Cond::IsNot {
    param: "kind",
    value: CondValue::Enum("dendritic"),
};
const DENDRITIC: Cond = Cond::Is {
    param: "kind",
    value: CondValue::Enum("dendritic"),
};
/// The kinds of oriented waves (HL22), which read Direction, Anisotropy and Bandwidth.
const WAVES: Cond = Cond::Any(&[
    Cond::Is {
        param: "kind",
        value: CondValue::Enum("gabor"),
    },
    Cond::Is {
        param: "kind",
        value: CondValue::Enum("phasor"),
    },
]);
/// The kinds whose sums use a basis noise (not cellular, exponential, dendritic or HL22's).
const HAS_BASIS: Cond = Cond::All(&[
    NOT_CELLULAR,
    NOT_EXPONENTIAL,
    NOT_DENDRITIC,
    Cond::IsNot {
        param: "kind",
        value: CondValue::Enum("gabor"),
    },
    Cond::IsNot {
        param: "kind",
        value: CondValue::Enum("phasor"),
    },
    Cond::IsNot {
        param: "kind",
        value: CondValue::Enum("wavelet"),
    },
]);
/// The kinds whose octaves shrink by the lacunarity (the dendritic levels halve).
const HAS_LACUNARITY: Cond = Cond::All(&[NOT_CELLULAR, NOT_DENDRITIC]);
const CELLULAR: Cond = Cond::Is {
    param: "kind",
    value: CondValue::Enum("cellular"),
};
/// The kinds that offer the octave fade (HR7).
const FADES: Cond = Cond::Any(&[
    Cond::Is {
        param: "kind",
        value: CondValue::Enum("fbm"),
    },
    Cond::Is {
        param: "kind",
        value: CondValue::Enum("ridged"),
    },
    Cond::Is {
        param: "kind",
        value: CondValue::Enum("billow"),
    },
    Cond::Is {
        param: "kind",
        value: CondValue::Enum("exponential"),
    },
]);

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
    .help("fBm gives rolling hills. Ridged gives sharp crests. Billow gives round hills and sharp valleys. Cellular gives cells around random points. Damped ridged gives sharp crests with smooth valleys and clean steep flanks. Damped turbulence gives round hills whose fine detail fades and bends on steep slopes. Exponential gives many gentle slopes and a few steep ones, as in real terrain. Dendritic gives branching valleys like a river network, or branching ridges. Gabor gives noise made of short waves, in stripes along one direction or turned every way. Phasor gives even stripes that bend, end and fork, like dunes, wind streaks or layered rock. Wavelet gives hills like fBm whose layers of detail stay apart, so fine detail stays crisp. Damped ridged, Damped turbulence, Exponential, Dendritic, Gabor, Phasor and Wavelet run on the CPU only."),
    ParamSpec::new(
        "basis",
        "Basis",
        ParamKind::Enum {
            options: BASES,
            default: "gradient",
        },
    )
    .visible_when(HAS_BASIS)
    .help("The noise inside each octave. Gradient is smooth. Value is blockier. Simplex has fewer grid lines, and smaller and steeper hills."),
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
    .help("Number of layers of detail. Each one is smaller than the last. More octaves cost more time. Dendritic uses at most 6: each one adds side branches half as far apart."),
    ParamSpec::float("lacunarity", "Lacunarity", 1.5, 4.0, 2.0)
        .visible_when(HAS_LACUNARITY)
        .help("How much smaller each octave is than the one before."),
    ParamSpec::float("roughness", "Roughness", 0.0, 1.0, 0.5)
        .visible_when(NOT_CELLULAR)
        .mutation(0.2)
        .help("How strong each octave is against the one before. High values give rough ground. For Dendritic: how deep the side branches are against the main valleys."),
    ParamSpec::new("ridges", "Ridges", ParamKind::Bool { default: false })
        .visible_when(DENDRITIC)
        .help("Turns the branching valleys into branching ridges."),
    ParamSpec::new("direction", "Direction", ParamKind::Angle { default: 0.0 })
        .visible_when(WAVES)
        .mutation(0.2)
        .help("The direction the stripes run along, in degrees clockwise from north."),
    ParamSpec::float("anisotropy", "Anisotropy", 0.0, 1.0, DEFAULT_ANISOTROPY as f64)
        .visible_when(WAVES)
        .mutation(0.2)
        .help("How closely the stripes keep to the Direction. 1 gives parallel stripes. 0 turns them every way, like a maze or a fingerprint."),
    ParamSpec::float(
        "bandwidth",
        "Bandwidth",
        MIN_BANDWIDTH as f64,
        MAX_BANDWIDTH as f64,
        DEFAULT_BANDWIDTH as f64,
    )
    .visible_when(WAVES)
    .mutation(0.2)
    .help("How short each train of waves is. Low values give long, regular stripes. High values give short, patchy waves."),
    ParamSpec::new(
        "octave_fade",
        "Octave Fade",
        ParamKind::Bool { default: false },
    )
    .visible_when(FADES)
    .help("Fades out the octaves that are smaller than two pixels of the current view and skips those smaller than one pixel. Zoomed-out views and small previews get faster and stop shimmering. The full-size result keeps its detail. Off keeps the exact result of older projects. Not offered for the cellular and damped kinds."),
    ParamSpec::new(
        "cell_value",
        "Cell Value",
        ParamKind::Enum {
            options: CELL_VALUES,
            default: "nearest",
        },
    )
    .visible_when(CELLULAR)
    .help("Nearest gives cones that rise away from each point. Second nearest gives broad, low hills with folds. Edge gives valleys along the cell borders. Exact edge gives the true distance to the nearest border: valleys along the borders with straight, even flanks (CPU only)."),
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
    .help("The largest possible height of the noise, in metres. The real height difference is usually smaller."),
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
        ns_per_px: 120.0, // Q1b: measured, docs/perf/final/node-costs.json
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
    DampedRidged,
    DampedTurbulence,
    Exponential,
    /// Branching valleys or ridges (HL8).
    Dendritic,
    /// Sparse convolution of oriented Gabor kernels (HL22).
    Gabor,
    /// Even-contrast stripes from the phase of a complex Gabor noise (HL22).
    Phasor,
    /// Band-limited wavelet noise octaves (HL22).
    Wavelet,
}

impl NoiseKind {
    /// True for the kinds that offer the octave fade (HR7). The damped sums are left out: their
    /// terms are weighted by the earlier octaves, so a faded octave has no fixed mean to fade
    /// toward, and fading toward 0 moved coarse results away from the filtered fine result.
    pub fn fades(self) -> bool {
        matches!(
            self,
            NoiseKind::Fbm | NoiseKind::Ridged | NoiseKind::Billow | NoiseKind::Exponential
        )
    }

    /// True for the kinds of HR12, HL8 and HL22, which the GPU kernel declines.
    pub fn is_cpu_only(self) -> bool {
        matches!(
            self,
            NoiseKind::DampedRidged
                | NoiseKind::DampedTurbulence
                | NoiseKind::Exponential
                | NoiseKind::Dendritic
                | NoiseKind::Gabor
                | NoiseKind::Phasor
                | NoiseKind::Wavelet
        )
    }
}

/// Which cellular distance becomes the height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellValue {
    Nearest,
    Second,
    Edge,
    /// The exact distance to the nearest Voronoi edge (CPU only).
    ExactEdge,
}

/// The fractal sum of a non-cellular kind, ready to evaluate.
#[derive(Clone, Debug, PartialEq)]
pub enum SumPlan {
    Fbm(FbmPlan),
    Damped(DampedPlan),
    Exponential(ExponentialPlan),
    Gabor(GaborPlan),
    Phasor(PhasorPlan),
    Wavelet(WaveletPlan),
}

impl SumPlan {
    /// The value at `w`, about `-1..1`.
    pub fn eval(&self, w: WPos) -> f32 {
        match self {
            SumPlan::Fbm(p) => p.eval(w),
            SumPlan::Damped(p) => p.eval(w),
            SumPlan::Exponential(p) => p.eval(w),
            SumPlan::Gabor(p) => p.eval(w),
            SumPlan::Phasor(p) => p.eval(w),
            SumPlan::Wavelet(p) => p.eval(w),
        }
    }

    /// The values at many positions, the bits of [`SumPlan::eval`].
    pub fn eval_many(&self, ps: &[WPos], out: &mut [f32]) {
        match self {
            SumPlan::Fbm(p) => p.eval_many(ps, out),
            SumPlan::Damped(p) => p.eval_many(ps, out),
            SumPlan::Exponential(p) => p.eval_many(ps, out),
            SumPlan::Gabor(p) => p.eval_many(ps, out),
            SumPlan::Phasor(p) => p.eval_many(ps, out),
            SumPlan::Wavelet(p) => p.eval_many(ps, out),
        }
    }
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
    /// Fade out the octaves shorter than a few pixels of the request (HR7).
    pub octave_fade: bool,
    /// The branching network of kind Dendritic (HL8); `None` for the other kinds.
    pub dendritic: Option<DendriticPlan>,
    /// Direction, anisotropy and bandwidth of the kinds Gabor and Phasor (HL22).
    pub wave_shape: WaveShape,
    /// The coefficient tile of kind Wavelet (HL22), built once; `None` for the other kinds.
    pub wavelet_tile: Option<Arc<WaveletTile>>,
}

impl NoiseKind {
    /// The kind of a `kind` option id.
    fn from_id(id: &str) -> Result<Self, NodeError> {
        Ok(match id {
            "fbm" => NoiseKind::Fbm,
            "ridged" => NoiseKind::Ridged,
            "billow" => NoiseKind::Billow,
            "cellular" => NoiseKind::Cellular,
            "damped_ridged" => NoiseKind::DampedRidged,
            "damped_turbulence" => NoiseKind::DampedTurbulence,
            "exponential" => NoiseKind::Exponential,
            "dendritic" => NoiseKind::Dendritic,
            "gabor" => NoiseKind::Gabor,
            "phasor" => NoiseKind::Phasor,
            "wavelet" => NoiseKind::Wavelet,
            k => return Err(NodeError::bad_param("kind", format!("unknown kind `{k}`"))),
        })
    }
}

impl CellValue {
    /// The cell value of a `cell_value` option id.
    fn from_id(id: &str) -> Result<Self, NodeError> {
        Ok(match id {
            "nearest" => CellValue::Nearest,
            "second" => CellValue::Second,
            "edge" => CellValue::Edge,
            "exact_edge" => CellValue::ExactEdge,
            c => {
                return Err(NodeError::bad_param(
                    "cell_value",
                    format!("unknown cell value `{c}`"),
                ));
            }
        })
    }
}

/// Lacunarity of the warp fBm.
const WARP_LACUNARITY: f32 = 2.0;
/// Roughness (gain per octave) of the warp fBm.
const WARP_ROUGHNESS: f32 = 0.5;

/// The domain warp of `warp_m` metres from the noise key `key` and `period` (module doc,
/// step 2).
fn warp_of(key: NoiseKey, period: f32, warp_m: f32) -> Result<Warp, NodeError> {
    let wf = Fbm::new(
        key.with_salt(WARP_SALT),
        Basis::Gradient,
        FbmMode::Standard,
        period,
        WARP_OCTAVES,
        WARP_LACUNARITY,
        WARP_ROUGHNESS,
    )?;
    Warp::new(&wf, warp_m, 1)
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
        let kind = NoiseKind::from_id(p.choice("kind")?)?;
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
        let cell_value = CellValue::from_id(p.choice("cell_value")?)?;
        let warp_m = p.float32("warp")?;
        let warp = if warp_m > 0.0 {
            Some(warp_of(key, period, warp_m)?)
        } else {
            None
        };
        let amplitude = p.float32("amplitude")?;
        let base = p.float32("base")?;
        if !(amplitude.is_finite() && base.is_finite()) {
            return Err(NodeError::bad_param("amplitude", "must be finite"));
        }
        let dendritic = if kind == NoiseKind::Dendritic {
            Some(DendriticPlan::new(
                key,
                period,
                octaves.min(MAX_LEVELS),
                fbm.gain,
                p.bool("ridges")?,
            )?)
        } else {
            None
        };
        let wave_shape = WaveShape::new(
            p.angle_deg("direction")? as f32,
            p.float32("anisotropy")?,
            p.float32("bandwidth")?,
        )?;
        let wavelet_tile = (kind == NoiseKind::Wavelet).then(|| Arc::new(WaveletTile::new(key)));
        Ok(Self {
            kind,
            fbm,
            cell_value,
            jitter: p.float32("jitter")?,
            warp,
            amplitude,
            base,
            octave_fade: p.bool("octave_fade")?,
            dendritic,
            wave_shape,
            wavelet_tile,
        })
    }

    /// The fractal plan (host work per octave) for pixels of `px_q` metres (Q32.32): faded
    /// when `octave_fade` is on and the kind [`NoiseKind::fades`].
    pub fn plan(&self, px_q: u64) -> Result<FbmPlan, NodeError> {
        let plan = self.fbm.plan()?;
        Ok(if self.octave_fade && self.kind.fades() {
            plan.faded(px_q)
        } else {
            plan
        })
    }

    /// The sum of a non-cellular kind for pixels of `px_q` metres (for cellular and dendritic:
    /// the fBm plan, not used).
    pub fn sum_plan(&self, px_q: u64) -> Result<SumPlan, NodeError> {
        let plan = self.plan(px_q)?;
        Ok(match self.kind {
            NoiseKind::DampedRidged => SumPlan::Damped(DampedPlan::new(&plan, DampedForm::Ridged)),
            NoiseKind::DampedTurbulence => {
                SumPlan::Damped(DampedPlan::new(&plan, DampedForm::Turbulence))
            }
            NoiseKind::Exponential => SumPlan::Exponential(ExponentialPlan::new(&plan)),
            NoiseKind::Gabor => SumPlan::Gabor(GaborPlan::new(&plan, self.wave_shape)),
            NoiseKind::Phasor => SumPlan::Phasor(PhasorPlan::new(&plan, self.wave_shape)),
            NoiseKind::Wavelet => SumPlan::Wavelet(WaveletPlan::new(&plan, self.wavelet_tile())),
            _ => SumPlan::Fbm(plan),
        })
    }

    /// The wavelet coefficient tile: the one built by `from_params`, or a new one for settings
    /// changed to kind Wavelet afterwards.
    fn wavelet_tile(&self) -> Arc<WaveletTile> {
        self.wavelet_tile
            .clone()
            .unwrap_or_else(|| Arc::new(WaveletTile::new(self.fbm.key)))
    }

    /// True when these settings use a kind or cell value that runs on the CPU only.
    pub fn is_cpu_only(&self) -> bool {
        self.kind.is_cpu_only()
            || (self.kind == NoiseKind::Cellular && self.cell_value == CellValue::ExactEdge)
    }

    /// The unit value `u` of an exact edge distance (step 3).
    #[inline]
    pub fn exact_edge_unit(&self, d: f32) -> f32 {
        (EXACT_EDGE_SCALE * d).min(1.0)
    }

    /// The unit value `u` of a cellular sample (step 3).
    #[inline]
    pub fn cell_unit(&self, s: &CellSample) -> f32 {
        match self.cell_value {
            CellValue::Nearest => s.f1.min(1.0),
            CellValue::Second => (s.f2 * CELL_F2_SCALE).min(1.0),
            CellValue::Edge => (s.f2 - s.f1).min(1.0),
            // A cell sample has no exact edge distance: this is the F2 - F1 approximation.
            // `render` and `value_at` use `exact_edge_unit` of `edge_distance2` instead.
            CellValue::ExactEdge => (s.f2 - s.f1).min(1.0),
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
    render_cancellable(region, s, None)
}

/// [`render`] that stops filling rows once `cancel` is set (the rows left are 0; the caller
/// checks the flag and drops the field). A large request then returns within one row of the
/// cancel instead of after the whole field.
pub fn render_cancellable(
    region: Region,
    s: &NoiseSettings,
    cancel: Option<&AtomicBool>,
) -> Result<Field, NodeError> {
    let mut out = Field::new(FieldKind::Height, region).with_unit(Unit::Metres);
    if let Some(dendritic) = &s.dendritic {
        render_dendritic(&mut out, s, dendritic, cancel)?;
        return Ok(out);
    }
    let plan = s.sum_plan(Grid::from_region(&region)?.px_q)?;
    render_many(&mut out, |ps, row| {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return;
        }
        let mut warped = Vec::new();
        let ps = warped_positions(s, ps, &mut warped);
        match s.kind {
            NoiseKind::Cellular if s.cell_value == CellValue::ExactEdge => {
                edge_distance2_many(s.fbm.key, s.fbm.freq, s.jitter, ps, row);
                for v in row.iter_mut() {
                    *v = s.height_of(s.exact_edge_unit(*v));
                }
            }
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

/// The positions `ps`, moved by the settings' domain warp if there is one (into `warped`).
fn warped_positions<'a>(
    s: &NoiseSettings,
    ps: &'a [WPos],
    warped: &'a mut Vec<WPos>,
) -> &'a [WPos] {
    match &s.warp {
        Some(w) => {
            warped.resize(ps.len(), WPos::default());
            w.apply_many(ps, warped);
            warped
        }
        None => ps,
    }
}

/// [`render_cancellable`] for kind Dendritic: the rows of each band share one
/// [`DendriticCache`], which holds the network near the band (the cache changes no bits).
fn render_dendritic(
    out: &mut Field,
    s: &NoiseSettings,
    plan: &DendriticPlan,
    cancel: Option<&AtomicBool>,
) -> Result<(), NodeError> {
    let g = Grid::from_region(&out.region)?;
    let w = g.w as usize;
    let xs: Vec<i64> = (0..g.w).map(|x| g.center_of(g.ix0 + x as i64)).collect();
    par::for_rows_mut(out, |rows, band| {
        let mut cache = DendriticCache::default();
        let (mut ps, mut warped) = (vec![WPos::default(); w], Vec::new());
        for (ry, row) in rows.zip(band.chunks_mut(w.max(1))) {
            if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return;
            }
            let y = g.center_of(g.iy0 + ry as i64);
            for (p, &x) in ps.iter_mut().zip(&xs) {
                *p = WPos::new(x, y);
            }
            plan.eval_many(&mut cache, warped_positions(s, &ps, &mut warped), row);
            for v in row.iter_mut() {
                *v = s.height_of(*v);
            }
        }
    });
    Ok(())
}

/// The reference value of one pixel centre (the per-position forms; no caches) of a request
/// with pixels of `px_q` metres (Q32.32), for tests and for GPU parity checks.
pub fn value_at(s: &NoiseSettings, px_q: u64, w: WPos) -> Result<f32, NodeError> {
    let w = match &s.warp {
        Some(wp) => wp.apply(w),
        None => w,
    };
    if let Some(dendritic) = &s.dendritic {
        return Ok(s.height_of(dendritic.eval(w)));
    }
    Ok(match s.kind {
        NoiseKind::Cellular if s.cell_value == CellValue::ExactEdge => {
            let p = terrane_core::noise::value::lattice2(w, s.fbm.freq);
            let d = terrane_core::noise::cellular::edge_distance2(s.fbm.key, &p, s.jitter);
            s.height_of(s.exact_edge_unit(d))
        }
        NoiseKind::Cellular => {
            let p = terrane_core::noise::value::lattice2(w, s.fbm.freq);
            let c = terrane_core::noise::cellular::cellular2(s.fbm.key, &p, s.jitter);
            s.height_of(s.cell_unit(&c))
        }
        _ => s.height_of(0.5 * s.sum_plan(px_q)?.eval(w) + 0.5),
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
        let cancel = ctx.cancel_handle();
        let out = render_cancellable(ctx.region(), &s, cancel.as_deref())?;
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
    use terrane_core::params::ParamValue;

    /// Every kind; `cellular_exact` is the cellular kind with the exact edge.
    const ALL_KINDS: [&str; 12] = [
        "fbm",
        "ridged",
        "billow",
        "cellular",
        "cellular_exact",
        "damped_ridged",
        "damped_turbulence",
        "exponential",
        "dendritic",
        "gabor",
        "phasor",
        "wavelet",
    ];

    fn params(kind: &str) -> Params {
        match kind {
            "cellular_exact" => Params::defaults(PARAMS)
                .with("kind", ParamValue::Enum("cellular".into()))
                .with("cell_value", ParamValue::Enum("exact_edge".into())),
            _ => Params::defaults(PARAMS).with("kind", ParamValue::Enum(kind.into())),
        }
    }

    #[test]
    fn every_kind_matches_the_per_pixel_reference() {
        let r = Region::on_grid(16.0, -37, 2001, 40, 23);
        let g = Grid::from_region(&r).unwrap();
        for (kind, fade) in ALL_KINDS.into_iter().flat_map(|k| [(k, false), (k, true)]) {
            for warp in [0.0, 800.0] {
                let p = params(kind)
                    .with("warp", ParamValue::Float(warp))
                    .with("period", ParamValue::Float(600.0))
                    .with("octave_fade", ParamValue::Bool(fade));
                let s = NoiseSettings::from_params(&p, 5).unwrap();
                assert_eq!(s.warp.is_some(), warp > 0.0);
                let f = render(r, &s).unwrap();
                for y in 0..r.h {
                    for x in 0..r.w {
                        let e = value_at(&s, g.px_q, g.center(x, y)).unwrap();
                        let v = f.get(x, y, 0).unwrap();
                        assert_eq!(v.to_bits(), e.to_bits(), "{kind} {fade} {warp} {x},{y}");
                    }
                }
            }
        }
    }

    #[test]
    fn values_stay_in_base_plus_amplitude() {
        let r = Region::on_grid(8.0, 100, -300, 128, 128);
        for kind in ALL_KINDS {
            for cv in ["nearest", "second", "edge", "exact_edge"] {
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
        for (kind, fade) in ALL_KINDS.into_iter().flat_map(|k| [(k, false), (k, true)]) {
            let p = params(kind)
                .with("warp", ParamValue::Float(500.0))
                .with("period", ParamValue::Float(300.0))
                .with("octave_fade", ParamValue::Bool(fade));
            let s = NoiseSettings::from_params(&p, 9).unwrap();
            let whole = Region::on_grid(8.0, 101, -77, 64, 48);
            let w = render(whole, &s).unwrap();
            for (x, y, tw, th) in [(0, 0, 17, 13), (17, 13, 47, 35), (5, 30, 20, 18)] {
                let t = Region::on_grid(8.0, 101 + x, -77 + y, tw, th);
                assert!(
                    render(t, &s).unwrap().bits_eq(&w.crop(&t).unwrap()),
                    "{kind} {fade}"
                );
            }
        }
    }

    #[test]
    fn only_the_new_kinds_and_the_exact_edge_are_cpu_only() {
        for kind in ALL_KINDS {
            let s = NoiseSettings::from_params(&params(kind), 0).unwrap();
            let new = matches!(
                kind,
                "cellular_exact"
                    | "damped_ridged"
                    | "damped_turbulence"
                    | "exponential"
                    | "dendritic"
                    | "gabor"
                    | "phasor"
                    | "wavelet"
            );
            assert_eq!(s.is_cpu_only(), new, "{kind}");
        }
    }

    #[test]
    fn exponential_hides_the_basis() {
        let spec = PARAMS.iter().find(|p| p.id == "basis").unwrap();
        let cond = spec.visible_when.unwrap();
        assert!(!cond.eval(&params("exponential")));
        assert!(!cond.eval(&params("cellular")));
        assert!(cond.eval(&params("damped_ridged")));
        assert!(cond.eval(&params("fbm")));
    }

    #[test]
    fn dendritic_shows_ridges_and_hides_basis_and_lacunarity() {
        let visible = |id: &str, kind: &str| {
            let spec = PARAMS.iter().find(|p| p.id == id).unwrap();
            spec.visible_when.unwrap().eval(&params(kind))
        };
        assert!(visible("ridges", "dendritic"));
        assert!(!visible("ridges", "fbm"));
        assert!(!visible("basis", "dendritic"));
        assert!(!visible("lacunarity", "dendritic"));
        assert!(visible("lacunarity", "fbm"));
        assert!(visible("octaves", "dendritic") && visible("roughness", "dendritic"));
    }

    #[test]
    fn wave_kinds_show_their_shape_and_hide_the_basis() {
        let visible = |id: &str, kind: &str| {
            let spec = PARAMS.iter().find(|p| p.id == id).unwrap();
            spec.visible_when.unwrap().eval(&params(kind))
        };
        for id in ["direction", "anisotropy", "bandwidth"] {
            assert!(visible(id, "gabor") && visible(id, "phasor"), "{id}");
            assert!(!visible(id, "wavelet") && !visible(id, "fbm"), "{id}");
        }
        for kind in ["gabor", "phasor", "wavelet"] {
            assert!(!visible("basis", kind), "{kind}");
            assert!(
                visible("lacunarity", kind) && visible("octaves", kind),
                "{kind}"
            );
        }
    }

    #[test]
    fn only_kind_wavelet_builds_a_tile() {
        for kind in ALL_KINDS {
            let s = NoiseSettings::from_params(&params(kind), 0).unwrap();
            assert_eq!(s.wavelet_tile.is_some(), kind == "wavelet", "{kind}");
        }
    }

    /// The Direction turns the stripes: with anisotropy 1 a row across the crests (crests
    /// along north, the row runs east) changes much more than a column along them.
    #[test]
    fn wave_stripes_run_along_the_direction() {
        let r = Region::on_grid(8.0, 0, 0, 96, 96);
        for kind in ["gabor", "phasor"] {
            for (direction, along_columns) in [(0.0, true), (90.0, false)] {
                let p = params(kind)
                    .with("anisotropy", ParamValue::Float(1.0))
                    .with("direction", ParamValue::Angle(direction))
                    .with("octaves", ParamValue::Int(1))
                    .with("period", ParamValue::Float(200.0));
                let f = render(r, &NoiseSettings::from_params(&p, 7).unwrap()).unwrap();
                let (mut dx, mut dy) = (0.0f32, 0.0f32);
                for y in 0..r.h - 1 {
                    for x in 0..r.w - 1 {
                        let v = f.get(x, y, 0).unwrap();
                        dx += (f.get(x + 1, y, 0).unwrap() - v).abs();
                        dy += (f.get(x, y + 1, 0).unwrap() - v).abs();
                    }
                }
                let ratio = if along_columns { dx / dy } else { dy / dx };
                assert!(ratio > 3.0, "{kind} {direction}: {dx} {dy}");
            }
        }
    }

    #[test]
    fn dendritic_ridges_turn_the_valleys_over() {
        let r = Region::on_grid(32.0, 7, -9, 48, 40);
        let valleys = NoiseSettings::from_params(&params("dendritic"), 3).unwrap();
        let p = params("dendritic").with("ridges", ParamValue::Bool(true));
        let ridges = NoiseSettings::from_params(&p, 3).unwrap();
        let (a, b) = (render(r, &valleys).unwrap(), render(r, &ridges).unwrap());
        let (lo, hi) = (valleys.base, valleys.base + valleys.amplitude);
        for y in 0..r.h {
            for x in 0..r.w {
                let (v, w) = (a.get(x, y, 0).unwrap(), b.get(x, y, 0).unwrap());
                assert!(
                    (v + w - (lo + hi)).abs() < 1e-3 * valleys.amplitude,
                    "{v} {w}"
                );
            }
        }
    }

    #[test]
    fn dendritic_levels_follow_the_octaves_up_to_six() {
        let levels = |octaves: i64| {
            let p = params("dendritic").with("octaves", ParamValue::Int(octaves));
            let s = NoiseSettings::from_params(&p, 0).unwrap();
            s.dendritic.unwrap().levels()
        };
        assert_eq!(levels(1), 1);
        assert_eq!(levels(4), 4);
        assert_eq!(levels(16), MAX_LEVELS);
        assert!(
            NoiseSettings::from_params(&params("fbm"), 0)
                .unwrap()
                .dendritic
                .is_none()
        );
    }

    #[test]
    fn exact_edge_is_lowest_on_the_cell_borders() {
        // Exact edge and Edge (F2 - F1) are both 0 on the borders; elsewhere the exact
        // distance is at most the half gap (F2 - F1) / 2 scaled by EXACT_EDGE_SCALE / 2.
        let r = Region::on_grid(4.0, 0, 0, 96, 96);
        let p = params("cellular_exact").with("period", ParamValue::Float(100.0));
        let exact = NoiseSettings::from_params(&p, 3).unwrap();
        let mut edge = exact.clone();
        edge.cell_value = CellValue::Edge;
        let a = render(r, &exact).unwrap();
        let b = render(r, &edge).unwrap();
        let (lo, _) = a.min_max(0).unwrap();
        assert!(lo < 0.02 * exact.amplitude);
        let mut near = 0;
        for y in 0..r.h {
            for x in 0..r.w {
                let (ea, eb) = (a.get(x, y, 0).unwrap(), b.get(x, y, 0).unwrap());
                if eb < 0.05 * edge.amplitude {
                    near += 1;
                    assert!(ea < 0.2 * exact.amplitude, "{x},{y}: {ea} {eb}");
                }
            }
        }
        assert!(near > 20);
    }

    /// The Noise node with another default kind (and cell value), for the conformance harness,
    /// which draws its parameter sets at random around the defaults.
    struct NoiseWithDefaults(&'static NodeSpec);

    impl Node for NoiseWithDefaults {
        fn spec(&self) -> &'static NodeSpec {
            self.0
        }
        fn conformance(&self) -> ConformanceCfg {
            let p = Params::defaults(self.0.params);
            let slow = matches!(p.choice("kind"), Ok("damped_turbulence"))
                || (matches!(p.choice("kind"), Ok("cellular"))
                    && matches!(p.choice("cell_value"), Ok("exact_edge")));
            let bound = if matches!(p.choice("kind"), Ok("dendritic")) {
                DENDRITIC_MAX_NS_PER_PX
            } else if matches!(p.choice("kind"), Ok("gabor" | "phasor")) {
                WAVE_MAX_NS_PER_PX
            } else if slow {
                SLOW_KIND_MAX_NS_PER_PX
            } else {
                MAX_NS_PER_PX
            };
            ConformanceCfg {
                max_ns_per_px: Some(bound),
                ..Noise.conformance()
            }
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            Noise.eval(ctx)
        }
    }

    /// Rule 11 bound of the settings whose documented cost (docs/nodes/basic.md, HR12 table:
    /// Damped turbulence 98 ns, Exact edge 94 ns per pixel in release on a quiet machine) is
    /// at the 100 ns guideline: with the guideline as bound the test failed whenever anything
    /// else ran on the machine (101-102 ns measured at load 7 on 4 cores).
    const SLOW_KIND_MAX_NS_PER_PX: f32 = 2.0 * MAX_NS_PER_PX;

    /// Rule 11 bound of kind Dendritic (documented in docs/nodes/basic.md, HL8 table: about
    /// 450 ns per pixel in release for the defaults, 6 levels).
    const DENDRITIC_MAX_NS_PER_PX: f32 = 10.0 * MAX_NS_PER_PX;

    /// Rule 11 bound of the kinds Gabor and Phasor (documented in docs/nodes/basic.md, HL22
    /// table: 27 kernel impulses per octave and pixel).
    const WAVE_MAX_NS_PER_PX: f32 = 10.0 * MAX_NS_PER_PX;

    #[test]
    fn slow_kinds_declare_their_documented_cost() {
        let bound = |kind: &'static str, cv: &'static str| {
            with_defaults(kind, cv).conformance().max_ns_per_px
        };
        assert_eq!(bound("fbm", "nearest"), Some(MAX_NS_PER_PX));
        assert_eq!(bound("damped_ridged", "nearest"), Some(MAX_NS_PER_PX));
        assert_eq!(bound("exponential", "nearest"), Some(MAX_NS_PER_PX));
        assert_eq!(bound("cellular", "nearest"), Some(MAX_NS_PER_PX));
        assert_eq!(
            bound("damped_turbulence", "nearest"),
            Some(SLOW_KIND_MAX_NS_PER_PX)
        );
        assert_eq!(
            bound("cellular", "exact_edge"),
            Some(SLOW_KIND_MAX_NS_PER_PX)
        );
        assert_eq!(bound("dendritic", "nearest"), Some(DENDRITIC_MAX_NS_PER_PX));
        assert_eq!(bound("gabor", "nearest"), Some(WAVE_MAX_NS_PER_PX));
        assert_eq!(bound("phasor", "nearest"), Some(WAVE_MAX_NS_PER_PX));
        assert_eq!(bound("wavelet", "nearest"), Some(MAX_NS_PER_PX));
    }

    fn with_defaults(kind: &'static str, cell_value: &'static str) -> NoiseWithDefaults {
        with_defaults_fade(kind, cell_value, false)
    }

    fn with_defaults_fade(
        kind: &'static str,
        cell_value: &'static str,
        octave_fade: bool,
    ) -> NoiseWithDefaults {
        let params: Vec<ParamSpec> = PARAMS
            .iter()
            .map(|p| {
                let mut p = *p;
                match (&mut p.kind, p.id) {
                    (ParamKind::Enum { default, .. }, "kind") => *default = kind,
                    (ParamKind::Enum { default, .. }, "cell_value") => *default = cell_value,
                    (ParamKind::Bool { default }, "octave_fade") => *default = octave_fade,
                    _ => {}
                }
                p
            })
            .collect();
        let params: &'static [ParamSpec] = Box::leak(params.into_boxed_slice());
        NoiseWithDefaults(Box::leak(Box::new(NodeSpec { params, ..SPEC })))
    }

    #[test]
    fn new_kinds_pass_conformance() {
        use std::sync::Arc;
        use terrane_testkit::cfg::Tier;
        use terrane_testkit::conformance::Checker;
        for (kind, cell_value) in [
            ("damped_ridged", "nearest"),
            ("damped_turbulence", "nearest"),
            ("exponential", "nearest"),
            ("cellular", "exact_edge"),
            ("dendritic", "nearest"),
            ("gabor", "nearest"),
            ("phasor", "nearest"),
            ("wavelet", "nearest"),
        ] {
            let node = Arc::new(with_defaults(kind, cell_value));
            let report = Checker::new(node).tier(Tier::from_env()).run();
            assert!(report.is_ok(), "{kind} {cell_value}: {}", report.summary());
        }
    }

    fn faded(kind: &str, fade: bool) -> NoiseSettings {
        let p = params(kind)
            .with("octaves", ParamValue::Int(16))
            .with("period", ParamValue::Float(2000.0))
            .with("octave_fade", ParamValue::Bool(fade));
        NoiseSettings::from_params(&p, 4).unwrap()
    }

    #[test]
    fn octave_fade_is_off_by_default_and_keeps_fine_requests_bit_equal() {
        assert!(
            !NoiseSettings::from_params(&params("fbm"), 0)
                .unwrap()
                .octave_fade
        );
        // 8 octaves of 4000 m: the finest period is 31 m, about 8 pixels of 4 m, so every
        // weight is 1 and the fade changes nothing
        let r = Region::on_grid(4.0, -20, 31, 64, 40);
        for kind in ALL_KINDS {
            let off = NoiseSettings::from_params(&params(kind), 2).unwrap();
            let on = NoiseSettings {
                octave_fade: true,
                ..off.clone()
            };
            assert!(
                render(r, &off).unwrap().bits_eq(&render(r, &on).unwrap()),
                "{kind}"
            );
        }
    }

    #[test]
    fn octave_fade_is_offered_for_the_undamped_sums_only() {
        let spec = PARAMS.iter().find(|p| p.id == "octave_fade").unwrap();
        let cond = spec.visible_when.unwrap();
        let r = Region::on_grid(64.0, 0, 0, 32, 32);
        for kind in ALL_KINDS {
            let off = faded(kind, false);
            let fades = off.kind.fades();
            assert_eq!(cond.eval(&params(kind)), fades, "{kind}");
            let on = render(r, &faded(kind, true)).unwrap();
            assert_eq!(!on.bits_eq(&render(r, &off).unwrap()), fades, "{kind}");
        }
    }

    /// The mean of each 4 x 4 block of `f`.
    fn box_filter_4(f: &Field, coarse: Region) -> Vec<f32> {
        let mut out = Vec::with_capacity(coarse.pixel_count() as usize);
        for y in 0..coarse.h {
            for x in 0..coarse.w {
                let mut sum = 0.0f64;
                for dy in 0..4 {
                    for dx in 0..4 {
                        sum += f64::from(f.get(4 * x + dx, 4 * y + dy, 0).unwrap());
                    }
                }
                out.push((sum / 16.0) as f32);
            }
        }
        out
    }

    /// Rule 4 coherence: a coarse request is closer to the box-filtered fine request with the
    /// fade on than with the fade off.
    #[test]
    fn octave_fade_brings_coarse_results_closer_to_the_filtered_fine_result() {
        let coarse = Region::on_grid(32.0, 40, -60, 128, 128);
        let fine = Region::on_grid(8.0, 160, -240, 512, 512);
        for kind in ["fbm", "ridged", "billow", "exponential"] {
            let reference = box_filter_4(&render(fine, &faded(kind, false)).unwrap(), coarse);
            let rms = |fade: bool| {
                let s = faded(kind, fade);
                let c = render(coarse, &s).unwrap();
                let mut sum = 0.0f64;
                for (i, r) in reference.iter().enumerate() {
                    let v = c.get(i as u32 % coarse.w, i as u32 / coarse.w, 0).unwrap();
                    let d = f64::from(v - r);
                    sum += d * d;
                }
                (sum / reference.len() as f64).sqrt() / f64::from(s.amplitude)
            };
            let (off, on) = (rms(false), rms(true));
            println!("{kind}: rms off {off:.5}, on {on:.5} of the amplitude");
            assert!(on < 0.9 * off, "{kind}: {on} vs {off}");
        }
    }

    #[test]
    fn octave_fade_skips_the_octaves_of_one_pixel_or_less() {
        // 16 octaves of 2000 m on 64 m pixels: periods 31, 16, 7.8, 3.9, 1.95, 0.98 ... pixels
        let s = faded("fbm", true);
        let plan = s.plan(
            Grid::from_region(&Region::on_grid(64.0, 0, 0, 8, 8))
                .unwrap()
                .px_q,
        );
        assert_eq!(plan.unwrap().octaves.len(), 5);
        let off = faded("fbm", false);
        assert_eq!(off.plan(1 << 38).unwrap().octaves.len(), 16);
    }

    /// 16 octaves on a 256 px request of 64 m pixels: at least 2 times faster with the fade
    /// (best of 5 single-thread runs each; the faded plan evaluates 5 of the 16 octaves).
    #[test]
    fn octave_fade_makes_coarse_requests_at_least_twice_as_fast() {
        use std::time::Instant;
        use terrane_core::eval::threads::EvalPool;
        let pool = EvalPool::new("speed", 1, 0).unwrap();
        let r = Region::on_grid(64.0, 3, 5, 256, 256);
        let best = |s: &NoiseSettings| {
            (0..5)
                .map(|_| {
                    let t = Instant::now();
                    pool.install(|| render(r, s).unwrap());
                    t.elapsed().as_secs_f64()
                })
                .fold(f64::MAX, f64::min)
        };
        let (off, on) = (best(&faded("fbm", false)), best(&faded("fbm", true)));
        println!(
            "16 octaves, 256 px of 64 m: off {:.1} ns/px, on {:.1} ns/px",
            off * 1e9 / r.pixel_count() as f64,
            on * 1e9 / r.pixel_count() as f64
        );
        assert!(off > 2.0 * on, "off {off} s, on {on} s");
    }

    /// Speed table of the octave fade for the docs: best of 3 single-thread runs of 256 x 256
    /// pixels, fBm gradient, period 4000 m, by pixel size. Timings, not checks:
    /// `cargo test --release -p terrane-pack-basic --lib noise::tests::octave_fade_speed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn octave_fade_speed() {
        use std::time::Instant;
        use terrane_core::eval::threads::EvalPool;
        let pool = EvalPool::new("speed", 1, 0).unwrap();
        for octaves in [8, 16] {
            for px in [4.0, 16.0, 64.0, 256.0] {
                let r = Region::on_grid(px, 3, 5, 256, 256);
                let ns = |fade: bool| {
                    let p = params("fbm")
                        .with("octaves", ParamValue::Int(octaves))
                        .with("octave_fade", ParamValue::Bool(fade));
                    let s = NoiseSettings::from_params(&p, 0).unwrap();
                    let best = (0..3)
                        .map(|_| {
                            let t = Instant::now();
                            pool.install(|| render(r, &s).unwrap());
                            t.elapsed().as_secs_f64()
                        })
                        .fold(f64::MAX, f64::min);
                    best * 1e9 / r.pixel_count() as f64
                };
                println!(
                    "| {octaves} octaves, {px} m pixels | {:.0} | {:.0} |",
                    ns(false),
                    ns(true)
                );
            }
        }
    }

    #[test]
    fn octave_fade_passes_conformance() {
        use std::sync::Arc;
        use terrane_testkit::cfg::Tier;
        use terrane_testkit::conformance::Checker;
        for kind in ["fbm", "ridged", "billow", "exponential"] {
            let node = Arc::new(with_defaults_fade(kind, "nearest", true));
            let report = Checker::new(node).tier(Tier::from_env()).run();
            assert!(report.is_ok(), "{kind}: {}", report.summary());
        }
    }

    #[test]
    fn a_set_cancel_flag_stops_the_rows() {
        let r = Region::on_grid(16.0, 0, 0, 64, 64);
        let s = NoiseSettings::from_params(&params("fbm"), 1).unwrap();
        let flag = AtomicBool::new(true);
        let f = render_cancellable(r, &s, Some(&flag)).unwrap();
        assert_eq!(f.min_max(0).unwrap(), (0.0, 0.0));
        flag.store(false, Ordering::Relaxed);
        let f = render_cancellable(r, &s, Some(&flag)).unwrap();
        assert!(f.bits_eq(&render(r, &s).unwrap()));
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
        let bad = params("gabor").with("bandwidth", ParamValue::Float(9.0));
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

    /// Speed of the new kinds for the docs: best of 3 single-thread runs of `render` on
    /// 1024 x 1024 pixels of 16 m (the conformance set-up). Timings, not checks:
    /// `cargo test --release -p terrane-pack-basic --lib noise::tests::new_kinds_speed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn new_kinds_speed() {
        use std::time::Instant;
        use terrane_core::eval::threads::EvalPool;
        let pool = EvalPool::new("speed", 1, 0).unwrap();
        let r = Region::on_grid(16.0, 33, 21, 1024, 1024);
        for kind in ALL_KINDS {
            for basis in ["gradient", "value", "simplex"] {
                if basis != "gradient" && !kind.starts_with("damped") {
                    continue;
                }
                let p = params(kind).with("basis", ParamValue::Enum(basis.into()));
                let s = NoiseSettings::from_params(&p, 0).unwrap();
                let mut best = f64::MAX;
                for _ in 0..3 {
                    let t = Instant::now();
                    let f = pool.install(|| render(r, &s).unwrap());
                    best = best.min(t.elapsed().as_secs_f64());
                    assert!(f.all_finite());
                }
                let ns = best * 1e9 / r.pixel_count() as f64;
                println!("{kind:18} {basis:9} {ns:6.1} ns/px");
            }
        }
    }
}
