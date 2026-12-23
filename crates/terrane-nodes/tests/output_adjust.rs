//! HL18: which registered nodes offer the Output-adjust group. A node whose conformance checks
//! the volume rule must not offer it (a pointwise change of the height breaks the rule), and the
//! Surface pack offers it nowhere (plan 3.6: volume-rule nodes).
//!
//! Owner: HL18. Run: `cargo test -p terrane-nodes --test output_adjust`.

#![allow(clippy::unwrap_used)]

use terrane_core::eval::adjust;
use terrane_core::registry::Registry;

fn registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

#[test]
fn volume_rule_nodes_do_not_offer_the_group() {
    let r = registry();
    let offending: Vec<&str> = r
        .iter()
        .filter(|n| n.conformance().volume && adjust::supports(n.spec()))
        .map(|n| n.spec().type_id)
        .collect();
    assert!(
        offending.is_empty(),
        "volume-rule nodes with the group: {offending:?}"
    );
}

#[test]
fn no_surface_node_offers_the_group() {
    let r = registry();
    let surface: Vec<&str> = r
        .iter()
        .filter(|n| n.spec().type_id.starts_with("surface.") && adjust::supports(n.spec()))
        .map(|n| n.spec().type_id)
        .collect();
    assert!(surface.is_empty(), "{surface:?}");
}

#[test]
fn ordinary_height_nodes_offer_the_group() {
    let r = registry();
    for id in ["basic.noise", "basic.blur", "erosion.hydraulic_erosion"] {
        let spec = r.spec(id).unwrap();
        assert!(adjust::supports(spec), "{id}");
    }
}
