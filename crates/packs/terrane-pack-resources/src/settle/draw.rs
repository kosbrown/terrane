//! The pictures of the settlements: an old land from the air (docs/dev/v127/P1.md, part 2).
//!
//! | Part | What |
//! |---|---|
//! | [`plan`] | once in `prepare`: the outline, the streets and the houses of each place, and the direction of the fields |
//! | [`map`], [`buildings`], [`fields`] | for each tile, from the plan |
//!
//! Every value is a function of the world position, the plan, the history and the ground at the
//! pixel, so tiles agree. The colors go below the light of [`look::relief_with`], and the water
//! lies on top of them; so no house and no field is ever on water.

pub mod fields;
mod paint;
pub mod place;
mod route;
mod shape;
pub mod town;

use super::model::{History, NEED_NONE, NO_OWNER};
use crate::land::{Cancel, Land, WorkGrid, up};
use crate::look::{self, Disc, GROUND, LandWater, Rgb, Water, WaterView, mix, rgb};
use crate::names::{class, color};
use fields::{Last, Soil};
use glam::DVec2;
use paint::Canvas;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::par;
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use town::Town;

/// What the Map output shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    Settlements,
    /// The scarcest need of each cell.
    Need,
    /// One round mark for each place.
    Dots,
}

/// Outlines, fields, paths and houses of all places. Made once in `prepare`, because a tile sees
/// only a small part of the ground.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    towns: Vec<Town>,
    mines: Vec<DVec2>,
    soil: Soil,
    seed: u64,
}

impl Plan {
    pub fn bytes(&self) -> u64 {
        let towns: u64 = self.towns.iter().map(Town::bytes).sum();
        towns + self.soil.bytes() + (self.mines.len() * size_of::<DVec2>()) as u64
    }

    /// Number of houses in the picture, for the tests.
    pub fn houses(&self) -> usize {
        self.towns.iter().map(|t| t.look.houses).sum()
    }

    /// The middles of all houses, for the tests.
    pub fn house_middles(&self) -> impl Iterator<Item = DVec2> {
        self.towns.iter().flat_map(|t| t.look.house_middles())
    }

    /// The streets of place `i` from its middle to the outside, for the tests.
    pub fn streets(&self, i: usize) -> Vec<Vec<DVec2>> {
        self.towns[i].look.street_lines()
    }

    /// The middles of the houses of place `i`, for the tests.
    pub fn houses_of(&self, i: usize) -> Vec<DVec2> {
        self.towns[i].look.house_middles().collect()
    }
}

/// The plan of the places of `h` on `land`. Ground steeper than `farm_slope_percent` has no
/// fields.
pub fn plan(
    h: &History,
    land: &Land,
    farm_slope_percent: f32,
    seed: u64,
    cancel: Cancel,
) -> Result<Plan, NodeError> {
    /// Places between two questions if the run is cancelled.
    const STEP: usize = 32;
    cancel()?;
    let links = town::partners(h);
    let sizes = town::sizes(h);
    let water = LandWater::of(land);
    let mut towns = Vec::with_capacity(h.places.len());
    for from in (0..h.places.len()).step_by(STEP) {
        cancel()?;
        let n = STEP.min(h.places.len() - from);
        let part = par::map_chunks(n, 1, |r| {
            let i = from + r.start;
            Town::new(
                h,
                i,
                &links[i],
                sizes[i],
                town::Ground::new(land, &water),
                seed,
            )
        });
        towns.extend(part);
    }
    cancel()?;
    Ok(Plan {
        towns,
        mines: h.mines.iter().filter(|m| m.active).map(|m| m.pos).collect(),
        soil: Soil::new(h, land, farm_slope_percent, seed)?,
        seed,
    })
}

