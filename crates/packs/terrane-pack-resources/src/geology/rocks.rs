//! The rock kinds and what decides where ore may be. Every answer belongs to a world position:
//! a larger map, a preview or another tile gives the same one.

use super::MineralSettings;
use super::numbers::*;
use crate::land::{Cancel, Land};
use crate::names::rock;
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::noise::cellular::{CellSample, cellular2, cellular2_many};
use terrane_core::noise::simplex::simplex2_h;
use terrane_core::noise::value::{Freq, KeyHash, NoiseKey, WPos, lattice2};
use terrane_core::ops::hash::{fmix, to_unit};
use terrane_core::ops::{fmath, par};

const SALT_ROCK: u32 = 0x524F_0001;
const SALT_PARENT: u32 = 0x524F_0002;
const SALT_LOOSE: u32 = 0x524F_0003;
const SALT_PROVINCE: u32 = 0x524F_0004;
const SALT_COAL: u32 = 0x524F_0005;
const SALT_BASIN: u32 = 0x524F_0006;
const SALT_SHIFT: u32 = 0x524F_0010;
/// Salts of the values of one patch. The bits of the id also place the point of the patch, so a
/// value of the patch is hashed once more.
const VALUE_OWN: u32 = 0x524F_0101;
const VALUE_PICK: u32 = 0x524F_0102;
const VALUE_ONE: u32 = 0x524F_0103;

/// A position as the noise functions take it.
pub(crate) fn wpos(p: DVec2) -> WPos {
    const Q: f64 = 4_294_967_296.0;
    WPos::new((p.x * Q).round() as i64, (p.y * Q).round() as i64)
}

/// Cellular patches of one mean size.
#[derive(Clone, Copy)]
struct Patches {
    key: NoiseKey,
    freq: Freq,
}

impl Patches {
    fn new(seed: u64, salt: u32, size_m: f64) -> Result<Self, NodeError> {
        Ok(Self {
            key: NoiseKey::new(seed, salt),
            freq: Freq::from_period_m(size_m as f32)?,
        })
    }

    /// The id of the patch at `p`.
    fn id(&self, p: WPos) -> u32 {
        cellular2(self.key, &lattice2(p, self.freq), 1.0).id
    }

    /// The ids at many positions; quick for a row of near ones.
    fn ids(&self, ps: &[WPos]) -> Vec<u32> {
        let mut out = vec![CellSample::default(); ps.len()];
        cellular2_many(self.key, self.freq, 1.0, ps, &mut out);
        out.iter().map(|c| c.id).collect()
    }

    /// The value 0 to 1 of the patch at `p`.
    fn value(&self, p: WPos, salt: u32) -> f64 {
        patch_value(self.id(p), salt)
    }
}

fn patch_value(id: u32, salt: u32) -> f64 {
    f64::from(to_unit(fmix(id ^ salt)))
}

/// The rock area takes the rock of the large area around it.
fn of_parent(id: u32) -> bool {
    patch_value(id, VALUE_PICK) < PARENT_SHARE
}

/// The working grid: cells of `62.5 * 2^k` m that start at the world position (0, 0).
struct Work {
    g: f64,
    ix: i64,
    iy: i64,
    w: usize,
    h: usize,
    /// Highest less lowest ground around (m).
    relief: Vec<f64>,
    /// Share of loose cells around, 0 to 1. Empty on large cells.
    loose: Vec<f64>,
    /// Land in the cell (km2).
    land_km2: Vec<f64>,
}

/// Sums over the cells of S in one cell of the working grid.
#[derive(Clone, Copy, Default)]
struct Sum {
    n: u32,
    h: f64,
    above: f64,
    land: u32,
}

