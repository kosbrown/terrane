//! Coastline Shaper (`water.coastline_shaper`, HL3, M3): carves a beach or a cliff profile at
//! the shore, or smooths the ground in a band at the waterline. Halo locality.
//!
//! Water is the wired water mask (values of 0.5 and more), else the ground below the world sea
//! level. The banded signed distance to the waterline (`ops::distance::signed_edt_banded`, the
//! shore distance of Water Bodies) gives every pixel its seaward distance `y` or its landward
//! distance `x` in metres, so the shape is the same at every resolution and in every tile.
//!
//! **Shore profile** (the default) replaces the ground near the waterline by a target profile
//! measured from the world sea level `z0`:
//!
//! - *Shoreface* (`0 <= y <= W`): the equilibrium beach profile of Dean (1977), depth
//!   `h = A y^(2/3)` (Dean, R. G. 1977, "Equilibrium beach profiles: U.S. Atlantic and Gulf
//!   coasts", Ocean Engineering Report 12, University of Delaware). The scale `A` (m^(1/3))
//!   comes from the shore slope `s`, the mean slope over the shoreface width:
//!   `A W^(2/3) / W = s`, so `A = s W^(1/3)`.
//! - *Shelf* (`W < y <= W + shelf width + smoothing band`): the target goes on down with the
//!   shelf slope from the shoreface's foot, and the bed blends from it back into the original
//!   sea bed (weight falling by a smoothstep from 1 at the shoreface's foot to 0 at the end), so
//!   shallower and deeper sea beds both join without a step.
//! - *Berm* (`0 <= x <= B`): the dry beach rises linearly to the berm height.
//! - *Scarp* (`B < x <= B + scarp width`): a smoothstep rise of the scarp height. Beyond it the
//!   target goes on rising at the scarp's mean slope. The scarp only cuts: land higher than it
//!   (a cliff) is cut back to the scarp and then rises to its own height, so a cliff keeps its
//!   height and is set back behind the beach, as in the shore retreat of Bruun (1954, "Coast
//!   erosion and the development of beach profiles", Beach Erosion Board Technical Memorandum
//!   44): the profile keeps its shape and moves landward. Land lower than the berm behind it is
//!   not built up; the berm slopes down to it over the smoothing band.
//!
//! On land the profile fades into the ground `g` over the smoothing band:
//! `out = lerp(g, lerp(min(g, T), max(min(g, T), min(T, berm height)), fill), cut)`, with `fill`
//! falling over the band past the berm and `cut` over the band past the scarp. Inside the
//! shoreface and the berm the result is the profile exactly, and the scarp's top is exact
//! wherever the land is higher.
//!
//! An optional **exposure** mask (Coastal Fetch, HR5) widens the shoreface and the berm on open
//! coast: both widths are multiplied by `1 + exposure widening * exposure`. The depth law `A`
//! stays the same, so a wider shoreface reaches deeper.
//!
//! **Smooth shore** blurs the ground (Gaussian, sigma = half the smoothing band) and blends the
//! blur in only near the waterline: weight 1 at the waterline, falling to 0 at the band's edge.
//!
//! Outputs: `height`; `shoreline`, a soft line along the waterline (half the smoothing band on
//! each side); `beach`, the sand of the profile (1 on the berm, fading over the scarp and over
//! the shoreface) or, in Smooth shore, the weight of the smoothing.
//!
//! The reach (the widest profile and its smoothing band) is capped at [`MAX_REACH_PX`] pixels so
//! the halo holds; on finer grids all widths shrink in proportion (the depth law stays).

use crate::common::{height_on, input, mask_on, metres, number, par_pixels};
use terrane_core::ctx::{EvalCtx, NO_SEA_NOTICE};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::{blur, distance, fmath};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Largest reach of the profile (its widest side plus the smoothing band) in pixels. The halo
/// pays for it; wider profiles in metres shrink on fine grids (plan: "the width is capped so
/// the halo holds").
pub const MAX_REACH_PX: u32 = 256;
/// A water mask value at or above this is water.
pub const WATER_THRESHOLD: f32 = 0.5;
/// Exponent of the equilibrium beach profile `h = A y^(2/3)` (Dean 1977).
pub const DEAN_EXPONENT: f64 = 2.0 / 3.0;
/// Gaussian sigma of Smooth shore as a share of the smoothing band: the blur reaches three
/// sigma, about one and a half bands, so the band's edge sees a smooth field.
pub const SMOOTH_SIGMA_PER_BAND: f64 = 0.5;
/// Half-width of the `shoreline` mask as a share of the smoothing band.
pub const SHORELINE_PER_BAND: f64 = 0.5;
/// Offsets (in pixels) of the samples across a pixel along the shore normal. The signed
/// distance grows by one metre per metre across the shore, so the mean of the profile at these
/// offsets is the box filter of the profile over the pixel (its area average on a straight
/// shore). Without it the masks, whose edges are often narrower than a pixel, would change
/// with the resolution (plan 2.3, rule 4).
pub const PIXEL_SAMPLES: [f64; 4] = [-0.375, -0.125, 0.125, 0.375];

