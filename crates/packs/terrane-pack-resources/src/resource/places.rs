//! Places as points and back: ore, harbours, landings, passes and springs.
//!
//! | Column | Ore (104 to 108) | Ways (201 to 203) | Spring (109) |
//! |---|---|---|---|
//! | `scale` | 0.3 small, 1 large | how good it is, 0 to 1 | 1 |
//! | `tonnes` | metal in the ground, -1 not known | -1 | -1 |
//!
//! `z` is the height of the cell and `color` the color of the class.

use crate::geology::OrePlace;
use crate::land::Land;
use crate::names::{class, color, column};
use crate::ways::WayPlace;
use glam::DVec2;
use terrane_core::points::{NOT_KNOWN, Point, PointSet};

const SMALL: f32 = 0.3;
const LARGE: f32 = 1.0;
/// An ore place of this `scale` or more is large.
const LARGE_MIN: f32 = 0.65;

fn point(land: &Land, pos: DVec2, class: u16, scale: f32) -> Point {
    Point {
        z: land.cell_of(pos).map_or(0.0, |i| land.h[i]),
        scale,
        class,
        color: color::point(class),
        ..Point::at(pos.to_array())
    }
}

/// Ore places as points, with the column `tonnes`.
pub fn ore_points(places: &[OrePlace], land: &Land) -> PointSet {
    let scale = |p: &OrePlace| if p.large { LARGE } else { SMALL };
    let mut set: PointSet = places
        .iter()
        .map(|p| point(land, p.pos, p.class, scale(p)))
        .collect();
    let tonnes = places.iter().map(|p| p.tonnes as f32).collect();
    set.extra.set(column::TONNES, tonnes);
    set
}

/// The ore places of a point set: the classes 104 to 108. Other points are left out.
pub fn ore_places(set: &PointSet) -> Vec<OrePlace> {
    let tonnes = set.extra.column(column::TONNES);
    (0..set.len())
        .filter(|&i| class::is_ore(set.class[i]))
        .map(|i| OrePlace {
            pos: DVec2::from_array(set.pos[i]),
            class: set.class[i],
            large: set.scale[i] >= LARGE_MIN,
            tonnes: f64::from(tonnes.map_or(NOT_KNOWN, |t| t[i])),
            appear: 0.0,
        })
        .collect()
}

/// Harbours, landings and passes as points.
pub fn way_points(places: &[WayPlace], land: &Land) -> PointSet {
    places
        .iter()
        .map(|p| point(land, p.pos, p.class, p.score))
        .collect()
}

pub fn spring_points(springs: &[DVec2], land: &Land) -> PointSet {
    springs
        .iter()
        .map(|&p| point(land, p, class::SPRING, 1.0))
        .collect()
}

/// All points of the sets in order, with the column `tonnes`. Other extra columns are left out.
pub fn join(sets: &[&PointSet]) -> PointSet {
    let mut out: PointSet = sets
        .iter()
        .flat_map(|s| (0..s.len()).filter_map(|i| s.get(i)))
        .collect();
    let tonnes = sets
        .iter()
        .flat_map(|s| {
            let t = s.extra.column(column::TONNES);
            (0..s.len()).map(move |i| t.map_or(NOT_KNOWN, |t| t[i]))
        })
        .collect();
    out.extra.set(column::TONNES, tonnes);
    out
}
