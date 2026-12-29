//! `rock.rock_masses`: Rock Masses (plan 3.7). Large faceted rock bodies on a jittered grid,
//! joined to each other and to the ground by a smooth maximum. Adds volume by design.
//!
//! # Method
//!
//! - **Anchors.** The world is cut into square cells of `spacing` metres. A cell holds a body
//!   when `hash(cell) < density * mask(anchor)`; the anchor (the body's centre) is jittered
//!   inside the cell. Everything about a body comes from `ops::hash` of its world cell.
//! - **Anchor ground.** The ground height and slope under an anchor are read from the height
//!   input on a **declared coarse region**: the world-aligned level whose pixel is the largest
//!   power-of-two multiple of the request's pixel not above `spacing / 4` (or the request's
//!   grid when its pixels are coarser). Every tile reads the same coarse pixels, so a body is
//!   the same in every tile split and request region. The optional `mask` is read there too.
//! - **Body.** A convex faceted solid: the height above its base plane is
//!   `min(top, min_k (r_k - (p - c) . n_k) tan a_k)` over `facets` side planes (random
//!   directions `n_k`, distances `r_k` near `size * spacing`, wall angles `a_k` up to
//!   `wall_angle`) and a top plane (`height` times a random factor, tilted by up to
//!   `top_tilt`). The base plane lies `sink * height` below the anchor ground and follows the
//!   ground slope by `follow_slope`. The walls stop half a body height below the anchor ground.
//! - **Join.** `out = smax(... smax(smax(h, b_1), b_2) ..., b_n)` with the polynomial smooth
//!   maximum of blend width `blend`, bodies in a fixed world order (rows of cells, then
//!   columns), so the result does not depend on the tile split. Optional surface `roughness`
//!   (gradient fBm, octaves down to two pixels) is added to the bodies.
//!
//! The `rock` output is 1 where a body stands above the ground (soft edge).

use glam::DVec2;
use std::f64::consts::PI;
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, InputRequest, Node};
use terrane_core::noise;
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::value::NoiseKey;
use terrane_core::ops::hash::hash_unit;
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

use crate::common::{
    Cancel, centre, find, level_of, metres, metres_log, number, offset_in, seed_of, smax,
};

/// The most side facets of a body.
pub const MAX_FACETS: usize = 12;
/// Wall angles of a body lie in `wall_angle - WALL_SPREAD ..= wall_angle` degrees.
pub const WALL_SPREAD: f64 = 20.0;
/// Smallest wall angle in degrees.
pub const MIN_WALL: f64 = 20.0;

const SALT_EXIST: u32 = 0x524D_0001;
const SALT_JX: u32 = 0x524D_0002;
const SALT_JY: u32 = 0x524D_0003;
const SALT_RADIUS: u32 = 0x524D_0004;
const SALT_HEIGHT: u32 = 0x524D_0005;
const SALT_ROT: u32 = 0x524D_0006;
const SALT_FACET: u32 = 0x524D_0010;
const SALT_TILT: u32 = 0x524D_0020;
const SALT_ROUGH: u32 = 0x524D_0030;

