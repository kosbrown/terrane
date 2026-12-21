//! `basic.mask_morphology`: grow, shrink, open, close and the two top-hats of a mask by a disc
//! of a radius in metres (HR3, M2.5). Halo locality.
//!
//! Method: binary mathematical morphology with a disc structuring element (Serra 1982, "Image
//! Analysis and Mathematical Morphology", chapters on dilation, erosion, opening, closing and
//! the top-hat transform). The input is thresholded to a set `A`. Distances come from the exact
//! Euclidean distance transform `ops::distance::edt_banded` (Felzenszwalb and Huttenlocher 2012).
//! A distance `e(A)` is measured from a pixel centre to the edge of `A`, half-way between the
//! outermost centres of `A` and the next ones (`e = d - px/2`), so a straight edge moves by the
//! radius at every resolution:
//!
//! - **Grow** (dilation): pixels within `radius` of `A`: `e(A) <= r`.
//! - **Shrink** (erosion): pixels of `A` farther than `radius` from the outside: `e(not A) > r`.
//! - **Open** = grow(shrink(A)): removes parts narrower than the disc. **Close** =
//!   shrink(grow(A)): fills gaps and holes narrower than the disc.
//! - **Top-hat (bright)** = `A - open(A)`: the thin parts that Open removes.
//!   **Top-hat (dark)** = `close(A) - A`: the thin gaps that Close fills, computed as the
//!   bright top-hat of the outside (`close(A) = not open(not A)`), so both top-hats fade alike.
//!
//! Feather: the last step keeps its hard result at 1 and fades out over `feather` metres beyond
//! its edge. A grow: `1 - smoothstep(r, r + f, e(A))`; a shrink: `smoothstep(r - f, r,
//! e(not A))`, which stays inside `A`. Open stays inside `A` and Close keeps all of `A` (the
//! operations stay anti-extensive and extensive). With `feather = 0` the result is exactly 0
//! or 1.
//!
//! The halo is the sum of the distance bands of the steps (`radius + feather` plus one pixel per
//! step); every distance is computed on the world pixel grid, so tiles equal the whole.

use crate::common::{metres, number};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::{distance, fmath};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Operation ids and labels (labels: docs/names.md, "Mask Morphology operations").
const OPERATIONS: &[(&str, &str)] = &[
    ("grow", "Grow"),
    ("shrink", "Shrink"),
    ("open", "Open"),
    ("close", "Close"),
    ("tophat_bright", "Top-hat (bright)"),
    ("tophat_dark", "Top-hat (dark)"),
];

/// Largest radius and feather in metres (a quarter of a 64 km world; the evaluator runs larger
/// halos on a coarser grid, plan 2.3 Halo).
const MAX_RADIUS_M: f64 = 16_384.0;

/// Rule 4 bound (RMS of the range, `size / 2` against `size` box-filtered, through
/// `check_pack`). The plan's 2 % is for smooth procedural nodes; a mask cut at a threshold has an
/// edge that moves by up to half a pixel when the resolution halves, so the RMS is set by the
/// edge pixels alone. Measured 3.7 % on the harness pattern (defaults: Grow, 200 m, feather
/// 100 m) in the quick and the full tier, so the bound is 5 %, as for Occlusion. The structural
/// test `every_operation_is_coherent_across_resolutions` still checks all six operations.
pub const MORPHOLOGY_COHERENCE_RMS: f32 = 0.05;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "operation",
        "Operation",
        ParamKind::Enum {
            options: OPERATIONS,
            default: "grow",
        },
    )
    .ui(UiHint::Dropdown)
    .help("Grow and Shrink move the edge out or in by the radius. Open removes parts narrower than the disc; Close fills gaps narrower than the disc. Top-hat (bright) keeps only the parts Open removes; Top-hat (dark) only the gaps Close fills."),
    metres("radius", "Radius", (0.0, MAX_RADIUS_M), (0.0, 1000.0), 200.0)
        .mutation(0.2)
        .help("Radius of the disc in metres. Parts and gaps narrower than twice the radius are removed or filled. Cost grows with the radius."),
    number("threshold", "Threshold", (0.0, 1.0), (0.1, 0.9), 0.5, Unit::None)
        .help("Mask values at or above this level count as inside."),
    metres("feather", "Feather", (0.0, MAX_RADIUS_M), (0.0, 500.0), 100.0)
        .help("Width of the soft edge in metres: the result fades from 1 at its hard edge to 0 this far beyond it (a shrunk mask never fades past the input's edge). 0 gives a hard 0 or 1 mask."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Grows, shrinks, opens or closes a mask by a disc of a radius in metres. Open removes small islands and thin spurs, Close fills small holes and narrow gaps, and the two top-hats keep only what Open or Close changed. The mask is first cut at the threshold; the feather gives a soft edge.",
    params: PARAMS,
    inputs: &[InputSpec::new("mask", "Mask", PortKind::Mask)],
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    locality: Locality::Halo,
    primary: Some(("mask", "mask")),
    // Measured (test build, one thread, 16 m pixels): 40-130 ns/px at a 200 m radius, the
    // two-step operations highest; it grows with the radius through the halo.
    cost: NodeCost {
        ns_per_px: 80.0,
        mem_layers: 4,
    },
    ..NodeSpec::new("basic.mask_morphology", "Mask Morphology", "mask")
};

