//! N02: every Landform kind through the conformance harness (rules 1-11), with the kind fixed
//! (the `kind` enum of a test copy of the spec has that kind only, so every random parameter set
//! keeps it), and the conform path (declared low-resolution base region) on.
//!
//! `cargo test -p terrane-pack-landform --test kinds -- --nocapture` prints the reports;
//! `TERRANE_TIER=full` runs the full tier.
//!
//! HR14 adds the measures of the new kinds at their defaults: the Cirque's wall and floor
//! slopes (Evans and Cox 1974), the Basalt Columns count per area against the hex lattice, and
//! tiles equal to the whole at a pixel size that resolves plates and columns.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Instant;
use terrane_core::ctx::EvalCtx;
use terrane_core::ctx::MemBackend;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::node::{InputPlan, Node};
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::spec::NodeSpec;
use terrane_core::world::WorldInfo;
use terrane_pack_landform::landform::{Landform, SPEC};
use terrane_pack_landform::shape::{COLUMN_SPACING_FACTOR, KIND_OPTIONS, Kind, hex_centre};
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::Checker;

/// The blend modes that use the conform low-pass.
const CONFORM_MODES: [(&str, &str); 4] = [
    ("replace", "Replace"),
    ("max", "Max"),
    ("smooth_max", "Smooth max"),
    ("min", "Min"),
];

/// The Landform with one kind (and, for the conform path, a fixed `conform` and the modes that
/// read the low-pass).
struct OneKind {
    spec: &'static NodeSpec,
}

impl OneKind {
    fn new(kind: Kind, conform: Option<f64>) -> Self {
        let i = kind as usize;
        let params: Vec<ParamSpec> = SPEC
            .params
            .iter()
            .map(|p| match (p.id, p.kind) {
                ("kind", ParamKind::Enum { .. }) => ParamSpec {
                    kind: ParamKind::Enum {
                        options: &KIND_OPTIONS[i..i + 1],
                        default: KIND_OPTIONS[i].0,
                    },
                    ..*p
                },
                // conform: a fixed value (soft range = hard range = the value), so every random
                // parameter set keeps the low-pass on
                (
                    "conform",
                    ParamKind::Float {
                        step, unit, log, ..
                    },
                ) if conform.is_some() => {
                    let c = conform.unwrap_or(0.0);
                    ParamSpec {
                        kind: ParamKind::Float {
                            min: c,
                            max: c,
                            soft_min: c,
                            soft_max: c,
                            default: c,
                            step,
                            unit,
                            log,
                        },
                        ..*p
                    }
                }
                // with conform on: only the modes that read the low-pass, Replace by default
                ("mode", ParamKind::Enum { .. }) if conform.is_some() => ParamSpec {
                    kind: ParamKind::Enum {
                        options: &CONFORM_MODES,
                        default: "replace",
                    },
                    ..*p
                },
                _ => *p,
            })
            .collect();
        let spec = NodeSpec {
            params: Box::leak(params.into_boxed_slice()),
            ..SPEC
        };
        Self {
            spec: Box::leak(Box::new(spec)),
        }
    }
}

impl Node for OneKind {
    fn spec(&self) -> &'static NodeSpec {
        self.spec
    }
    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        Landform.input_regions(p, out, w)
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        Landform.eval(ctx)
    }
}

fn check(kind: Kind, conform: Option<f64>) {
    let node = Arc::new(OneKind::new(kind, conform));
    let t = Instant::now();
    let r = Checker::new(node.clone()).tier(Tier::from_env()).run();
    println!(
        "{} conform {conform:?}: {:.1} s\n{}",
        kind.label(),
        t.elapsed().as_secs_f64(),
        r.summary()
    );
    assert!(r.is_ok(), "{}", r.summary());
}

#[test]
fn every_kind_passes_every_rule() {
    for k in Kind::ALL {
        check(k, None);
    }
}

/// The conform path: a declared low-resolution base region (rule 3a tiles, rule 10 grown
/// region), Replace in parameter set 0 and the other modes that read the low-pass in the random
/// sets.
#[test]
fn the_conform_path_is_tile_invariant_for_every_kind() {
    for k in Kind::ALL {
        check(k, Some(0.75));
    }
}

