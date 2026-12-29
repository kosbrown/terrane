//! `datamaps.feature_select`: a mask of one kind of terrain feature, picked by its shape.
//!
//! Every mode but Seam first smooths the height by Gaussians (`ops::blur`), so it sees
//! features of about the Radius and larger, and measures the smoothed ground with the 3 x 3
//! operators of `ops::gradient`. Curvature is positive where the ground is concave (valleys,
//! hollows), as in Curvature. The "normalised curvature" at a Gaussian sigma `s` is `c * s`: a
//! dimensionless bend (height change over the size, per size), the same for a small and a large
//! feature of the same shape, so one Threshold works at every Radius.
//!
//! - **Valley**: concave and gentle ground. `k` = the mean of the normalised general curvature
//!   over the scales `radius * 2^i`, `i = 0..scales` (the multi-scale curvature of
//!   Koenderink and van Doorn 1992, "Surface shape and curvature scales", Image and Vision
//!   Computing 10(8); shared with Curvature's `scales`). Mask
//!   `smoothstep(0, threshold, k) * gentle(slope)`.
//! - **Blob**: round bumps (or pits with Dark Blobs) of about the Radius: the scale-normalised
//!   Laplacian of Gaussian (Lindeberg 1998, "Feature detection with automatic scale selection",
//!   IJCV 30(2)) at `t = radius^2`. `t * Laplacian` is extreme at the centre of a Gaussian bump
//!   whose size equals the Radius; it is divided by the Radius to make it dimensionless. Mask
//!   `smoothstep(0, threshold, -radius * Laplacian)` (bright blobs) or of `+radius *
//!   Laplacian` (dark blobs).
//! - **Facing slope**: slopes whose downhill direction points toward the Reference Point (the
//!   inner walls of a crater around it), or away from it with Facing Away (the flanks of an
//!   island). Mask `max(0, cos a) * smoothstep(0, min_slope, slope)` with `a` the angle between
//!   the downhill direction and the direction to the point; flat ground faces nowhere.
//! - **Seam**: where two heights (Height and Height B, for example the two inputs of a blend)
//!   are within the Tolerance of each other: `1 - smoothstep(0, tolerance, |a - b|)`. Pointwise;
//!   without Height B the mask is 0.
//! - **Soil and rock**: soil (1) on concave, straight and gentle ground, rock (0) on convex or
//!   steep ground: `smoothstep(-threshold, 0, k) * gentle(slope)` with `k` as for Valley.
//!
//! `gentle(slope) = 1 - smoothstep(SLOPE_FADE_START * max_slope, max_slope, slope)`. The slope
//! is measured on the ground smoothed by the Radius.
//!
//! Halo: three times the largest Gaussian sigma (the blur's halo) plus one pixel (Facing slope)
//! or the curvature's stencil spacing (`curvature::stencil_px`, 1 up to a sigma of 16 pixels);
//! none for Seam.
//! CPU only.

use crate::common::{
    channel0, input, map1, number, on_region, slope_deg, smoothed_surface, surface_halo_px, unit01,
};
use crate::curvature::{
    curvature_halo_px, effective_scales, largest_scale, multi_scale_curvature, scales_param,
};
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::fmath::{self, smoothstep};
use terrane_core::ops::gradient::{self, Curvature as Kind};
use terrane_core::ops::par;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::{DRect, Region};
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Mode ids and labels (labels: docs/names.md, "Feature Select modes").
pub const MODES: &[(&str, &str)] = &[
    ("valley", "Valley"),
    ("blob", "Blob"),
    ("facing_slope", "Facing slope"),
    ("seam", "Seam"),
    ("soil_and_rock", "Soil and rock"),
];

/// Where the "gentle ground" factor starts to fade, as a fraction of Max Slope: full below
/// half of it, 0 at it (a soft edge keeps the mask stable across resolutions).
pub const SLOPE_FADE_START: f32 = 0.5;

/// Min Slope is used up to this angle (the tangent of 90 degrees is infinite).
const MAX_MIN_SLOPE_DEG: f32 = 89.9;

const fn mode_is(id: &'static str) -> Cond {
    Cond::Is {
        param: "mode",
        value: CondValue::Enum(id),
    }
}

