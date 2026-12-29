//! `form3d.pattern`: tileable material patterns (plan 3.10): masonry, wood planks, wood rings,
//! cells with cracks, hex tiles, stripes, studs and weave.
//!
//! A pattern is a function of the position inside one repeat tile, `(u, v)` in `[0, 1)`. Every
//! random choice (a brick's height, a cell's point) is hashed from a cell index taken modulo the
//! number of cells of the tile, so the tile repeats with no seam. The node reads the tile
//! position as `x.rem_euclid(T) / T` from the world position of the pixel centre: the remainder
//! is exact in floating point, so two pixels one tile apart get the same bits.
//!
//! [`sample`] is shared with Volume Displace (its triplanar mode).

use crate::common::{
    Cancel, centre_of, finite, int_in, metres, metres_log, ratio, seed_of, smooth64,
};
use crate::noise3::pfbm;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::noise::value::NoiseKey;
use terrane_core::ops::{fmath, hash, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::spec::{Locality, NodeCost, NodeSpec, OutputSpec};

/// The pattern kinds, as `(option id, label)`.
pub const KINDS: &[(&str, &str)] = &[
    ("masonry", "Masonry"),
    ("planks", "Wood planks"),
    ("rings", "Wood rings"),
    ("cells", "Cells and cracks"),
    ("hex", "Hex tiles"),
    ("stripes", "Stripes"),
    ("studs", "Studs"),
    ("weave", "Weave"),
];

/// A pattern kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Masonry,
    Planks,
    Rings,
    Cells,
    Hex,
    Stripes,
    Studs,
    Weave,
}

impl Kind {
    /// The kind of an option id of [`KINDS`].
    pub fn from_id(id: &str) -> Result<Self, NodeError> {
        Ok(match id {
            "masonry" => Kind::Masonry,
            "planks" => Kind::Planks,
            "rings" => Kind::Rings,
            "cells" => Kind::Cells,
            "hex" => Kind::Hex,
            "stripes" => Kind::Stripes,
            "studs" => Kind::Studs,
            "weave" => Kind::Weave,
            other => {
                return Err(NodeError::bad_param(
                    "pattern",
                    format!("unknown pattern `{other}`"),
                ));
            }
        })
    }
}

/// Settings of a pattern tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pattern {
    pub kind: Kind,
    /// Cells (rows, strands, columns) across the tile, at least 1.
    pub count: u32,
    /// Width of the joints, as a part of a cell (`0..0.45`).
    pub groove: f64,
    /// Width of the rounded edge, as a part of a cell (`0..1`).
    pub bevel: f64,
    /// Height variation from cell to cell (`0..1`).
    pub jitter: f64,
    pub key: NoiseKey,
}

/// One pattern value: `height` in `[0, 1]` (1 = top of a cell), `joint` in `[0, 1]` (1 in the
/// joints and on the rounded edges).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatternSample {
    pub height: f64,
    pub joint: f64,
}

/// `sqrt(3) / 2`: the row height of a hex grid with unit spacing.
const SQRT3_2: f64 = 0.866_025_403_784_438_6;

/// Hash salt of the per-cell height factor ([`Pattern::lift`]).
const SALT_LIFT: u32 = 0x51ED_270B;
/// Hash salt of the sideways shift of a plank row.
const SALT_PLANK_SHIFT: u32 = 0x0B0A_7D11;
/// Noise salt of the wood grain warp of planks.
const SALT_PLANK_GRAIN: u32 = 0x6A11;
/// Hash salts of the x and y jitter of a ring centre.
const SALT_RING_CENTRE: (u32, u32) = (0x1F00, 0x2F00);
/// Noise salt of the warp of wood rings.
const SALT_RING_WARP: u32 = 0x7123;
/// Hash salts of the x and y position of a cell point.
const SALT_CELL_POINT: (u32, u32) = (0x3C00, 0x4C00);
/// Hash salt of the height factor of a weave strand.
const SALT_WEAVE_STRAND: u32 = 0x5A00;

