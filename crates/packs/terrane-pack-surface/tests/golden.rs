//! N06 goldens: Surface Style in each of its six styles (default parameters otherwise), on
//! the Rolling test terrain over a 1,024 m world at 128 x 128 px (8 m pixels), as a field
//! golden (tolerance 1e-5 of the range) and a hillshade PNG golden (exact bytes) in
//! `tests/golden/`.
//!
//! Bless after an intended change of the result (and raise the node's `impl_version`):
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-surface --test golden`.

#![allow(clippy::unwrap_used)]

mod common;

use common::{engine, eval, rig, world};
use terrane_core::params::{ParamValue, Params};
use terrane_pack_surface::surface_style::{self, STYLES};
use terrane_testkit::fixtures::Terrain;
use terrane_testkit::golden::Golden;
use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

const RES: u32 = 128;
const TOL: f32 = 1e-5;

#[test]
fn every_style_matches_its_golden_and_hillshade() {
    let e = engine();
    let w = world(1024.0);
    let g = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    for (style, _) in STYLES {
        let p = Params::defaults(surface_style::SPEC.params)
            .with("style", ParamValue::Enum((*style).into()));
        let r = rig("surface.surface_style", &p, Terrain::Rolling, None);
        let f = eval(&e, &r.doc, r.node, "height", w.grid_region(RES), &w);
        assert!(f.all_finite(), "{style}");
        let name = format!("surface_style_{style}");
        g.check_field(&name, &f, TOL).unwrap();
        let shade = hillshade(&f, ShadeOpts::default());
        let png = encode_png(f.region.w, f.region.h, 1, &shade).unwrap();
        g.check_bytes(&format!("{name}.hillshade.png"), &png)
            .unwrap();
    }
}
