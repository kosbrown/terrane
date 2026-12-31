//! Stored names and fixed numbers of the pack: type ids, port ids, mask keys, class numbers,
//! colors and notice texts. Projects store the ids, keys and classes, so they never change after
//! the release of 1.2.7.

/// Type ids.
pub const RESOURCE_MAP: &str = "resources.resource_map";
pub const MINERAL_DEPOSITS: &str = "resources.mineral_deposits";
pub const NATURAL_WAYS: &str = "resources.natural_ways";
pub const SETTLEMENTS: &str = "resources.settlements";

/// The category of all four nodes.
pub const CATEGORY: &str = "resources";

/// Port ids. One id has one meaning in all four nodes.
pub mod port {
    pub const HEIGHT: &str = "height";
    pub const MASKS: &str = "masks";
    pub const SOIL: &str = "soil";
    pub const RAINFALL: &str = "rainfall";
    pub const SNOWFALL: &str = "snowfall";
    pub const TEMPERATURE: &str = "temperature";
    pub const MINERAL_PLACES: &str = "mineral_places";
    pub const HARBOURS_AND_PASSES: &str = "harbours_and_passes";
    pub const NATURAL_WAYS: &str = "natural_ways";
    pub const AREA: &str = "area";
    pub const VOLCANIC: &str = "volcanic";
    pub const EXPOSURE: &str = "exposure";

    pub const MAP: &str = "map";
    pub const PLACES: &str = "places";
    pub const HOUSES: &str = "houses";

    pub const WATER: &str = "water";
    pub const FOOD: &str = "food";
    pub const FIREWOOD_AND_COAL: &str = "firewood_and_coal";
    pub const BUILDING_MATERIAL: &str = "building_material";
    pub const LAND: &str = "land";
    pub const METALS_AND_SALT: &str = "metals_and_salt";
    pub const TOTAL: &str = "total";
    pub const PEOPLE_POSSIBLE: &str = "people_possible";

    pub const ROCK_KIND: &str = "rock_kind";
    pub const CLAY: &str = "clay";
    pub const STONE: &str = "stone";
    pub const PEAT: &str = "peat";
    pub const COAL: &str = "coal";
    pub const COPPER: &str = "copper";
    pub const TIN: &str = "tin";
    pub const IRON: &str = "iron";
    pub const SALT: &str = "salt";

    pub const WAYS: &str = "ways";
    pub const EASY_WALKING: &str = "easy_walking";
    pub const HARBOURS: &str = "harbours";
    pub const PASSES: &str = "passes";
    pub const BOAT_RIVERS: &str = "boat_rivers";

    pub const BUILDINGS: &str = "buildings";
    pub const FIELDS: &str = "fields";
    pub const FOREST_LEFT: &str = "forest_left";
    pub const TRADE_LINKS: &str = "trade_links";
    pub const PEOPLE_PER_KM2: &str = "people_per_km2";
}

/// Keys in a mask set. The values of `user.land.*` are codes: see [`crate::land::keys`].
pub mod key {
    pub const RESOURCE_WATER: &str = "user.resource.water";
    pub const RESOURCE_FOOD: &str = "user.resource.food";
    pub const RESOURCE_FIREWOOD_AND_COAL: &str = "user.resource.firewood_and_coal";
    pub const RESOURCE_BUILDING_MATERIAL: &str = "user.resource.building_material";
    pub const RESOURCE_LAND: &str = "user.resource.land";
    pub const RESOURCE_METALS_AND_SALT: &str = "user.resource.metals_and_salt";
    pub const RESOURCE_NATURAL_WAYS: &str = "user.resource.natural_ways";
    pub const RESOURCE_TOTAL: &str = "user.resource.total";

    pub const LAND_FIELDS: &str = "user.land.fields";
    pub const LAND_WILD: &str = "user.land.wild";
    pub const LAND_FISH: &str = "user.land.fish";
    pub const LAND_WOOD: &str = "user.land.wood";
    pub const LAND_BUILDING_GROUND: &str = "user.land.building_ground";
    pub const LAND_WOOD_REACH: &str = "user.land.wood_reach";
    pub const LAND_DRINKING_PEOPLE: &str = "user.land.drinking_people";
    pub const LAND_PEAT: &str = "user.land.peat";
    pub const LAND_COLD: &str = "user.land.cold";

