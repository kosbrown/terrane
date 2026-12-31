//! The shape of the water in the pictures: round shores, and streams as curves with a width from
//! the flow. The grid S can be much coarser than a picture; its cells must not be seen.

use crate::land::Land;
use crate::names::key;
use glam::DVec2;
use terrane_core::maskset::MaskSet;
use terrane_core::ops::flow::priority_flood::NONE;
use terrane_core::ops::par;
use terrane_core::region::Region;

/// Kinds of [`LandWater::kind`].
pub mod kind {
    pub const LAND: u8 = 0;
    pub const SEA: u8 = 1;
    pub const LAKE: u8 = 2;
    pub const SALT_LAKE: u8 = 3;
    pub const STREAM: u8 = 4;
}

/// Less fresh water than this in a pixel is no stream.
pub const STREAM_MIN: f32 = 0.02;

/// Width of a stream (m) = this times the root of its flow (m3/s), a common rule for rivers.
/// Not checked: the source sites are blocked.
const WIDTH: f32 = 5.0;
const LEAST_WIDTH_M: f32 = 1.5;
/// Widest stream, in cells of S.
const MOST_WIDTH: f32 = 1.5;
/// A stream is at least this wide in pixels, and the largest stream of the map this much more.
const SEEN_PX: f32 = 0.8;
const SEEN_MORE_PX: f32 = 0.7;
/// How often the courses are smoothed.
const ROUNDS: usize = 3;
/// Straight pieces of one curve.
const PIECES: u32 = 4;

/// Bits of [`LandWater::near`]: open water and land lie side by side here; a curve is here; a
/// lake is here or in one of the 8 cells around.
const SHORE: u8 = 1;
const CURVE: u8 = 2;
const LAKE: u8 = 4;

/// Hollows in the bed of a river are part of the river, also where it is this much wider than usual
/// (in halves).
const RIVER_HALVES: u32 = 3;
/// Water without a hollow is a lake only when its middle is more than this many cells from the dry
/// ground.
const LAKE_CELLS: u32 = 2;
/// Water with more cells than this times the square of its half width is long like a river.
const LAKE_LONG: u64 = 24;
/// The width of a river is measured along this many cells up and down the flow.
const COURSE_CELLS: usize = 64;

/// One bend of a stream: a curve from `a` to `c` that is drawn to `b`, in cells of S.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Curve {
    a: [f32; 2],
    b: [f32; 2],
    c: [f32; 2],
    /// Width (m) at both ends.
    width: [f32; 2],
    /// 0 to 1: the root of the flow against the largest flow of the map.
    rank: f32,
}

/// The water of the grid S; a node keeps it in its state.
#[derive(Clone, Debug, PartialEq)]
pub struct LandWater {
    pub region: Region,
    /// One of [`kind`] for each cell.
    pub kind: Vec<u8>,
    /// Open water around each cell, 0 to 255; the shore is at the middle.
    wet: Vec<u8>,
    near: Vec<u8>,
    curves: Vec<Curve>,
    /// Cell and curve, by rising cell.
    places: Vec<(u32, u32)>,
    /// First entry of `places` for each row.
    rows: Vec<u32>,
    widest: f32,
}

fn is_open(k: u8) -> bool {
    matches!(k, kind::SEA | kind::LAKE | kind::SALT_LAKE)
}

