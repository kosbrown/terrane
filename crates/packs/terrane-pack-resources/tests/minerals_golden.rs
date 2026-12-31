//! Goldens of Mineral Deposits: the rocks, the picture and the list of places of two worlds of the
//! tests, 16 km at Ore amount 10 and 200 km at Ore amount 1. A changed place or rock is a changed
//! result: raise `impl_version` of the node.
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-resources --test minerals_golden` rewrites them.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/nature.rs"]
mod nature;

use nature::natural;
use std::fmt::Write;
use terrane_color::oklab::srgb_encode;
use terrane_core::ctx::MemBackend;
use terrane_core::data::Data;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::FieldKind;
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_pack_resources::minerals::MineralDeposits;
use terrane_testkit::golden::Golden;
use terrane_testkit::images::encode_png;

/// Pixels of a golden; the grid S has as many cells, as in a preview of this size.
const RES: u32 = 128;
const TOL: f32 = 2.0 / 65535.0;

#[test]
fn rocks_places_and_picture_match_their_goldens() {
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    for (name, size_km, ore_amount) in [
        ("minerals_16km_ore_10", 16.0, 10.0),
        ("minerals_200km_ore_1", 200.0, 1.0),
    ] {
        let w = natural(size_km);
        let mut p = Params::default();
        p.set("ore_amount", ParamValue::Float(ore_amount));
        let node = MineralDeposits;
        let mut b = w
            .backend(node.spec(), prepare_region(&w.info, RES))
            .with_params(&p)
            .unwrap();
        let state = b.run_prepare(&node).unwrap();
        let r = w.info.grid_region(RES);
        let height = w.field(FieldKind::Height, r.expand_px(2), &w.height);
        let mut b = MemBackend::new(node.spec(), r)
            .with_world(w.info.clone())
            .with_params(&p)
            .unwrap()
            .global(state)
            .input("masks", w.masks(r))
            .input("height", height);
        b.run(&node).unwrap();
        for id in ["rock_kind", "clay"] {
            let f = b.output_field(id).unwrap();
            golden.check_field(&format!("{name}_{id}"), f, TOL).unwrap();
        }
        let map = b.output_field("map").unwrap();
        // north is up in the file, and row 0 of a field is in the south
        let pixels: Vec<u8> = (0..RES)
            .rev()
            .flat_map(|y| (0..RES).flat_map(move |x| [0, 1, 2].map(|c| (x, y, c))))
            .map(|(x, y, c)| (srgb_encode(map.get(x, y, c).unwrap()) * 255.0).round() as u8)
            .collect();
        let png = encode_png(RES, RES, 3, &pixels).unwrap();
        golden
            .check_bytes(&format!("{name}_map.png"), &png)
            .unwrap();
        let Some(Data::Points(places)) = b.output("places") else {
            panic!("no places")
        };
        let tonnes = places.extra.column("tonnes").unwrap();
        let mut list = String::from("class,x,y,scale,tonnes\n");
        for (i, q) in places.pos.iter().enumerate() {
            let (class, scale) = (places.class[i], places.scale[i]);
            let [x, y] = q;
            writeln!(list, "{class},{x:.3},{y:.3},{scale},{:.1}", tonnes[i]).unwrap();
        }
        let file = format!("{name}_places.csv");
        golden.check_bytes(&file, list.as_bytes()).unwrap();
    }
}