/// All that the pictures need.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub history: &'a History,
    pub plan: &'a Plan,
    /// The ground with `look::HALO_PX` more pixels on each side.
    pub height: &'a Field,
    pub water: &'a WaterView<'a>,
    pub world: &'a WorldInfo,
    pub show: Show,
    /// Map has the places.
    pub towns: bool,
    pub cancel: Cancel<'a>,
}

/// Values of the work grid at a position, smooth between the middles of the blocks: the four
/// blocks and their weights.
fn around(g: &WorkGrid, p: DVec2) -> [(usize, f32); 4] {
    let q = (p - g.region.origin) / g.region.px - 0.5;
    let q = q.clamp(
        DVec2::ZERO,
        DVec2::new(f64::from(g.w - 1), f64::from(g.h - 1)),
    );
    let (x0, y0) = (q.x as usize, q.y as usize);
    let w = g.w as usize;
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(g.h as usize - 1));
    let (tx, ty) = ((q.x - x0 as f64) as f32, (q.y - y0 as f64) as f32);
    [
        (y0 * w + x0, (1.0 - tx) * (1.0 - ty)),
        (y0 * w + x1, tx * (1.0 - ty)),
        (y1 * w + x0, (1.0 - tx) * ty),
        (y1 * w + x1, tx * ty),
    ]
}

/// `v` of the work grid at `p`, smooth.
fn sample(g: &WorkGrid, v: &[f32], p: DVec2) -> f32 {
    around(g, p).iter().map(|(i, w)| v[*i] * w).sum()
}

/// Colors of the needs: water, food, wood, building material, land.
pub const NEEDS: [[u8; 3]; 5] = [
    [90, 130, 170],
    [190, 160, 80],
    [110, 95, 70],
    [150, 120, 110],
    [130, 130, 130],
];

/// Cut forest: grass and light brown.
const CUT_FOREST: [u8; 3] = [150, 146, 104];
/// A place on very large pixels.
const FAR_PLACE: [u8; 3] = [92, 80, 70];
/// Fields on large pixels: the mean of their colors.
const FAR_FIELD: [u8; 3] = [152, 146, 106];
const PATH: [u8; 3] = [186, 170, 140];
const BRIDGE: [u8; 3] = [166, 148, 118];
const PIT_EDGE: [u8; 3] = [112, 100, 88];
const PIT: [u8; 3] = [72, 64, 58];
const SHED: [u8; 3] = [124, 88, 62];
const MINE: [u8; 3] = [134, 124, 112];
const HEAP: [u8; 3] = [112, 104, 96];

/// Rows of a tile between two questions if the run is cancelled.
const BAND: usize = 64;

/// `f(x, y)` for each pixel of `r`, row by row, in parallel.
fn pixels<T: Send>(
    r: Region,
    cancel: Cancel,
    f: impl Fn(u32, u32) -> T + Sync,
) -> Result<Vec<T>, NodeError> {
    pixels_with(r, cancel, |x, y, _| f(x, y))
}

/// As [`pixels`], with a memory for the fields that lives for some rows.
fn pixels_with<T: Send>(
    r: Region,
    cancel: Cancel,
    f: impl Fn(u32, u32, &mut Last) -> T + Sync,
) -> Result<Vec<T>, NodeError> {
    let w = r.w as usize;
    let h = r.h as usize;
    let mut out = Vec::with_capacity(w * h);
    for from in (0..h).step_by(BAND) {
        cancel()?;
        let rows = par::map_chunks(BAND.min(h - from), 8, |ys| {
            let mut out = Vec::with_capacity(ys.len() * w);
            let mut last = Last::default();
            for y in ys {
                out.extend((0..r.w).map(|x| f(x, (from + y) as u32, &mut last)));
            }
            out
        });
        for mut row in rows {
            out.append(&mut row);
        }
    }
    Ok(out)
}

/// The Map output on `r`.
pub fn map(s: &Scene, r: Region) -> Result<Field, NodeError> {
    Ok(pictures(s, r, false)?.0)
}

