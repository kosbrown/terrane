//! Height fog: closed form and a ray-marched form with light shafts (plan 3.20).
//!
//! Owner: L2.
//!
//! The fog density falls off exponentially with height:
//! `rho(z) = rho_0 * exp(-(z - z_0) / H)` (1/m). Along a ray `p(t) = o + t d` (unit `d`) the
//! optical depth over `0 ... L` has the closed form
//! `tau = rho(o.z) * H * (1 - exp(-d.z L / H)) / d.z` (and `rho(o.z) * L` for a level ray), the
//! same integral the analytic fog of real-time engines uses (Wenzel, "Real-time atmospheric
//! effects in games", SIGGRAPH 2006 course). Light scattered into the ray is single scattering
//! with an isotropic phase function `1 / (4 pi)` for the sun plus an ambient radiance:
//! `J = albedo * (E_sun * vis / (4 pi) + L_ambient)`, and the in-scattered radiance is
//! `sum_i T_i * (1 - exp(-tau_i)) * J_i` over segments, where `T_i` is the transmittance from the
//! camera to segment `i`. With one segment and full sun visibility this is the closed form
//! `J * (1 - T)`; the marched form splits the ray into `steps` segments of equal length and reads
//! the sun's visibility once per segment (at a jittered point), which draws light shafts. Each
//! segment's own optical depth is still exact, so with full visibility both forms agree.

use glam::DVec3;
use terrane_core::error::NodeError;
use terrane_core::ops::fmath;

/// The isotropic phase function, 1 / (4 pi) per steradian.
const ISOTROPIC_PHASE: f64 = 1.0 / (4.0 * std::f64::consts::PI);
/// Below this `|d.z L / H|` the closed form uses its series (avoids 0 / 0 for level rays).
const LEVEL_RAY_EPS: f64 = 1e-6;
/// Default number of march steps (plan 3.20: "optional 32-step fog").
pub const DEFAULT_MARCH_STEPS: u32 = 32;

/// Exponential height fog.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeightFog {
    /// Extinction at `base_height_m`, 1/m.
    pub density_per_m: f64,
    /// Height of the reference density, metres.
    pub base_height_m: f64,
    /// Height over which the density falls by `e`, metres.
    pub falloff_m: f64,
    /// Single-scattering albedo per channel (the fog's colour), 0 ... 1.
    pub albedo: [f32; 3],
}

/// The light that the fog scatters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogLight {
    /// Sun irradiance reaching the fog, linear RGB.
    pub sun: [f32; 3],
    /// Ambient (sky) radiance arriving from all directions, linear RGB.
    pub ambient: [f32; 3],
}

/// A ray segment through the fog: `origin + t * dir` for `t` in `0 ... dist` (unit `dir`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogRay {
    pub origin: DVec3,
    pub dir: DVec3,
    /// Length in metres (the closed form also accepts infinity).
    pub dist: f64,
}

/// Effect of fog on one ray segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogResult {
    /// Fraction of the light behind the segment that reaches the camera.
    pub transmittance: f32,
    /// Light scattered into the ray towards the camera, linear RGB.
    pub inscatter: [f32; 3],
}

impl FogResult {
    /// No fog: everything passes, nothing is added.
    pub const CLEAR: FogResult = FogResult {
        transmittance: 1.0,
        inscatter: [0.0; 3],
    };
}

impl HeightFog {
    /// Checks the settings.
    pub fn validate(&self) -> Result<(), NodeError> {
        if !(self.density_per_m.is_finite() && self.density_per_m >= 0.0) {
            return Err(NodeError::bad_param(
                "fog_density",
                "must be zero or a positive number per metre",
            ));
        }
        if !(self.falloff_m.is_finite() && self.falloff_m > 0.0) {
            return Err(NodeError::bad_param(
                "fog_falloff",
                "must be a positive height in metres",
            ));
        }
        if !self.base_height_m.is_finite() {
            return Err(NodeError::bad_param(
                "fog_height",
                "must be a finite height",
            ));
        }
        Ok(())
    }

    /// Extinction at height `z`, 1/m.
    pub fn density_at(&self, z: f64) -> f64 {
        self.density_per_m * fmath::exp64(-(z - self.base_height_m) / self.falloff_m)
    }

    /// Optical depth from `origin` along the unit direction `dir` over `dist` metres. An infinite
    /// distance is allowed (finite only for rays that climb).
    pub fn optical_depth(&self, origin: DVec3, dir: DVec3, dist: f64) -> f64 {
        let rho = self.density_at(origin.z);
        if rho == 0.0 || dist <= 0.0 {
            return 0.0;
        }
        let k_per_m = dir.z / self.falloff_m;
        if dist.is_infinite() {
            return if k_per_m > 0.0 {
                rho / k_per_m
            } else {
                f64::INFINITY
            };
        }
        let k = k_per_m * dist;
        if k.abs() < LEVEL_RAY_EPS {
            rho * dist * (1.0 - 0.5 * k)
        } else {
            rho * dist * (-fmath::exp_m1_64(-k)) / k
        }
    }

    /// Closed-form fog over `dist` metres with full sun visibility.
    pub fn closed_form(&self, ray: &FogRay, light: &FogLight) -> FogResult {
        let t = fmath::exp64(-self.optical_depth(ray.origin, ray.dir, ray.dist));
        let source = self.source(light, 1.0);
        FogResult {
            transmittance: t as f32,
            inscatter: source.map(|j| (j * (1.0 - t)) as f32),
        }
    }

