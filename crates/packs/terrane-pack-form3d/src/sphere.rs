//! `form3d.sphere_noise`: noise on a sphere, mapped to an equirectangular planet map
//! (plan 3.10).
//!
//! The world rectangle is the whole planet: its west edge is longitude -180 degrees, its east
//! edge +180 degrees, its south edge latitude -90 degrees and its north edge +90 degrees. The
//! sphere's circumference equals the world width, so the noise period is in metres at the
//! equator. Each pixel centre is turned into a point on the sphere and a 3D fractal noise is
//! read there. The longitude is taken from `x.rem_euclid(width)`, so a position one world
//! width further east is the same point: the map is seamless at the wrap, and the noise has no
//! pinch at the poles (it is 3D noise on the sphere).

use crate::common::{Cancel, centre_of, finite, int_in, metres, metres_log, ratio, seed_of};
use crate::noise3::{Fbm3, Mode3, wpos3};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::noise::value::NoiseKey;
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::DRect;
use terrane_core::spec::{Locality, NodeCost, NodeSpec, OutputSpec};

const MODES: &[(&str, &str)] = &[
    ("fbm", "Smooth"),
    ("ridged", "Ridged"),
    ("billow", "Billow"),
];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Kind",
        ParamKind::Enum {
            options: MODES,
            default: "fbm",
        },
    )
    .help("Smooth hills, sharp ridges, or round billows.")
    .ui(UiHint::Segmented),
    metres_log(
        "period",
        "Feature size",
        (1.0, 1.0e8),
        (500.0, 20_000.0),
        4000.0,
    )
    .help("Size of the largest features in metres, measured at the equator.")
    .mutation(0.15),
    crate::common::int("octaves", "Octaves", 1, 12, 7)
        .help("Number of noise layers. More layers add finer detail and cost more time."),
    ratio("gain", "Roughness", (0.0, 1.0), 0.5)
        .help("How strong each finer layer is compared with the one before.")
        .mutation(0.15),
    ratio("lacunarity", "Detail step", (1.5, 4.0), 2.0)
        .help("How much finer each layer is than the one before."),
    metres("warp", "Warp", (0.0, 1.0e7), (0.0, 4000.0), 0.0)
        .help("Bends the noise by a second noise, in metres. 0 turns it off.")
        .mutation(0.2),
    metres(
        "amplitude",
        "Height",
        (0.0, 50_000.0),
        (0.0, 4000.0),
        1500.0,
    )
    .help("The largest possible height difference, in metres. The real difference is usually smaller.")
    .mutation(0.15),
    metres(
        "base",
        "Base",
        (-50_000.0, 50_000.0),
        (-2000.0, 2000.0),
        1000.0,
    )
    .help("Height of the middle of the range, in metres."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Picks another random planet."),
];

const OUTPUTS: &[OutputSpec] = &[
    OutputSpec::new("height", "Height", PortKind::Height),
    OutputSpec::new("mask", "Mask", PortKind::Mask),
];

