//! Resource Map (`resources.resource_map`): how well people can live at each place. The method is
//! in [`crate::resource`]; this file has the settings, the notices, the picture and the outputs.
//!
//! The picture lays the color of the shown value on the relief: light is little, dark is much.
//! The keys `user.resource.*` always hold the values within reach, also with Values = At the
//! place. An output and its key share one `Arc` when they are equal.

use crate::common::{
    self, LOCALITY, height_input, land_input, mask_set, masks_input, number, scalar_input,
    set_empty, tile_height, tile_water,
};
use crate::land::{self, Land, keys::LandCode};
use crate::look::{LandWater, Rgb, Water, mix, relief, rgb, to_color};
use crate::names::{self, class, color, key, notice, port};
use crate::resource::places::{join, spring_points};
use crate::resource::sources::{Sources, Wires};
use crate::resource::{ResourceSettings, Resources, resources};
use glam::DVec2;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, InputPlan, Node, SimState};
use terrane_core::ops::resample::{Filter, resample};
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
        ns_per_px: 520.0, // mountains at 1024 with one thread, release build
        mem_layers: 4,
    },
    ..NodeSpec::new(names::RESOURCE_MAP, "Resource Map", names::CATEGORY)
};

/// The color of each choice of Show, in the order of [`SHOW`].
pub const HUES: [[u8; 3]; 8] = [
    color::TOTAL,
    color::WATER,
    color::FOOD,
    color::FIREWOOD,
    color::BUILDING,
    color::LAND,
    color::METALS,
    color::WAYS,
];

/// A small disc on the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Disc {
    pos: DVec2,
    color: Rgb,
    /// m.
    radius: f64,
}

