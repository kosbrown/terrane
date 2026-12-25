//! Travelling lows and highs (Tempestarium `newSystem`, `bornSystem`, `seedSystems`,
//! `synStep`, `steer`, `synNeed`).
//!
//! Each system is a round pressure anomaly `p'(r) = A exp(-(r/R)^2)` (A < 0 a low, A > 0 a
//! high). It is born, grows, weakens and goes away in 4 to 9 model days (`k = sin`), and the
//! wind at 700 hPa steers it. Depth and size come from the real pressure variability of the
//! latitude and season (ERA5). They live in a box larger than the map, so they come in and go
//! out smoothly; a system that leaves the box on one side comes in on the other side.

use terrane_core::ops::fmath;

use super::rows::coriolis_effective;
use crate::Wind;
use crate::constants::{AIR_DENSITY, EARTH_ROTATION, RAD, STEP_S, SYSTEM_DENSITY_KM2, tuning};
use crate::era5::{Era5, Var};
use crate::geometry::Geometry;
use crate::rng::Mulberry32;
use crate::util::js_round;

/// The box of the systems reaches this far past the map edge, m (`mg`).
const BOX_MARGIN_M: f64 = 2.4 * 1_200_000.0;
/// Smallest and largest mean radius of the systems, km (`synSize`).
const MIN_SIZE_KM: f64 = 500.0;
const MAX_SIZE_KM: f64 = 1000.0;
/// Mean radius at which [`SYSTEM_DENSITY_KM2`] holds, km.
const REFERENCE_SIZE_KM: f64 = 850.0;
/// Least number of systems in the box.
const MIN_SYSTEMS: f64 = 4.0;
/// Model steps in one model day.
const STEPS_PER_DAY: u32 = 48;
/// Candidate places tried for a new system; the one farthest from the others wins.
const BIRTH_TRIES: usize = 6;
/// New systems born in one step at most.
const BIRTHS_PER_STEP: usize = 3;

/// One low or high.
#[derive(Clone, Debug)]
pub(crate) struct System {
    /// Serial number (to count each storm once).
    pub id: u64,
    /// Wind weakening near the equator (`wk`).
    pub wind_factor: f64,
    /// Centre in fractional cells.
    pub x: f64,
    pub y: f64,
    /// A low (true) or a high.
    pub low: bool,
    /// Radius, m (`R`).
    pub radius_m: f64,
    /// Depth at full strength, hPa (`A`).
    pub amplitude: f64,
    /// Age and life in steps.
    pub age: u32,
    pub life: u32,
    /// Strength now, 0-1 (`k`).
    pub strength: f64,
    /// Pressure variability where it was born (`ps0`) and that latitude (`la0`).
    birth_spread: f64,
    birth_lat: f64,
    /// Depth at birth (`A0`; 0 until the first daily rescale).
    birth_amplitude: f64,
}

impl System {
    /// Depth now, hPa (`A * k`).
    pub(crate) fn depth(&self) -> f64 {
        self.amplitude * self.strength
    }

    fn update_strength(&mut self) {
        let phase = (f64::from(self.age) / f64::from(self.life)).min(1.0);
        self.strength = fmath::sin64(std::f64::consts::PI * phase);
    }
}

/// All lows and highs and their random numbers.
pub(crate) struct Systems {
    pub list: Vec<System>,
    /// The box: west, north, east, south edge in cells.
    bounds: [f64; 4],
    area_km2: f64,
    target: usize,
    /// Mean radius, km (`SYN.Rm`).
    mean_size_km: f64,
    rng: Mulberry32,
    next_id: u64,
}

/// What the systems need to know about the model at one moment.
pub(crate) struct SystemContext<'a> {
    pub geo: &'a Geometry,
    pub day: f64,
    pub wind: Wind,
    /// Strength of the prevailing wind (`westK`).
    pub prevailing: f64,
    /// Speed of the mean prevailing wind of the map, m/s (`bg.spd`).
    pub background_speed: f64,
}

impl Systems {
    pub(crate) fn new(geo: &Geometry, seed: u32) -> Self {
        let margin = BOX_MARGIN_M / geo.cell_m;
        let n = geo.n as f64;
        let cell_km2 = (geo.cell_m / 1000.0) * (geo.cell_m / 1000.0);
        Systems {
            list: Vec::new(),
            bounds: [-margin, -margin, n + margin, n + margin],
            area_km2: (n + 2.0 * margin) * (n + 2.0 * margin) * cell_km2,
            target: 8,
            mean_size_km: REFERENCE_SIZE_KM,
            rng: Mulberry32::new(seed),
            next_id: 0,
        }
    }

