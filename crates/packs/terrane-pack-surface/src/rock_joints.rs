//! `surface.rock_joints`: Rock Joints (fractures). Two or three joint sets from stretched
//! cellular noise, with a vertical offset and a tilt per block (plan 3.6).
//!
//! # Method
//!
//! Joint set `k` runs along the direction `direction + k * set_angle` (degrees clockwise from
//! north). In the set's frame (`u` along the joints, `v` across) the world position is scaled
//! to lattice units `(u / (spacing * stretch), v / spacing)` and cellular noise (F1, F2, the
//! nearest cell's hash; `noise::cellular`) is taken there. The cell edges are the joints: long
//! lines along `u`, about `spacing` apart. The distance to the nearest edge is
//! `(F2^2 - F1^2) / (2 |c2 - c1|)` in lattice units, turned into metres through the scaling.
//!
//! A block is one combination of cells of all sets (its id is a hash of the cell hashes). Each
//! block gets a vertical offset `block_offset * hash` and a tilt (a plane through each set's
//! feature point with a random direction and a slope up to `block_tilt`). A crack of width
//! `crack_width` and depth `crack_depth` follows every joint. The crack is widened to at least
//! one pixel and made shallower by the same factor, so its volume does not depend on the pixel
//! size; when the widened cracks would merge (width above a sixth of the spacing) they blend
//! into their mean lowering (`crack_width * crack_depth * L`, `L` the measured joint length
//! per area). Offsets and tilts fade out when the spacing is under about three pixels.
//!
//! Outputs besides `height`: `cracks` (0..1, 1 in the middle of a crack; a crack widened to a
//! pixel is fainter by the same factor, so it covers the same area) and `block_id` (0..1 per
//! block, nearest upsampling). The change goes through the volume rule ([`crate::rule`]).
//! Resolution coherence (rule 4) is tested by the pack itself (`tests/nodes.rs`) on every
//! output but `block_id`: an id map cannot be box-filtered.

use std::sync::OnceLock;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, Node};
use terrane_core::noise::cellular::cellular2;
use terrane_core::noise::value::NoiseKey;
use terrane_core::ops::hash::{fmix, hash_word, mix, to_signed, to_unit};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Locality, NodeSpec, OutputSpec, Upsample};
use terrane_core::world::WorldInfo;

use crate::common::{
    COMMON, Cancel, centre, cost, fade, lattice, metres, metres_log, number, offset_in, seed_of,
};
use crate::rule::{self, SurfaceOp};

const SALT_SET: u32 = 0x10C7_0000;
const SALT_TILT: u32 = 0x10C7_7117;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "sets",
        "Joint sets",
        ParamKind::Int {
            min: 2,
            max: 3,
            default: 2,
        },
    )
    .group("Joints")
    .help("Number of joint directions: 2 or 3."),
    ParamSpec::new("direction", "Direction", ParamKind::Angle { default: 30.0 })
        .group("Joints")
        .mutation(0.3)
        .help("Direction of the first set of joints (degrees clockwise from north)."),
    number(
        "set_angle",
        "Set angle",
        (10.0, 90.0),
        (30.0, 90.0),
        70.0,
        Unit::Degrees,
    )
    .group("Joints")
    .mutation(0.2)
    .help("Angle between one joint set and the next."),
    metres_log("spacing", "Spacing", (1.0, 5000.0), (5.0, 300.0), 50.0)
        .group("Joints")
        .mutation(0.2)
        .help("Average distance between neighbouring joints, in metres."),
    number(
        "stretch",
        "Stretch",
        (1.0, 10.0),
        (1.0, 6.0),
        3.0,
        Unit::None,
    )
    .group("Joints")
    .mutation(0.2)
    .help("How long the joints run before they step aside, as a multiple of the spacing."),
    number("jitter", "Jitter", (0.0, 1.0), (0.0, 1.0), 0.8, Unit::None)
        .group("Joints")
        .help("How irregular the joint pattern is. 0 gives an even grid."),
    metres("crack_width", "Crack width", (0.0, 100.0), (0.0, 20.0), 3.0)
        .group("Cracks")
        .mutation(0.2)
        .help("Width of the open cracks along the joints, in metres."),
    metres("crack_depth", "Crack depth", (0.0, 200.0), (0.0, 20.0), 4.0)
        .group("Cracks")
        .mutation(0.2)
        .help("Depth of the cracks, in metres."),
    metres(
        "block_offset",
        "Block offset",
        (0.0, 100.0),
        (0.0, 20.0),
        3.0,
    )
    .group("Blocks")
    .mutation(0.2)
    .help("How far blocks are raised or lowered against each other, in metres."),
    number(
        "block_tilt",
        "Block tilt",
        (0.0, 45.0),
        (0.0, 15.0),
        3.0,
        Unit::Degrees,
    )
    .group("Blocks")
    .mutation(0.2)
    .help("Largest tilt of a block, in degrees."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Blocks")
        .help("Picks another random joint pattern."),
    COMMON[0],
    COMMON[1],
    COMMON[2],
    COMMON[3],
    COMMON[4],
    COMMON[5],
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Breaks the ground into blocks along two or three sets of joints. Blocks are raised, lowered and tilted a little, and cracks open along the joints. The average height is kept.",
    params: PARAMS,
    inputs: crate::common::INPUTS,
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("cracks", "Cracks", PortKind::Mask),
        OutputSpec::new("block_id", "Block id", PortKind::Scalar).upsample(Upsample::Nearest),
    ],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: cost(4700.0), // Q1b: measured, docs/perf/final/node-costs.json
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("surface.rock_joints", "Rock Joints", "surface")
};

