//! Resource Map (`resources.resource_map`): how well people can live at each place. The method is
//! in [`crate::resource`] (package P2, docs/dev/v127/P2.md). Until it is filled, the node gives
//! the plain relief and empty maps.

use crate::common::{
    self, Empty, LOCALITY, height_input, land_input, mask_set, masks_input, number, scalar_input,
    set_empty, tile_height, tile_water,
};
use crate::geology::{MineralSettings, minerals};
use crate::land::{self, keys::LandCode};
use crate::look::{LandWater, relief, to_color};
use crate::names::{self, key, port};
use crate::resource::{ResourceSettings, Resources, resources};
use crate::ways::{WaySettings, ways};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, InputPlan, Node, SimState};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_core::spec::framework::SIM_RES;
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Choices of Show.
pub static SHOW: &[(&str, &str)] = &[
    ("total", "Total"),
    ("water", "Water"),
    ("food", "Food"),
    ("firewood", "Firewood and Coal"),
    ("building", "Building Material"),
    ("land", "Land"),
    ("metals", "Metals and Salt"),
    // PROPOSED word: docs/dev/v127/words.md
    ("ways", "Natural Ways"),
];

static VALUES: &[(&str, &str)] = &[("reach", "Within reach"), ("place", "At the place")];

// PROPOSED word: docs/dev/v127/words.md (all help texts)
static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "show",
        "Show",
        ParamKind::Enum {
            options: SHOW,
            default: "total",
        },
    )
    .help("What the Map output shows."),
    ParamSpec::new(
        "values",
        "Values",
        ParamKind::Enum {
            options: VALUES,
            default: "reach",
        },
    )
    .help(
        "Within reach counts the ground around each place. At the place shows only the ground \
         itself.",
    ),
    number(
        "reach",
        "Reach",
        (0.0, 100_000.0),
        (0.0, 5000.0),
        0.0,
        Unit::Metres,
    )
    .help("How far people walk for food and wood. 0 sets it from the size of the world."),
    number(
        "farm_slope",
        "Farm slope",
        (1.0, 100.0),
        (5.0, 60.0),
        25.0,
        Unit::Percent,
    )
    .group("Rules")
    .help("Steeper ground has no fields."),
    number(
        "building_slope",
        "Building slope",
        (1.0, 45.0),
        (1.0, 45.0),
        15.0,
        Unit::Degrees,
    )
    .group("Rules")
    .help("Steeper ground has no houses."),
    number(
        "height_above_water",
        "Height above water",
        (0.0, 50.0),
        (0.0, 20.0),
        4.0,
        Unit::Metres,
    )
    .group("Rules")
    .help("Ground lower than this above the nearest water can flood."),
    // people for each km2
    number(
        "people_on_best_fields",
        "People on best fields",
        (1.0, 1000.0),
        (10.0, 300.0),
        90.0,
        Unit::Count,
    )
    .group("Rules")
    .help(
        "People that one square kilometer of the best fields can feed. Settlements has its own \
         values.",
    ),
    number(
        "temperature_value",
        "Temperature",
        (-30.0, 40.0),
        (-10.0, 30.0),
        12.0,
        Unit::Celsius,
    )
    .group("Climate")
    .help("Used everywhere when Temperature has no wire."),
    number(
        "rainfall_value",
        "Rainfall",
        (0.0, 4000.0),
        (0.0, 2500.0),
        800.0,
        Unit::Millimetres,
    )
    .group("Climate")
    .help("Used everywhere when Rainfall has no wire."),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: 1024,
            default: 0,
        },
    )
    .group("Simulation")
    .help(
        "Pixels across the world for the calculation. 0 is best. Other values can move the \
         places.",
    ),
];

