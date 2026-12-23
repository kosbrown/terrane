//! `life.fragment_scatter` (Fragment Scatter) and its preset `life.rock_scatter` (Rock Scatter):
//! debris of rock fragments (plan 3.15).
//!
//! 1. **Scatter.** Hash-grid priority Poisson scatter (`ops::scatter`, minimum distance
//!    *Spacing*). A candidate is kept with the density *Amount* x the *Distribution* x the
//!    `density` input, all read from the whole-world coarse inputs (`ctx.coarse`), so every
//!    request and tile sees the same candidates.
//! 2. **Roll.** Each fragment moves downhill on the coarse height in steps of one coarse pixel
//!    while the ground is steeper than the *Friction angle*, for at most *Roll distance*.
//! 3. **Stamp.** Each fragment is a rotated superellipsoid (boulders round, blocks boxy, slabs
//!    flat) on a base plane that follows the ground, sunk by *Embed*. Fragments and the ground
//!    are joined with `max`, so the order of the fragments does not matter.
//!
//! The fine height input is read only at the fragment centres and under the footprints (halo =
//! the largest footprint radius), so tiles equal the whole. When even the largest fragment is
//! smaller than a pixel (or a request would need too many scatter cells), the node draws the
//! expected average instead: coverage `1 - exp(-lambda A)` and the mean volume per area as
//! depth.

use crate::common::{
    Cancel, Coarse, centre, colour, crop, degrees, input, masks_on, merge_into, metres, mix_colour,
    ratio, seed_of, srgb8,
};
use crate::scatter::{MAX_REQUEST_CELLS, MAX_WORLD_CELLS, MBox, scatter_box};
use crate::stamp::{NONE, Stamp, stamp_max};
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::noise::value::WPos;
use terrane_core::ops::hash::{fmix, to_unit};
use terrane_core::ops::scatter::{ScatterCfg, ScatterPoint};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::points::{Point, PointSet};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Candidates per scatter cell.
pub const PER_CELL: u32 = 4;
/// Salt of the fragment scatter.
pub const SALT: u32 = 0x1F5C_0D01;
/// Most roll steps of one fragment.
pub const MAX_ROLL_STEPS: u32 = 512;
/// The depth over which the `debris` mask ramps from 0 to 1, metres.
pub const DEPTH_RAMP_M: f32 = 0.05;
/// Points per square spacing of a dense scatter (used by the average drawing).
pub const DENSE_FILL: f64 = 0.55;

const SALT_SIZE: u32 = 0x51A3_E001;
const SALT_ASPECT: u32 = 0x51A3_E002;
const SALT_TYPE: u32 = 0x51A3_E003;
const SALT_COLOUR: u32 = 0x51A3_E004;

static TYPES: &[(&str, &str)] = &[
    ("boulders", "Boulders"),
    ("blocks", "Blocks"),
    ("slabs", "Slabs"),
    ("mixed", "Mixed"),
];

static DISTRIBUTIONS: &[(&str, &str)] = &[
    ("even", "Even"),
    ("steep", "Steep ground"),
    ("flat", "Flat ground"),
    ("channel", "Hollows and channels"),
];

const ROCK_DARK: [f32; 4] = [0.09, 0.085, 0.08, 1.0];
const ROCK_LIGHT: [f32; 4] = [0.36, 0.33, 0.30, 1.0];

