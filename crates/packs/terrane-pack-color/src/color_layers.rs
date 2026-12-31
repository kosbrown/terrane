//! `color.color_layers`: layered texturing (plan 3.17). Pointwise, maskable.
//!
//! Starting from `base` (transparent when not connected), each layer `i` of the `layers`
//! inputs is blended over the result by its Blend mode, with coverage
//! `a = layer alpha * Opacity * mask_i` (`mask_i` = slot `i` of `layer_masks`, 1 when empty).
//! An empty slot keeps its number: without a wire in layer 1, layer 2 still has its own settings
//! and mask. Hidden layers are skipped; when any visible layer is Solo, only Solo layers are drawn. At
//! most [`MAX_LAYERS`] wired layers are used.
//!
//! Compositing (W3C compositing, straight alpha, linear RGB): with base colour `b`, base alpha
//! `ab` and layer colour `l`, the blended colour is `m = (1 - ab) l + ab B(b, l)`; the result
//! alpha is `ao = a + ab (1 - a)` and the colour `(a m + (1 - a) ab b) / ao` (0 when `ao` is 0).
//! On an opaque base this is `lerp(b, B(b, l), a)`.
//!
//! The evaluator works tile by tile, so in tiled mode only one tile of each layer is in memory.

use crate::common::{chan, color_field, on_region, opt_input_on, unit01};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::par;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Most layers one node blends.
pub const MAX_LAYERS: usize = 16;

/// The blend modes (id, label).
pub const BLEND_OPTIONS: &[(&str, &str)] = &[
    ("normal", "Normal"),
    ("multiply", "Multiply"),
    ("screen", "Screen"),
    ("overlay", "Overlay"),
    ("soft_light", "Soft Light"),
    ("add", "Add"),
    ("subtract", "Subtract"),
    ("darken", "Darken"),
    ("lighten", "Lighten"),
    ("difference", "Difference"),
];

/// How a layer's colour combines with the colour below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Normal,
    Multiply,
    Screen,
    Overlay,
    SoftLight,
    Add,
    Subtract,
    Darken,
    Lighten,
    Difference,
}

impl Blend {
    /// Every mode, in the order of [`BLEND_OPTIONS`].
    pub const ALL: [Blend; 10] = [
        Blend::Normal,
        Blend::Multiply,
        Blend::Screen,
        Blend::Overlay,
        Blend::SoftLight,
        Blend::Add,
        Blend::Subtract,
        Blend::Darken,
        Blend::Lighten,
        Blend::Difference,
    ];

    pub fn parse(s: &str) -> Result<Blend, NodeError> {
        BLEND_OPTIONS
            .iter()
            .position(|(id, _)| *id == s)
            .map(|i| Blend::ALL[i])
            .ok_or_else(|| NodeError::bad_param("blend", format!("unknown blend mode `{s}`")))
    }

    /// `B(b, l)` for one channel (both in 0..1 for the usual results).
    #[inline]
    pub fn apply(self, b: f32, l: f32) -> f32 {
        match self {
            Blend::Normal => l,
            Blend::Multiply => b * l,
            Blend::Screen => b + l - b * l,
            Blend::Overlay => {
                if b <= 0.5 {
                    2.0 * b * l
                } else {
                    1.0 - 2.0 * (1.0 - b) * (1.0 - l)
                }
            }
            // smooth soft light: (1 - 2l) b^2 + 2 l b
            Blend::SoftLight => (1.0 - 2.0 * l) * b * b + 2.0 * l * b,
            Blend::Add => (b + l).min(1.0),
            Blend::Subtract => (b - l).max(0.0),
            Blend::Darken => b.min(l),
            Blend::Lighten => b.max(l),
            Blend::Difference => (b - l).abs(),
        }
    }
}

/// Composite one layer pixel `l` with coverage `a` (0..1) over `out` (both straight RGBA).
#[inline]
pub fn composite(out: &mut [f32], l: [f32; 4], a: f32, mode: Blend) {
    if a <= 0.0 {
        return;
    }
    let ab = out[3];
    let ao = a + ab * (1.0 - a);
    if ao <= 0.0 {
        out[..4].copy_from_slice(&[0.0; 4]);
        return;
    }
    for c in 0..3 {
        let b = out[c];
        let m = (1.0 - ab) * l[c] + ab * mode.apply(b, l[c]);
        out[c] = (a * m + (1.0 - a) * ab * b) / ao;
    }
    out[3] = ao;
}