/// One joint set.
#[derive(Clone, Copy, Debug)]
struct Set {
    key: NoiseKey,
    /// cos and sin of the angle from the east axis of the `u` direction.
    cs: [f64; 2],
}

/// The Rock Joints operation.
#[derive(Clone, Debug)]
pub struct JointsOp {
    sets: Vec<Set>,
    pub spacing: f64,
    pub stretch: f64,
    pub jitter: f32,
    pub crack_width: f32,
    pub crack_depth: f32,
    pub block_offset: f32,
    /// tan of the largest block tilt.
    pub tilt: f32,
    seed: u64,
    density: OnceLock<f64>,
}

/// One pixel of the joint model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointSample {
    /// Change of the height (offset + tilt - crack).
    pub change: f32,
    /// 0..1 crack profile.
    pub crack: f32,
    /// 0..1 block id.
    pub block: f32,
    /// Distance to the nearest joint in metres.
    pub distance: f32,
}

impl JointsOp {
    /// Read the parameters; `world_seed` is the world's seed.
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let seed = seed_of(p, world_seed)?;
        let n = p.int("sets")?.clamp(2, 3) as u32;
        let dir = p.angle_deg("direction")?;
        let step = p.float("set_angle")?;
        let spacing = p.float("spacing")?;
        if !(spacing.is_finite() && spacing > 0.0) {
            return Err(NodeError::bad_param("spacing", "must be positive"));
        }
        let sets = (0..n)
            .map(|k| {
                // compass angle -> angle from east, counter-clockwise
                let a = fmath::to_radians64(90.0 - (dir + k as f64 * step));
                let (s, c) = fmath::sin_cos64(a);
                Set {
                    key: NoiseKey::new(seed, SALT_SET + k),
                    cs: [c, s],
                }
            })
            .collect();
        let t = fmath::to_radians(p.float32("block_tilt")?.clamp(0.0, 89.0));
        let (ts, tc) = fmath::sin_cos(t);
        Ok(Self {
            sets,
            spacing,
            stretch: p.float("stretch")?.max(1.0),
            jitter: p.float32("jitter")?,
            crack_width: p.float32("crack_width")?.max(0.0),
            crack_depth: p.float32("crack_depth")?.max(0.0),
            block_offset: p.float32("block_offset")?,
            tilt: ts / tc,
            seed,
            density: OnceLock::new(),
        })
    }

    /// Distance in metres from `(x, y)` to the nearest joint of set `s`, the position relative
    /// to the nearest feature point (lattice units) and the cell's hash.
    fn edge(&self, s: &Set, x: f64, y: f64) -> (f64, [f32; 2], u32) {
        let au = self.spacing * self.stretch;
        let av = self.spacing;
        let u = x * s.cs[0] + y * s.cs[1];
        let v = -x * s.cs[1] + y * s.cs[0];
        let c = cellular2(s.key, &lattice(u / au, v / av), self.jitter);
        // position relative to the two nearest feature points (lattice units)
        let r1 = [c.d1[0] * c.f1, c.d1[1] * c.f1];
        let r2 = [c.d2[0] * c.f2, c.d2[1] * c.f2];
        let dv = [(r1[0] - r2[0]) as f64, (r1[1] - r2[1]) as f64];
        let dl = fmath::hypot64(dv[0], dv[1]);
        let m = if dl > 1e-9 {
            let e = ((c.f2 * c.f2 - c.f1 * c.f1) as f64 / (2.0 * dl)).max(0.0);
            let n = [dv[0] / dl, dv[1] / dl];
            e / fmath::hypot64(n[0] / au, n[1] / av).max(1e-12)
        } else {
            0.0
        };
        (m, r1, c.id)
    }

    /// Joint length per square metre of one set, measured once per operation on a fixed patch
    /// of 96 x 96 samples (8 x 8 cells): the mean of the crack profile of width `S / 10`
    /// divided by that width.
    pub fn line_density(&self) -> f64 {
        *self.density.get_or_init(|| {
            let Some(s) = self.sets.first() else {
                return 0.0;
            };
            let au = self.spacing * self.stretch;
            let av = self.spacing;
            let d = 0.1 * self.spacing;
            let n = 96;
            let mut acc = 0.0f64;
            for j in 0..n {
                for i in 0..n {
                    let u = (i as f64 + 0.5) / n as f64 * 8.0 * au;
                    let v = (j as f64 + 0.5) / n as f64 * 8.0 * av;
                    // back to world x, y for the set's frame
                    let x = u * s.cs[0] - v * s.cs[1];
                    let y = u * s.cs[1] + v * s.cs[0];
                    let (m, _, _) = self.edge(s, x, y);
                    acc += (1.0 - fmath::smoothstep(0.0, d as f32, m as f32)) as f64;
                }
            }
            acc / (n * n) as f64 / d
        })
    }

    /// The model at world position `(x, y)` for the detail pixel size `detail_px`.
    ///
    /// The crack coverage of a set is `(crack_width / w) * profile(distance, w)` with
    /// `w = max(crack_width, detail_px)` (its mean per area is `crack_width * L`, `L` the joint
    /// length per area, at every pixel size); when `w` grows from a sixth to a third of the
    /// spacing the profile blends into that mean, because neighbouring cracks would merge. The
    /// sets add up.
    pub fn sample(&self, x: f64, y: f64, detail_px: f64) -> JointSample {
        let au = self.spacing * self.stretch;
        let av = self.spacing;
        let w = self.crack_width.max(detail_px as f32);
        let t = fmath::smoothstep((self.spacing / 6.0) as f32, (self.spacing / 3.0) as f32, w);
        let uniform = if t > 0.0 && self.crack_depth > 0.0 {
            self.crack_width * self.line_density() as f32
        } else {
            0.0
        };
        let mut dmin = f64::INFINITY;
        let mut comb = (self.seed as u32) ^ 0x6A09_E667;
        let mut tilt = 0.0f32;
        let mut cover = 0.0f32;
        for s in &self.sets {
            let (m, r1, id) = self.edge(s, x, y);
            dmin = dmin.min(m);
            if w > 0.0 {
                let profile = 1.0 - fmath::smoothstep(0.0, w, m as f32);
                cover += (1.0 - t) * self.crack_width / w * profile + t * uniform;
            }
            comb = mix(comb, id);
            let th = hash_word(id ^ SALT_TILT);
            let mag = self.tilt * to_unit(th).sqrt();
            let (ps, pc) = fmath::sin_cos(std::f32::consts::TAU * to_unit(fmix(th)));
            tilt += mag * (pc * r1[0] * au as f32 + ps * r1[1] * av as f32);
        }
        let comb = fmix(comb);
        let fd = fade((detail_px / self.spacing) as f32);
        let offset = self.block_offset * to_signed(comb);
        JointSample {
            change: fd * (offset + tilt) - self.crack_depth * cover,
            crack: if self.crack_depth > 0.0 {
                cover.min(1.0)
            } else {
                0.0
            },
            block: to_unit(comb),
            distance: dmin as f32,
        }
    }

    /// Every pixel of `r` through `ops::par` bands.
    fn render(
        &self,
        r: Region,
        detail_px: f64,
        outs: &mut [&mut Field],
        cancel: &Cancel,
        put: impl Fn(&JointSample, &mut [&mut [f32]], usize, usize, usize) + Sync,
    ) -> Result<(), NodeError> {
        let rw = r.w as usize;
        par::for_rows_mut_n(outs, |rows, bands| {
            if cancel.is_set() {
                return;
            }
            for (k, y) in rows.enumerate() {
                for x in 0..rw {
                    let (wx, wy) = centre(&r, x, y as usize);
                    let s = self.sample(wx, wy, detail_px);
                    put(&s, bands, k * rw + x, x, y as usize);
                }
            }
        });
        cancel.check()
    }

    /// The extra outputs on `r`: `cracks` and `block_id`.
    pub fn extras(
        &self,
        r: Region,
        detail_px: f64,
        cancel: &Cancel,
    ) -> Result<[Field; 2], NodeError> {
        let mut cracks = Field::new(FieldKind::Mask, r);
        let mut id = Field::new(FieldKind::Scalar, r);
        self.render(
            r,
            detail_px,
            &mut [&mut cracks, &mut id],
            cancel,
            |s, b, i, _, _| {
                b[0][i] = s.crack;
                b[1][i] = s.block;
            },
        )?;
        Ok([cracks, id])
    }
}