    /// Ray-marched fog over a finite ray in `steps` equal segments. `jitter` (0 ... 1) places the
    /// visibility sample inside each segment; `sun_visible(p)` returns the sun's visibility
    /// (0 ... 1) at a point.
    pub fn march(
        &self,
        ray: &FogRay,
        light: &FogLight,
        steps: u32,
        jitter: f64,
        sun_visible: impl Fn(DVec3) -> f32,
    ) -> FogResult {
        let FogRay { origin, dir, dist } = *ray;
        if !(dist.is_finite() && dist > 0.0) || steps == 0 {
            return FogResult::CLEAR;
        }
        let seg = dist / steps as f64;
        let mut transmittance = 1.0f64;
        let mut inscatter = [0.0f64; 3];
        for i in 0..steps {
            let start = origin + dir * (seg * i as f64);
            let seg_t = fmath::exp64(-self.optical_depth(start, dir, seg));
            let probe = origin + dir * (seg * (i as f64 + jitter.clamp(0.0, 1.0)));
            let source = self.source(light, sun_visible(probe) as f64);
            for (acc, j) in inscatter.iter_mut().zip(source) {
                *acc += transmittance * (1.0 - seg_t) * j;
            }
            transmittance *= seg_t;
        }
        FogResult {
            transmittance: transmittance as f32,
            inscatter: inscatter.map(|v| v as f32),
        }
    }

    /// The scattering source `J` with sun visibility `vis`.
    fn source(&self, light: &FogLight, vis: f64) -> [f64; 3] {
        std::array::from_fn(|c| {
            self.albedo[c] as f64
                * (light.sun[c] as f64 * ISOTROPIC_PHASE * vis + light.ambient[c] as f64)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fog() -> HeightFog {
        HeightFog {
            density_per_m: 1e-3,
            base_height_m: 100.0,
            falloff_m: 200.0,
            albedo: [0.9, 0.9, 1.0],
        }
    }

    fn light() -> FogLight {
        FogLight {
            sun: [2.0, 2.0, 2.0],
            ambient: [0.1, 0.2, 0.3],
        }
    }

    #[test]
    fn level_ray_has_constant_density() {
        let f = fog();
        let tau = f.optical_depth(DVec3::new(0.0, 0.0, 100.0), DVec3::X, 500.0);
        assert!((tau - 0.5).abs() < 1e-12, "{tau}");
    }

    #[test]
    fn closed_form_matches_numeric_integral_on_a_slanted_ray() {
        let f = fog();
        let o = DVec3::new(0.0, 0.0, 50.0);
        let d = DVec3::new(0.8, 0.0, 0.6);
        let dist = 1500.0;
        let n = 100_000;
        let ds = dist / n as f64;
        let numeric: f64 = (0..n)
            .map(|i| f.density_at(o.z + d.z * (i as f64 + 0.5) * ds) * ds)
            .sum();
        let tau = f.optical_depth(o, d, dist);
        assert!(
            (tau - numeric).abs() < 1e-8 * numeric.max(1.0),
            "{tau} {numeric}"
        );
    }

    #[test]
    fn climbing_ray_to_infinity_has_finite_depth() {
        let f = fog();
        let o = DVec3::new(0.0, 0.0, 100.0);
        let up = f.optical_depth(o, DVec3::Z, f64::INFINITY);
        assert!((up - 1e-3 * 200.0).abs() < 1e-12);
        assert!(f.optical_depth(o, DVec3::X, f64::INFINITY).is_infinite());
    }

    #[test]
    fn march_with_full_sun_equals_closed_form() {
        let f = fog();
        let o = DVec3::new(0.0, 0.0, 300.0);
        let d = DVec3::new(0.6, 0.0, -0.8).normalize();
        let ray = FogRay {
            origin: o,
            dir: d,
            dist: 350.0,
        };
        let a = f.closed_form(&ray, &light());
        let b = f.march(&ray, &light(), DEFAULT_MARCH_STEPS, 0.5, |_| 1.0);
        assert!((a.transmittance - b.transmittance).abs() < 1e-6);
        for c in 0..3 {
            assert!((a.inscatter[c] - b.inscatter[c]).abs() < 1e-6);
        }
    }

    #[test]
    fn shadowed_segments_scatter_less_sunlight() {
        let f = fog();
        let ray = FogRay {
            origin: DVec3::new(0.0, 0.0, 100.0),
            dir: DVec3::X,
            dist: 2000.0,
        };
        let lit = f.march(&ray, &light(), 32, 0.5, |_| 1.0);
        let half = f.march(&ray, &light(), 32, 0.5, |p| {
            if p.x < 1000.0 { 0.0 } else { 1.0 }
        });
        assert_eq!(lit.transmittance, half.transmittance);
        assert!(half.inscatter[0] < lit.inscatter[0]);
        assert!(half.inscatter[0] > 0.0, "ambient still scatters");
    }

    #[test]
    fn zero_density_is_clear() {
        let f = HeightFog {
            density_per_m: 0.0,
            ..fog()
        };
        let ray = FogRay {
            origin: DVec3::ZERO,
            dir: DVec3::X,
            dist: 1e4,
        };
        let r = f.closed_form(&ray, &light());
        assert_eq!(r, FogResult::CLEAR);
    }

    #[test]
    fn validate_rejects_bad_settings() {
        assert!(fog().validate().is_ok());
        let bad = HeightFog {
            falloff_m: 0.0,
            ..fog()
        };
        assert!(bad.validate().is_err());
        let bad = HeightFog {
            density_per_m: -1.0,
            ..fog()
        };
        assert!(bad.validate().is_err());
    }
}
