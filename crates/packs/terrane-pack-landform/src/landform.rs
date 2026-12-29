//! `landform.landform`: the parametric base shape with 18 kinds (plan 3.2; Cirque, Valley Head,
//! Badlands, Plate Field and Basalt Columns added by HR14).
//!
//! Per pixel (world pixel centre `p`, all geometry in f64):
//!
//! 1. Footprint frame: `l = R(-angle) (p - c)` with `c` the world centre plus the placement's
//!    translation.
//! 2. Domain warp: `l += warp_amount * (wx(l), wy(l))` (two gradient fBm sums, `warp_octaves`).
//! 3. Twist: `l` turned by `twist * (1 - |l| / R)^2` (R the larger radius).
//! 4. Meander (Range, Gorge): the cross coordinate bent by a noise of the long coordinate.
//! 5. Signed distance to the footprint, normalised to -1 at the centre (asymmetry moves the
//!    summit, not the edges); `irregularity` adds a noise to it.
//! 6. `u = clamp(-d, 0, 1)`; `s = sign * height * character(kind, profile(u), noises)`, scaled by
//!    `profile_mask`. Plate Field and Basalt Columns also read a cell lattice
//!    ([`shape::cells`]) at the footprint-frame position.
//! 7. Blend weight `m` from the metric distance: 1 at `inner_feather` inside the edge, 0 at
//!    `skirt` outside it.
//! 8. `b_ref = lerp(base_level, lowpass(base), conform)`; the surface `L = b_ref + s` is combined
//!    with the base `B` (or `base_level` without a base) by `mode`:
//!    `out = B + m * (target - B)`.
//!
//! Locality: Pull. With `conform = 0` the node reads the base on the output region only (a
//! pointwise read). With `conform > 0` it also declares a low-resolution region of the base: the
//! world grid with pixels `px * 2^n` (the largest power of two not above half the smaller
//! footprint radius), covering the output plus 3 coarse pixels. The low-pass is a cubic B-spline
//! through those coarse samples, which sit on the same world lattice in every tile, so tiles
//! equal the whole result (up to what the upstream node does at that resolution).
//!
//! All noise is the shared `terrane_core::noise` fBm on fixed-point positions of the footprint
//! frame, so the detail moves and turns with the landform. Octaves finer than two pixels are left
//! out, so coarse previews stay cheap and clean.

use crate::common::{centre, num};
use crate::shape::{
    self, CellGrid, CellSample, DetailMode, FOOTPRINT_OPTIONS, Footprint, KIND_OPTIONS, Kind,
    MODE_OPTIONS, Mode, Noises, PROFILE_OPTIONS, Profile,
};
use glam::DVec2;
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{InputPlan, InputRequest, Node};
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::value::{NoiseKey, WPos};
use terrane_core::ops::curve::{CurveTable, MonotoneCurve};
use terrane_core::ops::hash::combine_seeds;
use terrane_core::ops::sdf::{Polyline, SegmentGrid};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::paths::{GLOBAL_TOLERANCE_M, PathSet};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Salts of the noise layers (one key per layer).
pub const SALT_WARP: u32 = 0x4c46_0001;
pub const SALT_IRREGULAR: u32 = 0x4c46_0002;
pub const SALT_DETAIL: u32 = 0x4c46_0003;
pub const SALT_RADIAL: u32 = 0x4c46_0004;
pub const SALT_FINE: u32 = 0x4c46_0005;
pub const SALT_LONG: u32 = 0x4c46_0006;
/// Salt of the second (y) warp layer.
pub const SALT_WARP_Y: u32 = SALT_WARP ^ 0x00ff_0000;

/// Period of the meander noise as a share of the long radius.
const MEANDER_PERIOD_RX: f64 = 0.9;
/// The fine layer's period is the detail scale divided by this.
const FINE_PERIOD_DIVISOR: f32 = 3.0;
/// Most octaves of the irregularity noise.
const IRREGULAR_MAX_OCTAVES: u32 = 4;
/// Most octaves of the meander noise.
const MEANDER_MAX_OCTAVES: u32 = 3;

/// Most detail octaves.
pub const MAX_DETAIL_OCTAVES: u32 = 8;
/// Most octaves of the fine (derivative-damped) layer.
pub const MAX_FINE_OCTAVES: u32 = 5;
/// The coarsest low-pass level of `conform` (pixels of `px * 2^12`).
pub const MAX_LOWPASS_LOD: u32 = 12;
/// Coarse pixels around the low-pass region (the cubic B-spline reads 2).
pub const LOWPASS_MARGIN: u32 = 3;
/// Rows per cancel check (at least; more on narrow regions).
const BLOCK_PX: u64 = 1 << 17;

const IS_CUSTOM_PROFILE: Cond = Cond::Is {
    param: "profile",
    value: CondValue::Enum("custom"),
};

