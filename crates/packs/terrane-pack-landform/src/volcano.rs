//! `landform.volcano`: a volcano with a crater, in four shapes. Pointwise.
//!
//! All shapes are built in units of the footprint radius `R` (Size), at the natural height of
//! the shape, and then scaled to the height the user asks for. With `rho` the distance from the
//! centre over `R` and `c` the crater radius over `R`:
//!
//! 1. Frame: the position turned and scaled by Placement, bent by a smooth noise (Detail).
//! 2. Flank ([`Form::flank`]): the height as a function of `t = (1 - rho) / (1 - c)`, 0 at the
//!    foot and 1 at the rim. The slopes at the foot and at the rim come from measured volcanoes:
//!    the steep cone gets steeper to the top (Karatson et al. 2010), the shield is steepest
//!    half way (Grosse et al. 2009), the cinder cone is straight at about 31 degrees with a
//!    height of 0.18 and a crater of 0.40 of the base width (Wood 1980).
//! 3. Gullies ([`Gullies`]): valleys that run down the flank. Each valley splits into two and
//!    then four branches on the way up, so branches join downhill. The valley floors lie a depth
//!    below the flank and their walls rise at a fixed slope.
//! 4. Crater: a floor and a wall. The lower of flank and wall is the ground, so their crossing
//!    is the rim. A breach is a third surface: a channel from the crater floor out through the
//!    rim, again combined as the lower of the two.
//! 5. Small cones on the flanks (Side cones), and one in the floor of a caldera. Each has its
//!    own crater.
//! 6. Surface noise: ribs along the slope and fine noise (Detail).
//!
//! The base is added to the result. Every pixel is computed from its world pixel index, so tiles
//! equal the whole result. Octaves finer than two pixels are left out.

use crate::common::{centre, num};
use crate::landform::{octaves_for, wpos};
use glam::DVec2;
use std::f64::consts::TAU;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::value::{NoiseKey, WPos};
use terrane_core::ops::hash::{combine_seeds, hash_unit};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Salts of the noise layers and of the random numbers (one key per layer).
const SALT_WARP_X: u32 = 0x564f_0001;
const SALT_WARP_Y: u32 = 0x564f_0002;
const SALT_RIBS: u32 = 0x564f_0003;
const SALT_FINE: u32 = 0x564f_0004;
const SALT_RIM: u32 = 0x564f_0005;
const SALT_GULLY: u32 = 0x564f_0006;
const SALT_CONES: u32 = 0x564f_0007;
const SALT_CALDERA_CONE: u32 = 0x564f_0008;
const SALT_RIFT: u32 = 0x564f_0009;

/// Most small cones on the flanks.
pub const MAX_SIDE_CONES: i64 = 12;
/// Widest crater (share of the footprint radius).
const MAX_CRATER: f64 = 0.8;
/// Speed guideline of the conformance test: three times the measured cost, for a busy machine.
const MAX_NS_PER_PX: f32 = 1500.0;
/// Rows per cancel check (at least; more on narrow regions).
const BLOCK_PX: u64 = 1 << 17;

/// The four shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    SteepCone,
    Shield,
    CinderCone,
    Caldera,
}

/// Enum options of the `shape` parameter (id, label), in the order of [`Shape::ALL`].
pub const SHAPE_OPTIONS: &[(&str, &str)] = &[
    ("steep_cone", "Steep cone"),
    ("shield", "Shield"),
    ("cinder_cone", "Cinder cone"),
    ("caldera", "Caldera"),
];

impl Shape {
    pub const ALL: [Shape; 4] = [
        Shape::SteepCone,
        Shape::Shield,
        Shape::CinderCone,
        Shape::Caldera,
    ];

    /// The shape of an option id.
    pub fn from_id(id: &str) -> Option<Shape> {
        SHAPE_OPTIONS
            .iter()
            .position(|(k, _)| *k == id)
            .map(|i| Shape::ALL[i])
    }

    /// The option id.
    pub fn id(self) -> &'static str {
        SHAPE_OPTIONS[self as usize].0
    }

    /// The numbers of the shape.
    pub fn form(self) -> &'static Form {
        match self {
            Shape::SteepCone => &STEEP_CONE,
            Shape::Shield => &SHIELD,
            Shape::CinderCone => &CINDER_CONE,
            Shape::Caldera => &CALDERA,
        }
    }
}

/// The numbers of one shape. Lengths are in footprint radii.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form {
    /// Slope (tangent) at the foot.
    foot: f64,
    /// Slope added towards the rim: grows with the square of the height share.
    top: f64,
    /// Slope added half way up.
    middle: f64,
    /// Length of the soft bend at the foot, as a share of the flank.
    apron: f64,
    /// Rim radius.
    crater: f64,
    /// Depth of the crater as a share of its radius.
    depth: f64,
    /// Radius of the flat crater floor as a share of the rim radius.
    floor: f64,
    /// Exponent of the crater wall between floor and rim (1 is straight).
    wall: f64,
    /// How much the rim wanders in and out, as a share of its radius.
    rim_wander: f64,
    /// Smallest number of main valleys around the volcano ([`valley_count`]).
    valleys: i64,
    /// Depth of the valleys at Gullies 1.
    valley_depth: f64,
    /// Slope of the valley sides.
    valley_side: f64,
    /// Height of the ribs along the slope and of the fine noise at Detail 1.
    ribs: f64,
    fine: f64,
    /// Smallest and largest radius of a side cone.
    cone_radius: (f64, f64),
}

const STEEP_CONE: Form = Form {
    foot: 0.09,
    top: 0.56,
    middle: 0.0,
    apron: 0.06,
    crater: 0.085,
    depth: 0.5,
    floor: 0.12,
    wall: 1.5,
    rim_wander: 0.14,
    valleys: 15,
    valley_depth: 0.055,
    valley_side: 0.4,
    ribs: 0.009,
    fine: 0.008,
    cone_radius: (0.04, 0.075),
};