impl Work {
    fn new(land: &Land, cancel: Cancel) -> Result<Self, NodeError> {
        let r = &land.region;
        let longer = land.world.rect.size().max_element();
        let mut g = WORK_CELL_M;
        while longer / g > WORK_CELLS || r.px > g {
            g *= 2.0;
        }
        let first = r.pixel_center(0, 0);
        let last = r.pixel_center(i64::from(r.w) - 1, i64::from(r.h) - 1);
        let (ix, iy) = ((first.x / g).floor() as i64, (first.y / g).floor() as i64);
        let w = ((last.x / g).floor() as i64 - ix + 1).max(1) as usize;
        let h = ((last.y / g).floor() as i64 - iy + 1).max(1) as usize;

        let mut sums = vec![Sum::default(); w * h];
        let sw = r.w as usize;
        let columns: Vec<usize> = (0..sw)
            .map(|x| ((r.pixel_center(x as i64, 0).x / g).floor() as i64 - ix) as usize)
            .collect();
        for y in 0..r.h as usize {
            cancel()?;
            let row = ((r.pixel_center(0, y as i64).y / g).floor() as i64 - iy) as usize;
            for (x, column) in columns.iter().enumerate() {
                let i = y * sw + x;
                if land.sea[i] {
                    continue;
                }
                let s = &mut sums[row * w + column];
                s.n += 1;
                s.h += f64::from(land.h[i]);
                if land.land[i] {
                    s.land += 1;
                    s.above += f64::from(land.above_water[i]);
                }
            }
        }
        let height: Vec<Option<f64>> = sums
            .iter()
            .map(|s| (s.n > 0).then(|| s.h / f64::from(s.n)))
            .collect();
        cancel()?;
        let relief = relief(&height, w, h, g);
        cancel()?;
        let loose = if g <= LOOSE_BY_SLOPE_UP_TO_M {
            loose_share(&height, &sums, &relief, w, h, g)
        } else {
            Vec::new()
        };
        let cell_km2 = r.px * r.px * 1e-6;
        Ok(Self {
            g,
            ix,
            iy,
            w,
            h,
            relief,
            loose,
            land_km2: sums.iter().map(|s| f64::from(s.land) * cell_km2).collect(),
        })
    }

    fn center(&self, i: usize) -> DVec2 {
        let (x, y) = ((i % self.w) as i64, (i / self.w) as i64);
        DVec2::new((self.ix + x) as f64 + 0.5, (self.iy + y) as f64 + 0.5) * self.g
    }

    /// `v` at `p`, smooth between the middles of the cells.
    fn at(&self, v: &[f64], p: DVec2) -> f64 {
        let q = p / self.g - DVec2::new(self.ix as f64, self.iy as f64) - 0.5;
        let q = q.clamp(
            DVec2::ZERO,
            DVec2::new((self.w - 1) as f64, (self.h - 1) as f64),
        );
        let (x0, y0) = (q.x as usize, q.y as usize);
        let (x1, y1) = ((x0 + 1).min(self.w - 1), (y0 + 1).min(self.h - 1));
        let (tx, ty) = (q.x - x0 as f64, q.y - y0 as f64);
        let mix = |a: f64, b: f64, t: f64| a + (b - a) * t;
        let row = |y: usize| mix(v[y * self.w + x0], v[y * self.w + x1], tx);
        mix(row(y0), row(y1), ty)
    }
}

/// Highest less lowest ground in the circle of [`RELIEF_REACH_M`] around each cell, at least
/// 3 x 3 cells, then a small blur. Sea counts as nothing. (A square would give straight borders
/// between the rocks.)
fn relief(height: &[Option<f64>], w: usize, h: usize, g: f64) -> Vec<f64> {
    type Pair = (f64, f64);
    const NONE: Pair = (f64::INFINITY, f64::NEG_INFINITY);
    let join = |a: Pair, b: Pair| (a.0.min(b.0), a.1.max(b.1));
    let reach = ((RELIEF_REACH_M / g).round() as usize).max(1);
    // half the width of the circle in the rows 0, 1, 2 .. above and below
    let half: Vec<usize> = (0..=reach)
        .map(|dy| {
            let r = reach as f64 + 0.5;
            (r * r - (dy * dy) as f64).sqrt() as usize
        })
        .collect();
    // levels[k]: lowest and highest of the 2^k cells from each cell to the east
    let mut levels: Vec<Vec<Pair>> =
        vec![height.iter().map(|v| v.map_or(NONE, |v| (v, v))).collect()];
    while 1 << levels.len() <= (2 * reach + 1).min(w) {
        let half = 1 << (levels.len() - 1);
        let last = &levels[levels.len() - 1];
        let next = (0..w * h)
            .map(|i| {
                if i % w + half < w {
                    join(last[i], last[i + half])
                } else {
                    last[i]
                }
            })
            .collect();
        levels.push(next);
    }
    // lowest and highest of the cells a..=b of row y
    let span = |y: usize, a: usize, b: usize| {
        let k = (b - a + 1).ilog2() as usize;
        let v = &levels[k];
        join(v[y * w + a], v[y * w + b + 1 - (1 << k)])
    };
    let raw: Vec<f64> = par::map_chunks(h, 8, |ys| {
        let mut out = Vec::with_capacity(ys.len() * w);
        for y in ys {
            for x in 0..w {
                let rows = y.saturating_sub(reach)..(y + reach + 1).min(h);
                let (lo, hi) = rows.fold(NONE, |a, row| {
                    let half = half[row.abs_diff(y)];
                    join(a, span(row, x.saturating_sub(half), (x + half).min(w - 1)))
                });
                out.push((hi - lo).max(0.0));
            }
        }
        out
    })
    .into_iter()
    .flatten()
    .collect();
    blur(&raw, w, h, reach / 4)
}

