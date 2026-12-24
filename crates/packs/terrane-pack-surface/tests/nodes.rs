//! N06 definition of done: volume (exact and coarse path, with and without a painted mask),
//! Expand equals Surface Style, and resolution coherence of the outputs that are not id maps.
//!
//! Every evaluation goes through the real engine with the testkit fixture sources.

#![allow(clippy::unwrap_used)]

mod common;

use common::{engine, eval, rig, world};
use std::sync::Arc;
use terrane_core::field::Field;
use terrane_core::graph::NodeId;
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_pack_surface::common::Cancel;
use terrane_pack_surface::rule;
use terrane_pack_surface::surface_style::{self, STYLES, expand_replacement};
use terrane_pack_surface::{deposit_smooth, fine_detail, rock_joints, rock_layers, step_terraces};
use terrane_testkit::fixtures::{MaskShape, Terrain};
use terrane_testkit::metrics::{box_down, field_diff, value_range};

/// Every node with the parameters of its volume test.
fn nodes() -> Vec<(&'static str, Params)> {
    let d = |s: &terrane_core::spec::NodeSpec| Params::defaults(s.params);
    vec![
        ("surface.rock_layers", d(&rock_layers::SPEC)),
        ("surface.rock_layers", per_block()),
        ("surface.rock_joints", d(&rock_joints::SPEC)),
        (
            "surface.fine_detail",
            d(&fine_detail::SPEC)
                .with("scale", ParamValue::Float(400.0))
                .with("amplitude", ParamValue::Float(8.0)),
        ),
        (
            "surface.deposit_smooth",
            d(&deposit_smooth::SPEC)
                .with("radius", ParamValue::Float(400.0))
                .with("slope_limit", ParamValue::Float(89.0)),
        ),
        ("surface.step_terraces", d(&step_terraces::SPEC)),
        ("surface.surface_style", d(&surface_style::SPEC)),
    ]
}

/// Rock Layers in Per block mode (HL27) with blocks that show on the test worlds.
fn per_block() -> Params {
    Params::defaults(rock_layers::SPEC.params)
        .with("per_block", ParamValue::Bool(true))
        .with("block_size", ParamValue::Float(1500.0))
}

/// `(mean(out - in), mean |out - in|)` over the whole fields (f64 sums).
fn change(before: &Field, after: &Field) -> (f64, f64) {
    let (mut s, mut a) = (0.0f64, 0.0f64);
    for (&x, &y) in before.data().iter().zip(after.data()) {
        let d = y as f64 - x as f64;
        s += d;
        a += d.abs();
    }
    let n = before.data().len() as f64;
    (s / n, a / n)
}

/// The sum over the stages of `mean |d|` (the masked change before the high-pass) on `r`.
fn mean_abs_d(
    e: &terrane_core::eval::engine::Engine,
    g: &common::Rig,
    type_id: &str,
    p: &Params,
    r: Region,
    w: &terrane_core::world::WorldInfo,
) -> f64 {
    let reg = common::registry();
    let spec = reg.spec(type_id).unwrap();
    let p = Params::normalize(spec.params, p).unwrap();
    let c = if type_id == surface_style::SPEC.type_id {
        surface_style::chain(&p, w.seed).unwrap()
    } else {
        rule::single(surface_style::stage_op(spec, &p, w.seed).unwrap(), &p).unwrap()
    };
    let mask = g
        .doc
        .incoming(g.node)
        .into_iter()
        .find(|x| x.to.port == "mask")
        .map(|x| x.from.node);
    let mut src = rule::Source {
        height: vec![],
        mask: vec![],
    };
    for q in rule::plan(&c, r) {
        match (q.input, mask) {
            ("height", _) => src
                .height
                .push(Arc::new(eval(e, &g.doc, g.height, "out", q.region, w))),
            ("mask", Some(m)) => src
                .mask
                .push(Arc::new(eval(e, &g.doc, m, "out", q.region, w))),
            _ => {}
        }
    }
    rule::changes(&c, r, &src, &Cancel::default())
        .unwrap()
        .iter()
        .map(|d| d.data().iter().map(|v| v.abs() as f64).sum::<f64>() / d.data().len() as f64)
        .sum()
}

