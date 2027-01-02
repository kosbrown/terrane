//! Turn and look of a place in My places: 0 and 0 change no bit of an output; other values turn the
//! drawing or make another one.
//!
//! `TERRANE_BITS=file cargo test -p terrane-pack-resources --test settlements_turn bits` writes a
//! number for all outputs of many runs, to compare two versions of the code.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/nature.rs"]
mod nature;

use common::worlds::{self, TestWorld};
use glam::DVec2;
use nature::natural;
use std::fmt::Write;
use terrane_core::ctx::{MemBackend, ViewInfo};
use terrane_core::data::Data;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{ActionResult, Node};
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_pack_resources::settle::own;
use terrane_pack_resources::settlements::{KEEP_PLACES, Settlements};

const RES: u32 = 256;

/// FNV-1a.
struct Bits(u64);

impl Bits {
    fn add(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3);
        }
    }

    fn field(&mut self, f: &Field) {
        self.add(format!("{:?} {:?} {}", f.kind, f.region, f.channels).as_bytes());
        for v in f.data() {
            self.add(&v.to_bits().to_le_bytes());
        }
    }
}

/// One number for each output.
fn bits_of(all: &std::collections::BTreeMap<String, Data>) -> Vec<(String, u64)> {
    let one = |d: &Data| {
        let mut b = Bits(0xcbf2_9ce4_8422_2325);
        match d {
            Data::Field(f) => b.field(f),
            Data::Masks(m) => {
                for (k, f) in &m.maps {
                    b.add(k.as_bytes());
                    b.field(f);
                }
            }
            Data::Points(p) => b.add(format!("{p:?}").as_bytes()),
            Data::Paths(p) => b.add(format!("{p:?}").as_bytes()),
        }
        b.0
    };
    all.iter().map(|(k, d)| (k.clone(), one(d))).collect()
}

/// All outputs on the whole world and on a near tile around each of `near`.
fn run(w: &TestWorld, p: &Params, near: &[DVec2]) -> Vec<MemBackend> {
    let node = Settlements;
    let mut b = w
        .backend(node.spec(), prepare_region(&w.info, RES))
        .with_params(p)
        .unwrap();
    let state = b.run_prepare(&node).unwrap();
    let mut tiles = vec![w.info.grid_region(RES)];
    tiles.extend(near.iter().map(|q| {
        let q = (*q / 4.0).floor();
        Region::on_grid(4.0, q.x as i64 - 128, q.y as i64 - 128, 256, 256)
    }));
    let tile = |r: Region| {
        let height = w.field(FieldKind::Height, r.expand_px(2), &w.height);
        let mut b = MemBackend::new(node.spec(), r)
            .with_world(w.info.clone())
            .with_params(p)
            .unwrap()
            .global(state.clone())
            .input("masks", w.masks(r))
            .input("height", height);
        b.run(&node).unwrap();
        b
    };
    tiles.into_iter().map(tile).collect()
}

fn choice(v: &str) -> ParamValue {
    ParamValue::Enum(v.into())
}

/// A row as an old file has it.
fn old_row(x: f64, y: f64, kind: &str, people: i64) -> Params {
    Params::new()
        .with("x", ParamValue::Float(x))
        .with("y", ParamValue::Float(y))
        .with("kind", choice(kind))
        .with("people", ParamValue::Int(people))
}

const SPOTS: [(f64, f64, &str, i64); 6] = [
    (6000.0, 11_000.0, "town", 0),
    (11_500.0, 9500.0, "city", 20_000),
    (9500.0, 13_000.0, "village", 0),
    (13_000.0, 13_500.0, "hamlet", 0),
    (12_500.0, 5000.0, "by_itself", 0),
    (8000.0, 7500.0, "town", 3500),
];

fn old_rows() -> Vec<Params> {
    SPOTS
        .iter()
        .map(|(x, y, k, n)| old_row(*x, *y, k, *n))
        .collect()
}

/// The rows with turn and look for the first place.
fn rows_with(turn: f64, look: i64) -> Vec<Params> {
    let mut rows = old_rows();
    for (i, r) in rows.iter_mut().enumerate() {
        let on = i == 0;
        r.set("turn", ParamValue::Float(if on { turn } else { 0.0 }));
        r.set("look", ParamValue::Int(if on { look } else { 0 }));
    }
    rows
}