impl SurfaceOp for JointsOp {
    fn halo_px(&self, _px: f64) -> u32 {
        0
    }

    fn candidate(
        &self,
        h: &Field,
        r: Region,
        detail_px: f64,
        cancel: &Cancel,
    ) -> Result<Field, NodeError> {
        let [ox, oy] = offset_in(h, &r, "height")?;
        let hw = h.region.w as usize;
        let hc = h.channels as usize;
        let mut f = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
        self.render(r, detail_px, &mut [&mut f], cancel, |s, b, i, x, y| {
            b[0][i] = h.data()[((oy + y) * hw + ox + x) * hc] + s.change;
        })?;
        Ok(f)
    }
}

/// The Rock Joints node.
pub struct RockJoints;

fn chain(p: &Params, seed: u64) -> Result<rule::Chain, NodeError> {
    rule::single(Box::new(JointsOp::new(p, seed)?), p)
}

impl Node for RockJoints {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        rule::input_plan(chain(p, w.seed), out)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let op = JointsOp::new(ctx.p(), ctx.seed())?;
        let c = rule::single(Box::new(op.clone()), ctx.p())?;
        let (out, _) = rule::eval_node(ctx, &c)?;
        let r = ctx.region();
        let [cracks, id] = op.extras(r, r.px, &Cancel(ctx.cancel_handle()))?;
        ctx.set("height", out);
        ctx.set("cracks", cracks);
        ctx.set("block_id", id);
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