    /// A new set of systems at random ages (`seedSystems`).
    pub(crate) fn seed(&mut self, ctx: &SystemContext) {
        self.list.clear();
        self.update_target(ctx);
        for _ in 0..self.target {
            let mut s = self.born(ctx);
            s.age = (f64::from(s.life) * self.rng.next_unit()).floor() as u32;
            s.update_strength();
            self.list.push(s);
        }
    }

    /// One step: daily rescale, movement, ageing, deaths and births (`synStep`).
    pub(crate) fn step(&mut self, ctx: &SystemContext, t: u32) {
        let era5 = Era5::get();
        if t.is_multiple_of(STEPS_PER_DAY) {
            self.update_target(ctx);
            for s in self.list.iter_mut().filter(|s| s.birth_spread > 0.0) {
                if s.birth_amplitude == 0.0 {
                    s.birth_amplitude = s.amplitude;
                }
                let spread = era5.at(Var::PressureSpread, s.birth_lat, ctx.day);
                s.amplitude = s.birth_amplitude * spread / s.birth_spread;
            }
        }
        let [x0, y0, x1, y1] = self.bounds;
        let (w, h) = (x1 - x0, y1 - y0);
        for s in &mut self.list {
            let [vx, vy] = steer(ctx, ctx.geo.lat_of(s.y));
            s.x += vx;
            s.y += vy;
            s.age += 1;
            s.update_strength();
            if s.x < x0 {
                s.x += w;
            } else if s.x >= x1 {
                s.x -= w;
            }
            if s.y < y0 {
                s.y += h;
            } else if s.y >= y1 {
                s.y -= h;
            }
        }
        self.list.retain(|s| s.age < s.life);
        let mut births = 0;
        while self.list.len() < self.target && births < BIRTHS_PER_STEP {
            births += 1;
            let s = self.born(ctx);
            self.list.push(s);
        }
    }

    /// Number and mean size of the systems follow the date (`synTarget`).
    fn update_target(&mut self, ctx: &SystemContext) {
        let size = size_need(ctx.geo.centre_lat, ctx.day).clamp(MIN_SIZE_KM, MAX_SIZE_KM);
        self.mean_size_km = size;
        let scale = size / REFERENCE_SIZE_KM;
        self.target = js_round(self.area_km2 / (SYSTEM_DENSITY_KM2 * (scale * scale)))
            .max(MIN_SYSTEMS) as usize;
    }

    /// A new system far from the others; next to a low there is usually a high (`bornSystem`).
    fn born(&mut self, ctx: &SystemContext) -> System {
        let [x0, y0, x1, y1] = self.bounds;
        let mut best = [0.0, 0.0];
        let mut best_distance = -1.0;
        for _ in 0..BIRTH_TRIES {
            let x = x0 + self.rng.next_unit() * (x1 - x0);
            let y = y0 + self.rng.next_unit() * (y1 - y0);
            let nearest = self
                .list
                .iter()
                .fold(1e9f64, |m, s| m.min(fmath::hypot64(s.x - x, s.y - y)));
            if nearest > best_distance {
                best_distance = nearest;
                best = [x, y];
            }
        }
        let mut near: Option<&System> = None;
        let mut near_distance = 1e9;
        for s in &self.list {
            let d = fmath::hypot64(s.x - best[0], s.y - best[1]);
            if d < near_distance {
                near_distance = d;
                near = Some(s);
            }
        }
        let low = match near {
            Some(s) => !s.low,
            None => self.rng.next_unit() < 0.5,
        };
        self.create(ctx, best[0], best[1], low)
    }

    /// A deeper system is also a larger one (`newSystem`).
    fn create(&mut self, ctx: &SystemContext, x: f64, y: f64, low: bool) -> System {
        let era5 = Era5::get();
        let lat = ctx.geo.lat_of(y);
        let spread = era5.at(Var::PressureSpread, lat, ctx.day);
        let mean_radius_m = self.mean_size_km * 1000.0;
        let u = self.rng.next_unit();
        let wind_factor = (self.mean_size_km / size_need(lat, ctx.day)).min(1.0);
        let radius_m = (if low { 0.6 + 0.55 * u } else { 0.85 + 0.55 * u })
            * self.uniform(0.85, 1.15)
            * mean_radius_m;
        let shape = if low { -(1.0 + 1.4 * u) } else { 0.7 + 0.7 * u };
        let amplitude = shape
            * self.uniform(0.85, 1.15)
            * spread
            * tuning::SYSTEM_DEPTH
            * ctx.prevailing.sqrt();
        let life = js_round(self.uniform(4.0, 9.0) * f64::from(STEPS_PER_DAY)) as u32;
        self.next_id += 1;
        System {
            id: self.next_id,
            wind_factor,
            x,
            y,
            low,
            radius_m,
            amplitude,
            age: 0,
            life,
            strength: 0.0,
            birth_spread: spread,
            birth_lat: lat,
            birth_amplitude: 0.0,
        }
    }