    pub const DEPOSIT_CLAY: &str = "user.deposit.clay";
    pub const DEPOSIT_STONE: &str = "user.deposit.stone";
    pub const DEPOSIT_PEAT: &str = "user.deposit.peat";
    pub const DEPOSIT_COAL: &str = "user.deposit.coal";
    pub const DEPOSIT_COPPER: &str = "user.deposit.copper";
    pub const DEPOSIT_TIN: &str = "user.deposit.tin";
    pub const DEPOSIT_IRON: &str = "user.deposit.iron";
    pub const DEPOSIT_SALT: &str = "user.deposit.salt";

    pub const ROCK_WELLS: &str = "user.rock.wells";
    pub const ROCK_SOIL: &str = "user.rock.soil";

    pub const WAY_VALUE: &str = "user.way.value";
    pub const WAY_EASY_WALKING: &str = "user.way.easy_walking";
    pub const WAY_HARBOURS: &str = "user.way.harbours";
    pub const WAY_PASSES: &str = "user.way.passes";
    pub const WAY_BOAT_RIVERS: &str = "user.way.boat_rivers";

    pub const SETTLEMENT_BUILDINGS: &str = "user.settlement.buildings";
    pub const SETTLEMENT_FIELDS: &str = "user.settlement.fields";
    pub const SETTLEMENT_FOREST_LEFT: &str = "user.settlement.forest_left";

    /// Fixed keys that the pack reads.
    pub const WATER: &str = "water";
    pub const WATER_DEPTH: &str = "water_depth";
    pub const FRESH_WATER: &str = "fresh_water";
    pub const SALT_WATER: &str = "salt_water";
    pub const SEA: &str = "sea";
    pub const TREES: &str = "trees";
    pub const VEGETATION: &str = "vegetation";
}

/// Class numbers of points (column `class`).
pub mod class {
    /// Reserved: clay, stone and peat are no places in 1.2.7.
    pub const CLAY: u16 = 101;
    pub const STONE: u16 = 102;
    pub const PEAT: u16 = 103;
    pub const COAL: u16 = 104;
    pub const COPPER: u16 = 105;
    pub const TIN: u16 = 106;
    pub const IRON: u16 = 107;
    /// A salt spring or a salt lake.
    pub const SALT: u16 = 108;
    /// A spring of fresh water.
    pub const SPRING: u16 = 109;

    pub const HARBOUR: u16 = 201;
    pub const LANDING: u16 = 202;
    pub const PASS: u16 = 203;
    /// Reserved.
    pub const CROSSING: u16 = 204;

    pub const HAMLET: u16 = 301;
    pub const VILLAGE: u16 = 302;
    pub const TOWN: u16 = 303;
    pub const CITY: u16 = 304;
    /// Nobody lives here now.
    pub const RUIN: u16 = 305;
    /// A house of 8 x 5 m, 10 x 6 m and 20 x 6 m, at the scale 1.
    pub const SMALL_HOUSE: u16 = 311;
    pub const HOUSE: u16 = 312;
    pub const LARGE_HOUSE: u16 = 313;

    /// The class of a living place with this many people.
    pub fn of_people(people: f64) -> u16 {
        match people {
            p if p < 150.0 => HAMLET,
            p if p < 1000.0 => VILLAGE,
            p if p < 5000.0 => TOWN,
            _ => CITY,
        }
    }

    /// True for coal, copper, tin, iron and salt: the places that people can mine.
    pub fn is_ore(class: u16) -> bool {
        (COAL..=SALT).contains(&class)
    }
}