static PARAMS: &[ParamSpec] = &[
    metres("spacing", "Spacing", (0.2, 500.0), (2.0, 20.0), 6.0)
        .help("Smallest distance between two fragments, in metres.")
        .mutation(0.3),
    ratio("amount", "Amount", 0.6)
        .help("How many fragments: the share of possible places that get one (0..1).")
        .mutation(0.3),
    metres("size", "Size", (0.05, 200.0), (0.5, 8.0), 3.0)
        .help("Typical width of a fragment, in metres.")
        .mutation(0.3),
    ratio("size_variation", "Size variation", 0.5)
        .help("How much fragment sizes differ (0 all the same, 1 from tiny to twice the size)."),
    ParamSpec::new(
        "type",
        "Type",
        ParamKind::Enum {
            options: TYPES,
            default: "mixed",
        },
    )
    .help("Fragment shape: round boulders, boxy blocks, flat slabs, or a mix."),
    crate::common::number(
        "flatness",
        "Height",
        (0.05, 1.5),
        (0.2, 1.0),
        0.6,
        Unit::Ratio,
    )
    .help("Height of a fragment as a part of its width."),
    ParamSpec::new(
        "distribution",
        "Distribution",
        ParamKind::Enum {
            options: DISTRIBUTIONS,
            default: "steep",
        },
    )
    .help("Where fragments start: everywhere, on steep ground, on flat ground, or in hollows."),
    degrees(
        "friction",
        "Friction angle",
        (0.0, 89.0),
        (20.0, 45.0),
        34.0,
    )
    .help("Fragments roll downhill until the ground is less steep than this angle."),
    metres("roll", "Roll distance", (0.0, 2000.0), (0.0, 60.0), 25.0)
        .help("How far a fragment may roll, in metres. 0 keeps fragments where they start."),
    ratio("embed", "Embed", 0.3)
        .help("How deep fragments sink into the ground (0..1 of their height)."),
    colour("color_a", "Colour dark", ROCK_DARK).help("Colour of the darkest fragments."),
    colour("color_b", "Colour light", ROCK_LIGHT).help("Colour of the lightest fragments."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Picks another random layout."),
];

static INPUTS: &[InputSpec] = &[
    InputSpec::new("height", "Height", PortKind::Height),
    InputSpec::new("density", "Density", PortKind::Mask).optional(),
    InputSpec::new("masks", "Masks", PortKind::Masks).optional(),
];

static OUTPUTS: &[OutputSpec] = &[
    OutputSpec::new("height", "Height", PortKind::Height),
    OutputSpec::new("debris", "Debris", PortKind::Mask),
    OutputSpec::new("debris_depth", "Debris depth", PortKind::Scalar),
    OutputSpec::new("color", "Colour", PortKind::Color),
    OutputSpec::new("points", "Points", PortKind::Points),
    OutputSpec::new("masks", "Masks", PortKind::Masks),
];

const COST: NodeCost = NodeCost {
    ns_per_px: 650.0, // Q1b: measured, docs/perf/final/node-costs.json
    mem_layers: 6,
};

/// Fragment Scatter.
pub static SPEC: NodeSpec = NodeSpec {
    help: "Scatters rock fragments over the ground. Fragments roll downhill, then sit on the \
           ground as round boulders, boxy blocks or flat slabs. Also makes a debris mask, its \
           depth, a colour and the fragment points.",
    params: PARAMS,
    inputs: INPUTS,
    outputs: OUTPUTS,
    locality: Locality::Halo,
    primary: Some(("height", "height")),
    context_inputs: &["height", "density"],
    cost: COST,
    detail: true,
    ..NodeSpec::new("life.fragment_scatter", "Fragment Scatter", "life")
};

static SETTINGS: &[(&str, &str)] = &[("talus", "Talus"), ("channel", "Channel")];

static ROCK_PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "setting",
        "Setting",
        ParamKind::Enum {
            options: SETTINGS,
            default: "talus",
        },
    )
    .help(
        "Talus: blocks fall from steep ground and pile up at its foot. Channel: rounded \
           boulders lie in hollows and stream beds.",
    ),
    metres("spacing", "Spacing", (0.2, 500.0), (3.0, 25.0), 8.0)
        .help("Smallest distance between two rocks, in metres.")
        .mutation(0.3),
    ratio("amount", "Amount", 0.7)
        .help("How many rocks: the share of possible places that get one (0..1).")
        .mutation(0.3),
    metres("size", "Size", (0.05, 200.0), (1.0, 10.0), 4.0)
        .help("Typical width of a rock, in metres.")
        .mutation(0.3),
    ratio("size_variation", "Size variation", 0.6).help("How much rock sizes differ."),
    ratio("embed", "Embed", 0.25)
        .help("How deep rocks sink into the ground (0..1 of their height)."),
    colour("color_a", "Colour dark", ROCK_DARK).help("Colour of the darkest rocks."),
    colour("color_b", "Colour light", ROCK_LIGHT).help("Colour of the lightest rocks."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Picks another random layout."),
];