const VALLEY: Cond = mode_is("valley");
const BLOB: Cond = mode_is("blob");
const FACING: Cond = mode_is("facing_slope");
const SEAM: Cond = mode_is("seam");
const SOIL: Cond = mode_is("soil_and_rock");
const NOT_SEAM: Cond = Cond::IsNot {
    param: "mode",
    value: CondValue::Enum("seam"),
};
const MULTI_SCALE: Cond = Cond::Any(&[VALLEY, SOIL]);
const BY_CURVATURE: Cond = Cond::Any(&[VALLEY, BLOB, SOIL]);

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: MODES,
            default: "valley",
        },
    )
    .ui(UiHint::Dropdown)
    .help("Valley: concave, gentle ground. Blob: round bumps or pits of about the Radius. Facing slope: slopes that face toward or away from a point. Seam: where two heights meet. Soil and rock: soil on concave and gentle ground, rock on convex or steep ground."),
    number(
        "radius",
        "Radius",
        (1.0, 100_000.0),
        (20.0, 2000.0),
        150.0,
        Unit::Metres,
    )
    .visible_when(NOT_SEAM)
    .help("Size of the features in metres: the ground is smoothed over this distance first. For Blob, the size of the bumps to find."),
    scales_param(3)
        .visible_when(MULTI_SCALE)
        .help("Measures the bend at this many sizes (Radius, 2 x, 4 x, 8 x Radius) and averages them, so wide and narrow valleys show together. 1 uses the Radius only."),
    number(
        "threshold",
        "Threshold",
        (1.0e-4, 10.0),
        (0.005, 0.5),
        0.05,
        Unit::None,
    )
    .visible_when(BY_CURVATURE)
    .help("How strong a bend gives a full mask, as height change over the size of the feature (0.05: 5 m over 100 m). Smaller values select gentler features."),
    number(
        "max_slope",
        "Max Slope",
        (0.1, 90.0),
        (5.0, 60.0),
        25.0,
        Unit::Degrees,
    )
    .visible_when(MULTI_SCALE)
    .help("Ground steeper than this is no valley floor and no soil (rock). The mask fades out from half of this slope."),
    ParamSpec::new("dark", "Dark Blobs", ParamKind::Bool { default: false })
        .visible_when(BLOB)
        .help("Off finds bumps (bright blobs of the height). On finds pits and hollows."),
    ParamSpec::new(
        "point",
        "Reference Point",
        ParamKind::Vec2 {
            default: [0.5, 0.5],
        },
    )
    .visible_when(FACING)
    .help("The point the slopes face, as a fraction of the world: 0 0 is the first corner, 0.5 0.5 the centre."),
    ParamSpec::new("away", "Facing Away", ParamKind::Bool { default: false })
        .visible_when(FACING)
        .help("Off selects slopes that face toward the point (the inner walls of a crater). On selects slopes that face away from it (the flanks of an island)."),
    number(
        "min_slope",
        "Min Slope",
        (0.01, 90.0),
        (0.5, 30.0),
        5.0,
        Unit::Degrees,
    )
    .visible_when(FACING)
    .help("Slopes this steep and steeper count fully; flatter ground fades out (flat ground faces nowhere)."),
    number(
        "tolerance",
        "Tolerance",
        (1.0e-3, 10_000.0),
        (0.5, 200.0),
        20.0,
        Unit::Metres,
    )
    .visible_when(SEAM)
    .help("Heights closer than this, in metres, count as the seam. The mask is full where they are equal."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Selects one kind of terrain feature as a mask. Valley: concave, gentle valley floors over several sizes. Blob: round bumps (or pits) of about the Radius. Facing slope: slopes that face toward or away from a point, for islands and craters. Seam: where two heights are close, such as the seam of a blend. Soil and rock: soil on concave and gentle ground, rock on convex or steep ground.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("b", "Height B", PortKind::Height)
            .optional()
            .combine(Combine::Choose),
    ],
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    locality: Locality::Halo,
    // Measured (tests/metrics.rs `hr13_speed_table`, 1024 px of 16 m, one thread, defaults):
    // Valley 110 ns/px, Soil and rock 108, Facing slope 30, Blob 19; Seam is pointwise.
    cost: NodeCost {
        ns_per_px: 120.0,
        mem_layers: 4,
    },
    impl_version: 2,
    ..NodeSpec::new("datamaps.feature_select", "Feature Select", "datamaps")
};