/// Radius of one ring disc, in cells: a little under half a cell, so discs never touch.
const RING_RADIUS: f64 = 0.44;
/// Largest move of a ring centre from its cell centre, in cells (a hand-made look).
const RING_CENTRE_JITTER: f64 = 0.08;
/// Rings per disc radius.
const RINGS_PER_RADIUS: f64 = 6.0;
/// Radius of one stud, in cells: the studs stand apart with a flat gap between them.
const STUD_RADIUS: f64 = 0.34;
/// Width of the soft joint edge around a stud, in cells.
const STUD_EDGE: f64 = 0.03;
/// A cell point lies in `[CELL_POINT_MIN, CELL_POINT_MIN + CELL_POINT_SPAN)` of its cell, so two
/// points never coincide.
const CELL_POINT_MIN: f64 = 0.1;
/// See [`CELL_POINT_MIN`].
const CELL_POINT_SPAN: f64 = 0.8;
/// Planks: board height is `GRAIN_BASE + GRAIN_DEPTH * grain`, grain in `[0, 1]`.
const GRAIN_BASE: f64 = 0.85;
/// See [`GRAIN_BASE`].
const GRAIN_DEPTH: f64 = 0.15;
/// Rings: disc height is `RING_BASE + RING_DEPTH * rings`, rings in `[0, 1]`.
const RING_BASE: f64 = 0.8;
/// See [`RING_BASE`].
const RING_DEPTH: f64 = 0.2;
/// Weave: a strand rises and falls by `WEAVE_SWING` around `WEAVE_MID`.
const WEAVE_MID: f64 = 0.7;
/// See [`WEAVE_MID`].
const WEAVE_SWING: f64 = 0.3;

impl Pattern {
    /// The rounded-edge profile at distance `d` (cell units) from a joint's centre line: 0 inside
    /// the joint, 1 past the bevel.
    #[inline]
    fn edge(&self, d: f64) -> f64 {
        let g = 0.5 * self.groove;
        let b = (0.5 * self.bevel).max(0.01);
        smooth64(g, g + b, d)
    }

    /// A random number in `[0, 1)` of cell `(i, j)` (already wrapped to the tile).
    #[inline]
    fn rand(&self, i: i64, j: i64, salt: u32) -> f64 {
        f64::from(hash::to_unit(hash::hash(
            self.key.seed,
            self.key.salt ^ salt,
            i,
            j,
            0,
        )))
    }

    /// Height factor of a cell: `1 - jitter * random`.
    #[inline]
    fn lift(&self, i: i64, j: i64) -> f64 {
        1.0 - self.jitter * self.rand(i, j, SALT_LIFT)
    }

    fn sample_of(&self, top: f64, d: f64, lift: f64) -> PatternSample {
        let e = self.edge(d);
        PatternSample {
            height: (e * top * lift).clamp(0.0, 1.0),
            joint: 1.0 - e,
        }
    }
}

/// The pattern at tile position `(u, v)` (`[0, 1)`; other values are wrapped).
pub fn sample(p: &Pattern, u: f64, v: f64) -> PatternSample {
    let u = u.rem_euclid(1.0);
    let v = v.rem_euclid(1.0);
    let n = p.count.max(1) as i64;
    match p.kind {
        Kind::Masonry => masonry(p, u, v, n),
        Kind::Planks => planks(p, u, v, n),
        Kind::Rings => rings(p, u, v, n),
        Kind::Cells => cells(p, u, v, n),
        Kind::Hex => hex(p, u, v, n),
        Kind::Stripes => stripes(p, u, n),
        Kind::Studs => studs(p, u, v, n),
        Kind::Weave => weave(p, u, v, n),
    }
}

/// The cell `(i, j)` of an `n x n` grid that holds tile position `(u, v)`, and the position in
/// cells.
fn grid_cell(u: f64, v: f64, n: i64) -> ((i64, i64), (f64, f64)) {
    let (x, y) = (u * n as f64, v * n as f64);
    let (i, j) = (
        (x.floor() as i64).clamp(0, n - 1),
        (y.floor() as i64).clamp(0, n - 1),
    );
    ((i, j), (x, y))
}

