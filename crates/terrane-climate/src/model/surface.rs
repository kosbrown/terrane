//! Surface temperatures and the transport by the wind (Tempestarium `equilibrate` cell loop,
//! `teqLand`, `sstEq`, the first loop of `step`, `adv`).
//!
//! Land changes its temperature fast towards a target: the ERA5 air temperature of its latitude
//! between the coastal and the interior value, plus day and night, height (6.5 degC per km),
//! slope to the sun, snow and soil water. The sea follows the ERA5 sea temperature of its
//! latitude with a delay; shallow water follows the seasons more strongly; where the real sea
//! is frozen the cell gets sea ice; wind that pushes water away from a coast brings cold water
//! up. Lakes follow the land slowly.

use terrane_core::ops::fmath;

use super::Model;
use super::rows::sun;
use crate::bands::rows_mut;
use crate::constants::{FETCH_DEG_PER_MS, SEA_RELAXATION, tuning};
use crate::grid::{bilinear, blur};
use crate::vapour::saturation;

/// One field to move: source, target, step x and y (cells), and the inflow at the edges.
type AdvectionJob<'a> = (&'a [f32], &'a mut Vec<f32>, &'a [f32], &'a [f32], Inflow);

/// Cooling of the air with height, degC per km.
pub(crate) const LAPSE_C_PER_KM: f64 = 6.5;
/// Land follows its target at this rate per step, less where the soil is wet.
const LAND_RATE: f64 = 0.18;
/// Lakes follow the land at this rate per step.
const LAKE_RATE: f64 = 0.01;
/// Below this sea temperature the sea freezes, degC.
const SEA_FREEZE_C: f64 = -1.9;
/// The sea is never colder than this, degC.
const SEA_MIN_C: f64 = -2.6;
/// Cooling of the sea by upwelling, per unit of offshore wind and step.
const UPWELLING_COOLING: f64 = 0.0008;
/// Snow deeper than this (mm w.e.) counts as snow cover.
pub(crate) const SNOW_COVER_MM: f64 = 5.0;
/// Inflowing air holds at most this part of the saturation value.
const INFLOW_SATURATION: f64 = 0.92;
/// Blur radius of the transported water vapour (every second step), cells at grid 200.
const VAPOUR_BLUR: usize = 1;

/// What the transport brings in at the map edge (`adv` mode).
#[derive(Clone, Copy, PartialEq)]
enum Inflow {
    /// Nothing comes in (cloud).
    Nothing,
    /// Sea-air temperature of the latitude the air comes from.
    Temperature,
    /// Water vapour of that latitude.
    Vapour,
}

impl Model {
    /// The cell part of `equilibrate`: surfaces, air, air mass, water.
    pub(super) fn equilibrate_cells(&mut self) {
        let n = self.geo.n;
        for i in 0..n * n {
            let y = i / n;
            let (st, rows) = (&self.statics, &self.rows);
            if st.ocean[i] {
                self.fields.sst[i] = self.sea_target(i, false) as f32;
                self.fields.ice[i] = flag(f64::from(self.fields.sst[i]) < SEA_FREEZE_C);
            }
            let land_base = rows.land_base(y, st.continentality[i]);
            let tl = land_base - LAPSE_C_PER_KM * f64::from(st.elevation[i]) / 1000.0;
            if st.lake[i] {
                self.fields.sst[i] = (tl + 1.0).max(0.0) as f32;
            }
            let wet_ground = st.land[i] || st.lake[i];
            self.fields.snow[i] = if wet_ground {
                ((-tl - 0.5).max(0.0) * 12.0) as f32
            } else {
                0.0
            };
            self.fields.soil[i] = if st.land[i] { rows.soil_start[y] } else { 0.0 };
            self.fields.ts[i] = if st.land[i] {
                self.land_target(i, 0.0, 0.0) as f32
            } else {
                self.fields.sst[i]
            };
            let f = &mut self.fields;
            f.ta[i] = if !st.ocean[i] {
                f.ts[i]
            } else if f.ice[i] != 0.0 {
                rows.ice_air[y]
            } else {
                (f64::from(f.sst[i]) - f64::from(rows.sea_air_delta[y])) as f32
            };
            let sea_air = rows.sea_air(y);
            f.air_mass[i] = if st.ocean[i] {
                f.ta[i]
            } else if land_base > sea_air {
                (sea_air + tuning::LAND_AIR_MASS * (land_base - sea_air)) as f32
            } else {
                (0.5 * (land_base + sea_air)) as f32
            };
            let vapour = if st.land[i] {
                rows.land_vapour[y]
            } else {
                rows.sea_vapour[y]
            };
            f.q[i] = f64::from(vapour).min(0.85 * saturation(f64::from(f.ta[i]))) as f32;
            f.cloud[i] = 0.0;
            f.precip[i] = 0.0;
        }
    }