/// Rock Scatter: the preset of Fragment Scatter for talus and channels.
pub static ROCK_SPEC: NodeSpec = NodeSpec {
    help: "Rock fragments for talus slopes and stream channels: a ready-made setting of \
           Fragment Scatter with fewer controls.",
    params: ROCK_PARAMS,
    inputs: INPUTS,
    outputs: OUTPUTS,
    locality: Locality::Halo,
    primary: Some(("height", "height")),
    context_inputs: &["height", "density"],
    cost: COST,
    detail: true,
    ..NodeSpec::new("life.rock_scatter", "Rock Scatter", "life")
};

/// Fragment shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Boulder,
    Block,
    Slab,
}

impl Shape {
    /// Horizontal and vertical superellipsoid exponents and the height factor.
    pub fn exponents(self) -> (f32, f32, f32) {
        match self {
            Shape::Boulder => (2.2, 2.0, 1.0),
            Shape::Block => (6.0, 6.0, 0.9),
            Shape::Slab => (4.0, 8.0, 0.35),
        }
    }

    /// The point class (0 boulder, 1 block, 2 slab).
    pub fn class(self) -> u16 {
        match self {
            Shape::Boulder => 0,
            Shape::Block => 1,
            Shape::Slab => 2,
        }
    }
}

/// Where fragments start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Distribution {
    Even,
    Steep,
    Flat,
    Channel,
}

/// The settings of one fragment scatter (both nodes).
#[derive(Clone, Debug, PartialEq)]
pub struct FragmentOp {
    pub spacing: f64,
    pub amount: f32,
    pub size: f64,
    pub variation: f64,
    /// `None` for a mix of the three shapes.
    pub shape: Option<Shape>,
    pub flatness: f64,
    pub distribution: Distribution,
    pub tan_friction: f64,
    pub roll: f64,
    pub embed: f32,
    pub color_a: [f32; 4],
    pub color_b: [f32; 4],
    pub seed: u64,
}

/// The fixed settings of a Rock Scatter preset (the parameters Scatter Fragments exposes).
#[derive(Clone, Copy, Debug, PartialEq)]
struct RockPreset {
    /// `None` for a mix of the three shapes.
    shape: Option<Shape>,
    /// Height as a part of the width.
    flatness: f64,
    distribution: Distribution,
    /// Friction angle (degrees): rocks roll until the ground is less steep.
    friction_deg: f64,
    /// Longest roll (metres).
    roll_m: f64,
}

impl RockPreset {
    /// Scree below cliffs: a mix of shapes that start on steep ground and come to rest at the
    /// angle of repose of loose rock.
    const TALUS: RockPreset = RockPreset {
        shape: None,
        flatness: 0.7,
        distribution: Distribution::Steep,
        friction_deg: 33.0,
        roll_m: 40.0,
    };

    /// Stream boulders: flatter round boulders in the hollows, which roll only a little.
    const CHANNEL: RockPreset = RockPreset {
        shape: Some(Shape::Boulder),
        flatness: 0.5,
        distribution: Distribution::Channel,
        friction_deg: 12.0,
        roll_m: 15.0,
    };
}

/// One placed fragment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fragment {
    /// Centre after rolling, world metres.
    pub pos: DVec2,
    /// Coarse ground height and slope at the centre.
    pub z: f32,
    pub slope: DVec2,
    /// Width (metres), aspect (b / a), yaw (radians).
    pub size: f64,
    pub aspect: f64,
    pub yaw: f64,
    pub shape: Shape,
    /// Position on the colour gradient (0..1).
    pub tone: f32,
    pub key: (i64, i64, u32),
}

/// A unit value of a fragment's hash.
fn unit(id: u32, salt: u32) -> f64 {
    to_unit(fmix(id ^ salt)) as f64
}