/// Bricks in running bond: an even number of rows, each row shifted by half a brick.
fn masonry(p: &Pattern, u: f64, v: f64, n: i64) -> PatternSample {
    let rows = (n + (n & 1)).max(2);
    let bricks = (rows / 2).max(1);
    let y = v * rows as f64;
    let row = (y.floor() as i64).clamp(0, rows - 1);
    let fy = y - row as f64;
    let x = u * bricks as f64 + 0.5 * (row & 1) as f64;
    let col = x.floor() as i64;
    let fx = x - col as f64;
    let d = (2.0 * fx.min(1.0 - fx)).min(fy.min(1.0 - fy));
    p.sample_of(1.0, d, p.lift(col.rem_euclid(bricks), row))
}

/// Rows of two boards each, every row shifted at random, with a warped wood grain.
fn planks(p: &Pattern, u: f64, v: f64, n: i64) -> PatternSample {
    let y = v * n as f64;
    let row = (y.floor() as i64).clamp(0, n - 1);
    let fy = y - row as f64;
    let shift = 0.5 * p.rand(row, 0, SALT_PLANK_SHIFT);
    let x = (u - shift).rem_euclid(1.0) * 2.0;
    let board = (x.floor() as i64).clamp(0, 1);
    let fx = x - board as f64;
    let d = (fx.min(1.0 - fx) * 0.5 * n as f64).min(fy.min(1.0 - fy));
    let warp = f64::from(pfbm(
        p.key.with_salt(p.key.salt ^ SALT_PLANK_GRAIN),
        u,
        v,
        2,
        3,
    ));
    let grain = 0.5 + 0.5 * fmath::cos64(std::f64::consts::TAU * (3.0 * fy + 0.9 * warp));
    p.sample_of(GRAIN_BASE + GRAIN_DEPTH * grain, d, p.lift(board, row))
}

/// One disc of warped growth rings per cell, its centre moved a little at random.
fn rings(p: &Pattern, u: f64, v: f64, n: i64) -> PatternSample {
    let ((i, j), (x, y)) = grid_cell(u, v, n);
    let (salt_x, salt_y) = SALT_RING_CENTRE;
    let cx = i as f64 + 0.5 + RING_CENTRE_JITTER * (p.rand(i, j, salt_x) - 0.5);
    let cy = j as f64 + 0.5 + RING_CENTRE_JITTER * (p.rand(i, j, salt_y) - 0.5);
    let r = ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt();
    let warp = f64::from(pfbm(
        p.key.with_salt(p.key.salt ^ SALT_RING_WARP),
        u,
        v,
        n as u32,
        2,
    ));
    let rings = 0.5
        + 0.5
            * fmath::cos64(
                std::f64::consts::TAU * (RINGS_PER_RADIUS * r / RING_RADIUS + 0.35 * warp),
            );
    p.sample_of(
        RING_BASE + RING_DEPTH * rings,
        RING_RADIUS - r,
        p.lift(i, j),
    )
}

/// Voronoi cells: one random point per grid cell; the joints are the cell borders.
fn cells(p: &Pattern, u: f64, v: f64, n: i64) -> PatternSample {
    let (x, y) = (u * n as f64, v * n as f64);
    let point = |a: i64, b: i64| cell_point(p, a, b, n);
    let (ba, bb, bx, by) = nearest_cell_point(x, y, &point);
    let mut edge = f64::MAX;
    for b in bb - 2..=bb + 2 {
        for a in ba - 2..=ba + 2 {
            if a == ba && b == bb {
                continue;
            }
            let (px, py) = point(a, b);
            let (dx, dy) = (px - bx, py - by);
            let len = (dx * dx + dy * dy).sqrt();
            if len <= 1e-12 {
                continue;
            }
            // Distance to the bisector of the two points, on the near side.
            let (mx, my) = (0.5 * (px + bx), 0.5 * (py + by));
            let dist = ((mx - x) * dx + (my - y) * dy) / len;
            edge = edge.min(dist);
        }
    }
    p.sample_of(
        1.0,
        edge.max(0.0),
        p.lift(ba.rem_euclid(n), bb.rem_euclid(n)),
    )
}