fn with(rows: Vec<Params>, draw: &str, years: f64) -> Params {
    Params::new()
        .with("years", ParamValue::Float(years))
        .with("draw_as", choice(draw))
        .with("my_places", ParamValue::List(rows))
}

#[test]
fn an_old_file_and_zero_give_equal_bits() {
    let w = natural(16.0);
    let near = [DVec2::new(SPOTS[0].0, SPOTS[0].1)];
    for draw in ["houses", "dots"] {
        let all = |rows| {
            let tiles = run(&w, &with(rows, draw, 400.0), &near);
            tiles
                .iter()
                .map(|b| bits_of(b.outputs()))
                .collect::<Vec<_>>()
        };
        assert_eq!(all(old_rows()), all(rows_with(0.0, 0)), "{draw}");
    }
}

#[test]
fn turn_and_look_change_the_houses_of_their_place_and_no_dot() {
    let w = natural(16.0);
    let near = [SPOTS[0], SPOTS[1]].map(|s| DVec2::new(s.0, s.1));
    let map = |turn, look, draw| {
        let tiles = run(&w, &with(rows_with(turn, look), draw, 400.0), &near);
        [1, 2].map(|t| tiles[t].output_field("map").unwrap().clone())
    };
    let before = map(0.0, 0, "houses");
    for (turn, look) in [(90.0, 0), (0.0, 1), (0.0, 2)] {
        let after = map(turn, look, "houses");
        assert!(!after[0].bits_eq(&before[0]), "{turn} {look}");
        assert!(after[1].bits_eq(&before[1]), "the other place stays");
        let dots = [map(0.0, 0, "dots"), map(turn, look, "dots")];
        assert!(dots[0][0].bits_eq(&dots[1][0]), "dots");
    }
}

#[test]
fn keep_places_keeps_turn_and_look() {
    let w = natural(16.0);
    let p = with(rows_with(35.0, 7), "houses", 400.0);
    let mut b = w
        .backend(Settlements.spec(), prepare_region(&w.info, RES))
        .with_params(&p)
        .unwrap();
    let done = b.run_action(&Settlements, KEEP_PLACES, ViewInfo::default(), None);
    let Ok(ActionResult::ParamEdits(e)) = done else {
        panic!("no edits")
    };
    let rows = own::read(&Params::new().with(own::MY_PLACES, e[0].value.clone())).unwrap();
    assert!(rows.len() > SPOTS.len());
    for r in &rows {
        let first = r.pos == DVec2::new(SPOTS[0].0, SPOTS[0].1);
        let want = if first { (35.0, 7) } else { (0.0, 0) };
        assert_eq!((r.turn, r.look), want);
    }
    assert!(rows.iter().any(|r| r.look == 7));
}

#[test]
fn bits() {
    let Ok(file) = std::env::var("TERRANE_BITS") else {
        return;
    };
    let near: Vec<DVec2> = SPOTS.iter().map(|s| DVec2::new(s.0, s.1)).collect();
    let mut text = String::new();
    for w in [
        natural(16.0),
        worlds::good_plain(),
        worlds::coast(),
        natural(40.0),
    ] {
        for years in [0.0, 400.0, 800.0, 1600.0] {
            for rows in [Vec::new(), old_rows()] {
                for draw in ["houses", "dots"] {
                    let p = Params::new()
                        .with("years", ParamValue::Float(years))
                        .with("draw_as", choice(draw))
                        .with("my_places", ParamValue::List(rows.clone()));
                    for (t, b) in run(&w, &p, &near).iter().enumerate() {
                        for (k, v) in bits_of(b.outputs()) {
                            let (name, n) = (w.name, rows.len());
                            let side = w.info.rect.size().x;
                            writeln!(text, "{name} {side} {years} {n} {draw} {t} {k} {v:016x}")
                                .unwrap();
                        }
                    }
                }
            }
        }
    }
    std::fs::write(file, text).unwrap();
}