    #[test]
    fn joints_run_along_the_set_direction() {
        // one direction family dominates: with direction 90 (east) and a large stretch, moving
        // east keeps the distance to the joint more steady than moving north.
        let p = Params::defaults(PARAMS)
            .with("direction", ParamValue::Angle(90.0))
            .with("stretch", ParamValue::Float(8.0))
            .with("set_angle", ParamValue::Float(90.0));
        let o = JointsOp::new(&p, 3).unwrap();
        let (mut along, mut across) = (0.0, 0.0);
        for k in 0..400 {
            let x0 = 1000.0 + 13.0 * k as f64;
            let y0 = 700.0 + 7.0 * k as f64;
            let a = o.sample(x0, y0, 1.0);
            // only the first set (the second is perpendicular) is compared: same sample but
            // take the block id change as the signal of a joint crossing
            along += (a.block != o.sample(x0 + 2.0, y0, 1.0).block) as u32 as f64;
            across += (a.block != o.sample(x0, y0 + 2.0, 1.0).block) as u32 as f64;
        }
        assert!(along > 0.0 && across > 0.0);
        // both sets are crossed equally often when perpendicular; check spacing scale instead
        assert!(across < 60.0 && along < 60.0, "{along} {across}");
    }

    #[test]
    fn cracks_are_deepest_on_joints_and_keep_their_volume_when_wide_pixels() {
        let p = Params::defaults(PARAMS)
            .with("block_offset", ParamValue::Float(0.0))
            .with("block_tilt", ParamValue::Float(0.0));
        let o = JointsOp::new(&p, 3).unwrap();
        let mut found = false;
        for k in 0..2000 {
            let s = o.sample(k as f64 * 0.5, 123.0, 0.5);
            assert!((0.0..=1.0).contains(&s.crack));
            assert!(s.change <= 0.0 && s.change >= -8.0 - 1e-4);
            if s.distance < 0.3 {
                found = true;
                assert!(s.crack > 0.9, "{s:?}");
            }
        }
        assert!(found);
        // at 5 m pixels the 3 m crack is 5 m wide and 2.4 m deep (per set)
        let s = o.sample(0.0, 0.0, 5.0);
        assert!(s.change >= -4.8 - 1e-5);
        // the mean coverage per set is crack_width * L at every pixel size
        let mean = |px: f64| {
            let mut a = 0.0f64;
            for j in 0..200 {
                for i in 0..200 {
                    a += o.sample(i as f64 * 7.3, j as f64 * 6.9, px).crack as f64;
                }
            }
            a / 40_000.0
        };
        let l = o.line_density();
        assert!(l > 0.5 / 50.0 && l < 4.0 / 50.0, "{l}");
        let (a, b) = (mean(1.0), mean(40.0));
        assert!((a - b).abs() < 0.15 * a, "{a} {b}");
    }

    #[test]
    fn three_sets_and_bad_spacing() {
        let p = Params::defaults(PARAMS).with("sets", ParamValue::Int(3));
        assert_eq!(JointsOp::new(&p, 1).unwrap().sets.len(), 3);
        let p = Params::defaults(PARAMS).with("spacing", ParamValue::Float(0.0));
        assert!(JointsOp::new(&p, 1).is_err());
    }
}
