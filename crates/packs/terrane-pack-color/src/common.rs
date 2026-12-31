//! Helpers shared by the nodes of the color pack: parameter builders, inputs on the request
//! region, value ranges (auto range from the whole-world context input), palette lookup and
//! small colour maths.

use std::borrow::Cow;
use terrane_color::generator::{ARCHETYPES, ROCK_FAMILIES, VARIATION_COUNT, generate};
use terrane_color::library::curated;
use terrane_color::{Gradient, Palette};
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;

/// A float spec with a unit, a hard range and a soft range.
pub const fn number(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit,
            log: false,
        },
    )
}

/// A 0..1 float spec.
pub const fn ratio(id: &'static str, label: &'static str, default: f64) -> ParamSpec {
    number(id, label, (0.0, 1.0), (0.0, 1.0), default, Unit::Ratio)
}

/// The options of a value range.
pub const RANGE_OPTIONS: &[(&str, &str)] = &[
    ("auto", "Auto"),
    ("world", "World heights"),
    ("manual", "Manual"),
];

/// The options of the value range of Palette Map, which often colours a height.
pub const HEIGHT_RANGE_OPTIONS: &[(&str, &str)] = &[
    ("auto", "Auto"),
    ("world", "World heights"),
    ("land", "Land heights"),
    ("manual", "Manual"),
];
/// Land heights spans at least this many metres: low hills get no snow.
const MIN_LAND_SPAN_M: f32 = 500.0;
/// Land heights keeps this share of the land below the given part of the range, so a high plain
/// stays green (the tree line is at 0.6) and only peaks get snow (the snow line is at 0.78).
const LAND_SHARES: [(f64, f32); 2] = [(0.5, 0.5), (0.88, 0.78)];
/// Number of ground samples that find these shares.
const LAND_SAMPLES: usize = 1 << 16;
/// Free room under the lowest ground of a world without a sea, share of its span: the sand of
/// Natural mode stays away.
const INLAND_MARGIN: f32 = 0.05;

/// Visible when the range param `id` is Manual.
pub const fn manual(param: &'static str) -> Cond {
    Cond::Is {
        param,
        value: CondValue::Enum("manual"),
    }
}

/// How the value range of a node is found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RangeMode {
    /// Smallest and largest value of the whole-world context input (the same in every tile).
    Auto,
    /// The world's height range.
    World,
    /// From the sea level to the highest ground (in a world without a sea, from a little under
    /// the lowest ground), read as in Auto.
    Land,
    /// `low..high` as set.
    Manual(f32, f32),
}

impl RangeMode {
    /// From the enum param `mode` and the float params `low`, `high`.
    pub fn from_params(p: &Params, mode: &str, low: &str, high: &str) -> Result<Self, NodeError> {
        Ok(match p.choice(mode)? {
            "world" => RangeMode::World,
            "land" => RangeMode::Land,
            "manual" => RangeMode::Manual(p.float32(low)?, p.float32(high)?),
            _ => RangeMode::Auto,
        })
    }

    /// The range of input `input`. Auto reads `ctx.coarse(input)`, the whole world at the
    /// context resolution, so every tile of a request gets the same range. Without a context
    /// field (a test backend) Auto falls back to the world heights with a notice.
    pub fn resolve(self, ctx: &mut EvalCtx, input: &str) -> (f32, f32) {
        match self {
            RangeMode::Manual(a, b) => (a, b),
            RangeMode::World => ctx.world().height_range,
            RangeMode::Auto | RangeMode::Land => {
                match ctx.coarse(input).and_then(|f| Some((f, field_min_max(f)?))) {
                    Some((f, r)) if self == RangeMode::Land => {
                        let n = f.region.w as usize * f.region.h as usize;
                        let step = (n / LAND_SAMPLES).max(1);
                        let ground = f.data().iter().step_by(f.channels as usize * step);
                        land_range(r, ctx.world().sea_level, ground.copied())
                    }
                    Some((_, r)) => r,
                    None => {
                        let r = ctx.world().height_range;
                        ctx.warn(format!(
                            "no whole-world `{input}` for the auto range: using the world heights"
                        ));
                        r
                    }
                }
            }
        }
    }
}

