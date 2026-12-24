//! The wind (Tempestarium `updateWind`): the prevailing wind of each row, thermal pressure
//! (sea breeze, heat lows, cold highs), the lows and highs, and the flow round the mountains.
//!
//! 1. Prevailing wind of each row: the ERA5 wind of the latitude and season (Auto), or the
//!    typed direction.
//! 2. Thermal pressure: air that is warmer than the sea air of its latitude is lighter.
//! 3. Background pressure: the ERA5 pressure (Auto) or the slope that balances the typed wind
//!    (geostrophic balance).
//! 4. Lows and highs: their pressure and their gradient wind (Coriolis and centrifugal balance),
//!    slowed and turned towards low pressure by surface friction.
//! 5. Mountains block the air: the divergent part of the flow through the open faces is removed
//!    (a pressure solve), so the air must go through the gaps. Fronts: where the wind carries
//!    warm air towards cold air, the warm air rises.

use terrane_core::ops::fmath;

use super::Model;
use super::rows::coriolis_effective;
use crate::Wind;
use crate::bands::rows_mut;
use crate::constants::{AIR_DENSITY, INFLOW_ANGLE_DEG, RAD, STEP_S, tuning};
use crate::era5::{Era5, Var};
use crate::grid::{blur, divergence, sor_solve};

/// Blur radius of the thermal pressure, cells at grid 200.
const THERMAL_BLUR: usize = 5;
/// Blur radius of the air-mass temperature for the fronts, cells at grid 200.
const FRONT_BLUR: usize = 3;
/// Sweeps of the pressure solver per wind update.
const SOLVER_SWEEPS: usize = 10;
/// A system weaker than this (Pa) has no effect.
const SYSTEM_MIN_PA: f64 = 20.0;
/// A system reaches 2.6 radii ...
const SYSTEM_REACH: f64 = 2.6;
/// ... that is 6.76 squared radii (the literal of the source).
const SYSTEM_REACH_SQ: f64 = 6.76;
/// Largest surface wind after the sea drag, m/s.
const MAX_SURFACE_WIND: f64 = 38.0;
/// Largest transport wind, m/s.
const MAX_TRANSPORT_WIND: f64 = 44.0;
/// Largest lift or sinking from the fronts.
const MAX_FRONT_LIFT: f64 = 0.7;
/// Largest total slope of the background pressure across the map for a typed wind, hPa.
const MAX_TYPED_SLOPE_HPA: f64 = 24.0;

/// Mean prevailing wind of the map (`bg`).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Background {
    pub u: f64,
    pub v: f64,
    pub speed: f64,
}

impl Model {
    /// Recomputes the wind and the pressure (`updateWind`).
    pub(crate) fn update_wind(&mut self, day: f64) {
        self.prevailing_rows();
        self.thermal_pressure();
        let (tx, ty, p_centre) = self.typed_slope(day);
        self.base_wind_and_pressure(tx, ty, p_centre);
        self.add_systems();
        let n = self.geo.n;
        let f = &mut self.fields;
        f.front_t.copy_from_slice(&f.air_mass);
        blur(
            &mut f.front_t,
            n,
            self.geo.radius(FRONT_BLUR),
            &mut f.scratch1,
            &mut f.scratch2,
        );
        divergence(
            &f.u0,
            &f.v0,
            &self.statics.face_x,
            &self.statics.face_y,
            &mut f.rhs,
            n,
        );
        sor_solve(
            &mut f.flow_potential,
            &f.rhs,
            &self.statics.face_x,
            &self.statics.face_y,
            n,
            SOLVER_SWEEPS,
        );
        self.surface_wind();
    }