    fn uniform(&mut self, a: f64, b: f64) -> f64 {
        a + self.rng.next_unit() * (b - a)
    }
}

/// Movement of a system at latitude `lat`, cells per step (`steer`).
fn steer(ctx: &SystemContext, lat: f64) -> [f64; 2] {
    let era5 = Era5::get();
    let (mut u, mut v) = match ctx.wind {
        Wind::Auto => (
            0.75 * era5.at(Var::SteeringEast, lat, ctx.day),
            -0.75 * era5.at(Var::SteeringNorth, lat, ctx.day),
        ),
        Wind::From { degrees } => {
            let turn = if lat < 0.0 { -25.0 } else { 25.0 };
            let to = (degrees + turn + 180.0) * RAD;
            let speed = (1.4 * ctx.background_speed).max(6.0);
            (fmath::sin64(to) * speed, -fmath::cos64(to) * speed)
        }
    };
    let s = fmath::hypot64(u, v);
    if s < 0.3 {
        u = if lat.abs() < 28.0 { -2.5 } else { 2.5 };
        v = 0.0;
    } else if s < 2.5 {
        u *= 2.5 / s;
        v *= 2.5 / s;
    }
    [u * STEP_S / ctx.geo.cell_m, v * STEP_S / ctx.geo.cell_m]
}

/// Mean size of the systems, km, from the ERA5 tables (`synNeed`). In geostrophic balance the
/// wind variability is the pressure variability / (air density x Coriolis x size).
pub(crate) fn size_need(lat: f64, day: f64) -> f64 {
    let era5 = Era5::get();
    let g = |v: Var| era5.at(v, lat, day);
    let sq = |v: f64| v * v;
    let variance = sq(g(Var::SeaWindSpeed)) + sq(g(Var::WindSpread))
        - sq(g(Var::SeaWindEast))
        - sq(g(Var::SeaWindNorth));
    let wind_spread = (variance / 2.0).max(1.0).sqrt();
    let f8 = 2.0 * EARTH_ROTATION * fmath::sin64(8.0 * RAD);
    let coriolis = coriolis_effective(lat).abs().max(f8);
    g(Var::PressureSpread) * 100.0
        / (AIR_DENSITY * coriolis * wind_spread / tuning::SIZE_WIND)
        / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(geo: &Geometry) -> SystemContext<'_> {
        SystemContext {
            geo,
            day: 20.0,
            wind: Wind::Auto,
            prevailing: 1.0,
            background_speed: 5.0,
        }
    }

    #[test]
    fn seeded_systems_fill_the_target_and_repeat_for_a_seed() {
        let geo = Geometry::new(200, 1560.0, 42.0).unwrap();
        let mut a = Systems::new(&geo, 7);
        let mut b = Systems::new(&geo, 7);
        a.seed(&ctx(&geo));
        b.seed(&ctx(&geo));
        assert!(a.list.len() >= 4);
        assert_eq!(a.list.len(), a.target);
        for (p, q) in a.list.iter().zip(&b.list) {
            assert_eq!((p.x, p.y, p.amplitude), (q.x, q.y, q.amplitude));
        }
    }

    #[test]
    fn westerlies_carry_systems_east_at_mid_latitudes() {
        let geo = Geometry::new(200, 1560.0, 45.0).unwrap();
        let [vx, _] = steer(&ctx(&geo), 45.0);
        assert!(vx > 0.0);
    }

    #[test]
    fn systems_age_and_die() {
        let geo = Geometry::new(200, 1560.0, 42.0).unwrap();
        let mut s = Systems::new(&geo, 3);
        s.seed(&ctx(&geo));
        let first = s.list[0].id;
        for t in 1..=600 {
            s.step(&ctx(&geo), t);
        }
        assert!(s.list.iter().all(|x| x.id != first && x.age < x.life));
    }

    #[test]
    fn lows_have_negative_depth() {
        let geo = Geometry::new(200, 1560.0, 42.0).unwrap();
        let mut s = Systems::new(&geo, 11);
        s.seed(&ctx(&geo));
        assert!(s.list.iter().all(|x| (x.amplitude < 0.0) == x.low));
    }
}