/// Add puts the landform on top of the base as it is, so it never reads Conform.
const NOT_ADD: Cond = Cond::IsNot {
    param: "mode",
    value: CondValue::Enum("add"),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "kind",
        "Kind",
        ParamKind::Enum {
            options: KIND_OPTIONS,
            default: "peak",
        },
    )
    .group("Geometry")
    .help(
        "The kind of landform. Each kind has its own shape and surface character. Cirque and \
         Valley Head open towards the footprint's +x side (turn them with Rotate). Plate Field \
         and Basalt Columns size their plates and columns from Detail scale.",
    ),
    ParamSpec::new("placement", "Placement", ParamKind::Transform2D)
        .group("Geometry")
        .help(
            "Where the landform sits. Move is in metres from the world centre. Scale stretches \
             the footprint. Rotate turns it.",
        ),
    num(
        "size",
        "Size",
        (10.0, 200_000.0),
        (800.0, 6000.0),
        3000.0,
        Unit::Metres,
    )
    .group("Geometry")
    .help("Radius of the footprint in metres, before Scale.")
    .mutation(0.2),
    num(
        "height",
        "Height",
        (0.0, 10_000.0),
        (200.0, 3000.0),
        1500.0,
        Unit::Metres,
    )
    .group("Geometry")
    .help("Height of the landform in metres. Gorge and Basin use it as a depth. The highest point can be lower than this.")
    .mutation(0.2),
    num(
        "base_level",
        "Base level",
        (-10_000.0, 10_000.0),
        (-500.0, 1000.0),
        0.0,
        Unit::Metres,
    )
    .group("Geometry")
    .help("The ground level the landform stands on when no base is connected. With a base, it has no effect in Add mode."),
    ParamSpec::new(
        "footprint",
        "Footprint",
        ParamKind::Enum {
            options: FOOTPRINT_OPTIONS,
            default: "ellipse",
        },
    )
    .group("Silhouette")
    .help("The outline seen from above. Custom path uses the closed path on the Silhouette input."),
    ParamSpec::new(
        "sides",
        "Sides",
        ParamKind::Int {
            min: 3,
            max: 12,
            default: 6,
        },
    )
    .group("Silhouette")
    .help("Number of sides of the polygon footprint.")
    .visible_when(Cond::Is {
        param: "footprint",
        value: CondValue::Enum("polygon"),
    }),
    num("corner", "Corner", (0.0, 1.0), (0.0, 1.0), 0.3, Unit::Ratio)
        .group("Silhouette")
        .help("Corner rounding of the rounded box footprint.")
        .visible_when(Cond::Is {
            param: "footprint",
            value: CondValue::Enum("rounded_box"),
        }),
    num(
        "irregularity",
        "Irregularity",
        (0.0, 1.0),
        (0.0, 0.8),
        0.25,
        Unit::Ratio,
    )
    .group("Silhouette")
    .help("How ragged the outline is. 0 keeps the clean shape.")
    .mutation(0.2),
    num(
        "irregularity_scale",
        "Irregularity scale",
        (50.0, 50_000.0),
        (500.0, 4000.0),
        1500.0,
        Unit::Metres,
    )
    .group("Silhouette")
    .help("Size of the bumps of the ragged outline, in metres."),
    num(
        "warp_amount",
        "Warp amount",
        (0.0, 10_000.0),
        (0.0, 1200.0),
        250.0,
        Unit::Metres,
    )
    .group("Deformation")
    .help("How far the shape is pushed around by a smooth noise, in metres.")
    .mutation(0.2),
    num(
        "warp_scale",
        "Warp scale",
        (50.0, 50_000.0),
        (1000.0, 8000.0),
        3000.0,
        Unit::Metres,
    )
    .group("Deformation")
    .help("Size of the warp's waves, in metres."),
    ParamSpec::new(
        "warp_octaves",
        "Warp octaves",
        ParamKind::Int {
            min: 1,
            max: 6,
            default: 2,
        },
    )
    .group("Deformation")
    .help("Layers of the warp noise. More layers give a busier warp."),
    num(
        "asymmetry",
        "Asymmetry",
        (-1.0, 1.0),
        (-0.6, 0.6),
        0.0,
        Unit::None,
    )
    .group("Deformation")
    .help("Moves the summit along the footprint's long axis. That side becomes steeper.")
    .mutation(0.2),
    num(
        "twist",
        "Twist",
        (-360.0, 360.0),
        (-90.0, 90.0),
        0.0,
        Unit::Degrees,
    )
    .group("Deformation")
    .help("Turns the centre against the edge, in degrees, for a swirled shape."),
    ParamSpec::new(
        "profile",
        "Profile",
        ParamKind::Enum {
            options: PROFILE_OPTIONS,
            default: "by_kind",
        },
    )
    .group("Profile")
    .help("The side view from the edge to the centre. By kind uses the kind's own profile."),
    ParamSpec::new("profile_curve", "Profile curve", ParamKind::Curve1D)
        .group("Profile")
        .help("The custom profile: edge on the left, centre on the right.")
        .visible_when(IS_CUSTOM_PROFILE),
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: MODE_OPTIONS,
            default: "add",
        },
    )
    .group("Blend")
    .help("How the landform meets the base: add on top, keep the higher or lower, or replace."),
    num(
        "skirt",
        "Skirt",
        (0.0, 50_000.0),
        (0.0, 3000.0),
        500.0,
        Unit::Metres,
    )
    .group("Blend")
    .help("Width of the soft fade outside the footprint edge, in metres. It has no effect on the height in Add, Max and Smooth max, but it always changes the Mask."),
    num(
        "inner_feather",
        "Inner feather",
        (0.0, 50_000.0),
        (0.0, 2000.0),
        0.0,
        Unit::Metres,
    )
    .group("Blend")
    .help("Width of the soft fade inside the footprint edge, in metres."),
    num(
        "conform",
        "Conform",
        (0.0, 1.0),
        (0.0, 1.0),
        0.0,
        Unit::Ratio,
    )
    .group("Blend")
    .visible_when(NOT_ADD)
    .help(
        "How much the landform follows the large shapes of the base. Used by Max, Smooth \
             max, Replace and Min. It needs a wire on Base.",
    ),
    num(
        "roughness",
        "Roughness",
        (0.0, 1.0),
        (0.1, 0.9),
        0.5,
        Unit::Ratio,
    )
    .group("Character")
    .help("Strength of the surface detail: ridges, gullies, ledges.")
    .mutation(0.2),
    num(
        "ridge_sharpness",
        "Ridge sharpness",
        (0.0, 1.0),
        (0.0, 1.0),
        0.5,
        Unit::Ratio,
    )
    .group("Character")
    .help("Higher values give thinner crests and sharper ledges.")
    .mutation(0.2),
    num(
        "detail_scale",
        "Detail scale",
        (20.0, 50_000.0),
        (400.0, 4000.0),
        1500.0,
        Unit::Metres,
    )
    .group("Character")
    .help(
        "Size of the largest detail, in metres. Plate Field: plates half this size. Basalt \
         Columns: columns a tenth of this size.",
    )
    .mutation(0.2),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Character")
        .help("Change it for another version of the same landform."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "A parametric landform: peak, range, cone, tableland, gorge, basin, impact, rolling \
           hills, isle, scarp, dome, spire, cirque, valley head, badlands, plate field, basalt \
           columns or a custom profile. Place it, shape its outline and side view, and blend it \
           onto a base. Outputs the height, the footprint mask and the distance to the \
           footprint edge.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("base", "Base", PortKind::Height).optional(),
        InputSpec::new("silhouette", "Silhouette", PortKind::Path).optional(),
        InputSpec::new("profile_mask", "Profile mask", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("distance", "Distance", PortKind::Scalar),
    ],
    locality: Locality::Pull,
    maskable: true,
    primary: Some(("base", "height")),
    // Measured (benches/landform.rs, one thread, 12 m pixels inside the footprint): 160-300 ns
    // per pixel by kind, Peak 300 (HR14: Plate Field 630, Basalt Columns 420); see
    // docs/nodes/landform.md.
    cost: NodeCost {
        ns_per_px: 240.0,
        mem_layers: 3,
    },
    ..NodeSpec::new("landform.landform", "Landform", "landform")
};

/// The parameters of one landform, read and checked.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub kind: Kind,
    pub footprint: Footprint,
    pub profile: Profile,
    pub mode: Mode,
    /// Footprint centre (world metres).
    pub centre: DVec2,
    /// `cos` and `sin` of the placement angle.
    pub rot: (f64, f64),
    /// Footprint radii (metres) after scale and the kind's aspect.
    pub rx: f64,
    pub ry: f64,
    pub size: f64,
    pub height: f32,
    pub base_level: f32,
    pub sides: u32,
    pub corner: f64,
    pub irregularity: f32,
    pub irregularity_scale: f32,
    pub warp_amount: f32,
    pub warp_scale: f32,
    pub warp_octaves: u32,
    pub asymmetry: f64,
    pub twist: f64,
    pub skirt: f64,
    pub feather: f64,
    pub conform: f32,
    pub roughness: f32,
    pub sharpness: f32,
    pub detail_scale: f32,
    /// Node seed combined with the `seed` parameter.
    pub seed: u64,
    pub curve: Option<CurveTable>,
}

