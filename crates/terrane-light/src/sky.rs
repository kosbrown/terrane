//! Sky table (single scattering) and closed-form aerial perspective (plan 2.6).
//!
//! Owner: L1.
//!
//! # Sky table
//!
//! [`SkyTable`] holds the sky radiance seen from the ground for one sun, as a 64 x 32 table of
//! linear RGB: 64 azimuths relative to the sun (`gamma = i / 63 * 180` degrees; the sky is
//! symmetric about the sun's vertical plane) times 32 view elevations
//! (`beta = j / 31 * 90` degrees). Each entry integrates single Rayleigh and Mie scattering along
//! the view ray through a spherical exponential atmosphere (32 midpoint steps) with the sun's
//! transmittance to every step (8 midpoint steps towards the sun; zero if the planet blocks it).
//! Radiance is relative to a sun irradiance of 1 in every channel. Look-ups are bilinear.
//!
//! # Aerial perspective
//!
//! [`Atmosphere::aerial`] is closed form for the straight segment from the camera to a point at
//! distance `d`: with flat layers the optical depth of one species is
//! `beta * H * exp(-h_c / H) * (1 - exp(-d * sin(b) / H)) / sin(b)` (or `beta * exp(-h_c/H) * d`
//! for a horizontal ray); transmittance `T = exp(-tau)` and in-scattered light
//! `L = T_sun * (sigma_R P_R I_R + sigma_M P_M I_M) / (beta_R I_R + beta_Me I_M) * (1 - T)`, with
//! `T_sun` the sun's transmittance at the camera altitude.
//!
//! Conventions: x east, y north, z up; see [`crate::sun_pos`].

use terrane_core::ops::{fmath, par};

use crate::sun_pos::SunDir;

/// Azimuth entries of the table.
pub const SKY_AZ: usize = 64;
/// Elevation entries of the table.
pub const SKY_EL: usize = 32;

const VIEW_STEPS: usize = 32;
const SUN_STEPS: usize = 8;

/// Parameters of the atmosphere (SI units: metres, 1/m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Atmosphere {
    /// Rayleigh scattering at sea level for R, G, B.
    pub rayleigh: [f64; 3],
    /// Rayleigh scale height.
    pub rayleigh_height: f64,
    /// Mie scattering at sea level.
    pub mie_scatter: f64,
    /// Mie extinction at sea level.
    pub mie_extinction: f64,
    /// Mie scale height.
    pub mie_height: f64,
    /// Mie anisotropy (Henyey-Greenstein g).
    pub mie_g: f64,
    /// Planet radius.
    pub planet_radius: f64,
    /// Atmosphere thickness.
    pub thickness: f64,
}

impl Default for Atmosphere {
    fn default() -> Self {
        Atmosphere {
            rayleigh: [5.802e-6, 13.558e-6, 33.1e-6],
            rayleigh_height: 8000.0,
            mie_scatter: 3.996e-6,
            mie_extinction: 4.44e-6,
            mie_height: 1200.0,
            mie_g: 0.8,
            planet_radius: 6_360_000.0,
            thickness: 100_000.0,
        }
    }
}

/// Result of [`Atmosphere::aerial`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aerial {
    /// Fraction of the surface's light that reaches the camera.
    pub transmittance: [f32; 3],
    /// Light scattered into the view ray (relative to sun irradiance 1).
    pub inscatter: [f32; 3],
}

fn rayleigh_phase(mu: f64) -> f64 {
    3.0 / (16.0 * std::f64::consts::PI) * (1.0 + mu * mu)
}

fn hg_phase(mu: f64, g: f64) -> f64 {
    let d = (1.0 + g * g - 2.0 * g * mu).max(1e-12);
    (1.0 - g * g) / (4.0 * std::f64::consts::PI * d * d.sqrt())
}