const SHIELD: Form = Form {
    foot: 0.045,
    top: 0.0,
    middle: 0.11,
    apron: 0.06,
    crater: 0.12,
    depth: 0.22,
    floor: 0.78,
    wall: 1.0,
    rim_wander: 0.16,
    valleys: 13,
    valley_depth: 0.018,
    valley_side: 0.14,
    ribs: 0.005,
    fine: 0.003,
    cone_radius: (0.02, 0.04),
};

const CINDER_CONE: Form = Form {
    foot: 0.6,
    top: 0.0,
    middle: 0.0,
    apron: 0.07,
    crater: 0.4,
    depth: 0.45,
    floor: 0.08,
    wall: 1.6,
    rim_wander: 0.07,
    valleys: 23,
    valley_depth: 0.03,
    valley_side: 0.45,
    ribs: 0.008,
    fine: 0.007,
    cone_radius: (0.09, 0.15),
};

const CALDERA: Form = Form {
    foot: 0.07,
    top: 0.42,
    middle: 0.0,
    apron: 0.08,
    crater: 0.5,
    depth: 0.2,
    floor: 0.7,
    wall: 1.35,
    rim_wander: 0.11,
    valleys: 19,
    valley_depth: 0.036,
    valley_side: 0.35,
    ribs: 0.007,
    fine: 0.007,
    cone_radius: (0.035, 0.06),
};

impl Form {
    /// Height of the flank at `t` (0 at the foot, 1 at the rim; it goes on above 1), for a flank
    /// of length 1.
    fn flank(&self, t: f64) -> f64 {
        let t = t.max(0.0);
        // the flank goes on in a straight line above the rim
        let (v, over) = (t.min(1.0), (t - 1.0).max(0.0));
        let soft = v * v * (1.0 + self.apron) / (v + self.apron);
        let h = self.foot * soft
            + self.top * v * v * v / 3.0
            + self.middle * v * v * (2.0 - 4.0 / 3.0 * v);
        h + over * (self.foot + self.top)
    }
}

/// A cinder cone of radius 1: straight sides, a crater of 0.4 of its width.
fn small_cone(d: f64) -> f64 {
    let side = {
        let t = (1.0 - d).max(0.0);
        0.6 * t * t / (t + 0.08)
    };
    let wall = 0.19 + 0.42 * (d - 0.08).max(0.0);
    smin(side, wall, 0.05)
}

/// The lower of two heights with a round crossing `k` wide.
#[inline]
fn smin(a: f64, b: f64, k: f64) -> f64 {
    let h = (k - (a - b).abs()).max(0.0);
    a.min(b) - h * h / (4.0 * k)
}

#[inline]
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 0 below 0, then a soft start and a straight line: `x^2 / (x + e)`.
#[inline]
fn ramp(x: f64, e: f64) -> f64 {
    if x > 0.0 { x * x / (x + e) } else { 0.0 }
}

const HAS_BREACH: Cond = Cond::Greater {
    param: "breach",
    value: 0.0,
};
const OWN_HEIGHT: Cond = Cond::Is {
    param: "natural_height",
    value: CondValue::Bool(false),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "shape",
        "Shape",
        ParamKind::Enum {
            options: SHAPE_OPTIONS,
            default: "steep_cone",
        },
    )
    .group("Geometry")
    .help(
        "The kind of volcano. Steep cone gets steeper to the top. Shield is wide and flat. \
         Cinder cone is a small, straight cone with a big crater. Caldera has a wide, sunken \
         crater with a small cone in it.",
    ),
    ParamSpec::new("placement", "Placement", ParamKind::Transform2D)
        .group("Geometry")
        .help(
            "Where the volcano sits. Move is in meters from the world center. Scale stretches \
             the footprint. Rotate turns it.",
        ),
    num(
        "size",
        "Size",
        (10.0, 200_000.0),
        (500.0, 8000.0),
        5000.0,
        Unit::Metres,
    )
    .group("Geometry")
    .help("Radius of the footprint in meters, before Scale. Real cinder cones are only 200 to 1000 m.")
    .mutation(0.2),
    ParamSpec::new(
        "natural_height",
        "Natural height",
        ParamKind::Bool { default: true },
    )
    .group("Geometry")
    .help(
        "Takes the height from Size and Crater width, with the slopes of real volcanoes. Turn \
         it off to set Height yourself.",
    ),
    num(
        "height",
        "Height",
        (0.0, 10_000.0),
        (100.0, 3000.0),
        1200.0,
        Unit::Metres,
    )
    .group("Geometry")
    .help("Height of the crater rim above the foot, in meters. Everything else on the volcano grows with it.")
    .visible_when(OWN_HEIGHT)
    .mutation(0.2),
    num(
        "crater_width",
        "Crater width",
        (0.2, 3.0),
        (0.4, 1.6),
        1.0,
        Unit::Ratio,
    )
    .group("Crater")
    .help("Width of the crater. 1 is the usual width for the shape. A crater never gets wider than 0.8 of the volcano.")
    .mutation(0.2),
    num(
        "crater_depth",
        "Crater depth",
        (0.0, 2.0),
        (0.3, 1.5),
        1.0,
        Unit::Ratio,
    )
    .group("Crater")
    .help("Depth of the crater. 1 is the usual depth for the shape. 0 gives a flat top.")
    .mutation(0.2),
    num("breach", "Breach", (0.0, 1.0), (0.0, 1.0), 0.0, Unit::Ratio)
        .group("Crater")
        .help("Opens a gap in the crater rim. At 1 the gap reaches the crater floor.")
        .mutation(0.2),
    ParamSpec::new(
        "breach_direction",
        "Breach direction",
        ParamKind::Angle { default: 135.0 },
    )
    .group("Crater")
    .help("The side the gap opens to, in degrees clockwise from north, before Rotate.")
    .visible_when(HAS_BREACH)
    .mutation(0.2),
    num("gullies", "Gullies", (0.0, 1.0), (0.0, 1.0), 0.5, Unit::Ratio)
        .group("Surface")
        .help("Depth of the valleys that run down the flanks and join on the way.")
        .mutation(0.2),
    ParamSpec::new(
        "side_cones",
        "Side cones",
        ParamKind::Int {
            min: 0,
            max: MAX_SIDE_CONES,
            default: 3,
        },
    )
    .group("Surface")
    .help("Number of small cones on the flanks. Each has its own crater."),
    num("detail", "Detail", (0.0, 1.0), (0.0, 1.0), 0.5, Unit::Ratio)
        .group("Surface")
        .help("Uneven outline, rim and surface. 0 gives a smooth, round volcano.")
        .mutation(0.2),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Surface")
        .help("Change it for another version of the same volcano."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "A volcano with a crater: a steep cone, a shield, a cinder cone or a caldera. It adds \
           to the base. Crater is a mask of the inside of the crater. Connect it to the vents of \
           a lava flow.",
    params: PARAMS,
    inputs: &[InputSpec::new("base", "Base", PortKind::Height).optional()],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("volcano", "Volcano", PortKind::Mask),
        OutputSpec::new("crater", "Crater", PortKind::Mask),
    ],
    locality: Locality::Pointwise,
    maskable: true,
    primary: Some(("base", "height")),
    cost: NodeCost {
        ns_per_px: 500.0,
        mem_layers: 3,
    },
    ..NodeSpec::new("landform.volcano", "Volcano", "landform")
};