fn finite_pos(id: &str, v: f64) -> Result<f64, NodeError> {
    if v.is_finite() && v > 0.0 {
        Ok(v)
    } else {
        Err(NodeError::bad_param(id, "must be positive"))
    }
}

impl Settings {
    /// Read the parameters; `node_seed` is `ctx.seed()`.
    pub fn new(p: &Params, w: &WorldInfo, node_seed: u64) -> Result<Self, NodeError> {
        let kind = Kind::from_id(p.choice("kind")?)
            .ok_or_else(|| NodeError::bad_param("kind", "unknown kind"))?;
        let footprint = Footprint::from_id(p.choice("footprint")?)
            .ok_or_else(|| NodeError::bad_param("footprint", "unknown footprint"))?;
        let profile = Profile::from_id(p.choice("profile")?, kind)
            .ok_or_else(|| NodeError::bad_param("profile", "unknown profile"))?;
        let mode = Mode::from_id(p.choice("mode")?)
            .ok_or_else(|| NodeError::bad_param("mode", "unknown mode"))?;
        let t = p.transform2d("placement")?;
        let size = finite_pos("size", p.float("size")?)?;
        let (ax, ay) = kind.aspect();
        let sx = t.scale[0].abs().max(0.01);
        let sy = t.scale[1].abs().max(0.01);
        let (s, c) = fmath::sin_cos64(fmath::to_radians64(t.rotate_deg));
        let centre = w.rect.center() + DVec2::new(t.translate[0], t.translate[1]);
        if !(centre.is_finite() && s.is_finite() && c.is_finite()) {
            return Err(NodeError::bad_param("placement", "must be finite"));
        }
        let curve = if profile == Profile::Custom {
            let mc = MonotoneCurve::new(p.curve("profile_curve")?)?;
            Some(CurveTable::new(&mc, 1024))
        } else {
            None
        };
        Ok(Self {
            kind,
            footprint,
            profile,
            mode,
            centre,
            rot: (c, s),
            rx: size * sx * ax,
            ry: size * sy * ay,
            size,
            height: p.float32("height")?,
            base_level: p.float32("base_level")?,
            sides: p.int("sides")?.clamp(3, 12) as u32,
            corner: p.float("corner")?.clamp(0.0, 1.0),
            irregularity: p.float32("irregularity")?.clamp(0.0, 1.0),
            irregularity_scale: finite_pos("irregularity_scale", p.float("irregularity_scale")?)?
                as f32,
            warp_amount: p.float32("warp_amount")?.max(0.0),
            warp_scale: finite_pos("warp_scale", p.float("warp_scale")?)? as f32,
            warp_octaves: p.int("warp_octaves")?.clamp(1, 6) as u32,
            asymmetry: p.float("asymmetry")?.clamp(-1.0, 1.0) * 0.6,
            twist: fmath::to_radians64(p.float("twist")?),
            skirt: p.float("skirt")?.max(0.0),
            feather: p.float("inner_feather")?.max(0.0),
            conform: p.float32("conform")?.clamp(0.0, 1.0),
            roughness: p.float32("roughness")?.clamp(0.0, 1.0),
            sharpness: p.float32("ridge_sharpness")?.clamp(0.0, 1.0),
            detail_scale: finite_pos("detail_scale", p.float("detail_scale")?)? as f32,
            seed: combine_seeds(node_seed, p.seed("seed")?),
            curve,
        })
    }

    /// The level `n` of the conform low-pass for pixels of `px` metres: the largest `n` (at
    /// most [`MAX_LOWPASS_LOD`]) with `px * 2^n` not above half the smaller radius.
    pub fn lowpass_lod(&self, px: f64) -> u32 {
        let l = 0.5 * self.rx.min(self.ry);
        let mut n = 0;
        while n < MAX_LOWPASS_LOD && px * (1u64 << (n + 1)) as f64 <= l {
            n += 1;
        }
        n
    }

    /// The low-resolution base region of the conform low-pass for the output `out`, or `None`
    /// when `conform` is 0.
    pub fn lowpass_region(&self, out: Region) -> Option<(Region, u32)> {
        if self.conform <= 0.0 {
            return None;
        }
        let n = self.lowpass_lod(out.px);
        Some((out.coarsen(1 << n).expand_px(LOWPASS_MARGIN), n))
    }

    /// Footprint-frame position of a world position.
    #[inline]
    pub fn to_frame(&self, p: DVec2) -> DVec2 {
        let d = p - self.centre;
        let (c, s) = self.rot;
        DVec2::new(c * d.x + s * d.y, -s * d.x + c * d.y)
    }

    /// World position of a footprint-frame position.
    #[inline]
    pub fn to_world(&self, l: DVec2) -> DVec2 {
        let (c, s) = self.rot;
        DVec2::new(c * l.x - s * l.y, s * l.x + c * l.y) + self.centre
    }
}

/// Octaves of an fBm of `period` metres whose finest octave is at least two pixels long.
pub fn octaves_for(period: f32, px: f64, max: u32) -> u32 {
    let mut n = 1;
    let mut p = period as f64 / 2.0;
    while n < max && p >= 2.0 * px {
        n += 1;
        p /= 2.0;
    }
    n
}

/// Fixed-point noise position of a footprint-frame position in metres.
#[inline]
pub fn wpos(v: DVec2) -> WPos {
    const S: f64 = 4_294_967_296.0;
    let q = |x: f64| (x * S).round().clamp(-9.0e18, 9.0e18) as i64;
    WPos::new(q(v.x), q(v.y))
}

fn plan(
    seed: u64,
    salt: u32,
    mode: FbmMode,
    period: f32,
    octaves: u32,
) -> Result<FbmPlan, NodeError> {
    Fbm::new(
        NoiseKey::new(seed, salt),
        Basis::Gradient,
        mode,
        period.max(1e-3),
        octaves,
        2.0,
        0.5,
    )?
    .plan()
}

/// A custom footprint from the closed curves of a path set.
#[derive(Clone, Debug)]
pub struct PathFootprint {
    pub grid: SegmentGrid,
    /// Normalising distance (metres): the deepest inside distance, at most the size.
    pub norm: f64,
}