/// The smoothed water of each cell, and [`SHORE`] where it is not the same all around.
fn shores(kind: &[u8], w: usize, h: usize) -> (Vec<u8>, Vec<u8>) {
    // three cells across and three down
    let around = |i: usize| {
        let (x, y) = (i % w, i / w);
        let xs = [x.saturating_sub(1), x, (x + 1).min(w - 1)];
        let ys = [y.saturating_sub(1), y, (y + 1).min(h - 1)];
        ys.map(|y| xs.map(|x| y * w + x))
    };
    let bands = par::map_chunks(kind.len(), 16_384, |r| {
        r.map(|i| {
            let mut sum = 0u32;
            for (row, b) in around(i).iter().zip([1, 2, 1]) {
                for (j, a) in row.iter().zip([1, 2, 1]) {
                    sum += a * b * u32::from(is_open(kind[*j]));
                }
            }
            let v = (sum * 255 / 16) as u8;
            // ponds, islands and channels of one cell stay; the smoothing alone removes them
            match is_open(kind[i]) {
                true if sum <= 8 => 235,
                false if sum >= 8 => 20,
                _ => v,
            }
        })
        .collect::<Vec<u8>>()
    });
    let wet = bands.concat();
    let bands = par::map_chunks(kind.len(), 16_384, |r| {
        r.map(|i| {
            let same = |j: &usize| wet[*j] == wet[i];
            let level = matches!(wet[i], 0 | 255) && around(i).iter().flatten().all(same);
            if level { 0 } else { SHORE }
        })
        .collect::<Vec<u8>>()
    });
    (wet, bands.concat())
}

/// Steps from each cell to the nearest cell of `goal`, also across corners. `u32::MAX` without one.
fn steps_to(w: usize, h: usize, goal: impl Fn(usize) -> bool) -> Vec<u32> {
    let mut d: Vec<u32> = (0..w * h)
        .map(|i| if goal(i) { 0 } else { u32::MAX })
        .collect();
    let mut relax = |i: usize, back: bool| {
        let (x, y) = (i % w, i / w);
        let mut best = d[i];
        // the four neighbours that this pass has already seen
        let side = if back { x + 1 < w } else { x > 0 };
        if side {
            best = best.min(d[if back { i + 1 } else { i - 1 }].saturating_add(1));
        }
        let row = if back { y + 1 < h } else { y > 0 };
        if row {
            let j = if back { i + w } else { i - w };
            let row = &d[j - usize::from(x > 0)..=j + usize::from(x + 1 < w)];
            best = row.iter().fold(best, |a, v| a.min(v.saturating_add(1)));
        }
        d[i] = best;
    };
    (0..w * h).for_each(|i| relax(i, false));
    (0..w * h).rev().for_each(|i| relax(i, true));
    d
}

/// Steps from each cell of `inside` to the nearest cell of `from` on a way through `inside`.
fn steps_in(
    w: usize,
    h: usize,
    inside: impl Fn(usize) -> bool,
    from: impl Fn(usize) -> bool,
) -> Vec<u32> {
    let mut d = vec![u32::MAX; w * h];
    let mut line: Vec<u32> = Vec::new();
    for i in (0..w * h).filter(|i| inside(*i) && from(*i)) {
        d[i] = 0;
        line.push(i as u32);
    }
    let mut next = 0;
    while let Some(&i) = line.get(next) {
        next += 1;
        let i = i as usize;
        let (x, y) = (i % w, i / w);
        for v in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for u in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let j = v * w + u;
                if d[j] == u32::MAX && inside(j) {
                    d[j] = d[i] + 1;
                    line.push(j as u32);
                }
            }
        }
    }
    d
}

/// The groups of cells of `inside` that touch, also at corners, and the cells of `beside` that
/// touch each group.
fn groups(
    w: usize,
    h: usize,
    inside: impl Fn(usize) -> bool,
    beside: impl Fn(usize) -> bool,
    mut f: impl FnMut(&[usize], &[usize]),
) {
    let mut seen = vec![false; w * h];
    let (mut cells, mut touch) = (Vec::new(), Vec::new());
    for start in 0..w * h {
        if seen[start] || !inside(start) {
            continue;
        }
        cells.clear();
        touch.clear();
        cells.push(start);
        seen[start] = true;
        let mut next = 0;
        while let Some(&i) = cells.get(next) {
            next += 1;
            let (x, y) = (i % w, i / w);
            for v in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for u in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = v * w + u;
                    if !inside(j) {
                        if beside(j) {
                            touch.push(j);
                        }
                    } else if !seen[j] {
                        seen[j] = true;
                        cells.push(j);
                    }
                }
            }
        }
        f(&cells, &touch);
    }
}

