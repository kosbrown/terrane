//! Mineral Deposits (`resources.mineral_deposits`): rock kinds and ore places that are invented
//! from the shape of the land. The method is in [`crate::geology`]; this file has the ports, the
//! picture and the spots at the places.
//!
//! The grid S (1024 cells) has the rocks and the ground values; the places are a list. The tile
//! phase draws the spots and the discs from the list, so they are round at any resolution.

use crate::common::{
    self, DEFAULT_RAIN_MM, DEFAULT_TEMPERATURE_C, LOCALITY, height_input, land_input, mask_set,
    masks_input, node_seed, number, scalar_input, set_empty, tile_height, tile_water,
};
use crate::geology::numbers::{SPOT_FADE, SPOT_LARGE, SPOT_MIN_CELLS, SPOT_SMALL};
use crate::geology::{
    MineralSettings, Minerals, OrePlace, ROCK_SOIL, ROCK_WELLS, SOIL_MAX, minerals,
};
use crate::land::{self, Land, down};
use crate::look::{GROUND, LandWater, Rgb, WaterView, mix, relief_with, rgb, to_color};
use crate::names::{self, class, color, column, key, notice, port, rock};
use glam::DVec2;
use std::ops::Range;
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, InputPlan, Node, SimState};
use terrane_core::ops::par;
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::points::{Point, PointSet};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec, Upsample};
use terrane_core::world::WorldInfo;

// Words: docs/dev/v127/approve.md (all help texts)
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
    // Words: docs/dev/v127/approve.md (help, Snowfall, Volcanic Rock)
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
        OutputSpec::new(port::MASKS, "Mask set", PortKind::Masks),
    ],
    locality: LOCALITY,
    plain_prepare: true,
    cost: NodeCost {
        ns_per_px: 200.0, // first value, not measured
        mem_layers: 1,
    },
    mask_maps: 21,
    ..NodeSpec::new(names::MINERAL_DEPOSITS, "Mineral Deposits", names::CATEGORY)
};

