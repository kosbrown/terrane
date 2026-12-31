//! The codes of `user.land.*`, and ore places from the deposit keys.
//!
//! `user.land.*` carries the data of Resource Map to Settlements in one mask set. A mask holds
//! only 0 to 1, so each value has a code here. The keys are internal: other nodes should read the
//! outputs. Settlements without Resource Map sends its own values through [`LandCode::encode`]
//! and [`LandCode::decode`] too, so both ways give the same bits.

use super::Land;
use crate::geology::OrePlace;
use crate::names::{class, key};
use terrane_core::maskset::MaskSet;
use terrane_core::ops::flow::priority_flood::Grid;
use terrane_core::ops::fmath;

/// One value of `user.land.*`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandCode {
    /// Quality of fields at the place, 0 to 1.
    Fields,
    /// Grass and wild food, 0 to 1; 1 = 10 people for each km2.
    Wild,
    /// People for each km2 of land from fish, 0 to 20.
    Fish,
    /// Share of full forest that can grow here, 0 to 1.
    Wood,
    /// Good building ground at the place, 0 to 1.
    BuildingGround,
    /// Firewood within reach without coal, 0 to 1; 1 = 100 people for each km2.
    WoodReach,
    /// People who can drink here, 0 to 999,999.
    DrinkingPeople,
    /// Peat, 0 to 1; 1 = 150 people for each km2 for a limited time.
    Peat,
    /// The wood need of one person, 0.5 to 2.5.
    Cold,
}

impl LandCode {
    pub const ALL: [LandCode; 9] = [
        LandCode::Fields,
        LandCode::Wild,
        LandCode::Fish,
        LandCode::Wood,
        LandCode::BuildingGround,
        LandCode::WoodReach,
        LandCode::DrinkingPeople,
        LandCode::Peat,
        LandCode::Cold,
    ];

    /// The key in the mask set.
    pub const fn key(self) -> &'static str {
        match self {
            LandCode::Fields => key::LAND_FIELDS,
            LandCode::Wild => key::LAND_WILD,
            LandCode::Fish => key::LAND_FISH,
            LandCode::Wood => key::LAND_WOOD,
            LandCode::BuildingGround => key::LAND_BUILDING_GROUND,
            LandCode::WoodReach => key::LAND_WOOD_REACH,
            LandCode::DrinkingPeople => key::LAND_DRINKING_PEOPLE,
            LandCode::Peat => key::LAND_PEAT,
            LandCode::Cold => key::LAND_COLD,
        }
    }

    /// The value as a mask value, 0 to 1.
    pub fn encode(self, v: f32) -> f32 {
        let c = match self {
            LandCode::Fish => v / 20.0,
            LandCode::DrinkingPeople => (fmath::log10_64(1.0 + f64::from(v.max(0.0))) / 6.0) as f32,
            LandCode::Cold => (v - 0.5) / 2.0,
            _ => v,
        };
        c.clamp(0.0, 1.0)
    }

    /// The value of a mask value.
    pub fn decode(self, c: f32) -> f32 {
        let c = c.clamp(0.0, 1.0);
        match self {
            LandCode::Fish => c * 20.0,
            LandCode::DrinkingPeople => (fmath::powf64(10.0, f64::from(c) * 6.0) - 1.0) as f32,
            LandCode::Cold => 0.5 + 2.0 * c,
            _ => c,
        }
    }
}

/// A deposit value above this is a place. Sea salt never goes above 0.5, so it gives none.
const PLACE_MIN: f32 = 0.55;
/// A place with this value or more is large.
const LARGE_MIN: f32 = 0.9;

/// The deposit keys that hold ore places, with their class.
const ORE_KEYS: [(&str, u16); 5] = [
    (key::DEPOSIT_COAL, class::COAL),
    (key::DEPOSIT_COPPER, class::COPPER),
    (key::DEPOSIT_TIN, class::TIN),
    (key::DEPOSIT_IRON, class::IRON),
    (key::DEPOSIT_SALT, class::SALT),
];

/// Ore places from the keys `user.deposit.*`: each patch of joined cells above 0.55 is one place
/// at its highest cell (the first one of equal cells). Two places that touch become one. The
/// amount is not known (`tonnes` -1). Order: class, then the first cell of the patch.
pub fn places_from_keys(masks: &MaskSet, land: &Land) -> Vec<OrePlace> {
    let Ok(grid) = Grid::of(&land.region) else {
        return Vec::new();
    };
    let mut places = Vec::new();
    for (k, class) in ORE_KEYS {
        let Some(v) = super::key_on(Some(masks), k, land.region) else {
            continue;
        };
        let mut seen = vec![false; v.len()];
        let mut open = Vec::new();
        for start in 0..v.len() {
            if seen[start] || v[start] <= PLACE_MIN {
                continue;
            }
            seen[start] = true;
            open.push(start as u32);
            let mut best: Option<usize> = None;
            while let Some(c) = open.pop() {
                let i = c as usize;
                let better = best.is_none_or(|b| v[i] > v[b] || (v[i] == v[b] && i < b));
                if better && land.world.rect.contains(land.center(i)) {
                    best = Some(i);
                }
                for j in (0..8).filter_map(|d| grid.neighbour(c, d)) {
                    if !seen[j as usize] && v[j as usize] > PLACE_MIN {
                        seen[j as usize] = true;
                        open.push(j);
                    }
                }
            }
            if let Some(i) = best {
                places.push(OrePlace {
                    pos: land.center(i),
                    class,
                    large: v[i] >= LARGE_MIN,
                    tonnes: -1.0,
                    appear: 0.0,
                });
            }
        }
    }
    places
}

#[cfg(test)]
mod tests {
    use super::LandCode as C;

    #[test]
    fn codes_go_there_and_back() {
        let cases = [
            (C::Fields, vec![0.0, 0.3, 1.0]),
            (C::Wild, vec![0.0, 0.7, 1.0]),
            (C::Fish, vec![0.0, 7.5, 20.0]),
            (C::Wood, vec![0.0, 0.2, 1.0]),
            (C::BuildingGround, vec![0.0, 0.5, 1.0]),
            (C::WoodReach, vec![0.0, 0.9, 1.0]),
            (
                C::DrinkingPeople,
                vec![0.0, 12.0, 200.0, 45_000.0, 999_000.0],
            ),
            (C::Peat, vec![0.0, 0.4, 1.0]),
            (C::Cold, vec![0.5, 1.0, 2.5]),
        ];
        assert_eq!(cases.len(), C::ALL.len());
        for (code, values) in cases {
            for v in values {
                let c = code.encode(v);
                assert!((0.0..=1.0).contains(&c));
                let back = code.decode(c);
                assert!((back - v).abs() <= v * 1e-4 + 1e-6, "{code:?} {v} {back}");
            }
            assert!((0.0..=1.0).contains(&code.encode(1e12)));
            assert!((0.0..=1.0).contains(&code.encode(-5.0)));
        }
    }
}