/// The lakes among the cells of the kind lake. With water keys, a hollow in the bed of a river is
/// such a cell too, but it is a part of the river.
fn wide_lakes(land: &Land, kind: &[u8]) -> Vec<bool> {
    let (w, h) = (land.region.w as usize, land.region.h as usize);
    let mut lake: Vec<bool> = kind.iter().map(|k| *k == kind::LAKE).collect();
    let stream = |i: usize| kind[i] == kind::STREAM;
    let wet = |i: usize| matches!(kind[i], kind::LAKE | kind::STREAM);
    let dry = steps_to(w, h, |i| kind[i] == kind::LAND);
    let flow = |i: usize| land.discharge[i];
    // the largest water that comes into each cell
    let mut main = vec![NONE; kind.len()];
    for i in (0..kind.len()).filter(|i| wet(*i)) {
        let to = land.recv[i];
        if to == NONE {
            continue;
        }
        let m = &mut main[to as usize];
        if *m == NONE || flow(i) > flow(*m as usize) {
            *m = i as u32;
        }
    }
    // from the middle of a river to dry ground, near each group of lake cells
    let mut reach = vec![0u32; kind.len()];
    let mut course: Vec<u32> = Vec::new();
    groups(
        w,
        h,
        |i| lake[i],
        stream,
        |cells, _| {
            let Some(&from) = cells.iter().max_by(|a, b| flow(**a).total_cmp(&flow(**b))) else {
                return;
            };
            course.clear();
            for next in [&land.recv, &main] {
                let mut i = from;
                for _ in 0..COURSE_CELLS {
                    match next[i] {
                        NONE => break,
                        to => i = to as usize,
                    }
                    match kind[i] {
                        kind::STREAM => course.push(dry[i]),
                        kind::LAKE => {}
                        _ => break,
                    }
                }
            }
            if course.is_empty() {
                return;
            }
            // the width of its wider parts; a shallow shore on the way does not count much
            course.sort_unstable();
            let river = course[9 * course.len() / 10];
            let most = river.saturating_mul(RIVER_HALVES) / 2;
            cells.iter().for_each(|i| reach[*i] = most);
        },
    );
    // the wide part of a lake, and all that lies near to it
    let from_wide = steps_in(w, h, |i| lake[i], |i| dry[i] > reach[i]);
    let narrow: Vec<bool> = (0..kind.len())
        .map(|i| lake[i] && from_wide[i] > reach[i].saturating_mul(2))
        .collect();
    groups(
        w,
        h,
        |i| narrow[i],
        stream,
        |cells, touch| {
            if !touch.is_empty() {
                cells.iter().for_each(|i| lake[*i] = false);
            }
        },
    );

    // Water without a hollow: a lake at the edge of the map, or a wide shallow shore. It is a lake
    // when it is not long like a river.
    let mut core = vec![0u32; kind.len()];
    let wide = |i: usize| wet(i) && dry[i] > LAKE_CELLS && dry[i] != u32::MAX;
    groups(
        w,
        h,
        wide,
        |_| false,
        |cells, _| {
            let deep = cells.iter().map(|i| dry[*i]).max().unwrap_or(LAKE_CELLS);
            let half = u64::from(deep - LAKE_CELLS);
            if cells.len() as u64 <= LAKE_LONG * half * half {
                cells.iter().for_each(|i| core[*i] = deep);
            }
        },
    );
    if core.iter().any(|d| *d > 0) {
        // a river that runs into the lake is a river again at some distance
        let near = steps_in(w, h, wide, |i| core[i] > 0 && 2 * dry[i] > core[i]);
        let shore = steps_in(w, h, wet, |i| core[i] > 0 && near[i] <= core[i]);
        for i in (0..kind.len()).filter(|i| stream(*i)) {
            lake[i] = shore[i] <= LAKE_CELLS;
        }
    }
    lake
}