/// The feature a mask selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Valley,
    Blob,
    FacingSlope,
    Seam,
    SoilAndRock,
}

impl Mode {
    /// The mode of a `mode` option id.
    pub fn of(id: &str) -> Result<Self, NodeError> {
        match id {
            "valley" => Ok(Mode::Valley),
            "blob" => Ok(Mode::Blob),
            "facing_slope" => Ok(Mode::FacingSlope),
            "seam" => Ok(Mode::Seam),
            "soil_and_rock" => Ok(Mode::SoilAndRock),
            other => Err(NodeError::bad_param(
                "mode",
                format!("Feature Select: unknown mode `{other}`"),
            )),
        }
    }
}

/// The settings, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    /// Gaussian sigma of the first scale, metres.
    pub radius_m: f64,
    /// Scales of Valley and Soil and rock (1..=4).
    pub scales: u32,
    /// Normalised bend of a full mask.
    pub threshold: f32,
    pub max_slope_deg: f32,
    pub dark: bool,
    /// Reference point as a fraction of the world rectangle.
    pub point: DVec2,
    pub away: bool,
    pub min_slope_deg: f32,
    pub tolerance_m: f32,
}

/// `value` of parameter `id` when it is finite and above 0, else a clear error.
fn positive(p: &Params, id: &str, what: &str) -> Result<f64, NodeError> {
    let v = p.float(id)?;
    if v.is_finite() && v > 0.0 {
        Ok(v)
    } else {
        Err(NodeError::bad_param(
            id,
            format!("Feature Select: the {what} must be above 0, got {v}"),
        ))
    }
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let mode = Mode::of(p.choice("mode")?)?;
        let radius_m = positive(p, "radius", "radius")?;
        let point = p.vec2("point")?;
        if !point.is_finite() {
            return Err(NodeError::bad_param(
                "point",
                "Feature Select: the reference point must be finite",
            ));
        }
        Ok(Settings {
            mode,
            radius_m,
            scales: effective_scales(radius_m, p.int("scales")?),
            threshold: positive(p, "threshold", "threshold")? as f32,
            max_slope_deg: positive(p, "max_slope", "max slope")? as f32,
            dark: p.bool("dark")?,
            point,
            away: p.bool("away")?,
            min_slope_deg: positive(p, "min_slope", "min slope")? as f32,
            tolerance_m: positive(p, "tolerance", "tolerance")? as f32,
        })
    }

    /// The largest Gaussian sigma the mode reads, in metres (0 for Seam).
    pub fn largest_sigma_m(&self) -> f64 {
        match self.mode {
            Mode::Seam => 0.0,
            Mode::Blob | Mode::FacingSlope => self.radius_m,
            Mode::Valley | Mode::SoilAndRock => largest_scale(self.radius_m, self.scales as i64),
        }
    }

    /// The halo in pixels at pixel size `px`: the blur's halo of the largest sigma plus the
    /// pixel of the 3 x 3 operators (Facing slope) or the curvature's stencil spacing
    /// (`curvature_halo_px`); 0 for Seam.
    pub fn halo_px(&self, px: f64) -> u32 {
        match self.mode {
            Mode::Seam => 0,
            Mode::FacingSlope => surface_halo_px(self.largest_sigma_m(), px),
            Mode::Valley | Mode::Blob | Mode::SoilAndRock => {
                curvature_halo_px(self.largest_sigma_m(), px)
            }
        }
    }

    /// The reference point in world metres.
    pub fn point_m(&self, world: &DRect) -> DVec2 {
        world.min + self.point * (world.max - world.min)
    }
}

/// The Feature Select node.
pub struct FeatureSelect;

