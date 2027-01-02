//! Lakes in Lava Flow (Stop at water): where they are, how the lava freezes in them, and where
//! the water is when the lava has stopped.
//!
//! Water Bodies comes after this node and decides where water is. Lava Flow decides where rock is.
//! Both must see the same level, so Lava Flow finds the lakes as Water Bodies does: with the
//! priority flood at S, and with its default limits. It does this two times:
//!
//! 1. [`Before::find`] on the ground without lava: the lakes that stop the lava ([`lake_zones`]).
//! 2. [`after`] on the ground with the lava: lava can close the way out of a lake or dam a
//!    valley. Lava below the final level is lake bed, so the masks end at this level. Water
//!    Bodies then sees no lava in the lake and needs no rule for it.
//!
//! A hollow with a vent does not stop the lava. When it is full of lava, nothing changes there; when
//! Water Bodies makes a lake of it, the masks end at the water. A lake that the lava nearly filled
//! becomes land, so that no ring of water and no dry pit stays.

use super::*;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use terrane_core::ops::flow::lava_pools::{
    ABOVE_M, DryRule, LAKE_MIN_AREA_KM2, LAKE_MIN_DEPTH_M, LAVA_INSIDE, dry_pools, dry_pools_by,
    is_level, lava_share, on_lava_island,
};
use terrane_core::ops::flow::priority_flood::{Flooded, Lake, NONE};

/// A hollow with at least this share of vent pixels is a crater.
const VENT_SHARE: f64 = 0.1;
/// A hollow that holds this share of an old one is the same hollow.
const SAME_SHARE: f64 = 0.25;
/// A lake whose widest place is less than this from its shore, in flow widths, can fill up.
const NARROW: f64 = 0.5;
/// In a wide lake the new land reaches at most this share of the way to the middle.
const MIDDLE_SHARE: f64 = 0.6;
/// No new land so close to the way out of a wide lake, in flow widths.
const OUTLET_FREE: f64 = 0.5;
/// A rest of a lake becomes land when it has at most this share of the old lake, and at most the
/// area of a square of one flow width.
const REST_SHARE: f64 = 0.25;
/// And when lava is on at least this share of its shore: a bay that lava only cuts off from a lake
/// stays water.
const REST_SHORE: f64 = 0.33;
/// With lava on this share of its shore the rest becomes land however small the old lake was: no
/// pond of steam stays in the middle of a flow. The same for a new pond that lava made.
const REST_CLOSED: f64 = 0.8;
/// A new pond with an area so close to the smallest lake (as shares of it) can be a lake in one
/// picture and dry in the next. With lava on [`POND_SHORE`] of its shore it becomes land.
const POND: [f64; 2] = [0.75, 1.5];
const POND_SHORE: f64 = 0.25;
/// Where the water leaves over lava, its level can differ a little in a finer picture: the lava
/// ends this far above the water, in flow thicknesses.
const GUARD: f64 = 0.1;
/// Ropes and blocks are never higher than this, in flow thicknesses.
const ROUGH: f64 = 0.7;
/// Water Bodies dries a hollow in level lava from a share of 0.8 on.
const CLOSED_SHARE: f64 = 0.6;
/// A hollow that lava made is dry ground only when it is clearly dry. Near the
/// limits of Water Bodies, ropes or a finer picture could turn it into water. Such a hollow is a
/// lake here, and then Water Bodies makes one in any case.
const CLEARLY_DRY: DryRule = DryRule {
    lava: (3, 4),
    bottom: -2.0,
    level: 0.9,
};
/// A lake is close to dry from this share of level lava around it on.
const NEARLY_DRY: DryRule = DryRule {
    lava: (1, 3),
    ..DryRule::WATER
};
/// Lava mask where Water Bodies must not count the lava: just below [`LAVA_INSIDE`].
pub(super) const WEAK: f32 = 0.45;
/// This far above the water the mask is weak (m): more than [`ABOVE_M`].
const WEAK_UP: f32 = ABOVE_M + 1.0;
/// Heat of a lake that became land.
pub(super) const FILLED_HEAT: f32 = 0.12;
/// A lake owns the ground around it up to this distance, in pixels of S.
const MARGIN: usize = 2;
/// Cells beside the way out without ropes: all cells that a sample there reads.
const CALM_CELLS: i64 = 2;

/// What [`draw`] says about a pixel: some lava, enough of it to hold water, lava for Water
/// Bodies, a lava lake.
pub(super) const SOME: u8 = 1;
pub(super) const HOLDS: u8 = 2;
pub(super) const LAVA: u8 = 4;
pub(super) const MOLTEN: u8 = 8;
/// How hot the lava is, from 0 to 3, in the two bits from this one on.
const HEAT_BIT: u32 = 4;
/// The heat from which these steps start.
const HEAT_STEPS: [f32; 3] = [0.15, 0.3, 0.5];

/// Bit of a pixel in [`Pools::id`]: on the line on which the water of a closed-in lake leaves.
const WAY_OUT: u16 = 1 << 15;
/// The most lakes at the lava: the numbers below [`WAY_OUT`].
const MOST_POOLS: usize = WAY_OUT as usize - 1;

/// The priority flood of the ground, with the sea as outlet.
fn flood(h: &[f32], grid: Grid, sea: f32) -> Result<Flooded, NodeError> {
    let sea = sea_cells(grid, h, sea);
    priority_flood(h, grid, &Outlets::edges_and_mask(&sea))
}

/// True when Water Bodies makes a lake of this hollow at its start values.
fn is_big(l: &Lake, px: f64) -> bool {
    l.max_depth() >= LAKE_MIN_DEPTH_M && f64::from(l.cells) * (px * px) >= LAKE_MIN_AREA_KM2 * 1e6
}

/// A hollow of the ground without lava.
#[derive(Clone, Debug)]
struct Hollow {
    level: f32,
    cells: u32,
    /// The pixel over which it runs out.
    outlet: u32,
    /// Lava comes out in it: it does not stop the lava.
    vent: bool,
}

/// The lakes of the ground without lava, at S.
pub(super) struct Before {
    region: Region,
    hollows: Vec<Hollow>,
    /// Per pixel of S the hollow (from 1; 0 is none).
    id: Vec<u16>,
    /// The vents mask at S.
    vents: Option<Vec<bool>>,
}

impl Before {
    /// Finds the lakes of `ground`. `r` is the grid of the solve with its `sources`.
    pub(super) fn find(
        ground: &Field,
        vents: Option<Vec<bool>>,
        sea: f32,
        (r, s, sources): (Region, &Settings, &[Source]),
    ) -> Result<Self, NodeError> {
        let region = ground.region;
        let fl = flood(ground.data(), Grid::of(&region)?, sea)?;
        let mut number = vec![0u16; fl.lakes.len() + 1];
        let mut hollows = Vec::new();
        let mut deepest = Vec::new();
        for l in fl.lakes.iter().filter(|l| is_big(l, region.px)) {
            if hollows.len() == usize::from(u16::MAX) {
                break;
            }
            hollows.push(Hollow {
                level: l.level,
                cells: l.cells,
                outlet: l.outlet,
                vent: false,
            });
            deepest.push(l.deepest as usize);
            number[l.id as usize] = hollows.len() as u16;
        }
        let id: Vec<u16> = fl.lake.iter().map(|l| number[*l as usize]).collect();
        drop(fl);
        let mut b = Before {
            region,
            hollows,
            id,
            vents,
        };
        let inside = b.vent_pixels(b.hollows.len(), |i| usize::from(b.id[i]));
        for ((h, n), d) in b.hollows.iter_mut().zip(inside).zip(deepest) {
            h.vent = f64::from(n) >= VENT_SHARE * f64::from(h.cells)
                || b.vents.as_ref().is_some_and(|v| v[d]);
        }
        let cells = cells_of(r, region, &b.id);
        let wired = b.vents.is_some();
        let w = r.w as usize;
        // without a vents mask the crater at the top of the cone is close to the start
        let reach = if wired { 0.0 } else { s.width / r.px };
        let m = reach.ceil() as i64;
        for &c in sources.iter().flat_map(|s| &s.cells) {
            let (x, y) = ((c as usize % w) as i64, (c as usize / w) as i64);
            let round = square(m).filter(|(a, b)| (a * a + b * b) as f64 <= reach * reach);
            for (x, y) in round.map(|(dx, dy)| (x + dx, y + dy)) {
                if x < 0 || y < 0 || x >= w as i64 || y >= i64::from(r.h) {
                    continue;
                }
                let (id, half) = cells[y as usize * w + x as usize];
                if id != 0 && (half || !wired) {
                    b.hollows[usize::from(id) - 1].vent = true;
                }
            }
        }
        Ok(b)
    }

