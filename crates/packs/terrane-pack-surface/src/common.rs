//! Shared parameters and small helpers of the surface pack.
//!
//! Every surface node has the same inputs (`height`, optional `mask`) and the same volume and
//! limit parameters ([`COMMON`]): `strength`, `keep_scale`, `slope_range`, `slope_feather`,
//! `altitude_range`, `altitude_feather`. [`Common`] reads them.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::noise;
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::value::{LPos2, NoiseKey};
use terrane_core::ops::hash::combine_seeds;
use terrane_core::ops::{fmath, gradient};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, NodeCost};

/// The inputs of every surface node.
pub static INPUTS: &[InputSpec] = &[
    InputSpec::new("height", "Height", PortKind::Height),
    InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
];

/// A float spec with a unit, a hard range, a soft range and a default.
pub const fn number(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit,
            log: false,
        },
    )
}

/// A float spec in metres.
pub const fn metres(
    id: &'static str,
    label: &'static str,
    range: (f64, f64),
    soft: (f64, f64),
    default: f64,
) -> ParamSpec {
    number(id, label, range, soft, default, Unit::Metres)
}

/// A float spec in metres with a logarithmic slider.
pub const fn metres_log(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit: Unit::Metres,
            log: true,
        },
    )
}

/// The number of common parameters at the end of every surface node's parameter list.
pub const COMMON_COUNT: usize = 6;

/// Default keep scale in metres.
pub const DEFAULT_KEEP_M: f64 = 500.0;

/// The common parameters (group "Volume" and "Limits"). Each node lists them after its own.
pub const COMMON: [ParamSpec; COMMON_COUNT] = [
    number("strength", "Strength", (0.0, 2.0), (0.0, 1.0), 1.0, Unit::None)
        .group("Volume")
        .mutation(0.2)
        .help("How much of the change is applied. 0 leaves the height as it is."),
    metres_log("keep_scale", "Keep scale", (1.0, 100_000.0), (50.0, 5000.0), DEFAULT_KEEP_M)
        .group("Volume")
        .help("The average height is kept over areas of about this size. Smaller values keep it more locally."),
    ParamSpec::new("slope_range", "Slope range", ParamKind::Vec2 { default: [0.0, 90.0] })
        .group("Limits")
        .help("Only ground with a slope in this range (degrees) changes."),
    number("slope_feather", "Slope feather", (0.0, 45.0), (0.0, 20.0), 5.0, Unit::Degrees)
        .group("Limits")
        .help("Soft edge of the slope range, in degrees."),
    ParamSpec::new(
        "altitude_range",
        "Altitude range",
        ParamKind::Vec2 { default: [-20_000.0, 20_000.0] },
    )
    .group("Limits")
    .help("Only ground with a height in this range (metres) changes."),
    metres("altitude_feather", "Altitude feather", (0.0, 5000.0), (0.0, 500.0), 100.0)
        .group("Limits")
        .help("Soft edge of the altitude range, in metres."),
];

/// The node cost estimate used by every surface node (Q1b measures them).
pub const fn cost(ns_per_px: f32) -> NodeCost {
    NodeCost {
        ns_per_px,
        mem_layers: 6,
    }
}

/// The common settings of a surface node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Common {
    pub strength: f32,
    /// Keep scale (the sigma of the low-pass of the volume rule) in metres.
    pub keep_m: f64,
    pub slope: [f32; 2],
    pub slope_feather: f32,
    pub altitude: [f32; 2],
    pub altitude_feather: f32,
}

impl Common {
    /// Read the common parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let strength = p.float32("strength")?;
        let keep_m = p.float("keep_scale")?;
        if !(keep_m.is_finite() && keep_m > 0.0) {
            return Err(NodeError::bad_param(
                "keep_scale",
                "must be a positive number",
            ));
        }
        let s = p.vec2("slope_range")?;
        let a = p.vec2("altitude_range")?;
        Ok(Self {
            strength: if strength.is_finite() { strength } else { 0.0 },
            keep_m,
            slope: [s.x as f32, s.y as f32],
            slope_feather: p.float32("slope_feather")?,
            altitude: [a.x as f32, a.y as f32],
            altitude_feather: p.float32("altitude_feather")?,
        })
    }

    /// True when the limits let every slope through and the altitude range covers +-20 km (the
    /// default): no weight field is made.
    pub fn unlimited(&self) -> bool {
        self.slope[0] <= 0.0
            && self.slope[1] >= 90.0
            && self.altitude[0] <= -20_000.0
            && self.altitude[1] >= 20_000.0
    }
}

