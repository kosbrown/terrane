//! What a second wire on an input means (`InputSpec::combine`): each input of each installed node
//! says it, by its kind or by itself. A new node with an input that says nothing stops here, not
//! at the user, for whom a second wire would silently remove the first one.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use terrane_core::data::PortKind;
use terrane_core::registry::Registry;
use terrane_core::spec::{Combine, InputSpec, NodeSpec};

fn registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

/// Calls `f` for each input that takes one wire.
fn single_inputs(f: &mut dyn FnMut(&NodeSpec, &InputSpec)) {
    let reg = registry();
    for n in reg.iter() {
        for i in n.spec().inputs.iter().filter(|i| !i.variadic) {
            f(n.spec(), i);
        }
    }
}

#[test]
fn every_input_says_how_it_combines() {
    let mut silent = Vec::new();
    single_inputs(&mut |s, i| {
        let primary = s.primary.is_some_and(|(p, _)| p == i.id);
        if i.combine_rule(primary).is_none() {
            silent.push(format!("{}.{} ({:?})", s.type_id, i.id, i.kind));
        }
    });
    assert!(
        silent.is_empty(),
        "name the rule with `.combine(Combine::...)`: {silent:#?}"
    );
}

/// The inputs that name their rule. A change of this list changes what a second wire does.
#[test]
fn the_named_rules_are_the_approved_ones() {
    use Combine::*;
    let want: BTreeSet<(&str, &str, String)> = [
        (Add, "aeolian.wind_sand", "sand"),
        (Add, "erosion.debris_settle", "loose"),
        (Add, "erosion.hydraulic_erosion", "loose"),
        (Add, "erosion.thermal_erosion", "debris"),
        (Max, "color.palette_map", "water_depth"),
        (Max, "color.photo_gradient", "water_depth"),
        (Max, "color.water_tint", "water_depth"),
        (Max, "compose.point_stamp", "shape"),
        (Max, "erosion.hydraulic_erosion", "bedrock"),
        (Max, "render.camera_view", "water"),
        (Max, "water.water_bodies", "dam"),
        (Ground, "datamaps.direction_hue", "height"),
        (Ground, "route.road_network", "height"),
        (Overlap, "render.relief_shade", "occlusion"),
        (Same, "basic.field_math", "b"),
        (Own, "basic.switch", "a"),
        (Own, "basic.switch", "b"),
        (Own, "color.color_layers", "base"),
        (Own, "compose.layer_stack", "base"),
        (Own, "life.mask_collector", "masks"),
        (Own, "life.mask_collector", "masks_2"),
        (Own, "life.mask_collector", "masks_3"),
        (Own, "life.mask_collector", "masks_4"),
        (Own, "life.mask_collector", "masks_5"),
        (Own, "life.mask_collector", "masks_6"),
        (Choose, "basic.convert", "scalar"),
        (Choose, "carto.value_lines", "value"),
        (Choose, "color.lookup_map", "x"),
        (Choose, "color.lookup_map", "y"),
        (Choose, "color.palette_map", "value"),
        (Choose, "color.photo_gradient", "image"),
        (Choose, "color.photo_gradient", "value"),
        (Choose, "compose.placement", "scalar"),
        (Choose, "compose.seamless_tile", "scalar"),
        (Choose, "datamaps.feature_select", "b"),
        (Choose, "datamaps.map_clusters", "a"),
        (Choose, "datamaps.map_clusters", "b"),
        (Choose, "datamaps.map_clusters", "c"),
        (Choose, "water.river_channel", "reference"),
        (Choose, "water.water_bodies", "rainfall"),
        (Choose, "water.water_bodies", "snowfall"),
        (Choose, "water.water_bodies", "temperature"),
        (Ground, "resources.mineral_deposits", "height"),
        (Ground, "resources.natural_ways", "height"),
        (Ground, "resources.resource_map", "height"),
        (Ground, "resources.settlements", "height"),
        (Choose, "resources.mineral_deposits", "rainfall"),
        (Choose, "resources.mineral_deposits", "snowfall"),
        (Choose, "resources.mineral_deposits", "temperature"),
        (Choose, "resources.natural_ways", "rainfall"),
        (Choose, "resources.natural_ways", "snowfall"),
        (Choose, "resources.natural_ways", "temperature"),
        (Choose, "resources.resource_map", "rainfall"),
        (Choose, "resources.resource_map", "snowfall"),
        (Choose, "resources.resource_map", "temperature"),
        (One, "color.water_tint", "water_type"),
        (One, "datamaps.direction_hue", "vector"),
    ]
    .into_iter()
    .map(|(r, t, i)| (t, i, format!("{r:?}")))
    .collect();
    let mut got = BTreeSet::new();
    single_inputs(&mut |s, i| {
        if i.combine != Auto {
            got.insert((
                s.type_id.to_string(),
                i.id.to_string(),
                format!("{:?}", i.combine),
            ));
        }
    });
    let want: BTreeSet<(String, String, String)> = want
        .into_iter()
        .map(|(t, i, r)| (t.to_string(), i.to_string(), r))
        .collect();
    let new: Vec<_> = got.difference(&want).collect();
    let gone: Vec<_> = want.difference(&got).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "new {new:#?}, gone {gone:#?}"
    );
}

/// A rule only makes sense for the data that its combining node takes.
#[test]
fn each_rule_fits_the_kind_of_its_input() {
    use Combine::*;
    single_inputs(&mut |s, i| {
        let primary = s.primary.is_some_and(|(p, _)| p == i.id);
        let kinds: &[PortKind] = match i.combine_rule(primary) {
            Some(Ground | Add) => &[PortKind::Height],
            Some(Max | Same) => &[PortKind::Height, PortKind::Scalar],
            Some(Union | Overlap) => &[PortKind::Mask],
            Some(Mix) => &[PortKind::Color],
            Some(Collect) => &[PortKind::Masks],
            _ => return,
        };
        assert!(kinds.contains(&i.kind), "{}.{}", s.type_id, i.id);
    });
}
