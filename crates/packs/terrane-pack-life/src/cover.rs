//! `life.plant_cover` (Plant Cover) and `life.habitat_layers` (Habitat Layers): vegetation from
//! the plant engine ([`crate::plants`]), plan 3.15.
//!
//! Plant Cover takes its species from one of six biome presets (up to 8 species each) and
//! writes `density`, `biome`, `canopy_height`, `color`, `points`, `masks` and the fixed outputs
//! `species_0..7`. Habitat Layers takes its species from a table (up to 4 layers x 4 species),
//! has explicit weights for the dead zone, water, sand and snow inputs, and writes `layer_0..3`,
//! `points`, `density` and `masks`.
//!
//! Masks: the `masks` input is passed through; the node adds `vegetation` (total density),
//! `trees` (layer 0) and `user.species.<name>` per species (Habitat Layers also
//! `user.layer.<k>`), merged by the mask rule (max).

use crate::common::{
    Cancel, colour, degrees, input, masks_on, merge_into, metres, number, ratio, seed_of,
};
use crate::plants::{Climate, Densities, Env, LAYERS, Plants, Species, Weights, metres_field};
use crate::scatter::{MAX_REQUEST_CELLS, MBox};
use crate::stamp::stamp_max;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::maskset::{MaskSet, is_valid_key};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::par;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample};

/// Most species of Plant Cover (one fixed output each).
pub const COVER_SPECIES: usize = 8;
/// Most rows of the Habitat Layers table.
pub const MAX_ROWS: u32 = 16;
/// Most species per layer of Habitat Layers.
pub const PER_LAYER: usize = 4;
/// The total density below which a pixel counts as bare in the `biome` output.
pub const BARE: f32 = 0.05;

const SALT_COVER: u32 = 0x9C0E_0001;
const SALT_HABITAT: u32 = 0x9C0E_0002;

static INPUTS: &[InputSpec] = &[
    InputSpec::new("height", "Height", PortKind::Height),
    InputSpec::new("wetness", "Wetness", PortKind::Mask).optional(),
    InputSpec::new("water", "Fresh water", PortKind::Mask).optional(),
    InputSpec::new("snow", "Snow", PortKind::Mask).optional(),
    InputSpec::new("sand", "Sand", PortKind::Mask).optional(),
    InputSpec::new("dead_zone", "Dead zone", PortKind::Mask).optional(),
    InputSpec::new("masks", "Mask set", PortKind::Masks).optional(),
];

const CONTEXT: &[&str] = &["height", "wetness", "water", "snow", "sand", "dead_zone"];

// ---------------------------------------------------------------- biome presets

/// One species row of a preset: name, layer, best temperature and tolerance, best moisture and
/// tolerance, largest slope (degrees), height (m), colour (linear RGB), weight.
type Row = (
    &'static str,
    u8,
    f32,
    f32,
    f32,
    f32,
    f32,
    f32,
    [f32; 3],
    f32,
);

/// A biome preset: id, label, sea-level temperature (degrees C), rainfall offset, species.
pub struct Biome {
    pub id: &'static str,
    pub label: &'static str,
    pub temp_sea: f32,
    pub rain: f32,
    pub species: &'static [Row],
}