impl FragmentOp {
    /// Fragment Scatter settings from its params.
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let shape = match p.choice("type")? {
            "boulders" => Some(Shape::Boulder),
            "blocks" => Some(Shape::Block),
            "slabs" => Some(Shape::Slab),
            _ => None,
        };
        let distribution = match p.choice("distribution")? {
            "even" => Distribution::Even,
            "flat" => Distribution::Flat,
            "channel" => Distribution::Channel,
            _ => Distribution::Steep,
        };
        let op = Self {
            spacing: p.float("spacing")?,
            amount: p.float32("amount")?,
            size: p.float("size")?,
            variation: p.float("size_variation")?,
            shape,
            flatness: p.float("flatness")?,
            distribution,
            tan_friction: fmath::tan64(fmath::to_radians64(p.float("friction")?)),
            roll: p.float("roll")?,
            embed: p.float32("embed")?,
            color_a: p.color("color_a")?,
            color_b: p.color("color_b")?,
            seed: seed_of(p, world_seed)?,
        };
        op.check()?;
        Ok(op)
    }

    /// Rock Scatter settings from its params (the talus or channel preset).
    pub fn rock(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let preset = if p.choice("setting")? == "channel" {
            RockPreset::CHANNEL
        } else {
            RockPreset::TALUS
        };
        let op = Self {
            spacing: p.float("spacing")?,
            amount: p.float32("amount")?,
            size: p.float("size")?,
            variation: p.float("size_variation")?,
            shape: preset.shape,
            flatness: preset.flatness,
            distribution: preset.distribution,
            tan_friction: fmath::tan64(fmath::to_radians64(preset.friction_deg)),
            roll: preset.roll_m,
            embed: p.float32("embed")?,
            color_a: p.color("color_a")?,
            color_b: p.color("color_b")?,
            seed: seed_of(p, world_seed)?,
        };
        op.check()?;
        Ok(op)
    }

    fn check(&self) -> Result<(), NodeError> {
        for (id, v) in [
            ("spacing", self.spacing),
            ("size", self.size),
            ("roll", self.roll),
            ("flatness", self.flatness),
        ] {
            if !v.is_finite() || v < 0.0 {
                return Err(NodeError::bad_param(id, format!("{v}")));
            }
        }
        if self.spacing <= 0.0 || self.size <= 0.0 {
            return Err(NodeError::bad_param("spacing", "must be positive"));
        }
        Ok(())
    }

    /// The scatter settings.
    pub fn scatter_cfg(&self) -> Result<ScatterCfg, NodeError> {
        ScatterCfg::new(self.seed, SALT, self.spacing, PER_CELL)
    }

    /// The largest fragment width.
    pub fn max_size(&self) -> f64 {
        self.size * (1.0 + self.variation)
    }

    /// The largest footprint radius (metres).
    pub fn max_reach(&self) -> f64 {
        0.5 * self.max_size() * core::f64::consts::SQRT_2
    }

    /// The halo of the fine height: the largest footprint plus two pixels for bilinear reads.
    pub fn halo_m(&self, px: f64) -> f64 {
        self.max_reach() + 2.0 * px
    }

    /// True when the request draws the average instead of single fragments: the largest
    /// fragment is smaller than a pixel.
    pub fn draws_average(&self, px: f64) -> bool {
        self.max_size() < px
    }

    /// The density of candidates at `p`: amount x distribution x density input.
    pub fn keep(&self, h: &Coarse, d: &Coarse, p: DVec2) -> f32 {
        let dist = match self.distribution {
            Distribution::Even => 1.0,
            Distribution::Steep => {
                let s = h.gradient(p).length() as f32;
                crate::common::ramp(0.47, 1.0, s)
            }
            Distribution::Flat => {
                let s = h.gradient(p).length() as f32;
                1.0 - crate::common::ramp(0.09, 0.36, s)
            }
            Distribution::Channel => {
                let s = h.gradient(p).length() as f32;
                let lap = h.laplacian(p) as f32;
                crate::common::ramp(0.0, 0.004, lap) * (1.0 - crate::common::ramp(0.58, 1.0, s))
            }
        };
        (self.amount * dist * d.at(p).clamp(0.0, 1.0)).clamp(0.0, 1.0)
    }

    /// The fragment of an accepted scatter point: size, shape and tone from its hash; the
    /// centre rolled downhill on the coarse height `h`.
    pub fn fragment(&self, sp: &ScatterPoint, h: &Coarse) -> Fragment {
        let id = sp.id;
        let v = self.variation * (2.0 * unit(id, SALT_SIZE) - 1.0);
        let size = (self.size * (1.0 + v)).max(0.15 * self.size);
        let shape = self.shape.unwrap_or(match fmix(id ^ SALT_TYPE) % 3 {
            0 => Shape::Boulder,
            1 => Shape::Block,
            _ => Shape::Slab,
        });
        let aspect = match shape {
            Shape::Slab => 0.5 + 0.5 * unit(id, SALT_ASPECT),
            _ => 0.65 + 0.35 * unit(id, SALT_ASPECT),
        };
        let start = DVec2::from(sp.pos_m());
        let pos = self.roll_from(start, h);
        Fragment {
            pos,
            z: h.at(pos),
            slope: h.gradient(pos),
            size,
            aspect,
            yaw: sp.yaw() as f64,
            shape,
            tone: unit(id, SALT_COLOUR) as f32,
            key: (sp.cell[0], sp.cell[1], sp.slot),
        }
    }

    /// Rolls a point downhill on `h` (steps of one coarse pixel) while the slope is steeper
    /// than the friction angle, for at most the roll distance.
    pub fn roll_from(&self, start: DVec2, h: &Coarse) -> DVec2 {
        let Some(step) = h.px() else {
            return start;
        };
        if self.roll <= 0.0 || step <= 0.0 {
            return start;
        }
        let steps = ((self.roll / step).ceil() as u32).min(MAX_ROLL_STEPS);
        let mut p = start;
        let mut left = self.roll;
        for _ in 0..steps {
            let g = h.gradient(p);
            let s = g.length();
            if s.is_nan() || s <= self.tan_friction || left <= 0.0 {
                break;
            }
            let d = step.min(left);
            p -= g / s * d;
            left -= d;
        }
        p
    }

    /// The stamp of a fragment; `ground` is the fine height at its centre.
    pub fn stamp(&self, f: &Fragment, ground: f32) -> Stamp {
        let (n, m, hf) = f.shape.exponents();
        let a = 0.5 * f.size;
        let height = (self.flatness * f.size * hf as f64) as f32;
        let (sn, cs) = fmath::sin_cos64(f.yaw);
        let tilt = {
            let s = f.slope.length();
            let lim = self.tan_friction.max(0.0) + 0.2;
            if s > lim {
                f.slope * (lim / s)
            } else {
                f.slope
            }
        };
        Stamp {
            centre: f.pos,
            cos: cs,
            sin: sn,
            a,
            b: a * f.aspect,
            height,
            base: ground - self.embed * height,
            tilt,
            n,
            m,
            key: f.key,
        }
    }

    /// The linear colour of a fragment.
    pub fn colour(&self, f: &Fragment) -> [f32; 4] {
        mix_colour(self.color_a, self.color_b, f.tone)
    }

    /// The point of a fragment.
    pub fn point(&self, f: &Fragment) -> Point {
        let mut p = Point::at([f.pos.x, f.pos.y]);
        p.z = f.z;
        p.scale = f.size as f32;
        p.yaw = (f.yaw * 180.0 / core::f64::consts::PI) as f32;
        p.class = f.shape.class();
        p.color = srgb8(self.colour(f));
        p
    }

    /// The fragments whose scatter candidate lies in box `b`.
    pub fn fragments(
        &self,
        b: MBox,
        h: &Coarse,
        d: &Coarse,
        cancel: &Cancel,
    ) -> Result<Vec<Fragment>, NodeError> {
        let cfg = self.scatter_cfg()?;
        let keep = |w: WPos| {
            let p = DVec2::new(w.x as f64, w.y as f64) / 4_294_967_296.0;
            self.keep(h, d, p)
        };
        let pts = scatter_box(&cfg, b, keep, cancel)?;
        cancel.check()?;
        let out = par::map_chunks(pts.len(), 4096, |r| {
            pts[r]
                .iter()
                .map(|sp| self.fragment(sp, h))
                .collect::<Vec<_>>()
        });
        Ok(out.concat())
    }

    /// The whole-world point set, or `None` (with the reason) when the world holds more than
    /// [`MAX_WORLD_CELLS`] scatter cells.
    pub fn world_points(
        &self,
        world: &WorldInfo,
        h: &Coarse,
        d: &Coarse,
        cancel: &Cancel,
    ) -> Result<Result<PointSet, String>, NodeError> {
        let b = MBox::around(&world.rect);
        let cells = b.cells(self.spacing);
        if cells > MAX_WORLD_CELLS {
            return Ok(Err(format!(
                "points: the world holds {cells:.0} scatter cells (at most {MAX_WORLD_CELLS:.0}); \
                 raise the spacing to get points"
            )));
        }
        let frags = self.fragments(b, h, d, cancel)?;
        Ok(Ok(frags.iter().map(|f| self.point(f)).collect()))
    }

    /// All outputs on `r` but the points: `(height, debris, debris_depth, color)`.
    pub fn render(
        &self,
        hf: &Field,
        r: &Region,
        h: &Coarse,
        d: &Coarse,
        cancel: &Cancel,
    ) -> Result<[Field; 4], NodeError> {
        let ground = crop(hf, r)?;
        let reach = self.max_reach();
        let grown = r.rect().grow(reach + self.roll + self.spacing);
        let b = MBox::around(&grown);
        if self.draws_average(r.px) || b.cells(self.spacing) > MAX_REQUEST_CELLS {
            return Ok(self.render_average(&ground, h, d));
        }
        let frags = self.fragments(b, h, d, cancel)?;
        let rect = r.rect().grow(reach);
        let mut stamps = Vec::new();
        let mut tones = Vec::new();
        for f in &frags {
            if !rect.contains(f.pos) {
                continue;
            }
            let z = terrane_core::ops::resample::sample_bilinear(hf, f.pos, 0);
            stamps.push(self.stamp(f, z));
            tones.push(self.colour(f));
        }
        let (top, win) = stamp_max(r, &stamps, cancel)?;
        let mut height = ground.clone();
        let mut debris = Field::new(FieldKind::Mask, *r);
        let mut depth = Field::new(FieldKind::Scalar, *r).with_unit(Unit::Metres);
        let mut color = Field::new(FieldKind::Color, *r);
        let w = r.w as usize;
        let g = ground.data();
        par::for_rows_mut_n(
            &mut [&mut height, &mut debris, &mut depth, &mut color],
            |rows, o| {
                for (j, y) in rows.enumerate() {
                    for x in 0..w {
                        let i = y as usize * w + x;
                        let k = j * w + x;
                        let t = top[i];
                        let dz = if t > g[i] { t - g[i] } else { 0.0 };
                        o[0][k] = g[i] + dz;
                        let cover = (dz / DEPTH_RAMP_M).min(1.0);
                        o[1][k] = cover;
                        o[2][k] = dz;
                        if dz > 0.0 && win[i] != NONE {
                            let c = tones[win[i] as usize];
                            o[3][4 * k..4 * k + 3].copy_from_slice(&c[..3]);
                            o[3][4 * k + 3] = cover;
                        }
                    }
                }
            },
        );
        Ok([height, debris, depth, color])
    }

    /// The expected average of sub-pixel fragments on the region of `ground`.
    pub fn render_average(&self, ground: &Field, h: &Coarse, d: &Coarse) -> [Field; 4] {
        let r = ground.region;
        let w = r.w as usize;
        let mean_size = self.size;
        let a = 0.5 * mean_size;
        let (aspect, hf) = match self.shape {
            Some(Shape::Slab) => (0.75, 0.35),
            Some(Shape::Block) => (0.82, 0.9),
            Some(Shape::Boulder) => (0.82, 1.0),
            None => (0.8, 0.75),
        };
        let area = core::f64::consts::PI * a * a * aspect;
        let vol = area * self.flatness * mean_size * hf * 0.6;
        let lam0 = DENSE_FILL / (self.spacing * self.spacing);
        let tone = mix_colour(self.color_a, self.color_b, 0.5);
        let embed = 1.0 - self.embed as f64;
        let mut height = ground.clone();
        let mut debris = Field::new(FieldKind::Mask, r);
        let mut depth = Field::new(FieldKind::Scalar, r).with_unit(Unit::Metres);
        let mut color = Field::new(FieldKind::Color, r);
        let g = ground.data();
        par::for_rows_mut_n(
            &mut [&mut height, &mut debris, &mut depth, &mut color],
            |rows, o| {
                for (j, y) in rows.enumerate() {
                    for x in 0..w {
                        let k = j * w + x;
                        let lam = lam0 * self.keep(h, d, centre(&r, x, y as usize)) as f64;
                        let cover = 1.0 - fmath::exp64(-lam * area);
                        let dz = (lam * vol * embed) as f32;
                        o[0][k] = g[y as usize * w + x] + dz;
                        o[1][k] = cover as f32;
                        o[2][k] = dz;
                        o[3][4 * k..4 * k + 3].copy_from_slice(&tone[..3]);
                        o[3][4 * k + 3] = cover as f32;
                    }
                }
            },
        );
        [height, debris, depth, color]
    }

    /// Evaluates every output of the node.
    pub fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let cancel = Cancel::of(ctx);
        let hf = input(ctx, "height")?.clone();
        let hc = ctx
            .coarse("height")
            .ok_or_else(|| NodeError::MissingInput("height (context)".into()))?
            .clone();
        let dc = ctx.coarse("density").cloned();
        let h = Coarse::new(Some(&hc), 0.0);
        let d = Coarse::new(dc.as_ref(), 1.0);
        let [height, debris, depth, color] = self.render(&hf, &r, &h, &d, &cancel)?;
        ctx.cancelled()?;
        let points = self.world_points(ctx.world(), &h, &d, &cancel)?;
        let mut masks = masks_on(ctx, "masks", &r)?;
        merge_into(&mut masks, "debris", debris.clone())?;
        merge_into(&mut masks, "debris_depth", depth.clone())?;
        match points {
            Ok(p) => {
                ctx.stat("points", p.len() as f64);
                ctx.set("points", p);
            }
            Err(msg) => {
                ctx.warn(msg);
                ctx.set("points", PointSet::default());
            }
        }
        ctx.set("height", height);
        ctx.set("debris", debris);
        ctx.set("debris_depth", depth);
        ctx.set("color", color);
        ctx.set("masks", masks);
        Ok(())
    }
}

fn halo(op: Result<FragmentOp, NodeError>, px: f64, input: &str) -> f64 {
    match (op, input) {
        (Ok(op), "height") => op.halo_m(px),
        _ => 0.0,
    }
}

fn conformance() -> ConformanceCfg {
    ConformanceCfg {
        // fragments are detail: no coherence test (the node is `detail`)
        coherence_rms: None,
        ..ConformanceCfg::for_locality(Locality::Halo)
    }
}

/// The Fragment Scatter node.
pub struct FragmentScatter;

impl Node for FragmentScatter {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        halo(FragmentOp::new(p, 0), px, input)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        FragmentOp::new(ctx.p(), ctx.world().seed)?.eval(ctx)
    }

    fn conformance(&self) -> ConformanceCfg {
        conformance()
    }
}

/// The Rock Scatter node.
pub struct RockScatter;

impl Node for RockScatter {
    fn spec(&self) -> &'static NodeSpec {
        &ROCK_SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        halo(FragmentOp::rock(p, 0), px, input)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        FragmentOp::rock(ctx.p(), ctx.world().seed)?.eval(ctx)
    }

    fn conformance(&self) -> ConformanceCfg {
        conformance()
    }
}