/// A small cone: its centre and radius in footprint radii.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SmallCone {
    pub at: DVec2,
    pub r: f64,
}

/// The parameters of one volcano, read and checked, with the numbers derived from them.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub shape: Shape,
    /// Footprint centre (world metres).
    pub centre: DVec2,
    /// `cos` and `sin` of the placement angle.
    pub rot: (f64, f64),
    /// Footprint radii (metres) after scale.
    pub radii: DVec2,
    /// Footprint radius of the noise (metres).
    pub size: f64,
    /// Height of the rim over the foot (metres).
    pub height: f64,
    /// Rim radius and height in footprint radii.
    pub crater: f64,
    pub rim: f64,
    /// Crater depth in footprint radii.
    pub depth: f64,
    pub breach: f64,
    /// Unit vector of the breach in the frame.
    pub breach_dir: DVec2,
    pub gullies: f64,
    pub detail: f64,
    pub cones: Vec<SmallCone>,
    /// The cone in the floor of a caldera.
    pub inner_cone: Option<SmallCone>,
    /// Node seed combined with the `seed` parameter.
    pub seed: u64,
}

impl Settings {
    /// Read the parameters; `node_seed` is `ctx.seed()`.
    pub fn new(p: &Params, w: &WorldInfo, node_seed: u64) -> Result<Self, NodeError> {
        let shape = Shape::from_id(p.choice("shape")?)
            .ok_or_else(|| NodeError::bad_param("shape", "unknown shape"))?;
        let form = shape.form();
        let t = p.transform2d("placement")?;
        let size = p.float("size")?;
        if !(size.is_finite() && size > 0.0) {
            return Err(NodeError::bad_param("size", "must be positive"));
        }
        let scale = DVec2::new(t.scale[0].abs().max(0.01), t.scale[1].abs().max(0.01));
        let (s, c) = fmath::sin_cos64(fmath::to_radians64(t.rotate_deg));
        let centre = w.rect.center() + DVec2::new(t.translate[0], t.translate[1]);
        if !(centre.is_finite() && scale.is_finite() && s.is_finite() && c.is_finite()) {
            return Err(NodeError::bad_param("placement", "must be finite"));
        }
        let crater = (form.crater * p.float("crater_width")?).clamp(0.01, MAX_CRATER);
        let rim = form.flank(1.0) * (1.0 - crater);
        let mean_radius = size * (scale.x * scale.y).sqrt();
        let height = if p.bool("natural_height")? {
            rim * mean_radius
        } else {
            p.float("height")?.max(0.0)
        };
        let breach = p.float("breach")?.clamp(0.0, 1.0);
        // A slide that opens a crater also makes it deeper.
        let closed = (form.depth * crater).min(rim);
        let open = (closed * (1.0 + 0.7 * breach)).min(0.7 * rim);
        let depth = closed.max(open) * p.float("crater_depth")?.clamp(0.0, 2.0);
        let az = fmath::to_radians64(p.angle_deg("breach_direction")?);
        let (bs, bc) = fmath::sin_cos64(az);
        let breach_dir = DVec2::new(bs, bc);
        let seed = combine_seeds(node_seed, p.seed("seed")?);
        let count = p.int("side_cones")?.clamp(0, MAX_SIDE_CONES);
        Ok(Self {
            shape,
            centre,
            rot: (c, s),
            radii: scale * size,
            size: mean_radius,
            height,
            crater,
            rim,
            depth,
            breach,
            breach_dir,
            gullies: p.float("gullies")?.clamp(0.0, 1.0),
            detail: p.float("detail")?.clamp(0.0, 1.0),
            cones: (0..count)
                .map(|i| side_cone(shape, crater, seed, i))
                .map(|c| match breach > 0.0 {
                    true => beside_breach(c, breach_dir, breach_half(crater, breach)),
                    false => c,
                })
                .collect(),
            inner_cone: (shape == Shape::Caldera).then(|| caldera_cone(crater, seed)),
            seed,
        })
    }

    /// Position in footprint radii of a world position.
    #[inline]
    fn to_frame(&self, p: DVec2) -> DVec2 {
        let d = p - self.centre;
        let (c, s) = self.rot;
        DVec2::new(c * d.x + s * d.y, -s * d.x + c * d.y) / self.radii
    }
}

/// Half the width of the gap at the rim (footprint radii).
fn breach_half(crater: f64, breach: f64) -> f64 {
    crater * (0.2 + 0.36 * breach)
}

/// Turns a side cone to the side when it stands in the way of the breach.
fn beside_breach(c: SmallCone, dir: DVec2, half: f64) -> SmallCone {
    let rho = c.at.length();
    let clear = half + 0.12 * rho + 1.5 * c.r;
    let across = c.at.perp_dot(dir);
    if c.at.dot(dir) <= 0.0 || across.abs() >= clear || clear >= rho {
        return c;
    }
    let side = if across < 0.0 { -clear } else { clear };
    let along = (rho * rho - clear * clear).sqrt();
    SmallCone {
        at: dir * along - dir.perp() * side,
        ..c
    }
}