/// The range of [`RangeMode::Land`] for ground between `lo` and `hi` with the samples `ground`.
fn land_range(
    (lo, hi): (f32, f32),
    sea_level: f32,
    ground: impl Iterator<Item = f32>,
) -> (f32, f32) {
    let low = if lo <= sea_level && sea_level < hi {
        sea_level
    } else {
        lo - INLAND_MARGIN * (hi - lo)
    };
    let mut land: Vec<f32> = ground.filter(|v| v.is_finite() && *v > low).collect();
    land.sort_unstable_by(f32::total_cmp);
    let tops = LAND_SHARES.iter().filter_map(|(share, at)| {
        let v = land.get((land.len() as f64 * share) as usize)?;
        Some(low + (v - low) / at)
    });
    (low, tops.fold(hi.max(low + MIN_LAND_SPAN_M), f32::max))
}

/// Smallest and largest finite value of channel 0, bands in parallel, merged in order.
pub fn field_min_max(f: &Field) -> Option<(f32, f32)> {
    let w = f.region.w as usize;
    let ch = f.channels as usize;
    let data = f.data();
    par::map_reduce(
        f.region.h,
        |rows| {
            let mut acc: Option<(f32, f32)> = None;
            for y in rows {
                let row = &data[y as usize * w * ch..(y as usize + 1) * w * ch];
                for v in row.iter().step_by(ch.max(1)) {
                    if v.is_finite() {
                        acc = Some(match acc {
                            None => (*v, *v),
                            Some((lo, hi)) => (lo.min(*v), hi.max(*v)),
                        });
                    }
                }
            }
            acc
        },
        |a, b| match (a, b) {
            (Some((l0, h0)), Some((l1, h1))) => Some((l0.min(l1), h0.max(h1))),
            (a, None) => a,
            (None, b) => b,
        },
    )
}

/// `v` placed in `lo..hi` as 0..1 (not clamped). An empty range is a step at `lo`.
#[inline]
pub fn unit_of(v: f32, lo: f32, hi: f32) -> f32 {
    let span = hi - lo;
    if span != 0.0 {
        (v - lo) / span
    } else if v >= lo {
        1.0
    } else {
        0.0
    }
}

/// `0` for NaN, else `x` clamped to `0..=1`.
#[inline]
pub fn unit01(x: f32) -> f32 {
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }
}

/// The field of input `id` on exactly `r` (borrowed or cropped); `MissingInput` when the input
/// is not connected.
pub fn input_on<'a>(ctx: &'a EvalCtx, id: &str, r: &Region) -> Result<Cow<'a, Field>, NodeError> {
    let f = ctx
        .field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))?;
    on_region(f, r)
}

/// An optional input on exactly `r` (`None` when not connected).
pub fn opt_input_on<'a>(
    ctx: &'a EvalCtx,
    id: &str,
    r: &Region,
) -> Result<Option<Cow<'a, Field>>, NodeError> {
    match ctx.field(id) {
        Some(f) => on_region(f, r).map(Some),
        None => Ok(None),
    }
}

/// `f` on exactly `r` (borrowed when it already is, else cropped).
pub fn on_region<'a>(f: &'a Field, r: &Region) -> Result<Cow<'a, Field>, NodeError> {
    if f.region == *r {
        Ok(Cow::Borrowed(f))
    } else {
        f.crop(r).map(Cow::Owned)
    }
}

/// A colour field on `r` (4 channels, zeros).
pub fn color_field(r: Region) -> Field {
    Field::with_channels(FieldKind::Color, r, 4)
}

/// The inputs of a palette node that paint water, with the settings of the same ids.
pub const SALT_WATER: &str = "salt_water";
pub const FRESH_WATER: &str = "fresh_water";

/// The colour setting of the salt water (linear RGB of sRGB 18, 58, 112).
pub const fn salt_water_color() -> ParamSpec {
    water_color(SALT_WATER, "Salt water", [0.0060, 0.0423, 0.1620, 1.0])
        .help("The color of the sea and the salt lakes. It works when Salt water has a wire.")
}

