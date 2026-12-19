//! N10: the form3d nodes through the engine (definition of done of plan.json N10):
//!
//! - amplitude 0 equals the input within 1e-4 m (Volume Displace; Variant with warp 0 and
//!   shift 0, both low-pass paths);
//! - Variant tiles equal the whole on the coarse low-pass path (the harness covers the exact
//!   path);
//! - Pattern tiles exactly and is resolution-coherent where its cells are resolved;
//! - Sphere Noise is seamless at the wrap.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use terrane_core::params::{ParamValue, Params};
use terrane_testkit::fixtures::Terrain;
use terrane_testkit::metrics::{box_down, field_diff, value_range};

fn defaults(type_id: &str) -> Params {
    let r = registry();
    Params::defaults(r.spec(type_id).unwrap().params)
}

#[test]
fn volume_displace_amplitude_zero_equals_the_input() {
    let e = engine();
    let w = world(4096.0, 4096.0);
    let r = w.grid_region(256);
    for terrain in [Terrain::Rolling, Terrain::Ridges] {
        for kind in ["noise", "pattern"] {
            let p = defaults("form3d.volume_displace")
                .with("amplitude", ParamValue::Float(0.0))
                .with("source", ParamValue::Enum(kind.into()));
            let rig = rig("form3d.volume_displace", &p, Some(terrain));
            let out = eval(&e, &rig.doc, rig.node, "height", r, &w);
            let src = source(&e, terrain, r, &w);
            let max = out
                .data()
                .iter()
                .zip(src.data())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(max <= 1e-4, "{terrain:?} {kind}: {max}");
        }
    }
}

#[test]
fn volume_displace_moves_cliffs_and_tiles_match() {
    let e = engine();
    let w = world(4096.0, 4096.0);
    let r = w.grid_region(256);
    let p = defaults("form3d.volume_displace")
        .with("amplitude", ParamValue::Float(60.0))
        .with("scale", ParamValue::Float(200.0));
    let rig = rig("form3d.volume_displace", &p, Some(Terrain::Ridges));
    let whole = eval(&e, &rig.doc, rig.node, "height", r, &w);
    let parts = tiled(&e, &rig.doc, rig.node, "height", r, &w);
    assert!(whole.bits_eq(&parts));
    let src = source(&e, Terrain::Ridges, r, &w);
    let mean: f64 = whole
        .data()
        .iter()
        .zip(src.data())
        .map(|(a, b)| f64::from((a - b).abs()))
        .sum::<f64>()
        / whole.data().len() as f64;
    assert!(mean > 1.0, "{mean}");
}

#[test]
fn variant_zero_settings_equal_the_input_on_both_low_pass_paths() {
    let e = engine();
    let w = world(4096.0, 4096.0);
    let r = w.grid_region(512);
    // 120 m at 8 m pixels is the exact path; 1,200 m needs a coarse level
    for layout in [120.0, 1200.0] {
        let p = defaults("form3d.variant")
            .with("warp", ParamValue::Float(0.0))
            .with("shift", ParamValue::Float(0.0))
            .with("layout_scale", ParamValue::Float(layout));
        let rig = rig("form3d.variant", &p, Some(Terrain::Rolling));
        let out = eval(&e, &rig.doc, rig.node, "height", r, &w);
        let src = source(&e, Terrain::Rolling, r, &w);
        let max = out
            .data()
            .iter()
            .zip(src.data())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(max <= 1e-4, "{layout}: {max}");
    }
}

#[test]
fn variant_coarse_path_tiles_match_the_whole() {
    let e = engine();
    let w = world(4096.0, 4096.0);
    let r = w.grid_region(256).expand_px(0);
    let p = defaults("form3d.variant").with("layout_scale", ParamValue::Float(1600.0));
    let rig = rig("form3d.variant", &p, Some(Terrain::Rolling));
    let whole = eval(&e, &rig.doc, rig.node, "height", r, &w);
    let parts = tiled(&e, &rig.doc, rig.node, "height", r, &w);
    let d = field_diff(&whole, &parts).unwrap();
    assert!(d.max_abs <= 1e-5 * value_range(&whole), "{d:?}");
    assert!(whole.all_finite());
}

