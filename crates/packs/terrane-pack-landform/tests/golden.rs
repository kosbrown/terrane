//! N02 goldens: every Landform kind (default parameters of that kind) and the Plane on the whole
//! default world at 128 x 128 px, as a field golden (tolerance 1e-5 of the range) and a
//! hillshade PNG golden (exact bytes) in `tests/golden/`.
//!
//! Bless after an intended change of the result (and raise the node's `impl_version`):
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-landform --test golden`.

#![allow(clippy::unwrap_used)]

use terrane_core::ctx::MemBackend;
use terrane_core::field::Field;
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_core::world::WorldInfo;
use terrane_pack_landform::landform::{Landform, SPEC};
use terrane_pack_landform::plane::{self, Plane};
use terrane_pack_landform::shape::Kind;
use terrane_testkit::golden::Golden;
use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

const RES: u32 = 128;
const TOL: f32 = 1e-5;

fn eval(node: &dyn Node, p: &Params) -> Field {
    let r = WorldInfo::default().grid_region(RES);
    let mut b = MemBackend::new(node.spec(), r)
        .with_params(p)
        .unwrap()
        .with_seed(1);
    b.run(node).unwrap();
    b.output_field("height").unwrap().as_ref().clone()
}

fn check(name: &str, f: &Field) {
    let g = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    g.check_field(name, f, TOL).unwrap();
    let shade = hillshade(f, ShadeOpts::default());
    let png = encode_png(f.region.w, f.region.h, 1, &shade).unwrap();
    g.check_bytes(&format!("{name}.hillshade.png"), &png)
        .unwrap();
}

#[test]
fn every_kind_matches_its_golden_and_hillshade() {
    for k in Kind::ALL {
        let p = Params::defaults(SPEC.params).with("kind", ParamValue::Enum(k.id().into()));
        let f = eval(&Landform, &p);
        assert!(f.all_finite(), "{k:?}");
        check(&format!("landform_{}", k.id()), &f);
    }
}

#[test]
fn plane_matches_its_golden_and_hillshade() {
    let p = Params::defaults(plane::SPEC.params)
        .with("tilt", ParamValue::Float(5.0))
        .with("direction", ParamValue::Angle(60.0));
    check("plane_tilted", &eval(&Plane, &p));
}
