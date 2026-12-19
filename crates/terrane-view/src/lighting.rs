//! Sun, hemisphere sky light, the sky table and light maps for the viewport (plan 2.7).
//!
//! Owner: V1.
//!
//! The viewport lights the terrain with a sun and a hemisphere: the sun's irradiance is the
//! atmosphere's transmittance at a reference altitude (terrane-light's [`Atmosphere`]), the sky
//! irradiance on a horizontal surface is the cosine-weighted integral of the 64 x 32 sky table
//! ([`SkyTable`], single scattering) over the hemisphere, and the ground bounce is that light
//! reflected by a grey ground. Shadows and occlusion come from the `lit` and `ao` light maps that
//! the viewport panel computes asynchronously on the CPU (terrane-light's sun sweep and horizon
//! scan as jobs of the evaluation pool, capped at 2K); this module converts them to 8-bit
//! textures.
//!
//! Units: radiance and irradiance are relative to a sun irradiance of 1 above the atmosphere (the
//! sky table's convention); the renderer applies `exposure` and a tone curve.
//!
//! Building a [`SkyLighting`] costs a few milliseconds (the sky table); compute it off the UI
//! thread when the sun moves and hand it to the renderer.

use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::region::{DRect, Region};
use terrane_light::sky::{Atmosphere, SKY_AZ, SKY_EL, SkyTable};
use terrane_light::sun_pos::SunDir;

/// Largest light-map side on the GPU (plan 2.7: light maps capped at 2K).
pub const LIGHT_MAP_CAP: u32 = 2048;
/// Altitude at which the sun's transmittance is taken (metres).
pub const SUN_REF_ALTITUDE_M: f64 = 500.0;
/// Ground albedo of the bounce light.
pub const GROUND_ALBEDO: f64 = 0.2;

/// The light of one sun position: what the terrain shader and the sky pass need.
#[derive(Clone, Debug)]
pub struct SkyLighting {
    pub sun: SunDir,
    pub atmosphere: Atmosphere,
    /// Unit vector towards the sun.
    pub sun_dir: [f32; 3],
    /// Sun irradiance on a surface facing the sun, after the atmosphere (RGB).
    pub sun_irradiance: [f32; 3],
    /// Sky irradiance on a horizontal surface (RGB).
    pub sky_irradiance: [f32; 3],
    /// Light bounced by the ground onto a downward-facing surface (RGB).
    pub ground_irradiance: [f32; 3],
    /// The sky table as RGBA32F texels, 64 (azimuth from the sun) x 32 (elevation), rows of
    /// elevation 0 ... 90 degrees.
    pub sky_texels: Vec<[f32; 4]>,
}

impl SkyLighting {
    /// Builds the light of `sun` in `atmosphere` (sky table through `ops::par`).
    pub fn new(sun: SunDir, atmosphere: Atmosphere) -> Self {
        let table = SkyTable::new(sun, &atmosphere);
        let t = atmosphere.sun_transmittance(SUN_REF_ALTITUDE_M, sun.elevation_deg);
        let v = sun.vector();
        let mut sky_texels = Vec::with_capacity(SKY_AZ * SKY_EL);
        for j in 0..SKY_EL {
            for i in 0..SKY_AZ {
                let c = table.get(i, j).unwrap_or([0.0; 3]);
                sky_texels.push([c[0], c[1], c[2], 1.0]);
            }
        }
        let sky = sky_irradiance(&table);
        let s_el = (sun.elevation_deg.to_radians().sin()).max(0.0);
        let mut ground = [0.0f32; 3];
        for c in 0..3 {
            // Light arriving on the ground (sun + sky), reflected diffusely.
            ground[c] = (GROUND_ALBEDO * (t[c] * s_el + f64::from(sky[c]))) as f32;
        }
        SkyLighting {
            sun,
            atmosphere,
            sun_dir: [v[0] as f32, v[1] as f32, v[2] as f32],
            sun_irradiance: [t[0] as f32, t[1] as f32, t[2] as f32],
            sky_irradiance: sky,
            ground_irradiance: ground,
            sky_texels,
        }
    }
}

impl Default for SkyLighting {
    /// Sun from the south-west at 35 degrees in the default atmosphere.
    fn default() -> Self {
        SkyLighting::new(SunDir::new(225.0, 35.0), Atmosphere::default())
    }
}

/// Cosine-weighted integral of the table over the upper hemisphere (irradiance on a horizontal
/// surface), by the midpoint rule on the table's own lattice (bilinear look-ups).
pub fn sky_irradiance(table: &SkyTable) -> [f32; 3] {
    const NA: usize = 64;
    const NE: usize = 32;
    let mut acc = [0.0f64; 3];
    let da = std::f64::consts::TAU / NA as f64;
    let de = std::f64::consts::FRAC_PI_2 / NE as f64;
    for j in 0..NE {
        let el = (j as f64 + 0.5) * de;
        // dOmega = cos(el) d(el) d(az); the cosine to the zenith is sin(el).
        let w = el.cos() * el.sin() * de * da;
        for i in 0..NA {
            let az = (i as f64 + 0.5) * da;
            let v = [az.sin() * el.cos(), az.cos() * el.cos(), el.sin()];
            let l = table.radiance(v);
            for c in 0..3 {
                acc[c] += f64::from(l[c]) * w;
            }
        }
    }
    [acc[0] as f32, acc[1] as f32, acc[2] as f32]
}