/// Resource Map.
pub static SPEC: NodeSpec = NodeSpec {
    // PROPOSED word: docs/dev/v127/words.md (help, Snowfall, Harbours and Passes, Natural Ways)
    help: "Shows how well people can live at each place. It counts water, food, firewood, \
           building material and land. The weakest of these five sets the total. Metals, salt \
           and easy ways only add to it.",
    tags: &["fuel", "wood", "village", "resources"],
    params: PARAMS,
    inputs: &[
        height_input(),
        masks_input(),
        InputSpec::new(port::SOIL, "Soil", PortKind::Mask).optional(),
        scalar_input(port::RAINFALL, "Rainfall"),
        scalar_input(port::SNOWFALL, "Snowfall"),
        scalar_input(port::TEMPERATURE, "Temperature"),
        InputSpec::new(port::MINERAL_PLACES, "Mineral Places", PortKind::Points).optional(),
        InputSpec::new(
            port::HARBOURS_AND_PASSES,
            "Harbours and Passes",
            PortKind::Points,
        )
        .optional(),
        InputSpec::new(port::NATURAL_WAYS, "Natural Ways", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new(port::MAP, "Map", PortKind::Color),
        OutputSpec::new(port::WATER, "Water", PortKind::Mask),
        OutputSpec::new(port::FOOD, "Food", PortKind::Mask),
        OutputSpec::new(port::FIREWOOD_AND_COAL, "Firewood and Coal", PortKind::Mask),
        OutputSpec::new(port::BUILDING_MATERIAL, "Building Material", PortKind::Mask),
        OutputSpec::new(port::LAND, "Land", PortKind::Mask),
        OutputSpec::new(port::METALS_AND_SALT, "Metals and Salt", PortKind::Mask),
        OutputSpec::new(port::NATURAL_WAYS, "Natural Ways", PortKind::Mask),
        OutputSpec::new(port::TOTAL, "Total", PortKind::Mask),
        OutputSpec::new(port::PEOPLE_POSSIBLE, "People", PortKind::Scalar),
        OutputSpec::new(port::PLACES, "Resource Places", PortKind::Points),
        OutputSpec::new(port::MASKS, "Masks", PortKind::Masks),
    ],
    locality: LOCALITY,
    plain_prepare: true,
    cost: NodeCost {
        ns_per_px: 300.0, // first value, not measured
        mem_layers: 4,
    },
    ..NodeSpec::new(names::RESOURCE_MAP, "Resource Map", names::CATEGORY)
};

/// The result of `prepare`.
pub struct ResourceState {
    pub water: LandWater,
    pub resources: Resources,
    pub places: Arc<PointSet>,
}

impl SimState for ResourceState {
    fn bytes(&self) -> u64 {
        // 18 maps
        self.water.bytes() + 18 * 4 * self.resources.total.len() as u64
    }
}

/// The keys that Resource Map passes on. It leaves out the others to save memory: a map has 64 MB
/// at 4096 pixels.
pub const PASSED_ON: &[&str] = &[key::WATER, key::FRESH_WATER, key::SALT_WATER, key::SEA];

/// The node.
pub struct ResourceMap;

impl Node for ResourceMap {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, _p: &Params, px: f64, input: &str) -> f64 {
        common::halo_m(px, input)
    }

    fn input_regions(&self, _p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
        common::tile_inputs(out, true)
    }

    fn conformance(&self) -> ConformanceCfg {
        common::conformance()
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let s = ResourceSettings::from_params(ctx.p())?;
        let (rain, temp) = (
            ctx.p().float("rainfall_value")?,
            ctx.p().float("temperature_value")?,
        );
        let input = land_input(ctx, rain, temp)?;
        let cancel = || ctx.cancelled();
        let land = land::read(&input, ctx.world(), &cancel)?;
        ctx.progress(0.3);
        // the rule of the sources (keys, wires, own calculation) comes with P2
        let seed = common::node_seed(ctx, 0);
        let m = minerals(&land, &MineralSettings::default(), None, seed, &cancel)?.into();
        let w = ways(&land, &WaySettings::default(), &cancel)?.into();
        let resources = resources(&land, &s, &m, &w, &cancel)?;
        Ok(GlobalState::new(ResourceState {
            water: LandWater::of(&land),
            resources,
            places: Arc::default(),
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        set_empty(ctx, &SPEC);
        if !ctx.level().is_final {
            return Ok(());
        }
        let r = ctx.region();
        let st = ctx
            .global::<ResourceState>()
            .ok_or_else(|| NodeError::Contract("Resource Map: no state".into()))?;
        let picture = relief(
            tile_height(ctx)?,
            &tile_water(ctx, &st.water),
            r,
            ctx.world(),
        );
        let map = to_color(r, &picture)?;
        let places = st.places.clone();
        let empty = Empty::new(r);
        let own = [
            key::RESOURCE_WATER,
            key::RESOURCE_FOOD,
            key::RESOURCE_FIREWOOD_AND_COAL,
            key::RESOURCE_BUILDING_MATERIAL,
            key::RESOURCE_LAND,
            key::RESOURCE_METALS_AND_SALT,
            key::RESOURCE_NATURAL_WAYS,
            key::RESOURCE_TOTAL,
            key::WAY_HARBOURS,
            key::WAY_PASSES,
            key::WAY_BOAT_RIVERS,
        ];
        let own = own.into_iter().chain(LandCode::ALL.map(LandCode::key));
        let masks = mask_set(
            ctx.masks(port::MASKS),
            Some(PASSED_ON),
            own.map(|k| (k, empty.mask())),
        )?;
        let people = Field::new(FieldKind::Scalar, r).with_unit(Unit::Count);
        ctx.set(port::MAP, map);
        ctx.set(port::PEOPLE_POSSIBLE, people);
        ctx.set(port::PLACES, places);
        ctx.set(port::MASKS, masks);
        Ok(())
    }
}
