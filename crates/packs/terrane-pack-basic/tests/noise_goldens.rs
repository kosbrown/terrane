//! Goldens of the Noise kinds and options added in M2.5 (HR12: Damped ridged, Damped turbulence,
//! Exponential, cell value Exact edge; HR7: Octave Fade), so their hillshades can be looked at.
//!
//! Each golden is one `basic.noise` node evaluated alone at 256 x 256 on the default world
//! (16,384 m, 64 m pixels), stored as `tests/golden/<dir>/height.tgf` with its hillshade
//! `height.hillshade.png` (plan 9: tolerance 2/65535 of the range).
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-basic --test noise_goldens` rewrites them.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeDoc, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_testkit::golden::Golden;
use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

/// Golden resolution and tolerance (plan 9).
const GOLDEN_RES: u32 = 256;
const GOLDEN_TOL: f32 = 2.0 / 65535.0;

fn e(v: &str) -> ParamValue {
    ParamValue::Enum(v.into())
}

fn f(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

/// The height of one Noise node with these parameters (the rest default) at `res` x `res` over
/// the default world.
fn noise(set: &[(&str, ParamValue)], res: u32) -> Arc<Field> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    let engine = Engine::new(Arc::new(r), Budget::new(1 << 30));
    let mut g = GraphDoc::default();
    let mut n = NodeDoc::new("basic.noise");
    for (k, v) in set {
        n.params.set(*k, v.clone());
    }
    let id = g.add_node(n);
    let world = WorldInfo::default();
    let opts = EvalOpts {
        world: world.clone(),
        ..EvalOpts::build(res)
    };
    let d = engine
        .evaluate(
            &GraphSnapshot::new(g, 0),
            &PortRef::new(id, "height"),
            world.grid_region(res),
            &opts,
            &CancelToken::new(),
        )
        .unwrap();
    let Data::Field(fl) = d else {
        panic!("Noise gave no field")
    };
    assert!(fl.all_finite());
    fl
}

/// Checks `fl` against `golden/<dir>/height.tgf` and its hillshade.
fn check(dir: &str, fl: &Field) {
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let name = format!("{dir}/height");
    golden
        .check_field(&name, fl, GOLDEN_TOL)
        .unwrap_or_else(|e| panic!("{e}"));
    let hs = hillshade(fl, ShadeOpts::default());
    let png = encode_png(fl.region.w, fl.region.h, 1, &hs).unwrap();
    golden
        .check_bytes(&format!("{name}.hillshade.png"), &png)
        .unwrap_or_else(|e| panic!("{e}"));
}

/// The parameters shared by the fractal goldens: a 6 km period, 2,000 m of relief.
fn fractal(kind: &str) -> Vec<(&'static str, ParamValue)> {
    vec![
        ("kind", e(kind)),
        ("seed", ParamValue::Seed(7)),
        ("period", f(6000.0)),
        ("amplitude", f(2000.0)),
    ]
}

/// HR12: the three new fractal kinds.
#[test]
fn goldens_of_the_new_fractal_kinds() {
    for (kind, dir) in [
        ("damped_ridged", "noise_damped_ridged"),
        ("damped_turbulence", "noise_damped_turbulence"),
        ("exponential", "noise_exponential"),
    ] {
        let fl = noise(&fractal(kind), GOLDEN_RES);
        let (lo, hi) = fl.min_max(0).unwrap();
        assert!(hi - lo > 200.0, "{kind}: relief {lo}..{hi}");
        check(dir, &fl);
    }
}

/// HR12: cell value Exact edge (valleys along the cell borders), next to the old Edge value.
#[test]
fn golden_of_the_exact_edge() {
    let set = |value: &str| {
        vec![
            ("kind", e("cellular")),
            ("cell_value", e(value)),
            ("seed", ParamValue::Seed(7)),
            ("period", f(2500.0)),
            ("amplitude", f(900.0)),
        ]
    };
    let exact = noise(&set("exact_edge"), GOLDEN_RES);
    let edge = noise(&set("edge"), GOLDEN_RES);
    assert_ne!(exact.data(), edge.data(), "Exact edge equals Edge");
    check("noise_exact_edge", &exact);
}

/// HR7: Octave Fade on fBm and Ridged at 256 px (64 m pixels: the 8 octaves of a 4 km period
/// reach 31 m, so the last octave is skipped and the one of 62 m fades), and fBm at 64 px
/// (256 m pixels), where more octaves fade. Each differs from the result with the fade off.
#[test]
fn goldens_of_the_octave_fade() {
    for (kind, res, dir) in [
        ("fbm", GOLDEN_RES, "noise_octave_fade_fbm"),
        ("ridged", GOLDEN_RES, "noise_octave_fade_ridged"),
        ("fbm", 64, "noise_octave_fade_fbm_64px"),
    ] {
        let base = [
            ("kind", e(kind)),
            ("seed", ParamValue::Seed(7)),
            ("amplitude", f(2000.0)),
        ];
        let mut on = base.to_vec();
        on.push(("octave_fade", ParamValue::Bool(true)));
        let faded = noise(&on, res);
        let plain = noise(&base, res);
        assert_ne!(
            faded.data(),
            plain.data(),
            "{dir}: the fade changed nothing"
        );
        check(dir, &faded);
    }
}