/// A morphological operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Grow,
    Shrink,
    Open,
    Close,
    TopHatBright,
    TopHatDark,
}

impl Operation {
    fn from_id(id: &str) -> Result<Self, NodeError> {
        Ok(match id {
            "grow" => Operation::Grow,
            "shrink" => Operation::Shrink,
            "open" => Operation::Open,
            "close" => Operation::Close,
            "tophat_bright" => Operation::TopHatBright,
            "tophat_dark" => Operation::TopHatDark,
            other => {
                return Err(NodeError::bad_param(
                    "operation",
                    format!("Mask Morphology: unknown operation `{other}`"),
                ));
            }
        })
    }
}

/// The settings of one evaluation, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub operation: Operation,
    pub radius_m: f64,
    pub threshold: f32,
    pub feather_m: f64,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let operation = Operation::from_id(p.choice("operation")?)?;
        let radius_m = p.float("radius")?;
        let feather_m = p.float("feather")?;
        for (id, v) in [("radius", radius_m), ("feather", feather_m)] {
            if !(v.is_finite() && v >= 0.0) {
                return Err(NodeError::bad_param(
                    id,
                    format!("Mask Morphology: {id} must be 0 or more metres, got {v}"),
                ));
            }
        }
        Ok(Settings {
            operation,
            radius_m,
            threshold: p.float32("threshold")?,
            feather_m,
        })
    }

    /// The distance bands (metres) of the steps, first step first. A band reaches one pixel
    /// past the largest distance the step compares, so a capped distance is never mistaken for
    /// one within reach.
    fn bands_m(&self, px: f64) -> Vec<f64> {
        let (r, f) = (self.radius_m, self.feather_m);
        let grow_soft = r + f + px;
        let hard = r + px;
        match self.operation {
            Operation::Grow => vec![grow_soft],
            Operation::Shrink => vec![hard],
            Operation::Open | Operation::TopHatBright | Operation::TopHatDark => {
                vec![hard, grow_soft]
            }
            Operation::Close => vec![hard, hard],
        }
    }

    /// The halo in pixels: the sum of the distance halos of the steps.
    pub fn halo_px(&self, px: f64) -> u32 {
        self.bands_m(px)
            .iter()
            .map(|b| distance::halo_px(*b, px))
            .sum()
    }
}

/// The Mask Morphology node.
pub struct MaskMorphology;

impl Node for MaskMorphology {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        // Rule 4 runs in the harness with a bound for thresholded edges (see
        // MORPHOLOGY_COHERENCE_RMS); the structural test of this module covers every operation.
        ConformanceCfg {
            coherence_rms: Some(MORPHOLOGY_COHERENCE_RMS),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        Settings::from_params(p)
            .map(|s| f64::from(s.halo_px(px)) * px)
            .unwrap_or(0.0)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let settings = Settings::from_params(ctx.p())?;
        let src = ctx
            .field("mask")
            .ok_or_else(|| NodeError::MissingInput("mask".into()))?;
        let out = morph(&settings, src, r, || ctx.cancelled())?;
        ctx.cancelled()?;
        ctx.set("mask", out);
        Ok(())
    }
}

/// The operation of `settings` on `mask` (channel 0), written on `out`. `mask` must cover `out`
/// grown by [`Settings::halo_px`]; pixels outside it count as outside the mask. `cancelled` is
/// called between the steps.
pub fn morph(
    settings: &Settings,
    mask: &Field,
    out: Region,
    mut cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let need = out.expand_px(settings.halo_px(out.px));
    if !mask.region.contains_region(&need) {
        return Err(NodeError::Contract(format!(
            "basic.mask_morphology: input {:?} does not cover {need:?}",
            mask.region
        )));
    }
    let px = out.px;
    let (r, f) = (settings.radius_m, settings.feather_m);
    let inside = threshold(mask, settings.threshold);
    let bands = settings.bands_m(px);
    // The region of the first step's result: `out` grown by the halo of the last step.
    let middle = out.expand_px(distance::halo_px(bands[bands.len() - 1], px));
    let result = match settings.operation {
        Operation::Grow => grow(&inside, out, r, f, px)?,
        Operation::Shrink => shrink(&inside, out, r, f, px)?,
        Operation::Open => opening(&inside, out, middle, r, f, &mut cancelled)?,
        Operation::Close => {
            let grown = grow(&inside, middle, r, 0.0, px)?;
            cancelled()?;
            let closed = shrink(&grown, out, r, f, px)?;
            combine(&closed, &inside.crop(&out)?, |c, a| c.max(a))?
        }
        Operation::TopHatBright => bright_top_hat(&inside, out, middle, r, f, &mut cancelled)?,
        // close(A) - A = (not A) - open(not A): the bright top-hat of the outside (duality of
        // opening and closing), so its feather works the same way.
        Operation::TopHatDark => {
            bright_top_hat(&complement(&inside), out, middle, r, f, &mut cancelled)?
        }
    };
    cancelled()?;
    Ok(result)
}