/// Side cone `i`. A cone does not move when the number of cones changes.
fn side_cone(shape: Shape, crater: f64, seed: u64, i: i64) -> SmallCone {
    let form = shape.form();
    let u = |k: i64| hash_unit(seed, SALT_CONES, i, k, 0) as f64;
    let (lo, hi) = form.cone_radius;
    let r = lo + (hi - lo) * u(0) * u(0);
    // Golden-angle steps keep the cones apart; the cones of a shield follow its two rifts.
    let start = hash_unit(seed, SALT_RIFT, 0, 0, 0) as f64;
    let turn = if shape == Shape::Shield {
        start + 0.5 * (i % 2) as f64 + 0.09 * (u(1) - 0.5) + 0.03 * ((i / 2) % 2) as f64
    } else {
        start + 0.381_966 * i as f64 + 0.12 * (u(1) - 0.5)
    };
    let inner = (crater + 2.0 * r + 0.08).clamp(0.34, 0.84);
    let outer = (0.95 - 1.6 * r).max(inner);
    // spread along the flank as well: the cones take turns between near and far
    let far = (i as f64 * 0.618_034 + 0.35 + 0.25 * u(2)).fract();
    let rho = inner + (outer - inner) * far;
    let (s, c) = fmath::sin_cos64(TAU * turn);
    SmallCone {
        at: DVec2::new(s, c) * rho,
        r: r.min(0.5 * (1.0 - crater)),
    }
}

/// The small cone in the floor of a caldera, a little off its centre.
fn caldera_cone(crater: f64, seed: u64) -> SmallCone {
    let u = |k: i64| hash_unit(seed, SALT_CALDERA_CONE, k, 0, 0) as f64;
    let (s, c) = fmath::sin_cos64(TAU * u(0));
    SmallCone {
        at: DVec2::new(s, c) * crater * (0.12 + 0.16 * u(1)),
        r: crater * (0.27 + 0.07 * u(2)),
    }
}

/// The valleys of the flank as a tree in polar coordinates: a trunk at the foot, two branches
/// above its first fork and four above the second.
#[derive(Clone, Debug)]
struct Gullies {
    trunks: Vec<Trunk>,
    depth: f64,
    side: f64,
    crater: f64,
}

/// One main valley. Angles are in trunk spacings.
#[derive(Clone, Copy, Debug)]
struct Trunk {
    /// Place inside its sector.
    at: f64,
    /// Depth factor.
    strength: f64,
    /// Radii of the forks, as a share of the flank.
    fork: [f64; 2],
    /// Half opening of the forks.
    open: [f64; 2],
}

/// Number of main valleys. A wide crater leaves a short flank: with too few valleys the branches
/// would be as wide as they are long and close to rings.
fn valley_count(form: &Form, crater: f64) -> i64 {
    let around = TAU * 0.5 * (1.0 + crater);
    let fit = around / (VALLEY_SPACING * (1.0 - crater));
    (fit.round() as i64).clamp(form.valleys, MAX_VALLEYS)
}

impl Gullies {
    fn new(s: &Settings) -> Option<Self> {
        let form = s.shape.form();
        if s.gullies <= 0.0 {
            return None;
        }
        let count = valley_count(form, s.crater);
        let trunks = (0..count)
            .map(|i| {
                let u = |k: i64| hash_unit(s.seed, SALT_GULLY, i, k, 0) as f64;
                Trunk {
                    at: 0.5 + 0.44 * (u(0) - 0.5),
                    strength: 0.55 + 0.45 * u(1),
                    fork: [0.52 + 0.3 * u(2), 0.24 + 0.2 * u(3)],
                    open: [0.2 + 0.1 * u(4), 0.09 + 0.05 * u(5)],
                }
            })
            .collect();
        Some(Self {
            trunks,
            // narrow valleys are not as deep
            depth: form.valley_depth * s.gullies * form.valleys as f64 / count as f64,
            side: form.valley_side,
            crater: s.crater,
        })
    }

    /// Depth of the valleys below the flank at the frame position `n` with length `rho`;
    /// `wobble` bends the valleys (in trunk spacings).
    fn at(&self, n: DVec2, rho: f64, wobble: f64) -> f64 {
        // place on the flank: 0 at the rim, 1 at the foot
        let q = (rho - self.crater) / (1.0 - self.crater);
        if q <= 0.0 || q >= 1.0 {
            return 0.0;
        }
        let deep = self.depth * smooth(q / 0.38) * (1.0 - smooth((q - 0.45) / 0.55));
        let count = self.trunks.len() as i64;
        let turn = fmath::atan2_64(n.y, n.x) / TAU * count as f64 + wobble;
        let sector = turn.floor();
        // metres-like length of one trunk spacing
        let spacing = TAU * rho / count as f64;
        let mut best = 0.0f64;
        for k in -1..=1i64 {
            let i = sector as i64 + k;
            let trunk = &self.trunks[i.rem_euclid(count) as usize];
            let x = turn - sector - k as f64 - trunk.at;
            let a = trunk.open[0] * smooth((trunk.fork[0] - q) / 0.34);
            let b = trunk.open[1] * smooth((trunk.fork[1] - q) / 0.22);
            // the nearest of the branches at +-a +-b
            let d = ((x.abs() - a).abs() - b).abs() * spacing;
            // two branches carry less than the trunk they join
            let shrink = 1.0 - 0.3 * (a / trunk.open[0]) - 0.15 * (b / trunk.open[1]);
            let bed = 0.005;
            let d = (d * d + bed * bed).sqrt() - bed;
            best = best.max(ramp(
                deep * trunk.strength * shrink - self.side * d,
                0.3 * self.depth,
            ));
        }
        best
    }
}

/// Distance between two main valleys half way up, as a share of the length of the flank.
const VALLEY_SPACING: f64 = 0.27;
const MAX_VALLEYS: i64 = 96;

/// The noise plans of one evaluation. All periods are in metres at the scale of the footprint.
struct NoisePlans {
    warp_x: FbmPlan,
    warp_y: FbmPlan,
    ribs: FbmPlan,
    fine: FbmPlan,
    rim: FbmPlan,
}