    /// The vent pixels of `n` hollows; `id` is the hollow of a pixel, from 1.
    fn vent_pixels(&self, n: usize, id: impl Fn(usize) -> usize) -> Vec<u32> {
        let mut count = vec![0u32; n];
        for i in self
            .vents
            .iter()
            .flat_map(|v| (0..v.len()).filter(|i| v[*i]))
        {
            if id(i) != 0 {
                count[id(i) - 1] += 1;
            }
        }
        count
    }

    /// The lake of hollow number `id`; `None` for 0 and for a hollow with a vent.
    fn lake(&self, id: u16) -> Option<&Hollow> {
        let h = self.hollows.get(usize::from(id).checked_sub(1)?)?;
        (!h.vent).then_some(h)
    }
}

/// The offsets of a square of `2 m + 1` cells.
fn square(m: i64) -> impl Iterator<Item = (i64, i64)> {
    (-m..=m).flat_map(move |b| (-m..=m).map(move |a| (a, b)))
}

/// For each cell of `r`, a block of pixels of `fine`: the most frequent number that is not 0, and
/// whether it is on at least half of the pixels.
fn cells_of(r: Region, fine: Region, id: &[u16]) -> Vec<(u16, bool)> {
    let k = (r.px / fine.px).round().max(1.0) as i64;
    let ([cx, cy], [fx, fy]) = (r.world_px(), fine.world_px());
    let (w, fw, fh) = (r.w as usize, i64::from(fine.w), i64::from(fine.h));
    let range = |c: i64, f: i64, n: i64| (c * k - f).max(0)..((c + 1) * k - f).min(n);
    par::map_chunks(r.h as usize, CHUNK_ROWS, |rows| {
        let mut out = Vec::with_capacity(rows.len() * w);
        let mut found: Vec<u16> = Vec::new();
        for y in rows {
            for x in 0..w {
                found.clear();
                let mut all = 0;
                for v in range(cy + y as i64, fy, fh) {
                    for u in range(cx + x as i64, fx, fw) {
                        all += 1;
                        let i = id[(v * fw + u) as usize];
                        if i != 0 {
                            found.push(i);
                        }
                    }
                }
                found.sort_unstable();
                let mut best = (0, 0);
                for g in found.chunk_by(|a, b| a == b) {
                    if g.len() > best.1 {
                        best = (g[0], g.len());
                    }
                }
                out.push((best.0, best.1 > 0 && 2 * best.1 >= all));
            }
        }
        out
    })
    .concat()
}

/// Makes the lakes stop the lava, as [`sea_zones`] does for the sea. `ground` is the smooth ground
/// of the solve. In a wide lake the new land ends before the middle, and the way out stays open.
/// A narrow lake can fill up, and the lava runs on.
pub(super) fn lake_zones(
    b: &Before,
    r: Region,
    s: &Settings,
    ground: &[f32],
    g: &mut Ground,
) -> Result<(), NodeError> {
    let lakes: Vec<u16> = (cells_of(r, b.region, &b.id).into_iter().zip(&g.zone))
        .map(|((id, half), z)| {
            let lake = half && !z.is_sea() && b.lake(id).is_some();
            if lake { id } else { 0 }
        })
        .collect();
    if lakes.iter().all(|l| *l == 0) {
        return Ok(());
    }
    let (w, h) = (g.w, g.h);
    let band = 2.0 * SHELF_REACH * s.width;
    let shore = distance_to(r, band, |i| {
        lakes[i] == 0 || around(w, h, i).any(|j| lakes[j] != 0 && lakes[j] != lakes[i])
    })?;
    let mut radius = vec![0.0f64; b.hollows.len() + 1];
    for (l, d) in lakes.iter().zip(&shore) {
        let v = &mut radius[usize::from(*l)];
        *v = v.max(f64::from(*d));
    }
    let deepest = (SHELF_THICKNESS * s.thickness).min(SHELF_WIDTH * s.width);
    let freeboard = FREEBOARD * s.thickness;
    let fw = b.region.w;
    for i in 0..ground.len() {
        let Some(lake) = b.lake(lakes[i]) else {
            continue;
        };
        let level = f64::from(lake.level);
        let depth = (level - f64::from(ground[i])).max(0.0);
        let radius = radius[usize::from(lakes[i])];
        let shelf = if radius < NARROW * s.width {
            depth <= deepest
        } else {
            let at = r.pixel_center((i % w) as i64, (i / w) as i64);
            let out =
                (b.region).pixel_center(i64::from(lake.outlet % fw), i64::from(lake.outlet / fw));
            let reach = (SHELF_REACH * s.width).min(MIDDLE_SHARE * radius);
            let lobe = f64::from(g.critical[i]) / (0.3 * s.thickness);
            let far = f64::from(shore[i]) / reach;
            depth / deepest + far * far <= lobe.min(1.8)
                && (at - out).length() > OUTLET_FREE * s.width
        };
        if shelf {
            g.zone[i] = Zone::LakeShelf;
            g.fill[i] = (depth + freeboard) as f32;
            let ground = f64::from(ground[i]);
            g.bed[i] = ground + SHELF_BUMPS * (g.bed[i] - ground);
            g.critical[i] *= SHELF_SOFT;
        } else {
            g.zone[i] = Zone::LakeDeep;
            g.bed[i] = level;
        }
    }
    Ok(())
}

/// One lake beside the lava, for the tile phase.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pool {
    /// The height of the water (m).
    pub level: f32,
    /// Lava below this is under water (m): the level, or a little more.
    pub line: f32,
    pub kind: PoolKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PoolKind {
    Water,
    /// Water with much level lava beside it: the lava mask at the shore is [`WEAK`].
    Quiet,
    /// The lava filled it: level rock.
    Filled,
}

/// The lakes beside the lava.
#[derive(Clone, Debug)]
pub struct Pools {
    /// The grid S.
    pub region: Region,
    pub table: Vec<Pool>,
    /// Per pixel of S the pool (from 1; 0 is none) that it belongs to. Without this map lava on
    /// the far side of a dam, which is lower than the lake, would count as under water. With the
    /// bit [`WAY_OUT`] the lava mask of the pixel is at most [`WEAK`].
    pub id: Vec<u16>,
}

impl Pools {
    /// The lake that a world point belongs to, and whether the way out of a lake goes over it.
    #[inline]
    pub(super) fn at(&self, p: DVec2) -> (Option<Pool>, bool) {
        let q = ((p - self.region.origin) / self.region.px).floor();
        let (w, h) = (f64::from(self.region.w), f64::from(self.region.h));
        if q.x < 0.0 || q.y < 0.0 || q.x >= w || q.y >= h {
            return (None, false);
        }
        let id = self.id[q.y as usize * self.region.w as usize + q.x as usize];
        let pool = usize::from(id & !WAY_OUT).checked_sub(1);
        (pool.map(|k| self.table[k]), id & WAY_OUT != 0)
    }
}