impl Node for FeatureSelect {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        if input != "height" {
            return 0.0;
        }
        Settings::from_params(p)
            .map(|s| s.halo_px(px) as f64 * px)
            .unwrap_or(px)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = Settings::from_params(ctx.p())?;
        if s.mode == Mode::Seam && ctx.field("b").is_none() {
            ctx.warn(SEAM_NEEDS_B.into());
        }
        let height = input(ctx, "height")?;
        let cancelled = || ctx.cancelled();
        let mask = match s.mode {
            Mode::Valley => valley_mask(&s, height, r, &cancelled)?,
            Mode::SoilAndRock => soil_mask(&s, height, r, &cancelled)?,
            Mode::Blob => blob_mask(&s, height, r, &cancelled)?,
            Mode::FacingSlope => facing_mask(&s, height, r, s.point_m(&ctx.world().rect))?,
            Mode::Seam => seam_mask(&s, height, ctx.field("b"), r)?,
        };
        ctx.cancelled()?;
        ctx.set("mask", mask);
        Ok(())
    }
}

/// The Valley mask on `out` from `height` (which covers `out` grown by
/// [`Settings::halo_px`]).
pub fn valley_mask(
    s: &Settings,
    height: &Field,
    out: Region,
    cancelled: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let bend = normalised_curvature(s, height, out, cancelled)?;
    let slope = slope_degrees(height, out, s.radius_m)?;
    let (threshold, max_slope) = (s.threshold, s.max_slope_deg);
    Ok(mask2(&bend, &slope, |k, slope| {
        smoothstep(0.0, threshold, k) * gentle(slope, max_slope)
    }))
}

/// The Soil and rock mask (1 soil, 0 rock) on `out` from `height`.
pub fn soil_mask(
    s: &Settings,
    height: &Field,
    out: Region,
    cancelled: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let bend = normalised_curvature(s, height, out, cancelled)?;
    let slope = slope_degrees(height, out, s.radius_m)?;
    let (threshold, max_slope) = (s.threshold, s.max_slope_deg);
    Ok(mask2(&bend, &slope, |k, slope| {
        smoothstep(-threshold, 0.0, k) * gentle(slope, max_slope)
    }))
}

/// The Blob mask on `out` from `height`: the scale-normalised Laplacian of Gaussian at the
/// Radius, over the Threshold.
pub fn blob_mask(
    s: &Settings,
    height: &Field,
    out: Region,
    cancelled: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let single = Settings { scales: 1, ..*s };
    let bend = normalised_curvature(&single, height, out, cancelled)?;
    // Positive bend is concave (a pit); a bump has a negative Laplacian.
    let sign = if s.dark { 1.0 } else { -1.0 };
    let threshold = s.threshold;
    Ok(mask1(&bend, |k| smoothstep(0.0, threshold, sign * k)))
}

/// The Facing slope mask on `out` from `height`, with the reference point `point_m` in world
/// metres.
pub fn facing_mask(
    s: &Settings,
    height: &Field,
    out: Region,
    point_m: DVec2,
) -> Result<Field, NodeError> {
    let surf = smoothed_surface(height, out, s.radius_m)?;
    let grad = gradient::gradient(&surf, out)?;
    let sign = if s.away { -1.0 } else { 1.0 };
    let min_tan = fmath::tan(fmath::to_radians(s.min_slope_deg.min(MAX_MIN_SLOPE_DEG)));
    let w = out.w as usize;
    let g = grad.data();
    let mut mask = Field::new(FieldKind::Mask, out);
    par::for_rows_mut(&mut mask, |rows, band| {
        for (k, y) in rows.enumerate() {
            for x in 0..w {
                let i = y as usize * w + x;
                let (gx, gy) = (g[2 * i], g[2 * i + 1]);
                let to_point = point_m - out.pixel_center(x as i64, y as i64);
                band[k * w + x] = facing(gx, gy, to_point, sign, min_tan);
            }
        }
    });
    Ok(mask)
}

/// The facing value of one pixel: gradient `(gx, gy)`, the vector to the point, `sign` 1
/// toward and -1 away, `min_tan` the tangent of Min Slope.
fn facing(gx: f32, gy: f32, to_point: DVec2, sign: f32, min_tan: f32) -> f32 {
    let steep = (gx * gx + gy * gy).sqrt();
    let dist = to_point.length() as f32;
    if !(steep > 0.0 && dist > 0.0) {
        return 0.0;
    }
    // Downhill is -gradient.
    let cos = -(gx * to_point.x as f32 + gy * to_point.y as f32) / (steep * dist);
    unit01(sign * cos) * smoothstep(0.0, min_tan, steep)
}

