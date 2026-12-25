//! `surface.rock_layers`: Rock Layers (strata). Tilted, folded beds with hard and soft layers
//! and shaped risers (plan 3.6).
//!
//! # Method
//!
//! The strata coordinate of a pixel is `s = h + tan(tilt) (p . dip) + fold * N_fold(p) +
//! distortion * N_warp(p)` (metres; `p` the world position, `dip` the unit vector of the dip
//! direction, `N` gradient fBm). Layer `i` spans `b_i <= s / thickness < b_(i+1)` with
//! `b_i = i + 0.45 variation hash(i)` (so layers differ in thickness and never overlap). A layer
//! is hard when `hash(i) < hard_ratio`. Inside a layer, with `u` the position in the layer
//! (0..1), the candidate height is remapped by a symmetric sigmoid of steepness
//! `p = 1 + 8 riser` (hard) or `1 + riser` (soft): `F = h + (sigmoid(u) - u) * layer thickness`.
//! Hard layers make a steep riser between two flat benches; soft layers stay close to the
//! slope. The sigmoid is symmetric, so the change has no mean bias within a layer.
//!
//! Anti-aliasing: when a layer spans less than about three pixels across the ground
//! (`|grad s| px / thickness` above 0.35) the change fades out, so far views do not alias.
//!
//! Per block (HL27, own design; off by default, the result before HL27): the ground is cut into
//! Voronoi blocks (cellular noise of cell size `block_size`, `noise::cellular`; the block is the
//! region of the nearest feature point). Block `k` adds `o_k + t_k . (p - c_k)` to `s`, with
//! `c_k` its feature point, `o_k = block_offset * hash_signed(k)` and `t_k` a vector of length
//! `tan(block_tilt) sqrt(hash(k))` in a hashed direction. So every block has its own strata
//! offset and tilt, and the layers jump at the block edges like at faults. The shift fades out
//! when a block spans less than about three pixels (as the offsets of Rock Joints do). The
//! sigmoid change keeps no mean bias within a layer in every block, and the volume rule
//! corrects what is left, as for the default mode.
//!
//! Outputs besides `height` (from the input height): `layer_id` (the layer index, nearest
//! upsampling), `riser` (1 on the steep part of a hard layer), `hardness` (per layer: 0.6..1
//! hard, 0..0.4 soft; layers too thin to see blend to the mean). The change goes through the
//! volume rule ([`crate::rule`]).
//!
//! Resolution coherence (rule 4) is tested by the pack itself (`tests/nodes.rs`) on every
//! output but `layer_id`: an id map cannot be box-filtered.

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, Node};
use terrane_core::noise::cellular::cellular2;
use terrane_core::noise::fbm::{FbmMode, FbmPlan};
use terrane_core::noise::value::NoiseKey;
use terrane_core::ops::hash::{fmix, hash, hash_unit, hash_word, to_signed, to_unit};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Locality, NodeSpec, OutputSpec, Upsample};
use terrane_core::world::WorldInfo;

use crate::common::{
    COMMON, Cancel, centre, cost, fade, fbm, grad_at, lattice, metres, metres_log, noise_field,
    number, offset_in, seed_of, sigmoid,
};
use crate::rule::{self, SurfaceOp};

const SALT_BOUND: u32 = 0x5157_0001;
const SALT_HARD: u32 = 0x5157_0002;
const SALT_HARDNESS: u32 = 0x5157_0003;
const SALT_FOLD: u32 = 0x5157_0004;
const SALT_WARP: u32 = 0x5157_0005;
const SALT_BLOCK: u32 = 0x5157_0006;
const SALT_BLOCK_OFFSET: u32 = 0x5157_0007;
const SALT_BLOCK_TILT: u32 = 0x5157_0008;

/// Jitter of the block feature points (Per block mode).
const BLOCK_JITTER: f32 = 0.9;

/// The block parameters are visible only in Per block mode.
const PER_BLOCK: Cond = Cond::Is {
    param: "per_block",
    value: CondValue::Bool(true),
};

