//! Cloud cover as a satellite sees it (Tempestarium `skyDiag`, without the picture textures).
//!
//! Five kinds of cloud come from the model fields at each step; they do not change the physics.
//! Thick layer cloud is the cloud water; storm cloud is the deep convection; heap cloud grows
//! where the surface is warmer than the air above it; low cloud and fog form in humid surface
//! air; high cloud comes from thick cloud, storms and rising air, and the fast wind aloft
//! carries it for some hours. The amounts of heap and low cloud follow the ERA5 cloud climate of
//! the latitude. The cloud cover is the part of the sky with cloud: high and thick cloud of one
//! system lie above each other, low and heap cloud are spread by chance below them.

use terrane_core::ops::fmath;

use super::Model;
use super::surface::SNOW_COVER_MM;
use crate::bands::rows_mut;
use crate::constants::sky as k;
use crate::grid::bilinear;
use crate::util::unit;
use crate::vapour::saturation;

/// Slots of the output bands of the sky loop.
const HIGH_CLOUD: usize = 0;
const CLOUD_COVER: usize = 1;
const SHOWER_MEMORY: usize = 2;

/// The air of one cell, as the cloud kinds need it.
#[derive(Clone, Copy)]
struct Air {
    land: bool,
    ocean: bool,
    ice: bool,
    /// Air and surface temperature, degC.
    ta: f64,
    ts: f64,
    /// Cloud water, g/kg; relative humidity, 0-1.
    cw: f64,
    rh: f64,
    /// Wind speed, m/s.
    speed: f64,
    /// Rising air; surface warmer than the air mass, degC; shower rate.
    cv: f64,
    dz: f64,
    showers: f64,
    /// ERA5 cloud weight of the row (land or sea).
    weight: f64,
}

/// High cloud moves 1.5 times as far as the transport wind each step.
const HIGH_CLOUD_CARRY: f64 = 1.5;

impl Model {
    /// The cloud kinds and the cloud cover of every cell (`skyDiag`).
    pub(super) fn update_sky(&mut self) {
        let n = self.geo.n;
        let rows = &self.rows;
        // Stored as f32 like the Float32Arrays GKL and GKO of the source.
        let weight = |cloud: f32, reference: f64, power: f64| {
            f64::from(fmath::powf64(f64::from(cloud) / reference, power).clamp(0.4, 2.6) as f32)
        };
        let land_weight: Vec<f64> = (0..n)
            .map(|y| weight(rows.land_cloud[y], k::GRL, k::GKL))
            .collect();
        let sea_weight: Vec<f64> = (0..n)
            .map(|y| weight(rows.sea_cloud[y], k::GRS, k::GKS))
            .collect();
        self.carry_high_cloud();
        let mut high = std::mem::take(&mut self.fields.high_cloud);
        let mut cover = std::mem::take(&mut self.fields.cloud_cover);
        let mut memory = std::mem::take(&mut self.fields.shower_memory);
        let this = &*self;
        rows_mut(
            n,
            &mut [&mut high[..], &mut cover[..], &mut memory[..]],
            |band, s| {
                for (r, y) in band.enumerate() {
                    for x in 0..n {
                        let (i, o) = (y * n + x, r * n + x);
                        this.sky_cell(i, o, land_weight[y], sea_weight[y], s);
                    }
                }
            },
        );
        self.fields.high_cloud = high;
        self.fields.cloud_cover = cover;
        self.fields.shower_memory = memory;
    }

    /// High cloud of the last step moved by the wind aloft (`KHb`).
    fn carry_high_cloud(&mut self) {
        let n = self.geo.n;
        let f = &mut self.fields;
        let (high, carry_x, carry_y) = (&f.high_cloud, &f.carry_x, &f.carry_y);
        rows_mut(n, &mut [&mut f.high_cloud_adv[..]], |band, s| {
            let last = (n - 1) as f64;
            for (r, y) in band.enumerate() {
                for x in 0..n {
                    let i = y * n + x;
                    let sx = x as f64 - HIGH_CLOUD_CARRY * f64::from(carry_x[i]);
                    let sy = y as f64 - HIGH_CLOUD_CARRY * f64::from(carry_y[i]);
                    let outside = sx < 0.0 || sy < 0.0 || sx > last || sy > last;
                    s[0][r * n + x] = if outside {
                        high[i]
                    } else {
                        bilinear(high, n, sx, sy) as f32
                    };
                }
            }
        });
    }