/// Radius (in footprint radii) of the circle on which the noises of a direction are sampled.
const RIB_RING: f64 = 2.0;
/// How fast the ribs change along the slope.
const RIB_STRETCH: f64 = 0.7;

impl NoisePlans {
    fn new(s: &Settings, px: f64) -> Result<Self, NodeError> {
        // pixel size as the noise sees it on a footprint squeezed by Placement
        let px = px * s.size / s.radii.x.min(s.radii.y);
        let plan = |salt: u32, mode: FbmMode, period: f64, max: u32, gain: f32| {
            let period = (period * s.size).max(1e-3) as f32;
            let octaves = octaves_for(period, px, max);
            let key = NoiseKey::new(s.seed, salt);
            Fbm::new(key, Basis::Gradient, mode, period, octaves, 2.0, gain)?.plan()
        };
        Ok(Self {
            warp_x: plan(SALT_WARP_X, FbmMode::Standard, 0.6, 3, 0.36)?,
            warp_y: plan(SALT_WARP_Y, FbmMode::Standard, 0.6, 3, 0.36)?,
            ribs: plan(SALT_RIBS, FbmMode::Ridged, 0.42, 3, 0.55)?,
            fine: plan(SALT_FINE, FbmMode::Standard, 0.11, 7, 0.55)?,
            rim: plan(SALT_RIM, FbmMode::Billow, 0.9, 3, 0.5)?,
        })
    }
}

/// The noise values of one pixel.
#[derive(Clone, Copy, Default)]
struct PixelNoise {
    warp: DVec2,
    ribs: f64,
    fine: f64,
    rim: f64,
}

/// Everything one evaluation needs, shared by the row bands.
struct Renderer {
    s: Settings,
    noise: NoisePlans,
    gullies: Option<Gullies>,
}

/// The result of one pixel: height in footprint radii at the natural height, and the masks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sample {
    z: f64,
    volcano: f64,
    crater: f64,
}

/// Shift of the warp at Detail 1 (footprint radii).
const WARP: f64 = 0.10;
/// Largest `rho` before the warp that can still be on the volcano: the warp noise is at most 1
/// per axis.
const REACH: f64 = 1.0 + 1.5 * WARP;

impl Renderer {
    fn new(s: Settings, px: f64) -> Result<Self, NodeError> {
        Ok(Self {
            noise: NoisePlans::new(&s, px)?,
            gullies: Gullies::new(&s),
            s,
        })
    }

    /// The volcano at the frame position `n0`.
    fn sample(&self, n0: DVec2, nz: &PixelNoise) -> Sample {
        let s = &self.s;
        let form = s.shape.form();
        let detail = s.detail;
        // The warp is small near the crater, so the crater stays round and in its place.
        let calm = 0.4 + 0.6 * smooth(n0.length() / 0.7);
        let n = n0 + nz.warp * (WARP * detail * calm);
        let rho = n.length();
        if rho >= 1.0 {
            return Sample::default();
        }
        let length = 1.0 - s.crater;
        let t = (1.0 - rho) / length;
        // rim: scalloped by a noise of the direction
        let rim_shift = form.rim_wander * detail * nz.rim;
        let q = rho / s.crater * (1.0 + rim_shift + 0.06 * detail * nz.fine);

        // flank and gullies; no gully runs under a side cone
        let flank = form.flank(t) * length;
        let uneven = 1.0 + 0.35 * detail * nz.fine;
        let mut cone = 0.0f64;
        let mut open = 1.0f64;
        for c in &s.cones {
            let d = (n - c.at).length() / c.r * uneven;
            if d < 1.6 {
                open = open.min(smooth((d - 0.8) / 0.8));
            }
            if d < 1.0 {
                cone = cone.max(small_cone(d) * c.r);
            }
        }
        let wobble = 0.6 * nz.warp.x;
        let cut = self
            .gullies
            .as_ref()
            .map_or(0.0, |g| g.at(n, rho, wobble) * open);
        // ribs and fine noise follow the slope: nothing at the foot, little on the summit
        let on_flank = smooth(t / 0.35) * smooth((q - 1.0) / 1.2);
        let ribs = form.ribs * detail * nz.ribs * on_flank * open * (rho * 2.0).min(1.0);
        let outer = flank - cut + ribs;

        // crater wall
        let floor = s.rim - s.depth;
        let x = ((q - form.floor) / (1.0 - form.floor)).max(0.0);
        let wall = floor + s.depth * wall_curve(x, form.wall);
        let crest = (0.16 * s.crater * form.depth).min(0.35 * s.depth).max(1e-6);
        let mut z = smin(outer, wall, crest);

        if s.breach > 0.0 {
            // a valley from the crater floor out through the rim; it fades into the flank
            let along = n.dot(s.breach_dir);
            let out = along - 0.5 * s.crater;
            // it bends on its way down
            let bend = detail * smooth(out / 0.4) * (0.22 * nz.warp.y + 0.1 * nz.warp.x);
            let across = n.perp_dot(s.breach_dir) + bend;
            // it has a round end between the centre and the gap
            let ragged = 1.0 + detail * (0.6 * nz.warp.x + 0.1 * nz.fine);
            let dist = fmath::hypot64(across, out.min(0.0)) * ragged.max(0.4);
            let past = ramp(out, 0.5 * s.crater);
            let half = breach_half(s.crater, s.breach) + 0.12 * past;
            let sill = s.rim - s.depth * smooth(s.breach);
            let fall = past * 0.4 * (form.foot + form.top + form.middle);
            let bed = if sill > 0.0 {
                sill * sill / (sill + fall)
            } else {
                sill
            };
            // round in the middle, steeper to the sides
            let side = bed + 1.3 * ramp(dist, 1.6 * half);
            // where the valley floor is the crater floor, the crossing must not be round: it
            // would leave a step around the crater floor
            let k = crest.min((z - bed).max(1e-6));
            let open = smin(z, side, k);
            z += (open - z) * smooth(t / 0.4);
        }
        z += cone;
        if let Some(c) = s.inner_cone {
            let d = (n - c.at).length() / c.r * uneven;
            if d < 1.0 {
                z += small_cone(d) * c.r * smooth(s.depth / (0.1 * s.crater));
            }
        }
        z += form.fine * detail * nz.fine * smooth(t / 0.3) * (0.35 + 0.65 * smooth(q - 0.6));
        Sample {
            z,
            volcano: smooth(t / 0.04),
            crater: crater_mask(q),
        }
    }