/// Names of the extra columns of points. [`terrane_core::points::NOT_KNOWN`] = not known.
pub mod column {
    /// Mineral Deposits: metal in the ground.
    pub const TONNES: &str = "tonnes";
    /// Settlements.
    pub const PEOPLE: &str = "people";
    pub const FOUNDED: &str = "founded";
    pub const ENDED: &str = "ended";
    /// 2 First farmers, 3 Bronze, 4 Iron (1 and 5 are reserved).
    pub const LEVEL: &str = "level";
    pub const AROUND: &str = "around";
    /// People that live from the fields of the place, also those who buy from it.
    pub const FARMED: &str = "farmed";
    /// People that one km2 of its best fields feeds.
    pub const FIELD_PEOPLE: &str = "field_people";
    /// The most people that the land and the trade feed; 0 for a ruin.
    pub const CAN_FEED: &str = "can_feed";
    /// The row in My places, from 0; not known = the place began by itself.
    pub const ROW: &str = "row";
    /// The place that the first people came from, as its number in these points, from 0.
    pub const MOTHER: &str = "mother";
    /// Houses: the size on the ground in metres.
    pub const LENGTH: &str = "length";
    pub const WIDTH: &str = "width";
    /// Houses: the number of its place in the output Places, from 0.
    pub const PLACE: &str = "place";
}

/// Rock kinds (output Rock Kind).
pub mod rock {
    pub const WATER: u8 = 0;
    pub const GRANITE: u8 = 1;
    pub const OLD_FOLDED: u8 = 2;
    pub const VOLCANIC: u8 = 3;
    pub const LIMESTONE: u8 = 4;
    pub const LAYERED: u8 = 5;
    pub const LOOSE: u8 = 6;
}

/// Colors as sRGB bytes. The look: docs/dev/v127/PLAN.md, "Colors".
pub mod color {
    use super::{class, rock};

    /// The color of a point class; grey for an unknown class.
    pub const fn of_class(c: u16) -> [u8; 3] {
        match c {
            class::COAL => [30, 30, 34],
            class::COPPER => [170, 82, 20],
            class::TIN => [90, 98, 110],
            class::IRON => [140, 30, 30],
            class::SALT => [70, 110, 150],
            class::SPRING => [12, 84, 190],
            class::HARBOUR => [0, 96, 110],
            class::LANDING => [0, 140, 150],
            class::PASS => [110, 70, 30],
            class::HAMLET => [196, 168, 120],
            class::VILLAGE => [176, 120, 70],
            class::TOWN => [160, 74, 48],
            class::CITY => [120, 34, 40],
            class::RUIN => [150, 150, 140],
            class::SMALL_HOUSE => [142, 124, 92],
            class::HOUSE => [112, 98, 80],
            class::LARGE_HOUSE => [150, 92, 70],
            _ => [128, 128, 128],
        }
    }

    /// [`of_class`] with full opacity, for `PointSet::color`.
    pub const fn point(c: u16) -> [u8; 4] {
        let [r, g, b] = of_class(c);
        [r, g, b, 255]
    }

    /// The color of a rock kind.
    pub const fn of_rock(id: u8) -> [u8; 3] {
        match id {
            rock::GRANITE => [214, 132, 128],
            rock::OLD_FOLDED => [148, 124, 168],
            rock::VOLCANIC => [92, 92, 104],
            rock::LIMESTONE => [120, 170, 200],
            rock::LAYERED => [206, 178, 116],
            rock::LOOSE => [240, 232, 190],
            _ => [150, 190, 220],
        }
    }

    /// Resource Map: the hue of each choice of Show.
    pub const TOTAL: [u8; 3] = [190, 24, 110];
    pub const WATER: [u8; 3] = [12, 84, 190];
    pub const FOOD: [u8; 3] = [18, 120, 44];
    pub const FIREWOOD: [u8; 3] = [150, 62, 10];
    pub const BUILDING: [u8; 3] = [176, 40, 60];
    pub const LAND: [u8; 3] = [170, 110, 0];
    pub const METALS: [u8; 3] = [104, 48, 160];
    pub const WAYS: [u8; 3] = [0, 116, 122];
}