/// The Map output on `r` and, when `with_layer`, Town Layer: the places alone, clear everywhere
/// else. Town Layer over the map without places is the map with places.
pub fn pictures(
    s: &Scene,
    r: Region,
    with_layer: bool,
) -> Result<(Field, Option<Field>), NodeError> {
    let ground = match s.show {
        Show::Settlements => settled_ground(s, r)?,
        Show::Dots => vec![rgb(GROUND); r.pixel_count() as usize],
        Show::Need => pixels(r, s.cancel, |x, y| {
            need_color(s.history, r.pixel_center(i64::from(x), i64::from(y)))
        })?,
    };
    (s.cancel)()?;
    let w = r.w as usize;
    let at = |x: u32, y: u32| ground[y as usize * w + x as usize];
    let plain = look::relief_with(s.height, s.water, r, s.world, &at);
    (s.cancel)()?;
    // the needs have no places on them
    let on_map = s.towns && s.show != Show::Need;
    let sheets = if on_map || with_layer {
        town_sheets(s, r)?
    } else {
        None
    };
    let Some((below, above)) = sheets else {
        let layer = with_layer.then(|| Field::new(FieldKind::Color, r));
        return Ok((look::to_color(r, &plain)?, layer));
    };
    let light = look::Light::new(s.height, s.water, r, s.world);
    let table = look::linear_table();
    let bright = |c: Rgb| c.map(|v| look::linear(&table, v));
    let sheet = |c: &Option<Canvas>, i: usize| c.as_ref().map_or([0.0; 4], |c| c.pixels[i]);
    // a painted pixel with its places, and the share of the places
    let painted = |x: u32, y: u32| {
        let i = y as usize * w + x as usize;
        let (low, high) = (sheet(&below, i), sheet(&above, i));
        (low[3] > 0.0 || high[3] > 0.0).then(|| {
            let lit = light.pixel(x, y, paint::over(ground[i], &low));
            let share = 1.0 - (1.0 - low[3]) * (1.0 - high[3]);
            let hidden = high[3] <= 0.0 && s.water.at(x, y).hides_ground();
            let on = bright(paint::over(lit, &high));
            (on, if hidden { 0.0 } else { share })
        })
    };
    let mut map = Field::new(FieldKind::Color, r);
    par::for_rows_mut(&mut map, |rows, band| {
        for (y, row) in (rows.start..).zip(band.chunks_exact_mut(4 * w)) {
            for (x, to) in (0..).zip(row.chunks_exact_mut(4)) {
                let on = if on_map { painted(x, y) } else { None };
                let [a, b, c] = match on {
                    Some((on, _)) => on,
                    None => bright(plain[y as usize * w + x as usize]),
                };
                to.copy_from_slice(&[a, b, c, 1.0]);
            }
        }
    });
    (s.cancel)()?;
    let layer = with_layer.then(|| {
        let mut layer = Field::new(FieldKind::Color, r);
        par::for_rows_mut(&mut layer, |rows, band| {
            for (y, row) in (rows.start..).zip(band.chunks_exact_mut(4 * w)) {
                for (x, to) in (0..).zip(row.chunks_exact_mut(4)) {
                    if let Some((on, share)) = painted(x, y) {
                        let off = bright(plain[y as usize * w + x as usize]);
                        to.copy_from_slice(&layer_pixel(off, on, share));
                    }
                }
            }
        });
        layer
    });
    Ok((map, layer))
}

/// The color and the alpha of a layer that changes `off` to `on`. The picture mixes colors as the
/// eye sees them and a layer mixes light, so the alpha is a bit more than `share` at soft edges.
fn layer_pixel(off: Rgb, on: Rgb, share: f32) -> [f32; 4] {
    let mut alpha = share;
    if share > 0.0 {
        for k in 0..3 {
            let least = if on[k] < off[k] {
                1.0 - on[k] / off[k]
            } else if off[k] < 1.0 {
                (on[k] - off[k]) / (1.0 - off[k])
            } else {
                0.0
            };
            alpha = alpha.max(least.min(1.0));
        }
    }
    if alpha <= 0.0 {
        return [0.0; 4];
    }
    let [a, b, c] = [0, 1, 2].map(|k| ((on[k] - off[k] * (1.0 - alpha)) / alpha).clamp(0.0, 1.0));
    [a, b, c, alpha]
}