impl PathFootprint {
    /// `None` when the set has no closed curve with an area.
    pub fn new(paths: &PathSet, size: f64, skirt: f64) -> Result<Option<Self>, NodeError> {
        let lines: Vec<Polyline> = Polyline::from_paths(paths, GLOBAL_TOLERANCE_M)
            .into_iter()
            .filter(|l| l.closed && l.points.len() >= 3)
            .collect();
        if lines.is_empty() {
            return Ok(None);
        }
        let (mut lo, mut hi) = (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY));
        for p in lines.iter().flat_map(|l| &l.points) {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let ext = hi - lo;
        let diag = ext.length();
        if !(diag.is_finite() && diag > 0.0) {
            return Ok(None);
        }
        // The deepest inside point, from a fixed 64 x 64 sampling of the bounding box (a pure
        // function of the path, so every tile normalises alike).
        let probe = SegmentGrid::new(&lines, diag)?;
        let mut deepest: f64 = 0.0;
        const N: u32 = 64;
        for j in 0..N {
            for i in 0..N {
                let q = lo
                    + DVec2::new(
                        ext.x * (i as f64 + 0.5) / N as f64,
                        ext.y * (j as f64 + 0.5) / N as f64,
                    );
                deepest = deepest.max(-probe.signed_distance(q));
            }
        }
        if deepest <= 0.0 {
            return Ok(None);
        }
        let norm = deepest.min(size).max(1e-3);
        let grid = SegmentGrid::new(&lines, norm.max(skirt) * 1.5 + 1.0)?;
        Ok(Some(Self { grid, norm }))
    }
}