impl LandWater {
    pub fn of(land: &Land) -> Self {
        let kind: Vec<u8> = (0..land.h.len())
            .map(|i| match i {
                _ if land.sea[i] => kind::SEA,
                _ if land.salt_lake[i] => kind::SALT_LAKE,
                _ if land.lake[i] => kind::LAKE,
                _ if land.stream[i] => kind::STREAM,
                _ => kind::LAND,
            })
            .collect();
        let (w, h) = (land.region.w as usize, land.region.h as usize);
        let (wet, mut near) = shores(&kind, w, h);
        let beside = if land.given.water {
            let lakes = wide_lakes(land, &kind);
            steps_to(w, h, |i| lakes[i])
        } else {
            steps_to(w, h, |i| kind[i] == kind::LAKE)
        };
        for (n, d) in near.iter_mut().zip(beside) {
            *n |= if d <= 1 { LAKE } else { 0 };
        }
        let mut out = Self {
            region: land.region,
            kind,
            wet,
            near,
            curves: curves(land),
            places: Vec::new(),
            rows: Vec::new(),
            widest: 0.0,
        };
        out.sort_curves();
        out
    }

    /// Notes in which cells each curve can be.
    fn sort_curves(&mut self) {
        let (w, h) = (self.region.w as usize, self.region.h as usize);
        for (k, c) in self.curves.iter().enumerate() {
            self.widest = self.widest.max(c.width[0]).max(c.width[1]);
            // a curve lies inside the box of its three points
            let span = |d: usize, n: usize| {
                let v = [c.a[d], c.b[d], c.c[d]];
                let low = v.iter().fold(f32::MAX, |a, b| a.min(*b)).max(0.0) as usize;
                let high = v.iter().fold(0.0f32, |a, b| a.max(*b)) as usize;
                low.min(n - 1)..=high.min(n - 1)
            };
            for y in span(1, h) {
                for x in span(0, w) {
                    let i = y * w + x;
                    self.near[i] |= CURVE;
                    self.places.push((i as u32, k as u32));
                }
            }
        }
        self.places.sort_unstable();
        self.rows = (0..=h)
            .map(|y| self.places.partition_point(|p| (p.0 as usize) < y * w) as u32)
            .collect();
    }

    pub fn bytes(&self) -> u64 {
        let all = self.kind.len()
            + self.wet.len()
            + self.near.len()
            + self.curves.len() * size_of::<Curve>()
            + self.places.len() * 8
            + self.rows.len() * 4;
        all as u64
    }

    /// `p` in cells of S.
    fn on_grid(&self, p: DVec2) -> DVec2 {
        (p - self.region.origin) / self.region.px
    }

    /// Column and row of the cell that holds `p` (the nearest cell outside the grid).
    fn cell(&self, p: DVec2) -> (i64, i64) {
        let q = self.on_grid(p).floor();
        (
            (q.x as i64).clamp(0, i64::from(self.region.w) - 1),
            (q.y as i64).clamp(0, i64::from(self.region.h) - 1),
        )
    }

    fn index(&self, x: i64, y: i64) -> usize {
        let x = x.clamp(0, i64::from(self.region.w) - 1);
        let y = y.clamp(0, i64::from(self.region.h) - 1);
        (y * i64::from(self.region.w) + x) as usize
    }

    /// The kind of the cell that holds `p`.
    pub fn nearest(&self, p: DVec2) -> u8 {
        let (x, y) = self.cell(p);
        self.kind[self.index(x, y)]
    }

    /// True when the cell of `p` or one of its 8 neighbours is a lake and not a river.
    fn beside_lake(&self, p: DVec2) -> bool {
        let (x, y) = self.cell(p);
        self.near[self.index(x, y)] & LAKE != 0
    }

    /// Open water around `p` from 0 to 1, smooth between the cells, and its kind. The shore is
    /// at 0.5.
    pub fn open(&self, p: DVec2) -> (f32, u8) {
        let (x, y) = self.cell(p);
        let i = self.index(x, y);
        if self.near[i] & SHORE == 0 {
            let k = self.kind[i];
            return (f32::from(is_open(k)), k);
        }
        let q = self.on_grid(p) - DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
        let q = q.clamp(DVec2::splat(-0.5), DVec2::splat(0.5)).as_vec2();
        // weights of a quadratic spline, so that a corner of a cell becomes round
        let weights = |t: f32| {
            [
                0.5 * (0.5 - t) * (0.5 - t),
                0.75 - t * t,
                0.5 * (0.5 + t) * (0.5 + t),
            ]
        };
        let (wx, wy) = (weights(q.x), weights(q.y));
        let mut open = 0.0f32;
        let mut share = [0.0f32; 5];
        for (dy, b) in wy.iter().enumerate() {
            for (dx, a) in wx.iter().enumerate() {
                let j = self.index(x + dx as i64 - 1, y + dy as i64 - 1);
                open += a * b * f32::from(self.wet[j]);
                share[usize::from(self.kind[j])] += a * b;
            }
        }
        let mut best = kind::SEA;
        for k in [kind::LAKE, kind::SALT_LAKE] {
            if share[usize::from(k)] > share[usize::from(best)] {
                best = k;
            }
        }
        (open / 255.0, best)
    }