/// Rule 4 bound of Coastline Shaper (RMS of the range, `size / 2` against `size` box-filtered,
/// through `check_pack`). The shore is where a pixel turns from land to water, so it moves by
/// up to half a pixel when the resolution halves, and every output is a function of the
/// distance to it; on the harness's terrain (shores everywhere, 32 and 64 m pixels) the default
/// berm (40 m), scarp (20 m) and shoreline (30 m each side) are about one pixel wide, so these
/// edges set the RMS even with the pixel average of [`PIXEL_SAMPLES`]. Measured (quick tier):
/// height 0.022, beach 0.054, shoreline 0.097 (before the pixel average: beach 0.101), so the
/// bound is 0.12, as for thresholded masks (Mask Morphology 0.05, Coastal Fetch 0.15).
pub const COASTLINE_COHERENCE_RMS: f32 = 0.12;

/// Mode ids and labels (labels: docs/names.md, "Coastline Shaper modes").
static MODES: &[(&str, &str)] = &[("profile", "Shore profile"), ("smooth", "Smooth shore")];

const fn mode_is(id: &'static str) -> Cond {
    Cond::Is {
        param: "mode",
        value: CondValue::Enum(id),
    }
}

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: MODES,
            default: "profile",
        },
    )
    .ui(UiHint::Dropdown)
    .help("Shore profile: carves a beach (or sets a cliff back) at the waterline, with a sloping sea bed and a shelf beyond it. Smooth shore: only smooths the ground in a band along the waterline."),
    number("shore_slope", "Shore slope", (0.001, 0.5), (0.005, 0.1), 0.02)
        .visible_when(mode_is("profile"))
        .help("Mean slope of the sea bed across the shoreface (rise over run). The bed follows the equilibrium beach profile: steep at the waterline, flatter further out. 0.02 is a sandy beach; steeper values give shingle."),
    metres("shoreface_width", "Shoreface width", (0.0, 20_000.0), (50.0, 1000.0), 300.0)
        .visible_when(mode_is("profile"))
        .help("Width of the shaped sea bed from the waterline out, in metres. Its depth at the outer edge is the shore slope times this width."),
    number("shelf_slope", "Shelf slope", (0.0, 1.0), (0.0, 0.05), 0.005)
        .visible_when(mode_is("profile"))
        .help("Slope of the sea bed beyond the shoreface. Over the shelf width the bed blends from this slope back into the original sea bed."),
    metres("shelf_width", "Shelf width", (0.0, 50_000.0), (0.0, 3000.0), 600.0)
        .visible_when(mode_is("profile"))
        .help("How far beyond the shoreface the bed blends from the shelf slope back into the original sea bed, in metres (plus the smoothing band)."),
    metres("berm_width", "Berm width", (0.0, 5000.0), (0.0, 200.0), 40.0)
        .visible_when(mode_is("profile"))
        .help("Width of the dry beach on land, from the waterline to the foot of the scarp, in metres."),
    metres("berm_height", "Berm height", (0.0, 100.0), (0.0, 5.0), 1.5)
        .visible_when(mode_is("profile"))
        .help("Height of the dry beach's back edge above sea level, in metres."),
    metres("scarp_height", "Scarp height", (0.0, 500.0), (0.0, 20.0), 4.0)
        .visible_when(mode_is("profile"))
        .help("Height of the step behind the beach, in metres. Higher land behind it (a cliff) is set back behind the beach and keeps its height."),
    metres("scarp_width", "Scarp width", (0.0, 5000.0), (0.0, 100.0), 20.0)
        .visible_when(mode_is("profile"))
        .help("Horizontal width of the scarp, in metres. Small values give a sharp step; beyond the scarp the ground keeps rising at the scarp's slope until it meets the land."),
    metres("smoothing_band", "Smoothing band", (0.0, 5000.0), (0.0, 300.0), 60.0)
        .help("Shore profile: the width over which the profile fades into the original ground at its edges, in metres. Smooth shore: the ground is smoothed this far from the waterline."),
    number("exposure_widening", "Exposure widening", (0.0, 4.0), (0.0, 2.0), 1.0)
        .visible_when(mode_is("profile"))
        .help("With an exposure map wired: the shoreface and the berm are this much wider on fully exposed coast (1 doubles them). Without the map it has no effect."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Shapes the coast where land meets water. Shore profile carves a beach: a sea bed that \
           deepens like a natural sandy shore and a shelf beyond it, a dry beach, and a scarp \
           behind it; a cliff is set back behind the beach and keeps its height. Smooth shore \
           only smooths the ground near the waterline. Water is the wired water mask, else the \
           ground below sea level. An exposure map (Coastal Fetch) widens beaches on open coast.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("water", "Water", PortKind::Mask).optional(),
        InputSpec::new("exposure", "Exposure", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("shoreline", "Shoreline", PortKind::Mask),
        OutputSpec::new("beach", "Beach", PortKind::Mask),
    ],
    locality: Locality::Halo,
    primary: Some(("height", "height")),
    // Measured (release test build, 1024 px of 16 m, default reach 1260 m, one thread):
    // Shore profile 224 ns/px, Smooth shore 149 ns/px; the signed distance over the halo and
    // the four samples per pixel dominate.
    cost: NodeCost {
        ns_per_px: 250.0,
        mem_layers: 5,
    },
    ..NodeSpec::new("water.coastline_shaper", "Coastline Shaper", "water")
};