/// The random point of grid cell `(a, b)` (any integers; the random part wraps to the tile).
fn cell_point(p: &Pattern, a: i64, b: i64, n: i64) -> (f64, f64) {
    let (wa, wb) = (a.rem_euclid(n), b.rem_euclid(n));
    let (salt_x, salt_y) = SALT_CELL_POINT;
    (
        a as f64 + CELL_POINT_MIN + CELL_POINT_SPAN * p.rand(wa, wb, salt_x),
        b as f64 + CELL_POINT_MIN + CELL_POINT_SPAN * p.rand(wa, wb, salt_y),
    )
}

/// The cell `(a, b)` whose point is nearest to `(x, y)` among the 3 x 3 cells around it, and
/// that point.
fn nearest_cell_point(
    x: f64,
    y: f64,
    point: &dyn Fn(i64, i64) -> (f64, f64),
) -> (i64, i64, f64, f64) {
    let (ix, iy) = (x.floor() as i64, y.floor() as i64);
    let mut best = (f64::MAX, 0i64, 0i64, 0.0f64, 0.0f64);
    for b in iy - 1..=iy + 1 {
        for a in ix - 1..=ix + 1 {
            let (px, py) = point(a, b);
            let d2 = (px - x) * (px - x) + (py - y) * (py - y);
            if d2 < best.0 {
                best = (d2, a, b, px, py);
            }
        }
    }
    let (_, a, b, px, py) = best;
    (a, b, px, py)
}

/// Hexagons with unit width: an even number of rows of about `n` hexes each.
fn hex(p: &Pattern, u: f64, v: f64, n: i64) -> PatternSample {
    let rows = {
        let r = (2.0 * n as f64 / 3f64.sqrt()).round() as i64;
        (r + (r & 1)).max(2)
    };
    let x = u * n as f64;
    let yr = v * rows as f64;
    let y = yr * SQRT3_2;
    let j0 = yr.floor() as i64;
    let mut best = (f64::MAX, 0i64, 0i64, 0.0f64, 0.0f64);
    for j in j0 - 1..=j0 + 1 {
        let off = 0.5 * (j.rem_euclid(2)) as f64;
        let cy = (j as f64 + 0.5) * SQRT3_2;
        let i0 = (x - off).floor() as i64;
        for i in i0 - 1..=i0 + 1 {
            let cx = i as f64 + 0.5 + off;
            let d2 = (cx - x) * (cx - x) + (cy - y) * (cy - y);
            if d2 < best.0 {
                best = (d2, i, j, x - cx, y - cy);
            }
        }
    }
    let (_, i, j, dx, dy) = best;
    // Hex distance from the centre: the largest projection on the three edge normals.
    let m = dx
        .abs()
        .max((0.5 * dx + SQRT3_2 * dy).abs())
        .max((-0.5 * dx + SQRT3_2 * dy).abs());
    p.sample_of(1.0, 0.5 - m, p.lift(i.rem_euclid(n), j.rem_euclid(rows)))
}

/// `n` stripes across `u`.
fn stripes(p: &Pattern, u: f64, n: i64) -> PatternSample {
    let x = u * n as f64;
    let i = (x.floor() as i64).clamp(0, n - 1);
    let f = x - i as f64;
    p.sample_of(1.0, f.min(1.0 - f), p.lift(i, 0))
}

/// One round dome per cell.
fn studs(p: &Pattern, u: f64, v: f64, n: i64) -> PatternSample {
    let ((i, j), (x, y)) = grid_cell(u, v, n);
    let (dx, dy) = (x - i as f64 - 0.5, y - j as f64 - 0.5);
    let r = (dx * dx + dy * dy).sqrt();
    let dome = (1.0 - (r / STUD_RADIUS) * (r / STUD_RADIUS))
        .max(0.0)
        .sqrt();
    let lift = p.lift(i, j);
    PatternSample {
        height: (dome * lift).clamp(0.0, 1.0),
        joint: 1.0 - smooth64(0.0, STUD_EDGE, STUD_RADIUS - r),
    }
}