/// The places below the light and the water, and what lies on top of both.
type Sheets = (Option<Canvas>, Option<Canvas>);

/// `None` where no place is near.
fn town_sheets(s: &Scene, r: Region) -> Result<Option<Sheets>, NodeError> {
    if s.show == Show::Dots {
        let dots = dots(s.history, s.world);
        if dots.is_empty() {
            return Ok(None);
        }
        const EDGE: Rgb = [0.98, 0.98, 0.96];
        let mut c = Canvas::new(r);
        for d in &dots {
            for (radius, color) in [(1.3 * d.radius, EDGE), (d.radius, d.color)] {
                c.fill(d.pos, radius, color, |p| {
                    ((radius - p.distance(d.pos)) / r.px + 0.5) as f32
                });
            }
        }
        return Ok(Some((None, Some(c))));
    }
    let near: Vec<&Town> = (s.plan.towns.iter())
        .filter(|t| !t.look.is_away(r))
        .collect();
    if near.is_empty() {
        return Ok(None);
    }
    let mut c = Canvas::new(r);
    let (old, living): (Vec<&Town>, Vec<&Town>) = near.iter().copied().partition(|t| t.ruin);
    for t in &old {
        t.look.paint(&mut c);
    }
    for t in &living {
        t.look.paint_paths(&mut c);
    }
    for (i, t) in living.iter().enumerate() {
        if i % 64 == 0 {
            (s.cancel)()?;
        }
        t.look.paint(&mut c);
    }
    let bridges = (r.px <= town::BRIDGE_PX).then(|| {
        let mut c = Canvas::new(r);
        for t in &near {
            t.look.paint_bridges(&mut c, s.water);
        }
        c
    });
    Ok(Some((Some(c), bridges)))
}

/// The mark of each place, the largest places on top. The size on the ground is a part of the world.
fn dots(h: &History, world: &WorldInfo) -> Vec<Disc> {
    let pixel = world.rect.size().x / 1024.0;
    let mut out: Vec<(u16, Disc)> = (h.places.iter())
        .map(|p| {
            let (kind, radius) = match (p.ended, class::of_people(p.people)) {
                (Some(_), _) => (class::RUIN, 3.5),
                (_, kind @ class::HAMLET) => (kind, 4.5),
                (_, kind @ class::VILLAGE) => (kind, 6.5),
                (_, kind @ class::TOWN) => (kind, 9.5),
                (_, kind) => (kind, 13.0),
            };
            let disc = Disc {
                pos: p.pos,
                color: rgb(color::of_class(kind)),
                radius: radius * pixel,
            };
            (if p.ended.is_some() { 0 } else { kind }, disc)
        })
        .collect();
    out.sort_by_key(|d| d.0);
    out.into_iter().map(|d| d.1).collect()
}

fn need_color(h: &History, p: DVec2) -> Rgb {
    let grey = rgb(GROUND);
    let mut c = [0.0f32; 3];
    for (i, w) in around(&h.grid, p) {
        let tone = match h.need[i] {
            NEED_NONE => grey,
            need => {
                let full = rgb(NEEDS[usize::from(need).min(4)]);
                let share = if h.owner[i] == NO_OWNER { 0.5 } else { 1.0 };
                mix(grey, full, share)
            }
        };
        for k in 0..3 {
            c[k] += tone[k] * w;
        }
    }
    c
}

