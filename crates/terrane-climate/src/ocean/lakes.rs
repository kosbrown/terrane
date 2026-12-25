//! Lakes: wind set-up, seiche and the small lake tide (Tempestarium `initLakes`,
//! `updateLakes`).
//!
//! A lake is too small for a real tide: the moon and the sun tilt its surface by some
//! millimetres only (the equilibrium tide). The wind does much more: it pushes the water to the
//! downwind shore (wind set-up). When the wind changes, the water swings back and forth (a
//! seiche) with the period of Merian's formula, `T = 2 L / sqrt(g h)` (Merian 1828), and comes
//! to rest after some swings. A height map has no lake depth: the slope of the land round the
//! shore is carried on below the water (steep shores make a deep lake).

use std::f64::consts::PI;

use terrane_core::ops::fmath;

use super::js_hypot;
use super::tide::EARTH_RADIUS_M;
use crate::constants::{RAD, STEP_S};
use crate::geometry::Geometry;
use crate::util::js_round;

/// Most lakes the model keeps (`initLakes`).
const MAX_LAKES: usize = 30000;
/// Equilibrium tide amplitudes on a yielding Earth, M2 and K1, m.
const Z_M2: f64 = 0.168;
const Z_K1: f64 = 0.098;
/// Wind stress over the water weight: air density x drag over (water density x gravity).
const WIND_SET_UP: f64 = 1.25 * 1.3e-3 / (1000.0 * 9.81);
/// The wind is sampled at about this many cells of a large lake.
const WIND_SAMPLES: usize = 48;

/// One lake.
#[derive(Clone, Debug, PartialEq)]
pub struct Lake {
    /// Map cells of the lake.
    pub cells: Vec<usize>,
    /// Centre, in cells (x east, y south).
    pub centre: (f64, f64),
    /// Length along the long axis, m; mean depth, m (from the shore slope).
    pub length_m: f64,
    pub depth_m: f64,
    /// Period of the seiche of the long axis, s (Merian).
    pub period_s: f64,
    /// Range of the lake tide at the ends of the lake at spring tide, m.
    pub tide_range_m: f64,
    /// Latitude of the centre, radians.
    latitude: f64,
    /// Tilt of the water surface (east, south) and its rate of change.
    tilt: (f64, f64),
    swing: (f64, f64),
    /// Highest level of the water at the shore now, m.
    pub level_m: f64,
}

/// The lakes of a map and the depth of each lake cell.
pub(crate) struct Lakes {
    pub list: Vec<Lake>,
    /// Lake depth of each map cell, m (0 outside lakes).
    pub depth_m: Vec<f32>,
}