/// The six biome presets.
pub static BIOMES: &[Biome] = &[
    Biome {
        id: "temperate",
        label: "Temperate",
        temp_sea: 13.0,
        rain: 0.0,
        species: &[
            (
                "oak",
                0,
                11.0,
                5.0,
                0.5,
                0.3,
                32.0,
                22.0,
                [0.045, 0.10, 0.025],
                1.0,
            ),
            (
                "beech",
                0,
                8.5,
                4.0,
                0.7,
                0.25,
                38.0,
                27.0,
                [0.055, 0.13, 0.03],
                1.0,
            ),
            (
                "pine",
                0,
                4.0,
                5.0,
                0.35,
                0.35,
                45.0,
                24.0,
                [0.025, 0.065, 0.03],
                0.9,
            ),
            (
                "hazel",
                1,
                10.0,
                6.0,
                0.55,
                0.35,
                38.0,
                5.0,
                [0.07, 0.14, 0.035],
                0.6,
            ),
            (
                "heather",
                1,
                3.0,
                5.0,
                0.3,
                0.3,
                42.0,
                0.6,
                [0.14, 0.07, 0.11],
                0.8,
            ),
            (
                "fern",
                2,
                9.0,
                5.0,
                0.8,
                0.2,
                38.0,
                1.0,
                [0.06, 0.16, 0.035],
                0.7,
            ),
            (
                "grass",
                2,
                8.0,
                10.0,
                0.5,
                0.45,
                48.0,
                0.5,
                [0.13, 0.2, 0.05],
                1.0,
            ),
            (
                "moss",
                2,
                1.0,
                6.0,
                0.75,
                0.3,
                55.0,
                0.1,
                [0.09, 0.13, 0.04],
                0.6,
            ),
        ],
    },
    Biome {
        id: "boreal",
        label: "Boreal",
        temp_sea: 4.0,
        rain: 0.05,
        species: &[
            (
                "spruce",
                0,
                2.0,
                4.0,
                0.6,
                0.3,
                40.0,
                25.0,
                [0.02, 0.055, 0.03],
                1.0,
            ),
            (
                "fir",
                0,
                0.0,
                4.0,
                0.7,
                0.25,
                40.0,
                22.0,
                [0.02, 0.06, 0.035],
                0.8,
            ),
            (
                "birch",
                0,
                3.0,
                5.0,
                0.55,
                0.35,
                35.0,
                18.0,
                [0.08, 0.15, 0.04],
                0.7,
            ),
            (
                "larch",
                0,
                -2.0,
                4.0,
                0.45,
                0.3,
                42.0,
                20.0,
                [0.07, 0.11, 0.035],
                0.6,
            ),
            (
                "willow",
                1,
                1.0,
                5.0,
                0.85,
                0.2,
                25.0,
                3.0,
                [0.08, 0.13, 0.05],
                0.7,
            ),
            (
                "blueberry",
                2,
                1.0,
                5.0,
                0.55,
                0.3,
                40.0,
                0.4,
                [0.05, 0.1, 0.04],
                0.9,
            ),
            (
                "moss",
                2,
                -1.0,
                6.0,
                0.75,
                0.3,
                50.0,
                0.1,
                [0.1, 0.13, 0.05],
                0.8,
            ),
            (
                "lichen",
                2,
                -5.0,
                6.0,
                0.3,
                0.3,
                60.0,
                0.05,
                [0.3, 0.3, 0.22],
                0.7,
            ),
        ],
    },
    Biome {
        id: "tropical",
        label: "Tropical",
        temp_sea: 27.0,
        rain: 0.3,
        species: &[
            (
                "broadleaf",
                0,
                25.0,
                4.0,
                0.8,
                0.25,
                40.0,
                35.0,
                [0.03, 0.11, 0.02],
                1.0,
            ),
            (
                "palm",
                0,
                26.0,
                4.0,
                0.6,
                0.35,
                30.0,
                18.0,
                [0.06, 0.15, 0.03],
                0.6,
            ),
            (
                "cloud_forest",
                0,
                16.0,
                4.0,
                0.9,
                0.2,
                45.0,
                20.0,
                [0.03, 0.09, 0.03],
                0.8,
            ),
            (
                "bamboo",
                1,
                22.0,
                5.0,
                0.75,
                0.25,
                40.0,
                12.0,
                [0.1, 0.19, 0.04],
                0.6,
            ),
            (
                "shrub",
                1,
                22.0,
                7.0,
                0.5,
                0.35,
                45.0,
                3.0,
                [0.06, 0.13, 0.03],
                0.8,
            ),
            (
                "fern",
                2,
                20.0,
                6.0,
                0.85,
                0.2,
                45.0,
                1.5,
                [0.05, 0.16, 0.03],
                0.9,
            ),
            (
                "grass",
                2,
                24.0,
                8.0,
                0.45,
                0.35,
                45.0,
                1.0,
                [0.16, 0.2, 0.05],
                0.8,
            ),
        ],
    },
    Biome {
        id: "arid",
        label: "Arid",
        temp_sea: 24.0,
        rain: -0.3,
        species: &[
            (
                "acacia",
                0,
                24.0,
                6.0,
                0.3,
                0.2,
                25.0,
                8.0,
                [0.11, 0.13, 0.05],
                0.7,
            ),
            (
                "date_palm",
                0,
                26.0,
                5.0,
                0.7,
                0.2,
                15.0,
                15.0,
                [0.09, 0.14, 0.05],
                0.6,
            ),
            (
                "saltbush",
                1,
                22.0,
                8.0,
                0.15,
                0.15,
                30.0,
                1.2,
                [0.2, 0.22, 0.16],
                0.8,
            ),
            (
                "cactus",
                1,
                25.0,
                6.0,
                0.1,
                0.12,
                40.0,
                3.0,
                [0.1, 0.16, 0.08],
                0.5,
            ),
            (
                "scrub",
                1,
                20.0,
                9.0,
                0.2,
                0.2,
                40.0,
                1.5,
                [0.17, 0.15, 0.08],
                0.9,
            ),
            (
                "bunchgrass",
                2,
                20.0,
                10.0,
                0.25,
                0.2,
                45.0,
                0.5,
                [0.35, 0.3, 0.15],
                1.0,
            ),
        ],
    },
    Biome {
        id: "alpine",
        label: "Alpine",
        temp_sea: 8.0,
        rain: 0.1,
        species: &[
            (
                "stone_pine",
                0,
                4.0,
                3.5,
                0.45,
                0.3,
                40.0,
                15.0,
                [0.025, 0.06, 0.03],
                0.9,
            ),
            (
                "larch",
                0,
                2.0,
                3.5,
                0.5,
                0.3,
                42.0,
                18.0,
                [0.07, 0.11, 0.04],
                0.8,
            ),
            (
                "dwarf_pine",
                1,
                0.0,
                3.5,
                0.45,
                0.35,
                45.0,
                2.0,
                [0.03, 0.07, 0.03],
                0.9,
            ),
            (
                "juniper",
                1,
                1.0,
                4.0,
                0.3,
                0.3,
                45.0,
                1.0,
                [0.06, 0.09, 0.05],
                0.6,
            ),
            (
                "dwarf_willow",
                2,
                -2.0,
                3.5,
                0.65,
                0.3,
                40.0,
                0.2,
                [0.09, 0.13, 0.05],
                0.6,
            ),
            (
                "sedge",
                2,
                -1.0,
                5.0,
                0.55,
                0.35,
                50.0,
                0.3,
                [0.17, 0.2, 0.08],
                1.0,
            ),
            (
                "cushion",
                2,
                -4.0,
                3.5,
                0.4,
                0.35,
                55.0,
                0.1,
                [0.16, 0.16, 0.1],
                0.7,
            ),
            (
                "lichen",
                2,
                -7.0,
                4.0,
                0.3,
                0.35,
                65.0,
                0.05,
                [0.32, 0.31, 0.24],
                0.6,
            ),
        ],
    },
    Biome {
        id: "mediterranean",
        label: "Mediterranean",
        temp_sea: 17.0,
        rain: -0.1,
        species: &[
            (
                "holm_oak",
                0,
                15.0,
                4.0,
                0.45,
                0.3,
                35.0,
                15.0,
                [0.04, 0.08, 0.03],
                1.0,
            ),
            (
                "cypress",
                0,
                14.0,
                5.0,
                0.35,
                0.3,
                30.0,
                18.0,
                [0.025, 0.06, 0.03],
                0.5,
            ),
            (
                "aleppo_pine",
                0,
                12.0,
                5.0,
                0.3,
                0.3,
                40.0,
                16.0,
                [0.05, 0.09, 0.035],
                0.8,
            ),
            (
                "olive",
                0,
                17.0,
                4.0,
                0.3,
                0.25,
                20.0,
                7.0,
                [0.13, 0.15, 0.09],
                0.6,
            ),
            (
                "maquis",
                1,
                15.0,
                6.0,
                0.35,
                0.3,
                45.0,
                2.5,
                [0.05, 0.1, 0.035],
                1.0,
            ),
            (
                "lavender",
                1,
                15.0,
                6.0,
                0.2,
                0.2,
                40.0,
                0.6,
                [0.22, 0.2, 0.3],
                0.5,
            ),
            (
                "dry_grass",
                2,
                16.0,
                9.0,
                0.25,
                0.25,
                45.0,
                0.5,
                [0.38, 0.32, 0.15],
                1.0,
            ),
        ],
    },
];

