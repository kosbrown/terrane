//! Fields that the world fixes once (Tempestarium `initStatic`): slopes, coast direction, the
//! distance from the open sea and the continentality, ground roughness and the open faces of
//! the wind solver.

use std::f64::consts::LN_10;

use terrane_core::ops::fmath;

use crate::geometry::Geometry;
use crate::grid::blur;
use crate::world::{Surface, World};

/// Distance over which open water counts as the sea for the sea climate, m (`initStatic`).
const OPEN_SEA_RADIUS_M: f64 = 60000.0;
/// Coastal land in the tables lies about 140 km from the sea (`CONT`).
const COAST_DISTANCE_KM: f64 = 140.0;
/// Height at which the air has room for the wind only at 8 % (`PHA`), m.
const AIR_ROOM_HEIGHT_M: f64 = 2200.0;
/// Diagonal step of the distance transform (`initStatic`).
const DIAGONAL: f64 = 1.414;

/// The fixed fields of a world.
pub(crate) struct Statics {
    /// Height of the ground, m (`E`).
    pub elevation: Vec<f32>,
    /// Surface masks (`LAND`, `LAKE`, `OCN`).
    pub land: Vec<bool>,
    pub lake: Vec<bool>,
    pub ocean: Vec<bool>,
    /// Plant cover (`VEG`).
    pub vegetation: Vec<f32>,
    /// Slope of the ground, m/m, east (`GX`) and south (`GY`).
    pub slope_x: Vec<f32>,
    pub slope_y: Vec<f32>,
    /// Gradient of the smoothed land share: points inland (`CNX`, `CNY`).
    pub coast_x: Vec<f32>,
    pub coast_y: Vec<f32>,
    /// Slope towards the equator (`ASS`) and towards the morning sun (`ASE`).
    pub sun_slope: Vec<f32>,
    pub morning_slope: Vec<f32>,
    /// Room for the wind above the ground, 0.08-1 (`PHA`).
    pub air_room: Vec<f32>,
    /// Ground roughness (`RGH`).
    pub roughness: Vec<f32>,
    /// Continentality, -0.35 (coast) to 1.1 (deep interior) (`CONT`).
    pub continentality: Vec<f32>,
    /// Distance from the open sea, km (`CDIST`).
    pub sea_distance_km: Vec<f32>,
    /// Shelf weight: 1 in shallow sea, 0 in deep sea (`SHELF`).
    pub shelf: Vec<f32>,
    /// Open width of the east (`AXA`) and south (`AYA`) faces of each cell for the wind solver.
    pub face_x: Vec<f32>,
    pub face_y: Vec<f32>,
}

impl Statics {
    pub(crate) fn new(world: &World, geo: &Geometry) -> Self {
        let n = geo.n;
        let cells = n * n;
        let is = |s: Surface| -> Vec<bool> { world.surface.iter().map(|&v| v == s).collect() };
        let zeros = || vec![0.0f32; cells];
        let mut s = Statics {
            elevation: world.elevation_m.clone(),
            land: is(Surface::Land),
            lake: is(Surface::Lake),
            ocean: is(Surface::Sea),
            vegetation: world.vegetation.clone(),
            slope_x: zeros(),
            slope_y: zeros(),
            coast_x: zeros(),
            coast_y: zeros(),
            sun_slope: zeros(),
            morning_slope: zeros(),
            air_room: zeros(),
            roughness: zeros(),
            continentality: zeros(),
            sea_distance_km: zeros(),
            shelf: zeros(),
            face_x: zeros(),
            face_y: zeros(),
        };
        s.slopes_and_coast(world, geo);
        s.sea_distance(world, geo);
        s.faces(n);
        s
    }