impl Lakes {
    /// Finds the lakes (8-connected lake cells) and their depth, length and seiche period.
    pub(crate) fn new(geo: &Geometry, lake: &[bool], land: &[bool], elevation: &[f32]) -> Self {
        let n = geo.n;
        let cell = geo.cell_m;
        let mut id = vec![usize::MAX; n * n];
        let mut depth = vec![0.0f32; n * n];
        let mut dist = vec![0.0f32; n * n];
        let mut list = Vec::new();
        for start in 0..n * n {
            if !lake[start] || id[start] != usize::MAX || list.len() >= MAX_LAKES {
                continue;
            }
            let k = list.len();
            let mut cells = vec![start];
            id[start] = k;
            let mut h = 0;
            while h < cells.len() {
                let i = cells[h];
                let (x, y) = ((i % n) as isize, (i / n) as isize);
                for dy in -1..=1isize {
                    for dx in -1..=1isize {
                        let (xx, yy) = (x + dx, y + dy);
                        if (dx == 0 && dy == 0)
                            || xx < 0
                            || yy < 0
                            || xx >= n as isize
                            || yy >= n as isize
                        {
                            continue;
                        }
                        let j = yy as usize * n + xx as usize;
                        if lake[j] && id[j] == usize::MAX {
                            id[j] = k;
                            cells.push(j);
                        }
                    }
                }
                h += 1;
            }
            let count = cells.len() as f64;
            let (mut sx, mut sy) = (0.0, 0.0);
            for &i in &cells {
                sx += (i % n) as f64;
                sy += (i / n) as f64;
            }
            let (cx, cy) = (sx / count, sy / count);
            // long axis: principal axis of the cells, and the length along it
            let (mut xx, mut yy, mut xy) = (1.0 / 12.0, 1.0 / 12.0, 0.0);
            for &i in &cells {
                let (dx, dy) = ((i % n) as f64 - cx, (i / n) as f64 - cy);
                xx += dx * dx / count;
                yy += dy * dy / count;
                xy += dx * dy / count;
            }
            let th = 0.5 * fmath::atan2_64(2.0 * xy, xx - yy);
            let (ax, ay) = (fmath::cos64(th), fmath::sin64(th));
            let (mut lo, mut hi) = (1e9f64, -1e9f64);
            let (mut xlo, mut xhi, mut ylo, mut yhi) = (1e9f64, -1e9f64, 1e9f64, -1e9f64);
            for &i in &cells {
                let (dx, dy) = ((i % n) as f64 - cx, (i / n) as f64 - cy);
                let p = dx * ax + dy * ay;
                lo = lo.min(p);
                hi = hi.max(p);
                xlo = xlo.min(dx);
                xhi = xhi.max(dx);
                ylo = ylo.min(dy);
                yhi = yhi.max(dy);
            }
            let length = (hi - lo + 1.0) * cell;
            let length_ew = (xhi - xlo + 1.0) * cell;
            let length_ns = (yhi - ylo + 1.0) * cell;
            // depth from the slope of the shore
            let (mut slope_sum, mut slope_n) = (0.0, 0u32);
            let mut queue = Vec::new();
            for &i in &cells {
                let (x, y) = (i % n, i / n);
                let mut shore = x == 0 || y == 0 || x == n - 1 || y == n - 1;
                for j in four_neighbours(i, n).into_iter().flatten() {
                    if !lake[j] {
                        shore = true;
                        if land[j] {
                            slope_sum +=
                                (f64::from(elevation[j]) - f64::from(elevation[i])).max(0.0) / cell;
                            slope_n += 1;
                        }
                    }
                }
                dist[i] = if shore { 0.5 } else { 1e9 };
                if shore {
                    queue.push(i);
                }
            }
            let mut h = 0;
            while h < queue.len() {
                let i = queue[h];
                for j in four_neighbours(i, n).into_iter().flatten() {
                    if id[j] == k && f64::from(dist[j]) > f64::from(dist[i]) + 1.0 {
                        dist[j] = (f64::from(dist[i]) + 1.0) as f32;
                        queue.push(j);
                    }
                }
                h += 1;
            }
            let mean_slope = if slope_n > 0 {
                slope_sum / f64::from(slope_n)
            } else {
                0.004
            };
            let slope = mean_slope.clamp(0.0008, 0.12);
            let mut depth_sum = 0.0;
            for &i in &cells {
                let d = (0.5 * slope * f64::from(dist[i]) * cell).clamp(1.5, 700.0);
                depth[i] = d as f32;
                depth_sum += d;
            }
            let mean_depth = depth_sum / count;
            let period = 2.0 * length / (9.81 * mean_depth).sqrt();
            let la = geo.lat_of(js_round(cy)) * RAD;
            let (cl, sl) = (fmath::cos64(la), fmath::sin64(la));
            // the lake tide is a little larger if the swing period is near the tide period
            let resonance = |tide_hours: f64| {
                let r = period / 3600.0 / tide_hours;
                (1.0 / (1.0 - r * r).abs().max(0.25)).min(4.0)
            };
            let semidiurnal =
                1.465 * Z_M2 * js_hypot(&[2.0 * cl * length_ew, 2.0 * sl * cl * length_ns])
                    / EARTH_RADIUS_M
                    * resonance(12.42);
            let diurnal = 1.71
                * Z_K1
                * js_hypot(&[
                    2.0 * sl * length_ew,
                    2.0 * fmath::cos64(2.0 * la) * length_ns,
                ])
                / EARTH_RADIUS_M
                * resonance(23.93);
            list.push(Lake {
                cells,
                centre: (cx, cy),
                length_m: length,
                depth_m: mean_depth,
                period_s: period,
                tide_range_m: semidiurnal + diurnal,
                latitude: la,
                tilt: (0.0, 0.0),
                swing: (0.0, 0.0),
                level_m: 0.0,
            });
        }
        Lakes {
            list,
            depth_m: depth,
        }
    }