static PARAMS: &[ParamSpec] = &[
    metres_log("spacing", "Spacing", (20.0, 5000.0), (50.0, 1500.0), 300.0)
        .group("Layout")
        .mutation(0.2)
        .help("Size of the grid cells. Each cell holds at most one rock mass."),
    number(
        "density",
        "Density",
        (0.0, 1.0),
        (0.0, 1.0),
        0.5,
        Unit::None,
    )
    .group("Layout")
    .mutation(0.2)
    .help("Share of the cells that hold a rock mass. The mask scales it."),
    number("size", "Size", (0.1, 1.0), (0.15, 0.8), 0.4, Unit::None)
        .group("Shape")
        .mutation(0.2)
        .help("Radius of a rock mass as a part of the spacing."),
    metres("height", "Height", (0.0, 1000.0), (5.0, 300.0), 60.0)
        .group("Shape")
        .mutation(0.2)
        .help("Largest height of the rock masses above the ground, in metres. Narrow rocks stay lower."),
    number(
        "height_variation",
        "Height variation",
        (0.0, 1.0),
        (0.0, 1.0),
        0.5,
        Unit::None,
    )
    .group("Shape")
    .mutation(0.2)
    .help("How much the heights differ from one rock mass to the next."),
    ParamSpec::new(
        "facets",
        "Facets",
        ParamKind::Int {
            min: 4,
            max: MAX_FACETS as i64,
            default: 7,
        },
    )
    .group("Shape")
    .help("Number of flat sides of each rock mass."),
    number(
        "wall_angle",
        "Wall angle",
        (30.0, 85.0),
        (40.0, 80.0),
        65.0,
        Unit::Degrees,
    )
    .group("Shape")
    .mutation(0.2)
    .help("Steepness of the sides, in degrees."),
    number(
        "top_tilt",
        "Top tilt",
        (0.0, 40.0),
        (0.0, 25.0),
        10.0,
        Unit::Degrees,
    )
    .group("Shape")
    .help("Largest tilt of the top surface, in degrees."),
    number(
        "follow_slope",
        "Follow slope",
        (0.0, 1.0),
        (0.0, 1.0),
        0.6,
        Unit::None,
    )
    .group("Ground")
    .help("How much a rock mass leans with the slope of the ground under it."),
    number("sink", "Sink", (0.0, 1.0), (0.0, 1.0), 0.3, Unit::None)
        .group("Ground")
        .help("How deep the base sits below the ground, as a part of the height."),
    metres("blend", "Blend", (0.0, 200.0), (0.0, 50.0), 8.0)
        .group("Ground")
        .mutation(0.2)
        .help("Width of the smooth join between rock masses and with the ground, in metres."),
    metres("roughness", "Roughness", (0.0, 50.0), (0.0, 10.0), 2.0)
        .group("Shape")
        .help("Height of the small bumps on the rock surface, in metres."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Layout")
        .help("Picks another random layout."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Places large rock masses with flat, faceted sides on the ground. They sit on a loose grid, lean with the slope and merge smoothly where they touch. This node adds material.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("rock", "Rock", PortKind::Mask),
    ],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 370.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 3,
    },
    ..NodeSpec::new("rock.rock_masses", "Rock Masses", "rock")
};

/// One side plane of a body: unit outward direction, distance from the centre, `tan` of the
/// wall angle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Facet {
    n: [f64; 2],
    r: f64,
    tan: f64,
}

/// One rock body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    /// Anchor (centre) in world metres.
    pub c: [f64; 2],
    /// Base height at the anchor (metres).
    pub base: f64,
    /// Base plane slope (dz/dx, dz/dy).
    pub lean: [f64; 2],
    /// Top height above the base and the top plane's slope.
    pub top: f64,
    pub tilt: [f64; 2],
    /// Walls stop this far below the base.
    pub cut: f64,
    /// No part of the body lies farther than this from the anchor.
    pub reach: f64,
    /// Width (metres) of the soft edge of the `rock` mask across the footprint border.
    pub soft: f64,
    facets: [Facet; MAX_FACETS],
    nf: usize,
}

impl Body {
    /// The height of the body's surface at the world point `(x, y)`, or `None` outside it.
    #[inline]
    pub fn value(&self, x: f64, y: f64) -> Option<f64> {
        self.sample(x, y).map(|(v, _)| v)
    }