static BIOME_OPTIONS: &[(&str, &str)] = &[
    ("temperate", "Temperate"),
    ("boreal", "Boreal"),
    ("tropical", "Tropical"),
    ("arid", "Arid"),
    ("alpine", "Alpine"),
    ("mediterranean", "Mediterranean"),
];

/// The preset with option id `id`.
pub fn biome(id: &str) -> Result<&'static Biome, NodeError> {
    BIOMES
        .iter()
        .find(|b| b.id == id)
        .ok_or_else(|| NodeError::bad_param("biome", format!("unknown biome `{id}`")))
}

impl Biome {
    /// The species of the preset.
    pub fn species(&self) -> Vec<Species> {
        self.species
            .iter()
            .map(|r| Species {
                name: r.0.to_string(),
                layer: r.1,
                temp_opt: r.2,
                temp_tol: r.3,
                moist_opt: r.4,
                moist_tol: r.5,
                slope_max: r.6,
                height: r.7,
                color: [r.8[0], r.8[1], r.8[2], 1.0],
                weight: r.9,
            })
            .collect()
    }
}

// ---------------------------------------------------------------- shared params

macro_rules! shared_params {
    () => {
        [
            number(
                "lapse",
                "Lapse rate",
                (0.0, 15.0),
                (4.0, 9.0),
                6.5,
                Unit::None,
            )
            .help("How many degrees Celsius it gets colder per kilometre of height."),
            ratio("rainfall", "Rainfall", 0.5)
                .help("How wet the climate is (0 dry, 1 very wet).")
                .mutation(0.2),
            ratio("wet_gain", "Wetness effect", 0.4)
                .help("How much wet ground (the wetness input, or flat ground) adds to moisture."),
            ratio("water_gain", "Water effect", 0.5)
                .help("How much the nearness of fresh water adds to moisture."),
            metres(
                "wet_scale",
                "Wetness scale",
                (1.0, 500.0),
                (5.0, 80.0),
                30.0,
            )
            .help("Size of the area over which flat ground counts as wet, in metres."),
            metres(
                "water_reach",
                "Water reach",
                (1.0, 2000.0),
                (10.0, 150.0),
                60.0,
            )
            .help("How far from fresh water the ground is still moist, in metres."),
            ratio("amount", "Amount", 0.85)
                .help("Overall plant density (0..1).")
                .mutation(0.2),
            ratio("shade", "Shade", 0.6)
                .help("How much taller plants thin out the plants below them (0..1)."),
            metres("spacing", "Spacing", (0.5, 500.0), (4.0, 30.0), 8.0)
                .help("Smallest distance between two plant points and crowns, in metres.")
                .mutation(0.3),
            ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Picks another random layout."),
        ]
    };
}