/// What the node does at the shore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Carve the beach or cliff profile.
    Profile,
    /// Smooth the ground in a band at the waterline.
    Smooth,
}

/// The shore profile in metres, before the reach cap and the exposure widening.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    /// Dean's scale `A` in m^(1/3).
    pub dean_a: f64,
    pub shoreface_width_m: f64,
    pub shelf_slope: f64,
    pub shelf_width_m: f64,
    pub berm_width_m: f64,
    pub berm_height_m: f64,
    pub scarp_height_m: f64,
    pub scarp_width_m: f64,
    pub smoothing_band_m: f64,
    pub exposure_widening: f64,
}

/// The settings of one evaluation, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    pub profile: Profile,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let mode = match p.choice("mode")? {
            "profile" => Mode::Profile,
            "smooth" => Mode::Smooth,
            other => {
                return Err(NodeError::bad_param(
                    "mode",
                    format!("Coastline Shaper: unknown mode `{other}`"),
                ));
            }
        };
        let shore_slope = non_negative(p, "shore_slope")?;
        let shoreface_width_m = non_negative(p, "shoreface_width")?;
        let profile = Profile {
            dean_a: shore_slope * fmath::powf64(shoreface_width_m, 1.0 / 3.0),
            shoreface_width_m,
            shelf_slope: non_negative(p, "shelf_slope")?,
            shelf_width_m: non_negative(p, "shelf_width")?,
            berm_width_m: non_negative(p, "berm_width")?,
            berm_height_m: non_negative(p, "berm_height")?,
            scarp_height_m: non_negative(p, "scarp_height")?,
            scarp_width_m: non_negative(p, "scarp_width")?,
            smoothing_band_m: non_negative(p, "smoothing_band")?,
            exposure_widening: non_negative(p, "exposure_widening")?,
        };
        Ok(Settings { mode, profile })
    }

    /// The reach in metres before the cap: how far from the waterline the node changes the
    /// ground (the widest side at full exposure, plus the smoothing band).
    pub fn reach_m(&self) -> f64 {
        let p = &self.profile;
        match self.mode {
            Mode::Smooth => p.smoothing_band_m,
            Mode::Profile => {
                let widen = 1.0 + p.exposure_widening;
                let sea = p.shoreface_width_m * widen + p.shelf_width_m;
                let land = p.berm_width_m * widen + p.scarp_width_m;
                sea.max(land) + p.smoothing_band_m
            }
        }
    }

    /// The factor (at most 1) that brings the reach within [`MAX_REACH_PX`] pixels of `px`.
    pub fn width_scale(&self, px: f64) -> f64 {
        let cap = f64::from(MAX_REACH_PX) * px;
        let reach = self.reach_m();
        if reach > cap { cap / reach } else { 1.0 }
    }

    /// The profile at pixel size `px`: every width scaled by [`Settings::width_scale`]. The
    /// depth law `A` is kept.
    pub fn scaled_profile(&self, px: f64) -> Profile {
        let k = self.width_scale(px);
        let p = self.profile;
        Profile {
            shoreface_width_m: p.shoreface_width_m * k,
            shelf_width_m: p.shelf_width_m * k,
            berm_width_m: p.berm_width_m * k,
            scarp_width_m: p.scarp_width_m * k,
            smoothing_band_m: p.smoothing_band_m * k,
            ..p
        }
    }

    /// The distance band of the signed distance (metres): the capped reach plus one pixel, so a
    /// capped distance is never mistaken for one within reach.
    pub fn band_m(&self, px: f64) -> f64 {
        self.reach_m() * self.width_scale(px) + px
    }

    /// Smooth shore's Gaussian sigma (metres) at pixel size `px`.
    pub fn smooth_sigma_m(&self, px: f64) -> f64 {
        self.scaled_profile(px).smoothing_band_m * SMOOTH_SIGMA_PER_BAND
    }

    /// The halo in pixels: the signed distance's band (plus the pixel the signed transform
    /// adds) and, in Smooth shore, the blur's reach.
    pub fn halo_px(&self, px: f64) -> u32 {
        let distance_halo = distance::halo_px(self.band_m(px), px) + 1;
        match self.mode {
            Mode::Profile => distance_halo,
            Mode::Smooth => distance_halo.max(blur::halo_px(self.smooth_sigma_m(px), px)),
        }
    }
}