/// The notice of Seam without Height B (the mask is empty).
pub const SEAM_NEEDS_B: &str =
    "Seam compares Height with Height B: connect Height B, or the mask stays empty.";

/// The Seam mask on `out`: 1 where `a` and `b` are equal, 0 from the Tolerance apart; 0
/// everywhere without `b`.
pub fn seam_mask(
    s: &Settings,
    a: &Field,
    b: Option<&Field>,
    out: Region,
) -> Result<Field, NodeError> {
    let Some(b) = b else {
        return Ok(Field::new(FieldKind::Mask, out));
    };
    let a = channel0(a);
    let b = channel0(b);
    let a = on_region(&a, &out)?;
    let b = on_region(&b, &out)?;
    let tolerance = s.tolerance_m;
    Ok(mask2(&a, &b, |a, b| {
        1.0 - smoothstep(0.0, tolerance, (a - b).abs())
    }))
}

/// `1` on gentle ground, fading to 0 between [`SLOPE_FADE_START`] of `max_slope` and it.
#[inline]
pub fn gentle(slope_deg: f32, max_slope_deg: f32) -> f32 {
    1.0 - smoothstep(SLOPE_FADE_START * max_slope_deg, max_slope_deg, slope_deg)
}

/// The mean normalised general curvature (`c_i * sigma_i`, dimensionless) over the scales of
/// `s` on `out`.
fn normalised_curvature(
    s: &Settings,
    height: &Field,
    out: Region,
    cancelled: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let mut c = multi_scale_curvature(
        height,
        out,
        s.radius_m,
        s.scales as i64,
        Kind::General,
        cancelled,
    )?;
    // multi_scale_curvature is in 1/m at the first scale: times its sigma gives c_i * sigma_i.
    let radius = s.radius_m as f32;
    for v in c.data_mut() {
        *v *= radius;
    }
    Ok(c)
}

/// The slope in degrees of the ground smoothed by `sigma_m` on `out`.
fn slope_degrees(height: &Field, out: Region, sigma_m: f64) -> Result<Field, NodeError> {
    let surf = smoothed_surface(height, out, sigma_m)?;
    let tan = gradient::slope(&surf, out)?;
    Ok(map1(FieldKind::Scalar, Unit::Degrees, &tan, slope_deg))
}

/// A mask on `a.region`: `unit01(f(a))` (NaN gives 0), rows through `ops::par`.
fn mask1(a: &Field, f: impl Fn(f32) -> f32 + Sync) -> Field {
    map1(FieldKind::Mask, Unit::None, a, |v| unit01(f(v)))
}

