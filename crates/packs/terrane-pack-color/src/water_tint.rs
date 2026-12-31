//! `color.water_tint`: tints all water bodies in one pass (plan 3.17). Pointwise, maskable.
//!
//! Per pixel with depth `d > 0` and a water type (the `water_type` input: 0 none, 1 river,
//! 2 lake, 3 sea, 4 salt lake, rounded; without it the Water Type setting), each channel follows
//! Beer-Lambert absorption on the way down and back up:
//!
//! `T = exp(-2 d (a + 3 turbidity) / clarity)`, `out = base T + W (1 - T)`,
//!
//! where `a` is the preset's absorption per metre and `W` its deep-water colour, shaded by the
//! depth (Depth Shading, [`crate::common::shade_at`]) and mixed towards silt by Turbidity. With
//! Depth Shading a little silt stays near the shore: deep water keeps its clear colour, and the
//! sea never gets darker than [`DARKEST_SEA`] of it, so that it stays blue. In the Shore Band
//! (depth below Shore Band metres) the water turns lighter
//! towards foam: `out = lerp(out, foam, Foam (1 - d / band)^2)`. Dry pixels and pixels of type
//! 0 keep their colour bit for bit; alpha is kept.

use crate::common::{
    FULL_DEPTH, depth_share, full_depth, input_on, number, opt_input_on, ratio, shade_at,
};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params, StartValue};
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// A water preset: absorption per metre and deep-water colour (linear RGB).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preset {
    pub absorb: [f32; 3],
    pub deep: [f32; 3],
}

impl Preset {
    /// Very clear water (Night Sea): its absorption alone shows some hundreds of metres of depth.
    fn grades_itself(&self) -> bool {
        self.absorb[0] < 0.05
    }
}

/// The presets (id, label, values).
pub const PRESETS: &[(&str, &str, Preset)] = &[
    (
        "clear",
        "Clear",
        Preset {
            absorb: [0.35, 0.09, 0.05],
            deep: [0.008, 0.05, 0.08],
        },
    ),
    (
        "alpine",
        "Alpine",
        Preset {
            absorb: [0.45, 0.12, 0.08],
            deep: [0.01, 0.08, 0.10],
        },
    ),
    (
        "tropical",
        "Tropical",
        Preset {
            absorb: [0.30, 0.05, 0.04],
            deep: [0.0, 0.17, 0.21],
        },
    ),
    (
        "ocean",
        "Deep ocean",
        Preset {
            absorb: [0.45, 0.07, 0.035],
            deep: [0.002, 0.02, 0.07],
        },
    ),
    (
        "murky",
        "Murky",
        Preset {
            absorb: [0.9, 0.7, 0.8],
            deep: [0.06, 0.07, 0.04],
        },
    ),
    (
        "glacial",
        "Glacial milk",
        Preset {
            absorb: [0.6, 0.4, 0.3],
            deep: [0.12, 0.22, 0.24],
        },
    ),
    (
        "peat",
        "Peat brown",
        Preset {
            absorb: [0.6, 0.9, 1.5],
            deep: [0.05, 0.025, 0.008],
        },
    ),
    // Map styles (design A.2): very clear water that turns a very dark blue, deep colour sRGB
    // (0, 14, 42), over some hundreds of metres. Over a dark blue sea floor it gives the
    // depth-graded sea of a map: lighter over a wide shelf, darkest far out (tuned on the
    // demo archipelago against the coast-distance bands of the reference analysis).
    (
        "night_sea",
        "Night Sea",
        Preset {
            absorb: [0.01, 0.0032, 0.0012],
            deep: [0.0, 0.0044, 0.0232],
        },
    ),
    // Map styles (design A.2): saturated bright fresh water, deep colour sRGB (37, 140, 224),
    // reached within a few metres.
    (
        "bright_lake",
        "Bright Lake",
        Preset {
            absorb: [1.2, 0.8, 0.6],
            deep: [0.0185, 0.262, 0.745],
        },
    ),
];

/// Colour of suspended silt (linear RGB).
pub const SILT: [f32; 3] = [0.20, 0.15, 0.09];
/// Colour of foam in the shore band (linear RGB).
pub const FOAM: [f32; 3] = [0.80, 0.85, 0.85];
/// The part of the deep-water colour that is left in the deepest sea and in other deep water, with
/// Depth Shading 1.
pub const DARKEST_SEA: f32 = 0.6;
const DARKEST_OTHER: f32 = 0.3;
/// The number of the sea in `water_type`.
const SEA: u8 = 3;
/// Extra absorption per metre at Turbidity 1.
pub const TURBID_ABSORB: f32 = 3.0;