/// The lakes after the lava stopped.
pub(super) struct After {
    pub(super) pools: Pools,
    /// Per cell of the solve the pool with water on at least half of it (from 1; 0 is none).
    pub(super) wet: Vec<u16>,
    /// Cells at the way out of a lake over lava: no ropes, so the level stays.
    pub(super) calm: Vec<bool>,
}

/// What happens to a hollow of the ground with the lava.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    /// Nothing changes here.
    Free,
    /// A lake that no lava touches.
    Far,
    Lake,
    Fill,
}

/// Grows the set by 2 pixels in all directions.
fn grow(set: &mut [bool], grid: Grid) {
    let (w, h) = (grid.w as usize, grid.h as usize);
    for _ in 0..MARGIN {
        let old = set.to_vec();
        for (i, v) in set.iter_mut().enumerate() {
            let x = i % w;
            *v = old[i] || (x > 0 && old[i - 1]) || (x + 1 < w && old[i + 1]);
        }
        let old = set.to_vec();
        for (i, v) in set.iter_mut().enumerate() {
            let y = i / w;
            *v = old[i] || (y > 0 && old[i - w]) || (y + 1 < h && old[i + w]);
        }
    }
}

/// The second flood: finds the lakes on `top`, the smooth ground with the lava at S, and decides
/// what the water does to the lava. `lava` holds the flags of [`draw`]. `None` when no lava is
/// at a lake.
pub(super) fn after(
    b: &Before,
    r: Region,
    s: &Settings,
    sea: f32,
    sources: &[Source],
    (mut top, mut lava): (Vec<f32>, Vec<u8>),
) -> Result<Option<After>, NodeError> {
    let region = b.region;
    let grid = Grid::of(&region)?;
    let n = top.len();
    // lava under the sea is sea bed
    let wet = sea_cells(grid, &top, sea);
    for (l, _) in lava.iter_mut().zip(&wet).filter(|(_, w)| **w) {
        *l = 0;
    }
    let fl = priority_flood(&top, grid, &Outlets::edges_and_mask(&wet))?;
    drop(wet);
    let count = fl.lakes.len();
    let (fate, guard) = fates(b, r, s, sources, (&top, &lava), &fl);

    // without ropes: the lava over which a lake runs out
    let mut calm = vec![false; r.w as usize * r.h as usize];
    let mut is_calm = false;
    let to_cell = |i: u32| {
        let (x, y) = grid.xy(i);
        let q = (region.pixel_center(i64::from(x), i64::from(y)) - r.origin) / r.px;
        (q.x.floor() as i64, q.y.floor() as i64)
    };
    let rough = (ROUGH * s.thickness) as f32;
    for l in (fl.lakes.iter().zip(&fate))
        .filter_map(|(l, f)| (matches!(f, Fate::Far | Fate::Lake)).then_some(l))
    {
        let mut i = l.outlet;
        while i != NONE && fl.filled[i as usize] > l.level - rough {
            if (0..8).any(|k| {
                grid.neighbour(i, k)
                    .is_some_and(|j| lava[j as usize] & SOME != 0)
            }) {
                is_calm = true;
                let (x, y) = to_cell(i);
                for (a, b) in square(CALM_CELLS) {
                    let (x, y) = (x + a, y + b);
                    if x >= 0 && y >= 0 && x < i64::from(r.w) && y < i64::from(r.h) {
                        calm[(y * i64::from(r.w) + x) as usize] = true;
                    }
                }
            }
            i = fl.parent[i as usize];
        }
    }

    // the table of the pools
    let mut number = vec![0u16; count + 1];
    let mut table: Vec<Pool> = Vec::new();
    for ((l, f), guard) in fl.lakes.iter().zip(&fate).zip(&guard) {
        if !matches!(f, Fate::Lake | Fate::Fill) || table.len() == MOST_POOLS {
            continue;
        }
        let up = if *guard { GUARD * s.thickness } else { 0.0 };
        table.push(Pool {
            level: l.level,
            line: l.level + up as f32,
            kind: if *f == Fate::Fill {
                PoolKind::Filled
            } else {
                PoolKind::Water
            },
        });
        number[l.id as usize] = table.len() as u16;
    }
    if table.is_empty() && !is_calm {
        return Ok(None);
    }
    let mut id: Vec<u16> = fl.lake.iter().map(|l| number[*l as usize]).collect();
    let wet_id: Vec<u16> = (id.iter())
        .map(|i| match table.get(usize::from(*i).wrapping_sub(1)) {
            Some(p) if p.kind == PoolKind::Water => *i,
            _ => 0,
        })
        .collect();
    let wet = (cells_of(r, region, &wet_id).into_iter())
        .map(|(id, half)| if half { id } else { 0 })
        .collect();
    drop(wet_id);
    // the ground around a lake belongs to it where the lake would reach it if it were lower
    let mut from: Vec<u32> = (0..n as u32).filter(|i| id[*i as usize] != 0).collect();
    for _ in 0..MARGIN {
        let mut next = Vec::new();
        for &i in &from {
            let l = id[i as usize];
            for j in (0..8).filter_map(|k| grid.neighbour(i, k)) {
                let ju = j as usize;
                if id[ju] == 0
                    && fl.lake[ju] == 0
                    && fl.filled[ju] >= table[usize::from(l) - 1].level
                {
                    id[ju] = l;
                    next.push(j);
                }
            }
        }
        from = next;
    }
    drop(from);

    // Would Water Bodies dry a lake that must stay? It looks at the level lava around it.
    for i in 0..n {
        if id[i] == 0 {
            continue;
        }
        let p = table[usize::from(id[i]) - 1];
        if p.kind == PoolKind::Filled {
            if fl.lake[i] != 0 {
                (top[i], lava[i]) = (p.level, LAVA);
            }
        } else if top[i] < p.line {
            lava[i] = 0;
        }
    }
    let mut is_lava: Vec<bool> = lava.iter().map(|l| l & LAVA != 0).collect();
    let pool: Vec<u32> = (fl.lake.iter())
        .map(|l| {
            if *l != 0 && fate[*l as usize - 1] == Fate::Lake {
                *l
            } else {
                0
            }
        })
        .collect();
    let pools = (&pool[..], count);
    let many = lava_share(NEARLY_DRY, &top, &is_lava, pools, &fl.filled, grid);
    let other: Vec<bool> = fate.iter().map(|f| *f != Fate::Lake).collect();
    let closed = on_lava_island(&is_lava, &pool, &other, grid, |shore| {
        is_level(&top, shore, CLOSED_SHARE)
    });
    for l in &fl.lakes {
        let (k, p) = (l.id as usize - 1, usize::from(number[l.id as usize]));
        if p != 0 && fate[k] == Fate::Lake && (many[k] || closed[k]) {
            table[p - 1].kind = PoolKind::Quiet;
        }
    }
    if closed.contains(&true) {
        // the lava at the shore of these lakes is weak now
        for (i, l) in is_lava.iter_mut().enumerate().filter(|(i, _)| id[*i] != 0) {
            let p = table[usize::from(id[i]) - 1];
            *l &= p.kind != PoolKind::Quiet || top[i] >= p.line + WEAK_UP;
        }
        let (w, h) = (grid.w, grid.h);
        let edge = (0..w).flat_map(|x| [grid.index(x, 0), grid.index(x, h - 1)]);
        let edge = edge.chain((0..h).flat_map(|y| [grid.index(0, y), grid.index(w - 1, y)]));
        let mut open = vec![false; n];
        open_from(edge.collect(), &is_lava, &mut open, grid);
        let (mut seen, mut line) = (vec![NONE; n], Vec::new());
        for l in fl.lakes.iter().filter(|l| closed[l.id as usize - 1]) {
            let work = (&mut open[..], &mut seen[..]);
            way_out(l.deepest, (&mut is_lava, &lava), work, grid, &mut line);
            for i in &line {
                id[*i as usize] |= WAY_OUT;
            }
        }
    }
    Ok(Some(After {
        pools: Pools { region, table, id },
        wet,
        calm,
    }))
}

