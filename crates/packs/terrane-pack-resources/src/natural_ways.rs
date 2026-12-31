//! Natural Ways (`resources.natural_ways`): where the land lets people and boats pass easily. The
//! method is in [`crate::ways`] (package P4, docs/dev/v127/P4.md).

use crate::common::{
    self, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C, LOCALITY, height_input, land_input, mask_set,
    masks_input, needs_climate, number, scalar_input, set_empty, tile_height, tile_water,
};
use crate::land::{self, Land};
use crate::look::{
    Disc, GROUND, LandWater, Rgb, WaterView, draw_discs, mix, relief, rgb, to_color,
};
use crate::names::{self, class, color, key, notice, port};
use crate::ways::lines::{self, EASY_GROUND, WayLine};
use crate::ways::{WayPlace, WaySettings, Ways, ways};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, InputPlan, Node, SimState};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::params::{ParamSpec, Params, UiHint};
use terrane_core::points::{Point, PointSet};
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
        OutputSpec::new(port::MAP, "Map", PortKind::Color),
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

/// Outputs and the mask keys with the same map, in the order of [`WaysState::maps`].
const MAPS: [(&str, &str); 5] = [
    (port::WAYS, key::WAY_VALUE),
    (port::EASY_WALKING, key::WAY_EASY_WALKING),
    (port::HARBOURS, key::WAY_HARBOURS),
    (port::PASSES, key::WAY_PASSES),
    (port::BOAT_RIVERS, key::WAY_BOAT_RIVERS),
];
/// Statistic: the largest flow of a stream in m3 per second.
const LARGEST_RIVER: &str = "largest_river";

/// The result of `prepare`: maps on the grid S.
struct WaysState {
    water: LandWater,
    lines: Vec<WayLine>,
    discs: Vec<Disc>,
    maps: [Arc<Field>; 5],
    places: Arc<PointSet>,
    largest_river: f64,
    notice: Option<&'static str>,
}

impl SimState for WaysState {
    fn bytes(&self) -> u64 {
        self.maps.iter().map(|f| f.bytes()).sum::<u64>()
            + self.water.bytes()
            + 64 * self.places.len() as u64
            + size_of_val(self.lines.as_slice()) as u64
            + size_of_val(self.discs.as_slice()) as u64
    }
}

/// The first notice that fits.
fn notice_of(land: &Land, ways: &Ways) -> Option<&'static str> {
    if ways.value.iter().all(|v| *v == 0.0) {
        Some(notice::N4_NO_BOAT_RIVER)
    } else if !land.given.water {
        Some(notice::N3_WATER)
    } else if !land.given.rain && needs_climate(&land.world) {
        Some(notice::N1_RAIN)
    } else {
        None
    }
}

fn points(land: &Land, places: &[WayPlace]) -> PointSet {
    places
        .iter()
        .map(|p| Point {
            pos: [p.pos.x, p.pos.y],
            z: land.cell_of(p.pos).map_or(0.0, |i| land.h[i]),
            scale: p.score,
            yaw: 0.0,
            class: p.class,
            color: color::point(p.class),
        })
        .collect()
}

/// The places as discs with a fixed size on the ground: about 9 pixels wide at 1024. Passes are
/// few, so they lie on top.
fn discs(land: &Land, places: &[WayPlace]) -> Vec<Disc> {
    let pixel = land.world.rect.size().x / 1024.0;
    let mut out: Vec<(bool, Disc)> = places
        .iter()
        .map(|p| {
            let disc = Disc {
                pos: p.pos,
                color: rgb(color::of_class(p.class)),
                radius: 4.5 * pixel,
            };
            (p.class == class::PASS, disc)
        })
        .collect();
    out.sort_by_key(|d| d.0);
    out.into_iter().map(|d| d.1).collect()
}

/// Lays `easy` in its color on the ground; the relief stays visible in it.
/// Water keeps its color.
fn tint(picture: &mut [Rgb], easy: &[f32], water: &WaterView, r: Region) {
    let (ground, hue) = (rgb(GROUND), rgb(EASY_GROUND));
    for (i, (p, v)) in picture.iter_mut().zip(easy).enumerate() {
        let dry = 1.0 - water.at(i as u32 % r.w, i as u32 / r.w).share();
        let shaded = [0, 1, 2].map(|c| hue[c] * p[c] / ground[c]);
        *p = mix(*p, shaded, v.clamp(0.0, 1.0) * dry);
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
        common::tile_inputs(out, true)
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
        ctx.progress(0.95);
        let notice = notice_of(&land, &ways);
        let field = |v: &[f32]| land::field(FieldKind::Mask, land.region, v).map(Arc::new);
        Ok(GlobalState::new(WaysState {
            water: LandWater::of(&land),
            lines: ways.lines,
            discs: discs(&land, &ways.places),
            maps: [
                field(&ways.value)?,
                field(&ways.easy)?,
                field(&ways.harbour)?,
                field(&ways.pass)?,
                field(&ways.boat)?,
            ],
            places: Arc::new(points(&land, &ways.places)),
            largest_river: ways.largest_river,
            notice,
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        if !ctx.level().is_final {
            set_empty(ctx, &SPEC);
            return Ok(());
        }
        let r = ctx.region();
        let state = ctx.global_state();
        let st = state
            .as_ref()
            .and_then(|s| s.get::<WaysState>())
            .ok_or_else(|| NodeError::Contract("Natural Ways: no state".into()))?;
        let mut maps = Vec::with_capacity(MAPS.len());
        for f in &st.maps {
            ctx.cancelled()?;
            maps.push(match f.region == r {
                true => f.clone(),
                false => Arc::new(resample(f, r, Filter::Bilinear)),
            });
        }
        let water = tile_water(ctx, &st.water);
        let mut picture = relief(tile_height(ctx)?, &water, r, ctx.world());
        ctx.cancelled()?;
        tint(&mut picture, maps[1].data(), &water, r);
        let side = ctx.world().rect.size().max_element();
        lines::draw(&mut picture, r, &st.lines, &water, side);
        ctx.cancelled()?;
        draw_discs(&mut picture, r, &st.discs);
        let map = to_color(r, &picture)?;
        let own = MAPS.iter().zip(&maps).map(|((_, k), f)| (*k, f.clone()));
        let masks = mask_set(ctx.masks(port::MASKS), None, own)?;
        ctx.set(port::MAP, map);
        for ((id, _), f) in MAPS.iter().zip(maps) {
            ctx.set(id, f);
        }
        ctx.set(port::PLACES, st.places.clone());
        ctx.set(port::MASKS, masks);
        ctx.stat(LARGEST_RIVER, st.largest_river);
        if let Some(n) = st.notice {
            ctx.warn(n.into());
        }
        Ok(())
    }
}