const PRESET_OPTIONS: &[(&str, &str)] = &[
    ("clear", "Clear"),
    ("alpine", "Alpine"),
    ("tropical", "Tropical"),
    ("ocean", "Deep ocean"),
    ("murky", "Murky"),
    ("glacial", "Glacial milk"),
    ("peat", "Peat brown"),
    ("night_sea", "Night Sea"),
    ("bright_lake", "Bright Lake"),
];

const fn preset(id: &'static str, label: &'static str, default: &'static str) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Enum {
            options: PRESET_OPTIONS,
            default,
        },
    )
    .group("Presets")
}

static PARAMS: &[ParamSpec] = &[
    // A file without these values keeps the colours of the versions up to 1.1.7.
    preset("river", "Rivers", "clear")
        .help("The look of river water.")
        .start(StartValue::Enum("bright_lake")),
    preset("lake", "Lakes", "alpine")
        .help("The look of lake water.")
        .start(StartValue::Enum("bright_lake")),
    preset("sea", "Sea", "ocean").help("The look of sea water."),
    preset("salt_lake", "Salt lakes", "tropical").help("The look of salt lake water."),
    ParamSpec::new(
        "water_type",
        "Water Type",
        ParamKind::Enum {
            options: &[
                ("river", "River"),
                ("lake", "Lake"),
                ("sea", "Sea"),
                ("salt_lake", "Salt lake"),
            ],
            default: "lake",
        },
    )
    .help("The kind of water when the Water Type input is not connected."),
    number(
        "clarity",
        "Clarity",
        (0.05, 20.0),
        (0.3, 4.0),
        1.0,
        Unit::None,
    )
    .help("Higher values let you see deeper into the water.")
    .mutation(0.2),
    ratio("turbidity", "Turbidity", 0.1)
        .help("Mud and silt in the water: browner and less clear.")
        .mutation(0.2),
    number(
        "shore",
        "Shore Band",
        (0.0, 50.0),
        (0.0, 5.0),
        1.0,
        Unit::Metres,
    )
    .help("Water shallower than this turns lighter near the shore. 0 turns it off."),
    ratio("foam", "Foam", 0.3).help("How light the shore band gets."),
    ratio("depth_shading", "Depth Shading", 0.0)
        .help("Shallow water gets lighter and deep water gets darker. 0 turns it off.")
        .start(StartValue::Float(1.0)),
    full_depth("Full Depth").help("At this depth the water has its darkest color."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Tints rivers, lakes and the sea over a colour map in one pass. Deeper water is \
           darker and takes the colour of its preset; shallow water near the shore is lighter.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("color", "Color", PortKind::Color),
        InputSpec::new("water_depth", "Water Depth", PortKind::Scalar).combine(Combine::Max),
        InputSpec::new("water_type", "Water Type", PortKind::Scalar)
            .optional()
            .combine(Combine::One),
    ],
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    locality: Locality::Pointwise,
    maskable: true,
    primary: Some(("color", "color")),
    cost: NodeCost {
        ns_per_px: 7.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 1,
    },
    ..NodeSpec::new("color.water_tint", "Water Tint", "color")
};

/// The preset with id `id`.
pub fn preset_of(id: &str) -> Result<Preset, NodeError> {
    PRESETS
        .iter()
        .find(|(p, _, _)| *p == id)
        .map(|(_, _, v)| *v)
        .ok_or_else(|| NodeError::bad_param("preset", format!("unknown water preset `{id}`")))
}

/// The settings of a Water Tint node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TintSettings {
    /// River, lake, sea, salt lake.
    pub presets: [Preset; 4],
    /// 1 river, 2 lake, 3 sea, 4 salt lake when no type input is connected.
    pub default_type: u8,
    pub clarity: f32,
    pub turbidity: f32,
    pub shore: f32,
    pub foam: f32,
    /// 0 to 1: how much the depth changes the deep-water colour ([`shade_at`]).
    pub depth_shading: f32,
    pub full_depth: f32,
}