    /// Part 1. Prevailing wind of each row and its map mean.
    fn prevailing_rows(&mut self) {
        let t = f64::from(self.t);
        let wobble = fmath::sin64(t / 700.0);
        let gust = 1.0 + 0.1 * fmath::sin64(t / 430.0 + 1.3);
        let (mut su, mut sv) = (0.0, 0.0);
        let rows = &mut self.rows;
        for y in 0..self.geo.n {
            let (mut u, mut v) = match self.settings.wind {
                Wind::Auto => {
                    let a = 10.0 * wobble * RAD;
                    let (ca, sa) = (fmath::cos64(a), fmath::sin64(a));
                    let k = self.settings.prevailing_strength * gust;
                    let (u0, v0) = (f64::from(rows.wind_east[y]), -f64::from(rows.wind_north[y]));
                    ((u0 * ca - v0 * sa) * k, (u0 * sa + v0 * ca) * k)
                }
                Wind::From { degrees } => {
                    let mean =
                        fmath::hypot64(f64::from(rows.wind_east[y]), f64::from(rows.wind_north[y]));
                    let sp = self.settings.prevailing_strength
                        * gust
                        * (0.72 * f64::from(rows.wind_speed[y])).max(mean);
                    let to = (degrees + 8.0 * wobble + 180.0) * RAD;
                    (fmath::sin64(to) * sp, -fmath::cos64(to) * sp)
                }
            };
            u *= tuning::PREVAILING_GAIN;
            v *= tuning::PREVAILING_GAIN;
            rows.prevailing_u[y] = u as f32;
            rows.prevailing_v[y] = v as f32;
            su += u;
            sv += v;
        }
        let n = self.geo.n as f64;
        let (u, v) = (su / n, sv / n);
        self.background = Background {
            u,
            v,
            speed: fmath::hypot64(u, v),
        };
    }

    /// Part 2. Thermal pressure: warm air is light (`PTH`).
    fn thermal_pressure(&mut self) {
        let n = self.geo.n;
        let f = &mut self.fields;
        for i in 0..n * n {
            let y = i / n;
            let lifted = f64::from(f.ta[i]) + 4.5 * f64::from(self.statics.elevation[i]) / 1000.0;
            f.thermal[i] = (-0.5 * (lifted - self.rows.sea_air(y))) as f32;
        }
        blur(
            &mut f.thermal,
            n,
            self.geo.radius(THERMAL_BLUR),
            &mut f.scratch1,
            &mut f.scratch2,
        );
    }

    /// Part 3. For a typed wind: the pressure slope per cell (x, y) that balances it, and
    /// the pressure at the map centre.
    fn typed_slope(&self, day: f64) -> (f64, f64, f64) {
        let Wind::From { .. } = self.settings.wind else {
            return (0.0, 0.0, 1013.0);
        };
        let lat = self.geo.centre_lat;
        let sign = if lat < 0.0 { -1.0 } else { 1.0 };
        let a = sign * INFLOW_ANGLE_DEG * RAD;
        let fe = coriolis_effective(lat);
        let Background { u: su, v: sv, .. } = self.background;
        let ug = (su * fmath::cos64(a) - sv * fmath::sin64(a)) / tuning::SURFACE_WIND;
        let vg = (su * fmath::sin64(a) + sv * fmath::cos64(a)) / tuning::SURFACE_WIND;
        let cell = self.geo.cell_m;
        let mut tx = -AIR_DENSITY * fe * vg * cell / 100.0;
        let mut ty = AIR_DENSITY * fe * ug * cell / 100.0;
        let total = fmath::hypot64(tx, ty) * self.geo.n as f64;
        if total > MAX_TYPED_SLOPE_HPA {
            tx *= MAX_TYPED_SLOPE_HPA / total;
            ty *= MAX_TYPED_SLOPE_HPA / total;
        }
        (tx, ty, Era5::get().at(Var::Pressure, lat, day))
    }