/// Opens closed-in ground: finds the line from pixel `start` over lava to the ground that is joined
/// to the edge of the map (`open`), and puts it into `line`. The line is as short as it can be and
/// goes around hot lava. `seen` is work space and stays empty (all [`NONE`]).
fn way_out(
    start: u32,
    (is_lava, lava): (&mut [bool], &[u8]),
    (open, seen): (&mut [bool], &mut [u32]),
    grid: Grid,
    line: &mut Vec<u32>,
) {
    line.clear();
    let mut found = vec![start];
    let mut next = BinaryHeap::from([Reverse((0u32, start))]);
    seen[start as usize] = start;
    while let Some(Reverse((cost, i))) = next.pop() {
        if open[i as usize] {
            let mut i = i;
            while i != start {
                if is_lava[i as usize] {
                    is_lava[i as usize] = false;
                    line.push(i);
                }
                i = seen[i as usize];
            }
            break;
        }
        for j in (0..8).filter_map(|k| grid.neighbour(i, k)) {
            let ju = j as usize;
            if seen[ju] == NONE {
                seen[ju] = i;
                found.push(j);
                let step = if is_lava[ju] {
                    2 << ((lava[ju] >> HEAT_BIT) & 3)
                } else {
                    0
                };
                next.push(Reverse((cost.saturating_add(step), j)));
            }
        }
    }
    for i in found {
        seen[i as usize] = NONE;
    }
    if !line.is_empty() {
        open_from(vec![start], is_lava, open, grid);
    }
}

/// Adds all ground without lava that is joined to `from` to `open`.
fn open_from(mut from: Vec<u32>, is_lava: &[bool], open: &mut [bool], grid: Grid) {
    while let Some(i) = from.pop() {
        if !is_lava[i as usize] && !std::mem::replace(&mut open[i as usize], true) {
            from.extend((0..8).filter_map(|k| grid.neighbour(i, k)));
        }
    }
}

/// The fate of each hollow of `fl`, and whether its water runs out over lava.
fn fates(
    b: &Before,
    r: Region,
    s: &Settings,
    sources: &[Source],
    (top, lava): (&[f32], &[u8]),
    fl: &Flooded,
) -> (Vec<Fate>, Vec<bool>) {
    let (px, grid, count) = (b.region.px, fl.grid, fl.lakes.len());
    // does lava touch the hollow, and which old hollows does it hold?
    let mut touched = vec![false; count];
    {
        let mut near: Vec<bool> = lava.iter().map(|l| l & SOME != 0).collect();
        grow(&mut near, grid);
        for (l, _) in fl.lake.iter().zip(near).filter(|(l, n)| **l != 0 && *n) {
            touched[*l as usize - 1] = true;
        }
    }
    let mut shared: BTreeMap<(u32, u16), u32> = BTreeMap::new();
    let mut run = ((0, 0), 0);
    for key in (fl.lake.iter().copied().zip(b.id.iter().copied())).chain([(0, 0)]) {
        if key == run.0 {
            run.1 += 1;
            continue;
        }
        if run.0.0 != 0 && run.0.1 != 0 {
            *shared.entry(run.0).or_default() += run.1;
        }
        run = (key, 1);
    }
    let vents = b.vent_pixels(count, |i| fl.lake[i] as usize);
    // the pixels in old lakes, the largest part of an old lake in it, a part of an old crater
    #[derive(Clone, Copy, Default)]
    struct Old {
        pixels: u32,
        most: (u32, u32),
        is_lake: bool,
        is_vent: bool,
    }
    let mut old = vec![Old::default(); count];
    for ((l, id), n) in shared {
        let (o, h) = (&mut old[l as usize - 1], &b.hollows[usize::from(id) - 1]);
        let same = f64::from(n) >= SAME_SHARE * f64::from(h.cells);
        if h.vent {
            let own = f64::from(fl.lakes[l as usize - 1].cells);
            o.is_vent |= same && f64::from(n) >= VENT_SHARE * own;
        } else {
            o.pixels += n;
            o.is_lake |= same;
            if n > o.most.0 {
                o.most = (n, h.cells);
            }
        }
    }
    let mut vent = vec![false; count];
    for (k, l) in fl.lakes.iter().enumerate() {
        old[k].is_lake |= 2 * old[k].pixels >= l.cells;
        vent[k] = old[k].is_vent
            || f64::from(vents[k]) >= VENT_SHARE * f64::from(l.cells)
            || b.vents.as_ref().is_some_and(|v| v[l.deepest as usize]);
    }
    let origin = b.region.origin;
    for &c in sources.iter().flat_map(|s| &s.cells) {
        let p = r.pixel_center(i64::from(c % r.w), i64::from(c / r.w));
        let q = ((p - origin) / px).floor();
        let (x, y) = (q.x.max(0.0) as u32, q.y.max(0.0) as u32);
        let l = fl.lake[grid.index(x.min(grid.w - 1), y.min(grid.h - 1)) as usize];
        if l != 0 && !old[l as usize - 1].is_lake {
            vent[l as usize - 1] = true;
        }
    }
    let is_lava: Vec<bool> = lava.iter().map(|l| l & LAVA != 0).collect();
    // the small crater in a caldera
    if lava.iter().any(|l| l & MOLTEN != 0) {
        let skip: Vec<bool> = (0..count).map(|k| vent[k] || !touched[k]).collect();
        let island = on_lava_island(&is_lava, &fl.lake, &skip, grid, |shore| {
            let molten = shore.iter().filter(|i| lava[**i as usize] & MOLTEN != 0);
            2 * molten.count() >= shore.len()
        });
        vent.iter_mut().zip(island).for_each(|(v, i)| *v |= i);
    }
    let area = |k: usize| f64::from(fl.lakes[k].cells) * px * px;
    let pond: Vec<bool> = (0..count)
        .map(|k| {
            let share = area(k) / (LAKE_MIN_AREA_KM2 * 1e6);
            (POND[0]..=POND[1]).contains(&share) && fl.lakes[k].max_depth() >= LAKE_MIN_DEPTH_M
        })
        .collect();
    // a crater is dry when it is full of lava, and has water when Water Bodies makes a lake of it
    let asked = |k: usize| {
        let new = vent[k] || !old[k].is_lake;
        new && touched[k] && (is_big(&fl.lakes[k], px) || pond[k])
    };
    let mut dry = if (0..count).any(asked) {
        let pools = (&fl.lake[..], count);
        dry_pools_by(CLEARLY_DRY, top, &is_lava, pools, &fl.filled, grid)
    } else {
        vec![false; count]
    };
    // for a crater the rule of Water Bodies counts as it is
    if (0..count).any(|k| asked(k) && vent[k] && !dry[k]) {
        let water = dry_pools(top, &is_lava, (&fl.lake, count), &fl.filled, grid);
        for k in (0..count).filter(|k| vent[*k]) {
            dry[k] = water[k];
        }
    }
    // the sides of pixels at the shore of each lake, and those with lava
    let mut shore = vec![[0u32; 2]; count];
    for i in 0..fl.lake.len() {
        let l = fl.lake[i];
        if l == 0 || !touched[l as usize - 1] {
            continue;
        }
        for j in (0..4).filter_map(|k| grid.neighbour(i as u32, k)) {
            if fl.lake[j as usize] != l {
                let n = &mut shore[l as usize - 1];
                n[0] += 1;
                n[1] += u32::from(lava[j as usize] & SOME != 0);
            }
        }
    }
    let mut fate = vec![Fate::Free; count];
    let mut over_lava = vec![false; count];
    for (k, l) in fl.lakes.iter().enumerate() {
        let big = is_big(l, px);
        let on_shore = |share: f64| f64::from(shore[k][1]) >= share * f64::from(shore[k][0]);
        let small = area(k) <= s.width * s.width;
        fate[k] = match (vent[k], touched[k], old[k].is_lake) {
            (true, true, _) if big && !dry[k] => Fate::Lake,
            (true, ..) => Fate::Free,
            (_, false, _) if big => Fate::Far,
            (_, false, _) => Fate::Free,
            (_, _, true) => {
                let (_, whole) = old[k].most;
                let closed = on_shore(REST_SHORE);
                let rest = small
                    && (f64::from(l.cells) <= REST_SHARE * f64::from(whole)
                        || on_shore(REST_CLOSED));
                match (big, closed && (rest || !big)) {
                    (_, true) => Fate::Fill,
                    (true, _) => Fate::Lake,
                    _ => Fate::Free,
                }
            }
            _ if dry[k] => Fate::Free,
            _ if pond[k] && on_shore(POND_SHORE) => Fate::Fill,
            _ if big && small && on_shore(REST_CLOSED) => Fate::Fill,
            _ if big => Fate::Lake,
            _ => Fate::Free,
        };
        over_lava[k] = (0..8)
            .filter_map(|d| grid.neighbour(l.outlet, d))
            .chain([l.outlet])
            .any(|i| lava[i as usize] & HOLDS != 0);
    }
    (fate, over_lava)
}