pub static ITEM: &[ParamSpec] = &[
    // PROPOSED word: docs/dev/v127/words.md (the help)
    ParamSpec::new("name", "Name", ParamKind::Text).help(
        "The name of the layer in the list. Without a name it is Layer 1, Layer 2 and so on.",
    ),
    ParamSpec::new(
        "blend",
        "Blend",
        ParamKind::Enum {
            options: BLEND_OPTIONS,
            default: "normal",
        },
    )
    .help("How the layer combines with the colours below it."),
    ParamSpec::float("opacity", "Opacity", 0.0, 1.0, 1.0).help("How much of the layer shows."),
    ParamSpec::new("visible", "Visible", ParamKind::Bool { default: true })
        .help("Hide the layer without removing it."),
    ParamSpec::new("solo", "Solo", ParamKind::Bool { default: false })
        .help("Show only the layers that have Solo on."),
];

static PARAMS: &[ParamSpec] = &[ParamSpec::new(
    "layers",
    "Layers",
    ParamKind::LayerList {
        item: ITEM,
        inputs: &["layers", "layer_masks"],
    },
)
.help("The colour layers, bottom first. Each has a mask, an opacity and a blend mode.")];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Stacks colour layers on a base colour. Each layer has its own mask, opacity and \
           blend mode; up to 16 layers.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("base", "Base", PortKind::Color)
            .optional()
            .combine(Combine::Own),
        InputSpec::new("layers", "Layers", PortKind::Color)
            .optional()
            .variadic(),
        InputSpec::new("layer_masks", "Layer Masks", PortKind::Mask)
            .optional()
            .variadic(),
    ],
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    locality: Locality::Pointwise,
    maskable: true,
    primary: Some(("base", "color")),
    tags: &["combine"],
    cost: NodeCost {
        ns_per_px: 22.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 1,
    },
    ..NodeSpec::new("color.color_layers", "Color Layers", "color")
};

/// The settings of one layer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerItem {
    pub blend: Blend,
    pub opacity: f32,
    pub visible: bool,
    pub solo: bool,
}

/// The item of layer `i` (defaults when the list is shorter).
pub fn item(list: &[Params], i: usize) -> Result<LayerItem, NodeError> {
    let p = match list.get(i) {
        Some(raw) => Params::normalize(ITEM, raw)?,
        None => Params::defaults(ITEM),
    };
    Ok(LayerItem {
        blend: Blend::parse(p.choice("blend")?)?,
        opacity: p.float32("opacity")?,
        visible: p.bool("visible")?,
        solo: p.bool("solo")?,
    })
}

/// The indices of the layers drawn: visible ones, only Solo ones when any visible layer is Solo.
pub fn drawn(items: &[LayerItem]) -> Vec<usize> {
    let any_solo = items.iter().any(|i| i.visible && i.solo);
    (0..items.len())
        .filter(|&k| items[k].visible && (!any_solo || items[k].solo))
        .collect()
}

/// A layer to draw: its settings, colour and optional mask, on the output region.
type DrawnLayer<'a> = (LayerItem, Cow<'a, Field>, Option<Cow<'a, Field>>);

/// The drawn layers (see [`drawn`]) with their masks, on `r`. `layers` has the wired slots with
/// their numbers, and `items` one entry for each of them.
fn drawn_layers_on<'a>(
    r: &Region,
    layers: &'a [(usize, Arc<Field>)],
    masks: &'a BTreeMap<usize, Arc<Field>>,
    items: &[LayerItem],
) -> Result<Vec<DrawnLayer<'a>>, NodeError> {
    let mut draw = Vec::new();
    for k in drawn(items) {
        let (slot, layer) = &layers[k];
        let l = on_region(layer, r)?;
        let m = match masks.get(slot) {
            Some(m) => Some(on_region(m, r)?),
            None => None,
        };
        draw.push((items[k], l, m));
    }
    Ok(draw)
}

/// The base colour on `r`: the `base` input (a non-colour base gives grey from channel 0), or
/// clear.
fn base_on(ctx: &EvalCtx, r: Region) -> Result<Field, NodeError> {
    Ok(match opt_input_on(ctx, "base", &r)? {
        Some(b) if b.channels == 4 => b.into_owned(),
        Some(b) => {
            let mut o = color_field(r);
            let ch = b.channels as usize;
            for (d, s) in o
                .data_mut()
                .chunks_exact_mut(4)
                .zip(b.data().chunks_exact(ch))
            {
                d.copy_from_slice(&[s[0], s[0], s[0], 1.0]);
            }
            o
        }
        None => color_field(r),
    })
}