#[test]
fn the_one_kind_wrapper_fixes_the_kind() {
    let n = OneKind::new(Kind::Gorge, Some(0.5));
    let kind = n.spec.params.iter().find(|p| p.id == "kind").unwrap();
    assert!(
        matches!(kind.kind, ParamKind::Enum { options, default: "gorge" } if options.len() == 1)
    );
    let mode = n.spec.params.iter().find(|p| p.id == "mode").unwrap();
    assert!(matches!(
        mode.kind,
        ParamKind::Enum {
            default: "replace",
            ..
        }
    ));
    assert!(n.spec.validate().is_ok(), "{:?}", n.spec.validate());
}

/// The world centre (metres) of the default world, where a default landform sits.
const CENTRE: f64 = 8192.0;

fn kind_params(kind: Kind) -> Params {
    Params::defaults(SPEC.params).with("kind", ParamValue::Enum(kind.id().into()))
}

/// The height of `p` on a square region of `size_px` pixels of `px` metres around the centre.
fn render_centre(p: &Params, px: f64, size_px: u32) -> Field {
    let first = (CENTRE / px).round() as i64 - size_px as i64 / 2;
    let r = Region::on_grid(px, first, first, size_px, size_px);
    let mut b = MemBackend::new(&SPEC, r)
        .with_params(p)
        .unwrap()
        .with_seed(1);
    b.run(&Landform).unwrap();
    b.output_field("height").unwrap().as_ref().clone()
}

/// Tangents of 30 and 10 degrees.
const TAN_30: f64 = 0.577_350_269_189_625_8;
const TAN_10: f64 = 0.176_326_980_708_464_97;

/// Slope (rise over run) at an inner pixel (central differences).
fn slope(f: &Field, x: u32, y: u32) -> f64 {
    let h = |x: u32, y: u32| f.get(x, y, 0).unwrap() as f64;
    let gx = (h(x + 1, y) - h(x - 1, y)) / (2.0 * f.region.px);
    let gy = (h(x, y + 1) - h(x, y - 1)) / (2.0 * f.region.px);
    (gx * gx + gy * gy).sqrt()
}

/// The world-centre offset (metres) of pixel `(x, y)`.
fn offset_m(f: &Field, x: u32, y: u32) -> (f64, f64) {
    let c = f.region.rect().min;
    let px = f.region.px;
    (
        c.x + (x as f64 + 0.5) * px - CENTRE,
        c.y + (y as f64 + 0.5) * px - CENTRE,
    )
}

fn percentile(mut v: Vec<f64>, q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// Evans and Cox 1974: the headwall of a cirque is steeper than 30 degrees, its floor gentle.
/// At the defaults (Size 3 km, Height 1.5 km, warp, outline noise and detail on): the median
/// slope of the back wall (behind the centre, between a quarter and three quarters of the crest
/// height) is above 30 degrees, and 95 % of the floor within 400 m of the centre is below 10.
#[test]
fn cirque_wall_is_steeper_than_30_degrees_and_floor_below_10() {
    let f = render_centre(&kind_params(Kind::Cirque), 10.0, 720);
    let (w, h) = (f.region.w, f.region.h);
    let mut crest: f64 = 0.0;
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let (dx, dy) = offset_m(&f, x, y);
            if dx < -0.7 * (dx * dx + dy * dy).sqrt() {
                crest = crest.max(f.get(x, y, 0).unwrap() as f64);
            }
        }
    }
    let (mut wall, mut floor) = (Vec::new(), Vec::new());
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let (dx, dy) = offset_m(&f, x, y);
            let r = (dx * dx + dy * dy).sqrt();
            let z = f.get(x, y, 0).unwrap() as f64;
            // the inner face only: between the crest and the centre, on the back side
            if dx < -0.7 * r && r < 1800.0 && z > 0.25 * crest && z < 0.75 * crest {
                wall.push(slope(&f, x, y));
            }
            if r < 400.0 {
                floor.push(slope(&f, x, y));
            }
        }
    }
    let wall_median = percentile(wall.clone(), 0.5);
    let floor_95 = percentile(floor, 0.95);
    println!(
        "cirque: crest {crest:.0} m, wall median slope {wall_median:.3} ({} px), floor 95 % {floor_95:.3}",
        wall.len()
    );
    assert!(crest > 1200.0, "crest {crest}");
    assert!(wall.len() > 500);
    assert!(wall_median > TAN_30, "wall {wall_median}");
    assert!(floor_95 < TAN_10, "floor {floor_95}");
}