    /// One step (`updateLakes`): the tilt of each lake surface from the wind (set-up and
    /// seiche) and the tide `x` (see `tide::tide_arguments`), and the level of each lake cell
    /// in `level`.
    pub(crate) fn step(
        &mut self,
        n: usize,
        cell_m: f64,
        wind: (&[f32], &[f32]),
        ice: &[f32],
        x: &[f64; 4],
        level: &mut [f32],
    ) {
        let (u, v) = wind;
        for k in &mut self.list {
            let count = k.cells.len();
            let stride = if count > WIND_SAMPLES {
                count.div_ceil(WIND_SAMPLES)
            } else {
                1
            };
            let (mut wu, mut wv, mut ic, mut m) = (0.0, 0.0, 0.0, 0.0);
            for &i in k.cells.iter().step_by(stride) {
                wu += f64::from(u[i]);
                wv += f64::from(v[i]);
                ic += f64::from(ice[i]);
                m += 1.0;
            }
            wu /= m;
            wv /= m;
            ic /= m;
            // the slope of the water that balances the wind (no set-up under ice)
            let speed = js_hypot(&[wu, wv]);
            let f = (1.0 - ic) * WIND_SET_UP * speed / k.depth_m;
            let (ex, ey) = (f * wu, f * wv);
            if k.period_s < 4.0 * STEP_S {
                // a small lake swings faster than the model step: it follows the wind at once
                k.tilt = (ex, ey);
                k.swing = (0.0, 0.0);
            } else {
                // exact step of a damped swing
                let w = 2.0 * PI / k.period_s;
                let g = 1.0 / (3.0 * k.period_s);
                let wd = (w * w - g * g).sqrt();
                let e = fmath::exp64(-g * STEP_S);
                let (cs, sn) = (fmath::cos64(wd * STEP_S), fmath::sin64(wd * STEP_S));
                let swing = |a: f64, s: f64, target: f64| {
                    let d = a - target;
                    (
                        target + e * (d * cs + (s + g * d) / wd * sn),
                        e * (s * cs - (w * w * d + g * s) / wd * sn),
                    )
                };
                let (ax, vx) = swing(k.tilt.0, k.swing.0, ex);
                let (ay, vy) = swing(k.tilt.1, k.swing.1, ey);
                k.tilt = (ax, ay);
                k.swing = (vx, vy);
            }
            let (cl, sl) = (fmath::cos64(k.latitude), fmath::sin64(k.latitude));
            let tx = (-2.0 * Z_M2 * cl * x[1] - 2.0 * Z_K1 * sl * x[3]) / EARTH_RADIUS_M;
            let tn = (-2.0 * Z_M2 * sl * cl * x[0]
                + 2.0 * Z_K1 * fmath::cos64(2.0 * k.latitude) * x[2])
                / EARTH_RADIUS_M;
            // the grid y axis points south
            let gx = (k.tilt.0 + tx) * cell_m;
            let gy = (k.tilt.1 - tn) * cell_m;
            let mut top = 0.0f64;
            for &i in &k.cells {
                let value = gx * ((i % n) as f64 - k.centre.0) + gy * ((i / n) as f64 - k.centre.1);
                level[i] = value as f32;
                top = top.max(value);
            }
            k.level_m = top;
        }
    }
}

/// West, east, north and south neighbours inside the map.
fn four_neighbours(i: usize, n: usize) -> [Option<usize>; 4] {
    let (x, y) = (i % n, i / n);
    [
        (x > 0).then(|| i - 1),
        (x < n - 1).then(|| i + 1),
        (y > 0).then(|| i - n),
        (y < n - 1).then(|| i + n),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn long_lake(n: usize) -> (Vec<bool>, Vec<bool>, Vec<f32>) {
        let mut lake = vec![false; n * n];
        for y in 9..12 {
            for x in 4..36 {
                lake[y * n + x] = true;
            }
        }
        let land: Vec<bool> = lake.iter().map(|&l| !l).collect();
        let elevation: Vec<f32> = lake
            .iter()
            .map(|&l| if l { 100.0 } else { 300.0 })
            .collect();
        (lake, land, elevation)
    }

    #[test]
    fn a_long_lake_has_its_axis_and_a_seiche() {
        let n = 100;
        let geo = Geometry::new(n, 1000.0, 45.0).unwrap();
        let (lake, land, elevation) = long_lake(n);
        let lakes = Lakes::new(&geo, &lake, &land, &elevation);
        assert_eq!(lakes.list.len(), 1);
        let k = &lakes.list[0];
        assert_eq!(k.cells.len(), 96);
        assert!(
            (k.length_m - 32.0 * geo.cell_m).abs() < 1.0,
            "{}",
            k.length_m
        );
        let expected = 2.0 * k.length_m / (9.81 * k.depth_m).sqrt();
        assert_eq!(k.period_s, expected);
        assert!(lakes.depth_m.iter().all(|&d| d == 0.0 || d >= 1.5));
    }

    #[test]
    fn wind_tilts_the_lake_downwind() {
        let n = 100;
        let geo = Geometry::new(n, 1000.0, 45.0).unwrap();
        let (lake, land, elevation) = long_lake(n);
        let mut lakes = Lakes::new(&geo, &lake, &land, &elevation);
        let u = vec![15.0f32; n * n];
        let v = vec![0.0f32; n * n];
        let ice = vec![0.0f32; n * n];
        let mut level = vec![0.0f32; n * n];
        for _ in 0..200 {
            lakes.step(n, geo.cell_m, (&u, &v), &ice, &[0.0; 4], &mut level);
        }
        let (west, east) = (level[10 * n + 4], level[10 * n + 35]);
        assert!(east > 0.0 && west < 0.0, "east {east} west {west}");
        let frozen = vec![1.0f32; n * n];
        let mut calm = Lakes::new(&geo, &lake, &land, &elevation);
        calm.step(n, geo.cell_m, (&u, &v), &frozen, &[0.0; 4], &mut level);
        assert!(level[10 * n + 35].abs() < 1e-6);
    }
}