/// The mean of the square of `reach` cells around each cell; the edge is repeated.
fn blur(v: &[f64], w: usize, h: usize, reach: usize) -> Vec<f64> {
    if reach == 0 {
        return v.to_vec();
    }
    let n = (2 * reach + 1) as f64;
    let around = |c: usize, len: usize| {
        (0..=2 * reach).map(move |k| (c + k).saturating_sub(reach).min(len - 1))
    };
    let rows: Vec<f64> = (0..w * h)
        .map(|i| around(i % w, w).map(|x| v[i / w * w + x]).sum::<f64>() / n)
        .collect();
    (0..w * h)
        .map(|i| around(i / w, h).map(|y| rows[y * w + i % w]).sum::<f64>() / n)
        .collect()
}

/// The share of the 7 x 7 cells around that are flat and low; 1 where the ground has nearly no
/// relief.
fn loose_share(
    height: &[Option<f64>],
    sums: &[Sum],
    relief: &[f64],
    w: usize,
    h: usize,
    g: f64,
) -> Vec<f64> {
    let limit = fmath::tan64(LOOSE_SLOPE_DEG.to_radians());
    let soft: Vec<Option<bool>> = (0..w * h)
        .map(|i| {
            let here = height[i]?;
            let s = sums[i];
            if s.land == 0 {
                return None;
            }
            let (x, y) = (i % w, i / w);
            let slope = |a: usize, b: usize, cells: usize| {
                let (a, b) = (height[a].unwrap_or(here), height[b].unwrap_or(here));
                (b - a) / (cells.max(1) as f64 * g)
            };
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let (y0, y1) = (y.saturating_sub(1), (y + 1).min(h - 1));
            let gx = slope(y * w + x0, y * w + x1, x1 - x0);
            let gy = slope(y0 * w + x, y1 * w + x, y1 - y0);
            Some((gx * gx + gy * gy).sqrt() < limit && s.above / f64::from(s.land) < LOOSE_ABOVE_M)
        })
        .collect();
    par::map_chunks(h, 8, |ys| {
        let mut out = Vec::with_capacity(ys.len() * w);
        for y in ys {
            for x in 0..w {
                if relief[y * w + x] < LOOSE_RELIEF_M {
                    out.push(1.0);
                    continue;
                }
                let (mut all, mut yes) = (0u32, 0u32);
                for y in y.saturating_sub(3)..(y + 4).min(h) {
                    for x in x.saturating_sub(3)..(x + 4).min(w) {
                        if let Some(v) = soft[y * w + x] {
                            all += 1;
                            yes += u32::from(v);
                        }
                    }
                }
                out.push(f64::from(yes) / f64::from(all.max(1)));
            }
        }
        out
    })
    .into_iter()
    .flatten()
    .collect()
}

/// The rocks of a world.
pub struct Rocks<'a> {
    land: &'a Land,
    area: Option<&'a [f32]>,
    work: Work,
    follow: f64,
    shift: Vec<(KeyHash, KeyHash, Freq, f64)>,
    rocks: Patches,
    parents: Patches,
    loose: Patches,
    provinces: Patches,
    coal: Patches,
    basins: Patches,
}

/// All that a place needs to know about one position on land.
pub struct Site {
    /// `names::rock`.
    pub rock: u8,
    /// Plains, hills, mountains; the sum is 1.
    weights: [f64; 3],
    shifted: WPos,
    /// How far ore is allowed, 0 to 1.
    area: f64,
}

