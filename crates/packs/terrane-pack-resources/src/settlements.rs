//! Settlements (`resources.settlements`): villages and towns over the years. The simulation is in
//! [`crate::settle::model`] (package P3, docs/dev/v127/P3.md), the pictures are in
//! [`crate::settle::draw`] (package P1).

use crate::common::{
    self, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C, LOCALITY, Wires, height_input, land_input,
    mask_set, masks_input, node_seed, number, set_empty, stepped, tile_height, tile_water,
};
use crate::geology::{MineralSettings, OrePlace, minerals};
use crate::land::{self, Cancel, Land};
use crate::look::{LandWater, Water, WaterView};
use crate::names::{self, class, color, column, key, notice, port};
use crate::resource::{ResourceSettings, Resources, WayView, resources};
use crate::settle::draw::{self, Scene, Show};
use crate::settle::ground;
use crate::settle::model::{
    Ground, History, LEVEL_FIRST_FARMERS, LEVEL_GATHERERS, LEVEL_MACHINES, NEED_NONE, Place,
    SettleSettings, simulate,
};
use crate::settle::numbers as n;
use crate::settle::own::{self, OwnPlace};
use crate::ways::{WaySettings, ways};
use std::sync::Arc;
use terrane_core::ctx::{ActionCtx, EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{
    ActionResult, ConformanceCfg, GlobalState, InputPlan, Node, ParamEdit, SimState,
};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::points::{NOT_KNOWN, Point, PointSet};
use terrane_core::region::Region;
use terrane_core::spec::{ActionNeeds, ActionSpec, InputSpec, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

// Words: docs/dev/v127/approve.md (this whole block, without Years and Seed)
static LEVELS: &[(&str, &str)] = &[
    // PROPOSED word: docs/dev/v127/words.md
    ("gatherers", "Gatherers"),
    ("farmers", "First farmers"),
    ("bronze", "Bronze"),
    ("iron", "Iron"),
    // PROPOSED word: docs/dev/v127/words.md
    ("machines", "Early machines"),
];

static SHOW: &[(&str, &str)] = &[("settlements", "Settlements"), ("need", "Scarcest need")];

// Words: docs/dev/v127/approve.md
static COME_FROM: &[(&str, &str)] = &[("history", "History"), ("mine", "My places only")];

// Words: docs/dev/v127/approve.md
static DRAW_AS: &[(&str, &str)] = &[("houses", "Houses and fields"), ("dots", "Dots")];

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
    .help("Number of places in year 0, My places too. 0 sets it from the size of the land."),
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
    // PROPOSED word: docs/dev/v127/words.md
    .help("What people know in year 0. Gatherers have no fields for 150 years. Machines need coal."),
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
        "come_from",
        "Places come from",
        ParamKind::Enum {
            options: COME_FROM,
            default: "history",
        },
    )
    .group("Places")
    .help("With My places only, no place begins by itself."),
    ParamSpec::new(
        own::MY_PLACES,
        "My places",
        ParamKind::Table {
            columns: own::COLUMNS,
            max_rows: own::MAX_ROWS,
        },
    )
    .group("Places")
    .help("Places that you put on the map. You can set their number of people."),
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
    ParamSpec::new(
        "draw_as",
        "Draw as",
        ParamKind::Enum {
            options: DRAW_AS,
            default: "houses",
        },
    )
    .group("Map")
    .help("Dots show one round mark for each place, without houses and fields. The other outputs stay the same."),
    ParamSpec::new(DRAW_TOWNS, "Draw towns", ParamKind::Bool { default: true })
        .group("Map")
        // PROPOSED word: docs/dev/v127/words.md
        .help("Off: Map shows the land and the fields without places. Put Town Layer over it in Color Layers."),
];

/// Id of the setting Draw towns.
pub const DRAW_TOWNS: &str = "draw_towns";

/// Id of the action Keep places.
pub const KEEP_PLACES: &str = "keep_places";