/// A parameter that must be finite and 0 or more.
fn non_negative(p: &Params, id: &str) -> Result<f64, NodeError> {
    let v = p.float(id)?;
    if v.is_finite() && v >= 0.0 {
        Ok(v)
    } else {
        Err(NodeError::bad_param(
            id,
            format!("Coastline Shaper: `{id}` must be 0 or more, got {v}"),
        ))
    }
}

/// The result at one pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShorePixel {
    pub height: f32,
    pub beach: f32,
}

impl Profile {
    /// The shoreface and berm widths at `exposure` (0..1).
    fn widths(&self, exposure: f64) -> (f64, f64) {
        let widen = 1.0 + self.exposure_widening * exposure;
        (self.shoreface_width_m * widen, self.berm_width_m * widen)
    }

    /// The target height relative to sea level at signed distance `d` (metres, positive on
    /// land, negative in water) with the shoreface `face_w` and berm `berm_w` wide.
    pub fn target(&self, d: f64, face_w: f64, berm_w: f64) -> f64 {
        if d < 0.0 {
            self.sea_target(-d, face_w)
        } else {
            self.land_target(d, berm_w)
        }
    }

    /// Seaward: Dean's profile out to the shoreface width, then the shelf slope.
    fn sea_target(&self, y: f64, face_w: f64) -> f64 {
        if y <= face_w {
            return -self.dean_a * fmath::powf64(y, DEAN_EXPONENT);
        }
        let foot = self.dean_a * fmath::powf64(face_w, DEAN_EXPONENT);
        -(foot + self.shelf_slope * (y - face_w))
    }

    /// Landward: the berm, the scarp, and beyond it a rise at the scarp's mean slope.
    fn land_target(&self, x: f64, berm_w: f64) -> f64 {
        let berm = self.berm_height_m * ramp(x, berm_w);
        let into_scarp = x - berm_w;
        if into_scarp <= 0.0 {
            return berm;
        }
        let (h, w) = (self.scarp_height_m, self.scarp_width_m);
        let t = ramp(into_scarp, w);
        let scarp = h * t * t * (3.0 - 2.0 * t);
        let beyond = into_scarp - w;
        if beyond <= 0.0 || w <= 0.0 {
            return berm + scarp;
        }
        berm + scarp + h / w * beyond
    }

    /// The shaped height and the beach weight at signed distance `d` for ground `ground` (both
    /// relative to sea level).
    pub fn shape(&self, d: f64, ground: f64, exposure: f64) -> ShorePixel {
        let (face_w, berm_w) = self.widths(exposure);
        let (height, beach) = if d < 0.0 {
            self.shape_sea(-d, ground, face_w)
        } else {
            self.shape_land(d, ground, berm_w)
        };
        ShorePixel {
            height: height as f32,
            beach: beach as f32,
        }
    }

    /// Seaward at distance `y`: the shoreface replaces the ground; beyond it the bed blends
    /// from the shelf line back into the ground over the shelf width and the smoothing band.
    fn shape_sea(&self, y: f64, ground: f64, face_w: f64) -> (f64, f64) {
        let target = self.sea_target(y, face_w);
        let weight = fall(y - face_w, self.shelf_width_m + self.smoothing_band_m);
        (ground + (target - ground) * weight, fall(y, face_w))
    }

