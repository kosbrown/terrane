//! Goldens of Settlements on the 16 km world of the tests: the list of places, the trade links and
//! the picture after 800 years, and a map of My places only with dots. A changed place is a changed
//! result: raise `impl_version` of the node.
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-resources --test settlements_golden` rewrites them.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/nature.rs"]
mod nature;

use glam::DVec2;
use nature::natural;
use std::fmt::Write;
use terrane_color::oklab::srgb_encode;
use terrane_core::ctx::MemBackend;
use terrane_core::data::Data;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::FieldKind;
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_pack_resources::settle::own::{self, Kind, MY_PLACES, OwnPlace};
use terrane_pack_resources::settlements::Settlements;
use terrane_testkit::golden::Golden;
use terrane_testkit::images::encode_png;

/// Pixels of a golden; the simulation has as many cells.
const RES: u32 = 256;

fn history() -> Params {
    Params::default().with("years", ParamValue::Float(800.0))
}

fn my_places() -> Params {
    let row = |x: f64, y: f64, kind: Kind, people: u32| OwnPlace {
        kind,
        people,
        ..OwnPlace::at(DVec2::new(x, y))
    };
    let mut rows = Vec::new();
    for (k, kind) in [Kind::Hamlet, Kind::Town, Kind::Village, Kind::City]
        .into_iter()
        .enumerate()
    {
        let x = 2500.0 + 3300.0 * k as f64;
        rows.push(row(x, 4000.0, kind, 0));
        rows.push(row(x + 900.0, 11_000.0, Kind::ByItself, 60 * k as u32));
    }
    let choice = |v: &str| ParamValue::Enum(v.into());
    Params::default()
        .with(MY_PLACES, own::write(&rows))
        .with("come_from", choice("mine"))
        .with("draw_as", choice("dots"))
}

#[test]
fn places_links_and_picture_match_their_goldens() {
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    for (name, p) in [
        ("settlements_800_years", history()),
        ("settlements_my_places", my_places()),
    ] {
        let w = natural(16.0);
        let node = Settlements;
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
        let (Some(Data::Points(places)), Some(Data::Paths(links))) =
            (b.output("places"), b.output("trade_links"))
        else {
            panic!("no places or no links");
        };
        let mut text = String::from("x,y,class,people,founded,ended,level,can_feed,row,mother\n");
        let columns = [
            "people", "founded", "ended", "level", "can_feed", "row", "mother",
        ]
        .map(|c| places.extra.column(c).unwrap());
        for i in 0..places.len() {
            let [x, y] = places.pos[i];
            write!(text, "{x},{y},{}", places.class[i]).unwrap();
            columns
                .iter()
                .for_each(|c| write!(text, ",{}", c[i]).unwrap());
            text.push('\n');
        }
        text.push_str("links: from,to,trade,boat,first year\n");
        for l in &links.paths {
            let [a, b] = [l.knots[0], l.knots[1]];
            let [_, boat, year, _] = a.attrs;
            writeln!(text, "{},{},{},{boat},{year}", a.pos, b.pos, a.strength).unwrap();
        }
        golden
            .check_bytes(&format!("{name}_places.csv"), text.as_bytes())
            .unwrap();
    }
}