/// Forest edge, fields and mines, without places, light and water.
fn settled_ground(s: &Scene, r: Region) -> Result<Vec<Rgb>, NodeError> {
    let (h, plan) = (s.history, s.plan);
    let grey = rgb(GROUND);
    let cut = rgb(CUT_FOREST);
    let far = rgb(FAR_FIELD);
    let pieces = 1.0 - up(r.px, 12.0, 30.0) as f32;
    let empty = h.places.is_empty() && h.forest_left.iter().all(|v| *v >= 1.0);
    if empty && plan.mines.is_empty() {
        return Ok(vec![grey; r.pixel_count() as usize]);
    }
    let ground = pixels_with(r, s.cancel, |x, y, last| {
        // open water hides the ground
        if s.water.at(x, y).hides_ground() {
            return grey;
        }
        let p = r.pixel_center(i64::from(x), i64::from(y));
        let blocks = around(&h.grid, p);
        let mean = |v: &[f32]| blocks.iter().map(|(i, w)| v[*i] * w).sum::<f32>();
        let left = mean(&h.forest_left);
        let mut c = grey;
        if left < 0.999 {
            let edge = 0.35 * plan.soil.grain(p, h.grid.region.px);
            let gone = (1.0 - left).clamp(0.0, 1.0);
            // the noise moves the edge and leaves full forest and bare ground alone
            let gone = gone + edge * 4.0 * gone * (1.0 - gone);
            c = mix(c, cut, 0.85 * gone.clamp(0.0, 1.0));
        }
        let share = mean(&h.field_share);
        if share > fields::LEAST && !plan.soil.too_steep(s.height, r, x, y) {
            if pieces < 1.0 {
                c = mix(c, far, 0.9 * share.min(1.0) * (1.0 - pieces));
            }
            if pieces > 0.0
                && let Some(piece) = plan.soil.piece(h, p, r.px, last)
            {
                c = mix(c, piece, pieces);
            }
        }
        c
    })?;
    if plan.mines.is_empty() {
        return Ok(ground);
    }
    let mut canvas = Canvas::new(r);
    for m in &plan.mines {
        paint_mine(&mut canvas, *m, plan.seed);
    }
    (s.cancel)()?;
    let on = ground.iter().zip(&canvas.pixels);
    Ok(on.map(|(g, c)| paint::over(*g, c)).collect())
}