/// Plan 3.6 accuracy. The change is kept inside the evaluated area: the altitude range limits
/// it to the hill of the CompactHill terrain (the plain at 300 m does not change), and the
/// area is the world grown by three keep scales.
#[test]
fn volume_is_kept_on_the_exact_and_the_coarse_path_with_and_without_a_mask() {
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
        for (type_id, p) in nodes() {
            let p = p
                .with("keep_scale", ParamValue::Float(keep))
                .with("altitude_range", ParamValue::Vec2([380.0, 20_000.0]))
                .with("altitude_feather", ParamValue::Float(40.0));
            for mask in [None, Some(MaskShape::Disc)] {
                let g = rig(type_id, &p, Terrain::CompactHill, mask);
                let before = eval(&e, &g.doc, g.height, "out", r, &w);
                let after = eval(&e, &g.doc, g.node, "height", r, &w);
                let (dm, _) = change(&before, &after);
                let ma = mean_abs_d(&e, &g, type_id, &p, r, &w);
                eprintln!(
                    "{type_id} {path} mask {}: mean change {dm:.3e} m, mean |d| {ma:.3e} m, ratio {:.2e}",
                    mask.is_some(),
                    dm.abs() / ma
                );
                assert!(ma > 1e-3, "{type_id}: no change ({ma})");
                assert!(
                    dm.abs() <= bound * ma,
                    "{type_id} {path} mask {}: {dm:.3e} > {bound} x {ma:.3e}",
                    mask.is_some()
                );
            }
        }
    }
}

/// Deposit Smooth also conserves without the volume rule's correction: with a keep scale of
/// zero size (1 m at 32 m pixels: the low-pass is the identity) the change is all of the
/// smoothing, and it is kept to float rounding.
#[test]
fn deposit_smooth_conserves_by_construction() {
    let e = engine();
    let w = world(16_384.0);
    let p = Params::defaults(deposit_smooth::SPEC.params)
        .with("radius", ParamValue::Float(300.0))
        .with("slope_limit", ParamValue::Float(60.0))
        .with("keep_scale", ParamValue::Float(10_000.0));
    // the smoothing alone: candidate on a closed area
    let op =
        deposit_smooth::SmoothOp::new(&Params::normalize(deposit_smooth::SPEC.params, &p).unwrap())
            .unwrap();
    let r = w.grid_region(256);
    let g = rig("surface.deposit_smooth", &p, Terrain::Rolling, None);
    let h = eval(&e, &g.doc, g.height, "out", r, &w);
    let levels = deposit_smooth::Levels::new(300.0, r.px);
    let area = r.align_to(levels.align());
    assert_eq!(area, r);
    let s = op
        .smooth_area(
            &h,
            &levels,
            &terrane_pack_surface::common::Cancel::default(),
        )
        .unwrap();
    let (dm, ma) = change(&h, &s);
    eprintln!("deposit smooth on a closed area: mean change {dm:.3e}, mean |change| {ma:.3e}");
    assert!(ma > 0.1);
    assert!(dm.abs() < 1e-6 * 1000.0, "{dm}");
}

/// Expand returns a chain whose output equals the Surface Style output within 1e-5 (every
/// style, exact and coarse path, with a painted mask and limits).
#[test]
fn expand_chain_equals_surface_style() {
    let e = engine();
    let w = world(2048.0);
    let r = w.grid_region(256).expand_px(5);
    for (style, _) in STYLES {
        for keep in [120.0, 1500.0] {
            let p = Params::defaults(surface_style::SPEC.params)
                .with("style", ParamValue::Enum((*style).into()))
                .with("keep_scale", ParamValue::Float(keep))
                .with("slope_range", ParamValue::Vec2([5.0, 80.0]));
            let g = rig(
                "surface.surface_style",
                &p,
                Terrain::CompactHill,
                Some(MaskShape::Disc),
            );
            let a = eval(&e, &g.doc, g.node, "height", r, &w);
            let patch = expand_replacement(&g.doc, g.node).unwrap();
            let mut doc = g.doc.clone();
            patch.apply(&mut doc).unwrap();
            let n = surface_style::stages(
                &terrane_core::params::Params::normalize(surface_style::SPEC.params, &p).unwrap(),
            )
            .unwrap()
            .len() as u64;
            let last = NodeId(g.doc.next_id + n - 1);
            assert_eq!(doc.outgoing(last).len(), 0);
            let b = eval(&e, &doc, last, "height", r, &w);
            let d = field_diff(&a, &b).unwrap();
            eprintln!(
                "{style} keep {keep}: max diff {:.3e} m, bits equal {}",
                d.max_abs, d.bits_equal
            );
            assert!(
                d.max_abs <= 1e-5 * d.range.max(1.0),
                "{style} keep {keep}: {d:?}"
            );
        }
    }
}