/// Everything one evaluation needs, shared by the row bands.
struct Renderer<'a> {
    s: &'a Settings,
    footprint: Footprint,
    /// Side normals of the polygon footprint.
    normals: Vec<[f64; 2]>,
    path: Option<PathFootprint>,
    noise: NoisePlans,
    /// The cell lattice (Plate Field, Basalt Columns).
    cells: Option<CellGrid>,
    /// Base input and the offset of the output region in it.
    base: Option<(&'a Field, [u32; 2])>,
    pmask: Option<(&'a Field, [u32; 2])>,
    /// Coarse base and the factor `2^n` of the conform low-pass.
    low: Option<(Arc<Field>, f64)>,
    mpu: f64,
    big_r: f64,
}

/// Per-band scratch.
#[derive(Default)]
struct Scratch {
    l: Vec<DVec2>,
    ps: Vec<WPos>,
    a: Vec<f32>,
    b: Vec<f32>,
    dn: Vec<f64>,
    dm: Vec<f64>,
    n: Vec<[f32; 2]>,
    rn: Vec<f64>,
    idx: Vec<usize>,
    det: Vec<f32>,
    rad: Vec<f32>,
    fin: Vec<f32>,
    along: Vec<f32>,
}

/// Cubic B-spline weights of fraction `t`.
#[inline]
fn bspline(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    let s = 1.0 - t;
    [
        s * s * s / 6.0,
        (3.0 * t3 - 6.0 * t2 + 4.0) / 6.0,
        (-3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0) / 6.0,
        t3 / 6.0,
    ]
}

/// Cubic B-spline (approximating, C2) of the coarse field `f` at the world grid index `(gx, gy)`
/// of the fine grid, with `factor` fine pixels per coarse pixel.
pub fn lowpass_at(f: &Field, factor: f64, gx: i64, gy: i64) -> f32 {
    let [cx0, cy0] = f.region.world_px();
    let x = (gx as f64 + 0.5) / factor - 0.5;
    let y = (gy as f64 + 0.5) / factor - 0.5;
    let (xi, yi) = (x.floor(), y.floor());
    let wx = bspline(x - xi);
    let wy = bspline(y - yi);
    let (xi, yi) = (xi as i64 - cx0, yi as i64 - cy0);
    let mut v = 0.0f64;
    for (j, wyj) in wy.iter().enumerate() {
        let mut row = 0.0f64;
        for (i, wxi) in wx.iter().enumerate() {
            row += wxi * f.get_clamped(xi - 1 + i as i64, yi - 1 + j as i64, 0) as f64;
        }
        v += wyj * row;
    }
    v as f32
}

/// Gain of the irregularity noise on the normalised signed distance (step 5).
const IRREGULARITY_GAIN: f64 = 0.5;

/// The radial noise is sampled on a circle of this many larger radii, so the samples of
/// neighbouring directions are far apart and the rays do not repeat.
const RADIAL_SAMPLE_OFFSET_R: f64 = 6.0;

/// Stretch of the distance from the centre in the radial noise position: the rays change
/// slowly along their length.
const RADIAL_SAMPLE_STRETCH: f64 = 0.25;

/// Normalised radius over which the radial noise fades in from the centre.
const RADIAL_WEIGHT_U: f64 = 0.3;

/// Smoothing width of the smooth combine modes, as a share of the landform height (at least
/// 1 m).
const SMOOTH_COMBINE_SHARE: f32 = 0.15;

/// Shortest frame vector (m) that still has a direction for the radial noise.
const MIN_RADIAL_LEN: f64 = 1e-9;

impl Renderer<'_> {
    /// Fill one band of rows: `rows` are row indices of the block region `r`, whose row 0 is
    /// row `y_off` of the request region (the base and profile-mask offsets are relative to it).
    fn rows(&self, r: &Region, y_off: u32, rows: std::ops::Range<u32>, bands: &mut [&mut [f32]]) {
        let w = r.w as usize;
        let [ix, iy] = r.world_px();
        let mut sc = Scratch::default();
        let (hb, rest) = bands.split_at_mut(1);
        let (mb, db) = rest.split_at_mut(1);
        let (hb, mb, db) = (&mut *hb[0], &mut *mb[0], &mut *db[0]);
        for (j, y) in rows.enumerate() {
            let gy = iy + y as i64;
            self.frame_positions(&mut sc, r, gy);
            self.apply_warp(&mut sc);
            self.apply_twist(&mut sc);
            self.apply_meander(&mut sc);
            self.signed_distances(&mut sc);
            self.apply_irregularity(&mut sc);
            // 6.-8. per pixel; the noise of the character only where the weight is not 0
            let row_h = &mut hb[j * w..(j + 1) * w];
            let row_m = &mut mb[j * w..(j + 1) * w];
            let row_d = &mut db[j * w..(j + 1) * w];
            self.blend_weights(&mut sc, row_m, row_d);
            self.character_noises(&mut sc);
            let rows = InputRows {
                base: row_of(self.base, y_off + y, w),
                pmask: row_of(self.pmask, y_off + y, w),
            };
            self.combine_row(&sc, &rows, row_h, row_m, [ix, gy]);
        }
    }

    /// Step 1: the footprint-frame position of every pixel of the row at world row `gy`.
    fn frame_positions(&self, sc: &mut Scratch, r: &Region, gy: i64) {
        let w = r.w as usize;
        let ix = r.world_px()[0];
        let wy = centre(gy, r.px);
        sc.l.clear();
        sc.l.extend((0..w).map(|x| self.s.to_frame(DVec2::new(centre(ix + x as i64, r.px), wy))));
        sc.a.resize(w, 0.0);
        sc.b.resize(w, 0.0);
    }

    /// Step 2: the domain warp.
    fn apply_warp(&self, sc: &mut Scratch) {
        let Some((wx, wy)) = &self.noise.warp else {
            return;
        };
        sc.ps.clear();
        sc.ps.extend(sc.l.iter().map(|&l| wpos(l)));
        wx.eval_many(&sc.ps, &mut sc.a);
        wy.eval_many(&sc.ps, &mut sc.b);
        let amp = self.s.warp_amount as f64;
        for (l, (a, b)) in sc.l.iter_mut().zip(sc.a.iter().zip(&sc.b)) {
            *l += DVec2::new(*a as f64, *b as f64) * amp;
        }
    }

    /// Step 3: the twist.
    fn apply_twist(&self, sc: &mut Scratch) {
        let s = self.s;
        if s.twist == 0.0 {
            return;
        }
        for l in sc.l.iter_mut() {
            let k = (1.0 - l.length() / self.big_r).max(0.0);
            let (sn, cs) = fmath::sin_cos64(s.twist * k * k);
            *l = DVec2::new(cs * l.x - sn * l.y, sn * l.x + cs * l.y);
        }
    }

    /// Step 4: the meander, the cross coordinate bent by a noise of the long coordinate.
    fn apply_meander(&self, sc: &mut Scratch) {
        let Some(lp) = &self.noise.long else {
            return;
        };
        sc.ps.clear();
        sc.ps
            .extend(sc.l.iter().map(|l| wpos(DVec2::new(l.x, 0.0))));
        sc.along.resize(sc.l.len(), 0.0);
        lp.eval_many(&sc.ps, &mut sc.along);
        let amp = self.s.kind.meander() * self.s.ry;
        for (l, a) in sc.l.iter_mut().zip(&sc.along) {
            l.y += *a as f64 * amp;
        }
    }

    /// Step 5: the signed distance to the footprint: normalised (`dn`), in metres (`dm`), the
    /// normalised position (`n`) and the normalised radius (`rn`).
    fn signed_distances(&self, sc: &mut Scratch) {
        let s = self.s;
        sc.dn.clear();
        sc.dm.clear();
        sc.n.clear();
        sc.rn.clear();
        for &l in &sc.l {
            match &self.path {
                Some(pf) => {
                    let sd = pf.grid.signed_distance(s.to_world(l));
                    sc.dn.push(sd / pf.norm);
                    sc.dm.push(sd);
                    sc.n.push([(l.x / s.rx) as f32, (l.y / s.ry) as f32]);
                    sc.rn.push((1.0 + sd / pf.norm).clamp(0.0, 1.0));
                }
                None => {
                    let n = [shape::asymmetric_x(l.x / s.rx, s.asymmetry), l.y / s.ry];
                    let d =
                        shape::footprint_sd(self.footprint, n, s.rx, s.ry, &self.normals, s.corner);
                    sc.dn.push(d);
                    sc.dm.push(d * self.mpu);
                    sc.n.push([n[0] as f32, n[1] as f32]);
                    sc.rn.push((n[0] * n[0] + n[1] * n[1]).sqrt());
                }
            }
        }
    }

    /// Step 5: the irregularity noise on the signed distance.
    fn apply_irregularity(&self, sc: &mut Scratch) {
        let Some(ip) = &self.noise.irregular else {
            return;
        };
        sc.ps.clear();
        sc.ps.extend(sc.l.iter().map(|&l| wpos(l)));
        ip.eval_many(&sc.ps, &mut sc.a);
        let k = IRREGULARITY_GAIN * self.s.irregularity as f64;
        for ((dn, dm), a) in sc.dn.iter_mut().zip(sc.dm.iter_mut()).zip(&sc.a) {
            *dn += k * *a as f64;
            *dm += k * *a as f64 * self.mpu;
        }
    }

    /// Step 7: the blend weight and the distance of every pixel; `sc.idx` lists the pixels with
    /// a weight above 0.
    fn blend_weights(&self, sc: &mut Scratch, row_m: &mut [f32], row_d: &mut [f32]) {
        sc.idx.clear();
        for x in 0..row_m.len() {
            let m = shape::blend_weight(sc.dm[x], self.s.skirt, self.s.feather);
            row_m[x] = m;
            row_d[x] = sc.dm[x] as f32;
            if m > 0.0 {
                sc.idx.push(x);
            }
        }
    }

    /// Step 6: the detail, radial and fine noises of the pixels in `sc.idx`.
    fn character_noises(&self, sc: &mut Scratch) {
        let n = sc.idx.len();
        let (dsx, dsy) = self.s.kind.detail_stretch();
        sc.ps.clear();
        sc.ps.extend(
            sc.idx
                .iter()
                .map(|&x| wpos(DVec2::new(sc.l[x].x * dsx, sc.l[x].y * dsy))),
        );
        sc.det.resize(n, 0.0);
        self.noise.detail.eval_many(&sc.ps, &mut sc.det);
        sc.rad.clear();
        sc.rad.resize(n, 0.0);
        if let Some(rp) = &self.noise.radial {
            let rg = RADIAL_SAMPLE_OFFSET_R * self.big_r;
            sc.ps.clear();
            sc.ps.extend(sc.idx.iter().map(|&x| {
                let l = sc.l[x];
                let len = l.length();
                let dir = if len > MIN_RADIAL_LEN {
                    l / len
                } else {
                    DVec2::X
                };
                wpos(dir * (rg + RADIAL_SAMPLE_STRETCH * len))
            }));
            rp.eval_many(&sc.ps, &mut sc.rad);
        }
        sc.fin.clear();
        sc.fin.resize(n, 0.0);
        if let Some(fp) = &self.noise.fine {
            sc.ps.clear();
            sc.ps.extend(sc.idx.iter().map(|&x| wpos(sc.l[x])));
            fp.eval_many(&sc.ps, &mut sc.fin);
        }
    }

    /// Steps 6 and 8: the base row into `row_h`, then the landform combined onto it where
    /// the weight `row_m` is above 0. `[ix, gy]` is the world pixel of the row's first pixel.
    fn combine_row(
        &self,
        sc: &Scratch,
        rows: &InputRows,
        row_h: &mut [f32],
        row_m: &[f32],
        [ix, gy]: [i64; 2],
    ) {
        let s = self.s;
        let bl = s.base_level;
        for (x, h) in row_h.iter_mut().enumerate() {
            *h = rows.base.map_or(bl, |b| b[x]);
        }
        let sign = s.kind.sign();
        let k_smooth = (SMOOTH_COMBINE_SHARE * s.height).max(1.0);
        for (k, &x) in sc.idx.iter().enumerate() {
            let u = (-sc.dn[x]).clamp(0.0, 1.0) as f32;
            let nz = Noises {
                detail: sc.det[k],
                radial: sc.rad[k],
                radial_w: shape::smooth01((sc.rn[x] / RADIAL_WEIGHT_U) as f32),
                fine: sc.fin[k],
                along: sc.along.get(x).copied().unwrap_or(0.0),
                cell: self.cells.as_ref().map_or(CellSample::default(), |g| {
                    shape::cells(g, [sc.l[x].x, sc.l[x].y])
                }),
            };
            let ch = shape::character(
                s.kind,
                s.profile,
                u,
                sc.n[x],
                &nz,
                s.roughness,
                s.sharpness,
                s.curve.as_ref(),
            );
            let pm = rows.pmask.map_or(1.0, |p| p[x].clamp(0.0, 1.0));
            let sh = sign * s.height * ch * pm;
            let b = row_h[x];
            let bref = match (&self.low, rows.base) {
                (Some((lf, fac)), Some(_)) => {
                    let lp = lowpass_at(lf, *fac, ix + x as i64, gy);
                    bl + (lp - bl) * s.conform
                }
                _ => bl,
            };
            row_h[x] = shape::combine(s.mode, b, bref + sh, sh, row_m[x], k_smooth);
        }
    }
}

