//! The registry against `docs/names.md` (gate G1, approved names): every registered node's
//! label and type id is a row of the approved tables, every approved row of a pack that
//! registers nodes is registered, the approved option names are the option labels the nodes
//! use, and every node carries its docs (the help text the inspector card and Help > Node
//! Reference show). Added by the M2 contract verifier.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use terrane_core::params::ParamKind;
use terrane_core::registry::Registry;

fn names_md() -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/names.md");
    std::fs::read_to_string(p).expect("docs/names.md")
}

/// `type id -> label` of every node row in the "Nodes by pack" tables.
fn approved_nodes(md: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut in_nodes = false;
    for line in md.lines() {
        if line.starts_with("## ") {
            in_nodes = line.trim() == "## Nodes by pack";
            continue;
        }
        if !in_nodes || !line.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        // ["", label, `id`, status, ""]
        if cells.len() < 4 {
            continue;
        }
        let id = cells[2].trim_matches('`');
        if id.contains('.') && cells[3] == "approved" {
            out.insert(id.to_string(), cells[1].to_string());
        }
    }
    out
}

/// The approved option names of the row whose first cell is `where_`.
fn approved_options(md: &str, where_: &str) -> Vec<String> {
    for line in md.lines() {
        let cells: Vec<&str> = line.split('|').map(str::trim).collect();
        if cells.len() >= 4 && cells[1] == where_ {
            return cells[2].split(", ").map(|s| s.trim().to_string()).collect();
        }
    }
    panic!("no row `{where_}` in docs/names.md");
}

fn registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

#[test]
fn registered_nodes_match_the_approved_names() {
    let md = names_md();
    let approved = approved_nodes(&md);
    assert!(approved.len() > 60, "parsed only {} rows", approved.len());
    let r = registry();
    let mut packs = BTreeSet::new();
    let mut errors = Vec::new();
    for n in r.iter() {
        let s = n.spec();
        if s.pack() == "trial" || s.pack() == "fixture" {
            continue;
        }
        packs.insert(s.pack());
        match approved.get(s.type_id) {
            None => errors.push(format!(
                "`{}` ({}) is not an approved type id",
                s.type_id, s.label
            )),
            Some(l) if l != s.label => errors.push(format!(
                "`{}`: label `{}`, approved `{l}`",
                s.type_id, s.label
            )),
            Some(_) => {}
        }
    }
    for (id, label) in &approved {
        let pack = id.split('.').next().unwrap_or("");
        if packs.contains(pack) && r.get(id).is_none() {
            errors.push(format!("approved node `{id}` ({label}) is not registered"));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

/// The labels of the options of every Enum parameter of `type_id`.
fn option_labels(r: &Registry, type_id: &str) -> BTreeSet<String> {
    let n = r
        .get(type_id)
        .unwrap_or_else(|| panic!("{type_id} not registered"));
    let s = n.spec();
    let mut out = BTreeSet::new();
    for p in s.params {
        if let ParamKind::Enum { options, .. } = p.kind {
            out.extend(options.iter().map(|(_, l)| l.to_string()));
        }
    }
    out
}

#[test]
fn approved_option_names_are_used_by_the_nodes() {
    let md = names_md();
    let r = registry();
    let rows = [
        ("Landform kinds", "landform.landform"),
        ("Surface Style styles", "surface.surface_style"),
        ("Thermal Erosion modes", "erosion.thermal_erosion"),
        ("Map Sheet styles", "carto.map_sheet"),
        ("Palette Map mode", "color.palette_map"),
    ];
    let mut errors = Vec::new();
    for (row, id) in rows {
        let have = option_labels(&r, id);
        for name in approved_options(&md, row) {
            if !have.contains(&name) {
                errors.push(format!(
                    "{row}: `{name}` is not an option of {id} (has {have:?})"
                ));
            }
        }
    }
    // Rock presets are graph presets of the rock pack, not an option of a node.
    let presets: BTreeSet<String> = terrane_pack_rock::presets::PRESETS
        .iter()
        .map(|p| p.label.to_string())
        .collect();
    for name in approved_options(&md, "Rock presets") {
        if !presets.contains(&name) {
            errors.push(format!("rock preset `{name}` missing (have {presets:?})"));
        }
    }
    // Node actions (render's actions belong to N20, M3).
    let mut actions = BTreeSet::new();
    for n in r.iter() {
        actions.extend(n.spec().actions.iter().map(|a| a.label.to_string()));
    }
    for name in approved_options(&md, "Node actions") {
        if name != "Render" && !actions.contains(&name) {
            errors.push(format!(
                "action `{name}` is not used by any node (have {actions:?})"
            ));
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn every_node_has_its_docs() {
    let r = registry();
    let mut errors = Vec::new();
    for n in r.iter() {
        let s = n.spec();
        if s.pack() == "trial" || s.pack() == "fixture" {
            continue;
        }
        if s.help.trim().is_empty() {
            errors.push(format!("{}: no node help", s.type_id));
        }
        for p in s.params {
            if p.help.trim().is_empty() {
                errors.push(format!("{}: param `{}` has no help", s.type_id, p.id));
            }
        }
        for a in s.actions {
            if a.help.trim().is_empty() {
                errors.push(format!("{}: action `{}` has no help", s.type_id, a.id));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