/// Opening of the 0/1 set `set` on `out` (shrink without a fade onto `middle`, then grow with
/// the fade), kept inside `set`.
fn opening(
    set: &Field,
    out: Region,
    middle: Region,
    r: f64,
    f: f64,
    cancelled: &mut impl FnMut() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let core = shrink(set, middle, r, 0.0, out.px)?;
    cancelled()?;
    let opened = grow(&core, out, r, f, out.px)?;
    combine(&opened, &set.crop(&out)?, |o, a| o.min(a))
}

/// `set - open(set)` on `out`: the parts of `set` narrower than the disc.
fn bright_top_hat(
    set: &Field,
    out: Region,
    middle: Region,
    r: f64,
    f: f64,
    cancelled: &mut impl FnMut() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let opened = opening(set, out, middle, r, f, cancelled)?;
    combine(&set.crop(&out)?, &opened, |a, o| a - o)
}

/// 1 where channel 0 of `mask` is at least `level`, else 0 (NaN is outside).
pub fn threshold(mask: &Field, level: f32) -> Field {
    let mask = crate::common::channel0(mask);
    crate::common::map1(FieldKind::Mask, Unit::None, &mask, |v| {
        if v >= level { 1.0 } else { 0.0 }
    })
}

/// Dilation of the 0/1 set `set` by a disc of `r` metres on `out`, with an outward fade of `f`
/// metres: 1 where `e <= r`, else `1 - smoothstep(r, r + f, e)`, with `e` the distance to the
/// edge of `set` (see [`edge_distance`]).
fn grow(set: &Field, out: Region, r: f64, f: f64, px: f64) -> Result<Field, NodeError> {
    let d = distance::edt_banded(set, out, 0.5, r + f + px)?;
    let (r, f, half) = (r as f32, f as f32, (0.5 * px) as f32);
    Ok(map_distance(&d, |d| {
        let e = edge_distance(d, half);
        if e <= r {
            1.0
        } else if f > 0.0 {
            1.0 - fmath::smoothstep(r, r + f, e)
        } else {
            0.0
        }
    }))
}

/// Erosion of the 0/1 set `set` by a disc of `r` metres on `out`, with a fade of `f` metres
/// beyond its edge: inside `set`, 1 where `e > r`, else `smoothstep(r - f, r, e)`, with `e` the
/// distance to the edge of the outside; 0 outside `set`.
fn shrink(set: &Field, out: Region, r: f64, f: f64, px: f64) -> Result<Field, NodeError> {
    let outside = complement(set);
    let d = distance::edt_banded(&outside, out, 0.5, r + px)?;
    let (r, f, half) = (r as f32, f as f32, (0.5 * px) as f32);
    Ok(map_distance(&d, |d| {
        let e = edge_distance(d, half);
        if d <= 0.0 {
            0.0
        } else if e > r {
            1.0
        } else if f > 0.0 {
            fmath::smoothstep(r - f, r, e)
        } else {
            0.0
        }
    }))
}

/// The distance from a pixel centre to the edge of a set, half-way between its outermost pixel
/// centres and the next ones (as `ops::distance::signed_edt_banded`), given the distance `d`
/// to the nearest centre of the set: `d - px / 2` outside, 0 on the set. Measured this way,
/// growing a straight edge moves it by the radius at every resolution.
fn edge_distance(d: f32, half_px: f32) -> f32 {
    if d > 0.0 { d - half_px } else { 0.0 }
}

/// `1 - set` on the same region.
fn complement(set: &Field) -> Field {
    crate::common::map1(FieldKind::Mask, Unit::None, set, |v| 1.0 - v)
}

/// A Mask field of `value(d)` for every distance `d` of `distance`.
fn map_distance(distance: &Field, value: impl Fn(f32) -> f32 + Sync) -> Field {
    crate::common::map1(FieldKind::Mask, Unit::None, distance, value)
}

/// `op(a, b)` per pixel, two Mask fields on one region.
fn combine(a: &Field, b: &Field, op: impl Fn(f32, f32) -> f32 + Sync) -> Result<Field, NodeError> {
    crate::common::map2(FieldKind::Mask, Unit::None, a, b, op)
}

/// The evaluator graphs, goldens and CLI fixture shared by the tests of Mask Morphology and Mask
/// Regions: fBm Noise into Band Select (the highlands as a mask) into the node under test.
#[cfg(test)]
pub(crate) mod test_graphs {
    #![allow(clippy::unwrap_used)]
    use std::sync::Arc;
    use terrane_core::data::Data;
    use terrane_core::eval::budget::Budget;
    use terrane_core::eval::engine::Engine;
    use terrane_core::eval::request::{CancelToken, EvalOpts};
    use terrane_core::field::Field;
    use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
    use terrane_core::params::{ParamValue, Params};
    use terrane_core::project::format::Project;
    use terrane_core::region::Region;
    use terrane_core::registry::Registry;
    use terrane_core::world::WorldInfo;
    use terrane_testkit::golden::Golden;
    use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

    /// Height a mask of 1 is shown at in the golden hillshades (metres).
    const SHADE_HEIGHT_M: f64 = 400.0;

    pub fn registry() -> Arc<Registry> {
        let mut r = Registry::new();
        crate::register(&mut r);
        Arc::new(r)
    }