    /// Slopes, coast direction, sun-facing slopes, room for the wind and roughness.
    fn slopes_and_coast(&mut self, world: &World, geo: &Geometry) {
        let n = geo.n;
        let mut land_share: Vec<f32> = self
            .ocean
            .iter()
            .map(|&o| if o { 0.0 } else { 1.0 })
            .collect();
        let (mut s1, mut s2) = (vec![0.0; n * n], vec![0.0; n * n]);
        blur(&mut land_share, n, geo.radius(2), &mut s1, &mut s2);
        let k = geo.grid_scale();
        let e = |i: usize| f64::from(self.elevation[i]);
        for y in 0..n {
            for x in 0..n {
                let i = y * n + x;
                let (xp, xm) = (y * n + (x + 1).min(n - 1), y * n + x.saturating_sub(1));
                let (yp, ym) = ((y + 1).min(n - 1) * n + x, y.saturating_sub(1) * n + x);
                self.slope_x[i] = ((e(xp) - e(xm)) / (2.0 * geo.cell_m)) as f32;
                self.slope_y[i] = ((e(yp) - e(ym)) / (2.0 * geo.cell_m)) as f32;
                let share = |j: usize| f64::from(land_share[j]);
                self.coast_x[i] = ((share(xp) - share(xm)) / 2.0 * k) as f32;
                self.coast_y[i] = ((share(yp) - share(ym)) / 2.0 * k) as f32;
                let towards_equator = if geo.lat_of(y as f64) < 0.0 {
                    1.0
                } else {
                    -1.0
                };
                self.sun_slope[i] =
                    (towards_equator * f64::from(self.slope_y[i]) * 8.0).clamp(-0.5, 0.5) as f32;
                self.morning_slope[i] = (-f64::from(self.slope_x[i]) * 8.0).clamp(-0.5, 0.5) as f32;
                self.air_room[i] = (1.0 - e(i) / AIR_ROOM_HEIGHT_M).clamp(0.08, 1.0) as f32;
                self.roughness[i] = if self.ocean[i] || self.lake[i] {
                    1.0
                } else {
                    (1.0 - 0.2 * f64::from(self.vegetation[i]) + 0.33 * e(i) / world.peak_m) as f32
                };
            }
        }
    }

    /// Distance from the open sea (big water only: narrow straits do not make a sea climate;
    /// the sea outside the map counts too), continentality and the shelf.
    fn sea_distance(&mut self, world: &World, geo: &Geometry) {
        let n = geo.n;
        let mut open: Vec<f32> = self
            .ocean
            .iter()
            .map(|&o| if o { 1.0 } else { 0.0 })
            .collect();
        let (mut s1, mut s2) = (vec![0.0; n * n], vec![0.0; n * n]);
        let radius = (crate::util::js_round(OPEN_SEA_RADIUS_M / geo.cell_m) as usize).max(1);
        blur(&mut open, n, radius, &mut s1, &mut s2);
        let d = &mut self.sea_distance_km;
        let mut any = false;
        for i in 0..n * n {
            let big = self.ocean[i] && open[i] > 0.5;
            d[i] = if big { 0.0 } else { 1e9 };
            any |= big;
        }
        if !any {
            for i in (0..n * n).filter(|&i| self.ocean[i]) {
                d[i] = 0.0;
            }
        }
        chamfer_distance(d, n);
        for (i, distance) in d.iter_mut().enumerate() {
            *distance = (f64::from(*distance) * (geo.cell_m / 1000.0)) as f32;
            if self.ocean[i] {
                self.shelf[i] = (1.0 - f64::from(world.sea_depth[i]) / 0.6).clamp(0.0, 1.0) as f32;
            } else {
                let ratio = (f64::from(*distance) + 20.0).max(30.0) / COAST_DISTANCE_KM;
                self.continentality[i] = (fmath::ln64(ratio) / LN_10).clamp(-0.35, 1.1) as f32;
            }
        }
    }

    /// Open faces of the wind solver: the smaller room of the two cells of a face.
    fn faces(&mut self, n: usize) {
        for i in 0..n * n {
            let x = i % n;
            self.face_x[i] = if x < n - 1 {
                self.air_room[i].min(self.air_room[i + 1])
            } else {
                0.0
            };
            self.face_y[i] = if i + n < n * n {
                self.air_room[i].min(self.air_room[i + n])
            } else {
                0.0
            };
        }
    }
}

/// Two-pass chamfer distance in cells; the map edge counts as a source one cell out.
fn chamfer_distance(d: &mut [f32], n: usize) {
    let at = |d: &[f32], i: usize| f64::from(d[i]);
    for y in 0..n {
        for x in 0..n {
            let i = y * n + x;
            let mut v = at(d, i).min((x.min(y) + 1) as f64);
            if x > 0 {
                v = v.min(at(d, i - 1) + 1.0);
            }
            if y > 0 {
                v = v.min(at(d, i - n) + 1.0);
                if x > 0 {
                    v = v.min(at(d, i - n - 1) + DIAGONAL);
                }
                if x < n - 1 {
                    v = v.min(at(d, i - n + 1) + DIAGONAL);
                }
            }
            d[i] = v as f32;
        }
    }
    for y in (0..n).rev() {
        for x in (0..n).rev() {
            let i = y * n + x;
            let mut v = at(d, i).min(((n - 1 - x).min(n - 1 - y) + 1) as f64);
            if x < n - 1 {
                v = v.min(at(d, i + 1) + 1.0);
            }
            if y < n - 1 {
                v = v.min(at(d, i + n) + 1.0);
                if x < n - 1 {
                    v = v.min(at(d, i + n + 1) + DIAGONAL);
                }
                if x > 0 {
                    v = v.min(at(d, i + n - 1) + DIAGONAL);
                }
            }
            d[i] = v as f32;
        }
    }
}