static COVER_PARAMS: &[ParamSpec] = &{
    let s: [ParamSpec; 10] = shared_params!();
    let head = [
        ParamSpec::new(
            "biome",
            "Biome",
            ParamKind::Enum {
                options: BIOME_OPTIONS,
                default: "temperate",
            },
        )
        .help("The set of species and the base climate."),
        number(
            "warmth",
            "Warmth",
            (-30.0, 30.0),
            (-8.0, 8.0),
            0.0,
            Unit::Celsius,
        )
        .help("Makes the biome's climate warmer or colder, in degrees Celsius."),
    ];
    [
        head[0], head[1], s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7], s[8], s[9],
    ]
};

/// Columns of the Habitat Layers table.
pub static COLUMNS: &[ParamSpec] = &[
    ParamSpec::new("name", "Name", ParamKind::Text)
        .help("Species name; its mask key is user.species.<name> (a-z 0-9 _ -)."),
    ParamSpec::new(
        "layer",
        "Layer",
        ParamKind::Int {
            min: 0,
            max: 3,
            default: 0,
        },
    )
    .help("Layer 0 is the tallest; lower layers are shaded by higher ones."),
    number(
        "temp_opt",
        "Best temperature",
        (-40.0, 50.0),
        (-5.0, 25.0),
        10.0,
        Unit::Celsius,
    )
    .help("Temperature where the species grows best."),
    number(
        "temp_tol",
        "Temperature range",
        (0.1, 50.0),
        (2.0, 12.0),
        6.0,
        Unit::Celsius,
    )
    .help("How far from the best temperature the species still grows well."),
    ratio("moist_opt", "Best moisture", 0.5).help("Moisture where the species grows best."),
    ratio("moist_tol", "Moisture range", 0.3)
        .help("How far from the best moisture the species still grows well."),
    degrees(
        "slope_max",
        "Largest slope",
        (0.0, 90.0),
        (20.0, 60.0),
        40.0,
    )
    .help("The species does not grow on steeper ground."),
    metres("height", "Height", (0.01, 150.0), (0.2, 40.0), 10.0).help("Typical plant height."),
    colour("color", "Colour", [0.05, 0.12, 0.03, 1.0]).help("Colour of the species."),
    ratio("weight", "Weight", 1.0).help("How common the species is."),
];

static HABITAT_PARAMS: &[ParamSpec] = &{
    let s: [ParamSpec; 10] = shared_params!();
    [
        ParamSpec::new(
            "species",
            "Species",
            ParamKind::Table {
                columns: COLUMNS,
                max_rows: MAX_ROWS,
            },
        )
        .help("Up to 4 layers with up to 4 species each. An empty table uses a forest with trees, shrubs and grass."),
        number(
            "temp_sea",
            "Sea-level temperature",
            (-40.0, 50.0),
            (-5.0, 30.0),
            12.0,
            Unit::Celsius,
        )
        .help("Mean temperature at sea level, in degrees Celsius."),
        s[0],
        s[1],
        s[2],
        s[3],
        s[4],
        s[5],
        ratio("dead_zone_weight", "Dead zone weight", 1.0)
            .help("How strongly the dead zone input removes plants (0..1)."),
        ratio("water_weight", "Water weight", 1.0)
            .help("How strongly standing water removes plants (0..1)."),
        ratio("sand_weight", "Sand weight", 0.8)
            .help("How strongly sand removes plants (0..1)."),
        ratio("snow_weight", "Snow weight", 1.0)
            .help("How strongly snow removes plants (0..1)."),
        s[6],
        s[7],
        s[8],
        s[9],
    ]
};

