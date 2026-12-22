//! N07 definition of done through the real engine and the testkit fixture sources:
//!
//! - Gully Carve keeps the mean height, with and without a painted mask, on the exact and the
//!   coarse path of `ops::volume`;
//! - Rock Masses and Branching Gullies give the same bits for every tile split of a region;
//! - resolution coherence (rule 4) of every output: `height` with the harness' set-up, the
//!   masks `gullies` and `rock` on a world where they are resolved.

#![allow(clippy::unwrap_used)]

mod common;

use common::{engine, eval, rig, world};
use std::sync::Arc;
use terrane_core::field::Field;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_pack_rock::common::Cancel;
use terrane_pack_rock::gully::{self, GullyOp};
use terrane_pack_rock::{branching_gullies, masses};
use terrane_testkit::fixtures::{MaskShape, Terrain};
use terrane_testkit::metrics::{box_down, field_diff, value_range};

/// `mean(after - before)` over the whole fields (f64).
fn mean_change(before: &Field, after: &Field) -> f64 {
    let s: f64 = before
        .data()
        .iter()
        .zip(after.data())
        .map(|(&a, &b)| b as f64 - a as f64)
        .sum();
    s / before.data().len() as f64
}

/// Plan 3.7 / 3.6 accuracy: `|mean change| <= bound * mean |d|` (d = the masked change before
/// the high-pass). The CompactHill terrain keeps the change inside the evaluated area, which is
/// the world grown by three keep scales.
#[test]
fn gully_carve_keeps_the_volume_with_and_without_a_mask() {
    let e = engine();
    let w = world(16_384.0);
    let px = 32.0;
    for (keep, bound, path) in [
        (300.0, 1e-4, "exact"),
        (2500.0, 1e-2, "coarse lod 1"),
        (7000.0, 1e-2, "coarse lod 3"),
    ] {
        let margin = (3.0 * keep / px) as u32 + 8;
        let r = w.grid_region(512).expand_px(margin);
        let p = Params::defaults(gully::SPEC.params)
            .with("keep_scale", ParamValue::Float(keep))
            .with("spacing", ParamValue::Float(300.0))
            .with("depth", ParamValue::Float(20.0))
            .with("flow_scale", ParamValue::Float(300.0))
            .with("min_slope", ParamValue::Float(2.0));
        for mask in [None, Some(MaskShape::Disc)] {
            let g = rig("rock.gully_carve", &p, Terrain::CompactHill, mask);
            let before = eval(&e, &g.doc, g.height, "out", r, &w);
            let after = eval(&e, &g.doc, g.node, "height", r, &w);
            let dm = mean_change(&before, &after);
            // mean |d| from the op on the same inputs
            let pn = Params::normalize(gully::SPEC.params, &p).unwrap();
            let op = GullyOp::new(&pn, w.seed).unwrap();
            let mask_node = g
                .doc
                .incoming(g.node)
                .into_iter()
                .find(|x| x.to.port == "mask")
                .map(|x| x.from.node);
            let (mut hs, mut ms) = (Vec::new(), Vec::new());
            for q in op.plan(r) {
                match (q.input, mask_node) {
                    ("height", _) => {
                        hs.push(Arc::new(eval(&e, &g.doc, g.height, "out", q.region, &w)))
                    }
                    ("mask", Some(m)) => {
                        ms.push(Arc::new(eval(&e, &g.doc, m, "out", q.region, &w)))
                    }
                    _ => {}
                }
            }
            let d = op.change(&hs, &ms, r, &Cancel::default()).unwrap();
            let md = d.data().iter().map(|v| v.abs() as f64).sum::<f64>() / d.data().len() as f64;
            eprintln!(
                "gully {path} mask {}: mean change {dm:.3e} m, mean |d| {md:.3e} m, ratio {:.2e}",
                mask.is_some(),
                dm.abs() / md
            );
            assert!(md > 1e-2, "no change ({md})");
            assert!(
                dm.abs() <= bound * md,
                "{path} mask {}: {dm:.3e} > {bound} x {md:.3e}",
                mask.is_some()
            );
        }
    }
}