static PARAMS: &[ParamSpec] = &[
    metres_log("thickness", "Thickness", (0.5, 2000.0), (5.0, 200.0), 30.0)
        .group("Layers")
        .mutation(0.2)
        .help("Average thickness of one layer, in metres."),
    number(
        "variation",
        "Variation",
        (0.0, 1.0),
        (0.0, 1.0),
        0.5,
        Unit::None,
    )
    .group("Layers")
    .mutation(0.2)
    .help("How much the layers differ in thickness."),
    number(
        "hard_ratio",
        "Hard layers",
        (0.0, 1.0),
        (0.0, 1.0),
        0.4,
        Unit::None,
    )
    .group("Layers")
    .mutation(0.2)
    .help("Share of hard layers. Hard layers form steep risers; soft layers form gentle slopes."),
    number(
        "riser",
        "Riser sharpness",
        (0.0, 1.0),
        (0.0, 1.0),
        0.7,
        Unit::None,
    )
    .group("Layers")
    .mutation(0.2)
    .help("How steep the risers of the hard layers are."),
    number("tilt", "Tilt", (0.0, 60.0), (0.0, 20.0), 4.0, Unit::Degrees)
        .group("Shape")
        .mutation(0.3)
        .help("How steeply the layers dip, in degrees."),
    ParamSpec::new(
        "dip_direction",
        "Dip direction",
        ParamKind::Angle { default: 90.0 },
    )
    .group("Shape")
    .mutation(0.3)
    .help("The compass direction the layers dip towards (degrees clockwise from north)."),
    metres(
        "fold_amount",
        "Fold amount",
        (0.0, 2000.0),
        (0.0, 200.0),
        40.0,
    )
    .group("Shape")
    .mutation(0.3)
    .help("How far the layers bend up and down, in metres."),
    metres_log(
        "fold_scale",
        "Fold scale",
        (50.0, 100_000.0),
        (500.0, 10_000.0),
        3000.0,
    )
    .group("Shape")
    .help("The size of the folds, in metres."),
    metres("distortion", "Distortion", (0.0, 500.0), (0.0, 50.0), 6.0)
        .group("Shape")
        .mutation(0.3)
        .help("Small wiggles of the layer edges, in metres."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Shape")
        .help("Picks another random layer pattern."),
    ParamSpec::new("per_block", "Per block", ParamKind::Bool { default: false })
        .group("Blocks")
        .help(
            "Cuts the ground into blocks. Each block moves and tilts its own layers, so the \
             layers jump at the block edges, as at faults.",
        ),
    metres_log(
        "block_size",
        "Block size",
        (10.0, 100_000.0),
        (100.0, 5000.0),
        800.0,
    )
    .group("Blocks")
    .mutation(0.3)
    .visible_when(PER_BLOCK)
    .help("The average width of one block, in metres."),
    metres(
        "block_offset",
        "Block offset",
        (0.0, 2000.0),
        (0.0, 200.0),
        60.0,
    )
    .group("Blocks")
    .mutation(0.3)
    .visible_when(PER_BLOCK)
    .help("How far each block moves its layers up or down at most, in metres."),
    number(
        "block_tilt",
        "Block tilt",
        (0.0, 60.0),
        (0.0, 20.0),
        5.0,
        Unit::Degrees,
    )
    .group("Blocks")
    .mutation(0.3)
    .visible_when(PER_BLOCK)
    .help("The largest extra tilt of the layers in one block, in degrees."),
    COMMON[0],
    COMMON[1],
    COMMON[2],
    COMMON[3],
    COMMON[4],
    COMMON[5],
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Cuts the ground into rock layers. Hard layers form steep risers between flat benches, soft layers form gentle slopes. The layers can tilt and fold. The average height is kept.",
    params: PARAMS,
    inputs: crate::common::INPUTS,
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("layer_id", "Layer id", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("riser", "Riser", PortKind::Mask),
        OutputSpec::new("hardness", "Hardness", PortKind::Mask),
    ],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: cost(5000.0), // Q1b: measured, docs/perf/final/node-costs.json
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("surface.rock_layers", "Rock Layers", "surface")
};

/// The Rock Layers operation.
#[derive(Clone, Debug)]
pub struct LayersOp {
    pub thickness: f64,
    pub variation: f32,
    pub hard_ratio: f32,
    pub riser: f32,
    /// `tan(tilt) * dip` (east, north).
    pub tilt: [f64; 2],
    pub fold_amount: f32,
    pub distortion: f32,
    pub fold: FbmPlan,
    pub warp: FbmPlan,
    pub seed: u64,
    /// Per block mode (HL27); `None` keeps the result from before HL27.
    pub blocks: Option<Blocks>,
}

/// The Voronoi blocks of Per block mode.
#[derive(Clone, Copy, Debug)]
pub struct Blocks {
    key: NoiseKey,
    /// Cell size in metres.
    pub size: f64,
    /// Largest strata offset of a block, in metres.
    pub offset: f64,
    /// tan of the largest extra tilt of a block.
    pub tilt: f64,
}

/// The strata shift of one block at one pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlockShift {
    /// Metres added to the strata coordinate.
    pub shift: f64,
    /// The block's extra strata gradient (east, north).
    pub tilt: [f64; 2],
    /// The block's hash.
    pub id: u32,
    /// Distance to the edge of the block, in metres.
    pub edge: f64,
    /// Unit vector towards the next block across the nearest edge.
    pub normal: [f64; 2],
}