    /// Landward at distance `x`: the berm replaces the ground; the scarp and the rise beyond it
    /// only cut (a cliff is set back, low land behind the berm is not built up), and the
    /// berm's level fades into lower land over the smoothing band.
    fn shape_land(&self, x: f64, ground: f64, berm_w: f64) -> (f64, f64) {
        let target = self.land_target(x, berm_w);
        let band = self.smoothing_band_m;
        let cut_ground = ground.min(target);
        // On the berm the target itself; behind it the berm's top.
        let berm_level = cut_ground.max(target.min(self.berm_height_m));
        let fill = fall(x - berm_w, band);
        let filled = cut_ground + (berm_level - cut_ground) * fill;
        let cut = fall(x - berm_w - self.scarp_width_m, band);
        let beach = fall(x - berm_w, self.scarp_width_m);
        (ground + (filled - ground) * cut, beach)
    }

    /// [`Profile::shape`] averaged across a pixel of size `px` centred at signed distance `d`
    /// (see [`PIXEL_SAMPLES`]).
    pub fn shape_pixel(&self, d: f64, px: f64, ground: f64, exposure: f64) -> ShorePixel {
        let (mut height, mut beach) = (0.0, 0.0);
        for o in PIXEL_SAMPLES {
            let p = self.shape(d + o * px, ground, exposure);
            height += f64::from(p.height);
            beach += f64::from(p.beach);
        }
        let n = PIXEL_SAMPLES.len() as f64;
        ShorePixel {
            height: (height / n) as f32,
            beach: (beach / n) as f32,
        }
    }
}

/// The mean of `f` at the [`PIXEL_SAMPLES`] around signed distance `d` (pixel size `px`).
fn across_pixel(d: f64, px: f64, f: impl Fn(f64) -> f64) -> f64 {
    let sum: f64 = PIXEL_SAMPLES.iter().map(|o| f(d + o * px)).sum();
    sum / PIXEL_SAMPLES.len() as f64
}

/// `clamp(t / width, 0, 1)`; a step at 0 when `width` is 0.
fn ramp(t: f64, width: f64) -> f64 {
    if width > 0.0 {
        (t / width).clamp(0.0, 1.0)
    } else if t > 0.0 {
        1.0
    } else {
        0.0
    }
}

/// 1 up to 0, falling smoothly (smoothstep) to 0 at `width`; a step at 0 when `width` is 0.
fn fall(t: f64, width: f64) -> f64 {
    let s = ramp(t, width);
    1.0 - s * s * (3.0 - 2.0 * s)
}

/// The Coastline Shaper node.
pub struct CoastlineShaper;

impl Node for CoastlineShaper {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            coherence_rms: Some(COASTLINE_COHERENCE_RMS),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        if input == "exposure" {
            return 0.0;
        }
        Settings::from_params(p)
            .map(|s| f64::from(s.halo_px(px)) * px)
            .unwrap_or(0.0)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let out = ctx.region();
        let settings = Settings::from_params(ctx.p())?;
        let sea_level = ctx.world().sea_level;
        let work = out.expand_px(settings.halo_px(out.px));
        let ground = height_on(input(ctx, "height")?, work);
        if ctx.field("water").is_none() && ctx.has_no_sea(&ground) {
            ctx.warn(NO_SEA_NOTICE.into());
        }
        let water = water_mask(&ground, ctx.field("water"), sea_level, work)?;
        let shore =
            distance::signed_edt_banded(&water, out, WATER_THRESHOLD, settings.band_m(out.px))?;
        ctx.cancelled()?;
        let exposure = mask_on(ctx.field("exposure"), out, 0.0);
        let shore_in = ShoreInputs {
            ground: &ground,
            work,
            shore: shore.data(),
            exposure: exposure.as_deref(),
            sea_level,
            offset: offset_in(work, out)?,
        };
        let cancel = ctx.cancel_handle();
        let shaped = match settings.mode {
            Mode::Profile => shape_profile(&settings, &shore_in, out, cancel.as_deref())?,
            Mode::Smooth => smooth_shore(&settings, &shore_in, out, cancel.as_deref())?,
        };
        ctx.cancelled()?;
        let shoreline = shoreline_mask(&settings, shore.data(), out)?;
        ctx.set("height", shaped.height);
        ctx.set("shoreline", shoreline);
        ctx.set("beach", shaped.beach);
        Ok(())
    }
}

/// The inputs of the per-pixel step.
struct ShoreInputs<'a> {
    /// Finite ground heights on `work`.
    ground: &'a [f32],
    work: Region,
    /// Signed distance to the waterline on the output region (metres, negative in water).
    shore: &'a [f32],
    /// Exposure on the output region, if wired.
    exposure: Option<&'a [f32]>,
    sea_level: f32,
    /// Offset of the output region inside `work` in pixels.
    offset: [usize; 2],
}