/// The colour setting of the fresh water (linear RGB of sRGB 70, 160, 216).
pub const fn fresh_water_color() -> ParamSpec {
    water_color(FRESH_WATER, "Fresh water", [0.0612, 0.3515, 0.6867, 1.0])
        .help("The color of the lakes and rivers. It works when Fresh water has a wire.")
}

const fn water_color(id: &'static str, label: &'static str, default: [f32; 4]) -> ParamSpec {
    ParamSpec::new(id, label, ParamKind::Color { default }).group("Water")
}

/// The input of the water depth and the setting of the deepest colour.
pub const WATER_DEPTH: &str = "water_depth";
pub const FULL_DEPTH: &str = "full_depth";

/// The setting Full depth of a node that shades water by its depth.
pub const fn full_depth(label: &'static str) -> ParamSpec {
    number(
        FULL_DEPTH,
        label,
        (1.0, 12_000.0),
        (10.0, 5000.0),
        500.0,
        Unit::Metres,
    )
}

/// Depth (metres) where the shading starts to grow slowly: shallow water has the largest steps.
const SHADE_START_M: f32 = 2.0;

/// The colour of water of depth `d` metres: lighter than `color` in shallow water, `color` in the
/// middle and darker in deep water, darkest from `full` metres. The scale is logarithmic, so a
/// pond and an ocean both show their depth.
#[inline]
pub fn depth_shade(color: [f32; 3], d: f32, full: f32) -> [f32; 3] {
    shade_at(color, depth_share(d, full), DARKEST)
}

/// The part of `color` that is left in the deepest water of [`depth_shade`].
const DARKEST: f32 = 0.3;

/// The place of the depth `d` on the scale of [`depth_shade`]: 0 at the shore, 1 from `full`.
#[inline]
pub fn depth_share(d: f32, full: f32) -> f32 {
    let scale = |v: f32| fmath::ln(1.0 + v / SHADE_START_M);
    let d = if d > 0.0 { d.min(full) } else { 0.0 };
    (scale(d) / scale(full)).clamp(0.0, 1.0)
}

/// `color` at the place `t` of [`depth_share`]; `darkest` is the part of it that is left at 1.
#[inline]
pub fn shade_at(color: [f32; 3], t: f32, darkest: f32) -> [f32; 3] {
    color.map(|c| {
        let (light, dark) = ((2.4 * c + 0.025).min(1.0), darkest * c);
        if t < 0.5 {
            light + (c - light) * 2.0 * t
        } else {
            c + (dark - c) * (2.0 * t - 1.0)
        }
    })
}

/// Paint the water of the Salt water and Fresh water inputs over `out` (on `r`); alpha is kept.
/// With a wire on Water depth the colours follow the depth ([`depth_shade`]). Without a wire on
/// the two masks nothing changes.
pub fn paint_water(ctx: &EvalCtx, r: &Region, out: &mut Field) -> Result<(), NodeError> {
    let w = r.w as usize;
    let depth = opt_input_on(ctx, WATER_DEPTH, r)?;
    let depth = depth.as_ref().map(|f| (f.data(), f.channels as usize));
    let full = ctx.p().float32(FULL_DEPTH)?.max(1.0);
    for id in [FRESH_WATER, SALT_WATER] {
        let Some(mask) = opt_input_on(ctx, id, r)? else {
            continue;
        };
        let [cr, cg, cb, _] = ctx.p().color(id)?;
        let (m, ch) = (mask.data(), mask.channels as usize);
        par::for_rows_mut(out, |rows, band| {
            let start = rows.start as usize * w;
            for (k, px) in band.chunks_exact_mut(4).enumerate() {
                let cover = unit01(m[(start + k) * ch]);
                if cover > 0.0 {
                    let color = match depth {
                        Some((d, ch)) => depth_shade([cr, cg, cb], d[(start + k) * ch], full),
                        None => [cr, cg, cb],
                    };
                    for c in 0..3 {
                        px[c] += (color[c] - px[c]) * cover;
                    }
                }
            }
        });
    }
    Ok(())
}

