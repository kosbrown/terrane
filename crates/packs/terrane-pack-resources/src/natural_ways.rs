//! Natural Ways (`resources.natural_ways`): where the land lets people and boats pass easily. The
//! method is in [`crate::ways`] (package P4, docs/dev/v127/P4.md). Until it is filled, the node
//! gives empty maps.

use crate::common::{
    self, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C, Empty, LOCALITY, height_input, land_input,
    mask_set, masks_input, number, scalar_input, set_empty,
};
use crate::land;
use crate::names::{self, key, port};
use crate::ways::{WaySettings, Ways, ways};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::{ConformanceCfg, GlobalState, InputPlan, Node, SimState};
use terrane_core::params::{ParamSpec, Params, UiHint};
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

// PROPOSED word: docs/dev/v127/words.md (all help texts)
static PARAMS: &[ParamSpec] = &[
    number(
        "harbours_amount",
        "Harbours",
        (0.0, 3.0),
        (0.0, 3.0),
        1.0,
        Unit::None,
    )
    .help("More or fewer natural harbours. 0 gives none."),
    number(
        "passes_amount",
        "Passes",
        (0.0, 3.0),
        (0.0, 3.0),
        1.0,
        Unit::None,
    )
    .help("More or fewer passes. 0 gives none."),
    // m3 per second
    number(
        "boat_river",
        "Boat river",
        (0.1, 1000.0),
        (0.1, 1000.0),
        3.0,
        Unit::None,
    )
    .ui(UiHint::LogSlider)
    .help("Smaller rivers carry no boats."),
];

/// Natural Ways.
pub static SPEC: NodeSpec = NodeSpec {
    // PROPOSED word: docs/dev/v127/words.md (help, Natural Ways, Snowfall, Temperature, Easy
    // Walking)
    help: "Finds where the land lets people and boats pass easily: easy ground, passes, calm \
           harbours and rivers for boats. It makes no roads. Road Network makes roads after the \
           settlements.",
    tags: &["trade", "harbour", "port", "pass", "boat", "travel"],
    params: PARAMS,
    inputs: &[
        height_input(),
        masks_input(),
        scalar_input(port::RAINFALL, "Rainfall"),
        scalar_input(port::SNOWFALL, "Snowfall"),
        scalar_input(port::TEMPERATURE, "Temperature"),
        InputSpec::new(port::EXPOSURE, "Exposure", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new(port::WAYS, "Natural Ways", PortKind::Mask),
        OutputSpec::new(port::EASY_WALKING, "Easy Walking", PortKind::Mask),
        OutputSpec::new(port::HARBOURS, "Harbours", PortKind::Mask),
        OutputSpec::new(port::PASSES, "Passes", PortKind::Mask),
        OutputSpec::new(port::BOAT_RIVERS, "Boat Rivers", PortKind::Mask),
        OutputSpec::new(port::PLACES, "Resource Places", PortKind::Points),
        OutputSpec::new(port::MASKS, "Masks", PortKind::Masks),
    ],
    locality: LOCALITY,
    plain_prepare: true,
    cost: NodeCost {
        ns_per_px: 200.0, // first value, not measured
        mem_layers: 1,
    },
    ..NodeSpec::new(names::NATURAL_WAYS, "Natural Ways", names::CATEGORY)
};

/// The result of `prepare`.
pub struct WaysState {
    pub ways: Ways,
    pub places: Arc<PointSet>,
}

impl SimState for WaysState {
    fn bytes(&self) -> u64 {
        5 * 4 * self.ways.value.len() as u64
    }
}

/// The node.
pub struct NaturalWays;

impl Node for NaturalWays {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, _p: &Params, px: f64, input: &str) -> f64 {
        common::halo_m(px, input)
    }

    fn input_regions(&self, _p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
        common::tile_inputs(out, false)
    }

    fn conformance(&self) -> ConformanceCfg {
        common::conformance()
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let s = WaySettings::from_params(ctx.p())?;
        let input = land_input(ctx, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C)?;
        let cancel = || ctx.cancelled();
        let land = land::read(&input, ctx.world(), &cancel)?;
        ctx.progress(0.5);
        let ways = ways(&land, &s, &cancel)?;
        Ok(GlobalState::new(WaysState {
            ways,
            places: Arc::default(),
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        set_empty(ctx, &SPEC);
        if !ctx.level().is_final {
            return Ok(());
        }
        let places = ctx
            .global::<WaysState>()
            .ok_or_else(|| NodeError::Contract("Natural Ways: no state".into()))?
            .places
            .clone();
        let empty = Empty::new(ctx.region());
        let own = [
            key::WAY_VALUE,
            key::WAY_EASY_WALKING,
            key::WAY_HARBOURS,
            key::WAY_PASSES,
            key::WAY_BOAT_RIVERS,
        ];
        let masks = mask_set(ctx.masks(port::MASKS), None, own.map(|k| (k, empty.mask())))?;
        ctx.set(port::PLACES, places);
        ctx.set(port::MASKS, masks);
        Ok(())
    }
}