impl Atmosphere {
    /// Distance from radius `r` along a direction with cosine `mu` to the top of the atmosphere.
    fn dist_to_top(&self, r: f64, mu: f64) -> f64 {
        let top = self.planet_radius + self.thickness;
        let disc = r * r * (mu * mu - 1.0) + top * top;
        (-r * mu + disc.max(0.0).sqrt()).max(0.0)
    }

    /// True if a ray from radius `r` with cosine `mu` hits the planet.
    fn hits_ground(&self, r: f64, mu: f64) -> bool {
        mu < 0.0 && r * r * (mu * mu - 1.0) + self.planet_radius * self.planet_radius >= 0.0
    }

    fn densities(&self, h: f64) -> (f64, f64) {
        (
            fmath::exp64(-h.max(0.0) / self.rayleigh_height),
            fmath::exp64(-h.max(0.0) / self.mie_height),
        )
    }

    /// Optical depth (per channel) from radius `r` towards direction cosine `mu` to the top.
    fn sun_depth(&self, r: f64, mu: f64) -> Option<[f64; 3]> {
        if self.hits_ground(r, mu) {
            return None;
        }
        let len = self.dist_to_top(r, mu);
        let ds = len / SUN_STEPS as f64;
        let (mut ir, mut im) = (0.0, 0.0);
        for k in 0..SUN_STEPS {
            let t = (k as f64 + 0.5) * ds;
            let rr = (r * r + t * t + 2.0 * r * t * mu).sqrt();
            let (dr, dm) = self.densities(rr - self.planet_radius);
            ir += dr * ds;
            im += dm * ds;
        }
        Some(self.depth(ir, im))
    }

    fn depth(&self, ir: f64, im: f64) -> [f64; 3] {
        let mut d = [0.0; 3];
        for (c, v) in d.iter_mut().enumerate() {
            *v = self.rayleigh[c] * ir + self.mie_extinction * im;
        }
        d
    }

    /// The sun's transmittance at altitude `alt_m` for sun elevation `elev_deg` (0 when the planet
    /// blocks it).
    pub fn sun_transmittance(&self, alt_m: f64, elev_deg: f64) -> [f64; 3] {
        let mu = fmath::sin64(fmath::to_radians64(elev_deg));
        match self.sun_depth(self.planet_radius + alt_m.max(0.0), mu) {
            Some(d) => d.map(|v| fmath::exp64(-v)),
            None => [0.0; 3],
        }
    }

    /// Single-scattered sky radiance seen from the ground in unit direction `view` for `sun`.
    pub fn sky_radiance(&self, view: [f64; 3], sun: &SunDir) -> [f64; 3] {
        let s = sun.vector();
        let mu_view = view[2].clamp(-1.0, 1.0);
        let r0 = self.planet_radius + 1.0;
        if self.hits_ground(r0, mu_view) {
            return [0.0; 3];
        }
        let cos_theta = (view[0] * s[0] + view[1] * s[1] + view[2] * s[2]).clamp(-1.0, 1.0);
        let pr = rayleigh_phase(cos_theta);
        let pm = hg_phase(cos_theta, self.mie_g);
        let len = self.dist_to_top(r0, mu_view);
        let ds = len / VIEW_STEPS as f64;
        let (mut ir, mut im) = (0.0, 0.0);
        let mut out = [0.0; 3];
        for k in 0..VIEW_STEPS {
            let t = (k as f64 + 0.5) * ds;
            // Point on the ray; the planet centre is at (0, 0, -r0) from the camera.
            let p = [view[0] * t, view[1] * t, view[2] * t + r0];
            let rr = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            let (dr, dm) = self.densities(rr - self.planet_radius);
            // Half the step's own depth (midpoint rule for the camera-side transmittance).
            let mid_r = ir + 0.5 * dr * ds;
            let mid_m = im + 0.5 * dm * ds;
            ir += dr * ds;
            im += dm * ds;
            let mu_sun = (p[0] * s[0] + p[1] * s[1] + p[2] * s[2]) / rr;
            let Some(sd) = self.sun_depth(rr, mu_sun) else {
                continue;
            };
            let vd = self.depth(mid_r, mid_m);
            for c in 0..3 {
                let tr = fmath::exp64(-(vd[c] + sd[c]));
                out[c] += tr * (self.rayleigh[c] * dr * pr + self.mie_scatter * dm * pm) * ds;
            }
        }
        out
    }