// ---------------------------------------------------------------- specs

const COST: NodeCost = NodeCost {
    ns_per_px: 600.0,
    mem_layers: 16,
};

/// Plant Cover.
pub static COVER_SPEC: NodeSpec = NodeSpec {
    help: "Covers the ground with plants of a biome. Temperature falls with height; moisture \
           comes from rain, wet ground and nearby fresh water. Each species grows where the \
           climate suits it. Makes densities, a biome map, canopy height, colour and plant \
           points. Snow, sand and water in Mask set are only passed on. Connect them to their \
           own inputs to remove plants.",
    params: COVER_PARAMS,
    inputs: INPUTS,
    outputs: &[
        OutputSpec::new("density", "Density", PortKind::Mask),
        OutputSpec::new("biome", "Biome", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("canopy_height", "Canopy height", PortKind::Scalar)
            .upsample(Upsample::SmoothFromZero),
        OutputSpec::new("color", "Colour", PortKind::Color),
        OutputSpec::new("points", "Points", PortKind::Points),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
        OutputSpec::new("species_0", "Species 1", PortKind::Mask),
        OutputSpec::new("species_1", "Species 2", PortKind::Mask),
        OutputSpec::new("species_2", "Species 3", PortKind::Mask),
        OutputSpec::new("species_3", "Species 4", PortKind::Mask),
        OutputSpec::new("species_4", "Species 5", PortKind::Mask),
        OutputSpec::new("species_5", "Species 6", PortKind::Mask),
        OutputSpec::new("species_6", "Species 7", PortKind::Mask),
        OutputSpec::new("species_7", "Species 8", PortKind::Mask),
    ],
    locality: Locality::Halo,
    // bypass passes the wetness through as the density (rule 9)
    primary: Some(("wetness", "density")),
    context_inputs: CONTEXT,
    cost: NodeCost {
        mem_layers: 2,
        ..COST
    },
    mask_maps: 31,
    ..NodeSpec::new("life.plant_cover", "Plant Cover", "life")
};

/// Habitat Layers.
pub static HABITAT_SPEC: NodeSpec = NodeSpec {
    help: "Plants in up to four layers from your own species table. Snow, sand, water and a \
           dead zone remove plants by their weights. Makes one area mask per layer, the total \
           density, plant points and species masks. Snow, sand and water in Mask set are only \
           passed on. Connect them to their own inputs to remove plants.",
    params: HABITAT_PARAMS,
    inputs: INPUTS,
    outputs: &[
        OutputSpec::new("layer_0", "Layer 1", PortKind::Mask),
        OutputSpec::new("layer_1", "Layer 2", PortKind::Mask),
        OutputSpec::new("layer_2", "Layer 3", PortKind::Mask),
        OutputSpec::new("layer_3", "Layer 4", PortKind::Mask),
        OutputSpec::new("points", "Points", PortKind::Points),
        OutputSpec::new("density", "Density", PortKind::Mask),
        OutputSpec::new("masks", "Mask set", PortKind::Masks),
    ],
    locality: Locality::Halo,
    // bypass passes the wetness through as the density (rule 9)
    primary: Some(("wetness", "density")),
    context_inputs: CONTEXT,
    cost: COST,
    ..NodeSpec::new("life.habitat_layers", "Habitat Layers", "life")
};

// ---------------------------------------------------------------- engines from params

fn climate(p: &Params, temp_sea: f32, rain: f32, sea_level: f32) -> Result<Climate, NodeError> {
    Ok(Climate {
        temp_sea,
        lapse: p.float32("lapse")?,
        rainfall: p.float32("rainfall")? + rain,
        wet_gain: p.float32("wet_gain")?,
        water_gain: p.float32("water_gain")?,
        wet_scale: p.float("wet_scale")?,
        water_reach: p.float("water_reach")?,
        sea_level,
    })
}

/// The Plant Cover engine of `p`.
pub fn cover_engine(p: &Params, world_seed: u64, sea_level: f32) -> Result<Plants, NodeError> {
    let b = biome(p.choice("biome")?)?;
    let e = Plants {
        species: b.species(),
        climate: climate(p, b.temp_sea + p.float32("warmth")?, b.rain, sea_level)?,
        weights: Weights::FULL,
        amount: p.float32("amount")?,
        shade: p.float32("shade")?,
        spacing: p.float("spacing")?,
        seed: seed_of(p, world_seed)?,
        salt: SALT_COVER,
    };
    e.check()?;
    Ok(e)
}

/// The default Habitat Layers table (used when the table is empty).
pub fn default_rows() -> Vec<Params> {
    vec![
        row(
            "tree",
            0,
            8.0,
            6.0,
            0.55,
            0.3,
            38.0,
            20.0,
            [0.03, 0.08, 0.025, 1.0],
        ),
        row(
            "shrub",
            1,
            6.0,
            7.0,
            0.45,
            0.35,
            42.0,
            2.5,
            [0.07, 0.13, 0.035, 1.0],
        ),
        row(
            "grass",
            2,
            6.0,
            10.0,
            0.45,
            0.45,
            50.0,
            0.5,
            [0.14, 0.2, 0.05, 1.0],
        ),
    ]
}

/// A Habitat Layers table row.
#[allow(clippy::too_many_arguments)]
pub fn row(
    name: &str,
    layer: i64,
    temp_opt: f64,
    temp_tol: f64,
    moist_opt: f64,
    moist_tol: f64,
    slope_max: f64,
    height: f64,
    color: [f32; 4],
) -> Params {
    Params::defaults(COLUMNS)
        .with("name", ParamValue::Text(name.into()))
        .with("layer", ParamValue::Int(layer))
        .with("temp_opt", ParamValue::Float(temp_opt))
        .with("temp_tol", ParamValue::Float(temp_tol))
        .with("moist_opt", ParamValue::Float(moist_opt))
        .with("moist_tol", ParamValue::Float(moist_tol))
        .with("slope_max", ParamValue::Float(slope_max))
        .with("height", ParamValue::Float(height))
        .with("color", ParamValue::Color(color))
}

/// The species of a Habitat Layers table (the default table when empty). Names must be valid
/// mask key segments and unique; at most 4 species per layer.
pub fn table_species(rows: &[Params]) -> Result<Vec<Species>, NodeError> {
    if rows.len() > MAX_ROWS as usize {
        return Err(NodeError::bad_param(
            "species",
            format!("{} rows (at most {MAX_ROWS})", rows.len()),
        ));
    }
    let owned;
    let rows = if rows.is_empty() {
        owned = default_rows();
        &owned[..]
    } else {
        rows
    };
    let mut out: Vec<Species> = Vec::with_capacity(rows.len());
    let mut per = [0usize; LAYERS];
    for raw in rows {
        let p = Params::normalize(COLUMNS, raw)?;
        let name = p.text("name")?.to_string();
        if name.is_empty() || name.contains('.') || !is_valid_key(&format!("user.species.{name}")) {
            return Err(NodeError::bad_param(
                "species",
                format!("`{name}` is not a species name (a-z 0-9 _ -)"),
            ));
        }
        if out.iter().any(|s| s.name == name) {
            return Err(NodeError::bad_param("species", format!("`{name}` twice")));
        }
        let layer = p.int("layer")?.clamp(0, LAYERS as i64 - 1) as u8;
        per[layer as usize] += 1;
        if per[layer as usize] > PER_LAYER {
            return Err(NodeError::bad_param(
                "species",
                format!("more than {PER_LAYER} species in layer {}", layer + 1),
            ));
        }
        out.push(Species {
            name,
            layer,
            temp_opt: p.float32("temp_opt")?,
            temp_tol: p.float32("temp_tol")?,
            moist_opt: p.float32("moist_opt")?,
            moist_tol: p.float32("moist_tol")?,
            slope_max: p.float32("slope_max")?,
            height: p.float32("height")?,
            color: p.color("color")?,
            weight: p.float32("weight")?,
        });
    }
    Ok(out)
}

/// The Habitat Layers engine of `p`.
pub fn habitat_engine(p: &Params, world_seed: u64, sea_level: f32) -> Result<Plants, NodeError> {
    let e = Plants {
        species: table_species(p.list("species")?)?,
        climate: climate(p, p.float32("temp_sea")?, 0.0, sea_level)?,
        weights: Weights {
            water: p.float32("water_weight")?,
            snow: p.float32("snow_weight")?,
            sand: p.float32("sand_weight")?,
            dead: p.float32("dead_zone_weight")?,
        },
        amount: p.float32("amount")?,
        shade: p.float32("shade")?,
        spacing: p.float("spacing")?,
        seed: seed_of(p, world_seed)?,
        salt: SALT_HABITAT,
    };
    e.check()?;
    Ok(e)
}

// ---------------------------------------------------------------- evaluation

/// Fields of the request: fine on the padded inputs, coarse on the whole world.
struct Inputs {
    fine: [Option<Field>; 6],
    coarse: [Option<Field>; 6],
}

impl Inputs {
    fn read(ctx: &EvalCtx) -> Result<Self, NodeError> {
        input(ctx, "height")?;
        let fine: [Option<Field>; 6] = std::array::from_fn(|i| ctx.field(CONTEXT[i]).cloned());
        let coarse: [Option<Field>; 6] = std::array::from_fn(|i| ctx.coarse(CONTEXT[i]).cloned());
        if coarse[0].is_none() {
            return Err(NodeError::MissingInput("height (context)".into()));
        }
        Ok(Self { fine, coarse })
    }

    fn env(set: &[Option<Field>; 6]) -> Env<'_> {
        Env {
            height: set[0].as_ref(),
            wetness: set[1].as_ref(),
            water: set[2].as_ref(),
            snow: set[3].as_ref(),
            sand: set[4].as_ref(),
            dead: set[5].as_ref(),
        }
    }
}

