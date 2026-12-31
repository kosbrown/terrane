//! `color.palette_map`: value to colour (plan 3.17). Halo (1 px in Natural mode, 0 otherwise).
//!
//! **Gradient mode.** `t = (value - low) / (high - low)` through the 1024-entry table of
//! [`crate::lut`]; the gradient is the chosen palette's, else the node's own Colors. The range is
//! Auto (smallest and largest value of the whole-world `value` input at the context resolution,
//! `ctx.coarse`, so every tile uses the same range), the world heights, or Manual.
//!
//! **Natural mode.** Soft class weights from altitude (`t`), slope (Horn gradient of `value` in
//! metres, 1 px halo) and the optional `flow` input; see [`crate::natural`]. The class colours
//! are the palette's swatch roles (missing roles, or no palette, from
//! [`DEFAULT_NATURAL_PALETTE`]).
//!
//! **Water.** The Salt water and Fresh water inputs paint the water over either mode, each in its
//! own colour ([`crate::common::paint_water`]).
//!
//! Action **Make palette** returns the colours in use as a user palette: the gradient in
//! Gradient mode; the eight role swatches and a gradient through them in Natural mode.

use crate::common::{
    DEFAULT_NATURAL_PALETTE, FRESH_WATER, HEIGHT_RANGE_OPTIONS, RangeMode, SALT_WATER, WATER_DEPTH,
    builtin_palette, color_field, fresh_water_color, full_depth, gradient_param, input_on, manual,
    number, opt_input_on, paint_water, palette_param, ratio, salt_water_color, unit_of, unit01,
};
use crate::lut::ColorLut;
use crate::natural::{ClassColors, NaturalSettings};
use terrane_color::{Gradient, Palette, Rgba, Swatch, SwatchRole};
use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::{ActionResult, ConformanceCfg, Node};
use terrane_core::ops::{fmath, gradient, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::spec::{
    ActionNeeds, ActionSpec, Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec,
};

const NATURAL: Cond = Cond::Is {
    param: "mode",
    value: CondValue::Enum("natural"),
};
const GRADIENT: Cond = Cond::Is {
    param: "mode",
    value: CondValue::Enum("gradient"),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Mode",
        ParamKind::Enum {
            options: &[("gradient", "Gradient"), ("natural", "Natural mode")],
            default: "gradient",
        },
    )
    .help("Gradient colours each value along one ramp. Natural mode picks rock, scree, soil, plants, sediment, sand and snow from height, slope and flow."),
    ParamSpec::new("palette", "Palette", ParamKind::PaletteRef).help(
        "A palette from the library. Gradient mode uses its ramp, Natural mode its swatch roles. None uses Colors.",
    ),
    ParamSpec::new("colors", "Colors", ParamKind::Gradient)
        .help("The ramp used when no palette is chosen.")
        .visible_when(GRADIENT),
    ParamSpec::new("reverse", "Reverse", ParamKind::Bool { default: false })
        .help("Run the ramp from high to low.")
        .visible_when(GRADIENT),
    ParamSpec::new(
        "range",
        "Range",
        ParamKind::Enum {
            options: HEIGHT_RANGE_OPTIONS,
            default: "auto",
        },
    )
    .help("Which values map to the two ends of the ramp. Auto uses the lowest and highest value of the whole world. Land heights starts at the sea level."),
    number("low", "Low", (-1e6, 1e6), (0.0, 1000.0), 0.0, Unit::None)
        .help("The value at the start of the ramp.")
        .visible_when(manual("range")),
    number("high", "High", (-1e6, 1e6), (1000.0, 4096.0), 4096.0, Unit::None)
        .help("The value at the end of the ramp.")
        .visible_when(manual("range")),
    ratio("snow_line", "Snow Line", 0.78)
        .group("Natural")
        .help("Snow lies above this part of the range (0 bottom, 1 top).")
        .visible_when(NATURAL)
        .mutation(0.1),
    ratio("tree_line", "Tree Line", 0.6)
        .group("Natural")
        .help("Plants grow below this part of the range.")
        .visible_when(NATURAL)
        .mutation(0.1),
    ratio("beach", "Beach", 0.03)
        .group("Natural")
        .help("Sand covers the lowest part of the range up to here.")
        .visible_when(NATURAL),
    number(
        "rock_slope",
        "Rock Slope",
        (5.0, 85.0),
        (30.0, 60.0),
        45.0,
        Unit::Degrees,
    )
    .group("Natural")
    .help("Bare rock shows on slopes steeper than this. Scree starts a little below it.")
    .visible_when(NATURAL)
    .mutation(0.1),
    number("stream", "Stream Strength", (0.0, 20.0), (0.0, 4.0), 2.0, Unit::None)
        .group("Natural")
        .help("How strongly the Flow input paints sediment. 0 ignores the flow.")
        .visible_when(NATURAL),
    ratio("softness", "Softness", 0.5)
        .group("Natural")
        .help("Width of the blends between classes.")
        .visible_when(NATURAL),
    number("ramp", "Ramp", (0.0, 0.5), (0.0, 0.25), 0.1, Unit::None)
        .group("Natural")
        .help("How much lighter each class gets from low to high ground.")
        .visible_when(NATURAL),
    salt_water_color(),
    fresh_water_color(),
    full_depth("Full depth").group("Water").help(
        "At this depth the water has its darkest color. It works when Water depth has a wire.",
    ),
];

