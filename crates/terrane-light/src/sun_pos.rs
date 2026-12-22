//! Sun position from latitude, day of the year and local solar time (plan 2.6).
//!
//! Owner: L1.
//!
//! Conventions used by every light kernel: x points east, y north, z up. Azimuth is a compass
//! bearing in degrees (0 north, 90 east, 180 south, 270 west) of the direction **towards** the
//! sun; elevation is degrees above the horizontal. The declination uses Cooper's formula
//! `23.44 * sin(360 * (284 + n) / 365)` and the hour angle is `15 * (t - 12)` degrees for local
//! solar time `t`; accurate to about a degree, which is enough for terrain lighting.

use terrane_core::ops::fmath;

/// A sun direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunDir {
    /// Compass bearing towards the sun, degrees (0 north, 90 east).
    pub azimuth_deg: f64,
    /// Degrees above the horizontal (negative below it).
    pub elevation_deg: f64,
}

impl SunDir {
    /// A sun direction; the azimuth is wrapped into 0 ... 360 and the elevation clamped to
    /// -90 ... 90.
    pub fn new(azimuth_deg: f64, elevation_deg: f64) -> Self {
        SunDir {
            azimuth_deg: azimuth_deg.rem_euclid(360.0),
            elevation_deg: elevation_deg.clamp(-90.0, 90.0),
        }
    }

    /// Unit vector towards the sun (x east, y north, z up).
    pub fn vector(&self) -> [f64; 3] {
        let (sa, ca) = fmath::sin_cos64(fmath::to_radians64(self.azimuth_deg));
        let (se, ce) = fmath::sin_cos64(fmath::to_radians64(self.elevation_deg));
        [sa * ce, ca * ce, se]
    }

    /// The horizontal unit vector towards the sun (x east, y north).
    pub fn horizontal(&self) -> [f64; 2] {
        let (sa, ca) = fmath::sin_cos64(fmath::to_radians64(self.azimuth_deg));
        [sa, ca]
    }
}

/// Tilt of the Earth's axis in degrees: the largest declination (Cooper 1969).
const AXIAL_TILT_DEG: f64 = 23.44;
/// Day offset of Cooper's formula (Cooper 1969): the declination is 0 near day 81 (equinox).
const COOPER_DAY_OFFSET: f64 = 284.0;
/// Days per year of Cooper's formula.
const DAYS_PER_YEAR: f64 = 365.0;
/// Hour angle per hour of solar time, degrees (360 / 24).
const DEG_PER_HOUR: f64 = 15.0;
/// Below this size (both components) the horizontal direction to the sun is undefined (sun at
/// the zenith or nadir); the azimuth is then 0.
const ZENITH_EPS: f64 = 1e-15;

/// Solar declination in degrees for day `n` of the year (1 = 1 January), by Cooper's formula
/// (P. I. Cooper, Solar Energy 12, 1969).
pub fn declination_deg(day_of_year: f64) -> f64 {
    AXIAL_TILT_DEG
        * fmath::sin64(fmath::to_radians64(
            360.0 * (COOPER_DAY_OFFSET + day_of_year) / DAYS_PER_YEAR,
        ))
}

/// The sun's direction at `latitude_deg` (north positive), day `day_of_year` (1 ... 365) and local
/// solar time `solar_hour` (0 ... 24, 12 = solar noon). Inputs out of range are clamped
/// (latitude) or wrapped (hour).
pub fn sun_position(latitude_deg: f64, day_of_year: f64, solar_hour: f64) -> SunDir {
    let lat = fmath::to_radians64(latitude_deg.clamp(-90.0, 90.0));
    let dec = fmath::to_radians64(declination_deg(day_of_year));
    let ha = fmath::to_radians64(DEG_PER_HOUR * (solar_hour.rem_euclid(24.0) - 12.0));
    let (sl, cl) = fmath::sin_cos64(lat);
    let (sd, cd) = fmath::sin_cos64(dec);
    let (sh, ch) = fmath::sin_cos64(ha);
    let sin_el = (sl * sd + cl * cd * ch).clamp(-1.0, 1.0);
    let el = fmath::asin64(sin_el);
    // Bearing from north, clockwise: atan2(east, north) of the direction towards the sun.
    let east = -cd * sh;
    let north = cl * sd - sl * cd * ch;
    let az = if east.abs() < ZENITH_EPS && north.abs() < ZENITH_EPS {
        0.0
    } else {
        fmath::atan2_64(east, north).to_degrees()
    };
    SunDir::new(az, el.to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn equinox_noon_and_sunrise() {
        // Day 80 is about the March equinox.
        assert!(declination_deg(80.0).abs() < 1.0);
        let s = sun_position(45.0, 80.0, 12.0);
        assert!(close(s.elevation_deg, 45.0, 1.0), "{s:?}");
        assert!(close(s.azimuth_deg, 180.0, 1e-6), "{s:?}");
        let s = sun_position(-30.0, 80.0, 12.0);
        assert!(close(s.elevation_deg, 60.0, 1.0));
        assert!(close(s.azimuth_deg, 0.0, 1e-6) || close(s.azimuth_deg, 360.0, 1e-6));
        let r = sun_position(45.0, 80.0, 6.0);
        assert!(close(r.elevation_deg, 0.0, 1.0), "{r:?}");
        assert!(close(r.azimuth_deg, 90.0, 1.5), "{r:?}");
        let e = sun_position(45.0, 80.0, 18.0);
        assert!(close(e.azimuth_deg, 270.0, 1.5), "{e:?}");
        let n = sun_position(45.0, 80.0, 0.0);
        assert!(n.elevation_deg < -40.0);
    }

    #[test]
    fn solstices() {
        assert!(close(declination_deg(172.0), 23.44, 0.1));
        assert!(close(declination_deg(355.0), -23.44, 0.1));
        let s = sun_position(23.44, 172.0, 12.0);
        assert!(s.elevation_deg > 89.5, "{s:?}");
        let w = sun_position(60.0, 355.0, 12.0);
        assert!(close(w.elevation_deg, 90.0 - 60.0 - 23.44, 0.2), "{w:?}");
        // Polar day: the sun stays up at midnight.
        assert!(sun_position(80.0, 172.0, 0.0).elevation_deg > 0.0);
    }

    #[test]
    fn sun_dir_vectors() {
        let s = SunDir::new(-90.0, 0.0);
        assert_eq!(s.azimuth_deg, 270.0);
        let v = s.vector();
        assert!(close(v[0], -1.0, 1e-12) && close(v[1], 0.0, 1e-12) && close(v[2], 0.0, 1e-12));
        let z = SunDir::new(10.0, 120.0);
        assert_eq!(z.elevation_deg, 90.0);
        assert!(close(z.vector()[2], 1.0, 1e-12));
        let h = SunDir::new(90.0, 30.0).horizontal();
        assert!(close(h[0], 1.0, 1e-12) && close(h[1], 0.0, 1e-12));
    }
}