/// The result of `prepare`.
pub struct MineralState {
    pub water: LandWater,
    /// On S: `names::rock`.
    rock: Arc<Field>,
    clay: Arc<Field>,
    stone: Arc<Field>,
    peat: Arc<Field>,
    sea_salt: Arc<Field>,
    spots: Vec<OrePlace>,
    places: Arc<PointSet>,
    notice: Option<String>,
    stats: Vec<(&'static str, f64)>,
}

impl SimState for MineralState {
    fn bytes(&self) -> u64 {
        let maps = [
            &self.rock,
            &self.clay,
            &self.stone,
            &self.peat,
            &self.sea_salt,
        ];
        let maps: u64 = maps.iter().map(|f| 4 * f.region.pixel_count()).sum();
        // a point has 8 numbers of 2 to 8 bytes
        let lists = self.spots.len() * (size_of::<OrePlace>() + 40);
        self.water.bytes() + maps + lists as u64
    }
}

/// The ore kinds: name of the statistics (places), and of the Ore amount of the first place.
/// Order of `Missing::next`.
const KINDS: [(u16, &str, &str); 5] = [
    (class::COAL, "coal", "next_coal"),
    (class::COPPER, "copper", "next_copper"),
    (class::TIN, "tin", "next_tin"),
    (class::IRON, "iron", "next_iron"),
    (class::SALT, "salt", "next_salt"),
];

/// `v` with 2 digits, as text: rounded up, so that a place with the appear value `v` exists at
/// this Ore amount, or rounded down.
fn two_digits(v: f64, upwards: bool) -> String {
    let mut step = 0.01;
    while v >= 99.5 * step {
        step *= 10.0;
    }
    let n = if upwards {
        (v / step - 1e-9).ceil()
    } else {
        (v / step + 1e-9).floor()
    };
    let decimals = if step < 0.05 {
        2
    } else {
        usize::from(step < 0.5)
    };
    let text = format!("{:.decimals$}", n * step);
    if decimals == 0 {
        return text;
    }
    text.trim_end_matches('0').trim_end_matches('.').into()
}

/// The first notice that fits.
fn notice_of(land: &Land, m: &Minerals, s: &MineralSettings) -> Option<String> {
    if !land.has_land() {
        return Some(notice::N5_NO_LAND.into());
    }
    if s.ore_amount <= 0.0 {
        return Some(notice::N6_ORE_OFF.into());
    }
    if let Some(v) = m.missing.limited_to {
        return Some(notice::n9_too_many(&two_digits(v, false)));
    }
    if m.places.is_empty() {
        let next = m.missing.next.iter().flatten().copied();
        return Some(match next.min_by(f64::total_cmp) {
            Some(v) => notice::n7_no_ore(&two_digits(v, true)),
            None => notice::N8_NO_ROCK.into(),
        });
    }
    (!land.given.water).then(|| notice::N3_WATER.into())
}

/// The places as points, with the column `tonnes`.
fn points(land: &Land, places: &[OrePlace]) -> PointSet {
    let mut out: PointSet = places
        .iter()
        .map(|p| Point {
            pos: [p.pos.x, p.pos.y],
            z: land.cell_of(p.pos).map_or(0.0, |i| land.h[i]),
            scale: if p.large { 1.0 } else { 0.3 },
            yaw: 0.0,
            class: p.class,
            color: color::point(p.class),
        })
        .collect();
    let tonnes = places.iter().map(|p| p.tonnes as f32).collect();
    out.extra.set(column::TONNES, tonnes);
    out
}

/// A map of S on the request: the same `Arc` on the grid S itself.
fn on_request(f: &Arc<Field>, r: Region, filter: Filter) -> Arc<Field> {
    if f.region == r {
        f.clone()
    } else {
        Arc::new(resample(f, r, filter))
    }
}

/// The pixels of `r` in the square of `reach` m around `p`: columns and rows.
fn pixels_around(r: Region, p: DVec2, reach: f64) -> (Range<u32>, Range<u32>) {
    let q = (p - r.origin) / r.px;
    let d = reach / r.px;
    let span = |q: f64, n: u32| {
        let a = (q - d - 0.5).ceil().clamp(0.0, f64::from(n));
        let b = ((q + d - 0.5).floor() + 1.0).clamp(0.0, f64::from(n));
        a as u32..(b as u32).max(a as u32)
    };
    (span(q.x, r.w), span(q.y, r.h))
}

/// The spots of one kind on `r`. `ground` has other values of the same map (the salt of the sea).
fn spots(
    places: &[OrePlace],
    class: u16,
    r: Region,
    s_px: f64,
    ground: Option<&Field>,
) -> Result<Field, NodeError> {
    let mut v = match ground {
        Some(f) => f.data().to_vec(),
        None => vec![0.0f32; r.pixel_count() as usize],
    };
    for p in places.iter().filter(|p| p.class == class) {
        let (value, radius) = if p.large { SPOT_LARGE } else { SPOT_SMALL };
        let radius = radius.max(SPOT_MIN_CELLS * s_px);
        let end = SPOT_FADE * radius;
        let (xs, ys) = pixels_around(r, p.pos, end);
        for y in ys {
            for x in xs.clone() {
                let d = r.pixel_center(i64::from(x), i64::from(y)).distance(p.pos);
                let spot = (value * down(d, radius, end)) as f32;
                let o = &mut v[y as usize * r.w as usize + x as usize];
                *o = o.max(spot);
            }
        }
    }
    Field::from_vec(FieldKind::Mask, r, 1, &v)
}

/// How much of the ground color is the color of the rock.
const ROCK_TINT: f32 = 0.45;
/// Radius of the disc of a small and a large place, in 1,024ths of the longer side of the world,
/// and the width of its light edge.
const DISC_SMALL: f64 = 5.0;
const DISC_LARGE: f64 = 7.0;
const DISC_EDGE: f64 = 1.5;
const EDGE_COLOR: Rgb = [0.98, 0.98, 0.96];
/// From this number of places on, the discs get smaller, so that the rocks stay visible.
const DISC_FULL_SIZE_UP_TO: f64 = 400.0;
const DISC_SMALLEST: f64 = 0.3;

/// The picture: shaded ground in the colors of the rocks, and a disc at each place.
fn picture(
    st: &MineralState,
    height: &Field,
    water: &WaterView,
    r: Region,
    world: &WorldInfo,
) -> Vec<Rgb> {
    let grey = rgb(GROUND);
    let tints: Vec<Rgb> = (0..=6u8)
        .map(|id| match id {
            rock::WATER => grey,
            _ => mix(grey, rgb(color::of_rock(id)), ROCK_TINT),
        })
        .collect();
    let s = &st.rock;
    // the colors of the four cells around the pixel: a soft border on fine pixels
    let ground = |x: u32, y: u32| {
        let p = r.pixel_center(i64::from(x), i64::from(y));
        let q = (p - s.region.origin) / s.region.px - 0.5;
        let (fx, fy) = (q.x.floor(), q.y.floor());
        let (tx, ty) = ((q.x - fx) as f32, (q.y - fy) as f32);
        let at = |dx: i64, dy: i64| {
            let id = s.get_clamped(fx as i64 + dx, fy as i64 + dy, 0);
            tints[(id as usize).min(6)]
        };
        let row = |dy: i64| mix(at(0, dy), at(1, dy), tx);
        mix(row(0), row(1), ty)
    };
    let mut out = relief_with(height, water, r, world, &ground);

    let unit = world.rect.size().max_element() / 1024.0;
    let many = st.spots.len() as f64 / DISC_FULL_SIZE_UP_TO;
    let unit = unit * (1.0 / many.max(1.0)).sqrt().max(DISC_SMALLEST);
    for p in &st.spots {
        let radius = unit * if p.large { DISC_LARGE } else { DISC_SMALL };
        let outer = radius + unit * DISC_EDGE;
        let fill = rgb(color::of_class(p.class));
        let (xs, ys) = pixels_around(r, p.pos, outer + r.px);
        for y in ys {
            for x in xs.clone() {
                let d = r.pixel_center(i64::from(x), i64::from(y)).distance(p.pos);
                // the share of the pixel inside a circle
                let inside = |radius: f64| ((radius - d) / r.px + 0.5).clamp(0.0, 1.0) as f32;
                let o = &mut out[y as usize * r.w as usize + x as usize];
                *o = mix(mix(*o, EDGE_COLOR, inside(outer)), fill, inside(radius));
            }
        }
    }
    out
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
        let m = minerals(&land, &s, area.as_deref(), seed, &cancel)?;
        ctx.progress(0.95);

        let mut stats = Vec::new();
        for ((class, count, next), first) in KINDS.iter().zip(m.missing.next) {
            let n = m.places.iter().filter(|p| p.class == *class).count();
            stats.push((*count, n as f64));
            stats.extend(first.map(|v| (*next, v)));
        }
        let field = |kind, v: &[f32]| land::field(kind, land.region, v).map(Arc::new);
        let ids: Vec<f32> = m.rock.iter().map(|v| f32::from(*v)).collect();
        Ok(GlobalState::new(MineralState {
            water: LandWater::of(&land),
            rock: field(FieldKind::Scalar, &ids)?,
            clay: field(FieldKind::Mask, &m.clay)?,
            stone: field(FieldKind::Mask, &m.stone)?,
            peat: field(FieldKind::Mask, &m.peat)?,
            sea_salt: field(FieldKind::Mask, &m.sea_salt)?,
            places: Arc::new(points(&land, &m.places)),
            notice: notice_of(&land, &m, &s),
            stats,
            spots: m.places,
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
            .and_then(|s| s.get::<MineralState>())
            .ok_or_else(|| NodeError::Contract("Mineral Deposits: no state".into()))?;
        // the picture has 192 MB at 4096 pixels: it ends before the ten maps come
        let map = {
            let height = tile_height(ctx)?;
            let water = tile_water(ctx, &st.water);
            to_color(r, &picture(st, height, &water, r, ctx.world()))?
        };
        ctx.cancelled()?;

        let rock = on_request(&st.rock, r, Filter::Nearest);
        let of_rock = |table: [f32; 7]| -> Result<Arc<Field>, NodeError> {
            let v: Vec<f32> = rock
                .data()
                .iter()
                .map(|id| table[(*id as usize).min(6)])
                .collect();
            Ok(Arc::new(Field::from_vec(FieldKind::Mask, r, 1, &v)?))
        };
        let wells = of_rock(ROCK_WELLS)?;
        let soil = of_rock(ROCK_SOIL.map(|v| v / SOIL_MAX))?;
        let clay = on_request(&st.clay, r, Filter::Bilinear);
        let stone = on_request(&st.stone, r, Filter::Bilinear);
        let peat = on_request(&st.peat, r, Filter::Bilinear);
        let sea_salt = on_request(&st.sea_salt, r, Filter::Bilinear);
        ctx.cancelled()?;
        let s_px = st.rock.region.px;
        let ore = par::map_chunks(KINDS.len(), 1, |k| {
            let class = KINDS[k.start].0;
            let ground = (class == class::SALT).then_some(&*sea_salt);
            spots(&st.spots, class, r, s_px, ground).map(Arc::new)
        });
        let ore: Vec<Arc<Field>> = ore.into_iter().collect::<Result<_, _>>()?;
        let [coal, copper, tin, iron, salt] = <[Arc<Field>; 5]>::try_from(ore)
            .map_err(|_| NodeError::Contract("Mineral Deposits: five ore maps".into()))?;

        let own = [
            (key::DEPOSIT_CLAY, clay.clone()),
            (key::DEPOSIT_STONE, stone.clone()),
            (key::DEPOSIT_PEAT, peat.clone()),
            (key::DEPOSIT_COAL, coal.clone()),
            (key::DEPOSIT_COPPER, copper.clone()),
            (key::DEPOSIT_TIN, tin.clone()),
            (key::DEPOSIT_IRON, iron.clone()),
            (key::DEPOSIT_SALT, salt.clone()),
            (key::ROCK_WELLS, wells),
            (key::ROCK_SOIL, soil),
        ];
        let masks = mask_set(ctx.masks(port::MASKS), None, own)?;
        ctx.set(port::MAP, map);
        ctx.set(port::ROCK_KIND, rock);
        for (id, f) in [
            (port::CLAY, clay),
            (port::STONE, stone),
            (port::PEAT, peat),
            (port::COAL, coal),
            (port::COPPER, copper),
            (port::TIN, tin),
            (port::IRON, iron),
            (port::SALT, salt),
        ] {
            ctx.set(id, f);
        }
        ctx.set(port::PLACES, st.places.clone());
        ctx.set(port::MASKS, masks);
        for (k, v) in &st.stats {
            ctx.stat(k, *v);
        }
        if let Some(n) = &st.notice {
            ctx.warn(n.clone());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_numbers() {
        let up = |v| two_digits(v, true);
        assert_eq!(
            [up(1.0), up(1.31), up(9.91), up(10.1), up(123.4), up(991.0)],
            ["1", "1.4", "10", "11", "130", "1000"]
        );
        assert_eq!([up(0.123), up(0.991), up(99.7)], ["0.13", "1", "100"]);
        let down = |v| two_digits(v, false);
        assert_eq!(
            [down(0.3), down(11.8), down(296.4), down(1.57)],
            ["0.3", "11", "290", "1.5"]
        );
    }
}