fn halo(e: Result<Plants, NodeError>, px: f64, input: &str) -> f64 {
    // Masks too: on the region of Height, the nodes before this one run only one time
    match (e, input) {
        (Ok(e), "height" | "water" | "masks") => e.halo_m(px),
        _ => 0.0,
    }
}

/// The mask set of a plant node: the input masks plus vegetation, trees and species keys.
fn plant_masks(
    ctx: &EvalCtx,
    e: &Plants,
    d: &Densities,
    extra: Vec<(String, Field)>,
) -> Result<MaskSet, NodeError> {
    let r = d.region;
    let mut set = masks_on(ctx, "masks", &r)?;
    let mut total = d.total();
    for v in total.data_mut() {
        *v = v.min(1.0);
    }
    merge_into(&mut set, "vegetation", total)?;
    merge_into(&mut set, "trees", d.layer(&e.species, 0))?;
    for (s, m) in e.species.iter().zip(&d.maps) {
        merge_into(&mut set, &format!("user.species.{}", s.name), m.clone())?;
    }
    for (k, f) in extra {
        merge_into(&mut set, &k, f)?;
    }
    Ok(set)
}

/// The whole-world points (or an empty set with a notice).
fn set_points(
    ctx: &mut EvalCtx,
    e: &Plants,
    inp: &Inputs,
    cancel: &Cancel,
) -> Result<(), NodeError> {
    let pts = e.world_points(ctx.world(), &Inputs::env(&inp.coarse), cancel)?;
    match pts {
        Ok(p) => {
            ctx.stat("points", p.len() as f64);
            ctx.set("points", p);
        }
        Err(msg) => {
            ctx.warn(msg);
            ctx.set("points", PointSet::default());
        }
    }
    Ok(())
}