/// The input rows of one output row.
struct InputRows<'a> {
    base: Option<&'a [f32]>,
    pmask: Option<&'a [f32]>,
}

/// Row `y` (of the request region) of an input with the offset of the request region in it,
/// `w` pixels long.
fn row_of(input: Option<(&Field, [u32; 2])>, y: u32, w: usize) -> Option<&[f32]> {
    input.map(|(f, [ox, oy])| {
        let fw = f.region.w as usize;
        let st = (oy + y) as usize * fw + ox as usize;
        &f.data()[st..st + w]
    })
}

/// The Landform node.
pub struct Landform;

impl Landform {
    /// The input plan: base, silhouette and profile mask on the output region, plus the
    /// low-resolution base region when `conform > 0`.
    pub fn plan(p: &Params, out: Region, w: &WorldInfo) -> Vec<InputRequest> {
        let mut v = vec![
            InputRequest {
                input: "base",
                region: out,
                lod: 0,
            },
            InputRequest {
                input: "silhouette",
                region: out,
                lod: 0,
            },
            InputRequest {
                input: "profile_mask",
                region: out,
                lod: 0,
            },
        ];
        if let Ok(s) = Settings::new(p, w, 0)
            && let Some((r, n)) = s.lowpass_region(out)
        {
            v.push(InputRequest {
                input: "base",
                region: r,
                lod: n,
            });
        }
        v
    }
}

fn offset(outer: &Field, inner: &Region, what: &str) -> Result<[u32; 2], NodeError> {
    outer.region.offset_of(inner).ok_or_else(|| {
        NodeError::Contract(format!(
            "{what}: input region {:?} does not cover {inner:?}",
            outer.region
        ))
    })
}

impl Node for Landform {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        InputPlan::Explicit(Self::plan(p, out, w))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = Settings::new(ctx.p(), ctx.world(), ctx.seed())?;
        // inputs (fetch only on this thread, before the parallel part)
        let low = match (s.lowpass_region(r), ctx.field("base").is_some()) {
            (Some((lr, n)), true) => Some((ctx.fetch("base", lr)?, (1u64 << n) as f64)),
            _ => None,
        };
        let mut footprint = s.footprint;
        let mut path = None;
        let mut warning = None;
        if footprint == Footprint::Custom {
            if let Some(ps) = ctx.paths("silhouette") {
                path = PathFootprint::new(ps, s.size, s.skirt)?;
            }
            if path.is_none() {
                warning = Some(
                    "Custom path needs a closed path on the Silhouette input; using Ellipse."
                        .to_string(),
                );
                footprint = Footprint::Ellipse;
            }
        }
        let px = r.px;
        let base = match ctx.field("base") {
            Some(f) => Some((f, offset(f, &r, "base")?)),
            None => None,
        };
        let pmask = match ctx.field("profile_mask") {
            Some(f) => Some((f, offset(f, &r, "profile_mask")?)),
            None => None,
        };
        let mpu = match &path {
            Some(pf) => pf.norm,
            None => shape::metres_per_unit(footprint, s.rx, s.ry),
        };
        let rd = Renderer {
            s: &s,
            footprint,
            normals: shape::polygon_normals(s.sides),
            path,
            noise: NoisePlans::new(&s, px)?,
            cells: s
                .kind
                .lattice()
                .map(|l| CellGrid::new(l, s.detail_scale as f64, px, s.sharpness, s.seed)),
            base,
            pmask,
            low,
            mpu,
            big_r: s.rx.max(s.ry),
        };
        let (height, mask, dist) = render_blocks(ctx, &rd, r)?;
        drop(rd);
        ctx.cancelled()?;
        if let Some(m) = warning {
            ctx.warn(m);
        }
        ctx.set("height", height);
        ctx.set("mask", mask);
        ctx.set("distance", dist);
        Ok(())
    }
}

/// Render the output region in blocks of rows, with a cancel check and a progress report per
/// block. Returns the height, the mask and the distance.
fn render_blocks(
    ctx: &EvalCtx,
    rd: &Renderer,
    r: Region,
) -> Result<(Field, Field, Field), NodeError> {
    let mut height = Field::new(FieldKind::Height, r);
    let mut mask = Field::new(FieldKind::Mask, r);
    let mut dist = Field::new(FieldKind::Scalar, r).with_unit(Unit::Metres);
    let block_rows = ((BLOCK_PX / r.w.max(1) as u64) as u32).clamp(par::BAND_ROWS, 1024);
    let [ix, iy] = r.world_px();
    let mut y0 = 0u32;
    while y0 < r.h {
        ctx.cancelled()?;
        let bh = block_rows.min(r.h - y0);
        let br = Region::on_grid(r.px, ix, iy + y0 as i64, r.w, bh);
        let mut fh = Field::new(FieldKind::Height, br);
        let mut fm = Field::new(FieldKind::Mask, br);
        let mut fd = Field::new(FieldKind::Scalar, br);
        par::for_rows_mut_n(&mut [&mut fh, &mut fm, &mut fd], |rows, bands| {
            rd.rows(&br, y0, rows, bands)
        });
        height.paste(&fh)?;
        mask.paste(&fm)?;
        dist.paste(&fd)?;
        y0 += bh;
        ctx.progress(y0 as f32 / r.h as f32);
    }
    Ok((height, mask, dist))
}

/// The noise plans of one evaluation; a layer the settings do not use is `None`.
struct NoisePlans {
    warp: Option<(FbmPlan, FbmPlan)>,
    irregular: Option<FbmPlan>,
    long: Option<FbmPlan>,
    detail: FbmPlan,
    radial: Option<FbmPlan>,
    fine: Option<FbmPlan>,
}