/// Channel `c` of a pixel of a field with `ch` channels, or `d` when it has fewer.
#[inline]
pub fn chan(px: &[f32], c: usize, d: f32) -> f32 {
    px.get(c).copied().unwrap_or(d)
}

/// A palette of the built-in library by id: a curated palette, or a generated one
/// (`gen.<archetype>.<rock>.<01..10>`, made on the spot). `None` when the id is unknown.
pub fn builtin_palette(id: &str) -> Option<Palette> {
    if let Some(rest) = id.strip_prefix("gen.") {
        let mut parts = rest.split('.');
        let (a, r, v) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        let ai = ARCHETYPES.iter().position(|x| x.id == a)?;
        let ri = ROCK_FAMILIES.iter().position(|x| x.id == r)?;
        let vi: usize = v.parse().ok()?;
        if !(1..=VARIATION_COUNT).contains(&vi) {
            return None;
        }
        return generate(ai, ri, vi - 1).ok();
    }
    curated().ok()?.into_iter().find(|p| p.id == id)
}

/// The id of the palette Natural mode uses when no palette is chosen (a generated temperate
/// forest palette: green lowlands, grey rock, white snow).
pub const DEFAULT_NATURAL_PALETTE: &str = "gen.temperate-forest.granite.05";

/// The palette of a PaletteRef param: `Ok(None)` when none is chosen; an unknown id gives a
/// notice and `None` (the node then uses its own colours).
pub fn palette_param(ctx: &mut EvalCtx, id: &str) -> Result<Option<Palette>, NodeError> {
    let Some(pid) = ctx.p().palette_ref(id)?.map(str::to_string) else {
        return Ok(None);
    };
    match builtin_palette(&pid) {
        Some(p) => Ok(Some(p)),
        None => {
            ctx.warn(format!(
                "palette `{pid}` is not in the built-in library: using the node's own colours"
            ));
            Ok(None)
        }
    }
}

/// The gradient of a Gradient param.
pub fn gradient_param(p: &Params, id: &str) -> Result<Gradient, NodeError> {
    p.gradient(id)?
        .to_color_gradient()
        .map_err(|e| NodeError::bad_param(id, e.to_string()))
}

/// The world height range as `(lo, hi)` in f32.
pub fn world_range(w: &WorldInfo) -> (f32, f32) {
    w.height_range
}

