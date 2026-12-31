//! Fields: strips in blocks, as old villages had them. A block is a patch of about 300 m with one
//! direction; on slopes the strips follow the contour lines.

use super::super::model::History;
use super::sample;
use crate::geology::rocks::wpos;
use crate::land::{Land, WorkGrid, up};
use crate::look::{Rgb, mix, rgb};
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::noise::cellular::{cellular2, feature_point};
use terrane_core::noise::simplex::simplex2_h;
use terrane_core::noise::value::{Freq, KeyHash, NoiseKey, lattice2};
use terrane_core::ops::fmath;
use terrane_core::ops::hash::{fmix, to_unit};
use terrane_core::region::Region;

const SALT_BLOCK: u32 = 0x4649_0001;
const SALT_BEND: u32 = 0x4649_0002;
const SALT_TURN: u32 = 0x4649_0003;
const SALT_GRAIN: u32 = 0x4649_0004;

/// Below this share of a cell there are no fields.
pub const LEAST: f32 = 0.03;
/// Mean size of a block of strips (m).
const BLOCK_M: f64 = 300.0;
/// The borders bend by this much (m) on waves of this length (m).
const BEND_M: f64 = 9.0;
const BEND_WAVE_M: f32 = 160.0;
/// On level ground the direction turns on waves of this length (m).
const TURN_WAVE_M: f32 = 2500.0;
/// Width and length (m) of a strip near the place and far from it.
const NEAR: (f64, f64) = (30.0, 150.0);
const FAR: (f64, f64) = (65.0, 270.0);
/// "Far" begins at this walk (m of level ground).
const FAR_WALK_M: f64 = 1200.0;

/// The fields: straw, young green, brown earth, resting grass.
pub const COLORS: [[u8; 3]; 4] = [
    [196, 178, 118],
    [128, 142, 82],
    [138, 112, 82],
    [146, 150, 100],
];
const TREES: [u8; 3] = [92, 106, 66];
/// Difference in brightness between two pieces of one color, up and down.
const LIGHTER: f32 = 0.06;
/// Edge between two pieces: width (m) and how much darker.
const EDGE_M: f64 = 1.5;
const EDGE_DARK: f32 = 0.08;
/// Share of the blocks with a line of trees along the border, and its width (m).
const TREE_LINES: f32 = 0.2;
const TREE_LINE_M: f64 = 7.0;

/// What the fields need of the ground.
#[derive(Clone, Debug)]
pub struct Soil {
    grid: Option<WorkGrid>,
    /// Direction of the strips for each block of the work grid: cosine and sine of twice the
    /// angle, so that two opposite directions are the same.
    along: Vec<[f32; 2]>,
    /// Steepest ground with fields, as rise over run.
    steepest: f64,
    blocks: NoiseKey,
    bend: [KeyHash; 2],
    grain: KeyHash,
}

impl Default for Soil {
    fn default() -> Self {
        let key = |salt| NoiseKey::new(0, salt);
        Self {
            grid: None,
            along: Vec::new(),
            steepest: 0.0,
            blocks: key(SALT_BLOCK),
            bend: [
                KeyHash::new(key(SALT_BEND)),
                KeyHash::new(key(SALT_BEND + 1)),
            ],
            grain: KeyHash::new(key(SALT_GRAIN)),
        }
    }
}

fn freq(period_m: f32) -> Freq {
    // a fixed positive period is always valid
    Freq::from_period_m(period_m).unwrap_or(Freq(1))
}

fn unit(id: u32, salt: u32) -> f32 {
    to_unit(fmix(id ^ salt))
}

