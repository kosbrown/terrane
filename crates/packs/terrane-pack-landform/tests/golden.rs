//! N02 goldens: every Landform kind (default parameters of that kind), the Plane and every shape
//! of the Volcano on the whole
//! default world at 128 x 128 px, as a field golden (tolerance 1e-5 of the range) and a
//! hillshade PNG golden (exact bytes) in `tests/golden/`.
//!
//! Bless after an intended change of the result (and raise the node's `impl_version`):
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-landform --test golden`.
//!
//! HR14: the contact sheet of all 18 kinds (hillshades of the central 8 km at 16 m pixels, six
//! kinds a row in the order of the Kind menu) is written for review to
//! `$CARGO_TARGET_TMPDIR/landform-contact-sheet.png`
//! (`cargo test -p terrane-pack-landform --test golden contact -- --nocapture` prints the path).

#![allow(clippy::unwrap_used)]

use terrane_core::ctx::MemBackend;
use terrane_core::field::Field;
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_landform::landform::{Landform, SPEC};
use terrane_pack_landform::plane::{self, Plane};
use terrane_pack_landform::shape::Kind;
use terrane_pack_landform::volcano::{self, Volcano};
use terrane_testkit::golden::Golden;
use terrane_testkit::images::{ShadeOpts, encode_png, hillshade};

const RES: u32 = 128;
const TOL: f32 = 1e-5;

fn eval(node: &dyn Node, p: &Params) -> Field {
    eval_on(node, p, WorldInfo::default().grid_region(RES))
}

fn eval_on(node: &dyn Node, p: &Params, r: Region) -> Field {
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

#[test]
fn every_volcano_shape_matches_its_golden_and_hillshade() {
    for s in volcano::Shape::ALL {
        let p = Params::defaults(volcano::SPEC.params)
            .with("shape", ParamValue::Enum(s.id().into()))
            .with("breach", ParamValue::Float(0.6));
        let f = eval(&Volcano, &p);
        assert!(f.all_finite(), "{s:?}");
        check(&format!("volcano_{}", s.id()), &f);
    }
}

/// Tile size (pixels) and pixel size (metres) of the contact sheet.
const SHEET_TILE: u32 = 512;
const SHEET_PX: f64 = 16.0;
const SHEET_COLUMNS: u32 = 6;

#[test]
fn contact_sheet_of_every_kind() {
    let first = (8192.0 / SHEET_PX) as i64 - SHEET_TILE as i64 / 2;
    let r = Region::on_grid(SHEET_PX, first, first, SHEET_TILE, SHEET_TILE);
    let rows = (Kind::ALL.len() as u32).div_ceil(SHEET_COLUMNS);
    let (w, h) = (SHEET_COLUMNS * SHEET_TILE, rows * SHEET_TILE);
    let mut sheet = vec![0u8; (w * h) as usize];
    for (i, k) in Kind::ALL.iter().enumerate() {
        let p = Params::defaults(SPEC.params).with("kind", ParamValue::Enum(k.id().into()));
        let f = eval_on(&Landform, &p, r);
        assert!(f.all_finite(), "{k:?}");
        let (lo, hi) = f.min_max(0).unwrap();
        assert!(hi - lo > 100.0, "{k:?} is flat: {lo} .. {hi}");
        let shade = hillshade(&f, ShadeOpts::default());
        let (tx, ty) = (i as u32 % SHEET_COLUMNS, i as u32 / SHEET_COLUMNS);
        for y in 0..SHEET_TILE {
            let src = &shade[(y * SHEET_TILE) as usize..((y + 1) * SHEET_TILE) as usize];
            let at = ((ty * SHEET_TILE + y) * w + tx * SHEET_TILE) as usize;
            sheet[at..at + SHEET_TILE as usize].copy_from_slice(src);
        }
    }
    let png = encode_png(w, h, 1, &sheet).unwrap();
    let out = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("landform-contact-sheet.png");
    std::fs::write(&out, png).unwrap();
    println!("contact sheet: {}", out.display());
}