    /// Temperature that land moves towards (`teqLand`); `day_cos` is the day-night phase,
    /// `sun_east` the east-west position of the sun.
    pub(super) fn land_target(&self, i: usize, day_cos: f64, sun_east: f64) -> f64 {
        let n = self.geo.n;
        let (st, rows, f) = (&self.statics, &self.rows, &self.fields);
        let y = i / n;
        let cn = f64::from(st.continentality[i]);
        let aspect = (f64::from(st.sun_slope[i]) * 0.6 + f64::from(st.morning_slope[i]) * sun_east)
            * f64::from(rows.sun_mean[y])
            / 45.0;
        let aspect = aspect.clamp(-4.0, 4.0);
        let day_night = if day_cos == 0.0 {
            0.0
        } else {
            let (coast, inland) = (
                f64::from(rows.coast_range[y]),
                f64::from(rows.interior_range[y]),
            );
            let cloud = (f64::from(f.cloud[i]) * 4.0).min(1.0);
            (coast + (inland - coast) * cn.max(0.0))
                * tuning::DAY_GAIN
                * (1.2 - 0.6 * cloud)
                * day_cos
        };
        let (coast_t, inland_t) = (f64::from(rows.coast_t[y]), f64::from(rows.interior_t[y]));
        let snow = if f64::from(f.snow[i]) > SNOW_COVER_MM {
            1.0
        } else {
            0.0
        };
        coast_t + (inland_t - coast_t) * (cn + tuning::INLAND_SHIFT) + day_night
            - LAPSE_C_PER_KM * f64::from(st.elevation[i]) / 1000.0
            + aspect
            - 3.0 * (snow - f64::from(rows.snow_cover[y]))
            + (f64::from(rows.soil_start[y]) - f64::from(f.soil[i])) * 2.4
    }

    /// Sea temperature that a sea cell moves towards (`sstEq`); where the tide mixes the water
    /// from top to bottom (with the ocean, N21c), the summer surface stays cooler. `ahead`
    /// takes the target ahead by the sea delay.
    fn sea_target(&self, i: usize, ahead: bool) -> f64 {
        let rows = &self.rows;
        let y = i / self.geo.n;
        let target = if ahead {
            rows.sst_ahead[y]
        } else {
            rows.sst[y]
        };
        let annual = f64::from(rows.sst_annual[y]);
        let anomaly = f64::from(target) - annual;
        let shelf = f64::from(self.statics.shelf[i]);
        let mixing = self.tidal_mixing(i);
        let gain = if anomaly > 0.0 {
            1.0 + 0.7 * shelf * (1.0 - mixing) - 0.25 * shelf * mixing
        } else {
            1.0 + 0.5 * shelf
        };
        let mut t = annual + anomaly * gain;
        let ice = f64::from(rows.sea_ice[y]);
        if ice > 0.1 {
            let w = ((ice - 0.1) / 0.3).min(1.0);
            t = t * (1.0 - w) + (-1.8 - 3.0 * ice) * w;
        }
        t
    }