    /// Wind of the prevailing flow plus the thermal wind, pressure, and the large-scale rising
    /// air of the row (`U0`, `V0`, `PD`, `CONV`).
    fn base_wind_and_pressure(&mut self, tx: f64, ty: f64, p_centre: f64) {
        let n = self.geo.n;
        let centre = n as f64 / 2.0;
        let k = self.geo.grid_scale();
        let auto = matches!(self.settings.wind, Wind::Auto);
        let (geo, rows, statics) = (&self.geo, &self.rows, &self.statics);
        let f = &mut self.fields;
        let thermal = &f.thermal;
        let mut outs = [
            &mut f.u0[..],
            &mut f.v0[..],
            &mut f.conv[..],
            &mut f.pressure[..],
        ];
        rows_mut(n, &mut outs, |band, s| {
            for (r, y) in band.enumerate() {
                let lat = geo.lat_of(y as f64);
                let fr = (lat.abs() / 20.0).min(1.0);
                let sign = if lat < 0.0 { -1.0 } else { 1.0 };
                let cr = 9.0 * fr * sign;
                let cd = 7.0 + 4.0 * (1.0 - fr);
                let pb = if auto {
                    f64::from(rows.pressure[y])
                } else {
                    p_centre + ty * (y as f64 - centre)
                };
                let (ub, vb) = (
                    f64::from(rows.prevailing_u[y]),
                    f64::from(rows.prevailing_v[y]),
                );
                for x in 0..n {
                    let i = y * n + x;
                    let th = |j: usize| f64::from(thermal[j]);
                    let gx = if x > 0 && x < n - 1 {
                        (th(i + 1) - th(i - 1)) / 2.0 * k
                    } else {
                        0.0
                    };
                    let gy = if y > 0 && y < n - 1 {
                        (th(i + n) - th(i - n)) / 2.0 * k
                    } else {
                        0.0
                    };
                    let o = r * n + x;
                    s[0][o] = (ub + cr * gy - cd * gx) as f32;
                    s[1][o] = (vb - cr * gx - cd * gy) as f32;
                    s[2][o] = if statics.land[i] {
                        rows.land_rising[y]
                    } else {
                        rows.sea_rising[y]
                    };
                    s[3][o] = (pb + tx * (x as f64 - centre) + th(i)) as f32;
                }
            }
        });
    }

    /// Part 4. Pressure and gradient wind of the lows and highs. Systems overlap, so they are
    /// added one after the other in list order.
    fn add_systems(&mut self) {
        let n = self.geo.n;
        let cell = self.geo.cell_m;
        let f8 = 2.0 * crate::constants::EARTH_ROTATION * fmath::sin64(8.0 * RAD);
        let (inflow, tangent) = (
            fmath::sin64(INFLOW_ANGLE_DEG * RAD),
            fmath::cos64(INFLOW_ANGLE_DEG * RAD),
        );
        let f = &mut self.fields;
        for s in &self.systems.list {
            let a = s.amplitude * s.strength * 100.0;
            if a.abs() < SYSTEM_MIN_PA {
                continue;
            }
            let r = s.radius_m / cell;
            let reach = r * SYSTEM_REACH;
            let last = (n - 1) as f64;
            let x0 = (s.x - reach).floor().max(0.0);
            let x1 = (s.x + reach).ceil().min(last);
            let y0 = (s.y - reach).floor().max(0.0);
            let y1 = (s.y + reach).ceil().min(last);
            if x0 > x1 || y0 > y1 {
                continue;
            }
            let fc = coriolis_effective(self.geo.lat_of(s.y));
            let af = fc.abs().max(f8);
            let hs = if fc < 0.0 { -1.0 } else { 1.0 };
            let wk = tuning::SURFACE_WIND * s.wind_factor;
            let lift_share = if a < 0.0 { 1.0 } else { 0.25 };
            let lift = -a / 1800.0 * lift_share;
            let inv_r2 = 1.0 / (r * r);
            let g0 = -2.0 * a / (s.radius_m * s.radius_m) / AIR_DENSITY;
            for y in y0 as usize..=y1 as usize {
                for x in x0 as usize..=x1 as usize {
                    let (dx, dy) = (x as f64 - s.x, y as f64 - s.y);
                    let a2 = (dx * dx + dy * dy) * inv_r2;
                    if a2 > SYSTEM_REACH_SQ {
                        continue;
                    }
                    let i = y * n + x;
                    let e = fmath::exp64(-a2);
                    let rr = (dx * dx + dy * dy).sqrt() + 1e-3;
                    let rm = rr * cell;
                    let disc = af * af * rm * rm + 4.0 * rm * g0 * rm * e;
                    let vg = ((if disc > 0.0 { disc } else { 0.0 }).sqrt() - af * rm) * 0.5 * wk;
                    let add =
                        |field: &mut [f32], v: f64| field[i] = (f64::from(field[i]) + v) as f32;
                    add(&mut f.u0, (hs * tangent * dy - inflow * dx) * vg / rr);
                    add(&mut f.v0, (-hs * tangent * dx - inflow * dy) * vg / rr);
                    add(&mut f.pressure, a / 100.0 * e);
                    add(&mut f.conv, lift * (1.0 - a2) * e);
                }
            }
        }
    }