    pub fn engine() -> Engine {
        Engine::new(registry(), Budget::new(1 << 30))
    }

    /// Noise "Terrain" into Band Select "Highlands"; returns the graph and the mask node.
    pub fn source_graph() -> (GraphDoc, NodeId) {
        let mut g = GraphDoc::new();
        let mut noise = NodeDoc::new("basic.noise");
        noise.label = Some("Terrain".into());
        noise.params.set("seed", ParamValue::Seed(31));
        noise.params.set("period", ParamValue::Float(3000.0));
        noise.params.set("amplitude", ParamValue::Float(1200.0));
        noise.params.set("base", ParamValue::Float(400.0));
        let noise = g.add_node(noise);
        let mut band = NodeDoc::new("basic.band_select");
        band.label = Some("Highlands".into());
        band.pos = [240.0, 0.0];
        band.params.set("low", ParamValue::Float(1020.0));
        band.params.set("high", ParamValue::Float(16_384.0));
        band.params.set("falloff", ParamValue::Float(15.0));
        let band = g.add_node(band);
        g.connect(Edge {
            from: PortRef::new(noise, "height"),
            to: PortRef::new(band, "height"),
            slot: 0,
        })
        .unwrap();
        (g, band)
    }

    /// Adds node `type_id` labelled `label` with `params`, fed by the mask of `source`.
    pub fn add_mask_node(
        g: &mut GraphDoc,
        source: NodeId,
        type_id: &str,
        label: &str,
        params: &Params,
    ) -> NodeId {
        let mut doc = NodeDoc::new(type_id);
        doc.label = Some(label.into());
        doc.params = params.clone();
        doc.pos = [480.0, 120.0 * g.nodes.len() as f32];
        let n = g.add_node(doc);
        g.connect(Edge {
            from: PortRef::new(source, "mask"),
            to: PortRef::new(n, "mask"),
            slot: 0,
        })
        .unwrap();
        n
    }

    /// Output `port` of node `n` on `r`, as a build request (context resolution 1024).
    pub fn evaluate(e: &Engine, g: &GraphDoc, n: NodeId, port: &str, r: Region) -> Field {
        let opts = EvalOpts {
            world: WorldInfo::default(),
            bypass_cache: true,
            ..EvalOpts::build(1024)
        };
        let snap = GraphSnapshot::new(g.clone(), 0);
        let d = e
            .evaluate(&snap, &PortRef::new(n, port), r, &opts, &CancelToken::new())
            .unwrap();
        let Data::Field(f) = d else {
            panic!("not a field")
        };
        (*f).clone()
    }

    /// Checks `mask` against `golden/<dir>/mask.tgf` and the hillshade of the mask raised to
    /// [`SHADE_HEIGHT_M`] (`TERRANE_BLESS=1` rewrites them).
    pub fn check_golden(dir: &str, mask: &Field) {
        let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
        golden
            .check_field(&format!("{dir}/mask"), mask, 2.0 / 65535.0)
            .unwrap_or_else(|err| panic!("{err}"));
        let opts = ShadeOpts {
            z_scale: SHADE_HEIGHT_M,
            ..ShadeOpts::default()
        };
        let r = mask.region;
        let png = encode_png(r.w, r.h, 1, &hillshade(mask, opts)).unwrap();
        golden
            .check_bytes(&format!("{dir}/mask.hillshade.png"), &png)
            .unwrap_or_else(|err| panic!("{err}"));
    }

    /// The nodes of the CLI fixture `tests/fixtures/m25/HR3.terrane`: label, type id, params.
    pub fn fixture_nodes() -> Vec<(&'static str, &'static str, Params)> {
        let morph = |op: &str, radius: f64, feather: f64| {
            Params::new()
                .with("operation", ParamValue::Enum(op.into()))
                .with("radius", ParamValue::Float(radius))
                .with("feather", ParamValue::Float(feather))
        };
        let regions = |mode: &str| Params::new().with("mode", ParamValue::Enum(mode.into()));
        let m = "basic.mask_morphology";
        let r = "basic.mask_regions";
        vec![
            ("Grown", m, morph("grow", 300.0, 150.0)),
            ("Shrunk", m, morph("shrink", 300.0, 150.0)),
            ("Opened", m, morph("open", 400.0, 100.0)),
            ("Closed", m, morph("close", 400.0, 100.0)),
            ("Thin Parts", m, morph("tophat_bright", 400.0, 50.0)),
            ("Narrow Gaps", m, morph("tophat_dark", 400.0, 50.0)),
            (
                "Small Areas Removed",
                r,
                regions("remove_small").with("min_area", ParamValue::Float(4.0)),
            ),
            (
                "Largest Areas",
                r,
                regions("keep_largest").with("keep_count", ParamValue::Int(3)),
            ),
            ("Skeleton", r, regions("skeleton")),
            ("Centre Distance", r, regions("centre_distance")),
        ]
    }

    /// The CLI fixture project, built from [`fixture_nodes`].
    pub fn fixture_project() -> Project {
        let (mut g, source) = source_graph();
        for (label, type_id, params) in fixture_nodes() {
            add_mask_node(&mut g, source, type_id, label, &params);
        }
        let mut p = Project::new("HR3 mask morphology and mask regions");
        p.graph = g;
        p
    }