impl ShoreInputs<'_> {
    /// The ground at output pixel (`x`, `y`).
    fn ground_at(&self, x: usize, y: usize) -> f32 {
        let [ox, oy] = self.offset;
        self.ground[(y + oy) * self.work.w as usize + x + ox]
    }
}

/// Offset of `out` inside `work`, or a contract error.
fn offset_in(work: Region, out: Region) -> Result<[usize; 2], NodeError> {
    let [x, y] = work.offset_of(&out).ok_or_else(|| {
        NodeError::Contract(format!(
            "water.coastline_shaper: {out:?} is not inside {work:?}"
        ))
    })?;
    Ok([x as usize, y as usize])
}

/// The height and beach outputs.
struct Shaped {
    height: Field,
    beach: Field,
}

/// 1 for water (`water >= 0.5` when wired, else ground below `sea_level`), 0 for land, on
/// `work`.
pub fn water_mask(
    ground: &[f32],
    water: Option<&Field>,
    sea_level: f32,
    work: Region,
) -> Result<Field, NodeError> {
    let values: Vec<f32> = match mask_on(water, work, 0.0) {
        Some(m) => m
            .into_iter()
            .map(|v| if v >= WATER_THRESHOLD { 1.0 } else { 0.0 })
            .collect(),
        None => ground
            .iter()
            .map(|&g| if g < sea_level { 1.0 } else { 0.0 })
            .collect(),
    };
    Field::from_vec(FieldKind::Mask, work, 1, &values)
}