/// The result of `prepare`: maps on S.
pub struct ResourceState {
    water: LandWater,
    /// The mask outputs with their ports.
    outputs: Vec<(&'static str, Arc<Field>)>,
    people: Arc<Field>,
    /// The maps of the Masks output. Equal ones share the `Arc` of `outputs`.
    keys: Vec<(&'static str, Arc<Field>)>,
    /// The shown value and its color.
    shown: Arc<Field>,
    hue: Rgb,
    discs: Vec<Disc>,
    places: Arc<PointSet>,
}

impl SimState for ResourceState {
    fn bytes(&self) -> u64 {
        let maps = self.outputs.iter().chain(&self.keys).map(|(_, f)| f);
        let mut seen: Vec<*const Field> = Vec::new();
        let mut sum = self.water.bytes() + self.people.bytes();
        for f in maps {
            if !seen.contains(&Arc::as_ptr(f)) {
                seen.push(Arc::as_ptr(f));
                sum += f.bytes();
            }
        }
        sum + (self.places.len() * 40 + self.discs.len() * size_of::<Disc>()) as u64
    }
}

/// The keys that Resource Map passes on. It leaves out the others to save memory: a map has 64 MB
/// at 4096 pixels.
pub const PASSED_ON: &[&str] = &[key::WATER, key::FRESH_WATER, key::SALT_WATER, key::SEA];

/// The first notice that fits: water, rock, rain, trees.
fn first_notice(land: &Land, ore_without_rock: bool) -> Option<&'static str> {
    let given = land.given;
    if !given.water {
        Some(notice::N3_WATER)
    } else if ore_without_rock {
        Some(notice::N19_ROCK_AND_ORE)
    } else if !given.rain && common::needs_climate(&land.world) {
        Some(notice::N1_RAIN)
    } else if !given.trees {
        Some(notice::N2_TREES)
    } else {
        None
    }
}

fn state(
    land: &Land,
    show: usize,
    at_place: bool,
    res: Resources,
    sources: Sources,
) -> Result<ResourceState, NodeError> {
    let r = land.region;
    let map = |v: &[f32]| land::field(FieldKind::Mask, r, v).map(Arc::new);
    let code = |c: LandCode, v: &[f32]| {
        let v: Vec<f32> = v.iter().map(|v| c.encode(*v)).collect();
        land::field(FieldKind::Mask, r, &v).map(|f| (c.key(), Arc::new(f)))
    };
    let within = [
        (key::RESOURCE_TOTAL, port::TOTAL, map(&res.total)?),
        (key::RESOURCE_WATER, port::WATER, map(&res.water)?),
        (key::RESOURCE_FOOD, port::FOOD, map(&res.food)?),
        (
            key::RESOURCE_FIREWOOD_AND_COAL,
            port::FIREWOOD_AND_COAL,
            map(&res.firewood)?,
        ),
        (
            key::RESOURCE_BUILDING_MATERIAL,
            port::BUILDING_MATERIAL,
            map(&res.building)?,
        ),
        (key::RESOURCE_LAND, port::LAND, map(&res.land_value)?),
        (
            key::RESOURCE_METALS_AND_SALT,
            port::METALS_AND_SALT,
            map(&res.metals)?,
        ),
        (
            key::RESOURCE_NATURAL_WAYS,
            port::NATURAL_WAYS,
            map(&res.ways)?,
        ),
    ];
    let mut outputs: Vec<(&'static str, Arc<Field>)> =
        within.iter().map(|(_, p, f)| (*p, f.clone())).collect();
    if let (true, Some(p)) = (at_place, &res.place) {
        for (port, v) in [
            (port::TOTAL, &p.total),
            (port::FOOD, &p.food),
            (port::FIREWOOD_AND_COAL, &p.firewood),
            (port::BUILDING_MATERIAL, &p.building),
            (port::LAND, &p.land_value),
        ] {
            if let Some(o) = outputs.iter_mut().find(|o| o.0 == port) {
                o.1 = map(v)?;
            }
        }
    }
    let mut keys: Vec<(&'static str, Arc<Field>)> =
        within.into_iter().map(|(k, _, f)| (k, f)).collect();
    keys.extend([
        code(LandCode::Fields, &res.fields)?,
        code(LandCode::Wild, &res.wild)?,
        code(LandCode::Fish, &res.fish)?,
        code(LandCode::Wood, &res.wood)?,
        code(LandCode::BuildingGround, &res.building_ground)?,
        code(LandCode::WoodReach, &res.wood_reach)?,
        code(LandCode::DrinkingPeople, &res.drink)?,
        code(LandCode::Peat, &res.peat)?,
        code(LandCode::Cold, &res.cold)?,
        (key::WAY_HARBOURS, map(&sources.ways.harbour)?),
        (key::WAY_PASSES, map(&sources.ways.pass)?),
        (key::WAY_BOAT_RIVERS, map(&sources.ways.boat)?),
    ]);
    let springs = spring_points(&res.springs, land);
    // a disc has a fixed size on the ground: about 5 pixels at 1024
    let pixel = land.world.rect.size().x / 1024.0;
    let disc = |s: &PointSet, i: usize, pixels: f64| Disc {
        pos: DVec2::from_array(s.pos[i]),
        color: rgb(color::of_class(s.class[i])),
        radius: pixels * pixel,
    };
    let ore = &sources.places;
    let discs = match SHOW[show].0 {
        "metals" => (0..ore.len())
            .filter(|&i| class::is_ore(ore.class[i]))
            .map(|i| disc(ore, i, if ore.scale[i] > 0.65 { 7.0 } else { 5.0 }))
            .collect(),
        "water" => (0..springs.len()).map(|i| disc(&springs, i, 3.5)).collect(),
        _ => Vec::new(),
    };
    Ok(ResourceState {
        water: LandWater::of(land),
        shown: outputs[show].1.clone(),
        hue: rgb(HUES[show]),
        people: Arc::new(land::field(FieldKind::Scalar, r, &res.people)?.with_unit(Unit::Count)),
        places: Arc::new(join(&[&springs, &sources.places])),
        outputs,
        keys,
        discs,
    })
}

/// A map of S on the request `r`: the same `Arc` on the same grid, else smooth between the cells.
fn on_request(f: &Arc<Field>, r: Region) -> Arc<Field> {
    if f.region == r {
        return f.clone();
    }
    // only the cells that the request needs
    let s = f.region;
    let lo = ((r.origin - s.origin) / s.px).floor() - 2.0;
    let hi = ((r.rect().max - s.origin) / s.px).ceil() + 2.0;
    let last = DVec2::new(f64::from(s.w), f64::from(s.h));
    let lo = lo.clamp(DVec2::ZERO, last - 1.0);
    let hi = hi.clamp(lo + 1.0, last);
    let [x, y] = s.world_px();
    let part = Region::on_grid(
        s.px,
        x + lo.x as i64,
        y + lo.y as i64,
        (hi.x - lo.x) as u32,
        (hi.y - lo.y) as u32,
    );
    let filter = if r.px > s.px * 1.000_001 {
        Filter::Area
    } else {
        Filter::Bilinear
    };
    Arc::new(match f.crop(&part) {
        Ok(cut) => resample(&cut, r, filter),
        Err(_) => resample(f, r, filter),
    })
}

/// Lays `value` in the color `hue` on the picture. Water keeps its color.
fn tint(picture: &mut [Rgb], value: &[f32], hue: Rgb, water: impl Fn(usize) -> Water) {
    const WHITE: Rgb = [1.0; 3];
    let light = mix(WHITE, hue, 0.35);
    for (i, (p, v)) in picture.iter_mut().zip(value).enumerate() {
        let v = v.clamp(0.0, 1.0);
        let dry = match water(i) {
            Water::None => 1.0,
            Water::Stream(share) => 1.0 - share,
            Water::Sea | Water::Lake | Water::SaltLake => 0.0,
        };
        *p = mix(*p, mix(light, hue, v), (2.2 * v).min(0.88) * dry);
    }
}

/// Draws the discs with a light edge.
fn draw_discs(picture: &mut [Rgb], r: Region, discs: &[Disc]) {
    const EDGE: Rgb = [0.98, 0.98, 0.96];
    let w = i64::from(r.w);
    for d in discs {
        let edge = d.radius * 1.3;
        let lo = ((d.pos - edge - r.origin) / r.px).floor() - 1.0;
        let hi = ((d.pos + edge - r.origin) / r.px).ceil() + 1.0;
        let (x0, x1) = ((lo.x as i64).max(0), (hi.x as i64).min(w - 1));
        let (y0, y1) = ((lo.y as i64).max(0), (hi.y as i64).min(i64::from(r.h) - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let far = r.pixel_center(x, y).distance(d.pos);
                let inside = |radius: f64| ((radius - far) / r.px + 0.5).clamp(0.0, 1.0) as f32;
                let p = &mut picture[(y * w + x) as usize];
                *p = mix(*p, EDGE, inside(edge));
                *p = mix(*p, d.color, inside(d.radius));
            }
        }
    }
}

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
        let show = ctx.p().choice("show")?;
        let show = SHOW.iter().position(|o| o.0 == show).unwrap_or(0);
        let (rain, temp) = (
            ctx.p().float("rainfall_value")?,
            ctx.p().float("temperature_value")?,
        );
        let cancel = || ctx.cancelled();
        let land = land::read(&land_input(ctx, rain, temp)?, ctx.world(), &cancel)?;
        ctx.progress(0.3);
        let wires = Wires {
            masks: ctx.masks(port::MASKS),
            mineral_places: ctx.points(port::MINERAL_PLACES),
            harbours_and_passes: ctx.points(port::HARBOURS_AND_PASSES),
            natural_ways: ctx.field(port::NATURAL_WAYS),
        };
        let sources = Sources::read(&land, &wires, common::node_seed(ctx, 0), &cancel)?;
        ctx.progress(0.5);
        let res = resources(&land, &s, &sources.minerals, &sources.ways, &cancel)?;
        ctx.progress(0.95);
        let notice = first_notice(&land, sources.ore_without_rock);
        let state = state(&land, show, s.at_place, res, sources)?;
        if let Some(n) = notice {
            ctx.warn(n.into());
        }
        Ok(GlobalState::new(state))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        if !ctx.level().is_final {
            set_empty(ctx, &SPEC);
            return Ok(());
        }
        let r = ctx.region();
        let st = ctx
            .global::<ResourceState>()
            .ok_or_else(|| NodeError::Contract("Resource Map: no state".into()))?;
        let water = tile_water(ctx, &st.water);
        let mut picture = relief(tile_height(ctx)?, &water, r, ctx.world());
        ctx.cancelled()?;
        // a map that is an output and a key is brought to the request once
        let mut done: Vec<(*const Field, Arc<Field>)> = Vec::new();
        let mut bring = |f: &Arc<Field>| {
            let id = Arc::as_ptr(f);
            if let Some((_, f)) = done.iter().find(|d| d.0 == id) {
                return Ok(f.clone());
            }
            ctx.cancelled()?;
            let out = on_request(f, r);
            done.push((id, out.clone()));
            Ok::<_, NodeError>(out)
        };
        let shown = bring(&st.shown)?;
        let mut maps = Vec::with_capacity(st.outputs.len());
        for (port, f) in &st.outputs {
            maps.push((*port, bring(f)?));
        }
        let mut own = Vec::with_capacity(st.keys.len());
        for (k, f) in &st.keys {
            own.push((*k, bring(f)?));
        }
        let people = bring(&st.people)?;
        tint(&mut picture, shown.data(), st.hue, |i| {
            water.at(i as u32 % r.w, i as u32 / r.w)
        });
        draw_discs(&mut picture, r, &st.discs);
        let map = to_color(r, &picture)?;
        let masks = mask_set(ctx.masks(port::MASKS), Some(PASSED_ON), own)?;
        let places = st.places.clone();
        for (port, f) in maps {
            ctx.set(port, f);
        }
        ctx.set(port::MAP, map);
        ctx.set(port::PEOPLE_POSSIBLE, people);
        ctx.set(port::PLACES, places);
        ctx.set(port::MASKS, masks);
        Ok(())
    }
}