    /// Fill one band: `rows` are row indices of the block region `r`; `base` is the input row
    /// by its row in the whole region (`y_off + y`).
    fn rows(
        &self,
        r: &Region,
        (base, y_off): (Option<&Field>, u32),
        rows: std::ops::Range<u32>,
        bands: &mut [&mut [f32]],
    ) {
        let s = &self.s;
        let w = r.w as usize;
        let [ix, iy] = r.world_px();
        let [hb, vb, cb] = bands else { return };
        let scale = if s.rim > 0.0 { s.height / s.rim } else { 0.0 };
        let mut at: Vec<(usize, DVec2)> = Vec::with_capacity(w);
        let mut ps: Vec<WPos> = Vec::with_capacity(w);
        let mut values: [Vec<f32>; 5] = Default::default();
        for (j, y) in rows.enumerate() {
            let span = j * w..(j + 1) * w;
            let row_h = &mut hb[span.clone()];
            let (row_v, row_c) = (&mut vb[span.clone()], &mut cb[span]);
            match base {
                Some(f) => {
                    let start = (y_off + y) as usize * w;
                    row_h.copy_from_slice(&f.data()[start..start + w]);
                }
                None => row_h.fill(0.0),
            }
            let wy = centre(iy + y as i64, r.px);
            at.clear();
            at.extend(
                (0..w)
                    .map(|x| (x, s.to_frame(DVec2::new(centre(ix + x as i64, r.px), wy))))
                    .filter(|(_, n)| n.length() < REACH),
            );
            if at.is_empty() {
                continue;
            }
            for v in values.iter_mut() {
                v.resize(at.len(), 0.0);
            }
            let [wx, wy, fine, ribs, rim] = &mut values;
            ps.clear();
            ps.extend(at.iter().map(|(_, n)| wpos(*n * s.size)));
            self.noise.warp_x.eval_many(&ps, wx);
            self.noise.warp_y.eval_many(&ps, wy);
            self.noise.fine.eval_many(&ps, fine);
            ps.clear();
            ps.extend(at.iter().map(|(_, n)| {
                wpos(direction(*n) * ((RIB_RING + RIB_STRETCH * n.length()) * s.size))
            }));
            self.noise.ribs.eval_many(&ps, ribs);
            ps.clear();
            ps.extend(at.iter().map(|(_, n)| wpos(direction(*n) * s.size)));
            self.noise.rim.eval_many(&ps, rim);
            for (k, &(x, n)) in at.iter().enumerate() {
                let v = self.sample(
                    n,
                    &PixelNoise {
                        warp: DVec2::new(wx[k] as f64, wy[k] as f64),
                        ribs: ribs[k] as f64,
                        fine: fine[k] as f64,
                        rim: rim[k] as f64,
                    },
                );
                row_h[x] += (v.z * scale) as f32;
                row_v[x] = v.volcano as f32;
                row_c[x] = v.crater as f32;
            }
        }
    }
}

/// The unit vector of `n` (east at the centre).
#[inline]
fn direction(n: DVec2) -> DVec2 {
    let l = n.length();
    if l > 1e-9 { n / l } else { DVec2::X }
}

/// The crater wall from 0 at the floor (`x = 0`) to 1 at the rim; it goes on in a straight line.
#[inline]
fn wall_curve(x: f64, exponent: f64) -> f64 {
    if x <= 1.0 {
        fmath::powf64(x, exponent)
    } else {
        1.0 + exponent * (x - 1.0)
    }
}

/// 1 inside a rim at `q = 1`, 0 outside, with a narrow soft edge.
#[inline]
fn crater_mask(q: f64) -> f64 {
    1.0 - smooth((q - 0.94) / 0.12)
}

/// The Volcano node.
pub struct Volcano;

impl Node for Volcano {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            // five noises, a valley tree and the side cones per pixel: about 500 ns on one free
            // core (Landform, a Pull node, has no guideline)
            max_ns_per_px: Some(MAX_NS_PER_PX),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let rd = Renderer::new(Settings::new(ctx.p(), ctx.world(), ctx.seed())?, r.px)?;
        let base = ctx.field("base");
        if base.is_some_and(|f| f.region != r) {
            return Err(NodeError::Contract("base: not the output region".into()));
        }
        let mut height = Field::new(FieldKind::Height, r);
        let mut volcano = Field::new(FieldKind::Mask, r);
        let mut crater = Field::new(FieldKind::Mask, r);
        let block_rows = ((BLOCK_PX / r.w.max(1) as u64) as u32).clamp(par::BAND_ROWS, 1024);
        let [ix, iy] = r.world_px();
        let mut y0 = 0u32;
        while y0 < r.h {
            ctx.cancelled()?;
            let bh = block_rows.min(r.h - y0);
            let br = Region::on_grid(r.px, ix, iy + y0 as i64, r.w, bh);
            let mut fh = Field::new(FieldKind::Height, br);
            let mut fv = Field::new(FieldKind::Mask, br);
            let mut fc = Field::new(FieldKind::Mask, br);
            par::for_rows_mut_n(&mut [&mut fh, &mut fv, &mut fc], |rows, bands| {
                rd.rows(&br, (base, y0), rows, bands)
            });
            height.paste(&fh)?;
            volcano.paste(&fv)?;
            crater.paste(&fc)?;
            y0 += bh;
            ctx.progress(y0 as f32 / r.h as f32);
        }
        ctx.set("height", height);
        ctx.set("volcano", volcano);
        ctx.set("crater", crater);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::{ParamValue, Transform2D};

    fn params(shape: Shape) -> Params {
        Params::defaults(PARAMS).with("shape", ParamValue::Enum(shape.id().into()))
    }

