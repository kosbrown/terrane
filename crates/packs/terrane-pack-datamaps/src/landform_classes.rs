//! `datamaps.landform_classes`: puts every pixel in one of ten landform classes with
//! geomorphons (Jasiewicz and Stepinski 2013, "Geomorphons - a pattern recognition approach to
//! classification and mapping of landforms", Geomorphology 182, 147-156).
//!
//! Method. The ground is first smoothed by a Gaussian of the Scale (sigma in metres, default
//! [`SCALE_DEFAULT_M`]; 0 uses the raw pixels), so bumps of a few pixels do not decide the
//! nearest steps and the classes keep their place across resolutions. From the pixel, the ground is followed along the eight grid directions up to the
//! search radius. Along each direction the highest and the lowest elevation angle of the ground
//! seen from the pixel are taken (the complements of the paper's zenith and nadir angles). Their
//! mean decides the direction: above the flatness angle the ground is higher (`+`), below minus
//! the flatness angle it is lower (`-`), else level. The paper compares the sum of the two
//! angles with the threshold; the mean is used here so that the flatness angle is a slope
//! angle: a plane steeper than it is never flat. The counts of `+` and `-` pick the class from
//! the paper's table of the ten common forms (flat, peak, ridge, shoulder, spur, slope, hollow,
//! footslope, valley, pit).
//!
//! The steps along a direction are whole pixels (diagonal steps are `sqrt 2` pixels long), so
//! every sample is a grid value and tiles agree bit for bit. When the radius holds more than
//! [`MAX_STEPS`] pixels, [`MAX_STEPS`] steps are spread evenly over it (always with the first
//! pixel): a narrow peak between two steps can then be missed. Halo = search radius.
//!
//! Outputs: `class` (the class id 1..10 in the order of [`CLASSES`], nearest upsampling) and
//! `masks` (one 0/1 mask per class, keys `user.<class id>`, e.g. `user.ridge`). CPU only.

use crate::common::{channel0, input, number, on_region, scale_param};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::maskset::MaskSet;
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::{blur, fmath, par};
use terrane_core::params::{ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// The classes: mask key suffix and label (labels: docs/names.md, "Landform Classes classes").
/// The class id of entry `i` is `i + 1`, the numbering of the paper.
pub const CLASSES: [(&str, &str); 10] = [
    ("flat", "Flat"),
    ("peak", "Peak"),
    ("ridge", "Ridge"),
    ("shoulder", "Shoulder"),
    ("spur", "Spur"),
    ("slope", "Slope"),
    ("hollow", "Hollow"),
    ("footslope", "Footslope"),
    ("valley", "Valley"),
    ("pit", "Pit"),
];

/// A landform class; the value is the class id written to the `class` output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Landform {
    Flat = 1,
    Peak = 2,
    Ridge = 3,
    Shoulder = 4,
    Spur = 5,
    Slope = 6,
    Hollow = 7,
    Footslope = 8,
    Valley = 9,
    Pit = 10,
}

/// Default smoothing (Gaussian sigma) of the ground before it is classified, in metres: bumps
/// of a few pixels would otherwise decide the nearest steps of every direction, so the classes
/// would change with the resolution.
pub const SCALE_DEFAULT_M: f64 = 100.0;

/// Most steps taken along one direction; a larger radius spreads them evenly. 128 steps keep
/// the cost near 1 us per pixel at the largest radius.
pub const MAX_STEPS: u32 = 128;

/// Rule 4 bound of this node: the share of pixels whose class at 256 px differs from the class
/// at 512 px (nearest sample at the 256 px pixel centre), checked by `tests/metrics.rs` on the
/// HR6 fixture terrain. Measured with the defaults: 0.127 (without smoothing 0.40, smoothing
/// 200 m 0.086). Ten classes have many edges, and an edge moves by up to a pixel.
pub const CLASS_DISAGREEMENT_BOUND: f64 = 0.15;