/// Over-under weave: horizontal and vertical strands that rise and fall in turn.
fn weave(p: &Pattern, u: f64, v: f64, n: i64) -> PatternSample {
    let n = (n + (n & 1)).max(2);
    let (x, y) = (u * n as f64, v * n as f64);
    let (i, j) = (x.floor() as i64, y.floor() as i64);
    let (fx, fy) = (x - i as f64, y - j as f64);
    let ph = p.edge(fy.min(1.0 - fy));
    let pv = p.edge(fx.min(1.0 - fx));
    let sj = if j.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
    let si = if i.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
    let pi = std::f64::consts::PI;
    let level_h = WEAVE_MID + WEAVE_SWING * fmath::sin64(pi * x) * sj;
    let level_v = WEAVE_MID - WEAVE_SWING * fmath::sin64(pi * y) * si;
    let lh = 1.0 - 0.5 * p.jitter * p.rand(j.rem_euclid(n), 0, SALT_WEAVE_STRAND);
    let lv = 1.0 - 0.5 * p.jitter * p.rand(i.rem_euclid(n), 1, SALT_WEAVE_STRAND);
    PatternSample {
        height: (level_h * ph * lh).max(level_v * pv * lv).clamp(0.0, 1.0),
        joint: 1.0 - ph.max(pv),
    }
}

/// Studs are round and have no joints.
const HAS_JOINTS: Cond = Cond::IsNot {
    param: "pattern",
    value: CondValue::Enum("studs"),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "pattern",
        "Pattern",
        ParamKind::Enum {
            options: KINDS,
            default: "masonry",
        },
    )
    .help("The kind of pattern.")
    .ui(terrane_core::params::UiHint::Dropdown),
    metres_log("tile_size", "Tile size", (1.0, 1.0e5), (64.0, 8192.0), 2048.0)
        .help("Size of one repeat tile in metres. The pattern repeats exactly after this distance.")
        .mutation(0.1),
    crate::common::int("count", "Count", 1, 64, 8)
        .help("Number of cells across one tile (rows of bricks, planks, strands or tiles). Masonry and weave round it up to an even number.")
        .mutation(0.1),
    metres("depth", "Depth", (0.0, 2000.0), (0.0, 100.0), 20.0)
        .help("Height of the cells above the joints, in metres.")
        .mutation(0.2),
    metres("base", "Base", (-10_000.0, 10_000.0), (-500.0, 500.0), 0.0)
        .help("Height of the bottom of the joints, in metres."),
    ratio("groove", "Joint width", (0.0, 0.45), 0.08)
        .visible_when(HAS_JOINTS)
        .help("Width of the joints between cells, as a part of a cell.")
        .mutation(0.2),
    ratio("bevel", "Bevel", (0.0, 1.0), 0.25)
        .visible_when(HAS_JOINTS)
        .help("Width of the rounded cell edges, as a part of a cell.")
        .mutation(0.2),
    ratio("jitter", "Height variation", (0.0, 1.0), 0.3)
        .help("How much the heights of the cells differ.")
        .mutation(0.2),
    ratio("roughness", "Roughness", (0.0, 1.0), 0.1)
        .help("Fine bumps on the surface, as a part of the depth. They repeat with the tile.")
        .mutation(0.2),
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Picks other random cell heights and shapes."),
];

const OUTPUTS: &[OutputSpec] = &[
    OutputSpec::new("height", "Height", PortKind::Height),
    OutputSpec::new("pattern", "Pattern", PortKind::Mask),
    OutputSpec::new("joints", "Joints", PortKind::Mask),
];

/// The spec of Pattern.
pub static SPEC: NodeSpec = NodeSpec {
    help: "Makes a tileable material pattern: masonry, wood planks, wood rings, cells with \
           cracks, hex tiles, stripes, studs or weave. The tile repeats with no seam. Outputs \
           a height, the pattern as a mask (0 in the joints, 1 on top) and a joints mask.",
    params: PARAMS,
    outputs: OUTPUTS,
    locality: Locality::Pointwise,
    cost: NodeCost {
        ns_per_px: 110.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 0,
    },
    ..NodeSpec::new("form3d.pattern", "Pattern", "form3d")
};