    /// The cloud kinds of cell `i`; `s` = high cloud, cloud cover, shower memory (band `o`).
    fn sky_cell(
        &self,
        i: usize,
        o: usize,
        land_weight: f64,
        sea_weight: f64,
        s: &mut [&mut [f32]],
    ) {
        let f = &self.fields;
        let air = self.air(
            i,
            if self.statics.land[i] {
                land_weight
            } else {
                sea_weight
            },
        );
        // Storm cloud: deep convection, also where warm rain is very heavy.
        let mut storm = f64::from(f.deep[i]) / k::KBD;
        if f64::from(f.precip[i]) > 1.4 && air.ta > 9.0 && f.snowing[i] == 0.0 && storm < 0.5 {
            storm = 0.5;
        }
        let storm = unit(storm);
        // Showers on land put the cloud water in heap clouds, not in one sheet; their rest stays
        // in patches for some hours.
        let mut shower_share = 0.0;
        if air.land {
            shower_share = unit(air.showers / k::SHS).max(f64::from(s[SHOWER_MEMORY][o]) * k::SHD);
            s[SHOWER_MEMORY][o] = shower_share as f32;
        }
        let sheet = if shower_share > 0.0 {
            unit(f64::from(f.large_scale[i]) * 1.25).max(1.0 - shower_share)
        } else {
            1.0
        };
        let thick = unit((air.cw - k::KM0) / (k::KM1 - k::KM0)) * (1.0 - k::KMB * storm) * sheet;
        let heap = self.heap_cloud(i, &air, sheet);
        let low = self.low_cloud(i, &air, thick);
        let source = (0.9 * thick)
            .max(k::KHB * storm)
            .max(unit((air.cv - k::KHC) * k::KHG));
        let high = (f64::from(f.high_cloud_adv[i]) * k::KH).max(source);
        s[HIGH_CLOUD][o] = high as f32;
        let top = (k::OH * high).max(thick).max(k::OB * storm);
        let heap_cover = if air.land { k::OUL } else { k::OUS };
        s[CLOUD_COVER][o] =
            (1.0 - (1.0 - top) * (1.0 - k::OL * low) * (1.0 - heap_cover * heap)) as f32;
    }

    /// The air of cell `i` now; `weight` is the ERA5 cloud weight of its row.
    fn air(&self, i: usize, weight: f64) -> Air {
        let (st, f) = (&self.statics, &self.fields);
        let land = st.land[i];
        let ta = f64::from(f.ta[i]);
        let (u, v) = (f64::from(f.u[i]), f64::from(f.v[i]));
        Air {
            land,
            ocean: st.ocean[i],
            ice: f.ice[i] != 0.0,
            ta,
            ts: f64::from(if land { f.ts[i] } else { f.sst[i] }),
            cw: f64::from(f.cloud[i]),
            rh: f64::from(f.q[i]) / saturation(ta),
            speed: (u * u + v * v).sqrt(),
            cv: f64::from(f.conv[i]),
            dz: f64::from(f.surface_excess[i]),
            showers: f64::from(f.showers[i]),
            weight,
        }
    }

    /// Heap cloud: where the surface is warmer than the air above it, in humid air; on land
    /// also the rest of the shower cloud, less near the coast.
    fn heap_cloud(&self, i: usize, air: &Air, sheet: f64) -> f64 {
        let Air {
            land,
            ice,
            ta,
            ts,
            cw,
            rh,
            dz,
            ..
        } = *air;
        let heap = if ice {
            0.0
        } else if land {
            let rest = unit(cw * (1.0 - sheet) / k::KUW);
            let mut heap = 0.0;
            if dz > k::KU0 {
                let inland = unit((f64::from(self.statics.sea_distance_km[i]) - k::KC0) / k::KC1);
                heap = unit((dz - k::KU0) / k::KU1)
                    * unit((ts - ta + 0.5) / k::KUD)
                    * unit((rh - k::KUR) / k::KURW)
                    * (k::KUB + (1.0 - k::KUB) * rest)
                    * (k::KUC + (1.0 - k::KUC) * inland);
            }
            heap.max(k::KUN * rest) * air.weight
        } else {
            let mut heap = 0.0;
            if dz > k::KU0 {
                heap = (dz - k::KU0) / k::KU1 * unit((rh - k::KUR) / k::KURW);
            }
            heap += air.showers * k::KUS;
            if air.ocean {
                heap = heap.max(k::KUO * unit((rh - 0.55) / 0.2)) * air.weight;
            }
            heap
        };
        unit(heap)
    }

    /// Low cloud and fog: humid, stable surface air; on land in light wind; over ice and snow.
    fn low_cloud(&self, i: usize, air: &Air, thick: f64) -> f64 {
        let Air {
            land,
            ice,
            ta,
            ts,
            rh,
            dz,
            speed,
            weight,
            ..
        } = *air;
        let mut low = unit((rh - k::KL0) / k::KL1) * unit(k::KLD - k::KLS * dz);
        if land {
            low *= k::KLL
                * (0.35 + 0.65 * unit((6.0 - speed) / 4.0))
                * unit(1.0 - (ts - ta) / 3.0)
                * weight;
        } else if air.ocean {
            low *= weight;
        }
        if ice || (land && f64::from(self.fields.snow[i]) > SNOW_COVER_MM) {
            low = low.max(k::KLI * weight);
        }
        unit(low * (1.0 - 0.7 * thick))
    }
}