impl<'a> Rocks<'a> {
    pub fn new(
        land: &'a Land,
        s: &MineralSettings,
        area: Option<&'a [f32]>,
        seed: u64,
        cancel: Cancel,
    ) -> Result<Self, NodeError> {
        let patch = if s.patch_size > 0.0 {
            s.patch_size.max(1.0)
        } else {
            ROCK_PATCH_M
        };
        let noise = |(k, (wave, metres)): (usize, (f64, f64))| -> Result<_, NodeError> {
            let key = NoiseKey::new(seed, SALT_SHIFT).octave(k as u32);
            Ok((
                KeyHash::new(key),
                KeyHash::new(key.with_salt(SALT_SHIFT + 1)),
                Freq::from_period_m(wave as f32)?,
                metres,
            ))
        };
        Ok(Self {
            land,
            area,
            work: Work::new(land, cancel)?,
            follow: s.follow_terrain.clamp(0.0, 1.0),
            shift: SHIFT
                .into_iter()
                .enumerate()
                .map(noise)
                .collect::<Result<_, _>>()?,
            rocks: Patches::new(seed, SALT_ROCK, patch)?,
            parents: Patches::new(seed, SALT_PARENT, patch * PARENT_FACTOR)?,
            loose: Patches::new(seed, SALT_LOOSE, LOOSE_PATCH_M)?,
            provinces: Patches::new(seed, SALT_PROVINCE, PROVINCE_M)?,
            coal: Patches::new(seed, SALT_COAL, COAL_FIELD_M)?,
            basins: Patches::new(seed, SALT_BASIN, SALT_BASIN_M)?,
        })
    }

    /// The position that all patches are asked with (bent borders), and the one for the relief,
    /// without the largest shift: rock borders that follow the relief get a natural line too.
    fn shifted(&self, p: DVec2) -> (WPos, DVec2) {
        let w = wpos(p);
        let mut large = DVec2::ZERO;
        let mut small = DVec2::ZERO;
        for (k, (x, y, freq, metres)) in self.shift.iter().enumerate() {
            let l = lattice2(w, *freq);
            let d = DVec2::new(
                f64::from(simplex2_h(x, &l).v),
                f64::from(simplex2_h(y, &l).v),
            ) * *metres;
            if k == 0 {
                large = d;
            } else {
                small += d;
            }
        }
        (wpos(p + large + small), p + small)
    }

    /// Plains, hills and mountains at `p`.
    fn weights(&self, p: DVec2) -> [f64; 3] {
        let r = self.work.at(&self.work.relief, p);
        let t1 = smooth(HILLS_FROM, r);
        let t2 = smooth(MOUNTAINS_FROM, r);
        [1.0 - t1, t1 * (1.0 - t2), t1 * t2]
    }

    /// The position `p`, which lies in the cell `cell` of S; that cell is land.
    pub fn site(&self, p: DVec2, cell: usize) -> Site {
        let mut site = self.sort(p, cell);
        if site.rock == rock::WATER {
            let id = self.rocks.id(site.shifted);
            let u = if of_parent(id) {
                self.parents.value(site.shifted, VALUE_ONE)
            } else {
                patch_value(id, VALUE_OWN)
            };
            site.rock = self.hard_rock(&site.weights, u);
        }
        site
    }

    /// The site without its hard rock: `rock` is water where [`Self::hard_rock`] must decide.
    fn sort(&self, p: DVec2, cell: usize) -> Site {
        let area = self.area.map_or(1.0, |a| {
            let a = f64::from(a[cell]);
            if a >= 0.5 { 1.0 } else { a }
        });
        let volcano = self.land.volcanic.as_ref().is_some_and(|v| v[cell] >= 0.5);
        let by_slope = !self.work.loose.is_empty();
        if !volcano && by_slope && self.work.at(&self.work.loose, p) > 0.5 {
            // loose ground has no ore, so nobody asks for the other values
            return Site {
                rock: rock::LOOSE,
                weights: [0.0; 3],
                shifted: WPos::default(),
                area,
            };
        }
        let (shifted, at) = self.shifted(p);
        let weights = self.weights(at);
        let rock = if volcano {
            rock::VOLCANIC
        } else if !by_slope
            && self.loose.value(shifted, VALUE_ONE) * 100.0 < self.share(&weights, 0)
        {
            rock::LOOSE
        } else {
            rock::WATER
        };
        Site {
            rock,
            weights,
            shifted,
            area,
        }
    }

    /// Percent of column `k` of [`ROCK_SHARES`]: the relief here, mixed with the mean of the world.
    fn share(&self, weights: &[f64; 3], k: usize) -> f64 {
        let sum = |w: &[f64; 3]| -> f64 { (0..3).map(|r| w[r] * ROCK_SHARES[r][k]).sum() };
        let world = sum(&WORLD_RELIEF);
        world + (sum(weights) - world) * self.follow
    }