impl Blocks {
    fn new(p: &Params, seed: u64) -> Result<Self, NodeError> {
        let size = p.float("block_size")?;
        if !(size.is_finite() && size > 0.0) {
            return Err(NodeError::bad_param("block_size", "must be positive"));
        }
        let t = fmath::to_radians64(p.float("block_tilt")?.clamp(0.0, 89.0));
        let (ts, tc) = fmath::sin_cos64(t);
        Ok(Self {
            key: NoiseKey::new(seed, SALT_BLOCK),
            size,
            offset: p.float("block_offset")?.max(0.0),
            tilt: ts / tc,
        })
    }

    /// The shift at world position `(x, y)` for the detail pixel size `detail_px`.
    pub fn at(&self, x: f64, y: f64, detail_px: f64) -> BlockShift {
        let c = cellular2(
            self.key,
            &lattice(x / self.size, y / self.size),
            BLOCK_JITTER,
        );
        let f = fade((detail_px / self.size) as f32) as f64;
        let offset = self.offset * to_signed(hash_word(c.id ^ SALT_BLOCK_OFFSET)) as f64;
        let th = hash_word(c.id ^ SALT_BLOCK_TILT);
        let mag = self.tilt * (to_unit(th) as f64).sqrt();
        let (sn, cs) = fmath::sin_cos64(std::f64::consts::TAU * to_unit(fmix(th)) as f64);
        let tilt = [f * mag * cs, f * mag * sn];
        // `d1` points away from the feature point: the pixel lies at `c + d1 f1` (lattice units)
        let rel = [
            (c.d1[0] * c.f1) as f64 * self.size,
            (c.d1[1] * c.f1) as f64 * self.size,
        ];
        // the edge to the second-nearest point is the bisector of the two points
        let r2 = [(c.d2[0] * c.f2) as f64, (c.d2[1] * c.f2) as f64];
        let dv = [rel[0] / self.size - r2[0], rel[1] / self.size - r2[1]];
        let dl = fmath::hypot64(dv[0], dv[1]);
        let (edge, normal) = if dl > 1e-9 {
            let e = ((c.f2 * c.f2 - c.f1 * c.f1) as f64 / (2.0 * dl)).max(0.0);
            (e * self.size, [dv[0] / dl, dv[1] / dl])
        } else {
            (0.0, [1.0, 0.0])
        };
        BlockShift {
            shift: f * offset + tilt[0] * rel[0] + tilt[1] * rel[1],
            tilt,
            id: c.id,
            edge,
            normal,
        }
    }
}

/// One pixel of the layer model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerSample {
    /// The candidate height.
    pub height: f32,
    pub layer: i64,
    pub hard: bool,
    /// 0..1, 1 on the steep part of a hard layer.
    pub riser: f32,
    pub hardness: f32,
}