    /// The surface height and the horizontal distance inside the footprint (negative outside)
    /// at `(x, y)`, or `None` outside the body.
    #[inline]
    pub fn sample(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let rx = x - self.c[0];
        let ry = y - self.c[1];
        if rx * rx + ry * ry > self.reach * self.reach {
            return None;
        }
        let mut v = self.top + self.tilt[0] * rx + self.tilt[1] * ry;
        let mut inside = f64::INFINITY;
        for f in &self.facets[..self.nf] {
            let d = f.r - (rx * f.n[0] + ry * f.n[1]);
            inside = inside.min(d);
            v = v.min(d * f.tan);
        }
        if v < -self.cut {
            return None;
        }
        Some((
            self.base + self.lean[0] * rx + self.lean[1] * ry + v,
            inside,
        ))
    }

    /// The `rock` mask of this body at a point with surface height `v`, footprint distance
    /// `inside`, ground `h` (soft in world units, so it is the same at every pixel size).
    #[inline]
    pub fn rock(&self, v: f32, inside: f64, h: f32) -> f32 {
        let s = (0.5 * self.soft) as f32;
        let ramp = (0.25 * self.top).max(1.0) as f32;
        fmath::smoothstep(-s, s, inside as f32) * fmath::smoothstep(0.0, ramp, v - h)
    }
}

/// The Rock Masses model (parameters read once).
#[derive(Clone, Debug)]
pub struct MassesOp {
    pub spacing: f64,
    pub density: f32,
    pub size: f64,
    pub height: f64,
    pub variation: f64,
    pub facets: usize,
    pub wall_deg: f64,
    pub tilt_deg: f64,
    pub follow: f64,
    pub sink: f64,
    pub blend: f32,
    pub roughness: f32,
    pub seed: u64,
}