impl Soil {
    pub fn new(h: &History, land: &Land, farm_slope: f32, seed: u64) -> Result<Self, NodeError> {
        let g = &h.grid;
        let ground = g.mean(&land.h);
        let turn = KeyHash::new(NoiseKey::new(seed, SALT_TURN));
        let (w, rows) = (g.w as usize, g.h as usize);
        let raw: Vec<[f32; 2]> = (0..g.len())
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let z = |x: usize, y: usize| f64::from(ground[y * w + x]);
                let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
                let (y0, y1) = (y.saturating_sub(1), (y + 1).min(rows - 1));
                let run = |n: usize| n.max(1) as f64 * g.region.px;
                let gx = (z(x1, y) - z(x0, y)) / run(x1 - x0);
                let gy = (z(x, y1) - z(x, y0)) / run(y1 - y0);
                let slope = (gx * gx + gy * gy).sqrt();
                // twice the angle of the contour line, which is square to the gradient
                let s2 = (slope * slope).max(1e-12);
                let contour = DVec2::new((gy * gy - gx * gx) / s2, -2.0 * gx * gy / s2);
                let p = g.region.pixel_center(x as i64, y as i64);
                let v = simplex2_h(&turn, &lattice2(wpos(p), freq(TURN_WAVE_M))).v;
                let (sin, cos) = fmath::sin_cos64(6.0 * f64::from(v));
                let t = up(slope, 0.02, 0.05);
                let d = DVec2::new(cos, sin) * (1.0 - t) + contour * t;
                [d.x as f32, d.y as f32]
            })
            .collect();
        let key = |salt| NoiseKey::new(seed, salt);
        Ok(Self {
            grid: Some(*g),
            along: raw,
            steepest: f64::from(farm_slope) / 100.0,
            blocks: key(SALT_BLOCK),
            bend: [
                KeyHash::new(key(SALT_BEND)),
                KeyHash::new(key(SALT_BEND + 1)),
            ],
            grain: KeyHash::new(key(SALT_GRAIN)),
        })
    }

    pub fn bytes(&self) -> u64 {
        self.along.len() as u64 * 8
    }

    /// Smooth noise, -1 to 1, on two waves around `size` m.
    pub fn grain(&self, p: DVec2, size: f64) -> f32 {
        let at = |wave: f64| simplex2_h(&self.grain, &lattice2(wpos(p), freq(wave as f32))).v;
        0.6 * at(2.0 * size) + 0.4 * at(0.6 * size)
    }

    /// The ground at pixel `(x, y)` of `r` is too steep for a field.
    pub fn too_steep(&self, height: &Field, r: Region, x: u32, y: u32) -> bool {
        let [hx, hy] = height.region.world_px();
        let [rx, ry] = r.world_px();
        let (x, y) = (i64::from(x) + rx - hx, i64::from(y) + ry - hy);
        let z = |dx: i64, dy: i64| {
            let v = height.get_clamped(x + dx, y + dy, 0);
            if v.is_finite() { f64::from(v) } else { 0.0 }
        };
        let gx = z(1, 0) - z(-1, 0);
        let gy = z(0, 1) - z(0, -1);
        let limit = 2.0 * r.px * self.steepest;
        gx * gx + gy * gy > limit * limit
    }

    fn block(&self, grid: &WorkGrid, h: &History, cell: [i64; 2], id: u32) -> Block {
        let (at, _) = feature_point(self.blocks, cell[0], cell[1], 0.9);
        let middle = DVec2::new(
            cell[0] as f64 + f64::from(at[0]),
            cell[1] as f64 + f64::from(at[1]),
        ) * BLOCK_M;
        let far = up(f64::from(sample(grid, &h.walk_m, middle)), 0.0, FAR_WALK_M);
        let some = f64::from(unit(id, 1));
        let [c2, s2] = self.along[nearest(grid, middle)];
        let angle = 0.5 * fmath::atan2(s2, c2) + 0.24 * (unit(id, 2) - 0.5);
        let (sin, cos) = fmath::sin_cos(angle);
        let along = DVec2::new(f64::from(cos), f64::from(sin));
        Block {
            cell,
            id,
            middle,
            along,
            across: DVec2::new(-along.y, along.x),
            wide: (NEAR.0 + (FAR.0 - NEAR.0) * far) * (0.8 + 0.4 * some),
            long: NEAR.1 + (FAR.1 - NEAR.1) * far,
            some,
            trees: unit(id, 7) < TREE_LINES,
        }
    }

    /// The color of the field at `p`; `None` between the fields. `last` keeps the block and the
    /// piece of the pixel before; it changes only the time.
    pub fn piece(&self, h: &History, p: DVec2, px: f64, last: &mut Last) -> Option<Rgb> {
        let grid = self.grid.as_ref()?;
        let at = lattice2(wpos(p), freq(BEND_WAVE_M));
        let bend = |k: usize| BEND_M * f64::from(simplex2_h(&self.bend[k], &at).v);
        let q = p + DVec2::new(bend(0), bend(1));
        let near = cellular2(self.blocks, &lattice2(wpos(q), freq(BLOCK_M as f32)), 0.9);
        let b = match last.block {
            Some(b) if b.cell == near.cell => b,
            _ => {
                last.piece = None;
                *last.block.insert(self.block(grid, h, near.cell, near.id))
            }
        };

        let d = q - b.middle;
        let v = d.dot(b.across) / b.wide + b.some;
        let row = v.floor();
        let row_id = fmix(b.id ^ (row as i64 as u32).wrapping_mul(0x9E37_79B1));
        let shift = f64::from(unit(row_id, 3));
        let u = d.dot(b.along) / b.long + shift;
        let column = u.floor();
        let id = fmix(row_id ^ (column as i64 as u32).wrapping_mul(0x85EB_CA77));
        let color = match last.piece {
            Some((old, color)) if old == id => color,
            _ => {
                // a piece is a field or not as a whole: the share at its middle decides
                let middle = b.middle
                    + b.along * ((column + 0.5 - shift) * b.long)
                    + b.across * ((row + 0.5 - b.some) * b.wide);
                let share = sample(grid, &h.field_share, middle);
                let color = (0.1 + 0.8 * unit(id, 4) <= share).then(|| {
                    let light = 1.0 + LIGHTER * (2.0 * unit(id, 6) - 1.0);
                    rgb(COLORS[(unit(id, 5) * 4.0) as usize % 4]).map(|v| v * light)
                });
                last.piece = Some((id, color));
                color
            }
        };
        let mut c = color?;
        let border = 0.5 * f64::from(near.f2 - near.f1) * BLOCK_M;
        let edge = ((v - row).min(row + 1.0 - v) * b.wide)
            .min((u - column).min(column + 1.0 - u) * b.long)
            .min(border);
        let dark = ((0.5 * (EDGE_M + px) - edge) / px).clamp(0.0, (EDGE_M / px).min(1.0));
        c = c.map(|v| v * (1.0 - EDGE_DARK * dark as f32));
        if b.trees && border < TREE_LINE_M {
            // single crowns, not a wall
            let crowns = self.grain(p, 9.0) + 0.35;
            let t = ((TREE_LINE_M - border) / px.max(3.0)).min(1.0) as f32;
            c = mix(c, rgb(TREES), (t * crowns * 1.6).clamp(0.0, 0.8));
        }
        Some(c)
    }
}

/// One block of strips.
#[derive(Clone, Copy, Debug)]
struct Block {
    cell: [i64; 2],
    id: u32,
    middle: DVec2,
    along: DVec2,
    across: DVec2,
    wide: f64,
    long: f64,
    some: f64,
    trees: bool,
}

/// The block and the piece of the pixel before.
#[derive(Default)]
pub struct Last {
    block: Option<Block>,
    piece: Option<(u32, Option<Rgb>)>,
}

/// The block of the work grid that holds `p` (the nearest one outside).
pub fn nearest(g: &WorkGrid, p: DVec2) -> usize {
    let q = ((p - g.region.origin) / g.region.px).floor();
    let x = q.x.clamp(0.0, f64::from(g.w - 1)) as usize;
    let y = q.y.clamp(0.0, f64::from(g.h - 1)) as usize;
    y * g.w as usize + x
}
