//! Mineral Deposits (`resources.mineral_deposits`): rock kinds and ore places that are invented
//! from the shape of the land. The method is in [`crate::geology`] (package P1,
//! docs/dev/v127/P1.md). Until it is filled, the node gives the plain relief and empty maps.

use crate::common::{
    self, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C, Empty, LOCALITY, height_input, land_input,
    mask_set, masks_input, node_seed, number, scalar_input, set_empty, tile_height, tile_water,
};
use crate::geology::{MineralSettings, Minerals, minerals};
use crate::land;
use crate::look::{LandWater, relief, to_color};
use crate::names::{self, key, port};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::{ConformanceCfg, GlobalState, InputPlan, Node, SimState};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec, Upsample};
use terrane_core::world::WorldInfo;

// PROPOSED word: docs/dev/v127/words.md (all help texts)
static PARAMS: &[ParamSpec] = &[
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .help("Another seed gives other rocks and other places."),
    number(
        "ore_amount",
        "Ore amount",
        (0.0, 1000.0),
        (0.1, 1000.0),
        1.0,
        Unit::None,
    )
    .ui(UiHint::LogSlider)
    .help(
        "1 is meant to be as rare as in nature. Copper and tin are based on real counts. Iron, \
         coal and salt are estimates.",
    ),
    number(
        "follow_terrain",
        "Follow terrain",
        (0.0, 1.0),
        (0.0, 1.0),
        1.0,
        Unit::Ratio,
    )
    .group("Rock")
    .help(
        "1 puts more granite, volcanic rock and old folded rock in mountains. 0 mixes the rocks \
         everywhere.",
    ),
    number(
        "patch_size",
        "Patch size",
        (0.0, 200_000.0),
        (0.0, 50_000.0),
        0.0,
        Unit::Metres,
    )
    .group("Rock")
    .help("Size of one rock area. 0 uses 11 km, the mean size on real maps."),
    number(
        "clay_amount",
        "Clay",
        (0.0, 3.0),
        (0.0, 3.0),
        1.0,
        Unit::None,
    )
    .group("Ground")
    .help("More or less clay."),
    number(
        "stone_amount",
        "Stone",
        (0.0, 3.0),
        (0.0, 3.0),
        1.0,
        Unit::None,
    )
    .group("Ground")
    .help("More or less stone."),
    number(
        "peat_amount",
        "Peat",
        (0.0, 3.0),
        (0.0, 3.0),
        1.0,
        Unit::None,
    )
    .group("Ground")
    .help("More or less peat."),
];

/// Mineral Deposits.
pub static SPEC: NodeSpec = NodeSpec {
    // PROPOSED word: docs/dev/v127/words.md (help, Snowfall, Volcanic Rock)
    help: "Makes rock kinds and ore places. Rock and ore are invented from the shape of your \
           land. They are not a map of real ore. The Deposit output of erosion nodes is \
           something else: loose sand and soil.",
    tags: &[
        "ore", "metal", "mine", "geology", "copper", "tin", "iron", "coal", "salt",
    ],
    params: PARAMS,
    inputs: &[
        height_input(),
        masks_input(),
        scalar_input(port::RAINFALL, "Rainfall"),
        scalar_input(port::SNOWFALL, "Snowfall"),
        scalar_input(port::TEMPERATURE, "Temperature"),
        InputSpec::new(port::AREA, "Area", PortKind::Mask).optional(),
        InputSpec::new(port::VOLCANIC, "Volcanic Rock", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new(port::MAP, "Map", PortKind::Color),
        OutputSpec::new(port::ROCK_KIND, "Rock Kind", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new(port::CLAY, "Clay", PortKind::Mask),
        OutputSpec::new(port::STONE, "Stone", PortKind::Mask),
        OutputSpec::new(port::PEAT, "Peat", PortKind::Mask),
        OutputSpec::new(port::COAL, "Coal", PortKind::Mask),
        OutputSpec::new(port::COPPER, "Copper", PortKind::Mask),
        OutputSpec::new(port::TIN, "Tin", PortKind::Mask),
        OutputSpec::new(port::IRON, "Iron", PortKind::Mask),
        OutputSpec::new(port::SALT, "Salt", PortKind::Mask),
        OutputSpec::new(port::PLACES, "Resource Places", PortKind::Points),
        OutputSpec::new(port::MASKS, "Masks", PortKind::Masks),
    ],
    locality: LOCALITY,
    plain_prepare: true,
    cost: NodeCost {
        ns_per_px: 200.0, // first value, not measured
        mem_layers: 4,
    },
    ..NodeSpec::new(names::MINERAL_DEPOSITS, "Mineral Deposits", names::CATEGORY)
};

/// The result of `prepare`.
pub struct MineralState {
    pub water: LandWater,
    pub minerals: Minerals,
    pub places: Arc<PointSet>,
}

impl SimState for MineralState {
    fn bytes(&self) -> u64 {
        // rock is one byte, the other maps are f32
        let m = &self.minerals;
        let maps = m.clay.len() + m.stone.len() + m.peat.len() + m.sea_salt.len();
        self.water.bytes() + m.rock.len() as u64 + 4 * maps as u64
    }
}

/// The node.
pub struct MineralDeposits;

impl Node for MineralDeposits {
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
        let s = MineralSettings::from_params(ctx.p())?;
        let seed = node_seed(ctx, ctx.p().seed("seed")?);
        let input = land_input(ctx, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C)?;
        let cancel = || ctx.cancelled();
        let land = land::read(&input, ctx.world(), &cancel)?;
        ctx.progress(0.5);
        let area = ctx.field(port::AREA).map(|f| land::mask_on(f, land.region));
        let minerals = minerals(&land, &s, area.as_deref(), seed, &cancel)?;
        Ok(GlobalState::new(MineralState {
            water: LandWater::of(&land),
            minerals,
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
            .global::<MineralState>()
            .ok_or_else(|| NodeError::Contract("Mineral Deposits: no state".into()))?;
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
            key::DEPOSIT_CLAY,
            key::DEPOSIT_STONE,
            key::DEPOSIT_PEAT,
            key::DEPOSIT_COAL,
            key::DEPOSIT_COPPER,
            key::DEPOSIT_TIN,
            key::DEPOSIT_IRON,
            key::DEPOSIT_SALT,
            key::ROCK_WELLS,
            key::ROCK_SOIL,
        ];
        let masks = mask_set(ctx.masks(port::MASKS), None, own.map(|k| (k, empty.mask())))?;
        ctx.set(port::MAP, map);
        ctx.set(port::PLACES, places);
        ctx.set(port::MASKS, masks);
        Ok(())
    }
}