    /// Part 5. Surface wind and transport wind from the solved flow; the lift at fronts.
    fn surface_wind(&mut self) {
        let n = self.geo.n;
        let cell = self.geo.cell_m;
        let k_front = 1.0 / (2.0 * cell * 1.2e-4);
        let (geo, statics) = (&self.geo, &self.statics);
        let f = &mut self.fields;
        let (u0, v0, pot, front) = (&f.u0, &f.v0, &f.flow_potential, &f.front_t);
        let ice = &f.ice;
        let mut outs = [
            &mut f.u[..],
            &mut f.v[..],
            &mut f.conv[..],
            &mut f.step_x[..],
            &mut f.step_y[..],
            &mut f.carry_x[..],
            &mut f.carry_y[..],
        ];
        rows_mut(n, &mut outs, |band, s| {
            for (r, y) in band.enumerate() {
                let lat_weight = (fmath::sin64(geo.lat_of(y as f64) * RAD).abs() / 0.64).min(1.0);
                let k_adv = k_front * lat_weight;
                for x in 0..n {
                    let i = y * n + x;
                    let o = r * n + x;
                    let at = |a: &[f32], j: usize| f64::from(a[j]);
                    let px = if x > 0 && x < n - 1 {
                        (at(pot, i + 1) - at(pot, i - 1)) / 2.0
                    } else {
                        0.0
                    };
                    let py = if y > 0 && y < n - 1 {
                        (at(pot, i + n) - at(pot, i - n)) / 2.0
                    } else {
                        0.0
                    };
                    let (gu, gv) = (at(u0, i) - px, at(v0, i) - py);
                    let (u, v) = surface_flow(statics, ice, i, gu, gv);
                    let (ut, vt) = transport_flow(statics, i, gu, gv);
                    if x > 0 && x < n - 1 && y > 0 && y < n - 1 {
                        let ad = -(ut * (at(front, i + 1) - at(front, i - 1))
                            + vt * (at(front, i + n) - at(front, i - n)))
                            * k_adv;
                        s[2][o] =
                            (f64::from(s[2][o]) + ad.clamp(-MAX_FRONT_LIFT, MAX_FRONT_LIFT)) as f32;
                    }
                    s[0][o] = u as f32;
                    s[1][o] = v as f32;
                    s[3][o] = (u * STEP_S / cell) as f32;
                    s[4][o] = (v * STEP_S / cell) as f32;
                    s[5][o] = (ut * STEP_S / cell) as f32;
                    s[6][o] = (vt * STEP_S / cell) as f32;
                }
            }
        });
    }
}

/// Surface wind: friction of the ground; the faster the wind, the more the sea slows it.
fn surface_flow(
    statics: &super::statics::Statics,
    ice: &[f32],
    i: usize,
    gu: f64,
    gv: f64,
) -> (f64, f64) {
    let friction = if statics.ocean[i] {
        if ice[i] != 0.0 { 0.85 } else { 1.0 }
    } else if statics.lake[i] {
        1.0
    } else {
        tuning::LAND_ROUGHNESS
            * f64::from(statics.roughness[i])
            * (0.35 + 0.65 * f64::from(statics.air_room[i]))
    };
    let (mut u, mut v) = (gu * friction, gv * friction);
    let s = (u * u + v * v).sqrt();
    let kq = 1.0 / (1.0 + s / tuning::DRAG_SPEED);
    let k = if s * kq > MAX_SURFACE_WIND {
        MAX_SURFACE_WIND / s
    } else {
        kq
    };
    u *= k;
    v *= k;
    (u, v)
}

/// The wind above the friction of the ground: it carries air masses, water vapour and cloud.
fn transport_flow(statics: &super::statics::Statics, i: usize, gu: f64, gv: f64) -> (f64, f64) {
    let open = if statics.ocean[i] || statics.lake[i] {
        1.0
    } else {
        0.35 + 0.65 * f64::from(statics.air_room[i])
    };
    let ft = open * tuning::TRANSPORT_WIND;
    let (mut ut, mut vt) = (gu * ft, gv * ft);
    let st = (ut * ut + vt * vt).sqrt();
    if st > MAX_TRANSPORT_WIND {
        ut *= MAX_TRANSPORT_WIND / st;
        vt *= MAX_TRANSPORT_WIND / st;
    }
    (ut, vt)
}