/// Rock Masses: the result on any tile split equals the whole result bit for bit (anchors
/// come from a world-aligned coarse level, bodies from hashes of world cells).
#[test]
fn rock_masses_are_identical_across_tile_splits() {
    let e = engine();
    let w = world(4096.0);
    let whole = w.grid_region(256); // 16 m pixels
    let px = whole.px;
    for p in [
        Params::defaults(masses::SPEC.params),
        Params::defaults(masses::SPEC.params)
            .with("spacing", ParamValue::Float(150.0))
            .with("density", ParamValue::Float(1.0))
            .with("blend", ParamValue::Float(30.0))
            .with("follow_slope", ParamValue::Float(0.0)),
    ] {
        for mask in [None, Some(MaskShape::Pattern)] {
            let g = rig("rock.rock_masses", &p, Terrain::Rolling, mask);
            for port in ["height", "rock"] {
                let a = eval(&e, &g.doc, g.node, port, whole, &w);
                let splits: [&[(i64, i64, u32, u32)]; 3] = [
                    // 2 x 2
                    &[
                        (0, 0, 128, 128),
                        (128, 0, 128, 128),
                        (0, 128, 128, 128),
                        (128, 128, 128, 128),
                    ],
                    // odd 3 x 3 at an offset (the first and last parts are partial)
                    &[
                        (0, 0, 37, 41),
                        (37, 0, 101, 41),
                        (138, 0, 118, 41),
                        (0, 41, 37, 150),
                        (37, 41, 101, 150),
                        (138, 41, 118, 150),
                        (0, 191, 37, 65),
                        (37, 191, 101, 65),
                        (138, 191, 118, 65),
                    ],
                    // strips
                    &[(0, 0, 256, 1), (0, 1, 256, 99), (0, 100, 256, 156)],
                ];
                for split in splits {
                    for &(x, y, tw, th) in split {
                        let t = Region::on_grid(px, x, y, tw, th);
                        let b = eval(&e, &g.doc, g.node, port, t, &w);
                        assert!(
                            a.crop(&t).unwrap().bits_eq(&b),
                            "`{port}` mask {mask:?} tile {t:?}"
                        );
                    }
                }
            }
        }
    }
}

fn coherence(type_id: &str, p: &Params, size_m: f64, port: &str, mask: Option<MaskShape>) -> f64 {
    let e = engine();
    let w = world(size_m);
    let g = rig(type_id, p, Terrain::Rolling, mask);
    let hi = eval(&e, &g.doc, g.node, port, w.grid_region(512), &w);
    let lo = eval(&e, &g.doc, g.node, port, w.grid_region(256), &w);
    let down = box_down(&hi, 2).unwrap();
    let mut d = field_diff(&down, &lo).unwrap();
    d.range = value_range(&hi);
    assert!(d.range > 0.0, "{type_id} `{port}` is constant");
    d.rel_rms()
}

/// Rule 4, 256 against 512 box-filtered, RMS at most 2 % of the range. `height` with the
/// harness' set-up (default parameters, Rolling terrain, Pattern mask, 16 km world, 32 and
/// 64 m pixels). The masks are thin features (gully lines, rock footprints): they are checked
/// where they span several pixels (gullies on a 2 km world, 4 and 8 m pixels; rock masses on
/// a 4 km world, 8 and 16 m pixels). Branching Gullies `height` also on a 4 km world, where
/// its finest default set (50 m) fades out at the coarse size only.
#[test]
fn every_output_is_resolution_coherent() {
    let gp = Params::defaults(gully::SPEC.params);
    let mp = Params::defaults(masses::SPEC.params);
    let bp = Params::defaults(branching_gullies::SPEC.params);
    let cases = [
        ("rock.gully_carve", &gp, 16_384.0, "height"),
        ("rock.rock_masses", &mp, 16_384.0, "height"),
        ("rock.gully_carve", &gp, 2048.0, "height"),
        ("rock.gully_carve", &gp, 2048.0, "gullies"),
        ("rock.rock_masses", &mp, 4096.0, "height"),
        ("rock.rock_masses", &mp, 4096.0, "rock"),
        ("rock.branching_gullies", &bp, 16_384.0, "height"),
        ("rock.branching_gullies", &bp, 4096.0, "height"),
        ("rock.branching_gullies", &bp, 2048.0, "gullies"),
    ];
    for (type_id, p, size, port) in cases {
        let rms = coherence(type_id, p, size, port, Some(MaskShape::Pattern));
        eprintln!("{type_id} `{port}` on {size} m: rms {rms:.3e} of the range");
        assert!(rms <= 0.02, "{type_id} `{port}` on {size} m: {rms}");
    }
}

