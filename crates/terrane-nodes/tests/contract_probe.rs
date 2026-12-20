//! Contract probe of the M2 verifier: every registered node, in a world unlike the harness
//! default (offset to negative coordinates, smaller, another seed and sea level) and at a
//! request size other than its own `ConformanceCfg::size` (so other odd tile cuts and world
//! offsets), must still be deterministic across thread counts and equal direct against tiled
//! (rule 3a, bit-exact or the node's declared bound). Rule 7 (the far corner of a 256K grid)
//! is left to `check_pack` in the default world: in this smaller world a 256K grid has 2 cm
//! pixels, and nodes that read a fixed distance in metres at full resolution (Variant's
//! detail shift) need more memory there than the harness budget (see the M2 contract
//! verifier's handoff note).
//!
//! It takes about an hour in release on 4 cores (every node of every pack), so it is ignored in
//! ordinary runs: `cargo test --release -p terrane-nodes --test contract_probe -- --ignored`.
//! Runs in the tier of `TERRANE_TIER`; `TERRANE_PROBE_PACK=<pack>` limits it to one pack.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::DVec2;
use terrane_core::region::DRect;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::{Checker, Rule};

fn probe_world() -> WorldInfo {
    WorldInfo {
        rect: DRect {
            min: DVec2::new(-7_311.0, 2_053.0),
            max: DVec2::new(-7_311.0 + 5_120.0, 2_053.0 + 5_120.0),
        },
        height_range: (-200.0, 2_800.0),
        sea_level: 35.0,
        seed: 0x5eed_0042,
    }
}

#[test]
#[ignore = "about an hour in release; run with --ignored"]
fn every_node_keeps_the_contract_in_another_world_and_layout() {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let only = std::env::var("TERRANE_PROBE_PACK").ok();
    let tier = Tier::from_env();
    let mut failures = Vec::new();
    let mut n = 0;
    for node in r.iter() {
        let spec = node.spec();
        if only.as_deref().is_some_and(|p| p != spec.pack()) {
            continue;
        }
        eprintln!("probe: {}", spec.type_id);
        let mut cfg = node.conformance();
        // Another request size: other tile cuts and another odd world offset.
        cfg.size += 10;
        let report = Checker::new(node.clone())
            .tier(tier)
            .cfg(cfg)
            .world(probe_world())
            .only(&[Rule::Determinism, Rule::TilesA])
            .run();
        n += 1;
        if !report.is_ok() {
            failures.push(report.summary());
        }
    }
    assert!(n > 0 || only.is_some(), "no nodes registered");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