    /// The bare shape: no noise, no gullies, no side cones.
    fn bare(shape: Shape) -> Params {
        params(shape)
            .with("detail", ParamValue::Float(0.0))
            .with("gullies", ParamValue::Float(0.0))
            .with("side_cones", ParamValue::Int(0))
    }

    fn world_region(res: u32) -> Region {
        WorldInfo::default().grid_region(res)
    }

    fn run(p: &Params, r: Region) -> [Arc<Field>; 3] {
        let mut b = MemBackend::new(&SPEC, r).with_params(p).unwrap();
        b.run(&Volcano).unwrap();
        ["height", "volcano", "crater"].map(|o| b.output_field(o).unwrap().clone())
    }

    /// Heights along a line from the centre of the default world to the east, one per pixel.
    fn profile(p: &Params, px: f64) -> Vec<f64> {
        let first = (8192.0 / px) as i64;
        let r = Region::on_grid(px, first, first, (5200.0 / px) as u32, 1);
        run(p, r)[0].data().iter().map(|&v| v as f64).collect()
    }

    /// The slope in degrees between the distances `a` and `b` (metres) of a [`profile`].
    fn slope(z: &[f64], px: f64, a: f64, b: f64) -> f64 {
        let (i, j) = ((a / px) as usize, (b / px) as usize);
        fmath::atan2_64(z[i] - z[j], (j - i) as f64 * px).to_degrees()
    }

    #[test]
    fn shapes_have_the_slopes_of_real_volcanoes() {
        const PX: f64 = 10.0;
        // steep cone: gentle at the foot, 30 to 35 degrees near the top
        let z = profile(&bare(Shape::SteepCone), PX);
        let foot = slope(&z, PX, 4300.0, 4700.0);
        let top = slope(&z, PX, 550.0, 750.0);
        assert!((4.0..8.0).contains(&foot), "foot {foot}");
        assert!((29.0..35.0).contains(&top), "top {top}");
        // shield: never more than 10 degrees outside the crater
        let z = profile(&bare(Shape::Shield), PX);
        for a in (800..4600).step_by(100) {
            let v = slope(&z, PX, a as f64, a as f64 + 100.0);
            assert!((1.5..10.0).contains(&v), "{a}: {v}");
        }
        // cinder cone: straight, about 30 degrees; height 0.18 of the width; rim at 0.4
        let z = profile(&bare(Shape::CinderCone), PX);
        for a in (2400..4200).step_by(200) {
            let v = slope(&z, PX, a as f64, a as f64 + 200.0);
            assert!((28.0..33.0).contains(&v), "{a}: {v}");
        }
        let hi = z.iter().copied().fold(0.0, f64::max);
        assert!((hi / 10_000.0 - 0.18).abs() < 0.015, "height {hi}");
        let rim = z.iter().position(|&v| v == hi).unwrap() as f64 * PX;
        assert!((rim / 5000.0 - 0.4).abs() < 0.03, "rim {rim}");
        // caldera: a wall steeper than its flank, around a deep floor
        let z = profile(&bare(Shape::Caldera), PX);
        let wall = -slope(&z, PX, 2150.0, 2350.0);
        let flank = slope(&z, PX, 2700.0, 2900.0);
        assert!(wall > 32.0 && wall < 60.0, "wall {wall}");
        assert!(flank < 27.0, "flank {flank}");
    }

    #[test]
    fn height_sets_the_rim() {
        for shape in Shape::ALL {
            let p = bare(shape)
                .with("natural_height", ParamValue::Bool(false))
                .with("height", ParamValue::Float(1000.0));
            let hi = profile(&p, 10.0).into_iter().fold(0.0, f64::max);
            assert!((900.0..=1001.0).contains(&hi), "{shape:?} {hi}");
        }
    }

    #[test]
    fn crater_is_lower_than_its_rim_and_masked() {
        let r = world_region(256);
        for shape in Shape::ALL {
            let [h, v, c] = run(&params(shape), r);
            assert!(h.all_finite());
            let (_, hi) = h.min_max(0).unwrap();
            assert!(h.get(128, 128, 0).unwrap() < hi - 60.0, "{shape:?}");
            assert_eq!(c.get(128, 128, 0), Some(1.0), "{shape:?}");
            assert_eq!(v.get(128, 128, 0), Some(1.0));
            for f in [&h, &v, &c] {
                assert_eq!(f.get(2, 2, 0), Some(0.0));
            }
            for (c, v) in c.data().iter().zip(v.data()) {
                assert!((0.0..=1.0).contains(c) && (0.0..=1.0).contains(v));
                assert!(c <= v, "crater outside the volcano");
            }
        }
    }

    #[test]
    fn breach_opens_the_rim_on_its_side_only() {
        for shape in Shape::ALL {
            let p = bare(shape)
                .with("breach", ParamValue::Float(1.0))
                .with("breach_direction", ParamValue::Angle(90.0));
            let r = world_region(512);
            let [open, ..] = run(&p, r);
            let [closed, ..] = run(&bare(shape), r);
            let rim = (shape.form().crater * 5000.0 / 32.0) as u32;
            let east = |f: &Field| f.get(256 + rim, 256, 0).unwrap();
            let west = |f: &Field| f.get(255 - rim, 256, 0).unwrap();
            assert!(east(&open) < east(&closed) - 50.0, "{shape:?} east");
            assert!(
                (west(&open) - west(&closed)).abs() < 25.0,
                "{shape:?} west {} {}",
                west(&open),
                west(&closed)
            );
        }
    }

    #[test]
    fn gullies_only_cut_and_side_cones_only_add() {
        let r = world_region(256);
        for shape in Shape::ALL {
            let [smooth, ..] = run(&bare(shape), r);
            let [cut, ..] = run(&bare(shape).with("gullies", ParamValue::Float(1.0)), r);
            let [cones, _, mask] = run(&bare(shape).with("side_cones", ParamValue::Int(12)), r);
            let mut deepest = 0.0f32;
            for ((a, b), c) in smooth.data().iter().zip(cut.data()).zip(cones.data()) {
                assert!(b <= &(a + 1e-3), "{shape:?}");
                assert!(c >= &(a - 1e-3), "{shape:?}");
                deepest = deepest.max(a - b);
            }
            assert!(deepest > 20.0, "{shape:?} {deepest}");
            // lava comes out of the main crater, so the small ones are not in the mask
            let [_, _, plain] = run(&bare(shape), r);
            assert_eq!(mask.data(), plain.data(), "{shape:?}");
        }
    }