/// Bare ground with a dark pit, a few heaps and a shed; larger than true size, as the places.
fn paint_mine(c: &mut Canvas, at: DVec2, seed: u64) {
    use terrane_core::ops::fmath::{atan2_64, sin_cos64, sin64};
    use terrane_core::ops::hash::hash_unit;
    let (x, y) = (at.x.floor() as i64, at.y.floor() as i64);
    let u = |k: u32| f64::from(hash_unit(seed, 0x4D49_4E45, x, y, k));
    let to = |turn: f64, far: f64| {
        let (sin, cos) = sin_cos64(turn);
        at + DVec2::new(cos, sin) * far
    };
    let px = c.region.px;
    let radius = 62.0 + 26.0 * u(0);
    let bumpy = |d: DVec2| {
        let a = atan2_64(d.y, d.x);
        1.0 + 0.16 * sin64(3.0 * a + 6.0 * u(1)) + 0.1 * sin64(5.0 * a + 6.0 * u(2))
    };
    // how much of a pixel is in a round, uneven shape
    let round = |p: DVec2, middle: DVec2, size: f64, soft: f64| {
        let d = p - middle;
        (((size * bumpy(d) - d.length()) / px.max(soft) + 0.5) as f32).clamp(0.0, 1.0)
    };
    c.fill(at, 1.4 * radius + px, rgb(MINE), |p| {
        0.9 * round(p, at, radius, 14.0)
    });
    if px > 24.0 {
        return;
    }
    let sun = DVec2::new(-0.707, 0.707);
    let turn = 6.3 * u(3);
    // the pit: the wall on the side of the sun is in the shadow
    let (pit, deep) = (to(turn, 0.3 * radius), 0.42 * radius);
    c.fill(pit, 1.4 * deep + px, rgb(PIT_EDGE), |p| {
        round(p, pit, deep, 3.0)
    });
    let low = pit - 0.14 * deep * sun;
    c.fill(low, 1.4 * deep + px, rgb(PIT), |p| {
        round(p, low, 0.74 * deep, 3.0)
    });
    for k in 0..3 + (u(4) * 3.0) as u32 {
        let middle = to(
            turn + 1.5 + 0.8 * f64::from(k) + 0.4 * u(10 + k),
            (0.45 + 0.35 * u(20 + k)) * radius,
        );
        let size = (0.13 + 0.09 * u(30 + k)) * radius;
        let shadow = middle - 0.35 * size * sun;
        c.fill(shadow, 1.4 * size + px, [0.0; 3], |p| {
            0.3 * round(p, shadow, size, 4.0)
        });
        let reach = DVec2::splat(1.4 * size + px);
        c.each(middle - reach, middle + reach, |p, o| {
            let light = 1.0 + 0.16 * ((p - middle).dot(sun) / size).clamp(-1.0, 1.0) as f32;
            let color = rgb(HEAP).map(|v| (v * light).min(1.0));
            paint::lay(o, color, round(p, middle, size, 2.0));
        });
    }
    // the shed of the miners
    let shed = to(turn - 1.3, 0.62 * radius);
    let half = DVec2::new(9.0, 0.0);
    let line = [shed - half, shed + half];
    let below = line.map(|p| p - 2.5 * sun);
    c.line(&below, 11.0, [0.0; 3], |_| 0.3);
    c.line(&line, 11.0, rgb(SHED), |_| 1.0);
}

/// Ground with houses on `r`, 0 to 1. A ruin has none.
pub fn buildings(s: &Scene, r: Region) -> Result<Field, NodeError> {
    let v = built(s, r)?;
    let w = r.w as usize;
    let v = pixels(r, s.cancel, |x, y| match v[y as usize * w + x as usize] {
        v if v > 0.0 && s.water.at(x, y) == Water::None => v,
        _ => 0.0,
    })?;
    Field::from_vec(FieldKind::Mask, r, 1, &v)
}

/// The built ground without a look at the water.
fn built(s: &Scene, r: Region) -> Result<Vec<f32>, NodeError> {
    let mut v = vec![0.0f32; r.pixel_count() as usize];
    for (i, t) in s.plan.towns.iter().enumerate() {
        if i % 64 == 0 {
            (s.cancel)()?;
        }
        if !t.ruin {
            t.cover(r, &mut v);
        }
    }
    Ok(v)
}

/// Ground in use as fields on `r`, 0 to 1.
pub fn fields(s: &Scene, r: Region) -> Result<Field, NodeError> {
    let (h, soil) = (s.history, &s.plan.soil);
    if h.places.is_empty() {
        return Ok(Field::new(FieldKind::Mask, r));
    }
    let houses = built(s, r)?;
    let w = r.w as usize;
    let pieces = 1.0 - up(r.px, 12.0, 30.0) as f32;
    let v = pixels_with(r, s.cancel, |x, y, last| {
        let p = r.pixel_center(i64::from(x), i64::from(y));
        let share = sample(&h.grid, &h.field_share, p);
        if share <= fields::LEAST
            || houses[y as usize * w + x as usize] > 0.0
            || s.water.at(x, y) != Water::None
            || soil.too_steep(s.height, r, x, y)
        {
            return 0.0;
        }
        let piece = if pieces > 0.0 && soil.piece(h, p, r.px, last).is_some() {
            pieces
        } else {
            0.0
        };
        piece + (1.0 - pieces) * share.min(1.0)
    })?;
    Field::from_vec(FieldKind::Mask, r, 1, &v)
}