impl MassesOp {
    /// Read the parameters; `world_seed` is the world's seed (`ctx.seed()`).
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let spacing = p.float("spacing")?;
        if !(spacing.is_finite() && spacing > 0.0) {
            return Err(NodeError::bad_param("spacing", "must be positive"));
        }
        let finite = |id: &str| -> Result<f64, NodeError> {
            let v = p.float(id)?;
            if v.is_finite() {
                Ok(v)
            } else {
                Err(NodeError::bad_param(id, "must be a number"))
            }
        };
        Ok(Self {
            spacing,
            density: finite("density")?.clamp(0.0, 1.0) as f32,
            size: finite("size")?.clamp(0.05, 1.0),
            height: finite("height")?.max(0.0),
            variation: finite("height_variation")?.clamp(0.0, 1.0),
            facets: p.int("facets")?.clamp(3, MAX_FACETS as i64) as usize,
            wall_deg: finite("wall_angle")?.clamp(MIN_WALL, 89.0),
            tilt_deg: finite("top_tilt")?.clamp(0.0, 60.0),
            follow: finite("follow_slope")?.clamp(0.0, 1.0),
            sink: finite("sink")?.clamp(0.0, 1.0),
            blend: finite("blend")?.max(0.0) as f32,
            roughness: finite("roughness")?.max(0.0) as f32,
            seed: seed_of(p, world_seed)?,
        })
    }

    /// The smallest wall angle's tangent.
    fn tan_min(&self) -> f64 {
        let a = (self.wall_deg - WALL_SPREAD).max(MIN_WALL);
        fmath::tan64(fmath::to_radians64(a))
    }

    /// How far (metres) a body can reach from its anchor: the footprint radius plus the wall
    /// below the base plus the blend.
    pub fn reach(&self) -> f64 {
        let r = self.size * self.spacing;
        let cut = self.height * (self.sink + 0.5);
        r + cut / self.tan_min() + self.blend as f64
    }

    /// The pixel size of the anchor level for a request at pixel size `px`.
    pub fn anchor_px(&self, px: f64) -> f64 {
        let target = self.spacing / 4.0;
        let mut a = px;
        while a * 2.0 <= target && a < 1e12 {
            a *= 2.0;
        }
        a
    }

    /// The cells (inclusive ranges) whose bodies can touch `out`.
    pub fn cells(&self, out: Region) -> ([i64; 2], [i64; 2]) {
        let rect = out.rect();
        let m = self.reach() + 0.5 * self.spacing;
        let lo = |v: f64| ((v - m) / self.spacing).floor() as i64;
        let hi = |v: f64| ((v + m) / self.spacing).floor() as i64;
        (
            [lo(rect.min.x), hi(rect.max.x)],
            [lo(rect.min.y), hi(rect.max.y)],
        )
    }

    /// The anchor region for `out`: on the anchor level, covering every anchor of
    /// [`MassesOp::cells`] with two pixels to spare.
    pub fn anchor_region(&self, out: Region) -> Region {
        let pa = self.anchor_px(out.px);
        let (cx, cy) = self.cells(out);
        let x0 = (cx[0] as f64 * self.spacing / pa).floor() as i64 - 2;
        let x1 = ((cx[1] + 1) as f64 * self.spacing / pa).ceil() as i64 + 2;
        let y0 = (cy[0] as f64 * self.spacing / pa).floor() as i64 - 2;
        let y1 = ((cy[1] + 1) as f64 * self.spacing / pa).ceil() as i64 + 2;
        Region::on_grid(pa, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
    }

    /// The input regions for `out`: the height on `out` and on the anchor region, the mask on
    /// the anchor region.
    pub fn plan(&self, out: Region) -> Vec<InputRequest> {
        let a = self.anchor_region(out);
        let lod = level_of(a.px, out.px);
        let mut v = Vec::new();
        if a.same_grid(&out) {
            v.push(InputRequest {
                input: "height",
                region: crate::common::union(out, a),
                lod: 0,
            });
        } else {
            v.push(InputRequest {
                input: "height",
                region: out,
                lod: 0,
            });
            v.push(InputRequest {
                input: "height",
                region: a,
                lod,
            });
        }
        v.push(InputRequest {
            input: "mask",
            region: a,
            lod,
        });
        v
    }

    /// The body of cell `(i, j)` (or `None` when the cell is empty), with the anchor ground
    /// from `ground` and the mask from `mask` (both on the anchor level).
    pub fn body(&self, i: i64, j: i64, ground: &Field, mask: Option<&Field>) -> Option<Body> {
        let s = self.seed;
        let u = |salt: u32, k: u32| hash_unit(s, salt, i, j, k) as f64;
        let cx = (i as f64 + 0.5 + 0.8 * (u(SALT_JX, 0) - 0.5)) * self.spacing;
        let cy = (j as f64 + 0.5 + 0.8 * (u(SALT_JY, 0) - 0.5)) * self.spacing;
        let c = DVec2::new(cx, cy);
        let m = mask.map_or(1.0, |f| fmath::saturate(sample_bilinear(f, c, 0)));
        if u(SALT_EXIST, 0) as f32 >= self.density * m || self.height <= 0.0 {
            return None;
        }
        let z0 = sample_bilinear(ground, c, 0) as f64;
        let d = ground.region.px;
        let gx = (sample_bilinear(ground, c + DVec2::new(d, 0.0), 0) as f64
            - sample_bilinear(ground, c - DVec2::new(d, 0.0), 0) as f64)
            / (2.0 * d);
        let gy = (sample_bilinear(ground, c + DVec2::new(0.0, d), 0) as f64
            - sample_bilinear(ground, c - DVec2::new(0.0, d), 0) as f64)
            / (2.0 * d);
        let top = self.height * (1.0 - self.variation * u(SALT_HEIGHT, 0));
        let radius = self.size * self.spacing * (0.7 + 0.3 * u(SALT_RADIUS, 0));
        let rot = 2.0 * PI * u(SALT_ROT, 0);
        let mut facets = [Facet::default(); MAX_FACETS];
        let k = self.facets;
        for (q, f) in facets.iter_mut().enumerate().take(k) {
            let phi =
                rot + 2.0 * PI * (q as f64 + 0.7 * (u(SALT_FACET, q as u32) - 0.5)) / k as f64;
            let (sn, cs) = fmath::sin_cos64(phi);
            let a = (self.wall_deg - WALL_SPREAD * u(SALT_FACET + 1, q as u32)).max(MIN_WALL);
            *f = Facet {
                n: [cs, sn],
                r: radius * (0.75 + 0.25 * u(SALT_FACET + 2, q as u32)),
                tan: fmath::tan64(fmath::to_radians64(a)),
            };
        }
        let (ts, tc) = fmath::sin_cos64(2.0 * PI * u(SALT_TILT, 0));
        let t = fmath::tan64(fmath::to_radians64(self.tilt_deg * u(SALT_TILT, 1)));
        let cut = self.height * (self.sink + 0.5);
        let finite = z0.is_finite() && gx.is_finite() && gy.is_finite();
        Some(Body {
            c: [cx, cy],
            base: if finite { z0 } else { 0.0 } - self.sink * top,
            lean: if finite {
                [self.follow * gx, self.follow * gy]
            } else {
                [0.0, 0.0]
            },
            top,
            tilt: [t * tc, t * ts],
            cut,
            reach: radius + cut / self.tan_min() + self.blend as f64,
            soft: 0.5 * radius,
            facets,
            nf: k,
        })
    }

    /// The roughness noise plan for pixel size `px` (octaves down to two pixels).
    fn rough_plan(&self, px: f64) -> Result<FbmPlan, NodeError> {
        let period = (self.spacing / 6.0).max(px);
        let mut oct = 1u32;
        while oct < 5 && period / f64::from(1u32 << oct) >= 2.0 * px {
            oct += 1;
        }
        Fbm::new(
            NoiseKey::new(self.seed, SALT_ROUGH),
            Basis::Gradient,
            FbmMode::Standard,
            period as f32,
            oct,
            2.0,
            0.5,
        )?
        .plan()
    }

    /// The node's result on `out` from the height on `out` (`h`), the anchor ground and the
    /// optional anchor mask: the height and the `rock` mask.
    pub fn run(
        &self,
        h: &Field,
        ground: &Field,
        mask: Option<&Field>,
        out: Region,
        cancel: &Cancel,
    ) -> Result<(Field, Field), NodeError> {
        let (cx, cy) = self.cells(out);
        let nx = (cx[1] - cx[0] + 1) as usize;
        let ny = (cy[1] - cy[0] + 1) as usize;
        let mut bodies = Vec::with_capacity(nx * ny);
        for j in cy[0]..=cy[1] {
            cancel.check()?;
            for i in cx[0]..=cx[1] {
                bodies.push(self.body(i, j, ground, mask));
            }
        }
        let rough = if self.roughness > 0.0 {
            let plan = self.rough_plan(out.px)?;
            let mut f = Field::new(FieldKind::Scalar, out);
            noise::fbm::render_many(&mut f, |ps, row| plan.eval_many(ps, row))?;
            Some(f)
        } else {
            None
        };
        cancel.check()?;
        let [ox, oy] = offset_in(h, &out, "height")?;
        let n = ((self.reach() + 0.5 * self.spacing) / self.spacing).ceil() as i64;
        let w = out.w as usize;
        let hc = h.channels as usize;
        let mut ho = Field::new(FieldKind::Height, out).with_unit(Unit::Metres);
        let mut rock = Field::new(FieldKind::Mask, out);
        let k = self.blend;
        par::for_rows_mut_n(&mut [&mut ho, &mut rock], |rows, bands| {
            if cancel.is_set() {
                return;
            }
            for (kr, y) in rows.enumerate() {
                let hrow = &h.row(oy as u32 + y)[ox * hc..];
                for x in 0..w {
                    let i = kr * w + x;
                    let h0 = hrow[x * hc];
                    let (px, py) = centre(&out, x, y as usize);
                    let ci = (px / self.spacing).floor() as i64;
                    let cj = (py / self.spacing).floor() as i64;
                    let mut acc = h0;
                    let mut rk = 0.0f32;
                    let noise = rough
                        .as_ref()
                        .map_or(0.0, |f| f.data()[y as usize * w + x] * self.roughness);
                    for j in (cj - n).max(cy[0])..=(cj + n).min(cy[1]) {
                        for ii in (ci - n).max(cx[0])..=(ci + n).min(cx[1]) {
                            let idx = (j - cy[0]) as usize * nx + (ii - cx[0]) as usize;
                            let Some(b) = &bodies[idx] else { continue };
                            if let Some((v, inside)) = b.sample(px, py) {
                                let v = v as f32 + noise;
                                acc = smax(acc, v, k);
                                rk = rk.max(b.rock(v, inside, h0));
                            }
                        }
                    }
                    bands[0][i] = acc;
                    bands[1][i] = rk;
                }
            }
        });
        cancel.check()?;
        Ok((ho, rock))
    }
}