/// The spec of Sphere Noise.
pub static SPEC: NodeSpec = NodeSpec {
    help: "Makes a planet map: noise on a sphere, unrolled to a longitude-latitude map that \
           fills the world. The left and right edges join with no seam. Use a world twice as \
           wide as it is tall for true shapes.",
    params: PARAMS,
    outputs: OUTPUTS,
    locality: Locality::Pointwise,
    cost: NodeCost {
        ns_per_px: 1100.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("form3d.sphere_noise", "Sphere Noise", "form3d")
};

/// The settings of a Sphere Noise node.
#[derive(Clone, Debug)]
pub struct SphereOp {
    rect: DRect,
    radius: f64,
    noise: Fbm3,
    warp: Option<(f64, Fbm3, Fbm3, Fbm3)>,
    amplitude: f64,
    base: f64,
}

impl SphereOp {
    /// The settings from normalised params, the world rectangle and the world seed.
    pub fn new(p: &Params, rect: DRect, world_seed: u64) -> Result<Self, NodeError> {
        let width = rect.max.x - rect.min.x;
        let height = rect.max.y - rect.min.y;
        if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
            return Err(NodeError::Contract("sphere_noise: empty world".into()));
        }
        let seed = seed_of(p, world_seed)?;
        let mode = Mode3::from_id(p.choice("mode")?)?;
        let period = finite(p, "period")?;
        let octaves = int_in(p, "octaves", 1, 12)? as u32;
        let gain = finite(p, "gain")?;
        let lac = finite(p, "lacunarity")?;
        let key = NoiseKey::new(seed, 0x5FE2_E001);
        let noise = Fbm3::new(key, mode, period, octaves, lac, gain)?;
        let warp_m = finite(p, "warp")?.max(0.0);
        let warp = if warp_m > 0.0 {
            let w = |salt: u32| {
                Fbm3::new(
                    NoiseKey::new(seed, salt),
                    Mode3::Standard,
                    period,
                    octaves.min(4),
                    2.0,
                    0.5,
                )
            };
            Some((warp_m, w(0x5FE2_A001)?, w(0x5FE2_A002)?, w(0x5FE2_A003)?))
        } else {
            None
        };
        Ok(Self {
            rect,
            radius: width / std::f64::consts::TAU,
            noise,
            warp,
            amplitude: finite(p, "amplitude")?,
            base: finite(p, "base")?,
        })
    }

    /// Longitude and latitude (radians) of the world position `(x, y)`: longitude in
    /// `[-pi, pi)` from `x.rem_euclid(width)` (exact, so it repeats with the world width),
    /// latitude clamped to `[-pi/2, pi/2]`.
    pub fn lon_lat(&self, x: f64, y: f64) -> (f64, f64) {
        let width = self.rect.max.x - self.rect.min.x;
        let height = self.rect.max.y - self.rect.min.y;
        let t = (x - self.rect.min.x).rem_euclid(width) / width;
        let s = ((y - self.rect.min.y) / height).clamp(0.0, 1.0);
        let pi = std::f64::consts::PI;
        (std::f64::consts::TAU * t - pi, pi * s - 0.5 * pi)
    }

    /// The point on the sphere (metres) of the world position `(x, y)`.
    pub fn point(&self, x: f64, y: f64) -> [f64; 3] {
        let (lon, lat) = self.lon_lat(x, y);
        let (sl, cl) = fmath::sin_cos64(lon);
        let (sp, cp) = fmath::sin_cos64(lat);
        [
            self.radius * cp * cl,
            self.radius * cp * sl,
            self.radius * sp,
        ]
    }

    /// The noise in `[-1, 1]` at the world position `(x, y)`.
    pub fn noise(&self, x: f64, y: f64) -> f32 {
        let [mut a, mut b, mut c] = self.point(x, y);
        if let Some((amp, wx, wy, wz)) = &self.warp {
            let q = wpos3(a, b, c);
            a += amp * f64::from(wx.eval(q));
            b += amp * f64::from(wy.eval(q));
            c += amp * f64::from(wz.eval(q));
        }
        self.noise.eval(wpos3(a, b, c))
    }

    /// `(height, mask)` at the world position `(x, y)`.
    pub fn at(&self, x: f64, y: f64) -> (f32, f32) {
        let n = f64::from(self.noise(x, y));
        (
            (self.base + 0.5 * self.amplitude * n) as f32,
            (0.5 + 0.5 * n).clamp(0.0, 1.0) as f32,
        )
    }
}

/// The Sphere Noise node.
pub struct SphereNoise;

impl Node for SphereNoise {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let op = SphereOp::new(ctx.p(), ctx.world().rect, ctx.world().seed)?;
        let r = ctx.region();
        let [ox, oy] = r.world_px();
        let w = r.w as usize;
        let cancel = Cancel(ctx.cancel_handle());
        let mut h = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
        let mut m = Field::new(FieldKind::Mask, r);
        par::for_rows_mut_n(&mut [&mut h, &mut m], |rows, bands| {
            let [hb, mb] = bands else { return };
            for (k, y) in rows.enumerate() {
                if cancel.is_set() {
                    return;
                }
                for x in 0..w {
                    let (cx, cy) = centre_of(r.px, ox + x as i64, oy + i64::from(y));
                    let (a, b) = op.at(cx, cy);
                    hb[k * w + x] = a;
                    mb[k * w + x] = b;
                }
            }
        });
        cancel.check()?;
        ctx.cancelled()?;
        ctx.set("height", h);
        ctx.set("mask", m);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            // 3D gradient noise, 7 octaves by default, up to 12 plus a 3 x 4 octave warp
            // (rule 11: documented cost in docs/nodes/form3d.md)
            max_ns_per_px: Some(3000.0),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use glam::DVec2;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::world::WorldInfo;