impl NoisePlans {
    /// The plans for settings `s` at pixel size `px` (octaves finer than two pixels left out).
    fn new(s: &Settings, px: f64) -> Result<Self, NodeError> {
        let warp = if s.warp_amount > 0.0 {
            let o = s.warp_octaves;
            Some((
                plan(s.seed, SALT_WARP, FbmMode::Standard, s.warp_scale, o)?,
                plan(s.seed, SALT_WARP_Y, FbmMode::Standard, s.warp_scale, o)?,
            ))
        } else {
            None
        };
        let irregular = if s.irregularity > 0.0 {
            let o = octaves_for(s.irregularity_scale, px, IRREGULAR_MAX_OCTAVES);
            Some(plan(
                s.seed,
                SALT_IRREGULAR,
                FbmMode::Standard,
                s.irregularity_scale,
                o,
            )?)
        } else {
            None
        };
        let long = if s.kind.meander() > 0.0 {
            let period = (s.rx * MEANDER_PERIOD_RX) as f32;
            Some(plan(
                s.seed,
                SALT_LONG,
                FbmMode::Standard,
                period,
                octaves_for(period, px, MEANDER_MAX_OCTAVES),
            )?)
        } else {
            None
        };
        let detail_period = s.detail_scale * s.kind.detail_period_factor();
        let detail = plan(
            s.seed,
            SALT_DETAIL,
            s.kind.detail_mode().into(),
            detail_period,
            octaves_for(detail_period, px, MAX_DETAIL_OCTAVES),
        )?;
        let radial = if s.kind.radial() {
            Some(plan(
                s.seed,
                SALT_RADIAL,
                FbmMode::Ridged,
                (2.0 * s.rx.max(s.ry)) as f32,
                s.kind.radial_octaves(),
            )?)
        } else {
            None
        };
        let fine = if s.kind.fine() {
            let period = s.detail_scale / FINE_PERIOD_DIVISOR;
            Some(plan(
                s.seed,
                SALT_FINE,
                FbmMode::Damped,
                period,
                octaves_for(period, px, MAX_FINE_OCTAVES),
            )?)
        } else {
            None
        };
        Ok(Self {
            warp,
            irregular,
            long,
            detail,
            radial,
            fine,
        })
    }
}

