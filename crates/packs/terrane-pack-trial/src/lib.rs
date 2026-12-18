//! Node pack `trial`: the contract trial and fixture nodes (plan 2.3 "Freeze procedure"; feature
//! `trial-nodes` of terrane-nodes).
//!
//! Owner: E1b (the whole crate). Packs depend only on terrane-core, terrane-color and (datamaps,
//! carto, render) terrane-light. Parallel loops use `ops::par` only.
//!
//! One node per case of the contract:
//!
//! | type_id | Case |
//! |---|---|
//! | `trial.noise` | Pointwise source (value noise on world-metre lattices); GPU kernel in `gpu` |
//! | `trial.blur` | Halo, maskable (separable box mean, radius in metres); GPU kernel in `gpu` |
//! | `trial.place` | Pull: rotated and shifted placement, declares its input region |
//! | `trial.thermal` | Global: `prepare` (Jacobi thermal relaxation with `for_rows_mut_n`) + tile phase with refine levels |
//! | `trial.path` | Vector: path output |
//! | `trial.points` | Points producer (and a density mask) |
//! | `trial.masks` | Masks pass-through |
//! | `trial.stack` | layer-stack shape: `LayerList` with two parallel variadic inputs |
//! | `trial.table` | table shape: `Table` rows give open mask keys; fixed layer outputs `snow` and `sand` |
//! | `trial.actions` | one action per `ActionResult` kind |
//! | `trial.param_<kind>` | one fixture node per `ParamKind` (21); `trial.param_paint` is tagged `paint-mask` |
//! | `trial.convert_color` | a Convert node (tag `convert`): Color to Height |

pub mod actions;
pub mod blur;
pub mod common;
pub mod fixtures;
pub mod gpu;
pub mod masks;
pub mod noise;
pub mod path;
pub mod place;
pub mod points;
pub mod stack;
pub mod table;
pub mod thermal;

pub use gpu::attach_gpu;
use terrane_core::registry::Registry;

/// The core nodes of the trial (every case except the per-`ParamKind` fixtures).
pub fn register_core(r: &mut Registry) {
    r.add(noise::TrialNoise);
    r.add(blur::TrialBlur);
    r.add(place::TrialPlace);
    r.add(thermal::TrialThermal);
    r.add(path::TrialPath);
    r.add(points::TrialPoints);
    r.add(masks::TrialMasks);
    r.add(stack::TrialStack);
    r.add(table::TrialTable);
    r.add(actions::TrialActions);
}

/// Registers every node of this pack: the core trial nodes and the fixture nodes.
pub fn register(r: &mut Registry) {
    register_core(r);
    fixtures::register(r);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_adds_every_node_without_problems() {
        let mut r = Registry::new();
        register(&mut r);
        assert!(r.problems().is_empty(), "{:?}", r.problems());
        assert_eq!(r.iter().count(), 10 + fixtures::FIXTURE_COUNT);
        assert!(r.iter().all(|n| n.spec().type_id.starts_with("trial.")));
        assert_eq!(r.by_tag("convert").count(), 1);
        assert_eq!(r.by_tag("paint-mask").count(), 1);
        let mut c = Registry::new();
        register_core(&mut c);
        assert_eq!(c.iter().count(), 10);
    }
}