    #[test]
    fn valleys_join_downhill() {
        // Count the valleys on circles around the centre: fewer lower down.
        let s = Settings::new(
            &bare(Shape::SteepCone).with("gullies", ParamValue::Float(1.0)),
            &WorldInfo::default(),
            1,
        )
        .unwrap();
        let g = Gullies::new(&s).unwrap();
        let count = |rho: f64| {
            let v: Vec<f64> = (0..4000)
                .map(|i| {
                    let (sn, cs) = fmath::sin_cos64(TAU * i as f64 / 4000.0);
                    g.at(DVec2::new(cs, sn) * rho, rho, 0.0)
                })
                .collect();
            (0..v.len())
                .filter(|&i| {
                    let (a, b) = (v[(i + v.len() - 1) % v.len()], v[(i + 1) % v.len()]);
                    v[i] > 0.0 && v[i] > a && v[i] >= b
                })
                .count()
        };
        let (upper, middle, lower) = (count(0.25), count(0.45), count(0.88));
        assert!(upper > middle && middle > lower, "{upper} {middle} {lower}");
        assert!(lower as i64 <= STEEP_CONE.valleys);
    }

    #[test]
    fn a_wide_crater_gets_more_and_smaller_gullies() {
        for shape in Shape::ALL {
            let of = |width: f64| {
                let p = params(shape).with("crater_width", ParamValue::Float(width));
                let s = Settings::new(&p, &WorldInfo::default(), 1).unwrap();
                let g = Gullies::new(&s).unwrap();
                let spacing = TAU * 0.5 * (1.0 + s.crater) / g.trunks.len() as f64;
                (g.trunks.len(), g.depth, spacing / (1.0 - s.crater))
            };
            let (usual, wide) = (of(1.0), of(1.6));
            assert!(wide.0 >= usual.0 && wide.1 <= usual.1, "{shape:?}");
            // a valley is always longer than its place is wide
            assert!(
                usual.2 < 0.3 && wide.2 < 0.4,
                "{shape:?} {usual:?} {wide:?}"
            );
        }
    }

    #[test]
    fn no_side_cone_stands_in_the_breach() {
        for shape in Shape::ALL {
            for seed in 0..20 {
                let p = params(shape)
                    .with("breach", ParamValue::Float(0.6))
                    .with("side_cones", ParamValue::Int(12));
                let s = Settings::new(&p, &WorldInfo::default(), seed).unwrap();
                for c in s.cones.iter().filter(|c| c.at.dot(s.breach_dir) > 0.0) {
                    let away = c.at.perp_dot(s.breach_dir).abs();
                    assert!(away > breach_half(s.crater, 0.6) + c.r, "{shape:?} {seed}");
                    assert!(c.at.length() + c.r < 1.0);
                }
            }
        }
    }

    #[test]
    fn a_new_side_cone_does_not_move_the_others() {
        let of = |n: i64| {
            let p = params(Shape::SteepCone).with("side_cones", ParamValue::Int(n));
            Settings::new(&p, &WorldInfo::default(), 3).unwrap().cones
        };
        assert_eq!(of(4)[..], of(12)[..4]);
        assert!(of(0).is_empty());
    }

    #[test]
    fn base_is_added_and_kept_outside() {
        // 128 px wide: blocks of 1024 rows, so 1100 rows make two blocks.
        let r = Region::on_grid(12.0, 620, 100, 128, 1100);
        let base = Field::from_fn(FieldKind::Height, r, |x, y, _| (y * 2 + x) as f32);
        let p = params(Shape::SteepCone);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("base", base.clone());
        b.run(&Volcano).unwrap();
        let with = b.output_field("height").unwrap();
        let [alone, v, _] = run(&p, r);
        for i in 0..base.data().len() {
            assert_eq!(with.data()[i], base.data()[i] + alone.data()[i]);
            if v.data()[i] == 0.0 {
                assert_eq!(with.data()[i], base.data()[i]);
            }
        }
        assert!(v.data().contains(&0.0) && v.data().contains(&1.0));
    }

    #[test]
    fn tiles_equal_the_whole_bit_for_bit() {
        let whole = Region::on_grid(64.0, 61, 49, 130, 140);
        for shape in Shape::ALL {
            let p = params(shape)
                .with("breach", ParamValue::Float(0.7))
                .with("side_cones", ParamValue::Int(9));
            let all = run(&p, whole);
            for (x, y, w, h) in [(0, 0, 17, 13), (17, 13, 113, 127), (60, 3, 11, 90)] {
                let t = Region::on_grid(64.0, 61 + x, 49 + y, w, h);
                for (a, b) in all.iter().zip(run(&p, t)) {
                    assert!(b.bits_eq(&a.crop(&t).unwrap()), "{shape:?}");
                }
            }
        }
    }

    #[test]
    fn placement_moves_the_volcano() {
        let t = Transform2D {
            translate: [2048.0, -1024.0],
            ..Default::default()
        };
        let p = bare(Shape::CinderCone).with("size", ParamValue::Float(1000.0));
        let moved = p.clone().with("placement", ParamValue::Transform2D(t));
        let r = world_region(128);
        let ([a, ..], [b, ..]) = (run(&p, r), run(&moved, r));
        for (x, y) in [(64, 64), (60, 66), (69, 64)] {
            assert_eq!(a.get(x, y, 0), b.get(x + 16, y - 8, 0));
        }
        assert_eq!(b.get(60, 66, 0), Some(0.0));
    }

    #[test]
    fn cancel_is_honored() {
        let r = world_region(256);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&params(Shape::SteepCone))
            .unwrap();
        b.cancel_flag()
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(b.run(&Volcano), Err(NodeError::Cancelled)));
    }
}