static ACTIONS: &[ActionSpec] = &[ActionSpec {
    id: "make_palette",
    label: "Make palette",
    help: "Save the colours this node uses as a new palette.",
    needs: ActionNeeds::NOTHING,
}];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Turns values into colours. Gradient mode maps each value along a ramp; Natural mode \
           paints rock, scree, soil, plants, sediment, sand and snow from height, slope and flow.",
    tags: &["colorize"],
    params: PARAMS,
    actions: ACTIONS,
    inputs: &[
        InputSpec::new("value", "Value", PortKind::Scalar).combine(Combine::Choose),
        InputSpec::new("flow", "Flow", PortKind::Mask).optional(),
        InputSpec::new(SALT_WATER, "Salt water", PortKind::Mask).optional(),
        InputSpec::new(FRESH_WATER, "Fresh water", PortKind::Mask).optional(),
        InputSpec::new(WATER_DEPTH, "Water depth", PortKind::Scalar)
            .optional()
            .combine(Combine::Max),
    ],
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    locality: Locality::Halo,
    context_inputs: &["value"],
    cost: NodeCost {
        ns_per_px: 94.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 1,
    },
    ..NodeSpec::new("color.palette_map", "Palette Map", "color")
};

/// The mode of a Palette Map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Gradient,
    Natural(NaturalSettings),
}

impl Mode {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(match p.choice("mode")? {
            "natural" => Mode::Natural(NaturalSettings::from_params(p)?),
            _ => Mode::Gradient,
        })
    }
}

/// The gradient of Gradient mode: the palette's, else Colors; reversed when asked.
pub fn effective_gradient(p: &Params, palette: Option<&Palette>) -> Result<Gradient, NodeError> {
    let g = match palette {
        Some(pal) => pal.gradient.clone(),
        None => gradient_param(p, "colors")?,
    };
    Ok(if p.bool("reverse")? { g.reversed() } else { g })
}

/// The class colours of Natural mode.
pub fn effective_classes(palette: Option<&Palette>) -> ClassColors {
    let fallback = builtin_palette(DEFAULT_NATURAL_PALETTE);
    ClassColors::from_palette(palette, fallback.as_ref())
}

/// The order of the roles along the gradient of a palette made in Natural mode.
pub const NATURAL_RAMP: [SwatchRole; 8] = [
    SwatchRole::Sand,
    SwatchRole::Sediment,
    SwatchRole::DenseVegetation,
    SwatchRole::LowVegetation,
    SwatchRole::Soil,
    SwatchRole::Scree,
    SwatchRole::Rock,
    SwatchRole::Snow,
];