    /// Land, sea and lake surfaces move towards their targets (first loop of `step`).
    pub(super) fn update_surfaces(&mut self, day: f64, hour: f64) {
        let day_cos = fmath::cos64((hour - tuning::PEAK_HOUR) / 24.0 * 2.0 * std::f64::consts::PI);
        let sun_east = sun(day, hour, 45.0).east;
        let n = self.geo.n;
        let mut ts = std::mem::take(&mut self.fields.ts);
        let mut sst = std::mem::take(&mut self.fields.sst);
        let mut ice = std::mem::take(&mut self.fields.ice);
        let this = &*self;
        rows_mut(
            n,
            &mut [&mut ts[..], &mut sst[..], &mut ice[..]],
            |band, s| {
                for (r, y) in band.enumerate() {
                    for x in 0..n {
                        let (i, o) = (y * n + x, r * n + x);
                        let st = &this.statics;
                        let f = &this.fields;
                        if st.land[i] {
                            let t = f64::from(s[0][o]);
                            let rate = LAND_RATE * (1.0 - 0.3 * f64::from(f.soil[i]));
                            s[0][o] =
                                (t + rate * (this.land_target(i, day_cos, sun_east) - t)) as f32;
                        } else if st.ocean[i] {
                            let sign = if this.rows.coriolis[y] < 0.0 {
                                -1.0
                            } else {
                                1.0
                            };
                            let offshore = f64::from(f.v[i]) * f64::from(st.coast_x[i])
                                - f64::from(f.u[i]) * f64::from(st.coast_y[i]);
                            let up = (sign * offshore).max(0.0) * f64::from(this.rows.upwelling[y]);
                            let old = f64::from(s[1][o]);
                            let t = (old + SEA_RELAXATION * (this.sea_target(i, true) - old)
                                - UPWELLING_COOLING * up)
                                .max(SEA_MIN_C);
                            s[1][o] = t as f32;
                            s[2][o] = flag(t < SEA_FREEZE_C);
                        } else {
                            let tl = this.rows.land_base(y, st.continentality[i])
                                - LAPSE_C_PER_KM * f64::from(st.elevation[i]) / 1000.0;
                            let old = f64::from(s[1][o]);
                            s[1][o] = (old + LAKE_RATE * (tl + 1.0 - old)).max(0.0) as f32;
                            s[2][o] = flag(tl < -1.0 && f64::from(s[1][o]) < 0.6);
                            s[0][o] = s[1][o];
                        }
                    }
                }
            },
        );
        self.fields.ts = ts;
        self.fields.sst = sst;
        self.fields.ice = ice;
    }

    /// The wind carries surface air, the air mass, water vapour and cloud (`adv` x 4).
    pub(super) fn advect(&mut self) {
        let n = self.geo.n;
        let f = &mut self.fields;
        let this_rows = &self.rows;
        let geo = &self.geo;
        let fetch = FETCH_DEG_PER_MS * geo.stretch;
        let inflow = |mode: Inflow, sy: f64, v: f32| {
            let lat = geo.lat_of(sy) + f64::from(v) * fetch;
            let t = this_rows.profile(&this_rows.inflow_t, lat);
            match mode {
                Inflow::Nothing => 0.0,
                Inflow::Temperature => t,
                Inflow::Vapour => this_rows
                    .profile(&this_rows.inflow_q, lat)
                    .min(INFLOW_SATURATION * saturation(t)),
            }
        };
        let jobs: [AdvectionJob; 4] = [
            (
                &f.ta,
                &mut f.ta_adv,
                &f.step_x,
                &f.step_y,
                Inflow::Temperature,
            ),
            (
                &f.air_mass,
                &mut f.air_mass_adv,
                &f.carry_x,
                &f.carry_y,
                Inflow::Temperature,
            ),
            (&f.q, &mut f.q_adv, &f.carry_x, &f.carry_y, Inflow::Vapour),
            (
                &f.cloud,
                &mut f.cloud_adv,
                &f.carry_x,
                &f.carry_y,
                Inflow::Nothing,
            ),
        ];
        let v = &f.v;
        for (src, dst, dx, dy, mode) in jobs {
            move_back(n, src, dst, (dx, dy), |sy, i| inflow(mode, sy, v[i]));
        }
        if self.t.is_multiple_of(2) {
            let f = &mut self.fields;
            blur(
                &mut f.q_adv,
                n,
                self.geo.radius(VAPOUR_BLUR),
                &mut f.scratch1,
                &mut f.scratch2,
            );
        }
    }
}

/// 1.0 for true, 0.0 for false (the Uint8Array flags of the source).
pub(crate) fn flag(b: bool) -> f32 {
    if b { 1.0 } else { 0.0 }
}

/// Semi-Lagrangian transport: each cell of `dst` takes the value of `src` at the point the air
/// came from (`step` back); air from outside the map takes `edge(source row, cell)`.
fn move_back(
    n: usize,
    src: &[f32],
    dst: &mut [f32],
    step: (&[f32], &[f32]),
    edge: impl Fn(f64, usize) -> f64 + Sync,
) {
    let last = (n - 1) as f64;
    rows_mut(n, &mut [dst], |band, s| {
        for (r, y) in band.enumerate() {
            for x in 0..n {
                let i = y * n + x;
                let sx = x as f64 - f64::from(step.0[i]);
                let sy = y as f64 - f64::from(step.1[i]);
                let value = if sx < 0.0 || sy < 0.0 || sx > last || sy > last {
                    edge(sy, i)
                } else {
                    bilinear(src, n, sx, sy)
                };
                s[0][r * n + x] = value as f32;
            }
        }
    });
}