/// The masks are in 0..1 and the outputs finite; Rock Masses never lowers the ground and
/// Gully Carve with strength 0 leaves it as it is.
#[test]
fn outputs_are_in_range() {
    let e = engine();
    let w = world(4096.0);
    let r = w.grid_region(128);
    let g = rig(
        "rock.rock_masses",
        &Params::defaults(masses::SPEC.params),
        Terrain::Ridges,
        None,
    );
    let h = eval(&e, &g.doc, g.height, "out", r, &w);
    let o = eval(&e, &g.doc, g.node, "height", r, &w);
    let m = eval(&e, &g.doc, g.node, "rock", r, &w);
    assert!(o.all_finite());
    assert!(o.data().iter().zip(h.data()).all(|(a, b)| a >= b));
    assert!(m.data().iter().all(|v| (0.0..=1.0).contains(v)));
    let p = Params::defaults(gully::SPEC.params).with("strength", ParamValue::Float(0.0));
    let g = rig(
        "rock.gully_carve",
        &p,
        Terrain::Ridges,
        Some(MaskShape::Pattern),
    );
    let o = eval(&e, &g.doc, g.node, "height", r, &w);
    let gl = eval(&e, &g.doc, g.node, "gullies", r, &w);
    assert!(o.bits_eq(&h));
    assert!(gl.data().iter().all(|v| (0.0..=1.0).contains(v)));
    // Branching Gullies: depth 0 leaves the ground as it is; the default carves and its
    // `gullies` mask is in 0..1.
    for (depth, same) in [(0.0, true), (20.0, false)] {
        let p = Params::defaults(branching_gullies::SPEC.params)
            .with("depth", ParamValue::Float(depth));
        let g = rig(
            "rock.branching_gullies",
            &p,
            Terrain::Ridges,
            Some(MaskShape::Pattern),
        );
        let o = eval(&e, &g.doc, g.node, "height", r, &w);
        let gl = eval(&e, &g.doc, g.node, "gullies", r, &w);
        assert!(o.all_finite());
        assert_eq!(o.bits_eq(&h), same, "depth {depth}");
        assert!(gl.data().iter().all(|v| (0.0..=1.0).contains(v)));
    }
}

/// Branching Gullies: the result on any tile split equals the whole result bit for bit (the
/// flow blur runs on world-aligned levels, the kernels on a world-aligned cell grid).
#[test]
fn branching_gullies_are_identical_across_tile_splits() {
    let e = engine();
    let w = world(4096.0);
    let whole = w.grid_region(256); // 16 m pixels
    let px = whole.px;
    let p = Params::defaults(branching_gullies::SPEC.params);
    let g = rig(
        "rock.branching_gullies",
        &p,
        Terrain::Rolling,
        Some(MaskShape::Pattern),
    );
    for port in ["height", "gullies"] {
        let a = eval(&e, &g.doc, g.node, port, whole, &w);
        for &(x, y, tw, th) in &[
            (0, 0, 128, 128),
            (128, 128, 128, 128),
            (37, 41, 101, 150),
            (138, 191, 118, 65),
            (0, 1, 256, 99),
        ] {
            let t = Region::on_grid(px, x, y, tw, th);
            let b = eval(&e, &g.doc, g.node, port, t, &w);
            assert!(a.crop(&t).unwrap().bits_eq(&b), "`{port}` tile {t:?}");
        }
    }
}