    /// The path of the CLI fixture.
    pub fn fixture_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/fixtures/m25/HR3.terrane")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use std::sync::Arc;
    use terrane_core::ctx::MemBackend;
    use terrane_core::eval::engine::Engine;
    use terrane_core::graph::{GraphDoc, NodeId};
    use terrane_core::params::ParamValue;
    use terrane_core::world::WorldInfo;
    use terrane_testkit::cfg::Tier;

    fn never() -> Result<(), NodeError> {
        Ok(())
    }

    fn settings(operation: Operation, radius_m: f64, feather_m: f64) -> Settings {
        Settings {
            operation,
            radius_m,
            threshold: 0.5,
            feather_m,
        }
    }

    /// A 0/1 mask of the pixels whose centre lies within `radius_px` of pixel `(cx, cy)`.
    fn disc(r: Region, cx: i64, cy: i64, radius_px: f64) -> Field {
        let [ix, iy] = r.world_px();
        Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            let dx = (ix + i64::from(x) - cx) as f64;
            let dy = (iy + i64::from(y) - cy) as f64;
            if (dx * dx + dy * dy).sqrt() <= radius_px {
                1.0
            } else {
                0.0
            }
        })
    }

    fn union(a: &Field, b: &Field) -> Field {
        combine(a, b, f32::max).unwrap()
    }

    /// Every inside pixel of `a` is inside `b`.
    fn is_subset(a: &Field, b: &Field) -> bool {
        a.data()
            .iter()
            .zip(b.data())
            .all(|(x, y)| *x < 0.5 || *y >= 0.5)
    }

    fn count(f: &Field) -> usize {
        f.data().iter().filter(|v| **v >= 0.5).count()
    }

    /// Runs `s` on `src` for the output region `out` (the source must cover the halo).
    fn run(s: &Settings, src: &Field, out: Region) -> Field {
        morph(s, src, out, never).unwrap()
    }

    #[test]
    fn grow_by_a_radius_reaches_exactly_that_far() {
        let r = Region::on_grid(10.0, -20, -20, 41, 41);
        let mut m = Field::new(FieldKind::Mask, r.expand_px(20));
        m.set(40, 40, 0, 1.0); // world pixel (0, 0)
        let g = run(&settings(Operation::Grow, 50.0, 0.0), &m, r);
        assert!(g.data().iter().all(|v| *v == 0.0 || *v == 1.0));
        // centres within 50 m of the edge half a pixel (5 m) around the seed
        assert_eq!(count(&g), count(&disc(r, 0, 0, 5.5)));
        assert!(g.bits_eq(&disc(r, 0, 0, 5.5)));
    }

    #[test]
    fn shrink_is_the_grow_of_the_outside() {
        let r = Region::on_grid(10.0, 0, 0, 60, 60);
        let src = disc(r.expand_px(30), 30, 30, 20.0);
        let s = run(&settings(Operation::Shrink, 50.0, 0.0), &src, r);
        // Kept: the pixels more than 50 m from the outside's edge, 5.5 px from its centres.
        // The nearest outside centre of (30, 44) is (31, 50), 6.08 px away; of (30, 45) it is
        // the same pixel, 5.10 px away.
        assert_eq!(s.get(30, 30, 0), Some(1.0));
        assert_eq!(s.get(30, 44, 0), Some(1.0));
        assert_eq!(s.get(30, 45, 0), Some(0.0));
    }

    #[test]
    fn grow_then_shrink_equals_close() {
        let out = Region::on_grid(8.0, 0, 0, 96, 80);
        let close = settings(Operation::Close, 40.0, 0.0);
        let src_region = out.expand_px(close.halo_px(out.px));
        // Two discs with a gap of 3 px (30 m) between them, bridged by a disc of 40 m.
        let src = union(
            &disc(src_region, 30, 40, 14.0),
            &disc(src_region, 62, 40, 14.0),
        );
        let closed = run(&close, &src, out);
        let grow_s = settings(Operation::Grow, 40.0, 0.0);
        let shrink_s = settings(Operation::Shrink, 40.0, 0.0);
        let middle = out.expand_px(shrink_s.halo_px(out.px));
        let grown = run(&grow_s, &src, middle);
        let chained = run(&shrink_s, &grown, out);
        assert!(closed.bits_eq(&chained));
        // The gap between the discs is bridged.
        assert_eq!(closed.get(46, 40, 0), Some(1.0));
        assert_eq!(src.crop(&out).unwrap().get(46, 40, 0), Some(0.0));
    }

    #[test]
    fn open_removes_a_disc_smaller_than_the_radius_and_keeps_a_larger_one() {
        let out = Region::on_grid(10.0, 0, 0, 120, 60);
        let open = settings(Operation::Open, 60.0, 0.0);
        let src_region = out.expand_px(open.halo_px(out.px));
        let small = disc(src_region, 25, 30, 4.0); // radius 40 m < 60 m
        let large = disc(src_region, 80, 30, 15.0); // radius 150 m > 60 m
        let src = union(&small, &large);
        let opened = run(&open, &src, out);
        let small_out = small.crop(&out).unwrap();
        let large_out = large.crop(&out).unwrap();
        for (i, v) in opened.data().iter().enumerate() {
            if small_out.data()[i] > 0.0 {
                assert_eq!(*v, 0.0, "small disc pixel {i} kept");
            }
        }
        // A disc larger than the structuring disc stays: open is inside it and loses at most a
        // few rim pixels to the digital discs (8 of 709 here).
        assert!(is_subset(&opened, &large_out));
        assert!(count(&opened) * 100 >= count(&large_out) * 98);
        assert_eq!(opened.get(80, 30, 0), Some(1.0));
    }

    #[test]
    fn top_hats_are_the_differences() {
        let out = Region::on_grid(10.0, 0, 0, 120, 60);
        let src_region = out.expand_px(settings(Operation::Open, 60.0, 0.0).halo_px(10.0));
        let small = disc(src_region, 25, 30, 4.0);
        let large = disc(src_region, 80, 30, 15.0);
        let src = union(&small, &large);
        let bright = run(&settings(Operation::TopHatBright, 60.0, 0.0), &src, out);
        let small_out = small.crop(&out).unwrap();
        let large_out = large.crop(&out).unwrap();
        // the small disc and at most a few rim pixels of the large one
        assert!(is_subset(&small_out, &bright));
        assert!(is_subset(&bright, &src.crop(&out).unwrap()));
        assert!((count(&bright) - count(&small_out)) * 100 <= count(&large_out) * 2);
        // A hole of radius 2 px in the large disc is the dark top-hat.
        let mut holed = src.clone();
        let hole = disc(src_region, 80, 30, 2.0);
        for (v, h) in holed.data_mut().iter_mut().zip(hole.data()) {
            if *h > 0.0 {
                *v = 0.0;
            }
        }
        let dark = run(&settings(Operation::TopHatDark, 60.0, 0.0), &holed, out);
        let hole_out = hole.crop(&out).unwrap();
        assert!(is_subset(&hole_out, &dark));
        assert!(dark.data().iter().all(|v| *v == 0.0 || *v == 1.0));
        // nothing of the input itself, and nothing far from the hole and the rims
        let holed_out = holed.crop(&out).unwrap();
        assert!(
            dark.data()
                .iter()
                .zip(holed_out.data())
                .all(|(d, a)| *d * *a == 0.0)
        );
        assert_eq!(dark.get(25, 30, 0), Some(0.0));
        assert_eq!(dark.get(50, 30, 0), Some(0.0));
    }

    #[test]
    fn feather_softens_the_edge_on_the_right_side() {
        let out = Region::on_grid(10.0, -40, -40, 81, 81);
        let s = settings(Operation::Grow, 100.0, 100.0);
        let mut m = Field::new(FieldKind::Mask, out.expand_px(s.halo_px(10.0)));
        let [ox, oy] = m.region.world_px();
        m.set((-ox) as u32, (-oy) as u32, 0, 1.0);
        let g = run(&s, &m, out);
        // centre at (40, 40), edge at 5 m: hard to 105 m, fades out to 0 at 205 m
        assert_eq!(g.get(50, 40, 0), Some(1.0));
        let mid = g.get(55, 40, 0).unwrap();
        let want = 1.0 - fmath::smoothstep(100.0, 200.0, 145.0);
        assert!((mid - want).abs() < 1e-6, "{mid}");
        assert!(g.get(60, 40, 0).unwrap() > 0.0);
        assert_eq!(g.get(61, 40, 0), Some(0.0));
        // a shrink fades out beyond its hard edge and stays 0 outside the input
        let sh = settings(Operation::Shrink, 50.0, 50.0);
        let src = disc(out.expand_px(sh.halo_px(10.0)), 0, 0, 20.0);
        let k = run(&sh, &src, out);
        assert_eq!(k.get(40, 40, 0), Some(1.0));
        assert_eq!(k.get(40 + 21, 40, 0), Some(0.0));
        // world (17, 0) is 3.6 px from the outside: inside the 5 px fade
        let fringe = k.get(40 + 17, 40, 0).unwrap();
        assert!(fringe > 0.0 && fringe < 1.0, "{fringe}");
    }

    #[test]
    fn radius_zero_keeps_the_thresholded_mask() {
        let r = Region::on_grid(5.0, 3, -2, 30, 20);
        let src = Field::from_fn(FieldKind::Mask, r.expand_px(2), |x, y, _| {
            ((x * 7 + y * 3) % 10) as f32 / 10.0
        });
        let want = threshold(&src.crop(&r).unwrap(), 0.5);
        for op in [
            Operation::Grow,
            Operation::Shrink,
            Operation::Open,
            Operation::Close,
        ] {
            let got = run(&settings(op, 0.0, 0.0), &src, r);
            assert!(got.bits_eq(&want), "{op:?}");
        }
    }

    #[test]
    fn bad_params_are_errors_not_panics() {
        let p = Params::defaults(PARAMS).with("radius", ParamValue::Float(f64::NAN));
        assert!(Settings::from_params(&p).is_err());
        let p = Params::defaults(PARAMS).with("operation", ParamValue::Enum("melt".into()));
        assert!(Settings::from_params(&p).is_err());
        assert_eq!(MaskMorphology.halo_m(&p, 10.0, "mask"), 0.0);
        // a source too small is a contract error, not a panic
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let s = settings(Operation::Grow, 3.0, 0.0);
        assert!(morph(&s, &Field::new(FieldKind::Mask, r), r, never).is_err());
    }

    #[test]
    fn node_halo_matches_the_steps_and_tiles_equal_the_whole() {
        let p = Params::defaults(PARAMS)
            .with("operation", ParamValue::Enum("close".into()))
            .with("radius", ParamValue::Float(35.0))
            .with("feather", ParamValue::Float(20.0));
        let s = Settings::from_params(&p).unwrap();
        // close: two hard bands of r + px = 45 m at 10 m: 5 px each
        assert_eq!(s.halo_px(10.0), 10);
        assert_eq!(MaskMorphology.halo_m(&p, 10.0, "mask"), 100.0);
        let whole = Region::on_grid(10.0, -7, 4, 64, 48);
        let src_region = whole.expand_px(s.halo_px(10.0));
        let [ix, iy] = src_region.world_px();
        let src = Field::from_fn(FieldKind::Mask, src_region, |x, y, _| {
            terrane_core::ops::hash::hash_unit(3, 0, ix + i64::from(x), iy + i64::from(y), 0)
        });
        let mut b = MemBackend::new(&SPEC, whole)
            .with_params(&p)
            .unwrap()
            .input("mask", src.clone());
        b.run(&MaskMorphology).unwrap();
        let full = b.output_field("mask").unwrap().clone();
        let tile = Region::on_grid(10.0, 10, 20, 23, 17);
        let part = run(&s, &src.crop(&tile.expand_px(10)).unwrap(), tile);
        assert!(part.bits_eq(&full.crop(&tile).unwrap()));
    }

    #[test]
    fn one_and_four_threads_give_the_same_bits() {
        let s = settings(Operation::TopHatBright, 120.0, 40.0);
        let out = Region::on_grid(10.0, 0, 0, 200, 150);
        let src_region = out.expand_px(s.halo_px(10.0));
        let [ix, iy] = src_region.world_px();
        let src = Field::from_fn(FieldKind::Mask, src_region, |x, y, _| {
            let v = terrane_core::ops::hash::hash_unit(
                9,
                1,
                (ix + i64::from(x)) / 6,
                (iy + i64::from(y)) / 6,
                0,
            );
            if v > 0.6 { 1.0 } else { 0.0 }
        });
        let at = |threads| {
            let pool = terrane_core::eval::threads::EvalPool::new("t", threads, 0).unwrap();
            pool.install(|| run(&s, &src, out))
        };
        assert!(at(1).bits_eq(&at(4)));
    }

    // ----- through the evaluator -----

    /// Goldens at 256 px on the default world (64 m pixels) of three operations on the
    /// highlands of fBm noise. `TERRANE_BLESS=1` rewrites them.
    #[test]
    fn goldens_of_grow_open_and_close() {
        let e = test_graphs::engine();
        let r = WorldInfo::default().grid_region(256);
        for (dir, label) in [
            ("mask_morphology_grow", "Grown"),
            ("mask_morphology_open", "Opened"),
            ("mask_morphology_close", "Closed"),
        ] {
            let (mut g, source) = test_graphs::source_graph();
            let (_, type_id, p) = test_graphs::fixture_nodes()
                .into_iter()
                .find(|(l, _, _)| *l == label)
                .unwrap();
            let n = test_graphs::add_mask_node(&mut g, source, type_id, label, &p);
            let mask = test_graphs::evaluate(&e, &g, n, "mask", r);
            assert!(mask.all_finite(), "{label}");
            test_graphs::check_golden(dir, &mask);
        }
    }

    /// Structural coherence of output `mask` of node `n`, 256 px against 512 px: the smaller of
    /// the two covers (the 512 px mask cut at 0.5 inside the 256 px one grown by `cells`, and
    /// the 256 px mask inside the 512 px one box-filtered and grown by `cells`), and the RMS
    /// difference of the 256 px result and the 512 px one box-filtered (of the range 0..1).
    fn coherence(e: &Engine, g: &GraphDoc, n: NodeId, cells: u32) -> (f64, f64) {
        use terrane_testkit::metrics::{box_down, field_diff, stream_overlap};
        let w = WorldInfo::default();
        let lo = test_graphs::evaluate(e, g, n, "mask", w.grid_region(256));
        let hi = test_graphs::evaluate(e, g, n, "mask", w.grid_region(512));
        let down = box_down(&hi, 2).unwrap();
        let fine_covered = stream_overlap(&lo, &hi, 0.5, cells).unwrap();
        let coarse_covered = stream_overlap(&down, &lo, 0.5, cells).unwrap();
        let mut diff = field_diff(&lo, &down).unwrap();
        diff.range = 1.0;
        (fine_covered.min(coarse_covered), diff.rel_rms())
    }

    /// Rule 4 for this node is this structural test. The harness' RMS bound (2 % of the range)
    /// does not fit a mask cut at a threshold: its edge moves by up to half a pixel between
    /// resolutions, and the fBm input itself gains small islands at 512 px (input: RMS 4.1 %;
    /// operations 5-9 %, the top-hats highest as they are made of thin parts; the harness'
    /// smooth test pattern gives 3.7 % for Grow). Every operation (radius 400 m, default
    /// feather): the masks cut at 0.5 at 256 px and 512 px cover each other within one 256 px
    /// cell for at least 95 % of their pixels; the top-hats, made of thin parts, within two
    /// cells (the dilation of the stream-overlap test, contract 5).
    #[test]
    fn every_operation_is_coherent_across_resolutions() {
        let e = test_graphs::engine();
        let (g, source) = test_graphs::source_graph();
        let (input_cover, input_rms) = coherence(&e, &g, source, 1);
        println!("input: cover {input_cover:.4}, rms {input_rms:.4}");
        for (op, _) in OPERATIONS {
            let (mut g, source) = test_graphs::source_graph();
            let p = Params::defaults(PARAMS)
                .with("operation", ParamValue::Enum((*op).into()))
                .with("radius", ParamValue::Float(400.0));
            let n = test_graphs::add_mask_node(&mut g, source, SPEC.type_id, "Under Test", &p);
            let thin_parts = op.starts_with("tophat");
            let (cover, rms) = coherence(&e, &g, n, if thin_parts { 2 } else { 1 });
            println!("{op}: cover {cover:.4}, rms {rms:.4}");
            assert!(cover >= 0.95, "{op}: cover {cover}");
        }
    }

    /// The CLI fixture `tests/fixtures/m25/HR3.terrane` is the graph of
    /// [`test_graphs::fixture_project`] (`TERRANE_BLESS=1` or a missing file writes it), and it
    /// passes the graph check.
    #[test]
    fn cli_fixture_project_matches_the_code() {
        let path = test_graphs::fixture_path();
        let want = test_graphs::fixture_project();
        if terrane_testkit::golden::bless_requested() || !path.exists() {
            want.save(&path).unwrap();
        }
        let doc = terrane_core::project::format::Project::load(&path)
            .unwrap()
            .project;
        let reg = test_graphs::registry();
        assert!(doc.placeholders(&reg).is_empty());
        assert!(
            doc.graph.check(&reg).is_empty(),
            "{:?}",
            doc.graph.check(&reg)
        );
        assert_eq!(doc.graph, want.graph);
    }

    /// Speed (`cargo test -p terrane-pack-basic --lib mask_morphology_speed -- --ignored
    /// --nocapture`): best of 3 single-thread runs on 1024 x 1024 pixels of 16 m, a blob mask.
    #[test]
    #[ignore]
    fn mask_morphology_speed() {
        let out = Region::on_grid(16.0, 33, 21, 1024, 1024);
        let pool = terrane_core::eval::threads::EvalPool::new("speed", 1, 0).unwrap();
        for (label, op, radius, feather) in [
            ("grow 200 m, feather 100 m", Operation::Grow, 200.0, 100.0),
            ("shrink 200 m", Operation::Shrink, 200.0, 0.0),
            ("open 200 m, feather 100 m", Operation::Open, 200.0, 100.0),
            ("close 800 m", Operation::Close, 800.0, 0.0),
            (
                "top-hat (bright) 200 m",
                Operation::TopHatBright,
                200.0,
                0.0,
            ),
        ] {
            let s = settings(op, radius, feather);
            let src_region = out.expand_px(s.halo_px(out.px));
            let [ix, iy] = src_region.world_px();
            let src = Field::from_fn(FieldKind::Mask, src_region, |x, y, _| {
                let cell = |v: i64| v.div_euclid(40);
                terrane_core::ops::hash::hash_unit(
                    2,
                    0,
                    cell(ix + i64::from(x)),
                    cell(iy + i64::from(y)),
                    0,
                )
            });
            let mut best = f64::MAX;
            for _ in 0..3 {
                let t = std::time::Instant::now();
                let f = pool.install(|| run(&s, &src, out));
                best = best.min(t.elapsed().as_secs_f64());
                assert!(f.all_finite());
            }
            let ns = best * 1e9 / out.pixel_count() as f64;
            println!("{label}: {ns:.1} ns/px");
        }
    }

    #[test]
    fn conformance_of_this_node() {
        let report =
            terrane_testkit::conformance::check_node(Arc::new(MaskMorphology), Tier::from_env());
        println!("{}", report.summary());
        assert!(report.is_ok(), "{}", report.summary());
    }

    /// Rule 4 is not skipped: `check_pack` (the pack test `check_pack_conformance` uses the
    /// same call) runs the RMS test of resolution coherence on Mask Morphology and it passes.
    #[test]
    fn rule_4_runs_through_check_pack() {
        use terrane_testkit::conformance::{Rule, check_pack};
        let pack = check_pack(
            |r: &mut terrane_core::registry::Registry| r.add(MaskMorphology),
            Tier::from_env(),
        );
        let node = pack
            .nodes
            .iter()
            .find(|n| n.type_id == SPEC.type_id)
            .unwrap();
        assert!(node.passed(Rule::Coherence), "{}", node.summary());
        assert!(node.is_ok(), "{}", node.summary());
    }
}