static PARAMS: &[ParamSpec] = &[
    scale_param(SCALE_DEFAULT_M),
    number(
        "radius",
        "Search Radius",
        (1.0, 20_000.0),
        (100.0, 3000.0),
        600.0,
        Unit::Metres,
    )
    .help("How far the ground is looked at from each pixel, in metres. Landforms of about twice this size are found; smaller bumps are seen as part of them."),
    number(
        "flatness",
        "Flatness",
        (0.0, 45.0),
        (0.2, 5.0),
        1.0,
        Unit::Degrees,
    )
    .help("Ground that rises or falls by less than this angle, in degrees, counts as level. Larger values give more Flat and Slope pixels."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Puts every pixel in one of ten landform classes: Flat, Peak, Ridge, Shoulder, Spur, Slope, Hollow, Footslope, Valley and Pit. From each pixel the ground is looked at in eight directions up to the search radius, and the pattern of higher and lower ground gives the class (geomorphons). The Class output holds the class number 1 to 10 in this order; the Mask set output holds one mask per class.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("class", "Class", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: Locality::Halo,
    // Measured (tests/metrics.rs `speed_table`, 1024 px of 16 m, one thread, smoothing 100 m):
    // 1.2 us/px at radius 600 m (37 steps a direction), 4.3 us/px at 128 steps.
    cost: NodeCost {
        ns_per_px: 1200.0,
        mem_layers: 12,
    },
    ..NodeSpec::new("datamaps.landform_classes", "Landform Classes", "datamaps")
};

/// The settings, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Gaussian sigma of the smoothing, metres (0: none).
    pub scale_m: f64,
    pub radius_m: f64,
    pub flatness_deg: f64,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let radius_m = p.float("radius")?;
        if !(radius_m.is_finite() && radius_m > 0.0) {
            return Err(NodeError::bad_param(
                "radius",
                format!("Landform Classes: the search radius must be above 0 m, got {radius_m}"),
            ));
        }
        Ok(Settings {
            scale_m: p.float("scale")?.max(0.0),
            radius_m,
            flatness_deg: p.float("flatness")?.max(0.0),
        })
    }

    /// Steps along a grid axis at pixel size `px` (at least 1): the whole pixels within the
    /// radius.
    pub fn axis_steps(&self, px: f64) -> u32 {
        whole_steps(self.radius_m, px)
    }

    /// The halo in pixels: the axis steps plus the reach of the smoothing.
    pub fn halo_px(&self, px: f64) -> u32 {
        self.axis_steps(px) + self.blur_px(px)
    }

    /// The reach of the smoothing in pixels (0 without smoothing).
    fn blur_px(&self, px: f64) -> u32 {
        if self.scale_m > 0.0 {
            blur::halo_px(self.scale_m, px)
        } else {
            0
        }
    }
}

/// The whole steps of length `step_m` within `reach_m`, at least 1 (float noise below 1e-9 of
/// a step is ignored, so a radius of exactly n pixels gives n).
fn whole_steps(reach_m: f64, step_m: f64) -> u32 {
    let n = (reach_m / step_m + 1e-9).floor();
    if n.is_finite() && n >= 1.0 {
        n.min(u32::MAX as f64) as u32
    } else {
        1
    }
}

/// The class of the counts of higher (`plus`) and lower (`minus`) directions (`plus + minus <=
/// 8`): the lookup table of Jasiewicz and Stepinski 2013 (rows: lower directions, columns:
/// higher directions). It is symmetric: swapping higher and lower swaps peak and pit, ridge and
/// valley, shoulder and footslope, spur and hollow.
pub fn class_of_counts(plus: u32, minus: u32) -> Landform {
    use Landform::{
        Flat as FL, Footslope as FS, Hollow as HL, Peak as PK, Pit as PT, Ridge as RI,
        Shoulder as SH, Slope as SL, Spur as SP, Valley as VL,
    };
    const TABLE: [&[Landform]; 9] = [
        &[FL, FL, FL, FS, FS, VL, VL, VL, PT],
        &[FL, FL, FS, FS, FS, VL, VL, VL],
        &[FL, SH, SL, SL, HL, HL, VL],
        &[SH, SH, SL, SL, SL, HL],
        &[SH, SH, SP, SL, SL],
        &[RI, RI, SP, SP],
        &[RI, RI, RI],
        &[RI, RI],
        &[PK],
    ];
    TABLE
        .get(minus as usize)
        .and_then(|row| row.get(plus as usize))
        .copied()
        .unwrap_or(FL)
}

/// One sample along a direction: the offset in the padded grid (index units) and one over the
/// distance in metres.
#[derive(Clone, Copy, Debug)]
struct Step {
    offset: isize,
    inv_dist: f32,
}

/// The samples of the eight directions on a padded grid of width `w`.
struct Directions {
    steps: [Vec<Step>; 8],
}