impl TintSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            presets: [
                preset_of(p.choice("river")?)?,
                preset_of(p.choice("lake")?)?,
                preset_of(p.choice("sea")?)?,
                preset_of(p.choice("salt_lake")?)?,
            ],
            default_type: match p.choice("water_type")? {
                "river" => 1,
                "sea" => 3,
                "salt_lake" => 4,
                _ => 2,
            },
            clarity: p.float32("clarity")?.max(0.05),
            turbidity: p.float32("turbidity")?.clamp(0.0, 1.0),
            shore: p.float32("shore")?.max(0.0),
            foam: p.float32("foam")?.clamp(0.0, 1.0),
            depth_shading: p.float32("depth_shading")?.clamp(0.0, 1.0),
            full_depth: p.float32(FULL_DEPTH)?.max(1.0),
        })
    }

    /// The water type of a `water_type` value (0 none, 1..4), rounded.
    #[inline]
    pub fn type_of(v: f32) -> u8 {
        if v.is_finite() {
            v.round().clamp(0.0, 4.0) as u8
        } else {
            0
        }
    }

    /// Tint one pixel `px` (RGBA) at depth `d` with water type `ty` (0 none).
    #[inline]
    pub fn tint(&self, px: &mut [f32], d: f32, ty: u8) {
        if d.is_nan() || d <= 0.0 || ty == 0 || !d.is_finite() {
            return;
        }
        let p = &self.presets[(ty - 1) as usize];
        let k = 2.0 * d / self.clarity;
        let band = if self.shore > 0.0 && d < self.shore {
            let f = 1.0 - d / self.shore;
            self.foam * f * f
        } else {
            0.0
        };
        let shading = if p.grades_itself() {
            0.0
        } else {
            self.depth_shading
        };
        let (shaded, silt) = if shading > 0.0 {
            let t = depth_share(d, self.full_depth);
            let darkest = if ty == SEA {
                DARKEST_SEA
            } else {
                DARKEST_OTHER
            };
            // much silt (Turbidity near 1) also reaches the deep water
            let clear = shading * t * (1.0 - self.turbidity);
            (shade_at(p.deep, t, darkest), self.turbidity * (1.0 - clear))
        } else {
            (p.deep, self.turbidity)
        };
        for c in 0..3 {
            let deep = p.deep[c] + (shaded[c] - p.deep[c]) * shading;
            let a = p.absorb[c] + TURBID_ABSORB * self.turbidity;
            let t = fmath::exp(-k * a);
            let w = deep + (SILT[c] - deep) * silt;
            let v = px[c] * t + w * (1.0 - t);
            px[c] = v + (FOAM[c] - v) * band;
        }
    }
}

/// The Water Tint node.
pub struct WaterTint;