/// The Basalt Columns have one flat top per column of the hex lattice: the flat components
/// found in the output (pixels equal to their four neighbours) with their centroid inside a
/// window are as many as the lattice centres inside it, within 1.
#[test]
fn basalt_column_count_per_area_equals_the_hex_lattice_count() {
    let p = kind_params(Kind::BasaltColumns)
        .with("warp_amount", ParamValue::Float(0.0))
        .with("irregularity", ParamValue::Float(0.0));
    let spacing = 1500.0 * COLUMN_SPACING_FACTOR;
    let px = spacing / 16.0;
    let f = render_centre(&p, px, 256);
    let (w, h) = (f.region.w as usize, f.region.h as usize);
    let at = |x: usize, y: usize| f.data()[y * w + x];
    let flat = |x: usize, y: usize| {
        x > 0
            && y > 0
            && x + 1 < w
            && y + 1 < h
            && [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                .iter()
                .all(|&(a, b)| at(a, b) == at(x, y))
    };
    // flood fill the flat components, collect their centroids (world-centre offsets)
    let mut seen = vec![false; w * h];
    let mut centroids = Vec::new();
    for start in 0..w * h {
        let (sx, sy) = (start % w, start / w);
        if seen[start] || !flat(sx, sy) {
            continue;
        }
        let (mut stack, mut sum, mut n) = (vec![(sx, sy)], (0.0, 0.0), 0.0);
        seen[start] = true;
        while let Some((x, y)) = stack.pop() {
            let (dx, dy) = offset_m(&f, x as u32, y as u32);
            sum = (sum.0 + dx, sum.1 + dy);
            n += 1.0;
            for (a, b) in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                if !seen[b * w + a] && flat(a, b) && at(a, b) == at(x, y) {
                    seen[b * w + a] = true;
                    stack.push((a, b));
                }
            }
        }
        centroids.push((sum.0 / n, sum.1 / n));
    }
    // a window well inside the render and the flat plateau of the footprint
    let (lo, hi) = (-0.33 * 256.0 * px, 0.31 * 256.0 * px);
    let inside = |(x, y): (f64, f64)| x >= lo && x < hi && y >= lo && y < hi;
    let found = centroids.iter().filter(|c| inside(**c)).count() as i64;
    let mut expected = 0i64;
    for j in -40..=40 {
        for i in -40..=40 {
            let c = hex_centre(i, j, spacing);
            expected += i64::from(inside((c[0], c[1])));
        }
    }
    println!("basalt columns: {found} flat tops, {expected} lattice centres");
    assert!(expected > 100, "{expected}");
    assert!((found - expected).abs() <= 1, "{found} vs {expected}");
}

/// Plates and columns resolved (more than six pixels a cell): tiles equal the whole, bit for
/// bit.
#[test]
fn plate_and_column_tiles_equal_the_whole() {
    for kind in [Kind::PlateField, Kind::BasaltColumns] {
        let p = kind_params(kind).with("detail_scale", ParamValue::Float(600.0));
        let whole = Region::on_grid(8.0, 760, 790, 120, 100);
        let run = |r: Region| {
            let mut b = MemBackend::new(&SPEC, r)
                .with_params(&p)
                .unwrap()
                .with_seed(3);
            b.run(&Landform).unwrap();
            b.output_field("height").unwrap().as_ref().clone()
        };
        let a = run(whole);
        for (x, y, tw, th) in [(0, 0, 33, 21), (33, 21, 87, 79), (61, 5, 7, 90)] {
            let t = Region::on_grid(8.0, 760 + x, 790 + y, tw, th);
            assert!(run(t).bits_eq(&a.crop(&t).unwrap()), "{kind:?} tile {t:?}");
        }
    }
}