impl From<DetailMode> for FbmMode {
    fn from(m: DetailMode) -> Self {
        match m {
            DetailMode::Standard => FbmMode::Standard,
            DetailMode::Ridged => FbmMode::Ridged,
            DetailMode::Billow => FbmMode::Billow,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;
    use terrane_core::params::ParamValue;
    use terrane_core::paths::{Knot, PathCurve};

    fn params(kind: &str) -> Params {
        Params::defaults(PARAMS).with("kind", ParamValue::Enum(kind.into()))
    }

    fn world_region(res: u32) -> Region {
        WorldInfo::default().grid_region(res)
    }

    fn run(p: &Params, r: Region) -> (Arc<Field>, Arc<Field>, Arc<Field>) {
        let mut b = MemBackend::new(&SPEC, r).with_params(p).unwrap();
        b.run(&Landform).unwrap();
        (
            b.output_field("height").unwrap().clone(),
            b.output_field("mask").unwrap().clone(),
            b.output_field("distance").unwrap().clone(),
        )
    }

    #[test]
    fn settings_read_the_defaults() {
        let s = Settings::new(&params("peak"), &WorldInfo::default(), 1).unwrap();
        assert_eq!(s.kind, Kind::Peak);
        assert_eq!(s.profile, Profile::Bell);
        assert_eq!(s.footprint, Footprint::Ellipse);
        assert_eq!(s.mode, Mode::Add);
        assert_eq!((s.rx, s.ry), (3000.0, 3000.0));
        assert_eq!(s.centre, DVec2::splat(8192.0));
        let g = Settings::new(&params("gorge"), &WorldInfo::default(), 1).unwrap();
        assert_eq!(g.kind.sign(), -1.0);
        assert!(g.rx > g.ry);
        let bad = params("peak").with("kind", ParamValue::Enum("nope".into()));
        assert!(Settings::new(&bad, &WorldInfo::default(), 1).is_err());
    }

    #[test]
    fn frame_transforms_are_inverse() {
        let t = terrane_core::params::Transform2D {
            rotate_deg: 37.0,
            translate: [120.0, -40.0],
            ..Default::default()
        };
        let p = params("peak").with("placement", ParamValue::Transform2D(t));
        let s = Settings::new(&p, &WorldInfo::default(), 0).unwrap();
        let q = DVec2::new(1234.5, 9876.0);
        assert!((s.to_world(s.to_frame(q)) - q).length() < 1e-9);
        assert!(s.to_frame(s.centre).length() < 1e-12);
    }

    #[test]
    fn octave_counts_follow_the_pixel_size() {
        assert_eq!(octaves_for(1024.0, 16.0, 8), 6); // 1024 .. 32
        assert_eq!(octaves_for(1024.0, 1.0, 8), 8);
        assert_eq!(octaves_for(10.0, 100.0, 8), 1);
    }

    #[test]
    fn lowpass_level_and_region() {
        let w = WorldInfo::default();
        let p = params("peak").with("conform", ParamValue::Float(0.5));
        let s = Settings::new(&p, &w, 0).unwrap();
        // half of 3000 m = 1500 m: 16 m pixels -> 2^6 = 1024 m
        assert_eq!(s.lowpass_lod(16.0), 6);
        assert_eq!(s.lowpass_lod(32.0), 5);
        assert_eq!(s.lowpass_lod(4000.0), 0);
        let out = Region::on_grid(16.0, 257, 171, 512, 512);
        let (lr, n) = s.lowpass_region(out).unwrap();
        assert_eq!(n, 6);
        assert_eq!(lr.px, 1024.0);
        assert!(lr.rect().min.x <= out.rect().min.x - 2.0 * 1024.0);
        assert!(lr.rect().max.y >= out.rect().max.y + 2.0 * 1024.0);
        let plan = plan_inputs(&Landform, &p, out, &w);
        assert_eq!(plan.len(), 4);
        let plan0 = plan_inputs(&Landform, &params("peak"), out, &w);
        assert_eq!(plan0.len(), 3);
        assert!(plan0.iter().all(|q| q.region == out));
    }

    #[test]
    fn bspline_reproduces_linear_fields() {
        // The cubic B-spline reproduces linear functions exactly.
        let c = Region::on_grid(64.0, -4, -4, 20, 20);
        let f = Field::from_fn(FieldKind::Height, c, |x, y, _| {
            let [gx, gy] = c.world_px();
            3.0 * (gx + x as i64) as f32 - 2.0 * (gy + y as i64) as f32
        });
        for (gx, gy) in [(0i64, 0i64), (17, 5), (100, 200), (-3, 7)] {
            let v = lowpass_at(&f, 16.0, gx, gy);
            let cx = (gx as f64 + 0.5) / 16.0 - 0.5;
            let cy = (gy as f64 + 0.5) / 16.0 - 0.5;
            let e = 3.0 * cx - 2.0 * cy;
            assert!((v as f64 - e).abs() < 1e-3, "{gx} {gy}: {v} vs {e}");
        }
    }

    #[test]
    fn peak_rises_at_the_centre_and_is_flat_far_away() {
        let r = world_region(128);
        let (h, m, d) = run(&params("peak"), r);
        assert!(h.all_finite() && m.all_finite() && d.all_finite());
        let c = h.get(64, 64, 0).unwrap();
        assert!(c > 700.0 && c <= 1500.0, "centre {c}");
        assert_eq!(h.get(2, 2, 0), Some(0.0));
        assert_eq!(m.get(2, 2, 0), Some(0.0));
        assert!(m.get(64, 64, 0).unwrap() == 1.0);
        assert!(d.get(64, 64, 0).unwrap() < -2000.0);
        assert!(d.get(2, 2, 0).unwrap() > 3000.0);
    }

    #[test]
    fn every_kind_gives_a_landform_of_its_sign() {
        let r = world_region(96);
        for k in Kind::ALL {
            let (h, _, _) = run(&params(k.id()), r);
            assert!(h.all_finite(), "{k:?}");
            let (lo, hi) = h.min_max(0).unwrap();
            if k.sign() < 0.0 {
                assert!(lo < -150.0, "{k:?} depth {lo}");
            } else {
                assert!(hi > 150.0, "{k:?} height {hi}");
            }
        }
    }

    #[test]
    fn tiles_equal_the_whole_bit_for_bit() {
        let whole = Region::on_grid(64.0, 61, 49, 80, 70);
        for k in [
            Kind::Peak,
            Kind::Cone,
            Kind::Gorge,
            Kind::Scarp,
            Kind::Cirque,
            Kind::ValleyHead,
            Kind::Badlands,
            Kind::PlateField,
            Kind::BasaltColumns,
        ] {
            let mut p = params(k.id()).with("twist", ParamValue::Float(40.0));
            p.set("asymmetry", ParamValue::Float(0.3));
            let (a, am, ad) = run(&p, whole);
            for (x, y, tw, th) in [(0, 0, 17, 13), (17, 13, 63, 57), (40, 3, 11, 50)] {
                let t = Region::on_grid(64.0, 61 + x, 49 + y, tw, th);
                let (b, bm, bd) = run(&p, t);
                assert!(b.bits_eq(&a.crop(&t).unwrap()), "{k:?} height");
                assert!(bm.bits_eq(&am.crop(&t).unwrap()), "{k:?} mask");
                assert!(bd.bits_eq(&ad.crop(&t).unwrap()), "{k:?} distance");
            }
        }
    }

    #[test]
    fn base_modes_and_conform() {
        let r = world_region(64);
        let base = Field::from_fn(FieldKind::Height, r, |x, _, _| 100.0 + 10.0 * x as f32);
        let run_with = |p: &Params| {
            let mut b = MemBackend::new(&SPEC, r)
                .with_params(p)
                .unwrap()
                .input("base", base.clone());
            if let Some((lr, _)) = Settings::new(p, &WorldInfo::default(), 0)
                .unwrap()
                .lowpass_region(r)
            {
                let c = Field::from_fn(FieldKind::Height, lr, |_, _, _| 2000.0);
                b = b.fetch_source("base", c).declare("base", lr);
            }
            b.run(&Landform).unwrap();
            b.output_field("height").unwrap().clone()
        };
        let add = run_with(&params("dome"));
        // far corner: the base exactly
        assert_eq!(add.get(0, 0, 0), base.get(0, 0, 0));
        assert!(add.get(32, 32, 0).unwrap() > base.get(32, 32, 0).unwrap() + 500.0);
        let min = run_with(&params("dome").with("mode", ParamValue::Enum("min".into())));
        for (a, b) in min.data().iter().zip(base.data()) {
            assert!(a <= b);
        }
        // conform 1 with a coarse base of 2000 m: replace puts the dome on 2000 m
        let rep = run_with(
            &params("dome")
                .with("mode", ParamValue::Enum("replace".into()))
                .with("conform", ParamValue::Float(1.0)),
        );
        assert!(rep.get(32, 32, 0).unwrap() > 3000.0);
    }

    #[test]
    fn rows_of_later_blocks_read_their_own_base_rows() {
        // 128 px wide: blocks of 1024 rows, so 1100 rows make two blocks.
        let r = Region::on_grid(1.0, 0, 0, 128, 1100);
        let base = Field::from_fn(FieldKind::Height, r, |x, y, _| (y * 1000 + x) as f32);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&params("peak"))
            .unwrap()
            .input("base", base.clone());
        b.run(&Landform).unwrap();
        // the peak is 5 km away: every pixel is the base
        assert!(b.output_field("height").unwrap().bits_eq(&base));
    }

    #[test]
    fn profile_mask_scales_the_shape() {
        let r = world_region(64);
        let zero = Field::new(FieldKind::Mask, r);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&params("peak"))
            .unwrap()
            .input("profile_mask", zero);
        b.run(&Landform).unwrap();
        let h = b.output_field("height").unwrap();
        assert!(h.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn custom_path_footprint_and_fallback() {
        let r = world_region(64);
        let sq = |a: f64, b: f64| PathCurve {
            knots: vec![
                Knot::at(DVec2::new(a, a)),
                Knot::at(DVec2::new(b, a)),
                Knot::at(DVec2::new(b, b)),
                Knot::at(DVec2::new(a, b)),
            ],
            closed: true,
            ..PathCurve::default()
        };
        let ps = PathSet {
            paths: vec![sq(4000.0, 8000.0)],
        };
        let p = params("dome").with("footprint", ParamValue::Enum("custom".into()));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("silhouette", ps);
        b.run(&Landform).unwrap();
        let h = b.output_field("height").unwrap().clone();
        let m = b.output_field("mask").unwrap().clone();
        // 256 m pixels: the square covers pixels 15.6 .. 31.25
        assert!(h.get(23, 23, 0).unwrap() > 1000.0);
        assert_eq!(m.get(50, 50, 0), Some(0.0));
        assert!(b.warnings().is_empty());
        // without a path: an ellipse and a notice
        let mut b2 = MemBackend::new(&SPEC, r).with_params(&p).unwrap();
        b2.run(&Landform).unwrap();
        assert_eq!(b2.warnings().len(), 1);
        assert!(b2.output_field("height").unwrap().get(32, 32, 0).unwrap() > 1000.0);
    }

    #[test]
    fn cancel_is_honoured() {
        let r = world_region(256);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&params("peak"))
            .unwrap();
        b.cancel_flag()
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(b.run(&Landform), Err(NodeError::Cancelled)));
    }
}