/// Rec.709 luminance of linear RGB.
#[inline]
pub fn luminance(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::needless_range_loop)]
    use super::*;
    use terrane_color::SwatchRole;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::spec::NodeSpec;

    #[test]
    fn ranges_and_units() {
        assert_eq!(unit_of(5.0, 0.0, 10.0), 0.5);
        assert_eq!(unit_of(5.0, 5.0, 5.0), 1.0);
        assert_eq!(unit_of(4.0, 5.0, 5.0), 0.0);
        assert_eq!(unit01(f32::NAN), 0.0);
        assert_eq!(unit01(3.0), 1.0);
        let r = Region::on_grid(1.0, 0, 0, 7, 100);
        let mut f = Field::from_fn(FieldKind::Height, r, |x, y, _| (x * 3 + y) as f32 - 50.0);
        f.set(2, 2, 0, f32::NAN);
        f.set(3, 3, 0, f32::INFINITY);
        assert_eq!(field_min_max(&f), f.min_max(0));
        assert_eq!(field_min_max(&f), Some((-50.0, 18.0 + 99.0 - 50.0)));
        let empty = Field::filled(FieldKind::Height, r, f32::NAN);
        assert_eq!(field_min_max(&empty), None);
        let c = Field::from_fn(FieldKind::Color, r, |x, _, c| (x + c as u32) as f32);
        assert_eq!(field_min_max(&c), Some((0.0, 6.0)));
        assert_eq!(chan(&[1.0, 2.0], 3, 9.0), 9.0);
        assert!((luminance(1.0, 1.0, 1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn builtin_palettes_resolve() {
        let p = builtin_palette(DEFAULT_NATURAL_PALETTE).unwrap();
        assert_eq!(p.id, DEFAULT_NATURAL_PALETTE);
        for r in SwatchRole::ALL {
            assert!(p.role(r).is_some(), "{r:?}");
        }
        let first = curated().unwrap().remove(0);
        assert_eq!(builtin_palette(&first.id).unwrap().id, first.id);
        for bad in [
            "",
            "nope",
            "gen.temperate-forest.granite",
            "gen.temperate-forest.granite.00",
            "gen.temperate-forest.granite.11",
            "gen.temperate-forest.granite.05.x",
            "gen.x.granite.05",
        ] {
            assert!(builtin_palette(bad).is_none(), "{bad}");
        }
    }

    static S: NodeSpec = NodeSpec {
        params: &[
            ParamSpec::new("pal", "Palette", ParamKind::PaletteRef),
            ParamSpec::new(
                "range",
                "Range",
                ParamKind::Enum {
                    options: RANGE_OPTIONS,
                    default: "auto",
                },
            ),
            ratio("lo", "Low", 0.25),
            ratio("hi", "High", 0.75),
        ],
        ..NodeSpec::new("color.t", "T", "color")
    };

    #[test]
    fn range_modes_and_palette_params() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let raw = Params::defaults(S.params)
            .with("pal", ParamValue::PaletteRef(Some("nope".into())))
            .with("range", ParamValue::Enum("manual".into()));
        let mut b = MemBackend::new(&S, r).with_params(&raw).unwrap();
        let mut ctx = EvalCtx::new(&mut b);
        let m = RangeMode::from_params(ctx.p(), "range", "lo", "hi").unwrap();
        assert_eq!(m, RangeMode::Manual(0.25, 0.75));
        assert_eq!(m.resolve(&mut ctx, "x"), (0.25, 0.75));
        assert_eq!(RangeMode::World.resolve(&mut ctx, "x"), (0.0, 4096.0));
        // Auto without a context field: world heights and a notice
        assert_eq!(RangeMode::Auto.resolve(&mut ctx, "x"), (0.0, 4096.0));
        assert!(palette_param(&mut ctx, "pal").unwrap().is_none());
        assert_eq!(b.warnings().len(), 2);
        // Auto with a context field
        let coarse = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(64.0, 0, 0, 8, 8),
            |x, y, _| (x + y) as f32,
        );
        let mut b = MemBackend::new(&S, r).coarse_input("x", coarse);
        let mut ctx = EvalCtx::new(&mut b);
        assert_eq!(RangeMode::Auto.resolve(&mut ctx, "x"), (0.0, 14.0));
        assert_eq!(world_range(ctx.world()), (0.0, 4096.0));
    }

    #[test]
    fn land_heights_start_at_the_sea_and_give_low_hills_no_snow() {
        let range = |r, sea| land_range(r, sea, std::iter::empty());
        assert_eq!(range((-250.0, 730.0), 0.0), (0.0, 730.0));
        assert_eq!(range((-250.0, 90.0), 0.0), (0.0, 500.0));
        // no sea: the lowest ground is not a beach
        assert_eq!(range((1000.0, 3000.0), 0.0), (900.0, 3000.0));
        // all of it under water
        assert_eq!(range((-900.0, -100.0), 0.0), (-940.0, -100.0));
    }

    #[test]
    fn land_heights_give_a_high_plain_no_snow_and_keep_it_on_the_peaks() {
        // a mountain: little ground is high, the top of the range is the summit
        let mountain =
            (0..1000).map(|i| 2000.0 * terrane_core::ops::fmath::powi(i as f32 / 999.0, 4));
        let (lo, hi) = land_range((-10.0, 2000.0), 0.0, mountain);
        assert_eq!((lo, hi), (0.0, 2000.0));
        // a plain at 900 m with a valley: most of the ground is high
        let plain = (0..1000).map(|i| if i < 300 { i as f32 * 3.0 } else { 900.0 });
        let (lo, hi) = land_range((-10.0, 1000.0), 0.0, plain);
        assert!((900.0 - lo) / (hi - lo) <= 0.5, "{lo} {hi}");
    }
}