impl LayersOp {
    /// Read the parameters; `world_seed` is the world's seed (`ctx.seed()`).
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let thickness = p.float("thickness")?;
        if !(thickness.is_finite() && thickness > 0.0) {
            return Err(NodeError::bad_param("thickness", "must be positive"));
        }
        let seed = seed_of(p, world_seed)?;
        let tilt = fmath::to_radians64(p.float("tilt")?.clamp(0.0, 89.0));
        let (ts, tc) = fmath::sin_cos64(tilt);
        let t = ts / tc;
        let (ds, dc) = fmath::sin_cos64(fmath::to_radians64(p.angle_deg("dip_direction")?));
        let fold_scale = p.float32("fold_scale")?;
        Ok(Self {
            thickness,
            variation: p.float32("variation")?.clamp(0.0, 1.0),
            hard_ratio: p.float32("hard_ratio")?,
            riser: p.float32("riser")?.clamp(0.0, 1.0),
            tilt: [t * ds, t * dc],
            fold_amount: p.float32("fold_amount")?,
            distortion: p.float32("distortion")?,
            fold: fbm(seed, SALT_FOLD, FbmMode::Standard, fold_scale, 3, 0.5)?,
            warp: fbm(
                seed,
                SALT_WARP,
                FbmMode::Standard,
                (thickness as f32 * 12.0).max(1.0),
                3,
                0.5,
            )?,
            seed,
            blocks: if p.bool("per_block")? {
                Some(Blocks::new(p, seed)?)
            } else {
                None
            },
        })
    }

    /// Lower boundary of layer `i` in layer units.
    fn boundary(&self, i: i64) -> f64 {
        i as f64
            + 0.45 * self.variation as f64 * to_signed(hash(self.seed, SALT_BOUND, i, 0, 0)) as f64
    }

    /// The layer holding the coordinate `sp` (layer units) and its two boundaries.
    pub fn locate(&self, sp: f64) -> (i64, f64, f64) {
        let i0 = sp.floor() as i64;
        let b0 = self.boundary(i0);
        if sp < b0 {
            return (i0 - 1, self.boundary(i0 - 1), b0);
        }
        let b1 = self.boundary(i0 + 1);
        if sp >= b1 {
            (i0 + 1, b1, self.boundary(i0 + 2))
        } else {
            (i0, b0, b1)
        }
    }

    /// The model at one pixel: input height `h`, its gradient `g`, world position `(x, y)`,
    /// fold and warp noise values, detail pixel size.
    #[allow(clippy::too_many_arguments)]
    pub fn sample(
        &self,
        h: f32,
        g: [f32; 2],
        x: f64,
        y: f64,
        n_fold: f32,
        n_warp: f32,
        detail_px: f64,
    ) -> LayerSample {
        let mut s = h as f64
            + self.tilt[0] * x
            + self.tilt[1] * y
            + (self.fold_amount * n_fold) as f64
            + (self.distortion * n_warp) as f64;
        let mut tilt = self.tilt;
        let block = self.blocks.as_ref().map(|b| (b, b.at(x, y, detail_px)));
        if let Some((_, k)) = &block {
            s += k.shift;
            tilt = [tilt[0] + k.tilt[0], tilt[1] + k.tilt[1]];
        }
        let sp = s / self.thickness;
        let (i, b0, b1) = self.locate(sp);
        let width = (b1 - b0).max(1e-9);
        let u = ((sp - b0) / width) as f32;
        let hard = hash_unit(self.seed, SALT_HARD, i, 0, 0) < self.hard_ratio;
        let p = if hard {
            1.0 + 8.0 * self.riser
        } else {
            1.0 + self.riser
        };
        let (sv, sd) = sigmoid(u, p);
        let gs = [g[0] as f64 + tilt[0], g[1] as f64 + tilt[1]];
        let q = (fmath::hypot64(gs[0], gs[1]) * detail_px / (self.thickness * width)) as f32;
        let f = fade(q);
        let height = h + f * (sv - u) * (width * self.thickness) as f32;
        // the riser band is narrower than the layer: it needs about five pixels per layer
        let fr = 1.0 - fmath::smoothstep(0.08, 0.2, q);
        let riser = if hard && p > 1.0 {
            fr * fmath::saturate((sd - 1.0) / (p - 1.0))
        } else {
            0.0
        };
        // the hardness is averaged over the layers one pixel spans (a box filter in strata
        // units), so it does not alias
        let span = fmath::hypot64(gs[0], gs[1]) * detail_px / self.thickness;
        let mut hardness = self.hardness_over(sp - 0.5 * span, sp + 0.5 * span, i);
        // near a block edge the pixel also covers the next block: its part of the pixel takes
        // the hardness of the next block's strata (a box filter across the edge)
        if let Some((b, k)) = block {
            let cover = square_cover(k.edge / detail_px, k.normal);
            if cover > 0.0 {
                let step = k.edge + 0.5 * detail_px;
                let (qx, qy) = (x + k.normal[0] * step, y + k.normal[1] * step);
                let n = b.at(qx, qy, detail_px);
                let shift = n.shift + n.tilt[0] * (x - qx) + n.tilt[1] * (y - qy);
                let sn = (s - k.shift + shift) / self.thickness;
                let other = self.hardness_over(sn - 0.5 * span, sn + 0.5 * span, self.locate(sn).0);
                hardness = (1.0 - cover as f32) * hardness + cover as f32 * other;
            }
        }
        LayerSample {
            height,
            layer: i,
            hard,
            riser,
            hardness,
        }
    }

    /// The hardness of layer `i`: 0.6..1 for a hard layer, 0..0.4 for a soft one.
    pub fn hardness_of(&self, i: i64) -> f32 {
        let hv = hash_unit(self.seed, SALT_HARDNESS, i, 0, 0);
        if hash_unit(self.seed, SALT_HARD, i, 0, 0) < self.hard_ratio {
            0.6 + 0.4 * hv
        } else {
            0.4 * hv
        }
    }

    /// The mean hardness over the strata interval `lo..hi` (layer units); `i` is the layer at
    /// its centre. Intervals over 16 layers give the expected mean.
    fn hardness_over(&self, lo: f64, hi: f64, i: i64) -> f32 {
        let len = hi - lo;
        if len.is_nan() || len <= 1e-6 {
            return self.hardness_of(i);
        }
        if len > 16.0 {
            let r = self.hard_ratio.clamp(0.0, 1.0);
            return 0.8 * r + 0.2 * (1.0 - r);
        }
        let (mut k, _, mut top) = self.locate(lo);
        let mut acc = 0.0f64;
        let mut at = lo;
        loop {
            let end = top.min(hi);
            acc += (end - at) * self.hardness_of(k) as f64;
            if top >= hi {
                break;
            }
            at = top;
            k += 1;
            top = self.boundary(k + 1);
        }
        (acc / len) as f32
    }

    /// Every pixel of `r` from `h` (covering `r` grown by 1): calls `put(x, y, sample)` per row
    /// band through `ops::par`.
    fn render(
        &self,
        h: &Field,
        r: Region,
        detail_px: f64,
        outs: &mut [&mut Field],
        cancel: &Cancel,
        put: impl Fn(&LayerSample, &mut [&mut [f32]], usize) + Sync,
    ) -> Result<(), NodeError> {
        let fold = noise_field(&self.fold, r)?;
        let warp = noise_field(&self.warp, r)?;
        let [ox, oy] = offset_in(h, &r, "height")?;
        let hw = h.region.w as usize;
        let rw = r.w as usize;
        par::for_rows_mut_n(outs, |rows, bands| {
            if cancel.is_set() {
                return;
            }
            for (k, y) in rows.enumerate() {
                let y = y as usize;
                for x in 0..rw {
                    let (hx, hy) = (ox + x, oy + y);
                    let hv = h.data()[(hy * hw + hx) * h.channels as usize];
                    let g = grad_at(h, hx, hy, r.px);
                    let (wx, wy) = centre(&r, x, y);
                    let i = y * rw + x;
                    let s = self.sample(hv, g, wx, wy, fold.data()[i], warp.data()[i], detail_px);
                    put(&s, bands, k * rw + x);
                }
            }
        });
        cancel.check()
    }

    /// The extra outputs on `r` from the input height `h` (covering `r` grown by 1):
    /// `layer_id`, `riser`, `hardness`.
    pub fn extras(
        &self,
        h: &Field,
        r: Region,
        detail_px: f64,
        cancel: &Cancel,
    ) -> Result<[Field; 3], NodeError> {
        let mut id = Field::new(FieldKind::Scalar, r).with_unit(Unit::Count);
        let mut riser = Field::new(FieldKind::Mask, r);
        let mut hard = Field::new(FieldKind::Mask, r);
        self.render(
            h,
            r,
            detail_px,
            &mut [&mut id, &mut riser, &mut hard],
            cancel,
            |s, b, i| {
                b[0][i] = s.layer as f32;
                b[1][i] = s.riser;
                b[2][i] = s.hardness;
            },
        )?;
        Ok([id, riser, hard])
    }
}

