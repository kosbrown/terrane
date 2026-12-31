//! Settlements (`resources.settlements`): villages and towns over the years. The simulation is in
//! [`crate::settle::model`] (package P3, docs/dev/v127/P3.md), the pictures are in
//! [`crate::settle::draw`] (package P1). Until they are filled, nobody lives on the map.

use crate::common::{
    self, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C, Empty, LOCALITY, height_input, land_input,
    mask_set, masks_input, node_seed, number, set_empty, stepped, tile_height, tile_water,
};
use crate::geology::{MineralSettings, minerals};
use crate::land;
use crate::look::LandWater;
use crate::names::{self, key, port};
use crate::resource::{ResourceSettings, resources};
use crate::settle::draw::{self, Scene, Show};
use crate::settle::model::{Ground, History, SettleSettings, simulate};
use crate::ways::{WaySettings, ways};
use std::sync::Arc;
use terrane_core::ctx::{ActionCtx, EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ActionResult, ConformanceCfg, GlobalState, InputPlan, Node, SimState};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::PathSet;
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_core::spec::{ActionNeeds, ActionSpec, InputSpec, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

// PROPOSED word: docs/dev/v127/words.md (this whole block, without Years and Seed)
static LEVELS: &[(&str, &str)] = &[
    ("farmers", "First farmers"),
    ("bronze", "Bronze"),
    ("iron", "Iron"),
];

static SHOW: &[(&str, &str)] = &[("settlements", "Settlements"), ("need", "Scarcest need")];

static PARAMS: &[ParamSpec] = &[
    stepped(
        "years",
        "Years",
        (0.0, 2000.0),
        (0.0, 2000.0),
        400.0,
        Unit::Years,
        10.0,
    )
    .help("The year of the map. Year 0 shows the first settlers."),
    ParamSpec::new(
        "first_places",
        "First places",
        ParamKind::Int {
            min: 0,
            max: 50,
            default: 0,
        },
    )
    .help("Number of places in year 0, drawn places too. 0 sets it from the size of the land."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .help("Another seed makes other choices between places that are nearly equal."),
    number("growth", "Growth", (0.0, 3.0), (0.0, 3.0), 1.0, Unit::None)
        .group("Growth")
        .help("How fast people increase. 1 is at most 1.5 percent in a year."),
    number(
        "distance",
        "Smallest distance",
        (0.0, 100_000.0),
        (0.0, 20_000.0),
        0.0,
        Unit::Metres,
    )
    .group("Growth")
    .help("No new place is nearer than this. 0 sets it from the size of the world."),
    ParamSpec::new(
        "start_level",
        "Start level",
        ParamKind::Enum {
            options: LEVELS,
            default: "farmers",
        },
    )
    .group("Level")
    .help("What people know in year 0."),
    ParamSpec::new("trade", "Trade", ParamKind::Bool { default: true })
        .group("Trade")
        .help("Places send food, wood, metals and salt to each other."),
    number(
        "outside",
        "Outside trade",
        (0.0, 1.0),
        (0.0, 1.0),
        0.3,
        Unit::Ratio,
    )
    .group("Trade")
    .help("Metals and salt that come from beyond the map. 0 brings nothing."),
    ParamSpec::new(
        "drawn_places",
        "Drawn places",
        // the founding year, the kept year and the mother of a kept place are in `attrs`; the
        // action writes them, so the inspector does not name them
        ParamKind::Paths {
            closed: None,
            per_knot: &[],
        },
    )
    .group("Places")
    .help("Draw places on the map. People settle there first. Other places come by themselves."),
    ParamSpec::new(
        "show",
        "Show",
        ParamKind::Enum {
            options: SHOW,
            default: "settlements",
        },
    )
    .group("Map")
    .help("What the Map output shows."),
];

/// Id of the action Keep places.
pub const KEEP_PLACES: &str = "keep_places";

/// Settlements.
pub static SPEC: NodeSpec = NodeSpec {
    // PROPOSED word: docs/dev/v127/words.md (help, action, all outputs but Map and Masks)
    help: "Lets villages and towns begin, grow and trade over the years. Water, food, firewood, \
           building material and land set the limit. Metals, salt and trade help them grow. \
           History here is much faster than real history.",
    tags: &["village", "town", "city", "people", "houses", "history"],
    params: PARAMS,
    actions: &[ActionSpec {
        id: KEEP_PLACES,
        label: "Keep places",
        help: "Writes all places of this year to Drawn places, also ruins. After this, a change \
               of the ground moves none of them.",
        needs: ActionNeeds {
            inputs_res: Some(1024),
            ..ActionNeeds::NOTHING
        },
    }],
    inputs: &[
        height_input(),
        masks_input(),
        InputSpec::new(port::MINERAL_PLACES, "Mineral Places", PortKind::Points).optional(),
        InputSpec::new(port::AREA, "Area", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new(port::MAP, "Map", PortKind::Color),
        OutputSpec::new(port::PLACES, "Places", PortKind::Points),
        OutputSpec::new(port::BUILDINGS, "Buildings", PortKind::Mask),
        OutputSpec::new(port::FIELDS, "Fields", PortKind::Mask),
        OutputSpec::new(port::FOREST_LEFT, "Forest Left", PortKind::Mask),
        OutputSpec::new(port::TRADE_LINKS, "Trade Links", PortKind::Path),
        OutputSpec::new(port::PEOPLE_PER_KM2, "People per km2", PortKind::Scalar),
        OutputSpec::new(port::MASKS, "Masks", PortKind::Masks),
    ],
    locality: LOCALITY,
    plain_prepare: true,
    cost: NodeCost {
        ns_per_px: 300.0, // first value, not measured
        mem_layers: 4,
    },
    ..NodeSpec::new(names::SETTLEMENTS, "Settlements", names::CATEGORY)
};

/// The result of `prepare`. The points and the lines are made once, here.
pub struct SettleState {
    pub water: LandWater,
    pub history: Arc<History>,
    pub plan: draw::Plan,
    pub places: Arc<PointSet>,
    pub links: Arc<PathSet>,
}

impl SimState for SettleState {
    fn bytes(&self) -> u64 {
        self.water.bytes() + self.history.bytes() + self.plan.bytes()
    }
}

/// The keys that Settlements passes on.
pub const PASSED_ON: &[&str] = &[key::WATER, key::FRESH_WATER, key::SALT_WATER, key::SEA];

/// The node.
pub struct Settlements;

impl Node for Settlements {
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
        let s = SettleSettings::from_params(ctx.p())?;
        let seed = node_seed(ctx, ctx.p().seed("seed")?);
        let input = land_input(ctx, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C)?;
        let cancel = || ctx.cancelled();
        let land = land::read(&input, ctx.world(), &cancel)?;
        ctx.progress(0.2);
        // the keys of Resource Map come with P3; without them the node calculates all itself
        let own = node_seed(ctx, 0);
        let m = minerals(&land, &MineralSettings::default(), None, own, &cancel)?.into();
        let w = ways(&land, &WaySettings::default(), &cancel)?.into();
        let res = resources(&land, &ResourceSettings::default(), &m, &w, &cancel)?;
        let area = ctx.field(port::AREA).map(|f| land::mask_on(f, land.region));
        let ground = Ground {
            land: &land,
            resources: &res,
            ways: &w,
            ore: &m.places,
            area: area.as_deref(),
        };
        let progress = |f: f32| ctx.progress(0.3 + 0.7 * f);
        let history = simulate(&ground, &s, seed, &cancel, &progress)?;
        let farm_slope = ResourceSettings::default().farm_slope as f32;
        Ok(GlobalState::new(SettleState {
            water: LandWater::of(&land),
            plan: draw::plan(&history, &land, farm_slope, seed, &cancel)?,
            history: Arc::new(history),
            places: Arc::default(),
            links: Arc::default(),
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        set_empty(ctx, &SPEC);
        if !ctx.level().is_final {
            return Ok(());
        }
        let r = ctx.region();
        let st = ctx
            .global::<SettleState>()
            .ok_or_else(|| NodeError::Contract("Settlements: no state".into()))?;
        let scene = Scene {
            history: &st.history,
            plan: &st.plan,
            height: tile_height(ctx)?,
            water: &tile_water(ctx, &st.water),
            world: ctx.world(),
            show: match ctx.p().choice("show")? {
                "need" => Show::Need,
                _ => Show::Settlements,
            },
            cancel: &|| ctx.cancelled(),
        };
        let map = draw::map(&scene, r)?;
        let buildings = Arc::new(draw::buildings(&scene, r)?);
        let fields = Arc::new(draw::fields(&scene, r)?);
        let forest_left = Empty::new(r).mask();
        let own = [
            (key::SETTLEMENT_BUILDINGS, buildings.clone()),
            (key::SETTLEMENT_FIELDS, fields.clone()),
            (key::SETTLEMENT_FOREST_LEFT, forest_left.clone()),
        ];
        let masks = mask_set(ctx.masks(port::MASKS), Some(PASSED_ON), own)?;
        let people = Field::new(FieldKind::Scalar, r).with_unit(Unit::Count);
        let (places, links) = (st.places.clone(), st.links.clone());
        ctx.set(port::MAP, map);
        ctx.set(port::PLACES, places);
        ctx.set(port::BUILDINGS, buildings);
        ctx.set(port::FIELDS, fields);
        ctx.set(port::FOREST_LEFT, forest_left);
        ctx.set(port::TRADE_LINKS, links);
        ctx.set(port::PEOPLE_PER_KM2, people);
        ctx.set(port::MASKS, masks);
        Ok(())
    }

    /// Keep places comes with P3; until then there is no place, so nothing changes.
    fn run_action(&self, id: &str, _ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        match id {
            KEEP_PLACES => Ok(ActionResult::ParamEdits(Vec::new())),
            _ => Err(NodeError::Contract(format!(
                "Settlements: no action `{id}`"
            ))),
        }
    }
}
