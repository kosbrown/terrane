//! The names of the colors in the Inspector (`assets/guide/color_names.json`) are the colors that
//! the pictures use: each one equals its constant in `terrane_pack_resources`.

#![allow(clippy::unwrap_used)]

use serde_json::Value;
use terrane_pack_resources::names::{class, color, rock};
use terrane_pack_resources::resource_map::{HUES, SHOW};
use terrane_pack_resources::settle::draw::NEEDS;
use terrane_pack_resources::settle::draw::fields::COLORS;
use terrane_pack_resources::settle::draw::town::{ROOFS, RUIN};

const TABLE: &str = include_str!("../../../assets/guide/color_names.json");

/// The colors of one entry as (name, color).
fn colors(table: &Value, node: &str, choice: Option<&str>) -> Vec<(String, [u8; 3])> {
    let entries = table["pictures"].as_array().unwrap();
    let e = entries
        .iter()
        .find(|e| e["node"] == node && e["choice"].as_str() == choice)
        .unwrap();
    let rgb = |c: &Value| [0, 1, 2].map(|i| c["rgb"][i].as_u64().unwrap() as u8);
    let list = e["colors"].as_array().unwrap().iter();
    list.map(|c| (c["name"].as_str().unwrap().to_string(), rgb(c)))
        .collect()
}

fn named(list: &[(&str, [u8; 3])]) -> Vec<(String, [u8; 3])> {
    list.iter().map(|(n, c)| ((*n).to_string(), *c)).collect()
}

#[test]
fn the_named_colors_are_the_colors_of_the_pictures() {
    let table: Value = serde_json::from_str(TABLE).unwrap();
    let ore = named(&[
        ("Coal", color::of_class(class::COAL)),
        ("Copper", color::of_class(class::COPPER)),
        ("Tin", color::of_class(class::TIN)),
        ("Iron", color::of_class(class::IRON)),
        ("Salt", color::of_class(class::SALT)),
    ]);
    let mut minerals = named(&[
        ("Granite", color::of_rock(rock::GRANITE)),
        ("Old folded rock", color::of_rock(rock::OLD_FOLDED)),
        ("Volcanic rock", color::of_rock(rock::VOLCANIC)),
        ("Limestone", color::of_rock(rock::LIMESTONE)),
        ("Layered rock", color::of_rock(rock::LAYERED)),
        ("Loose ground", color::of_rock(rock::LOOSE)),
    ]);
    minerals.extend(ore.clone());
    let got = colors(&table, "resources.mineral_deposits", None);
    assert_eq!(got, minerals);

    for ((show, _), hue) in SHOW.iter().zip(HUES) {
        // little is white with 35 % of the hue, as in `resource_map::tint`
        let light = hue.map(|c| (255.0 + (f64::from(c) - 255.0) * 0.35).round() as u8);
        let mut want = named(&[("Little", light), ("Much", hue)]);
        match *show {
            "water" => want.extend(named(&[("Spring", color::of_class(class::SPRING))])),
            "metals" => want.extend(ore.clone()),
            _ => {}
        }
        let got = colors(&table, "resources.resource_map", Some(show));
        assert_eq!(got, want, "{show}");
    }

    let places = colors(&table, "resources.settlements", Some("settlements"));
    // PROPOSED word: docs/dev/v127/words.md (Place)
    let want = named(&[("Place", ROOFS), ("Fields", COLORS[0]), ("Ruin", RUIN)]);
    assert_eq!(places, want);
    let need = colors(&table, "resources.settlements", Some("need"));
    let names = [
        "Water",
        "Food",
        "Firewood and Coal",
        "Building Material",
        "Land",
    ];
    let want: Vec<(&str, [u8; 3])> = names.into_iter().zip(NEEDS).collect();
    assert_eq!(need, named(&want));
}