    /// The hard rock of a patch with the value `u`, 0 to 1.
    fn hard_rock(&self, weights: &[f64; 3], u: f64) -> u8 {
        let shares = [1, 2, 3, 4, 5].map(|k| self.share(weights, k));
        let u = u * shares.iter().sum::<f64>();
        let mut sum = 0.0;
        for (id, s) in ROCK_ORDER.iter().zip(shares) {
            sum += s;
            if u < sum {
                return *id;
            }
        }
        rock::GRANITE
    }

    /// The rock kinds of the cells `cells` of S: the same as [`Self::site`], but quicker.
    fn row(&self, cells: std::ops::Range<usize>) -> Vec<u8> {
        let mut out = vec![rock::WATER; cells.len()];
        let mut open: Vec<(usize, Site)> = Vec::new();
        for (k, i) in cells.enumerate() {
            if self.land.land[i] {
                let site = self.sort(self.land.center(i), i);
                out[k] = site.rock;
                if site.rock == rock::WATER {
                    open.push((k, site));
                }
            }
        }
        let at: Vec<WPos> = open.iter().map(|(_, s)| s.shifted).collect();
        let ids = self.rocks.ids(&at);
        let of: Vec<WPos> = at
            .iter()
            .zip(&ids)
            .filter(|(_, id)| of_parent(**id))
            .map(|(p, _)| *p)
            .collect();
        let mut parents = self.parents.ids(&of).into_iter();
        for ((k, site), id) in open.iter().zip(&ids) {
            let u = match of_parent(*id).then(|| parents.next()).flatten() {
                Some(parent) => patch_value(parent, VALUE_ONE),
                None => patch_value(*id, VALUE_OWN),
            };
            out[*k] = self.hard_rock(&site.weights, u);
        }
        out
    }

    /// Places of the channel per 100,000 km2 at Ore amount 1.
    pub fn density(&self, c: &Channel, s: &Site) -> f64 {
        let rock = c.per_rock[usize::from(s.rock)] * s.area;
        if rock <= 0.0 {
            return 0.0;
        }
        rock * match c.place {
            Where::Province(classes, salt) => {
                let v = self.provinces.value(s.shifted, salt);
                classes[((v * 5.0) as usize).min(4)]
            }
            Where::CoalField => {
                if self.coal.value(s.shifted, VALUE_ONE) < COAL_FIELD_SHARE {
                    (0..3).map(|k| s.weights[k] * COAL_RELIEF[k]).sum()
                } else {
                    0.0
                }
            }
            Where::SaltBasin => {
                f64::from(self.basins.value(s.shifted, VALUE_ONE) < SALT_BASIN_SHARE)
            }
        }
    }

    /// The number of places to expect at Ore amount 1.
    pub fn expected(&self, cancel: Cancel) -> Result<f64, NodeError> {
        cancel()?;
        let w = &self.work;
        let parts = par::map_chunks(w.relief.len(), 1024, |cells| {
            let mut sum = 0.0;
            for i in cells {
                let p = w.center(i);
                if w.land_km2[i] <= 0.0 {
                    continue;
                }
                let r = &self.land.region;
                let q = ((p - r.origin) / r.px).floor();
                let x = q.x.clamp(0.0, f64::from(r.w - 1)) as usize;
                let y = q.y.clamp(0.0, f64::from(r.h - 1)) as usize;
                let site = self.site(p, y * r.w as usize + x);
                let all: f64 = CHANNELS.iter().map(|c| self.density(c, &site)).sum();
                sum += all * w.land_km2[i] / PER_KM2;
            }
            sum
        });
        cancel()?;
        Ok(parts.into_iter().sum())
    }

    /// The rock kind of every cell of S; 0 = water.
    pub fn grid(&self, cancel: Cancel) -> Result<Vec<u8>, NodeError> {
        let n = self.land.len();
        // small steps, so that a cancelled run stops soon
        const STEP: usize = 64 * 1024;
        let mut out = Vec::with_capacity(n);
        for from in (0..n).step_by(STEP) {
            cancel()?;
            let parts = par::map_chunks(STEP.min(n - from), 4096, |r| {
                self.row(from + r.start..from + r.end)
            });
            out.extend(parts.into_iter().flatten());
        }
        Ok(out)
    }
}

/// 0 at the first limit, 1 at the second, smooth between.
fn smooth((a, b): (f64, f64), v: f64) -> f64 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