/// A mask on `a.region` (the region of `b` too): `unit01(f(a, b))`, rows through `ops::par`.
fn mask2(a: &Field, b: &Field, f: impl Fn(f32, f32) -> f32 + Sync) -> Field {
    let mut o = Field::new(FieldKind::Mask, a.region);
    let w = a.region.w as usize;
    let (da, db) = (a.data(), b.data());
    par::for_rows_mut(&mut o, |rows, band| {
        let start = rows.start as usize * w;
        for (j, d) in band.iter_mut().enumerate() {
            *d = unit01(f(da[start + j], db[start + j]));
        }
    });
    o
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;

    fn settings(mode: &str) -> Settings {
        let p = Params::normalize(
            PARAMS,
            &Params::new().with("mode", ParamValue::Enum(mode.into())),
        )
        .unwrap();
        Settings::from_params(&p).unwrap()
    }

    #[test]
    fn settings_of_every_mode_and_their_halo() {
        for (id, _) in MODES {
            let s = settings(id);
            assert_eq!(Mode::of(id).unwrap(), s.mode);
        }
        assert!(Mode::of("x").is_err());
        let valley = settings("valley");
        assert_eq!(valley.scales, 3);
        assert_eq!(valley.largest_sigma_m(), 600.0);
        // sigma 60 px: the curvature samples 7 px apart (curvature::stencil_px)
        assert_eq!(valley.halo_px(10.0), 180 + 7);
        assert_eq!(settings("blob").halo_px(10.0), 45 + 1);
        assert_eq!(settings("seam").halo_px(10.0), 0);
        let bad = Params::normalize(PARAMS, &Params::new())
            .unwrap()
            .with("radius", ParamValue::Float(f64::NAN));
        assert!(Settings::from_params(&bad).is_err());
    }

    #[test]
    fn halo_of_the_second_input_is_zero() {
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        assert_eq!(FeatureSelect.halo_m(&p, 10.0, "b"), 0.0);
        // Valley: blur halo 180 px of the 600 m scale plus its 7 px stencil
        assert_eq!(FeatureSelect.halo_m(&p, 10.0, "height"), 1870.0);
    }

    #[test]
    fn gentle_fades_between_half_and_full_max_slope() {
        assert_eq!(gentle(5.0, 20.0), 1.0);
        assert_eq!(gentle(10.0, 20.0), 1.0);
        assert_eq!(gentle(15.0, 20.0), 0.5);
        assert_eq!(gentle(25.0, 20.0), 0.0);
    }

    #[test]
    fn facing_of_one_pixel() {
        let tan45 = 1.0;
        // Ground falling toward +x (gradient -x) and the point at +x: fully facing it.
        assert_eq!(facing(-1.0, 0.0, DVec2::new(10.0, 0.0), 1.0, tan45), 1.0);
        assert_eq!(facing(-1.0, 0.0, DVec2::new(10.0, 0.0), -1.0, tan45), 0.0);
        assert_eq!(facing(1.0, 0.0, DVec2::new(10.0, 0.0), -1.0, tan45), 1.0);
        // Flat ground and the point itself face nowhere.
        assert_eq!(facing(0.0, 0.0, DVec2::new(10.0, 0.0), 1.0, tan45), 0.0);
        assert_eq!(facing(-1.0, 0.0, DVec2::ZERO, 1.0, tan45), 0.0);
        // Across the direction to the point: 0.
        assert!(facing(0.0, -1.0, DVec2::new(10.0, 0.0), 1.0, tan45).abs() < 1e-6);
    }

    #[test]
    fn seam_without_b_is_empty_and_with_b_marks_equal_heights() {
        let s = settings("seam");
        let r = Region::on_grid(1.0, 0, 0, 4, 1);
        let a = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32 * 10.0);
        let b = Field::from_fn(FieldKind::Height, r, |_, _, _| 10.0);
        let none = seam_mask(&s, &a, None, r).unwrap();
        assert!(none.data().iter().all(|&v| v == 0.0));
        let m = seam_mask(&s, &a, Some(&b), r).unwrap();
        // |a - b| = 10, 0, 10, 20 with tolerance 20: 0.5, 1, 0.5, 0.
        assert_eq!(m.data(), &[0.5, 1.0, 0.5, 0.0]);
    }

    /// Seam without Height B tells the user why the mask is empty (found in the app: the mask
    /// went black without a word); with Height B it says nothing.
    #[test]
    fn seam_without_b_gives_a_notice() {
        use terrane_core::ctx::MemBackend;
        let r = Region::on_grid(8.0, 0, 0, 8, 8);
        let a = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32);
        let p = Params::new().with("mode", ParamValue::Enum("seam".into()));
        let mut alone = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", a.clone());
        alone.run(&FeatureSelect).unwrap();
        assert_eq!(alone.warnings(), &[SEAM_NEEDS_B.to_string()]);
        let mut both = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", a.clone())
            .input("b", a);
        both.run(&FeatureSelect).unwrap();
        assert!(both.warnings().is_empty());
        let valley = Params::new().with("mode", ParamValue::Enum("valley".into()));
        let r2 = Region::on_grid(8.0, -64, -64, 136, 136);
        let mut other = MemBackend::new(&SPEC, r)
            .with_params(&valley)
            .unwrap()
            .input("height", Field::new(FieldKind::Height, r2));
        other.run(&FeatureSelect).unwrap();
        assert!(other.warnings().is_empty(), "only Seam needs Height B");
    }
}