    /// The largest `f(curve, distance in m, width in m)` of the curves within `reach` m of `p`.
    fn curves_near(&self, p: DVec2, reach: f64, f: impl Fn(&Curve, f32, f32) -> f32) -> f32 {
        let q = self.on_grid(p);
        let far = reach / self.region.px;
        let (w, h) = (i64::from(self.region.w), i64::from(self.region.h));
        let low = |v: f64| ((v - far).floor() as i64).max(0);
        let high = |v: f64, n: i64| ((v + far).floor() as i64).min(n - 1);
        let cell = self.region.px as f32;
        let q32 = q.as_vec2().to_array();
        let mut best = 0.0f32;
        for y in low(q.y)..=high(q.y, h) {
            let mut row: &[(u32, u32)] = &[];
            for x in low(q.x)..=high(q.x, w) {
                let i = (y * w + x) as usize;
                if self.near[i] & CURVE == 0 {
                    continue;
                }
                if row.is_empty() {
                    let (a, b) = (self.rows[y as usize], self.rows[y as usize + 1]);
                    row = &self.places[a as usize..b as usize];
                }
                let from = row.partition_point(|e| (e.0 as usize) < i);
                for (_, k) in row[from..].iter().take_while(|e| e.0 as usize == i) {
                    let c = &self.curves[*k as usize];
                    let (d, t) = c.distance(q32);
                    let width = c.width[0] + (c.width[1] - c.width[0]) * t;
                    best = best.max(f(c, d * cell, width));
                }
            }
        }
        best
    }

    /// The share of a pixel of `px` m at `p` that a stream covers.
    fn stream(&self, p: DVec2, px: f64) -> f32 {
        let px32 = px as f32;
        let seen = |c: &Curve| px32 * (SEEN_PX + SEEN_MORE_PX * c.rank);
        let soft = px32.max(1.0);
        let reach = 0.5 * f64::from(self.widest.max(px32 * (SEEN_PX + SEEN_MORE_PX)) + soft);
        self.curves_near(p, reach, |c, d, width| {
            let width = width.max(seen(c));
            (0.5 * (width + soft) - d).clamp(0.0, width.min(soft)) / soft
        })
    }

    /// A stream is less than `bank` m from `p`.
    pub fn stream_within(&self, p: DVec2, bank: f64) -> bool {
        let reach = 0.5 * f64::from(self.widest) + bank;
        let bank = bank as f32;
        self.curves_near(p, reach, |_, d, width| f32::from(d < 0.5 * width + bank)) > 0.0
    }

    /// The water at `p` on pixels of `px` m.
    fn at(&self, p: DVec2, px: f64) -> Water {
        let (open, k) = self.open(p);
        // about one step of `open` for each cell across a shore
        let soft = (px / self.region.px).min(1.0) as f32;
        let open = ((open - 0.5) / soft + 0.5).clamp(0.0, 1.0);
        if open >= 1.0 {
            return Water::open(k, 1.0);
        }
        let stream = self.stream(p, px);
        if open >= stream {
            Water::open(k, open)
        } else {
            Water::Stream(stream)
        }
    }
}