/// Rule 4 for the two nodes with id maps: every other output, 256 against 512 box-filtered,
/// RMS within 2 % of the range (the harness' bound and set-up: default parameters, the
/// Rolling terrain and the Pattern mask, on the default world). The crack mask is a line
/// feature: it is checked where the cracks are resolved (40 m cracks 300 m apart on a 2 km
/// world, 4 and 8 m pixels); below a pixel it turns into a faint coverage value.
#[test]
fn outputs_other_than_id_maps_are_resolution_coherent() {
    let e = engine();
    let big = world(16_384.0);
    let small = world(2048.0);
    let joints = Params::defaults(rock_joints::SPEC.params);
    let wide = joints
        .clone()
        .with("crack_width", ParamValue::Float(40.0))
        .with("spacing", ParamValue::Float(300.0));
    let layers = Params::defaults(rock_layers::SPEC.params);
    let blocks = per_block();
    for (node, p, w, ports) in [
        (
            &rock_layers::RockLayers as &dyn Node,
            &layers,
            &big,
            &["height", "riser", "hardness"][..],
        ),
        (
            &rock_layers::RockLayers as &dyn Node,
            &blocks,
            &big,
            &["height", "riser", "hardness"][..],
        ),
        (&rock_joints::RockJoints, &joints, &big, &["height"][..]),
        (
            &rock_joints::RockJoints,
            &wide,
            &small,
            &["height", "cracks"][..],
        ),
    ] {
        let w = w.clone();
        let s = node.spec();
        let g = rig(s.type_id, p, Terrain::Rolling, Some(MaskShape::Pattern));
        for port in ports {
            let hi = eval(&e, &g.doc, g.node, port, w.grid_region(512), &w);
            let lo = eval(&e, &g.doc, g.node, port, w.grid_region(256), &w);
            let down = box_down(&hi, 2).unwrap();
            let mut d = field_diff(&down, &lo).unwrap();
            d.range = value_range(&hi);
            assert!(d.range > 0.0, "{} `{port}` is constant", s.type_id);
            eprintln!(
                "{} `{port}`: rms {:.3e} of the range",
                s.type_id,
                d.rel_rms()
            );
            assert!(
                d.rel_rms() <= 0.02,
                "{} `{port}`: {}",
                s.type_id,
                d.rel_rms()
            );
        }
    }
}

/// The extra outputs of Rock Layers (in both modes) and Rock Joints are in their ranges, and a
/// tile of a region equals the crop of the whole (bit-exact: Pull nodes on the world grid).
#[test]
fn extra_outputs_are_in_range_and_tile_exact() {
    let e = engine();
    let w = world(2048.0);
    let whole = w.grid_region(128);
    let tile = Region::on_grid(whole.px, 37, 21, 50, 41);
    let d = |s: &terrane_core::spec::NodeSpec| Params::defaults(s.params);
    let layers = ["layer_id", "riser", "hardness"];
    for (type_id, p, ports) in [
        ("surface.rock_layers", d(&rock_layers::SPEC), &layers[..]),
        ("surface.rock_layers", per_block(), &layers[..]),
        (
            "surface.rock_joints",
            d(&rock_joints::SPEC),
            &["cracks", "block_id"][..],
        ),
    ] {
        let g = rig(type_id, &p, Terrain::Rolling, None);
        for port in ports {
            let a = eval(&e, &g.doc, g.node, port, whole, &w);
            let b = eval(&e, &g.doc, g.node, port, tile, &w);
            assert!(a.crop(&tile).unwrap().bits_eq(&b), "{type_id} `{port}`");
            if *port != "layer_id" {
                assert!(
                    a.data().iter().all(|v| (0.0..=1.0).contains(v)),
                    "{type_id} `{port}`"
                );
            }
        }
    }
}

/// FNV-1a over the bits of every output of `node`, in port order.
fn bits_hash(
    e: &terrane_core::eval::engine::Engine,
    g: &common::Rig,
    ports: &[&str],
    r: Region,
    w: &terrane_core::world::WorldInfo,
) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for port in ports {
        for v in eval(e, &g.doc, g.node, port, r, w).data() {
            for b in v.to_bits().to_le_bytes() {
                h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
            }
        }
    }
    h
}

/// HL27: with Per block off (the default) Rock Layers gives the same bits as before HL27, with
/// and without a mask. The hash was recorded with the code before HL27.
#[test]
fn rock_layers_default_keeps_the_old_bits() {
    let e = engine();
    let w = world(4096.0);
    let r = w.grid_region(192);
    let ports = ["height", "layer_id", "riser", "hardness"];
    let p = Params::defaults(rock_layers::SPEC.params);
    for (mask, want) in [
        (None, 0xbe48_c97c_4df3_c568u64),
        (Some(MaskShape::Disc), 0xf6d7_f277_4a13_af36),
    ] {
        let g = rig("surface.rock_layers", &p, Terrain::Rolling, mask);
        let got = bits_hash(&e, &g, &ports, r, &w);
        assert_eq!(got, want, "mask {}: {got:#018x}", mask.is_some());
    }
}