/// Make palette: the colours a node with params `p` (normalised) uses.
pub fn make_palette(p: &Params) -> Result<Palette, NodeError> {
    let chosen = p.palette_ref("palette")?.and_then(builtin_palette);
    let mut pal = match Mode::from_params(p)? {
        Mode::Gradient => {
            let g = effective_gradient(p, chosen.as_ref())?;
            let mut pal = Palette::new("user.palette-map", "Palette Map colours", g.clone());
            pal.swatches = g.stops().iter().map(|s| Swatch::new(s.color)).collect();
            pal
        }
        Mode::Natural(_) => {
            let c = effective_classes(chosen.as_ref());
            let rgba = |r: SwatchRole| Rgba::from_oklab(c.0[r.index()], 1.0).clamped();
            let g = Gradient::from_colors_even(&NATURAL_RAMP.map(rgba))
                .map_err(|e| NodeError::Failed(e.to_string()))?;
            let mut pal =
                Palette::new("user.palette-map-natural", "Palette Map natural colours", g);
            pal.swatches = SwatchRole::ALL
                .iter()
                .map(|&r| Swatch::with_role(rgba(r), r))
                .collect();
            pal.tags = vec!["terrain".into(), "natural".into()];
            pal
        }
    };
    // a stable id from the colours, so the same settings give the same palette
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for s in pal.gradient.stops() {
        for v in [s.pos, s.color.r, s.color.g, s.color.b, s.color.a] {
            h = (h ^ v.to_bits() as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    pal.id = format!("{}.{:08x}", pal.id, h as u32);
    pal.description = "Made by Palette Map.".into();
    pal.normalize()
        .map_err(|e| NodeError::Failed(e.to_string()))?;
    Ok(pal)
}

/// The Palette Map node.
pub struct PaletteMap;

impl Node for PaletteMap {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        let natural = matches!(p.choice("mode"), Ok("natural"));
        if natural && input == "value" { px } else { 0.0 }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let mode = Mode::from_params(ctx.p())?;
        let range = RangeMode::from_params(ctx.p(), "range", "low", "high")?;
        let (lo, hi) = range.resolve(ctx, "value");
        let palette = palette_param(ctx, "palette")?;
        let mut out = color_field(r);
        let w = r.w as usize;
        match mode {
            Mode::Gradient => {
                let lut = ColorLut::new(&effective_gradient(ctx.p(), palette.as_ref())?);
                let v = input_on(ctx, "value", &r)?;
                let src = v.data();
                let ch = v.channels as usize;
                par::for_rows_mut(&mut out, |rows, band| {
                    let start = rows.start as usize * w;
                    for (k, px) in band.chunks_exact_mut(4).enumerate() {
                        let x = src[(start + k) * ch];
                        px.copy_from_slice(&lut.sample(unit_of(x, lo, hi)));
                    }
                });
            }
            Mode::Natural(s) => {
                let classes = effective_classes(palette.as_ref());
                let src = ctx
                    .field("value")
                    .ok_or_else(|| NodeError::MissingInput("value".into()))?;
                let slope = gradient::slope(src, r)?;
                let v = input_on(ctx, "value", &r)?;
                let flow = opt_input_on(ctx, "flow", &r)?;
                ctx.cancelled()?;
                let (vs, ss) = (v.data(), slope.data());
                let vch = v.channels as usize;
                let fl = flow.as_ref().map(|f| (f.data(), f.channels as usize));
                par::for_rows_mut(&mut out, |rows, band| {
                    let start = rows.start as usize * w;
                    for (k, px) in band.chunks_exact_mut(4).enumerate() {
                        let i = start + k;
                        let alt = unit01(unit_of(vs[i * vch], lo, hi));
                        let g = ss[i];
                        let deg = if g.is_finite() {
                            fmath::atan(g) * (180.0 / std::f32::consts::PI)
                        } else {
                            90.0
                        };
                        let wet = fl.map_or(0.0, |(d, c)| unit01(d[i * c]));
                        let wts = s.weights(alt, deg, wet);
                        px.copy_from_slice(&classes.mix(&wts, alt, s.ramp));
                    }
                });
            }
        }
        ctx.cancelled()?;
        paint_water(ctx, &r, &mut out)?;
        ctx.set("color", out);
        Ok(())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        match id {
            "make_palette" => Ok(ActionResult::Palette(make_palette(ctx.p())?)),
            other => Err(NodeError::Contract(format!("unknown action `{other}`"))),
        }
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            // pointwise in Gradient mode, 3 x 3 window in Natural mode
            max_ns_per_px: Some(if cfg!(debug_assertions) { 200.0 } else { 100.0 }),
            ..ConformanceCfg::for_locality(Locality::Halo)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::needless_range_loop)]
    use super::*;
    use crate::lut::LUT_SIZE;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::params::{GradientStop as PStop, GradientValue, ParamValue};
    use terrane_core::region::Region;

    fn two_colour() -> ParamValue {
        ParamValue::Gradient(GradientValue {
            stops: vec![
                PStop {
                    pos: 0.0,
                    color: [1.0, 0.0, 0.0, 1.0],
                },
                PStop {
                    pos: 1.0,
                    color: [0.0, 0.0, 1.0, 1.0],
                },
            ],
        })
    }

    /// The water inputs paint the two colours over the palette; without a wire, or where there is
    /// no water, every pixel keeps its bits.
    #[test]
    fn salt_and_fresh_water_get_their_colours() {
        let r = Region::on_grid(1.0, 0, 0, 4, 1);
        let value = Field::from_fn(FieldKind::Scalar, r, |x, _, _| x as f32);
        let p = Params::defaults(PARAMS);
        let plain = run(&p, value.clone(), None, None);
        let mask = |a: [f32; 4]| Field::from_fn(FieldKind::Mask, r, move |x, _, _| a[x as usize]);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("value", value)
            .input(SALT_WATER, mask([1.0, 0.0, 0.0, 0.0]))
            .input(FRESH_WATER, mask([0.0, 1.0, 0.5, 0.0]));
        b.run(&PaletteMap).unwrap();
        let (o, q) = (
            b.output_field("color").unwrap(),
            plain.output_field("color").unwrap(),
        );
        let (salt, fresh) = (p.color(SALT_WATER).unwrap(), p.color(FRESH_WATER).unwrap());
        assert_eq!(o.data()[0..3], salt[0..3]);
        assert_eq!(o.data()[4..7], fresh[0..3]);
        for c in 0..3 {
            let half = 0.5 * (q.data()[8 + c] + fresh[c]);
            assert!((o.data()[8 + c] - half).abs() < 1e-6);
        }
        assert_eq!(o.data()[12..16], q.data()[12..16]);
    }

    /// With a depth, shallow water is lighter than the set colour and deep water is darker.
    #[test]
    fn the_depth_shades_the_water() {
        let r = Region::on_grid(1.0, 0, 0, 4, 1);
        let p = Params::defaults(PARAMS);
        let depth = [1.0, 30.0, 150.0, 900.0];
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("value", Field::filled(FieldKind::Scalar, r, 5.0))
            .input(FRESH_WATER, Field::filled(FieldKind::Mask, r, 1.0))
            .input(
                WATER_DEPTH,
                Field::from_fn(FieldKind::Scalar, r, move |x, _, _| depth[x as usize]),
            );
        b.run(&PaletteMap).unwrap();
        let o = b.output_field("color").unwrap();
        let green: Vec<f32> = o.data().chunks_exact(4).map(|px| px[1]).collect();
        assert!(green.windows(2).all(|w| w[1] < w[0]), "{green:?}");
        let set = p.color(FRESH_WATER).unwrap()[1];
        assert!(green[0] > set && green[3] < 0.5 * set, "{green:?} {set}");
    }

    fn run(p: &Params, value: Field, coarse: Option<Field>, flow: Option<Field>) -> MemBackend {
        let r = flow.as_ref().map_or(value.region, |f| f.region);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("value", value);
        if let Some(c) = coarse {
            b = b.coarse_input("value", c);
        }
        if let Some(f) = flow {
            b = b.input("flow", f);
        }
        b.run(&PaletteMap).unwrap();
        b
    }

    #[test]
    fn gradient_mode_maps_the_range_onto_the_ramp() {
        let r = Region::on_grid(1.0, 0, 0, 11, 1);
        let v = Field::from_fn(FieldKind::Scalar, r, |x, _, _| x as f32 * 10.0);
        let p = Params::defaults(PARAMS)
            .with("colors", two_colour())
            .with("range", ParamValue::Enum("manual".into()))
            .with("low", ParamValue::Float(0.0))
            .with("high", ParamValue::Float(100.0));
        let b = run(&p, v.clone(), None, None);
        let o = b.output_field("color").unwrap();
        let g = gradient_param(&p, "colors").unwrap();
        for x in 0..11 {
            let want = g.sample(x as f32 / 10.0);
            assert!((o.get(x, 0, 0).unwrap() - want.r).abs() <= 1.0 / 1024.0);
            assert!((o.get(x, 0, 2).unwrap() - want.b).abs() <= 1.0 / 1024.0);
        }
        // reversed
        let b = run(
            &p.clone().with("reverse", ParamValue::Bool(true)),
            v,
            None,
            None,
        );
        let o2 = b.output_field("color").unwrap();
        assert!((o2.get(0, 0, 2).unwrap() - 1.0).abs() < 1e-4);
        assert!((o.get(0, 0, 0).unwrap() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn auto_range_comes_from_the_coarse_input_and_is_the_same_in_every_tile() {
        // DoD: auto range identical across tiles.
        let world = Region::on_grid(4.0, 0, 0, 64, 64);
        let full = Field::from_fn(FieldKind::Height, world, |x, y, _| (x * 7 + y * 3) as f32);
        let coarse = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(16.0, 0, 0, 16, 16),
            |x, y, _| (x * 28 + y * 12) as f32 - 5.0,
        );
        let p = Params::defaults(PARAMS).with("colors", two_colour());
        let whole = run(&p, full.clone(), Some(coarse.clone()), None);
        let whole = whole.output_field("color").unwrap().clone();
        for (ix, iy) in [(0, 0), (17, 5), (40, 40)] {
            let t = Region::on_grid(4.0, ix, iy, 13, 9);
            let b = run(&p, full.crop(&t).unwrap(), Some(coarse.clone()), None);
            let o = b.output_field("color").unwrap();
            assert!(o.bits_eq(&whole.crop(&t).unwrap()));
        }
        // the range really is the coarse one: value -5 is the first colour
        let r = Region::on_grid(1.0, 0, 0, 1, 1);
        let b = run(
            &p,
            Field::filled(FieldKind::Height, r, -5.0),
            Some(coarse),
            None,
        );
        assert!((b.output_field("color").unwrap().get(0, 0, 0).unwrap() - 1.0).abs() < 1e-4);
        assert!(b.warnings().is_empty());
    }

    #[test]
    fn palette_gradient_replaces_colors() {
        let r = Region::on_grid(1.0, 0, 0, 5, 1);
        let v = Field::from_fn(FieldKind::Scalar, r, |x, _, _| x as f32 * 1024.0);
        let p = Params::defaults(PARAMS)
            .with(
                "palette",
                ParamValue::PaletteRef(Some(DEFAULT_NATURAL_PALETTE.into())),
            )
            .with("range", ParamValue::Enum("world".into()));
        let b = run(&p, v, None, None);
        let pal = builtin_palette(DEFAULT_NATURAL_PALETTE).unwrap();
        let o = b.output_field("color").unwrap();
        let want = pal.gradient.sample(0.5);
        assert!((o.get(2, 0, 1).unwrap() - want.g).abs() <= 1.0 / 1024.0);
        assert_eq!(LUT_SIZE, 1024);
    }

    #[test]
    fn natural_mode_paints_classes_by_slope_altitude_and_flow() {
        // west half flat and low, east half a steep ramp; one wet column
        let r = Region::on_grid(10.0, 0, 0, 40, 8);
        let pad = r.expand_px(1);
        let h = Field::from_fn(FieldKind::Height, pad, |x, _, _| {
            if x < 21 {
                1000.0
            } else {
                1000.0 + (x as f32 - 21.0) * 20.0
            }
        });
        let flow = Field::from_fn(FieldKind::Mask, r, |x, _, _| if x == 5 { 1.0 } else { 0.0 });
        let p = Params::defaults(PARAMS)
            .with("mode", ParamValue::Enum("natural".into()))
            .with("range", ParamValue::Enum("world".into()));
        let b = run(&p, h, None, Some(flow));
        let o = b.output_field("color").unwrap();
        assert!(o.all_finite());
        let c = effective_classes(None);
        let col = |role: SwatchRole| Rgba::from_oklab(c.0[role.index()], 1.0);
        let near = |x: u32, role: SwatchRole| {
            let want = col(role);
            let got = [
                o.get(x, 4, 0).unwrap(),
                o.get(x, 4, 1).unwrap(),
                o.get(x, 4, 2).unwrap(),
            ];
            ((got[0] - want.r).abs() + (got[1] - want.g).abs() + (got[2] - want.b).abs()) < 0.08
        };
        assert!(near(10, SwatchRole::DenseVegetation));
        assert!(near(5, SwatchRole::Sediment));
        assert!(near(35, SwatchRole::Rock)); // 63 degrees
        assert!(
            b.output_field("color")
                .unwrap()
                .data()
                .chunks(4)
                .all(|p| p[3] == 1.0)
        );
    }

    #[test]
    fn halo_only_in_natural_mode() {
        let g = Params::defaults(PARAMS);
        let n = g.clone().with("mode", ParamValue::Enum("natural".into()));
        assert_eq!(PaletteMap.halo_m(&g, 4.0, "value"), 0.0);
        assert_eq!(PaletteMap.halo_m(&n, 4.0, "value"), 4.0);
        assert_eq!(PaletteMap.halo_m(&n, 4.0, "flow"), 0.0);
    }

    #[test]
    fn make_palette_returns_the_colours_in_use() {
        let p = Params::defaults(PARAMS).with("colors", two_colour());
        let a = make_palette(&p).unwrap();
        assert_eq!(a.gradient, gradient_param(&p, "colors").unwrap());
        assert_eq!(a.swatches.len(), 2);
        assert_eq!(a.id, make_palette(&p).unwrap().id);
        assert!(a.id.starts_with("user.palette-map."));
        let n = make_palette(&p.clone().with("mode", ParamValue::Enum("natural".into()))).unwrap();
        assert_eq!(n.swatches.len(), 8);
        for r in SwatchRole::ALL {
            assert!(n.role(r).is_some());
        }
        assert_ne!(n.id, a.id);
        // through the node's action
        let r = Region::on_grid(1.0, 0, 0, 2, 2);
        let mut b = MemBackend::new(&SPEC, r).with_params(&p).unwrap();
        match b
            .run_action(&PaletteMap, "make_palette", Default::default(), None)
            .unwrap()
        {
            ActionResult::Palette(q) => assert_eq!(q, a),
            other => panic!("{other:?}"),
        }
        assert!(
            b.run_action(&PaletteMap, "nope", Default::default(), None)
                .is_err()
        );
    }
}