    /// Closed-form aerial perspective between a camera at altitude `cam_alt_m` and a point at
    /// distance `dist_m` in unit direction `view`, lit by `sun`.
    pub fn aerial(&self, cam_alt_m: f64, view: [f64; 3], dist_m: f64, sun: &SunDir) -> Aerial {
        let d = dist_m.max(0.0);
        let sb = view[2].clamp(-1.0, 1.0);
        let integral = |hscale: f64| -> f64 {
            let base = fmath::exp64(-cam_alt_m.max(0.0) / hscale);
            let k = d * sb / hscale;
            if k.abs() < 1e-6 {
                base * d * (1.0 - 0.5 * k)
            } else {
                base * hscale * (-fmath::exp_m1_64(-k)) / sb
            }
        };
        let ir = integral(self.rayleigh_height);
        let im = integral(self.mie_height);
        let s = sun.vector();
        let mu = (view[0] * s[0] + view[1] * s[1] + view[2] * s[2]).clamp(-1.0, 1.0);
        let pr = rayleigh_phase(mu);
        let pm = hg_phase(mu, self.mie_g);
        let tsun = self.sun_transmittance(cam_alt_m, sun.elevation_deg);
        let mut a = Aerial {
            transmittance: [1.0; 3],
            inscatter: [0.0; 3],
        };
        for (c, ts) in tsun.iter().enumerate() {
            let tau = self.rayleigh[c] * ir + self.mie_extinction * im;
            let t = fmath::exp64(-tau);
            a.transmittance[c] = t as f32;
            if tau > 0.0 {
                let scat = (self.rayleigh[c] * pr * ir + self.mie_scatter * pm * im) / tau;
                a.inscatter[c] = (ts * scat * (1.0 - t)) as f32;
            }
        }
        a
    }
}

/// The 64 x 32 sky radiance table of one sun.
#[derive(Clone, Debug)]
pub struct SkyTable {
    sun: SunDir,
    /// `data[j * SKY_AZ + i]`, linear RGB.
    data: Vec<[f32; 3]>,
}

impl SkyTable {
    /// Builds the table (rows of elevation in parallel through `ops::par::map_chunks`).
    pub fn new(sun: SunDir, atm: &Atmosphere) -> SkyTable {
        let rows = par::map_chunks(SKY_EL, 1, |r| {
            let mut row = Vec::with_capacity(SKY_AZ * r.len());
            for j in r {
                for i in 0..SKY_AZ {
                    let v = Self::dir_of(&sun, i, j);
                    let l = atm.sky_radiance(v, &sun);
                    row.push([l[0] as f32, l[1] as f32, l[2] as f32]);
                }
            }
            row
        });
        SkyTable {
            sun,
            data: rows.into_iter().flatten().collect(),
        }
    }

    /// View direction of entry `(i, j)`.
    fn dir_of(sun: &SunDir, i: usize, j: usize) -> [f64; 3] {
        let gamma = i as f64 / (SKY_AZ - 1) as f64 * 180.0;
        let beta = j as f64 / (SKY_EL - 1) as f64 * 90.0;
        SunDir::new(sun.azimuth_deg + gamma, beta).vector()
    }

    /// The sun of the table.
    pub fn sun(&self) -> SunDir {
        self.sun
    }

    /// Entry `(i, j)` (azimuth index, elevation index); `None` outside.
    pub fn get(&self, i: usize, j: usize) -> Option<[f32; 3]> {
        (i < SKY_AZ && j < SKY_EL).then(|| self.data[j * SKY_AZ + i])
    }