impl Node for WaterTint {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = TintSettings::from_params(ctx.p())?;
        let mut out = input_on(ctx, "color", &r)?.into_owned();
        if out.channels != 4 {
            return Err(NodeError::Contract(
                "water_tint: `color` is not a colour field".into(),
            ));
        }
        let d = input_on(ctx, "water_depth", &r)?;
        let ty = opt_input_on(ctx, "water_type", &r)?;
        let (ds, dc) = (d.data(), d.channels as usize);
        let ts = ty.as_ref().map(|f| (f.data(), f.channels as usize));
        let w = r.w as usize;
        par::for_rows_mut(&mut out, |rows, band| {
            let start = rows.start as usize * w;
            for (k, px) in band.chunks_exact_mut(4).enumerate() {
                let i = start + k;
                let t = ts.map_or(s.default_type, |(v, c)| TintSettings::type_of(v[i * c]));
                s.tint(px, ds[i * dc], t);
            }
        });
        ctx.cancelled()?;
        ctx.set("color", out);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            max_ns_per_px: Some(if cfg!(debug_assertions) { 200.0 } else { 100.0 }),
            ..ConformanceCfg::for_locality(Locality::Pointwise)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::needless_range_loop)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    fn settings() -> TintSettings {
        TintSettings::from_params(&Params::defaults(PARAMS)).unwrap()
    }

    /// The settings of a node that the user adds now.
    fn new_node() -> TintSettings {
        let mut p = Params::defaults(PARAMS);
        for spec in PARAMS {
            p.set(spec.id, spec.new_value());
        }
        TintSettings::from_params(&p).unwrap()
    }

    /// A project of a version up to 1.1.7 has none of the new values: its colours stay.
    #[test]
    fn an_old_project_keeps_its_water_colours() {
        let old = settings();
        assert_eq!(old.presets[0], preset_of("clear").unwrap());
        assert_eq!(old.presets[1], preset_of("alpine").unwrap());
        assert_eq!(old.presets[2], preset_of("ocean").unwrap());
        assert_eq!(old.depth_shading, 0.0);
        let new = new_node();
        assert_eq!(new.presets[0], preset_of("bright_lake").unwrap());
        assert_eq!(new.presets[1], preset_of("bright_lake").unwrap());
        assert_eq!(new.depth_shading, 1.0);
    }

    #[test]
    fn beer_lambert_by_depth() {
        let s = TintSettings {
            presets: ["clear", "alpine", "ocean", "tropical"].map(|p| preset_of(p).unwrap()),
            turbidity: 0.0,
            shore: 0.0,
            ..settings()
        };
        let base = [0.5, 0.4, 0.3, 1.0];
        // dry and type 0 keep the colour
        for (d, t) in [(0.0, 2), (-3.0, 2), (f32::NAN, 2), (5.0, 0)] {
            let mut px = base;
            s.tint(&mut px, d, t);
            assert_eq!(px, base);
        }
        // analytic value at 2 m of lake (alpine)
        let mut px = base;
        s.tint(&mut px, 2.0, 2);
        let p = preset_of("alpine").unwrap();
        for c in 0..3 {
            let t = fmath::exp(-4.0 * p.absorb[c]);
            let want = base[c] * t + p.deep[c] * (1.0 - t);
            assert!((px[c] - want).abs() < 1e-5, "{c}");
        }
        assert_eq!(px[3], 1.0);
        // very deep water is the preset's deep colour; red goes first
        let mut px = base;
        s.tint(&mut px, 500.0, 3);
        let o = preset_of("ocean").unwrap();
        for c in 0..3 {
            assert!((px[c] - o.deep[c]).abs() < 1e-3);
        }
        let mut px = [1.0, 1.0, 1.0, 1.0];
        s.tint(&mut px, 3.0, 1);
        assert!(px[0] < px[1] && px[1] < px[2]);
        // clarity: clearer water lets more through
        let clear = TintSettings { clarity: 4.0, ..s };
        let mut a = base;
        let mut b = base;
        s.tint(&mut a, 3.0, 2);
        clear.tint(&mut b, 3.0, 2);
        assert!((b[0] - base[0]).abs() < (a[0] - base[0]).abs());
    }

    /// Deeper water is darker, from a pond to the ocean; at Full Depth it is darkest.
    #[test]
    fn deeper_water_is_darker() {
        let s = new_node();
        let blue = |d: f32, kind| {
            let mut px = [0.0, 0.0, 0.0, 1.0];
            s.tint(&mut px, d, kind);
            px[2]
        };
        for kind in 1..=4 {
            let v = [20.0, 60.0, 150.0, 400.0].map(|d| blue(d, kind));
            assert!(v.windows(2).all(|w| w[1] < 0.9 * w[0]), "{kind}: {v:?}");
            assert!(
                (blue(500.0, kind) - blue(5000.0, kind)).abs() < 1e-6,
                "{kind}"
            );
        }
    }

    /// The deepest sea of a new node is a clear dark blue: not black, not grey.
    #[test]
    fn the_deepest_sea_stays_blue() {
        for depth in [500.0, 4000.0] {
            let mut px = [0.5, 0.4, 0.3, 1.0];
            new_node().tint(&mut px, depth, SEA);
            let [r, g, b] = [0, 1, 2].map(|c| 255.0 * terrane_color::oklab::srgb_encode(px[c]));
            assert!((50.0..90.0).contains(&b), "{r} {g} {b}");
            assert!(b > 1.5 * g && g > 1.5 * r, "{r} {g} {b}");
        }
    }

    /// In a new node, fresh water (streams, lakes) is clearly lighter than salt water (sea, salt lakes).
    #[test]
    fn fresh_water_is_lighter_than_the_sea() {
        let deep = |kind| {
            let mut px = [0.5, 0.4, 0.3, 1.0];
            new_node().tint(&mut px, 300.0, kind);
            px
        };
        for (fresh, salt) in [(1, 3), (2, 3), (1, 4), (2, 4)] {
            assert!(deep(fresh)[2] > 1.5 * deep(salt)[2], "{fresh} {salt}");
        }
    }

    #[test]
    fn turbidity_and_shore_band() {
        let s = TintSettings {
            shore: 0.0,
            ..settings()
        };
        let muddy = TintSettings {
            turbidity: 1.0,
            ..s
        };
        let mut px = [0.5, 0.4, 0.3, 1.0];
        muddy.tint(&mut px, 100.0, 2);
        for c in 0..3 {
            assert!((px[c] - SILT[c]).abs() < 1e-4);
        }
        let shore = TintSettings {
            shore: 2.0,
            foam: 1.0,
            turbidity: 0.0,
            ..s
        };
        let mut px = [0.5, 0.4, 0.3, 1.0];
        shore.tint(&mut px, 1e-6, 2);
        for c in 0..3 {
            assert!((px[c] - FOAM[c]).abs() < 1e-3);
        }
        let mut deep = [0.5, 0.4, 0.3, 1.0];
        let mut plain = deep;
        shore.tint(&mut deep, 2.5, 2);
        TintSettings {
            shore: 0.0,
            ..shore
        }
        .tint(&mut plain, 2.5, 2);
        assert_eq!(deep, plain);
        assert_eq!(TintSettings::type_of(2.4), 2);
        assert_eq!(TintSettings::type_of(9.0), 4);
        assert_eq!(TintSettings::type_of(f32::NAN), 0);
        assert!(preset_of("x").is_err());
        assert_eq!(PRESETS.len(), PRESET_OPTIONS.len());
        assert_eq!(PRESETS.len(), 9);
        for ((a, b, _), (c, d)) in PRESETS.iter().zip(PRESET_OPTIONS) {
            assert_eq!((a, b), (c, d));
        }
    }

    #[test]
    fn map_style_presets_reach_their_deep_colours() {
        let sea = preset_of("night_sea").unwrap();
        let lake = preset_of("bright_lake").unwrap();
        let s = TintSettings {
            presets: [preset_of("clear").unwrap(), lake, sea, sea],
            turbidity: 0.0,
            shore: 0.0,
            ..settings()
        };
        // The dark blue sea floor of the Natural map style.
        let floor = [0.0003, 0.0185, 0.063, 1.0];
        let mut deep_sea = floor;
        s.tint(&mut deep_sea, 3000.0, 3);
        let mut deep_lake = [0.45, 0.37, 0.18, 1.0];
        s.tint(&mut deep_lake, 8.0, 2);
        for c in 0..3 {
            assert!((deep_sea[c] - sea.deep[c]).abs() < 1e-3, "sea {c}");
            assert!((deep_lake[c] - lake.deep[c]).abs() < 2e-3, "lake {c}");
        }
        // The sea darkens slowly: over the shelf it is still near the floor colour, some
        // hundreds of metres down it is near the deep colour.
        let mut shelf = floor;
        s.tint(&mut shelf, 20.0, 3);
        let mut open_sea = floor;
        s.tint(&mut open_sea, 300.0, 3);
        assert!(shelf[2] > open_sea[2] && open_sea[2] > deep_sea[2]);
        assert!(shelf[2] > 0.8 * floor[2]);
    }

    #[test]
    fn node_tints_by_type_input() {
        let r = Region::on_grid(1.0, 0, 0, 4, 1);
        let base = Field::filled(FieldKind::Color, r, 0.5);
        let depth = Field::from_fn(FieldKind::Scalar, r, |x, _, _| x as f32);
        let ty = Field::from_fn(
            FieldKind::Scalar,
            r,
            |x, _, _| if x == 3 { 0.0 } else { 3.0 },
        );
        let p = Params::defaults(PARAMS).with("shore", ParamValue::Float(0.0));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("color", base)
            .input("water_depth", depth)
            .input("water_type", ty);
        b.run(&WaterTint).unwrap();
        let o = b.output_field("color").unwrap();
        assert_eq!(&o.data()[0..4], &[0.5; 4]); // dry
        assert!(o.get(1, 0, 0).unwrap() < 0.5);
        assert_eq!(&o.data()[12..16], &[0.5; 4]); // type 0
        let s = TintSettings::from_params(&p).unwrap();
        let mut want2 = [0.5f32; 4];
        s.tint(&mut want2, 2.0, 3);
        assert_eq!(&o.data()[8..12], &want2);
    }
}