/// The canopy height on `r`: crowns of the plants stamped with `max`, or the expected mean
/// (density x height x 0.6) when crowns are smaller than a pixel.
pub fn canopy(
    e: &Plants,
    d: &Densities,
    coarse: &Env,
    r: &Region,
    cancel: &Cancel,
) -> Result<Field, NodeError> {
    let tallest = e.species.iter().map(|s| s.height).fold(0.0f32, f32::max) * 1.3;
    let reach = e.crown_radius(tallest);
    let mut out = metres_field(*r);
    let b = MBox::around(&r.rect().grow(reach));
    if 2.0 * reach < r.px || b.cells(e.spacing) > MAX_REQUEST_CELLS {
        let w = r.w as usize;
        par::for_rows_mut(&mut out, |rows, o| {
            for (j, y) in rows.enumerate() {
                for x in 0..w {
                    let i = y as usize * w + x;
                    let mut v = 0.0;
                    for (s, m) in e.species.iter().zip(&d.maps) {
                        v += m.data()[i] * s.height * 0.6;
                    }
                    o[j * w + x] = v;
                }
            }
        });
        return Ok(out);
    }
    let hc = coarse
        .height
        .ok_or_else(|| NodeError::MissingInput("height (context)".into()))?;
    let cd = e.coarse_densities(coarse, &r.rect().grow(reach + 2.0 * e.spacing), cancel)?;
    let plants = e.plants(b, &cd, hc, cancel)?;
    let stamps: Vec<_> = plants.iter().map(|p| e.crown(p)).collect();
    let (top, _) = stamp_max(r, &stamps, cancel)?;
    for (o, t) in out.data_mut().iter_mut().zip(&top) {
        *o = t.max(0.0);
    }
    Ok(out)
}

/// The Plant Cover node.
pub struct PlantCover;