/// The eight grid directions (dx, dy), cardinals and diagonals.
const DIRECTIONS: [(i32, i32); 8] = [
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
    (0, -1),
    (1, -1),
];

impl Directions {
    fn new(settings: &Settings, px: f64, w: usize) -> Self {
        let steps = DIRECTIONS.map(|(dx, dy)| {
            let diagonal = dx != 0 && dy != 0;
            let step_m = if diagonal {
                px * std::f64::consts::SQRT_2
            } else {
                px
            };
            let n = whole_steps(settings.radius_m, step_m);
            sample_steps(n)
                .into_iter()
                .map(|k| Step {
                    offset: k as isize * (dy as isize * w as isize + dx as isize),
                    inv_dist: (1.0 / (k as f64 * step_m)) as f32,
                })
                .collect()
        });
        Directions { steps }
    }
}

/// The step numbers taken out of `n` whole steps: all of them up to [`MAX_STEPS`], else the
/// first step and [`MAX_STEPS`] - 1 more spread evenly up to `n`.
fn sample_steps(n: u32) -> Vec<u32> {
    if n <= MAX_STEPS {
        return (1..=n).collect();
    }
    let rest = MAX_STEPS - 1;
    let mut out = vec![1];
    for j in 1..=rest {
        let k = (j as u64 * n as u64).div_ceil(rest as u64) as u32;
        if k > out[out.len() - 1] {
            out.push(k);
        }
    }
    out
}

/// The Landform Classes node.
pub struct LandformClasses;

impl Node for LandformClasses {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        Settings::from_params(p)
            .map(|s| s.halo_px(px) as f64 * px)
            .unwrap_or(px)
    }

    fn conformance(&self) -> ConformanceCfg {
        // A class map is categorical: its RMS against a box-filtered finer map says nothing.
        // Rule 4 is the class agreement test of tests/metrics.rs.
        ConformanceCfg {
            coherence_rms: None,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let settings = Settings::from_params(ctx.p())?;
        let height = channel0(input(ctx, "height")?).into_owned();
        let cancel = ctx.cancel_handle();
        let class = classify(&settings, &height, r, cancel.as_deref())?;
        ctx.cancelled()?;
        if ctx.wants("masks") {
            ctx.set("masks", class_masks(&class)?);
        }
        ctx.set("class", class);
        Ok(())
    }
}

/// The class map (ids 1..10) on `out` from `height`, which must cover `out` grown by
/// [`Settings::halo_px`]. Stops early (the result is then incomplete) when `cancel` is set.
pub fn classify(
    settings: &Settings,
    height: &Field,
    out: Region,
    cancel: Option<&AtomicBool>,
) -> Result<Field, NodeError> {
    let halo = settings.axis_steps(out.px);
    let grown = out.expand_px(halo);
    let padded = if settings.scale_m > 0.0 {
        blur::gaussian(height, grown, settings.scale_m)?
    } else {
        on_region(height, &grown)?.into_owned()
    };
    let w = padded.region.w as usize;
    let z = padded.data();
    let directions = Directions::new(settings, out.px, w);
    let flat_tan = fmath::tan64(settings.flatness_deg.to_radians()) as f32;
    let flat_rad = settings.flatness_deg.to_radians() as f32;
    let mut class = Field::new(FieldKind::Scalar, out).with_unit(Unit::None);
    let ow = out.w as usize;
    par::for_rows_mut(&mut class, |rows, band| {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return;
        }
        for (i, value) in band.iter_mut().enumerate() {
            let y = rows.start as usize + i / ow;
            let x = i % ow;
            let centre = (y + halo as usize) * w + x + halo as usize;
            *value = pixel_class(z, centre, &directions, flat_tan, flat_rad) as u8 as f32;
        }
    });
    Ok(class)
}

/// The class of the pixel at index `centre` of the padded grid `z`.
fn pixel_class(
    z: &[f32],
    centre: usize,
    directions: &Directions,
    flat_tan: f32,
    flat_rad: f32,
) -> Landform {
    let z0 = z[centre];
    if !z0.is_finite() {
        return Landform::Flat;
    }
    let (mut plus, mut minus) = (0u32, 0u32);
    for steps in &directions.steps {
        match direction_sign(z, centre, z0, steps, flat_tan, flat_rad) {
            1 => plus += 1,
            -1 => minus += 1,
            _ => {}
        }
    }
    class_of_counts(plus, minus)
}