/// Settlements.
pub static SPEC: NodeSpec = NodeSpec {
    // Words: docs/dev/v127/approve.md (help, action, all outputs but Map and Masks)
    help: "Lets villages and towns begin, grow and trade over the years. Water, food, firewood, \
           building material and land set the limit. Metals, salt and trade help them grow. \
           History here is much faster than real history.",
    tags: &["village", "town", "city", "people", "houses", "history"],
    params: PARAMS,
    actions: &[ActionSpec {
        id: KEEP_PLACES,
        label: "Keep places",
        help: "Writes all places of this year to My places, also ruins. After this, a change of \
               the ground moves none of them.",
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
        OutputSpec::new(port::MASKS, "Mask set", PortKind::Masks),
        OutputSpec::new(port::TOWN_LAYER, "Town Layer", PortKind::Color),
    ],
    locality: LOCALITY,
    plain_prepare: true,
    cost: NodeCost {
        ns_per_px: 300.0, // first value, not measured
        mem_layers: 1,
    },
    mask_maps: 16,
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

    /// Settings of the picture: they do not start the history again.
    fn eval_only_params(&self) -> &'static [&'static str] {
        &["show", "draw_as", DRAW_TOWNS]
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
        let Run {
            settings: s,
            seed,
            read,
            history,
        } = Run::of(ctx)?;
        let farm_slope = ResourceSettings::default().farm_slope as f32;
        let plan = draw::plan(&history, &read.land, farm_slope, seed, &|| ctx.cancelled())?;
        if let Some(text) = notice_of(&read, &history, &s) {
            ctx.warn(text);
        }
        for (name, value) in statistics(&history) {
            ctx.stat(name, value);
        }
        Ok(GlobalState::new(SettleState {
            water: LandWater::of(&read.land),
            plan,
            places: Arc::new(points_of(&history, &read.land)),
            links: Arc::new(lines_of(&history)),
            history: Arc::new(history),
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
            show: match (ctx.p().choice("show")?, ctx.p().choice("draw_as")?) {
                ("need", _) => Show::Need,
                (_, "dots") => Show::Dots,
                _ => Show::Settlements,
            },
            towns: ctx.p().bool(DRAW_TOWNS)?,
            cancel: &|| ctx.cancelled(),
        };
        let (map, layer) = draw::pictures(&scene, r, ctx.wants(port::TOWN_LAYER))?;
        let buildings = Arc::new(draw::buildings(&scene, r)?);
        let fields = Arc::new(draw::fields(&scene, r)?);
        let forest_left = Arc::new(on_land(
            &st.history,
            &st.history.forest_left,
            scene.water,
            FieldKind::Mask,
        ));
        let own = [
            (key::SETTLEMENT_BUILDINGS, buildings.clone()),
            (key::SETTLEMENT_FIELDS, fields.clone()),
            (key::SETTLEMENT_FOREST_LEFT, forest_left.clone()),
        ];
        let masks = mask_set(ctx.masks(port::MASKS), Some(PASSED_ON), own)?;
        let people = on_land(
            &st.history,
            st.history.people_per_km2(),
            scene.water,
            FieldKind::Scalar,
        )
        .with_unit(Unit::Count);
        let (places, links) = (st.places.clone(), st.links.clone());
        ctx.set(port::MAP, map);
        ctx.set(port::PLACES, places);
        ctx.set(port::BUILDINGS, buildings);
        ctx.set(port::FIELDS, fields);
        ctx.set(port::FOREST_LEFT, forest_left);
        ctx.set(port::TRADE_LINKS, links);
        ctx.set(port::PEOPLE_PER_KM2, people);
        ctx.set(port::MASKS, masks);
        if let Some(layer) = layer {
            ctx.set(port::TOWN_LAYER, layer);
        }
        Ok(())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        match id {
            KEEP_PLACES => {
                let run = Run::of(ctx)?;
                let kept = kept_places(&run.history, &run.settings.my_places);
                Ok(ActionResult::ParamEdits(vec![ParamEdit {
                    param: own::MY_PLACES.into(),
                    value: own::write(&kept),
                }]))
            }
            _ => Err(NodeError::Contract(format!(
                "Settlements: no action `{id}`"
            ))),
        }
    }
}

/// The simulation, for `prepare` and for the action: both give the same history.
struct Run {
    settings: SettleSettings,
    seed: u64,
    read: ReadGround,
    history: History,
}

impl Run {
    fn of(ctx: &impl Wires) -> Result<Self, NodeError> {
        let settings = SettleSettings::from_params(ctx.params())?;
        let seed = node_seed(ctx, ctx.params().seed("seed")?);
        let read = ReadGround::from_wires(ctx)?;
        ctx.progress(0.2);
        let history = simulate(
            &read.ground(),
            &settings,
            seed,
            &|| ctx.cancelled(),
            &|f: f32| ctx.progress(0.2 + 0.7 * f),
        )?;
        Ok(Self {
            settings,
            seed,
            read,
            history,
        })
    }
}

/// My places with all places of a history, also ruins, in the order in which they began. After them
/// come the rows of `before` that are not in the history: deleted ones, places in water, and places
/// that begin later.
pub fn kept_places(h: &History, before: &[OwnPlace]) -> Vec<OwnPlace> {
    let row_of = |p: &Place| p.row.map(|r| r as usize).filter(|r| *r < before.len());
    let mut new_number = vec![0; before.len()];
    let mut out: Vec<OwnPlace> = Vec::with_capacity(h.places.len());
    for (i, p) in h.places.iter().enumerate() {
        let number = i as u32 + 1;
        let old = row_of(p).map(|r| {
            new_number[r] = number;
            before[r]
        });
        out.push(OwnPlace {
            founded: p.founded as u32,
            kept: h.kept_year as u32,
            kept_people: p.people,
            number,
            mother: p.mother.map_or(0, |m| m + 1),
            level: p.level.into(),
            around: p.around,
            farmed: p.farmed,
            field_people: p.field_people,
            ..old.unwrap_or(OwnPlace::at(p.pos))
        });
    }
    let left = || (0..before.len()).filter(|r| !h.places.iter().any(|p| row_of(p) == Some(*r)));
    for (k, r) in left().filter(|r| before[*r].number > 0).enumerate() {
        new_number[r] = (h.places.len() + k) as u32 + 1;
    }
    for r in left() {
        let mother = (before.iter())
            .position(|b| b.number == before[r].mother)
            .filter(|_| before[r].mother > 0);
        out.push(OwnPlace {
            number: new_number[r],
            mother: mother.map_or(0, |m| new_number[m]),
            ..before[r]
        });
    }
    out
}

/// What the simulation reads, from the wires.
struct ReadGround {
    land: Land,
    resources: Resources,
    ways: WayView,
    ore: Vec<OrePlace>,
    area: Option<Vec<f32>>,
    /// The values come from Resource Map.
    connected: bool,
    /// Mineral Places has a wire.
    has_ore_wire: bool,
}

impl ReadGround {
    fn from_wires(ctx: &impl Wires) -> Result<Self, NodeError> {
        let input = land_input(ctx, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C)?;
        let cancel = || ctx.cancelled();
        let land = land::read(&input, ctx.world(), &cancel)?;
        let masks = ctx
            .masks(port::MASKS)
            .filter(|m| ground::has_land_keys(Some(m)));
        let (resources, ways, own_ore) = match masks {
            Some(m) => (
                ground::resources_from_keys(m, &land),
                ground::ways_from_keys(m, &land),
                Vec::new(),
            ),
            None => estimate(&land, node_seed(ctx, 0), &cancel)?,
        };
        let wire = ctx.points(port::MINERAL_PLACES);
        Ok(Self {
            area: ctx.field(port::AREA).map(|f| land::mask_on(f, land.region)),
            land,
            resources,
            ways,
            ore: wire.map_or(own_ore, ground::ore_from_points),
            connected: masks.is_some(),
            has_ore_wire: wire.is_some(),
        })
    }

    fn ground(&self) -> Ground<'_> {
        Ground {
            land: &self.land,
            resources: &self.resources,
            ways: &self.ways,
            ore: &self.ore,
            area: self.area.as_deref(),
        }
    }
}

/// The values without Resource Map: the pack calculates them with the first settings of its nodes.
fn estimate(
    land: &Land,
    seed: u64,
    cancel: Cancel,
) -> Result<(Resources, WayView, Vec<OrePlace>), NodeError> {
    let m = minerals(land, &MineralSettings::default(), None, seed, cancel)?.into();
    let mut w: WayView = ways(land, &WaySettings::default(), cancel)?.into();
    let mut r = resources(land, &ResourceSettings::default(), &m, &w, cancel)?;
    ground::through_the_codes(&mut r);
    w.value.clone_from(&r.ways);
    Ok((r, w, m.places))
}

/// The most important notice.
fn notice_of(read: &ReadGround, h: &History, s: &SettleSettings) -> Option<String> {
    if !read.land.has_land() {
        return Some(notice::N10_NO_LAND.into());
    }
    if s.my_places.is_empty() && s.only_my_places {
        return Some(notice::N21_NO_ROWS.into());
    }
    // after Keep places a map is empty only when the user deleted all
    if h.places.is_empty() && !s.only_my_places && !s.my_places.iter().any(OwnPlace::is_kept) {
        return Some(notice::n11_nobody(most_scarce(h)));
    }
    if h.drawn_in_water() > 0 {
        return Some(notice::n16_my_places(h.drawn_in_water()));
    }
    if h.limit_reached() {
        return Some(notice::n14_limit(s.max_places));
    }
    let too_many = (h.places.iter())
        .filter(|p| p.fixed && p.people > n::TOO_MANY_PEOPLE * p.can_feed)
        .count();
    if too_many > 0 {
        return Some(notice::n22_too_many_people(too_many));
    }
    if !read.connected {
        return Some(notice::N12_ESTIMATED.into());
    }
    if s.only_my_places {
        return None;
    }
    let years = f64::from(h.year);
    if years > n::GATHER_YEARS && h.places.iter().all(|p| p.level == LEVEL_GATHERERS) {
        return Some(notice::N23_NO_FIELDS.into());
    }
    if !read.has_ore_wire {
        return Some(notice::N20_NO_ORE_PLACES.into());
    }
    let without_coal = || !read.ore.iter().any(|o| o.class == class::COAL);
    let has_machines = || h.places.iter().any(|p| p.level == LEVEL_MACHINES);
    if s.start_level == LEVEL_MACHINES && !has_machines() && without_coal() {
        return Some(notice::N24_NO_COAL.into());
    }
    if is_without_metal(h, &read.ore) {
        return Some(notice::N15_NO_METAL.into());
    }
    (h.villages_for_each_place() > MANY_VILLAGES)
        .then(|| notice::n13_many_villages(h.villages_for_each_place().round() as u64))
}

/// N13 comes when a place stands for more villages than this.
const MANY_VILLAGES: f64 = 1.5;

/// The need that is the smallest one on most of the land, in the words of N11.
fn most_scarce(h: &History) -> &'static str {
    // Words: docs/dev/v127/approve.md
    const NEEDS: [&str; 5] = [
        "Water",
        "Food",
        "Firewood",
        "Building material",
        "Good land",
    ];
    let mut cells = [0u32; 5];
    for need in h.need.iter().filter(|n| **n != NEED_NONE) {
        cells[usize::from(*need)] += 1;
    }
    // of equal ones the first
    let most = (0..5).rev().max_by_key(|&k| cells[k]).unwrap_or(0);
    NEEDS[most]
}