#[test]
fn pattern_tiles_exactly_in_the_world() {
    let e = engine();
    let w = world(4096.0, 4096.0);
    let r = w.grid_region(512); // 8 m pixels
    for (kind, _) in terrane_pack_form3d::pattern::KINDS {
        let p = defaults("form3d.pattern")
            .with("pattern", ParamValue::Enum((*kind).into()))
            .with("tile_size", ParamValue::Float(1024.0)); // 128 px
        let rig = rig("form3d.pattern", &p, None);
        for port in ["height", "pattern", "joints"] {
            let f = eval(&e, &rig.doc, rig.node, port, r, &w);
            for y in 0..512u32 {
                for x in 0..384u32 {
                    assert_eq!(
                        f.get(x, y, 0).map(f32::to_bits),
                        f.get(x + 128, y, 0).map(f32::to_bits),
                        "{kind} {port}"
                    );
                }
            }
            for y in 0..384u32 {
                assert_eq!(
                    f.get(17, y, 0).map(f32::to_bits),
                    f.get(17, y + 128, 0).map(f32::to_bits),
                    "{kind} {port}"
                );
            }
        }
    }
}

/// Rule 4 for Pattern where the cells are resolved (deviation in the handoff note): the
/// harness world (16 km), 512 against 1024 box-filtered, cells of 2,048 m (64 coarse pixels).
#[test]
fn pattern_is_coherent_where_cells_are_resolved() {
    let e = engine();
    let w = terrane_core::world::WorldInfo::default();
    for (kind, _) in terrane_pack_form3d::pattern::KINDS {
        let p = defaults("form3d.pattern")
            .with("pattern", ParamValue::Enum((*kind).into()))
            .with("tile_size", ParamValue::Float(8192.0))
            .with("count", ParamValue::Int(4));
        let rig = rig("form3d.pattern", &p, None);
        for port in ["height", "pattern", "joints"] {
            let hi = eval(&e, &rig.doc, rig.node, port, w.grid_region(1024), &w);
            let lo = eval(&e, &rig.doc, rig.node, port, w.grid_region(512), &w);
            let mut d = field_diff(&box_down(&hi, 2).unwrap(), &lo).unwrap();
            d.range = value_range(&hi);
            assert!(d.rel_rms() < 0.02, "{kind} {port}: {}", d.rel_rms());
        }
    }
}

#[test]
fn sphere_noise_is_seamless_at_the_wrap() {
    let e = engine();
    // a 2:1 world: the whole planet
    let w = world(40_960.0, 20_480.0);
    let r = w.grid_region(1024);
    assert_eq!((r.w, r.h), (1024, 512));
    for mode in ["fbm", "ridged", "billow"] {
        let p = defaults("form3d.sphere_noise")
            .with("mode", ParamValue::Enum(mode.into()))
            .with("warp", ParamValue::Float(600.0));
        let rig = rig("form3d.sphere_noise", &p, None);
        let f = eval(&e, &rig.doc, rig.node, "height", r, &w);
        let (mut seam, mut inner) = (0.0f64, 0.0f64);
        for y in 0..r.h {
            let a = |x: u32| f64::from(f.get(x, y, 0).unwrap());
            seam += (a(r.w - 1) - a(0)).abs();
            inner += (a(r.w / 3) - a(r.w / 3 + 1)).abs();
        }
        assert!(
            seam < 1.5 * inner + 1e-3,
            "{mode}: seam {seam} inner {inner}"
        );
        // a request across the east edge continues with the west edge's values
        let [gx, gy] = r.world_px();
        let east = terrane_core::region::Region::on_grid(r.px, gx + r.w as i64 - 8, gy, 16, r.h);
        let g = eval(&e, &rig.doc, rig.node, "height", east, &w);
        for y in 0..r.h {
            for k in 0..8u32 {
                assert_eq!(
                    g.get(8 + k, y, 0).map(f32::to_bits),
                    f.get(k, y, 0).map(f32::to_bits)
                );
            }
        }
    }
}