impl SurfaceOp for LayersOp {
    fn halo_px(&self, _px: f64) -> u32 {
        1
    }

    fn candidate(
        &self,
        h: &Field,
        r: Region,
        detail_px: f64,
        cancel: &Cancel,
    ) -> Result<Field, NodeError> {
        let mut f = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
        self.render(h, r, detail_px, &mut [&mut f], cancel, |s, b, i| {
            b[0][i] = s.height;
        })?;
        Ok(f)
    }
}

/// The part of a square pixel (side 1) beyond a straight edge at the distance `d` (pixels) from
/// its centre, with the unit normal `n` of the edge: 0 when `d` is at least half the pixel's
/// extent along `n`, 0.5 when the edge runs through the centre.
fn square_cover(d: f64, n: [f64; 2]) -> f64 {
    let (a, b) = {
        let (x, y) = (n[0].abs(), n[1].abs());
        (x.max(y), x.min(y))
    };
    let d = d.max(0.0);
    if a <= 0.0 || d >= 0.5 * (a + b) {
        0.0
    } else if d <= 0.5 * (a - b) {
        // the edge cuts two opposite sides: a trapezoid
        0.5 - d / a
    } else {
        // the edge cuts off one corner: a triangle
        let t = 0.5 * (a + b) - d;
        t * t / (2.0 * a * b)
    }
}

