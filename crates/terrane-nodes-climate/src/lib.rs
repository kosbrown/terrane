//! Node pack `climate` (package N21b, plan 5.1): the Climate and Weather State nodes on the
//! climate kernel `terrane-climate` (package N21a, a port of the Tempestarium weather model).
//!
//! | type_id | Label | Locality | Notes |
//! |---|---|---|---|
//! | `climate.climate` | Climate | Global {256, 1024, 1024} | one model year at a fixed grid (100-400 cells); seasonal or yearly rain, snow, temperature, wind, humidity, clouds and two masks |
//! | `climate.weather_state` | Weather State | Global {256, 1024, 1024} | the weather of one moment (season, day, time) after two model days |
//!
//! The climate grid is a square of `n` x `n` cells over the world ([`place`]); the terrain is
//! read into it in `prepare` ([`terrain`]). The tile phase samples the cells with a cubic
//! B-spline at each pixel, so a tiled build has no seams. The kernel runs on the CPU, its loops
//! through `terrane_core::ops::par`, with the same bits for every thread count. The `map`
//! output colours a chosen quantity with the gradients of [`maps`], for the viewport's colour
//! drape. How the outputs drive other nodes: `docs/nodes/climate.md`.
//!
//! Packs depend only on terrane-core, terrane-color, terrane-light and the climate kernel.
//!
//! Attribution of the ERA5 tables of the kernel: Contains modified Copernicus Climate Change
//! Service information (ERA5). Neither the European Commission nor ECMWF is responsible for any
//! use of it.

pub mod climate;
pub mod common;
pub mod maps;
pub mod place;
pub mod terrain;
pub mod weather_state;

use terrane_core::registry::Registry;

/// Number of nodes of this pack.
pub const NODE_COUNT: usize = 2;

/// Registers the nodes of this pack.
pub fn register(r: &mut Registry) {
    r.add(climate::Climate);
    r.add(weather_state::WeatherState);
}

#[cfg(test)]
mod tests {
    use super::register;
    use std::sync::Arc;
    use terrane_core::node::Node;
    use terrane_core::registry::Registry;
    use terrane_testkit::cfg::Tier;
    use terrane_testkit::conformance::{Checker, Rule, check_node, check_pack};

    /// Plan 2.3: every node of this pack through the conformance harness, one test per node so
    /// they run side by side.
    fn conformance(node: Arc<dyn Node>) {
        let t = std::time::Instant::now();
        let r = check_node(node, Tier::from_env());
        println!("{}  ({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
        assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
    }

    /// Climate through the harness for a group of rules. One model year takes some seconds,
    /// and the harness runs `prepare` again for every output of every request, so all rules
    /// together cost about 500 model years (hours on a shared machine). The groups below cover
    /// every rule; each runs in its own process with
    /// `cargo test --release -p terrane-nodes-climate --lib conformance_climate -- --ignored`
    /// (all groups) or with the name of one group.
    fn conformance_climate_rules(rules: &[Rule]) {
        let t = std::time::Instant::now();
        let r = Checker::new(Arc::new(crate::climate::Climate))
            .tier(Tier::from_env())
            .only(rules)
            .run();
        println!("{}  ({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
        assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
    }

    /// Rules 1, 2, 4, 5, 7, 8, 9 and 11 (about 60 model years).
    #[test]
    #[ignore = "about 60 model years; see conformance_climate_rules"]
    fn conformance_climate_basic() {
        conformance_climate_rules(&[
            Rule::OutputSize,
            Rule::Determinism,
            Rule::Coherence,
            Rule::Cancel,
            Rule::Finite,
            Rule::Volume,
            Rule::Bypass,
            Rule::Speed,
        ]);
    }

    /// Rule 3a, tiles on the direct path (about 110 model years).
    #[test]
    #[ignore = "about 110 model years; see conformance_climate_rules"]
    fn conformance_climate_tiles_direct() {
        conformance_climate_rules(&[Rule::TilesA]);
    }

    /// Rule 3b, tiles on the coarse path (about 230 model years).
    #[test]
    #[ignore = "about 230 model years; see conformance_climate_rules"]
    fn conformance_climate_tiles_coarse() {
        conformance_climate_rules(&[Rule::TilesB]);
    }

    /// Rules 6 and 10 (about 90 model years, some at a larger grid). The sandboxed child of
    /// rule 6 replays about 33 model years, longer than the testkit's default child timeout,
    /// so run it with `TERRANE_RULE6_TIMEOUT_S=1800`.
    #[test]
    #[ignore = "about 90 model years; see conformance_climate_rules"]
    fn conformance_climate_state_and_regions() {
        conformance_climate_rules(&[Rule::HiddenState, Rule::DeclaredRegions]);
    }

    #[test]
    fn conformance_weather_state() {
        conformance(Arc::new(crate::weather_state::WeatherState));
    }

    /// The pack-level entry point (the same checks; kept for the registry-wide CI run).
    #[test]
    #[ignore = "the per-node tests above run the same checks"]
    fn check_pack_conformance() {
        check_pack(register, Tier::from_env()).assert_ok();
    }

    /// Every node is registered once, with help texts for the node and every parameter.
    #[test]
    fn register_adds_every_node_with_docs() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), super::NODE_COUNT);
        for n in r.iter() {
            let s = n.spec();
            assert!(s.type_id.starts_with("climate."), "{}", s.type_id);
            assert!(!s.help.is_empty(), "{} has no help", s.type_id);
            for p in s.params {
                assert!(!p.help.is_empty(), "{} `{}` has no help", s.type_id, p.id);
            }
        }
        let ids: Vec<&str> = r.iter().map(|n| n.spec().type_id).collect();
        assert!(ids.contains(&"climate.climate"));
        assert!(ids.contains(&"climate.weather_state"));
    }
}