/// The Rock Masses node.
pub struct RockMasses;

impl Node for RockMasses {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        match MassesOp::new(p, w.seed) {
            Ok(op) => InputPlan::Explicit(op.plan(out)),
            Err(_) => InputPlan::Explicit(vec![
                InputRequest {
                    input: "height",
                    region: out,
                    lod: 0,
                },
                InputRequest {
                    input: "mask",
                    region: out,
                    lod: 0,
                },
            ]),
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let op = MassesOp::new(ctx.p(), ctx.seed())?;
        let out = ctx.region();
        let a = op.anchor_region(out);
        let has_mask = ctx.field("mask").is_some();
        let mut hs: Vec<Arc<Field>> = Vec::new();
        let mut mask = None;
        for q in op.plan(out) {
            match q.input {
                "height" => hs.push(ctx.fetch("height", q.region)?),
                "mask" if has_mask => mask = Some(ctx.fetch("mask", q.region)?),
                _ => {}
            }
        }
        let h = find(&hs, &out, "height")?;
        let ground = find(&hs, &a, "height")?;
        let cancel = Cancel(ctx.cancel_handle());
        let (ho, rock) = op.run(h, ground, mask.as_deref(), out, &cancel)?;
        ctx.set("height", ho);
        ctx.set("rock", rock);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        // Adds volume by design (plan 3.7): no volume rule. Rule 4: the `rock` footprint mask
        // is not resolved at the harness' 32/64 m pixels; tests/nodes.rs checks `height` with
        // the harness' set-up and `rock` where the rock masses are resolved.
        ConformanceCfg {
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

    fn op(p: Params) -> MassesOp {
        MassesOp::new(&p, 5).unwrap()
    }

    fn ground(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (wx, wy) = centre(&r, x as usize, y as usize);
            (200.0 + 0.1 * wx + 0.05 * wy) as f32
        })
    }