impl Curve {
    /// Distance from `p` to the curve in cells, and where on it (0 to 1).
    fn distance(&self, p: [f32; 2]) -> (f32, f32) {
        let at = |k: u32| {
            let t = k as f32 / PIECES as f32;
            let s = 1.0 - t;
            [0, 1].map(|d| s * s * self.a[d] + 2.0 * s * t * self.b[d] + t * t * self.c[d])
        };
        let mut from = at(0);
        let mut best = (f32::MAX, 0.0);
        for k in 0..PIECES {
            let to = at(k + 1);
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            let l = dx * dx + dy * dy;
            let along = (p[0] - from[0]) * dx + (p[1] - from[1]) * dy;
            let t = if l > 0.0 {
                (along / l).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let (ex, ey) = (p[0] - from[0] - t * dx, p[1] - from[1] - t * dy);
            let d = ex * ex + ey * ey;
            if d < best.0 {
                best = (d, (k as f32 + t) / PIECES as f32);
            }
            from = to;
        }
        (best.0.sqrt(), best.1)
    }
}

/// The courses of all streams: from cell to cell down the flow, smoothed. Streams that meet run
/// into one another without a corner.
fn curves(land: &Land) -> Vec<Curve> {
    let w = land.region.w as usize;
    let cell = land.region.px as f32;
    // the number of a stream cell in `cells`
    let mut number = vec![NONE; land.h.len()];
    let mut cells: Vec<u32> = Vec::new();
    for i in (0..land.h.len()).filter(|i| land.stream[*i]) {
        number[i] = cells.len() as u32;
        cells.push(i as u32);
    }
    let middle = |i: usize| [(i % w) as f32 + 0.5, (i / w) as f32 + 0.5];
    let flow = |i: u32| land.discharge[i as usize].max(0.0);
    let to = |i: u32| land.recv[i as usize];

    // the largest stream that comes into each cell
    let mut main = vec![NONE; cells.len()];
    for &i in &cells {
        let below = to(i);
        if below == NONE || number[below as usize] == NONE {
            continue;
        }
        let m = &mut main[number[below as usize] as usize];
        if *m == NONE || flow(i) > flow(*m) {
            *m = i;
        }
    }
    let mut at: Vec<[f32; 2]> = cells.iter().map(|i| middle(*i as usize)).collect();
    let place = |at: &[[f32; 2]], i: u32| match number[i as usize] {
        NONE => middle(i as usize),
        n => at[n as usize],
    };
    for _ in 0..ROUNDS {
        at = (0..cells.len())
            .map(|n| {
                let (up, down) = (main[n], to(cells[n]));
                if up == NONE || down == NONE {
                    return at[n];
                }
                let (a, b) = (place(&at, up), place(&at, down));
                [0, 1].map(|d| 0.25 * a[d] + 0.5 * at[n][d] + 0.25 * b[d])
            })
            .collect();
    }

    let most = cells.iter().fold(0.0f32, |a, i| a.max(flow(*i)));
    let width = |i: u32| {
        (WIDTH * flow(i).sqrt()).clamp(LEAST_WIDTH_M, (MOST_WIDTH * cell).max(LEAST_WIDTH_M))
    };
    let rank = |i: u32| {
        if most > 0.0 {
            (flow(i) / most).sqrt()
        } else {
            0.0
        }
    };
    let half = |a: [f32; 2], b: [f32; 2]| [0, 1].map(|d| 0.5 * (a[d] + b[d]));
    let mut out = Vec::with_capacity(cells.len() + cells.len() / 4);
    for (n, &i) in cells.iter().enumerate() {
        let me = at[n];
        let down = to(i);
        let (end, end_width) = if down == NONE {
            // to the edge of the map, straight on
            let from = if main[n] == NONE {
                me
            } else {
                place(&at, main[n])
            };
            let on = [0, 1].map(|d| me[d] + 0.6 * (me[d] - from[d]));
            (on, width(i))
        } else {
            let stream = number[down as usize] != NONE;
            let below = if stream { width(down) } else { width(i) };
            (half(me, place(&at, down)), 0.5 * (width(i) + below))
        };
        // from the spring, or from each stream that comes in
        if main[n] == NONE {
            out.push(Curve {
                a: me,
                b: half(me, end),
                c: end,
                width: [LEAST_WIDTH_M.min(width(i)), end_width],
                rank: rank(i),
            });
        }
        let (x, y) = ((i as usize % w) as i64, (i as usize / w) as i64);
        for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
            let (ux, uy) = (x + dx, y + dy);
            if ux < 0 || uy < 0 || ux >= w as i64 || uy >= i64::from(land.region.h) {
                continue;
            }
            let u = (uy * w as i64 + ux) as u32;
            if u == i || number[u as usize] == NONE || to(u) != i {
                continue;
            }
            out.push(Curve {
                a: half(place(&at, u), me),
                b: me,
                c: end,
                width: [0.5 * (width(u) + width(i)), end_width],
                rank: rank(u),
            });
        }
        // the mouth lies in the lake or the sea, so that the shore cuts it
        if down != NONE && number[down as usize] == NONE {
            let last = middle(down as usize);
            out.push(Curve {
                a: end,
                b: half(end, last),
                c: last,
                width: [end_width; 2],
                rank: rank(i),
            });
        }
    }
    out
}