/// The settings of a Pattern node.
#[derive(Clone, Copy, Debug)]
pub struct PatternOp {
    pub pattern: Pattern,
    pub tile: f64,
    pub depth: f64,
    pub base: f64,
    pub roughness: f64,
}

impl PatternOp {
    /// The settings from normalised params and the world seed.
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let tile = finite(p, "tile_size")?;
        if tile <= 0.0 {
            return Err(NodeError::bad_param("tile_size", "must be positive"));
        }
        let seed = seed_of(p, world_seed)?;
        Ok(Self {
            pattern: Pattern {
                kind: Kind::from_id(p.choice("pattern")?)?,
                count: int_in(p, "count", 1, 64)? as u32,
                groove: finite(p, "groove")?.clamp(0.0, 0.45),
                bevel: finite(p, "bevel")?.clamp(0.0, 1.0),
                jitter: finite(p, "jitter")?.clamp(0.0, 1.0),
                key: NoiseKey::new(seed, 0x0F03_D0A7),
            },
            tile,
            depth: finite(p, "depth")?,
            base: finite(p, "base")?,
            roughness: finite(p, "roughness")?.clamp(0.0, 1.0),
        })
    }

    /// `(height, pattern, joints)` at the world position `(x, y)` metres.
    pub fn at(&self, x: f64, y: f64) -> (f32, f32, f32) {
        let u = x.rem_euclid(self.tile) / self.tile;
        let v = y.rem_euclid(self.tile) / self.tile;
        let s = sample(&self.pattern, u, v);
        let rough = if self.roughness > 0.0 {
            let k = self.pattern.key.with_salt(0x0F03_0B0E);
            0.5 * self.roughness * f64::from(pfbm(k, u, v, self.pattern.count.saturating_mul(4), 3))
        } else {
            0.0
        };
        (
            (self.base + self.depth * (s.height + rough)) as f32,
            s.height as f32,
            s.joint as f32,
        )
    }
}

/// The Pattern node.
pub struct PatternNode;

impl Node for PatternNode {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let op = PatternOp::new(ctx.p(), ctx.world().seed)?;
        let [ox, oy] = r.world_px();
        let w = r.w as usize;
        let cancel = Cancel(ctx.cancel_handle());
        let mut h = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
        let mut m = Field::new(FieldKind::Mask, r);
        let mut j = Field::new(FieldKind::Mask, r);
        par::for_rows_mut_n(&mut [&mut h, &mut m, &mut j], |rows, bands| {
            if cancel.is_set() {
                return;
            }
            let [hb, mb, jb] = bands else { return };
            for (k, y) in rows.enumerate() {
                for x in 0..w {
                    let (cx, cy) = centre_of(r.px, ox + x as i64, oy + i64::from(y));
                    let (a, b, c) = op.at(cx, cy);
                    let i = k * w + x;
                    hb[i] = a;
                    mb[i] = b;
                    jb[i] = c;
                }
            }
        });
        cancel.check()?;
        ctx.cancelled()?;
        ctx.set("height", h);
        ctx.set("pattern", m);
        ctx.set("joints", j);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            // the cellular and hex kinds search 9 to 25 neighbours per pixel (rule 11, docs)
            max_ns_per_px: Some(400.0),
            // Crisp joints are point-sampled: below about 40 pixels per cell the box-filtered
            // fine result differs from the coarse one by more than 2 % at the joints (aliasing,
            // not a fault). tests/nodes.rs checks coherence where the cells are resolved.
            coherence_rms: None,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    fn pat(kind: Kind, count: u32) -> Pattern {
        Pattern {
            kind,
            count,
            groove: 0.08,
            bevel: 0.25,
            jitter: 0.3,
            key: NoiseKey::new(5, 9),
        }
    }

    const ALL: [Kind; 8] = [
        Kind::Masonry,
        Kind::Planks,
        Kind::Rings,
        Kind::Cells,
        Kind::Hex,
        Kind::Stripes,
        Kind::Studs,
        Kind::Weave,
    ];