    fn run_on(o: &MassesOp, out: Region) -> (Field, Field) {
        let h = ground(out);
        let g = ground(o.anchor_region(out));
        o.run(&h, &g, None, out, &Cancel::default()).unwrap()
    }

    #[test]
    fn anchor_level_is_world_aligned_and_resolution_stable() {
        let o = op(Params::defaults(PARAMS)); // spacing 300 m: anchor pixels <= 75 m
        assert_eq!(o.anchor_px(4.0), 64.0);
        assert_eq!(o.anchor_px(8.0), 64.0);
        assert_eq!(o.anchor_px(100.0), 100.0);
        let out = Region::on_grid(4.0, 13, -7, 100, 80);
        let a = o.anchor_region(out);
        assert_eq!(a.px, 64.0);
        let p = o.plan(out);
        assert_eq!(p.len(), 3);
        assert_eq!(p[1].lod, 4);
    }

    #[test]
    fn bodies_are_convex_and_bounded() {
        let o = op(Params::defaults(PARAMS).with("density", ParamValue::Float(1.0)));
        let g = ground(Region::on_grid(64.0, -10, -10, 30, 30));
        let b = o.body(1, 2, &g, None).unwrap();
        // The top is the highest point: at most base + top (+ tilt) near the centre.
        let peak = b.value(b.c[0], b.c[1]).unwrap();
        assert!(peak > b.base && peak <= b.base + b.top + 1e-9);
        // Far away there is no body.
        assert!(b.value(b.c[0] + b.reach + 1.0, b.c[1]).is_none());
        // Along a ray from the centre the surface is concave (a convex solid).
        for dir in 0..8 {
            let (s, c) = fmath::sin_cos64(dir as f64 * 0.8);
            let at = |t: f64| b.value(b.c[0] + c * t, b.c[1] + s * t);
            for k in 1..200 {
                let t = k as f64 * 2.0;
                let (Some(a), Some(m), Some(z)) = (at(t - 2.0), at(t), at(t + 2.0)) else {
                    break;
                };
                assert!(a + z - 2.0 * m <= 1e-6, "dir {dir} t {t}");
            }
        }
        // Same cell, same body; density 0 gives no bodies.
        assert_eq!(o.body(1, 2, &g, None), Some(b));
        let none = op(Params::defaults(PARAMS).with("density", ParamValue::Float(0.0)));
        assert!(none.body(1, 2, &g, None).is_none());
    }