impl Node for PlantCover {
    fn spec(&self) -> &'static NodeSpec {
        &COVER_SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        halo(cover_engine(p, 0, 0.0), px, input)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let e = cover_engine(ctx.p(), ctx.world().seed, ctx.world().sea_level)?;
        let r = ctx.region();
        let cancel = Cancel::of(ctx);
        let inp = Inputs::read(ctx)?;
        let d = e.densities(&Inputs::env(&inp.fine), r, &cancel)?;
        ctx.cancelled()?;
        let mut density = d.total();
        for v in density.data_mut() {
            *v = v.min(1.0);
        }
        // biome (dominant species + 1, 0 bare) and colour
        let w = r.w as usize;
        let mut biome = Field::new(FieldKind::Scalar, r).with_unit(Unit::Count);
        let mut color = Field::new(FieldKind::Color, r);
        let cols: Vec<[f32; 4]> = e.species.iter().map(|s| s.color).collect();
        par::for_rows_mut_n(&mut [&mut biome, &mut color], |rows, o| {
            for (j, y) in rows.enumerate() {
                for x in 0..w {
                    let i = y as usize * w + x;
                    let k = j * w + x;
                    let (mut best, mut bv, mut sum) = (0usize, 0.0f32, 0.0f32);
                    let mut c = [0.0f32; 3];
                    for (s, m) in d.maps.iter().enumerate() {
                        let v = m.data()[i];
                        if v > bv {
                            best = s;
                            bv = v;
                        }
                        sum += v;
                        for ch in 0..3 {
                            c[ch] += v * cols[s][ch];
                        }
                    }
                    o[0][k] = if sum >= BARE { (best + 1) as f32 } else { 0.0 };
                    if sum > 0.0 {
                        for ch in 0..3 {
                            o[1][4 * k + ch] = c[ch] / sum;
                        }
                    }
                    o[1][4 * k + 3] = sum.min(1.0);
                }
            }
        });
        let canopy = canopy(&e, &d, &Inputs::env(&inp.coarse), &r, &cancel)?;
        ctx.cancelled()?;
        set_points(ctx, &e, &inp, &cancel)?;
        let masks = plant_masks(ctx, &e, &d, Vec::new())?;
        for (k, id) in SPECIES_OUT.iter().enumerate().take(COVER_SPECIES) {
            let f = d
                .maps
                .get(k)
                .cloned()
                .unwrap_or_else(|| Field::new(FieldKind::Mask, r));
            ctx.set(id, f);
        }
        ctx.set("density", density);
        ctx.set("biome", biome);
        ctx.set("canopy_height", canopy);
        ctx.set("color", color);
        ctx.set("masks", masks);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            // `biome` is a category index (Nearest) and `canopy_height` is stamped crowns, so
            // box filtering does not apply; tests/nodes.rs checks the density's coherence.
            coherence_rms: None,
            ..ConformanceCfg::for_locality(Locality::Halo)
        }
    }
}

const SPECIES_OUT: [&str; COVER_SPECIES] = [
    "species_0",
    "species_1",
    "species_2",
    "species_3",
    "species_4",
    "species_5",
    "species_6",
    "species_7",
];

const LAYER_OUT: [&str; LAYERS] = ["layer_0", "layer_1", "layer_2", "layer_3"];

/// The Habitat Layers node.
pub struct HabitatLayers;

impl Node for HabitatLayers {
    fn spec(&self) -> &'static NodeSpec {
        &HABITAT_SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        halo(habitat_engine(p, 0, 0.0), px, input)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let e = habitat_engine(ctx.p(), ctx.world().seed, ctx.world().sea_level)?;
        let r = ctx.region();
        let cancel = Cancel::of(ctx);
        let inp = Inputs::read(ctx)?;
        let d = e.densities(&Inputs::env(&inp.fine), r, &cancel)?;
        ctx.cancelled()?;
        let mut density = d.total();
        for v in density.data_mut() {
            *v = v.min(1.0);
        }
        set_points(ctx, &e, &inp, &cancel)?;
        let layers: Vec<Field> = (0..LAYERS as u8).map(|l| d.layer(&e.species, l)).collect();
        let extra = layers
            .iter()
            .enumerate()
            .filter(|(l, _)| e.species.iter().any(|s| s.layer as usize == *l))
            .map(|(l, f)| (format!("user.layer.{l}"), f.clone()))
            .collect();
        let masks = plant_masks(ctx, &e, &d, extra)?;
        for (id, f) in LAYER_OUT.iter().zip(layers) {
            ctx.set(id, f);
        }
        ctx.set("density", density);
        ctx.set("masks", masks);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg::for_locality(Locality::Halo)
    }
}