/// The Rock Layers node.
pub struct RockLayers;

fn chain(p: &Params, seed: u64) -> Result<rule::Chain, NodeError> {
    rule::single(Box::new(LayersOp::new(p, seed)?), p)
}

impl Node for RockLayers {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        rule::input_plan(chain(p, w.seed), out)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let op = LayersOp::new(ctx.p(), ctx.seed())?;
        let c = rule::single(Box::new(op.clone()), ctx.p())?;
        let (out, hin) = rule::eval_node(ctx, &c)?;
        let r = ctx.region();
        let cancel = crate::common::Cancel(ctx.cancel_handle());
        let [id, riser, hard] = op.extras(&hin, r, r.px, &cancel)?;
        ctx.set("height", out);
        ctx.set("layer_id", id);
        ctx.set("riser", riser);
        ctx.set("hardness", hard);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        // rule 4 on the outputs except the id map: tests/nodes.rs
        ConformanceCfg {
            volume: true,
            coherence_rms: None,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;

    fn op(p: Params) -> LayersOp {
        LayersOp::new(&p, 7).unwrap()
    }

    #[test]
    fn layers_are_contiguous_and_ordered() {
        let o = op(Params::defaults(PARAMS));
        let mut prev = o.locate(-50.0);
        for k in -4990..5000 {
            let sp = k as f64 * 0.01;
            let l = o.locate(sp);
            assert!(l.1 <= sp && sp < l.2, "{sp} {l:?}");
            assert!(l.0 == prev.0 || l.0 == prev.0 + 1);
            prev = l;
        }
    }

    #[test]
    fn flat_tilt_free_ground_is_terraced_by_hard_layers() {
        let p = Params::defaults(PARAMS)
            .with("tilt", ParamValue::Float(0.0))
            .with("fold_amount", ParamValue::Float(0.0))
            .with("distortion", ParamValue::Float(0.0))
            .with("hard_ratio", ParamValue::Float(1.0))
            .with("variation", ParamValue::Float(0.0));
        let o = op(p);
        // a gentle slope: the candidate is a staircase with flat benches
        let g = [0.1, 0.0];
        let a = o.sample(301.0, g, 0.0, 0.0, 0.0, 0.0, 1.0);
        let b = o.sample(302.0, g, 0.0, 0.0, 0.0, 0.0, 1.0);
        assert!((a.height - b.height).abs() < 0.2, "bench {a:?} {b:?}");
        assert!(a.hard && a.hardness >= 0.6);
        let mid = o.sample(315.0, g, 0.0, 0.0, 0.0, 0.0, 1.0);
        assert!(mid.riser > 0.9, "{mid:?}");
        assert_eq!(mid.layer, 10);
        // far away (coarse pixels): no change
        let far = o.sample(301.0, g, 0.0, 0.0, 0.0, 0.0, 1000.0);
        assert_eq!(far.height, 301.0);
    }

    #[test]
    fn soft_layers_change_little() {
        let p = Params::defaults(PARAMS).with("hard_ratio", ParamValue::Float(0.0));
        let o = op(p);
        for k in 0..100 {
            let s = o.sample(k as f32 * 0.7, [0.05, 0.0], 0.0, 0.0, 0.0, 0.0, 1.0);
            assert!((s.height - k as f32 * 0.7).abs() < 0.2 * 30.0 * 1.45);
            assert_eq!(s.riser, 0.0);
            assert!(s.hardness < 0.4);
        }
    }

    fn per_block() -> Params {
        Params::defaults(PARAMS).with("per_block", ParamValue::Bool(true))
    }

    #[test]
    fn per_block_is_off_by_default() {
        assert!(op(Params::defaults(PARAMS)).blocks.is_none());
        assert!(op(per_block()).blocks.is_some());
    }

    #[test]
    fn a_block_shifts_its_strata_by_one_plane() {
        let b = op(per_block()).blocks.unwrap();
        // two near points of one block: the shift changes by the block's tilt only
        let mut checked = 0;
        for k in 0..200 {
            let (x, y) = (k as f64 * 37.0, k as f64 * 11.0);
            let a = b.at(x, y, 1.0);
            let c = b.at(x + 2.0, y - 1.0, 1.0);
            if a.id != c.id {
                continue;
            }
            assert_eq!(a.tilt, c.tilt);
            let want = a.shift + 2.0 * a.tilt[0] - a.tilt[1];
            assert!((c.shift - want).abs() < 1e-3, "{a:?} {c:?}");
            assert!(fmath::hypot64(a.tilt[0], a.tilt[1]) <= b.tilt + 1e-12);
            checked += 1;
        }
        assert!(checked > 150, "{checked}");
    }

    #[test]
    fn blocks_differ_and_fade_out_when_smaller_than_a_pixel() {
        let b = op(per_block()).blocks.unwrap();
        let shifts: Vec<f64> = (0..64)
            .map(|k| b.at(k as f64 * 1000.0, 500.0, 1.0).shift)
            .collect();
        let lo = shifts.iter().cloned().fold(f64::INFINITY, f64::min);
        let hi = shifts.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        assert!(hi - lo > 50.0, "{lo} {hi}");
        let far = b.at(1234.0, 567.0, 1000.0);
        assert_eq!(far.shift, 0.0);
        assert_eq!(far.tilt, [0.0, 0.0]);
    }

    #[test]
    fn per_block_moves_the_layer_of_a_pixel() {
        let flat = op(Params::defaults(PARAMS));
        let blocks = op(per_block());
        let moved = (0..64)
            .filter(|k| {
                let x = *k as f64 * 900.0;
                let a = flat.sample(300.0, [0.0, 0.0], x, 0.0, 0.0, 0.0, 1.0);
                let b = blocks.sample(300.0, [0.0, 0.0], x, 0.0, 0.0, 0.0, 1.0);
                a.layer != b.layer
            })
            .count();
        assert!(moved > 32, "{moved}");
    }

    #[test]
    fn square_cover_matches_the_area() {
        // axis-aligned edge: linear
        assert_eq!(square_cover(0.0, [1.0, 0.0]), 0.5);
        assert!((square_cover(0.25, [0.0, 1.0]) - 0.25).abs() < 1e-12);
        assert_eq!(square_cover(0.5, [1.0, 0.0]), 0.0);
        // diagonal edge: a corner triangle of legs 2t / sqrt(2)
        let h = std::f64::consts::FRAC_1_SQRT_2;
        assert!((square_cover(0.0, [h, h]) - 0.5).abs() < 1e-12);
        let d = 0.5 * h;
        let leg = 1.0 - 2.0 * d * std::f64::consts::SQRT_2 * 0.5;
        assert!((square_cover(d, [h, h]) - 0.5 * leg * leg).abs() < 1e-9);
        assert_eq!(square_cover(h + 1e-9, [h, -h]), 0.0);
    }

    #[test]
    fn rejects_bad_block_size() {
        let p = per_block().with("block_size", ParamValue::Float(0.0));
        assert!(LayersOp::new(&p, 1).is_err());
    }

    #[test]
    fn rejects_bad_thickness() {
        let mut p = Params::defaults(PARAMS);
        p.set("thickness", ParamValue::Float(0.0));
        assert!(LayersOp::new(&p, 1).is_err());
    }
}