    #[test]
    fn adds_rock_and_never_lowers_the_ground() {
        let o = op(Params::defaults(PARAMS));
        let out = Region::on_grid(8.0, 0, 0, 160, 160);
        let (h, rock) = run_on(&o, out);
        let g = ground(out);
        let mut raised = 0;
        for (a, b) in h.data().iter().zip(g.data()) {
            assert!(a >= b);
            if a - b > 5.0 {
                raised += 1;
            }
        }
        assert!(raised > 500, "{raised}");
        assert!(rock.data().contains(&1.0));
        assert!(rock.data().contains(&0.0));
    }

    #[test]
    fn tiles_and_splits_agree_bit_for_bit() {
        let o = op(Params::defaults(PARAMS).with("density", ParamValue::Float(0.8)));
        let out = Region::on_grid(8.0, -40, -25, 200, 170);
        let (whole, rw) = run_on(&o, out);
        for (x, y, w, h) in [(-40, -25, 37, 50), (3, 11, 64, 64), (100, 90, 60, 55)] {
            let part = Region::on_grid(8.0, x, y, w, h);
            let (tile, rt) = run_on(&o, part);
            assert!(whole.crop(&part).unwrap().bits_eq(&tile), "{part:?}");
            assert!(rw.crop(&part).unwrap().bits_eq(&rt));
        }
    }

    #[test]
    fn mask_removes_bodies() {
        let o = op(Params::defaults(PARAMS).with("density", ParamValue::Float(1.0)));
        let out = Region::on_grid(8.0, 0, 0, 96, 96);
        let h = ground(out);
        let a = o.anchor_region(out);
        let g = ground(a);
        let zero = Field::filled(FieldKind::Mask, a, 0.0);
        let (res, rock) = o.run(&h, &g, Some(&zero), out, &Cancel::default()).unwrap();
        assert!(res.bits_eq(&h));
        assert!(rock.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn bad_params_and_cancel() {
        let p = Params::defaults(PARAMS).with("spacing", ParamValue::Float(-1.0));
        assert!(MassesOp::new(&p, 1).is_err());
        let o = op(Params::defaults(PARAMS));
        let out = Region::on_grid(8.0, 0, 0, 32, 32);
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let r = o.run(
            &ground(out),
            &ground(o.anchor_region(out)),
            None,
            out,
            &Cancel(Some(flag)),
        );
        assert!(matches!(r, Err(NodeError::Cancelled)));
    }
}