fn statistics(h: &History) -> [(&'static str, f64); 7] {
    [
        ("places", h.places.len() as f64 - f64::from(h.stats.ruins)),
        ("ruins", h.stats.ruins.into()),
        ("people_total", h.stats.people_total),
        ("largest", h.stats.largest),
        ("towns", h.stats.towns.into()),
        ("links", h.links.len() as f64),
        ("steps", h.stats.steps.into()),
    ]
}

/// The smallest radius of the built ground of a place (m).
const RADIUS_MIN_M: f64 = 10.0;
const M2_PER_HA: f64 = 10_000.0;

/// The output Places: one point for each place and each ruin, in the order in which they began.
fn points_of(h: &History, land: &Land) -> PointSet {
    let mut out = PointSet::default();
    for p in &h.places {
        let class = match p.ended {
            Some(_) => class::RUIN,
            None => class::of_people(p.people),
        };
        let radius = (p.built_ha * M2_PER_HA / std::f64::consts::PI).sqrt();
        out.push(Point {
            pos: p.pos.into(),
            z: land.cell_of(p.pos).map_or(0.0, |c| land.h[c]),
            scale: radius.max(RADIUS_MIN_M) as f32,
            yaw: if p.turn_deg == 0.0 {
                p.yaw_deg
            } else {
                p.yaw_deg + p.turn_deg as f32
            },
            class,
            color: color::point(class),
        });
    }
    let column = |f: &dyn Fn(&Place) -> f32| h.places.iter().map(f).collect();
    out.extra.set(column::PEOPLE, column(&|p| p.people as f32));
    out.extra.set(column::FOUNDED, column(&|p| p.founded));
    out.extra
        .set(column::ENDED, column(&|p| p.ended.unwrap_or(NOT_KNOWN)));
    out.extra
        .set(column::LEVEL, column(&|p| f32::from(p.level)));
    out.extra.set(column::AROUND, column(&|p| p.around as f32));
    out.extra.set(column::FARMED, column(&|p| p.farmed as f32));
    out.extra
        .set(column::FIELD_PEOPLE, column(&|p| p.field_people as f32));
    out.extra
        .set(column::CAN_FEED, column(&|p| p.can_feed as f32));
    let number = |v: Option<u32>| v.map_or(NOT_KNOWN, |v| v as f32);
    out.extra.set(column::ROW, column(&|p| number(p.row)));
    out.extra.set(column::MOTHER, column(&|p| number(p.mother)));
    out
}

/// The output Trade Links: one straight line for each link. `attrs[0]` stays 0, because Route Grade
/// reads it.
fn lines_of(h: &History) -> PathSet {
    let paths = h.links.iter().map(|l| {
        let knot = |place: u32| Knot {
            strength: l.trade,
            attrs: [0.0, f32::from(u8::from(l.by_boat)), l.first_year, 0.0],
            ..Knot::at(h.places[place as usize].pos)
        };
        PathCurve {
            knots: vec![knot(l.a), knot(l.b)],
            closed: false,
            kind: CurveKind::Polyline,
        }
    });
    PathSet {
        paths: paths.collect(),
    }
}

/// Nobody has metal, though there was time to learn (N15).
fn is_without_metal(h: &History, ore: &[OrePlace]) -> bool {
    let metals = [class::COPPER, class::TIN, class::IRON];
    f64::from(h.year) >= n::KNOWLEDGE_BRONZE
        && h.places.iter().all(|p| p.level == LEVEL_FIRST_FARMERS)
        && !ore.iter().any(|o| metals.contains(&o.class))
}

/// A map of the history on the request; 0 on the sea and on lakes, and soft at their shores.
fn on_land(h: &History, map: &[f32], water: &WaterView, kind: FieldKind) -> Field {
    let r = water.region;
    Field::from_fn(kind, r, |x, y, _| {
        let dry = match water.at(x, y) {
            Water::Sea(v) | Water::Lake(v) | Water::SaltLake(v) => 1.0 - v,
            Water::None | Water::Stream(_) => 1.0,
        };
        dry * h.sample(map, r.pixel_center(i64::from(x), i64::from(y)))
    })
}