/// Water at one pixel, with the share of the pixel that it covers (above 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Water {
    None,
    Sea(f32),
    Lake(f32),
    SaltLake(f32),
    Stream(f32),
}

impl Water {
    fn open(k: u8, share: f32) -> Self {
        match k {
            _ if share <= 0.0 => Self::None,
            kind::SEA => Self::Sea(share),
            kind::SALT_LAKE => Self::SaltLake(share),
            _ => Self::Lake(share),
        }
    }

    /// The share of the pixel under water.
    pub fn share(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Sea(v) | Self::Lake(v) | Self::SaltLake(v) | Self::Stream(v) => v,
        }
    }

    /// No ground can be seen.
    pub fn hides_ground(self) -> bool {
        self.share() >= 1.0
    }
}

/// The water of a request. With water keys in the masks, they decide at the pixel, and the coarse
/// grid only tells a lake from a stream. Without them the coarse grid decides.
#[derive(Clone, Copy)]
pub struct WaterView<'a> {
    pub coarse: &'a LandWater,
    /// The request.
    pub region: Region,
    /// The mask set on the request.
    pub masks: Option<&'a MaskSet>,
}

/// The share of open water for the value `v` of a key: 0.5 is the shore. The edge is soft when
/// the key comes from a coarser grid.
fn soft(v: f32) -> f32 {
    (2.0 * v - 0.5).clamp(0.0, 1.0)
}

impl WaterView<'_> {
    /// The value of the map `k` at pixel `(x, y)` of the request; `None` without the map.
    fn key(&self, k: &str, x: u32, y: u32) -> Option<f32> {
        let f = self.masks?.get(k)?;
        let v = if f.region == self.region {
            f.get(x, y, 0)?
        } else {
            let p = self.region.pixel_center(i64::from(x), i64::from(y));
            terrane_core::ops::resample::sample_bilinear(f, p, 0)
        };
        Some(if v.is_finite() { v } else { 0.0 })
    }

    /// The water at pixel `(x, y)` of the request.
    pub fn at(&self, x: u32, y: u32) -> Water {
        let p = self.region.pixel_center(i64::from(x), i64::from(y));
        let fresh = self
            .key(key::FRESH_WATER, x, y)
            .or_else(|| self.key(key::WATER, x, y));
        let Some(fresh) = fresh else {
            return self.coarse.at(p, self.region.px);
        };
        let fresh = fresh.min(1.0);
        let sea = match self.key(key::SEA, x, y) {
            Some(v) => soft(v),
            None => f32::from(self.coarse.nearest(p) == kind::SEA),
        };
        let salt = self.key(key::SALT_WATER, x, y).map_or(0.0, soft);
        if sea > 0.0 && sea >= salt.min(fresh) {
            Water::Sea(sea)
        } else if salt > 0.0 && salt >= fresh {
            Water::SaltLake(salt)
        } else if fresh <= STREAM_MIN {
            Water::None
        } else if self.coarse.beside_lake(p) {
            Water::Lake(fresh.max(soft(fresh)))
        } else {
            Water::Stream(fresh)
        }
    }
}