/// `+1` when the ground along `steps` is higher, `-1` when it is lower, `0` when level: the
/// mean of the highest and the lowest elevation angle against the flatness angle.
fn direction_sign(
    z: &[f32],
    centre: usize,
    z0: f32,
    steps: &[Step],
    flat_tan: f32,
    flat_rad: f32,
) -> i8 {
    let (mut highest, mut lowest) = (f32::NEG_INFINITY, f32::INFINITY);
    for s in steps {
        let zk = z[(centre as isize + s.offset) as usize];
        if !zk.is_finite() {
            continue;
        }
        let rise = (zk - z0) * s.inv_dist;
        highest = highest.max(rise);
        lowest = lowest.min(rise);
    }
    if highest < lowest {
        return 0;
    }
    // Both angles on one side of the band decide without the arc tangents.
    if lowest > flat_tan {
        return 1;
    }
    if highest < -flat_tan {
        return -1;
    }
    if highest <= flat_tan && lowest >= -flat_tan {
        return 0;
    }
    let mean = 0.5 * (fmath::atan(highest) + fmath::atan(lowest));
    if mean > flat_rad {
        1
    } else if mean < -flat_rad {
        -1
    } else {
        0
    }
}

/// One 0/1 mask per class of a class map, keys `user.<class>`.
pub fn class_masks(class: &Field) -> Result<MaskSet, NodeError> {
    let mut set = MaskSet::default();
    for (i, (key, _)) in CLASSES.iter().enumerate() {
        let id = (i + 1) as f32;
        let mask = crate::common::map1(FieldKind::Mask, Unit::None, class, |c| {
            if c == id { 1.0 } else { 0.0 }
        });
        set.insert(format!("user.{key}"), Arc::new(mask))?;
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_table_is_symmetric_in_higher_and_lower() {
        use Landform::*;
        let mirror = |c: Landform| match c {
            Peak => Pit,
            Pit => Peak,
            Ridge => Valley,
            Valley => Ridge,
            Shoulder => Footslope,
            Footslope => Shoulder,
            Spur => Hollow,
            Hollow => Spur,
            other => other,
        };
        for plus in 0..=8 {
            for minus in 0..=8 - plus {
                assert_eq!(
                    class_of_counts(minus, plus),
                    mirror(class_of_counts(plus, minus)),
                    "plus {plus} minus {minus}"
                );
            }
        }
        assert_eq!(class_of_counts(0, 8), Peak);
        assert_eq!(class_of_counts(8, 0), Pit);
        assert_eq!(class_of_counts(0, 0), Flat);
        assert_eq!(class_of_counts(3, 3), Slope);
        assert_eq!(class_of_counts(0, 6), Ridge);
        assert_eq!(class_of_counts(6, 0), Valley);
    }

    #[test]
    fn step_samples_keep_the_first_pixel_and_reach_the_radius() {
        assert_eq!(sample_steps(3), vec![1, 2, 3]);
        let s = sample_steps(1000);
        assert_eq!(s.len(), MAX_STEPS as usize);
        assert_eq!(s[0], 1);
        assert_eq!(*s.last().unwrap(), 1000);
        assert!(s.windows(2).all(|p| p[0] < p[1]));
    }

    #[test]
    fn steps_and_halo_follow_the_radius() {
        let mut s = Settings {
            scale_m: 0.0,
            radius_m: 100.0,
            flatness_deg: 1.0,
        };
        assert_eq!(s.axis_steps(10.0), 10);
        assert_eq!(s.axis_steps(30.0), 3);
        assert_eq!(s.axis_steps(500.0), 1);
        assert_eq!(s.halo_px(10.0), 10);
        s.scale_m = 20.0;
        assert_eq!(s.halo_px(10.0), 10 + blur::halo_px(20.0, 10.0));
    }

    #[test]
    fn masks_hold_one_class_each() {
        let r = Region::on_grid(1.0, 0, 0, 10, 1);
        let class = Field::from_fn(FieldKind::Scalar, r, |x, _, _| (x + 1) as f32);
        let set = class_masks(&class).unwrap();
        assert_eq!(set.len(), 10);
        for (i, (key, _)) in CLASSES.iter().enumerate() {
            let m = set.get(&format!("user.{key}")).unwrap();
            for x in 0..10 {
                let want = if x as usize == i { 1.0 } else { 0.0 };
                assert_eq!(m.get(x, 0, 0), Some(want));
            }
        }
    }
}