/// Composites the layers over `out`, bottom first; a one- or two-channel layer is grey.
fn composite_layers(out: &mut Field, draw: &[DrawnLayer]) {
    let w = out.region.w as usize;
    par::for_rows_mut(out, |rows, band| {
        let start = rows.start as usize * w;
        for (k, px) in band.chunks_exact_mut(4).enumerate() {
            let i = start + k;
            for (it, l, m) in draw {
                let lc = l.channels as usize;
                let s = &l.data()[i * lc..(i + 1) * lc];
                let lp = if lc >= 3 {
                    [s[0], s[1], s[2], chan(s, 3, 1.0)]
                } else {
                    [s[0], s[0], s[0], 1.0]
                };
                let mv = m
                    .as_ref()
                    .map_or(1.0, |m| unit01(m.data()[i * m.channels as usize]));
                let a = unit01(lp[3]) * it.opacity * mv;
                composite(px, lp, a, it.blend);
            }
        }
    });
}

/// The Color Layers node.
pub struct ColorLayers;

impl Node for ColorLayers {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        // An empty slot keeps its number, so each layer keeps its own settings and mask.
        let mut layers: Vec<(usize, Arc<Field>)> = ctx.slot_fields("layers").into_iter().collect();
        let masks = ctx.slot_fields("layer_masks");
        if layers.len() > MAX_LAYERS {
            ctx.warn(format!(
                "{} layers connected: only the first {MAX_LAYERS} are used",
                layers.len()
            ));
        }
        let list = ctx.p().list("layers")?.to_vec();
        layers.truncate(MAX_LAYERS);
        let items: Vec<LayerItem> = layers
            .iter()
            .map(|(slot, _)| item(&list, *slot))
            .collect::<Result<_, _>>()?;
        let draw = drawn_layers_on(&r, &layers, &masks, &items)?;
        let mut out = base_on(ctx, r)?;
        ctx.cancelled()?;
        composite_layers(&mut out, &draw);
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
    use terrane_core::field::FieldKind;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    /// DoD: each blend mode unit-tested (analytic values on an opaque base).
    #[test]
    fn every_blend_mode() {
        let (b, l) = (0.25f32, 0.6f32);
        let want = [
            (Blend::Normal, 0.6),
            (Blend::Multiply, 0.15),
            (Blend::Screen, 0.25 + 0.6 - 0.15),
            (Blend::Overlay, 2.0 * 0.25 * 0.6),
            (Blend::SoftLight, (1.0 - 1.2) * 0.0625 + 2.0 * 0.6 * 0.25),
            (Blend::Add, 0.85),
            (Blend::Subtract, 0.0),
            (Blend::Darken, 0.25),
            (Blend::Lighten, 0.6),
            (Blend::Difference, 0.35),
        ];
        for (m, v) in want {
            assert!((m.apply(b, l) - v).abs() < 1e-6, "{m:?}");
        }
        // the other branches
        assert!((Blend::Overlay.apply(0.75, 0.5) - (1.0 - 2.0 * 0.25 * 0.5)).abs() < 1e-6);
        assert_eq!(Blend::Add.apply(0.8, 0.7), 1.0);
        assert!((Blend::Subtract.apply(0.8, 0.3) - 0.5).abs() < 1e-6);
        assert_eq!(Blend::SoftLight.apply(0.3, 0.5), 0.3);
        // identities: white multiply, black screen, black add, equal difference
        for x in [0.0, 0.3, 1.0] {
            assert_eq!(Blend::Multiply.apply(x, 1.0), x);
            assert_eq!(Blend::Screen.apply(x, 0.0), x);
            assert_eq!(Blend::Add.apply(x, 0.0), x);
            assert_eq!(Blend::Difference.apply(x, x), 0.0);
        }
        for (k, (id, _)) in BLEND_OPTIONS.iter().enumerate() {
            assert_eq!(Blend::parse(id).unwrap(), Blend::ALL[k]);
        }
        assert!(Blend::parse("hue").is_err());
    }