    #[test]
    fn every_kind_parses_and_is_bounded() {
        for (id, _) in KINDS {
            Kind::from_id(id).unwrap();
        }
        assert!(Kind::from_id("nope").is_err());
        for k in ALL {
            let p = pat(k, 6);
            let (mut lo, mut hi) = (f64::MAX, f64::MIN);
            for i in 0..97 {
                for j in 0..97 {
                    let s = sample(&p, i as f64 / 97.0, j as f64 / 97.0);
                    assert!((0.0..=1.0).contains(&s.height), "{k:?}");
                    assert!((0.0..=1.0).contains(&s.joint), "{k:?}");
                    lo = lo.min(s.height);
                    hi = hi.max(s.height);
                }
            }
            assert!(lo < 0.05 && hi > 0.6, "{k:?}: {lo}..{hi}");
        }
    }

    /// The tile edge is not a seam: values just inside the edge match values just across it
    /// (both sides of the edge are the same continuous pattern).
    #[test]
    fn every_kind_is_continuous_across_the_tile_edge() {
        for k in ALL {
            for count in [1, 3, 6] {
                let p = Pattern {
                    groove: 0.2,
                    bevel: 0.6,
                    ..pat(k, count)
                };
                let e = 1e-9;
                for t in 0..50 {
                    let s = (t as f64 + 0.37) / 50.0;
                    let a = sample(&p, 1.0 - e, s).height;
                    let b = sample(&p, 0.0, s).height;
                    assert!((a - b).abs() < 1e-3, "{k:?} {count} u-edge at {s}: {a} {b}");
                    let a = sample(&p, s, 1.0 - e).height;
                    let b = sample(&p, s, 0.0).height;
                    assert!((a - b).abs() < 1e-3, "{k:?} {count} v-edge at {s}: {a} {b}");
                }
            }
        }
    }

    #[test]
    fn the_tile_repeats_exactly() {
        for (id, _) in KINDS {
            let params = Params::defaults(PARAMS)
                .with("pattern", ParamValue::Enum((*id).into()))
                .with("tile_size", ParamValue::Float(64.0));
            let op = PatternOp::new(&Params::normalize(PARAMS, &params).unwrap(), 3).unwrap();
            for i in -40i64..40 {
                for j in [-7i64, 0, 13] {
                    let (x, y) = centre_of(2.0, i, j);
                    let a = op.at(x, y);
                    let b = op.at(x + 64.0, y - 128.0);
                    assert_eq!(a.0.to_bits(), b.0.to_bits(), "{id}");
                    assert_eq!(a.1.to_bits(), b.1.to_bits(), "{id}");
                    assert_eq!(a.2.to_bits(), b.2.to_bits(), "{id}");
                }
            }
        }
    }

    #[test]
    fn node_writes_every_output_and_tiles_exactly() {
        let params = Params::defaults(PARAMS)
            .with("tile_size", ParamValue::Float(64.0))
            .with("pattern", ParamValue::Enum("hex".into()));
        let r = Region::on_grid(1.0, -10, 5, 160, 70);
        let mut b = MemBackend::new(&SPEC, r).with_params(&params).unwrap();
        b.run(&PatternNode).unwrap();
        let h = b.output_field("height").unwrap().clone();
        assert!(h.all_finite());
        assert!(b.output_field("pattern").is_some());
        assert!(b.output_field("joints").is_some());
        // pixel x and x + 64 (one tile) are equal
        for y in 0..70u32 {
            for x in 0..96u32 {
                assert_eq!(h.get(x, y, 0), h.get(x + 64, y, 0));
            }
        }
    }

    #[test]
    fn bad_params_are_errors() {
        let params = Params::defaults(PARAMS).with("pattern", ParamValue::Enum("x".into()));
        assert!(PatternOp::new(&params, 0).is_err());
        let params = Params::defaults(PARAMS).with("tile_size", ParamValue::Float(0.0));
        assert!(PatternOp::new(&params, 0).is_err());
    }
}