/// Shore profile on `out`.
fn shape_profile(
    settings: &Settings,
    inputs: &ShoreInputs,
    out: Region,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Shaped, NodeError> {
    let profile = settings.scaled_profile(out.px);
    let w = out.w as usize;
    let z0 = f64::from(inputs.sea_level);
    let pixels = par_pixels(out, cancel, "water.coastline_shaper", |x, y| {
        let i = y * w + x;
        let exposure = inputs.exposure.map_or(0.0, |e| f64::from(e[i]));
        let ground = f64::from(inputs.ground_at(x, y)) - z0;
        let p = profile.shape_pixel(f64::from(inputs.shore[i]), out.px, ground, exposure);
        ShorePixel {
            height: (f64::from(p.height) + z0) as f32,
            beach: p.beach,
        }
    })?;
    shaped_fields(out, &pixels)
}

/// Smooth shore on `out`: the Gaussian blur blended in near the waterline.
fn smooth_shore(
    settings: &Settings,
    inputs: &ShoreInputs,
    out: Region,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<Shaped, NodeError> {
    let sigma = settings.smooth_sigma_m(out.px);
    let band = settings.scaled_profile(out.px).smoothing_band_m;
    let ground = Field::from_vec(FieldKind::Height, inputs.work, 1, inputs.ground)?;
    let blurred = if sigma > 0.0 {
        blur::gaussian(&ground, out, sigma)?
    } else {
        ground.crop(&out)?
    };
    let smooth = blurred.data();
    let w = out.w as usize;
    let pixels = par_pixels(out, cancel, "water.coastline_shaper", |x, y| {
        let i = y * w + x;
        let d = f64::from(inputs.shore[i]);
        let weight = across_pixel(d, out.px, |d| fall(d.abs(), band)) as f32;
        let ground = inputs.ground_at(x, y);
        ShorePixel {
            height: ground + (smooth[i] - ground) * weight,
            beach: weight,
        }
    })?;
    shaped_fields(out, &pixels)
}

/// The height and beach fields from per-pixel results.
fn shaped_fields(out: Region, pixels: &[ShorePixel]) -> Result<Shaped, NodeError> {
    let height: Vec<f32> = pixels.iter().map(|p| p.height).collect();
    let beach: Vec<f32> = pixels.iter().map(|p| p.beach).collect();
    Ok(Shaped {
        height: Field::from_vec(FieldKind::Height, out, 1, &height)?.with_unit(Unit::Metres),
        beach: Field::from_vec(FieldKind::Mask, out, 1, &beach)?,
    })
}

/// The shoreline mask: 1 at the waterline, falling to 0 at [`SHORELINE_PER_BAND`] of the
/// smoothing band on either side.
fn shoreline_mask(settings: &Settings, shore: &[f32], out: Region) -> Result<Field, NodeError> {
    let half_width = settings.scaled_profile(out.px).smoothing_band_m * SHORELINE_PER_BAND;
    let values: Vec<f32> = shore
        .iter()
        .map(|&d| across_pixel(f64::from(d), out.px, |d| fall(d.abs(), half_width)) as f32)
        .collect();
    Field::from_vec(FieldKind::Mask, out, 1, &values)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;

    fn params(set: &[(&str, ParamValue)]) -> Params {
        let mut p = Params::defaults(PARAMS);
        for (k, v) in set {
            p = p.with(*k, v.clone());
        }
        p
    }

    fn settings(set: &[(&str, ParamValue)]) -> Settings {
        Settings::from_params(&params(set)).unwrap()
    }

    /// Runs the node on `out` over a terrain given in world metres.
    fn run(p: &Params, out: Region, terrain: impl Fn(f64, f64) -> f64) -> MemBackend {
        let s = Settings::from_params(p).unwrap();
        let work = out.expand_px(s.halo_px(out.px));
        let h = Field::from_fn(FieldKind::Height, work, |x, y, _| {
            let c = work.pixel_center(x as i64, y as i64);
            terrain(c.x, c.y) as f32
        });
        let mut b = MemBackend::new(&SPEC, out)
            .with_params(p)
            .unwrap()
            .input("height", h);
        b.run(&CoastlineShaper).unwrap();
        b
    }

    fn output(b: &MemBackend, id: &str) -> Field {
        (**b.output_field(id).unwrap()).clone()
    }

    #[test]
    fn dean_scale_gives_the_mean_shore_slope() {
        let s = settings(&[]);
        let p = s.profile;
        let depth = p.dean_a * fmath::powf64(p.shoreface_width_m, DEAN_EXPONENT);
        assert!((depth / p.shoreface_width_m - 0.02).abs() < 1e-12);
    }

    #[test]
    fn target_is_continuous_at_every_joint() {
        let p = settings(&[]).profile;
        let (face, berm) = p.widths(0.0);
        let eps = 1e-9;
        for d in [0.0, -face, berm, berm + p.scarp_width_m] {
            let a = p.target(d - eps, face, berm);
            let b = p.target(d + eps, face, berm);
            assert!((a - b).abs() < 1e-6, "jump at {d}: {a} {b}");
        }
    }

    #[test]
    fn exposure_widens_the_shoreface_and_the_berm() {
        let p = settings(&[]).profile;
        let open = p.shape(-400.0, -50.0, 1.0).height;
        let sheltered = p.shape(-400.0, -50.0, 0.0).height;
        // 400 m out lies on the shoreface only when it is widened to 600 m.
        let dean = -p.dean_a * fmath::powf64(400.0, DEAN_EXPONENT);
        assert!((f64::from(open) - dean).abs() < 1e-3);
        assert!(sheltered != open);
        assert_eq!(p.shape(50.0, 20.0, 1.0).beach, 1.0);
        assert!(p.shape(50.0, 20.0, 0.0).beach < 1.0);
    }

    #[test]
    fn reach_is_capped_to_hold_the_halo() {
        let s = settings(&[("shelf_width", ParamValue::Float(40_000.0))]);
        assert!(s.width_scale(16.0) < 1.0);
        assert!(s.band_m(16.0) <= f64::from(MAX_REACH_PX) * 16.0 + 16.0 + 1e-9);
        assert!(s.halo_px(16.0) <= MAX_REACH_PX + 2);
        assert_eq!(settings(&[]).width_scale(16.0), 1.0);
    }

    #[test]
    fn a_straight_coast_follows_dean_within_one_percent() {
        // Land east of x = 4000 m (ramp 0.05), sea west of it, 8 m pixels.
        let out = Region::on_grid(8.0, 400, 0, 120, 4);
        let b = run(&params(&[]), out, |x, _| 0.05 * (x - 4000.0));
        let h = output(&b, "height");
        let a = settings(&[]).profile.dean_a;
        let mut checked = 0;
        for x in 0..out.w {
            let cx = out.pixel_center(i64::from(x), 0).x;
            let y = 4000.0 - cx;
            // From two pixels out (the pixel average of the curved profile differs from its
            // centre value by about 0.5 % there) to the shoreface's edge.
            if !(16.0..=300.0).contains(&y) {
                continue;
            }
            let dean = a * fmath::powf64(y, DEAN_EXPONENT);
            let depth = -f64::from(h.get(x, 0, 0).unwrap());
            assert!(
                (depth - dean).abs() <= 0.01 * dean,
                "y {y}: {depth} vs {dean}"
            );
            checked += 1;
        }
        assert!(checked >= 30);
    }

    #[test]
    fn a_cliff_keeps_its_scarp_height_and_its_own_height() {
        // A 40 m plateau rising straight from the sea at x = 4000 m; 8 m pixels, so the
        // default profile (reach 1260 m) is not capped.
        let out = Region::on_grid(8.0, 450, 0, 100, 2);
        let b = run(
            &params(&[]),
            out,
            |x, _| if x < 4000.0 { -10.0 } else { 40.0 },
        );
        let h = output(&b, "height");
        let s = settings(&[]).profile;
        let at = |wx: f64| {
            let px = ((wx - out.rect().min.x) / out.px).floor() as u32;
            f64::from(h.get(px, 0, 0).unwrap())
        };
        // On the berm (36 m in), then the top of the scarp (60 m in): berm height + scarp
        // height.
        let berm = s.berm_height_m * 36.0 / s.berm_width_m;
        assert!((at(4036.0) - berm).abs() < 1e-3, "{}", at(4036.0));
        // The pixel average spans +-3 m, where the slope changes from flat to 0.2.
        let top = at(4000.0 + s.berm_width_m + s.scarp_width_m);
        assert!(
            (top - (s.berm_height_m + s.scarp_height_m)).abs() < 0.25,
            "{top}"
        );
        let exact = s.shape(s.berm_width_m + s.scarp_width_m, 40.0, 0.0).height;
        assert_eq!(f64::from(exact), s.berm_height_m + s.scarp_height_m);
        // Behind the beach the cliff rises back to its full height.
        assert_eq!(at(4000.0 + 300.0), 40.0);
        let mut last = f64::MIN;
        for x in 0..out.w {
            let v = f64::from(h.get(x, 0, 0).unwrap());
            if out.pixel_center(i64::from(x), 0).x > 4000.0 {
                assert!(v >= last - 1e-4, "not rising at {x}");
            }
            last = v;
        }
    }

    #[test]
    fn low_land_behind_the_berm_is_not_built_up() {
        let p = settings(&[]).profile;
        let behind = p.berm_width_m + p.scarp_width_m;
        let near = f64::from(p.shape(behind, 0.5, 0.0).height);
        assert!((0.5..=p.berm_height_m).contains(&near), "{near}");
        let far = behind + p.smoothing_band_m;
        assert_eq!(f64::from(p.shape(far, 0.5, 0.0).height), 0.5);
    }

    #[test]
    fn smooth_shore_changes_only_the_band_at_the_waterline() {
        let p = params(&[
            ("mode", ParamValue::Enum("smooth".into())),
            ("smoothing_band", ParamValue::Float(40.0)),
        ]);
        let out = Region::on_grid(4.0, 900, 0, 200, 8);
        // Rough ground crossing sea level at x = 4000 m.
        let terrain =
            |x: f64, y: f64| 0.01 * (x - 4000.0) + 0.4 * fmath::sin_cos64(x * 0.7 + y * 1.3).0;
        let b = run(&p, out, terrain);
        let h = output(&b, "height");
        let mut smoothed = 0;
        for x in 0..out.w {
            let c = out.pixel_center(i64::from(x), 3);
            let g = terrain(c.x, c.y) as f32;
            let v = h.get(x, 3, 0).unwrap();
            // The waterline lies within 40 m of x = 4000 m; the band reaches 40 m beyond it.
            if (c.x - 4000.0).abs() > 90.0 {
                assert_eq!(v, g, "changed far from the shore at {}", c.x);
            } else if v != g {
                smoothed += 1;
            }
        }
        assert!(smoothed > 5);
    }

    #[test]
    fn a_water_mask_sets_the_shore() {
        let out = Region::on_grid(8.0, 0, 0, 64, 4);
        let s = settings(&[]);
        let work = out.expand_px(s.halo_px(out.px));
        let h = Field::from_fn(FieldKind::Height, work, |_, _, _| 5.0);
        let water = Field::from_fn(FieldKind::Mask, work, |x, _, _| {
            if work.pixel_center(x as i64, 0).x < 256.0 {
                1.0
            } else {
                0.0
            }
        });
        let mut b = MemBackend::new(&SPEC, out)
            .with_params(&params(&[]))
            .unwrap()
            .input("height", h)
            .input("water", water);
        b.run(&CoastlineShaper).unwrap();
        let line = output(&b, "shoreline");
        assert!(line.get(31, 0, 0).unwrap() > 0.9);
        assert_eq!(line.get(0, 0, 0).unwrap(), 0.0);
        assert!(output(&b, "height").get(28, 0, 0).unwrap() < 0.0);
    }

    #[test]
    fn non_finite_ground_gives_finite_results() {
        let out = Region::on_grid(8.0, 0, 0, 32, 32);
        let b = run(&params(&[]), out, |x, y| {
            if (x + y) as i64 % 5 == 0 {
                f64::NAN
            } else {
                x * 0.01 - 1.0
            }
        });
        for id in ["height", "shoreline", "beach"] {
            assert!(output(&b, id).data().iter().all(|v| v.is_finite()), "{id}");
        }
    }
}