    fn world() -> WorldInfo {
        WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::new(40_960.0, 20_480.0)),
            ..WorldInfo::default()
        }
    }

    fn op(params: &Params) -> SphereOp {
        let p = Params::normalize(PARAMS, params).unwrap();
        SphereOp::new(&p, world().rect, 11).unwrap()
    }

    #[test]
    fn the_map_wraps_exactly() {
        for warp in [0.0, 800.0] {
            let o = op(&Params::defaults(PARAMS).with("warp", ParamValue::Float(warp)));
            for j in 0..64 {
                let y = j as f64 * 320.0 + 5.0;
                for x in [5.0, 1000.0, 33_333.0] {
                    assert_eq!(o.at(x, y).0.to_bits(), o.at(x + 40_960.0, y).0.to_bits());
                    assert_eq!(
                        o.at(x, y).0.to_bits(),
                        o.at(x - 2.0 * 40_960.0, y).0.to_bits()
                    );
                }
            }
        }
    }

    /// Seamless at the wrap: the step between the last and the first column is like the step
    /// between any two neighbouring columns.
    #[test]
    fn the_wrap_has_no_seam() {
        let o = op(&Params::defaults(PARAMS).with("warp", ParamValue::Float(500.0)));
        let px = 40.0;
        let n = (40_960.0 / px) as i64;
        let (mut seam, mut inner, mut count) = (0.0f64, 0.0f64, 0);
        for j in 0..(20_480.0 / px) as i64 {
            let col = |i: i64| o.at(centre_of(px, i, j).0, centre_of(px, i, j).1).0 as f64;
            seam += (col(n - 1) - col(0)).abs();
            inner += (col(n / 2) - col(n / 2 + 1)).abs();
            count += 1;
        }
        let (seam, inner) = (seam / count as f64, inner / count as f64);
        assert!(seam < 2.0 * inner + 1.0, "seam {seam} inner {inner}");
    }

    #[test]
    fn poles_are_one_point() {
        let o = op(&Params::defaults(PARAMS));
        let a = o.point(100.0, 20_480.0);
        let b = o.point(30_000.0, 20_480.0);
        for k in 0..3 {
            assert!((a[k] - b[k]).abs() < 1e-6 * o.radius);
        }
        // the noise at the pole row does not depend on the longitude (no pinch artefact)
        let ha = o.at(100.0, 20_480.0).0;
        let hb = o.at(30_000.0, 20_480.0).0;
        assert!((ha - hb).abs() < 1.0, "{ha} {hb}");
    }

    #[test]
    fn heights_lie_in_the_range() {
        let o = op(&Params::defaults(PARAMS).with("mode", ParamValue::Enum("ridged".into())));
        for i in 0..500 {
            let (h, m) = o.at(i as f64 * 81.9, i as f64 * 40.1);
            assert!((250.0..=1750.0).contains(&h), "{h}");
            assert!((0.0..=1.0).contains(&m));
        }
    }

    #[test]
    fn node_runs() {
        let w = world();
        let r = w.grid_region(64);
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(w)
            .with_params(&Params::defaults(PARAMS))
            .unwrap();
        b.run(&SphereNoise).unwrap();
        assert!(b.output_field("height").unwrap().all_finite());
        assert!(b.output_field("mask").unwrap().all_finite());
    }

    #[test]
    fn empty_world_is_an_error() {
        let p = Params::defaults(PARAMS);
        let rect = DRect::new(DVec2::ZERO, DVec2::new(0.0, 10.0));
        assert!(SphereOp::new(&p, rect, 0).is_err());
    }
}