/// The smooth ground with the lava at S as the tile phase draws it, but without ropes and water,
/// and the flags of each pixel.
pub(super) fn draw(
    st: &LavaState,
    s: &Settings,
    bed: &Field,
) -> Result<(Vec<f32>, Vec<u8>), NodeError> {
    let r = bed.region;
    let s = Settings {
        roughness: 0.0,
        ..*s
    };
    let surface = Surface::new(&s, st.region.px, r.px)?;
    let w = r.w as usize;
    let n = bed.data().len();
    let (mut top, mut lava) = (vec![0.0f32; n], vec![0u8; n]);
    let mut rows: Vec<_> = top.chunks_mut(w).zip(lava.chunks_mut(w)).collect();
    par::for_each_mut(
        &mut rows,
        || (),
        |(), y, (top, lava)| {
            for x in 0..w {
                let b = bed.data()[y * w + x];
                let p = r.pixel_center(x as i64, y as i64);
                let [v, mask, heat, _] = lava_at(st, &s, &surface, p, b);
                let mut flags = 0;
                if mask > 0.0 {
                    flags |= SOME;
                    flags |= if mask >= 0.05 { HOLDS } else { 0 };
                    flags |= if mask >= LAVA_INSIDE { LAVA } else { 0 };
                    flags |= if st.lake_depth(p, b) > 0.0 { MOLTEN } else { 0 };
                    let hot = HEAT_STEPS.iter().filter(|s| heat >= **s).count() as u8;
                    flags |= hot << HEAT_BIT;
                }
                top[x] = b + v;
                lava[x] = flags;
            }
        },
    );
    drop(rows);
    Ok((top, lava))
}