/// A light map ready for upload: an 8-bit single-channel image over a world rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct LightMap {
    /// World rectangle of the image (pixel edges).
    pub rect: DRect,
    pub w: u32,
    pub h: u32,
    /// Row-major texels, row 0 south (the field's order), 0 ... 255 for 0 ... 1.
    pub texels: Vec<u8>,
}

impl LightMap {
    /// Converts channel 0 of `f` (values 0 ... 1; non-finite values read as 1) into a light map
    /// of at most `cap` pixels per side (box-filtered when larger).
    pub fn from_field(f: &Field, cap: u32) -> Option<LightMap> {
        if f.region.is_empty() {
            return None;
        }
        let cap = cap.max(1);
        let src = if f.region.w > cap || f.region.h > cap {
            let k = f.region.w.max(f.region.h).div_ceil(cap);
            let r = Region {
                origin: f.region.origin,
                px: f.region.px * f64::from(k),
                w: f.region.w.div_ceil(k),
                h: f.region.h.div_ceil(k),
            };
            let mut single = Field::new(FieldKind::Mask, f.region);
            let ch = f.channels as usize;
            for (d, s) in single.data_mut().iter_mut().zip(f.data().chunks(ch)) {
                *d = s[0];
            }
            resample(&single, r, Filter::Area)
        } else {
            f.clone()
        };
        let ch = src.channels as usize;
        let texels = src
            .data()
            .chunks(ch)
            .map(|c| {
                let v = if c[0].is_finite() { c[0] } else { 1.0 };
                (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            })
            .collect();
        Some(LightMap {
            rect: src.region.rect(),
            w: src.region.w,
            h: src.region.h,
            texels,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_and_sky_are_plausible() {
        let high = SkyLighting::new(SunDir::new(180.0, 60.0), Atmosphere::default());
        let low = SkyLighting::new(SunDir::new(180.0, 5.0), Atmosphere::default());
        // A low sun is redder and weaker.
        assert!(low.sun_irradiance[2] < high.sun_irradiance[2]);
        assert!(
            low.sun_irradiance[2] / low.sun_irradiance[0]
                < high.sun_irradiance[2] / high.sun_irradiance[0]
        );
        // The sky is blue: more blue than red irradiance.
        assert!(high.sky_irradiance[2] > high.sky_irradiance[0]);
        assert!(
            high.sky_irradiance
                .iter()
                .all(|v| v.is_finite() && *v > 0.0)
        );
        assert!(high.ground_irradiance.iter().all(|v| *v > 0.0));
        assert_eq!(high.sky_texels.len(), SKY_AZ * SKY_EL);
        let d = high.sun_dir;
        assert!(((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]) - 1.0).abs() < 1e-6);
        assert!(d[1] < 0.0, "sun in the south");
    }

    #[test]
    fn irradiance_of_a_uniform_sky_is_pi_times_radiance() {
        // Check the quadrature weights: integral of cos over the hemisphere is pi.
        let mut acc = 0.0;
        let (na, ne) = (64usize, 32usize);
        let da = std::f64::consts::TAU / na as f64;
        let de = std::f64::consts::FRAC_PI_2 / ne as f64;
        for j in 0..ne {
            let el = (j as f64 + 0.5) * de;
            acc += el.cos() * el.sin() * de * da * na as f64;
        }
        assert!((acc - std::f64::consts::PI).abs() < 3e-3);
        let sky = SkyLighting::default();
        assert!(sky_irradiance(&SkyTable::new(sky.sun, &sky.atmosphere))[2] > 0.0);
    }

    #[test]
    fn light_maps_are_capped_and_quantised() {
        let f = Field::from_fn(
            FieldKind::Mask,
            Region::on_grid(1.0, 0, 0, 100, 50),
            |x, _, _| if x < 50 { 0.0 } else { 1.0 },
        );
        let m = LightMap::from_field(&f, 2048).expect("map");
        assert_eq!((m.w, m.h), (100, 50));
        assert_eq!(m.texels[0], 0);
        assert_eq!(m.texels[99], 255);
        assert_eq!(m.rect.max.x, 100.0);
        let c = LightMap::from_field(&f, 25).expect("map");
        assert_eq!((c.w, c.h), (25, 13));
        assert_eq!(c.rect.min.x, 0.0);
        assert!(c.rect.max.x >= 100.0);
        let mut nan = f.clone();
        nan.data_mut()[0] = f32::NAN;
        assert_eq!(
            LightMap::from_field(&nan, 2048).expect("map").texels[0],
            255
        );
    }
}