/// The request's cancel flag, readable from parallel loops.
#[derive(Clone, Default)]
pub struct Cancel(pub Option<Arc<AtomicBool>>);

impl Cancel {
    /// True once the request is cancelled.
    #[inline]
    pub fn is_set(&self) -> bool {
        self.0.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// `Err(Cancelled)` once the request is cancelled.
    pub fn check(&self) -> Result<(), NodeError> {
        if self.is_set() {
            Err(NodeError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// `f` cropped to exactly `r` (a copy when the regions differ).
pub fn crop(f: &Field, r: &Region) -> Result<Field, NodeError> {
    if f.region == *r {
        Ok(f.clone())
    } else {
        f.crop(r)
    }
}

/// Offset of `inner` inside `f`'s region, as a Contract error when it does not fit.
pub fn offset_in(f: &Field, inner: &Region, what: &str) -> Result<[usize; 2], NodeError> {
    f.region
        .offset_of(inner)
        .map(|[x, y]| [x as usize, y as usize])
        .ok_or_else(|| {
            NodeError::Contract(format!(
                "surface: `{what}` on {:?} does not cover {inner:?}",
                f.region
            ))
        })
}

/// The Horn gradient (dz/dx east, dz/dy north) of channel 0 of `h` at its pixel `(x, y)`; the
/// pixel must have all eight neighbours inside `h`.
#[inline]
pub fn grad_at(h: &Field, x: usize, y: usize, px: f64) -> [f32; 2] {
    let c = h.channels as usize;
    let w = h.region.w as usize;
    let d = h.data();
    let at = |xx: usize, yy: usize| d[(yy * w + xx) * c];
    let z = [
        [at(x - 1, y - 1), at(x, y - 1), at(x + 1, y - 1)],
        [at(x - 1, y), at(x, y), at(x + 1, y)],
        [at(x - 1, y + 1), at(x, y + 1), at(x + 1, y + 1)],
    ];
    gradient::horn(&z, px)
}

/// The world position (metres, f64) of the centre of pixel `(x, y)` of `r`.
#[inline]
pub fn centre(r: &Region, x: usize, y: usize) -> (f64, f64) {
    (
        r.origin.x + (x as f64 + 0.5) * r.px,
        r.origin.y + (y as f64 + 0.5) * r.px,
    )
}

/// A lattice position from lattice coordinates (f64): cell = floor, fraction as a Q0.32 word.
#[inline]
pub fn lattice(u: f64, v: f64) -> LPos2 {
    let split = |a: f64| -> (i64, u32) {
        let f = a.floor();
        let t = ((a - f) * 4_294_967_296.0).clamp(0.0, 4_294_967_295.0);
        (f as i64, t as u32)
    };
    let (cu, fu) = split(u);
    let (cv, fv) = split(v);
    LPos2 {
        cell: [cu, cv],
        frac: [fu, fv],
    }
}

/// A symmetric power sigmoid on `u` in `[0, 1]` with steepness `p >= 1`: flat near 0 and 1,
/// steep at 0.5, `s(1 - u) = 1 - s(u)` (so `s(u) - u` has zero mean over `u`). Returns the
/// value and its derivative.
#[inline]
pub fn sigmoid(u: f32, p: f32) -> (f32, f32) {
    let u = u.clamp(0.0, 1.0);
    let p = p.max(1.0);
    if u < 0.5 {
        let a = 2.0 * u;
        (0.5 * fmath::powf(a, p), p * fmath::powf(a, p - 1.0))
    } else {
        let a = 2.0 * (1.0 - u);
        (1.0 - 0.5 * fmath::powf(a, p), p * fmath::powf(a, p - 1.0))
    }
}

/// Anti-aliasing fade for a periodic pattern with `q` periods per pixel: 1 when a period spans
/// three or more pixels, 0 when it spans less than about 1.4 pixels (the pattern would alias).
#[inline]
pub fn fade(q: f32) -> f32 {
    if !q.is_finite() {
        return 0.0;
    }
    1.0 - fmath::smoothstep(0.35, 0.7, q)
}

/// The noise seed of a node: the world seed combined with the node's `seed` parameter.
pub fn seed_of(p: &Params, world_seed: u64) -> Result<u64, NodeError> {
    Ok(combine_seeds(world_seed, p.seed("seed")?))
}

/// A gradient fBm plan (lacunarity 2) of `octaves` octaves with the first period `period_m`.
pub fn fbm(
    seed: u64,
    salt: u32,
    mode: FbmMode,
    period_m: f32,
    octaves: u32,
    gain: f32,
) -> Result<FbmPlan, NodeError> {
    Fbm::new(
        NoiseKey::new(seed, salt),
        Basis::Gradient,
        mode,
        period_m,
        octaves,
        2.0,
        gain,
    )?
    .plan()
}

/// The noise of `plan` at every pixel centre of `r` (values in about -1..1).
pub fn noise_field(plan: &FbmPlan, r: Region) -> Result<Field, NodeError> {
    let mut f = Field::new(FieldKind::Scalar, r);
    noise::fbm::render_many(&mut f, |ps, row| plan.eval_many(ps, row))?;
    Ok(f)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn sigmoid_is_symmetric_monotone_and_zero_mean() {
        for p in [1.0f32, 2.0, 5.0, 9.0] {
            let mut prev = -1.0;
            let mut mean = 0.0f64;
            let n = 1000;
            for i in 0..=n {
                let u = i as f32 / n as f32;
                let (s, d) = sigmoid(u, p);
                assert!(s >= prev, "monotone");
                assert!(d >= 0.0);
                prev = s;
                let (s2, _) = sigmoid(1.0 - u, p);
                assert!((s + s2 - 1.0).abs() < 1e-5);
                mean += (s - u) as f64;
            }
            assert!((mean / n as f64).abs() < 1e-4, "{p}");
        }
        assert_eq!(sigmoid(0.3, 1.0).0, 0.3);
    }

    #[test]
    fn fade_and_lattice() {
        assert_eq!(fade(0.1), 1.0);
        assert_eq!(fade(1.0), 0.0);
        assert_eq!(fade(f32::NAN), 0.0);
        let l = lattice(-1.25, 3.5);
        assert_eq!(l.cell, [-2, 3]);
        assert_eq!(l.t(), [0.75, 0.5]);
    }

    #[test]
    fn common_reads_defaults_and_cancel() {
        let p = Params::defaults(&COMMON);
        let c = Common::from_params(&p).unwrap();
        assert_eq!(c.strength, 1.0);
        assert_eq!(c.keep_m, DEFAULT_KEEP_M);
        assert!(c.unlimited());
        let flag = Arc::new(AtomicBool::new(false));
        let k = Cancel(Some(flag.clone()));
        assert!(k.check().is_ok());
        flag.store(true, Ordering::Relaxed);
        assert!(matches!(k.check(), Err(NodeError::Cancelled)));
        assert!(Cancel::default().check().is_ok());
    }

    #[test]
    fn gradient_and_centres() {
        let r = Region::on_grid(2.0, 10, -3, 5, 5);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| 3.0 * x as f32 + y as f32);
        let g = grad_at(&f, 2, 2, 2.0);
        assert!((g[0] - 1.5).abs() < 1e-6 && (g[1] - 0.5).abs() < 1e-6);
        assert_eq!(centre(&r, 0, 0), (21.0, -5.0));
        assert_eq!(offset_in(&f, &r, "f").unwrap(), [0, 0]);
        assert!(offset_in(&f, &r.expand_px(1), "f").is_err());
    }
}