    /// Bilinear radiance for a unit view direction (x east, y north, z up). Directions below the
    /// horizon read the horizon row.
    pub fn radiance(&self, view: [f64; 3]) -> [f32; 3] {
        let horiz = (view[0] * view[0] + view[1] * view[1]).sqrt();
        let beta = fmath::atan2_64(view[2].max(0.0), horiz).to_degrees();
        let s = self.sun.horizontal();
        let az_view = fmath::atan2_64(view[0], view[1]);
        let az_sun = fmath::atan2_64(s[0], s[1]);
        let mut gamma = (az_view - az_sun).to_degrees().rem_euclid(360.0);
        if gamma > 180.0 {
            gamma = 360.0 - gamma;
        }
        if horiz < 1e-12 {
            gamma = 0.0;
        }
        let fi = gamma / 180.0 * (SKY_AZ - 1) as f64;
        let fj = (beta / 90.0).clamp(0.0, 1.0) * (SKY_EL - 1) as f64;
        let i0 = (fi.floor() as usize).min(SKY_AZ - 2);
        let j0 = (fj.floor() as usize).min(SKY_EL - 2);
        let ti = (fi - i0 as f64) as f32;
        let tj = (fj - j0 as f64) as f32;
        let g = |i: usize, j: usize| self.data[j * SKY_AZ + i];
        let mut o = [0.0f32; 3];
        for (c, v) in o.iter_mut().enumerate() {
            let a = fmath::lerp(g(i0, j0)[c], g(i0 + 1, j0)[c], ti);
            let b = fmath::lerp(g(i0, j0 + 1)[c], g(i0 + 1, j0 + 1)[c], ti);
            *v = fmath::lerp(a, b, tj);
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_shape_and_colours() {
        let atm = Atmosphere::default();
        let high = SkyTable::new(SunDir::new(180.0, 60.0), &atm);
        assert_eq!(high.sun(), SunDir::new(180.0, 60.0));
        assert!(high.data.len() == SKY_AZ * SKY_EL);
        assert!(
            high.data
                .iter()
                .flatten()
                .all(|v| v.is_finite() && *v >= 0.0)
        );
        assert!(high.get(SKY_AZ, 0).is_none());
        // Blue zenith under a high sun.
        let z = high.radiance([0.0, 0.0, 1.0]);
        assert!(z[2] > z[1] && z[1] > z[0], "{z:?}");
        // Forward scattering: brighter towards the sun than away from it.
        let towards = high.get(0, 20).unwrap();
        let away = high.get(SKY_AZ - 1, 20).unwrap();
        assert!(towards[0] > away[0], "{towards:?} {away:?}");
        // A low sun reddens the horizon towards it.
        let low = SkyTable::new(SunDir::new(90.0, 2.0), &atm);
        let h = low.radiance(SunDir::new(90.0, 1.0).vector());
        let ratio_low = h[0] / h[2];
        let ratio_high = z[0] / z[2];
        assert!(ratio_low > 2.0 * ratio_high, "{h:?} {z:?}");
        // Sun far below the horizon: a dark sky.
        let night = SkyTable::new(SunDir::new(0.0, -30.0), &atm);
        assert!(night.data.iter().flatten().all(|v| *v < 1e-6));
    }

    #[test]
    fn lookup_matches_table_entries_and_is_symmetric() {
        let t = SkyTable::new(SunDir::new(40.0, 25.0), &Atmosphere::default());
        for (i, j) in [(0usize, 0usize), (10, 5), (63, 31), (31, 12)] {
            let v = SkyTable::dir_of(&t.sun, i, j);
            let a = t.radiance(v);
            let b = t.get(i, j).unwrap();
            for c in 0..3 {
                assert!(
                    (a[c] - b[c]).abs() <= 1e-4 * b[c].max(1e-6),
                    "{i},{j}: {a:?} {b:?}"
                );
            }
        }
        let l = t.radiance(SunDir::new(40.0 + 70.0, 10.0).vector());
        let r = t.radiance(SunDir::new(40.0 - 70.0, 10.0).vector());
        for c in 0..3 {
            assert!((l[c] - r[c]).abs() <= 1e-5 * l[c].max(1e-6));
        }
        // Below the horizon reads the horizon row.
        let below = t.radiance(SunDir::new(200.0, -20.0).vector());
        let at = t.radiance(SunDir::new(200.0, 0.0).vector());
        assert_eq!(below, at);
    }

    #[test]
    fn aerial_perspective() {
        let atm = Atmosphere::default();
        let sun = SunDir::new(180.0, 40.0);
        let view = SunDir::new(0.0, -1.0).vector();
        let zero = atm.aerial(2000.0, view, 0.0, &sun);
        assert_eq!(zero.transmittance, [1.0; 3]);
        assert_eq!(zero.inscatter, [0.0; 3]);
        let mut last = zero;
        for d in [1_000.0, 5_000.0, 20_000.0, 80_000.0] {
            let a = atm.aerial(2000.0, view, d, &sun);
            for c in 0..3 {
                assert!(a.transmittance[c] < last.transmittance[c]);
                assert!(a.inscatter[c] > last.inscatter[c]);
            }
            // Blue is scattered more than red.
            assert!(a.transmittance[2] < a.transmittance[0]);
            last = a;
        }
        // Horizontal rays use the limit form and agree with a nearly horizontal ray.
        let flat = atm.aerial(0.0, [1.0, 0.0, 0.0], 10_000.0, &sun);
        let tilt = atm.aerial(0.0, [1.0, 0.0, 1e-9], 10_000.0, &sun);
        for c in 0..3 {
            assert!((flat.transmittance[c] - tilt.transmittance[c]).abs() < 1e-6);
        }
        // Higher cameras see clearer air.
        let up = atm.aerial(4_000.0, view, 20_000.0, &sun);
        let down = atm.aerial(0.0, view, 20_000.0, &sun);
        assert!(up.transmittance[2] > down.transmittance[2]);
        // The sun's transmittance falls at a low sun and is zero below the horizon.
        let t_high = atm.sun_transmittance(0.0, 60.0);
        let t_low = atm.sun_transmittance(0.0, 3.0);
        assert!(t_low[2] < t_high[2] && t_low[0] > 0.0);
        assert_eq!(atm.sun_transmittance(0.0, -10.0), [0.0; 3]);
    }

    #[test]
    fn table_bits_equal_for_every_thread_count() {
        let atm = Atmosphere::default();
        let sun = SunDir::new(300.0, 15.0);
        let base = SkyTable::new(sun, &atm);
        for t in [2, 4] {
            let pool = terrane_core::eval::threads::EvalPool::new("terrane-eval", t, 0).unwrap();
            let other = pool.install(|| SkyTable::new(sun, &atm));
            assert!(
                base.data
                    .iter()
                    .zip(&other.data)
                    .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits))
            );
        }
    }

    #[test]
    fn sky_radiance_direct() {
        let atm = Atmosphere::default();
        let sun = SunDir::new(0.0, 30.0);
        let up = atm.sky_radiance([0.0, 0.0, 1.0], &sun);
        assert!(up.iter().all(|v| v.is_finite() && *v > 0.0));
        // Below the horizon the ground blocks the view.
        assert_eq!(
            atm.sky_radiance(SunDir::new(0.0, -10.0).vector(), &sun),
            [0.0; 3]
        );
        // The table entry is the same integral.
        let t = SkyTable::new(sun, &atm);
        let e = t.get(0, SKY_EL - 1).unwrap();
        for c in 0..3 {
            assert!((e[c] as f64 - up[c]).abs() <= 1e-6 * up[c]);
        }
    }
}