    #[test]
    fn compositing_with_alpha() {
        // opaque base: lerp
        let mut px = [0.2, 0.4, 0.6, 1.0];
        composite(&mut px, [1.0, 0.0, 0.0, 1.0], 0.5, Blend::Normal);
        for (g, w) in px.iter().zip([0.6, 0.2, 0.3, 1.0]) {
            assert!((g - w).abs() < 1e-6, "{px:?}");
        }
        // transparent base: the layer's colour with its coverage, any mode
        for m in Blend::ALL {
            let mut px = [0.0; 4];
            composite(&mut px, [0.3, 0.5, 0.7, 1.0], 0.4, m);
            assert!(
                (px[0] - 0.3).abs() < 1e-6 && (px[3] - 0.4).abs() < 1e-6,
                "{m:?}"
            );
        }
        // zero coverage leaves the pixel
        let mut px = [0.1, 0.2, 0.3, 0.4];
        composite(&mut px, [1.0; 4], 0.0, Blend::Multiply);
        assert_eq!(px, [0.1, 0.2, 0.3, 0.4]);
        // half-transparent base over half coverage
        let mut px = [1.0, 1.0, 1.0, 0.5];
        composite(&mut px, [0.0, 0.0, 0.0, 1.0], 0.5, Blend::Normal);
        assert!((px[3] - 0.75).abs() < 1e-6);
        assert!((px[0] - (0.5 * 0.5) / 0.75).abs() < 1e-6);
    }

    fn item_params(blend: &str, opacity: f64, visible: bool, solo: bool) -> Params {
        Params::defaults(ITEM)
            .with("blend", ParamValue::Enum(blend.into()))
            .with("opacity", ParamValue::Float(opacity))
            .with("visible", ParamValue::Bool(visible))
            .with("solo", ParamValue::Bool(solo))
    }

    #[test]
    fn visible_and_solo() {
        let it = |v, s| LayerItem {
            blend: Blend::Normal,
            opacity: 1.0,
            visible: v,
            solo: s,
        };
        assert_eq!(
            drawn(&[it(true, false), it(false, false), it(true, false)]),
            vec![0, 2]
        );
        assert_eq!(
            drawn(&[it(true, false), it(true, true), it(false, true)]),
            vec![1]
        );
        let list = vec![item_params("screen", 0.5, false, true)];
        let i = item(&list, 0).unwrap();
        assert_eq!(
            (i.blend, i.opacity, i.visible, i.solo),
            (Blend::Screen, 0.5, false, true)
        );
        assert_eq!(item(&list, 5).unwrap().blend, Blend::Normal);
    }

    #[test]
    fn node_stacks_layers_with_masks() {
        let r = Region::on_grid(1.0, 0, 0, 4, 2);
        let base = Field::from_fn(
            FieldKind::Color,
            r,
            |_, _, c| if c == 3 { 1.0 } else { 0.5 },
        );
        let red = Field::from_fn(FieldKind::Color, r, |_, _, c| {
            if c == 0 || c == 3 { 1.0 } else { 0.0 }
        });
        let grey = Field::from_fn(
            FieldKind::Color,
            r,
            |_, _, c| if c == 3 { 1.0 } else { 0.5 },
        );
        let mask = Field::from_fn(FieldKind::Mask, r, |x, _, _| if x < 2 { 1.0 } else { 0.0 });
        let list = ParamValue::List(vec![
            item_params("normal", 1.0, true, false),
            item_params("multiply", 1.0, true, false),
        ]);
        let p = Params::defaults(PARAMS).with("layers", list);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("base", base)
            .input("layers", red)
            .input("layers", grey)
            .input("layer_masks", mask);
        b.run(&ColorLayers).unwrap();
        let o = b.output_field("color").unwrap();
        // x < 2: red, then multiply by 0.5 -> (0.5, 0, 0)
        assert_eq!(&o.data()[0..4], &[0.5, 0.0, 0.0, 1.0]);
        // x >= 2: base 0.5 multiplied by 0.5 -> 0.25
        assert_eq!(&o.data()[8..12], &[0.25, 0.25, 0.25, 1.0]);
        // no inputs at all: transparent
        let mut b = MemBackend::new(&SPEC, r);
        b.run(&ColorLayers).unwrap();
        assert!(
            b.output_field("color")
                .unwrap()
                .data()
                .iter()
                .all(|v| *v == 0.0)
        );
    }
}