/// Notice texts. A node gives one at a time. `{..}` is filled in by the node.
///
/// Words: docs/dev/v127/approve.md.
pub mod notice {
    pub const N1_RAIN: &str = "Rain: one value everywhere. Connect Climate for a better map.";
    pub const N2_TREES: &str = "Trees: one value everywhere. Connect Plant Cover for a better map.";
    pub const N3_WATER: &str = "Water: estimated. Connect Water Bodies for a better map.";
    pub const N4_NO_BOAT_RIVER: &str =
        "No boat river on this world. The largest river is too small.";
    pub const N5_NO_LAND: &str = "No land, so no ore.";
    pub const N6_ORE_OFF: &str = "Ore amount is 0. The map has no ore.";
    pub const N8_NO_ROCK: &str = "This map has no rock for ore. Try another Seed.";
    pub const N10_NO_LAND: &str = "No land, so nobody can live here.";
    pub const N12_ESTIMATED: &str =
        "Resources: estimated from the height. Connect Resource Map for a better result.";
    pub const N15_NO_METAL: &str = "No metal here, so people stay at First farmers. Raise \
         Outside trade, or raise Ore amount in Mineral Deposits.";
    pub const N19_ROCK_AND_ORE: &str =
        "Rock and ore do not fit together. Connect Masks of Mineral Deposits too.";
    pub const N20_NO_ORE_PLACES: &str =
        "No ore places. Connect Resource Places of Resource Map to Mineral Places.";

    pub fn n7_no_ore(ore_amount: &str) -> String {
        format!(
            "No ore on this map. This is normal for a small map. Raise Ore amount to {ore_amount}."
        )
    }
    pub fn n9_too_many(ore_amount: &str) -> String {
        format!("Too many places. Ore amount {ore_amount} is used.")
    }
    /// `need`: Water, Food, Firewood, Building material or Good land.
    pub fn n11_nobody(need: &str) -> String {
        format!("No place is good enough. {need} is missing.")
    }
    pub fn n13_many_villages(n: u64) -> String {
        format!("Each place stands for about {n} villages, because the world is large.")
    }
    pub fn n14_limit(places: usize) -> String {
        format!("The limit of {places} places is reached.")
    }
    // Words: docs/dev/v127/approve.md
    /// A number from 1,000 on, with a comma.
    fn thousands(n: usize) -> String {
        match n / 1000 {
            0 => n.to_string(),
            k => format!("{},{:03}", thousands(k), n % 1000),
        }
    }
    // PROPOSED word: docs/dev/v127/words.md
    pub fn n23_houses(shown: usize, all: usize) -> String {
        format!(
            "Houses has {} of {} houses. Each place keeps the houses near its middle.",
            thousands(shown),
            thousands(all)
        )
    }
    pub const N21_NO_ROWS: &str = "My places is empty. Put a place on the map, or set Places \
         come from to History.";
    // Words: docs/dev/v127/approve.md
    pub fn n22_too_many_people(n: usize) -> String {
        match n {
            1 => "1 of My places has more people than its land can feed.".into(),
            _ => format!("{n} of My places have more people than their land can feed."),
        }
    }
    pub fn n16_my_places(n: usize) -> String {
        match n {
            1 => "1 of My places is in water or outside the world. It is not used.".into(),
            _ => format!("{n} of My places are in water or outside the world. They are not used."),
        }
    }
}

/// N1 comes only on worlds of this width (m) or more: on a smaller world one value is right.
pub const ONE_CLIMATE_BELOW_M: f64 = 200_000.0;

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::maskset::is_valid_key;

    #[test]
    fn every_key_is_valid() {
        for k in [
            key::RESOURCE_WATER,
            key::LAND_BUILDING_GROUND,
            key::LAND_DRINKING_PEOPLE,
            key::DEPOSIT_SALT,
            key::ROCK_WELLS,
            key::WAY_BOAT_RIVERS,
            key::SETTLEMENT_FOREST_LEFT,
            key::SALT_WATER,
            key::VEGETATION,
        ] {
            assert!(is_valid_key(k), "{k}");
        }
    }

    #[test]
    fn classes_of_people() {
        let of = class::of_people;
        assert_eq!(
            [of(0.0), of(149.9), of(150.0), of(999.9)],
            [301, 301, 302, 302]
        );
        assert_eq!([of(1000.0), of(4999.0), of(5000.0)], [303, 303, 304]);
        assert!(class::is_ore(104) && class::is_ore(108));
        assert!(!class::is_ore(103) && !class::is_ore(109));
    }
}