impl Pool {
    /// What the lake does to thickness, mask and heat of a point with the ground at `bed`.
    /// True when the point is under water.
    #[inline]
    pub(super) fn cut(self, bed: f32, out: &mut [f32; 4]) -> bool {
        let top = bed + out[0];
        match self.kind {
            PoolKind::Filled if top < self.level => {
                out[0] = self.level - bed;
                out[1] = 1.0;
                out[2] = out[2].max(FILLED_HEAT);
            }
            PoolKind::Water | PoolKind::Quiet if top < self.line => {
                (out[1], out[2]) = (0.0, 0.0);
                return true;
            }
            PoolKind::Quiet if top < self.line + WEAK_UP => out[1] = out[1].min(WEAK),
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{RIM, cone, crater, field, isle, state, tile, whole, with_sea};
    use super::*;
    use terrane_core::eval::threads::EvalPool;
    use terrane_core::params::ParamValue;

    /// A round bowl with a flat floor.
    fn bowl(h: f64, (x, y): (f64, f64), at: (f64, f64), radius: f64, floor: f64) -> f64 {
        let d = fmath::hypot64(x - at.0, y - at.1) / radius;
        h.min(floor + 500.0 * (d - 0.6).max(0.0))
    }

    /// [`cone`] with a large lake on the lower side, in the south.
    fn lake_cone(x: f64, y: f64) -> f64 {
        bowl(cone(x, y), (x, y), (8192.0, 4700.0), 1400.0, 520.0)
    }

    fn long() -> Params {
        with_sea(true).with("runny", ParamValue::Float(0.8))
    }

    fn off(p: &Params) -> Params {
        p.clone().with("stop_at_sea", ParamValue::Bool(false))
    }

    /// The level of the water in the hollow at a point, on `height` in the region `r`.
    fn level_at(height: &[f32], r: Region, at: (f64, f64)) -> f32 {
        let fl = flood(height, Grid::of(&r).unwrap(), 0.0).unwrap();
        let q = ((DVec2::new(at.0, at.1) - r.origin) / r.px).floor();
        fl.filled[q.y as usize * r.w as usize + q.x as usize]
    }

    fn same(a: &[Vec<f32>; 6], b: &[Vec<f32>; 6]) -> bool {
        let bits = |v: &[f32]| v.iter().map(|v| v.to_bits()).collect::<Vec<u32>>();
        a.iter().zip(b).all(|(a, b)| bits(a) == bits(b))
    }

    /// Per pixel the lake that Water Bodies makes of `height` at its start values (0 = none), its
    /// level, and the hollows that it keeps dry because of `lava`.
    fn water(height: &[f32], lava: &[f32], r: Region) -> (Vec<u32>, Vec<f32>, usize) {
        let grid = Grid::of(&r).unwrap();
        let fl = flood(height, grid, 0.0).unwrap();
        let lava: Vec<bool> = lava.iter().map(|l| *l >= LAVA_INSIDE).collect();
        let dry = dry_pools(height, &lava, (&fl.lake, fl.lakes.len()), &fl.filled, grid);
        let n = (fl.lakes.iter().zip(&dry))
            .filter(|(l, d)| **d && is_big(l, r.px))
            .count();
        let lake = (fl.lake.iter())
            .map(|l| match l.checked_sub(1).map(|l| l as usize) {
                Some(k) if is_big(&fl.lakes[k], r.px) && !dry[k] => *l,
                _ => 0,
            })
            .collect();
        (lake, fl.filled, n)
    }

    /// No lava in a lake of Water Bodies, and none lower than the water right beside it.
    fn no_dry_pit(out: &[Vec<f32>; 6], r: Region) {
        let (lake, level, _) = water(&out[1], &out[2], r);
        let grid = Grid::of(&r).unwrap();
        for i in 0..lake.len() {
            if lake[i] != 0 {
                assert_eq!(out[2][i], 0.0, "lava in the lake");
            } else if out[2][i] > 0.0 {
                for j in (0..8).filter_map(|k| grid.neighbour(i as u32, k)) {
                    let j = j as usize;
                    assert!(
                        lake[j] == 0 || out[1][i] >= level[j] - 0.01,
                        "lava at {} beside water at {}",
                        out[1][i],
                        level[j]
                    );
                }
            }
        }
    }

    #[test]
    fn lava_stops_at_a_lake_and_makes_a_little_land() {
        let (p, r) = (long(), whole(512));
        let st = state(512, &p, lake_cone, Some(&crater));
        let b = st.budget;
        let lost = (st.volume_m3 + b.left + b.water - b.fed).abs() / b.fed;
        assert!(lost < 1e-9 && b.water > 0.0, "{lost} {}", b.water);
        let out = tile(&st, &p, r, lake_cone);
        let level = level_at(&out[0], r, (8192.0, 4700.0));
        // the way out is free: the level stays
        assert_eq!(level_at(&out[1], r, (8192.0, 4700.0)), level);
        no_dry_pit(&out, r);
        let [bed, height, lava, heat, _, steam] = &out;
        let (mut land, mut tall, mut hot) = (0, 0.0f32, 0);
        let inside = |i: usize| {
            let p = r.pixel_center((i % r.w as usize) as i64, (i / r.w as usize) as i64);
            (p - DVec2::new(8192.0, 4700.0)).length() < 1500.0
        };
        for i in (0..bed.len()).filter(|i| inside(*i)) {
            if height[i] < level {
                assert!(bed[i] >= level || (lava[i] == 0.0 && heat[i] == 0.0));
            } else if bed[i] < level {
                land += 1;
                tall = tall.max(height[i] - level);
            }
            hot += usize::from(steam[i] > 0.3);
        }
        assert!(land > 60, "{land} pixels of new land");
        assert!(tall < 4.0 * 25.0, "{tall}");
        assert!(hot > 30, "{hot} pixels of steam");

        // with the setting off a dry pit lies in the lake
        let p = off(&p);
        let st = state(512, &p, lake_cone, Some(&crater));
        assert!(st.shore.is_none() && st.budget.water == 0.0);
        let [_, height, lava, ..] = tile(&st, &p, r, lake_cone);
        let pit = (height.iter().zip(&lava).enumerate())
            .filter(|(i, (h, l))| inside(*i) && **h < level - 5.0 && **l > 0.5);
        assert!(pit.count() > 300);
    }

    #[test]
    fn a_lake_that_no_lava_reaches_changes_nothing() {
        let far = |x: f64, y: f64| bowl(cone(x, y), (x, y), (1800.0, 1800.0), 1100.0, 60.0);
        let r = whole(256);
        let p = long().with("length", ParamValue::Float(2500.0));
        let st = state(256, &p, far, Some(&crater));
        assert!(st.shore.is_none() && st.volume_m3 > 0.0);
        let off = off(&p);
        let old = state(256, &off, far, Some(&crater));
        assert!(same(&tile(&st, &p, r, far), &tile(&old, &off, r, far)));
    }

    #[test]
    fn the_level_is_that_of_the_fine_grid() {
        // the way out is one pixel wide, and a cell of the solve has 4 x 4 pixels
        let gorge = |x: f64, y: f64| {
            let h = lake_cone(x, y);
            if (8192.0..8208.0).contains(&x) && y < 4700.0 {
                h.min(600.0 + 0.01 * (y - 4700.0))
            } else {
                h
            }
        };
        let p = long().with("width", ParamValue::Float(600.0));
        let r = whole(1024);
        let st = state(1024, &p, gorge, Some(&crater));
        assert!(st.region.px >= 4.0 * r.px);
        let out = tile(&st, &p, r, gorge);
        let level = level_at(&out[1], r, (8192.0, 4700.0));
        assert!(level < 620.0, "{level}");
        let pools = st.shore.unwrap().pools.unwrap();
        assert!(pools.table.iter().any(|p| p.level == level));
    }

    /// The hollows that [`Before`] finds on `h`, as `(level, vent)`.
    fn hollows(
        h: impl Fn(f64, f64) -> f64,
        vents: Option<&dyn Fn(f64, f64) -> f64>,
        start: (f64, f64),
    ) -> Vec<(f32, bool)> {
        let r = whole(512);
        let p = Params::normalize(SPEC.params, &Params::new()).unwrap();
        let s = Settings::from_params(&p, 0).unwrap();
        let ground = field(FieldKind::Height, r, h);
        let q = ((DVec2::new(start.0, start.1) - r.origin) / r.px).floor();
        let src = Source {
            cells: vec![q.y as u32 * r.w + q.x as u32],
            volume: 1.0,
            rate: 1.0,
            start: 0.0,
            age: 0.0,
        };
        let vents = vents.map(|v| {
            let m = field(FieldKind::Mask, r, v);
            m.data().iter().map(|v| *v >= 0.5).collect()
        });
        let b = Before::find(&ground, vents, 0.0, (r, &s, &[src])).unwrap();
        b.hollows.iter().map(|h| (h.level, h.vent)).collect()
    }

    #[test]
    fn a_hollow_with_a_vent_is_no_lake() {
        let at = (8192.0, 8192.0);
        let rim = (8192.0, 8192.0 - RIM - 50.0);
        assert!(matches!(hollows(cone, Some(&crater), rim)[..], [(_, true)]));
        // a vent far away, one pixel of a vent at the shore, and a tenth of the hollow
        let spot = |x: f64, y: f64, r: f64| {
            f64::from(u8::from(fmath::hypot64(x - 8192.0, y - 7700.0) < r))
        };
        assert!(!hollows(cone, Some(&|_, _| 0.0), (100.0, 100.0))[0].1);
        assert!(!hollows(cone, Some(&|x, y| spot(x, y, 20.0)), (100.0, 100.0))[0].1);
        assert!(hollows(cone, Some(&|x, y| spot(x, y, 250.0)), (100.0, 100.0))[0].1);
        // the lava comes out in it
        assert!(hollows(cone, Some(&|_, _| 0.0), at)[0].1);
        // no wire: the crater beside the highest point, but not a lake far below
        assert!(hollows(cone, None, rim)[0].1);
        assert!(!hollows(cone, None, (8192.0, 8192.0 - RIM - 600.0))[0].1);
    }

    #[test]
    fn a_small_lake_becomes_land() {
        let at = (8192.0, 5900.0);
        let small = |x: f64, y: f64| {
            let h = cone(x, y);
            bowl(h, (x, y), at, 170.0, cone(at.0, at.1) - 110.0)
        };
        let r = whole(1024);
        let p = long().with("flows", ParamValue::Int(1));
        let st = state(1024, &p, small, Some(&crater));
        let out = tile(&st, &p, r, small);
        let (before, after) = (level_at(&out[0], r, at), level_at(&out[1], r, at));
        let q = ((DVec2::new(at.0, at.1) - r.origin) / r.px).floor();
        let i = q.y as usize * r.w as usize + q.x as usize;
        assert!(out[0][i] < before - 15.0, "{} {before}", out[0][i]);
        assert!(out[1][i] >= before && out[1][i] >= after - 0.5);
        assert!(out[2][i] == 1.0 && out[5][i] == 0.0);
        // the lava runs on
        let w = r.w as usize;
        let below = (0..out[2].len())
            .any(|j| (j / w) as f64 * r.px + r.origin.y < at.1 - 500.0 && out[2][j] > 0.9);
        assert!(below);
    }

    /// A row of hollows with lava, and what becomes of them. `bed` is the ground without lava.
    fn fate_of(
        w: usize,
        bed: &[f32],
        top: &[f32],
        lava: &[u8],
        vents: Option<Vec<bool>>,
    ) -> Option<Pools> {
        let r = Region::on_grid(32.0, 0, 0, w as u32, (bed.len() / w) as u32);
        let p = Params::normalize(SPEC.params, &Params::new()).unwrap();
        let s = Settings::from_params(&p, 0).unwrap();
        let ground = Field::from_vec(FieldKind::Height, r, 1, bed).unwrap();
        let b = Before::find(&ground, vents, -1000.0, (r, &s, &[])).unwrap();
        after(&b, r, &s, -1000.0, &[], (top.to_vec(), lava.to_vec()))
            .unwrap()
            .map(|a| a.pools)
    }

    /// 64 x 64 pixels of 32 m: a square lake of `2 m` pixels in ground at 100 m, 30 m deep.
    fn square_lake(
        m: i64,
        f: impl Fn(i64, i64, bool) -> (f32, u8),
    ) -> (Vec<f32>, Vec<f32>, Vec<u8>) {
        let mut v = (Vec::new(), Vec::new(), Vec::new());
        for (y, x) in (-32..32i64).flat_map(|y| (-32..32i64).map(move |x| (y, x))) {
            let inside = x.abs() < m && y.abs() < m;
            let bed = if inside { 70.0 } else { 100.0 };
            let (lava, flags) = f(x, y, inside);
            v.0.push(bed);
            v.1.push(bed + lava);
            v.2.push(flags);
        }
        v
    }

    #[test]
    fn a_small_rest_of_a_lake_becomes_land_and_a_large_one_stays() {
        let all = SOME | HOLDS | LAVA;
        // the lava stands in all of the lake but a corner of `n` x `n` pixels
        let run = |m: i64, n: i64| {
            let (bed, top, lava) = square_lake(m, |x, y, inside| {
                let free = x >= m - n && y >= m - n;
                if inside && !free {
                    (45.0, all)
                } else {
                    (0.0, 0)
                }
            });
            fate_of(64, &bed, &top, &lava, None).unwrap()
        };
        // 36 of 361 pixels (0.037 km2), and 400 of 3721 (0.4 km2, more than a width squared)
        assert_eq!(run(10, 6).table[0].kind, PoolKind::Filled);
        assert_eq!(run(31, 20).table[0].kind, PoolKind::Water);
        // a rest with less than a quarter of the old lake is no new hollow: below the limits
        // it is filled, too
        let p = run(10, 2);
        assert_eq!(p.table[0].kind, PoolKind::Filled);
        assert_eq!(p.id.iter().filter(|i| **i != 0).count(), 36);
        // a bay that the lava cuts off: 70 pixels with lava at a fifth of the shore
        let (bed, top, lava) = square_lake(20, |x, y, inside| {
            let dam = inside && x == 9;
            if dam || (inside && x < 9 && y > 0) {
                (45.0, all)
            } else if inside && x > 9 && y.abs() > 3 {
                (30.0, 0)
            } else {
                (0.0, 0)
            }
        });
        let p = fate_of(64, &bed, &top, &lava, None).unwrap();
        assert!(p.table.len() == 2 && p.table.iter().all(|p| p.kind != PoolKind::Filled));
        // a pond of 49 pixels (0.05 km2): lava all around fills it, lava at one side does not
        let pond = |ring: i64| {
            let (bed, top, lava) = square_lake(4, |x, y, inside| {
                let on = !inside && x.abs() < 9 && y.abs() < 9 && x < ring;
                if on { (8.0, all) } else { (0.0, 0) }
            });
            fate_of(64, &bed, &top, &lava, None).unwrap().table[0].kind
        };
        assert_eq!(pond(9), PoolKind::Filled);
        assert_ne!(pond(-3), PoolKind::Filled);
        // a vent in the lake: nothing changes
        let (bed, top, lava) = square_lake(
            10,
            |_, _, inside| if inside { (10.0, all) } else { (0.0, 0) },
        );
        assert!(fate_of(64, &bed, &top, &lava, Some(vec![true; 64 * 64])).is_none());
    }

    #[test]
    fn lava_on_the_far_side_of_a_dam_is_not_under_water() {
        let all = SOME | HOLDS | LAVA;
        // a valley that falls to the east, with a dam of lava that goes on below the level
        let (mut bed, mut top, mut lava) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..64 * 64 {
            let (x, y) = ((i % 64) as f32, (i / 64) as f32);
            let h = 200.0 - 2.0 * x + 8.0 * (y - 32.0).abs();
            let t = if (30.0..50.0).contains(&x) {
                40.0 - 6.0 * (x - 30.0).clamp(0.0, 5.0)
            } else {
                0.0
            };
            bed.push(h);
            top.push(h + t);
            lava.push(if t > 0.0 { all } else { 0 });
        }
        let p = fate_of(64, &bed, &top, &lava, None).unwrap();
        let lake = p.table[0];
        assert!(lake.kind != PoolKind::Filled && lake.line > lake.level);
        let (mut wet, mut behind) = (0, 0);
        for i in 0..64 * 64 {
            let owned = p.id[i] == 1 && top[i] < lake.line;
            wet += usize::from(owned);
            if lava[i] != 0 && i % 64 >= 32 && top[i] < lake.level {
                behind += 1;
                assert!(!owned, "{i}");
            }
        }
        assert!(wet > 100 && behind > 20, "{wet} {behind}");
    }

    #[test]
    fn water_bodies_keeps_a_lake_in_level_lava() {
        let all = SOME | HOLDS | LAVA;
        let (grid, r) = (
            Grid::new(64, 64).unwrap(),
            Region::on_grid(32.0, 0, 0, 64, 64),
        );
        // lava that is `up` metres higher than the water closes the lake in; it is cold in the east
        let run = |up: f32| {
            let (bed, top, lava) = square_lake(12, |x, y, inside| {
                let ring = !inside && x.abs() < 24 && y.abs() < 24;
                let heat = if x > y.abs() { 0 } else { 3 << HEAT_BIT };
                if ring { (up, all | heat) } else { (0.0, 0) }
            });
            let p = fate_of(64, &bed, &top, &lava, None).unwrap();
            let wet = |p: Option<&Pools>| {
                let mask: Vec<bool> = (0..64 * 64)
                    .map(|i| {
                        let at = r.pixel_center(i % 64, i / 64);
                        let (pool, way_out) = p.map_or((None, false), |p| p.at(at));
                        let i = i as usize;
                        let mut out = [0.0, if lava[i] != 0 { 1.0 } else { 0.0 }, 0.0, 0.0];
                        if let Some(k) = pool {
                            k.cut(top[i], &mut out);
                        }
                        if way_out {
                            out[1] = out[1].min(WEAK);
                        }
                        out[1] >= LAVA_INSIDE
                    })
                    .collect();
                let fl = flood(&top, grid, -1000.0).unwrap();
                !dry_pools(&top, &mask, (&fl.lake, fl.lakes.len()), &fl.filled, grid)[0]
            };
            assert!(!wet(None) && wet(Some(&p)), "{up}");
            assert_eq!(p.table[0].kind, PoolKind::Quiet);
            let line = (0..64 * 64usize).filter(|i| p.id[*i] & WAY_OUT != 0);
            line.map(|i| (i % 64) as i64 - 32).collect::<Vec<_>>()
        };
        // one line of pixels goes the short way over the cold lava
        for up in [3.0, 9.0] {
            let line = run(up);
            let short = (1..=12).contains(&line.len());
            assert!(short && line.iter().all(|x| *x >= 12), "{up}: {line:?}");
        }
    }

    #[test]
    fn a_new_pond_is_water_or_rock_but_never_close_to_dry() {
        let all = SOME | HOLDS | LAVA;
        // flat ground: a wall of lava with one low place makes a hollow of `m` pixels to each
        // side, with thin lava on a part of its floor
        let run = |m: i64, share: i64| {
            let (mut bed, mut top, mut lava) = (Vec::new(), Vec::new(), Vec::new());
            for (y, x) in (-32..32i64).flat_map(|y| (-32..32i64).map(move |x| (y, x))) {
                let d = x.abs().max(y.abs());
                let t = if d == m {
                    if (x, y) == (m, 0) {
                        10.0
                    } else {
                        // not level, so it is no lava lake
                        20.0 + 15.0 * ((7 * x + 5 * y).rem_euclid(3)) as f32
                    }
                } else if d < m && x + m <= share * 2 * m / 100 {
                    1.0
                } else {
                    0.0
                };
                bed.push(100.0);
                top.push(100.0 + t);
                lava.push(if t > 0.0 { all } else { 0 });
            }
            let p = fate_of(64, &bed, &top, &lava, None);
            p.and_then(|p| p.table.first().map(|t| t.kind))
        };
        // 0.3 km2: Water Bodies dries it from a half on, and a finer picture could be less
        assert_eq!(run(9, 0), Some(PoolKind::Water));
        assert_eq!(run(9, 60), Some(PoolKind::Water));
        assert_eq!(run(9, 90), None);
        // 0.026 km2 is close to the smallest lake, and 0.08 km2 is closed in
        assert_eq!(run(3, 0), Some(PoolKind::Filled));
        assert_eq!(run(5, 0), Some(PoolKind::Filled));
    }

    #[test]
    fn a_crater_that_gets_water_is_a_lake() {
        let all = SOME | HOLDS | LAVA;
        let run = |part: i64, thick: f32| {
            let (bed, top, lava) = square_lake(12, |x, _, inside| {
                let on = inside && x < part;
                if on { (thick, all) } else { (0.0, 0) }
            });
            fate_of(64, &bed, &top, &lava, Some(vec![true; 64 * 64]))
        };
        // a flow on a part of the floor: the lava ends at the water
        let p = run(-6, 10.0).unwrap();
        assert!(p.table[0].kind == PoolKind::Water && p.table[0].level == 100.0);
        // lava at the deepest point, and lava on all of the floor: dry
        assert!(run(-6, 0.0).is_none());
        assert!(run(12, 10.0).is_none());
    }

    #[test]
    fn a_crater_on_an_island_in_a_lava_lake_stays_as_it_is() {
        // a caldera: a flat floor, and a small cone with a crater in the middle
        let caldera = |x: f64, y: f64| {
            let d = fmath::hypot64(x - 8192.0, y - 8192.0);
            let wall = 1500.0 - 0.25 * (d - 2000.0).abs();
            let small =
                1150.0 - 0.35 * (d - 250.0).abs() - if d < 250.0 { 0.3 * (250.0 - d) } else { 0.0 };
            if d < 2000.0 {
                (1500.0 - 1.2 * (2000.0 - d)).max(1000.0).max(small)
            } else {
                wall
            }
        };
        let vents = |x: f64, y: f64| {
            let d = fmath::hypot64(x - 8192.0, y - 8192.0);
            f64::from(u8::from((700.0..1950.0).contains(&d)))
        };
        let r = whole(512);
        let p = Params::new().with("crater_lake", ParamValue::Float(0.3));
        let on = state(512, &p, caldera, Some(&vents));
        assert!(on.lake.is_some());
        let off = off(&p);
        let old = state(512, &off, caldera, Some(&vents));
        assert!(same(
            &tile(&on, &p, r, caldera),
            &tile(&old, &off, r, caldera)
        ));
    }

    #[test]
    fn a_hollow_below_the_sea_level_has_its_own_level() {
        // a ring valley below the sea level, closed in at 50 m
        let inland = |x: f64, y: f64| {
            let edge = (x - 8192.0).abs().max((y - 8192.0).abs());
            if edge > 7600.0 { 50.0 } else { isle(x, y) }
        };
        let (p, r) = (long(), whole(256));
        let st = state(256, &p, inland, Some(&crater));
        let out = tile(&st, &p, r, inland);
        no_dry_pit(&out, r);
        let shore = st.shore.unwrap();
        assert!(shore.cells.iter().all(|c| c.flags & AT_SEA == 0));
        assert_eq!(shore.pools.unwrap().table[0].level, 50.0);
    }

    /// The sea, a lake on the slope and a small lake above it.
    fn sea_and_lakes(x: f64, y: f64) -> f64 {
        let h = bowl(isle(x, y), (x, y), (8192.0, 6000.0), 800.0, 120.0);
        bowl(
            h,
            (x, y),
            (10_000.0, 8192.0),
            250.0,
            isle(10_000.0, 8192.0) - 60.0,
        )
    }

    #[test]
    fn lakes_and_the_sea_have_the_same_bits_in_tiles_and_for_every_thread_count() {
        let p = long().with("flows", ParamValue::Int(14));
        let run = |threads: u32| {
            let pool = EvalPool::new("lava-test", threads, 0).unwrap();
            pool.install(|| {
                let st = state(256, &p, sea_and_lakes, Some(&crater));
                let shore = st.shore.as_ref().unwrap();
                assert!(shore.cells.iter().any(|c| c.flags & AT_SEA != 0));
                assert!(shore.cells.iter().any(|c| c.flags & AT_LAKE != 0));
                // a level is the one of the sea or of a lake, never between two of them
                let table = &shore.pools.as_ref().unwrap().table;
                assert!(
                    shore
                        .cells
                        .iter()
                        .all(|c| { c.level == 0.0 || table.iter().any(|p| p.level == c.level) })
                );
                let all = tile(
                    &st,
                    &p,
                    Region::on_grid(16.0, 200, 200, 620, 620),
                    sea_and_lakes,
                );
                let part = tile(
                    &st,
                    &p,
                    Region::on_grid(16.0, 391, 233, 300, 177),
                    sea_and_lakes,
                );
                (all, part)
            })
        };
        let (all, part) = run(1);
        for (a, b) in all.iter().zip(&part) {
            for y in 0..177 {
                assert_eq!(a[(y + 33) * 620 + 191..][..300], b[y * 300..][..300]);
            }
        }
        assert!(run(3) == (all, part));
        let r = whole(256);
        let st = state(256, &p, sea_and_lakes, Some(&crater));
        no_dry_pit(&tile(&st, &p, r, sea_and_lakes), r);
    }

    #[test]
    fn ropes_keep_the_level_of_a_lake_behind_lava() {
        // a valley down the slope, which the flow of the gap closes
        let valley = |x: f64, y: f64| {
            let side = (y - 5600.0).abs();
            let floor = 800.0 - 0.03 * (x - 8192.0) + 0.3 * side;
            if x > 6500.0 {
                cone(x, y).min(floor)
            } else {
                cone(x, y)
            }
        };
        let r = whole(512);
        let level = |roughness: f64| {
            let p = long()
                .with("roughness", ParamValue::Float(roughness))
                .with("flows", ParamValue::Int(3));
            let st = state(512, &p, valley, Some(&crater));
            let out = tile(&st, &p, r, valley);
            no_dry_pit(&out, r);
            let pools = st.shore.unwrap().pools.unwrap();
            let fl = flood(&out[1], Grid::of(&r).unwrap(), 0.0).unwrap();
            let mut levels: Vec<f32> = Vec::new();
            for l in fl.lakes.iter().filter(|l| is_big(l, r.px)) {
                let id = usize::from(pools.id[l.deepest as usize]);
                if id != 0 {
                    assert_eq!(pools.table[id - 1].level, l.level, "{roughness}");
                    levels.push(l.level);
                }
            }
            levels
        };
        let smooth = level(0.0);
        assert!(!smooth.is_empty());
        assert_eq!(level(0.5), smooth);
        assert_eq!(level(1.0), smooth);
    }
}
