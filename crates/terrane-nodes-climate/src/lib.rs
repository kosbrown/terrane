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
    use terrane_testkit::conformance::{check_node, check_pack};

    /// Plan 2.3: every node of this pack through the conformance harness, one test per node so
    /// they run side by side.
    fn conformance(node: Arc<dyn Node>) {
        let t = std::time::Instant::now();
        let r = check_node(node, Tier::from_env());
        println!("{}  ({:.1} s)", r.summary(), t.elapsed().as_secs_f64());
        assert!(r.is_ok(), "conformance failed:\n{}", r.summary());
    }

    /// Slow: about 450 model years (the harness runs `prepare` for every output of every
    /// request), so it is not in the quick suite. Run it with
    /// `cargo test -p terrane-nodes-climate --lib conformance_climate -- --ignored`.
    #[test]
    #[ignore = "about 450 model years; run on its own, see the doc comment"]
    fn conformance_climate() {
        conformance(Arc::new(crate::climate::Climate));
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
