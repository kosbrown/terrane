//! `compose.layer_stack` (Layer Stack): builds a terrain from layers (plan 3.8, construction).
//!
//! Inputs: `base` (optional; zero when not connected) and the two parallel variadic inputs
//! `layers` (Height) and `layer_masks` (Mask), with one `LayerList` parameter over both:
//! slot `i` of each belongs to item `i`, also when a slot below it is empty (items missing from the list use the item
//! defaults). Starting from the base, the layers are applied in list order (the first item is
//! the bottom layer):
//!
//! ```text
//! L = z_scale * layer(q) + z_offset          q = the layer's inverse transform of the pixel
//! a = opacity * mask(q) * coverage(q)        mask 1 when the slot is empty; coverage < 1 only for Cut
//! v = v + (blend(v, L, k) - v) * a
//! ```
//!
//! The mask moves with its layer. A hidden layer is skipped; when any layer is solo, only the
//! solo layers are applied. Outputs: `height` and `coverage_0..7`, the `a` of the first eight
//! layers (0 for a skipped or missing layer).
//!
//! Pull: `input_regions` declares `base` on the output region and, for `layers` and
//! `layer_masks`, the bounding box of every applied layer's inverse-transformed region (the
//! contract has one region per input, shared by all its slots). All layers are read on one
//! level: the level of the smallest scale of any applied layer ([`xform::lod_for_scale`]), and
//! when any applied layer is moved, never finer than the level at which the world is 8192
//! pixels wide ([`xform::world_lod`]; plan: rotated layers above 8K are read at 8K). This
//! bounds the box over layers that lie far apart.

use crate::common::{Cancel, fetch_opt, metres, mix, number};
use crate::xform::{
    self, EDGE_OPTIONS, EdgeMode, FILTER_OPTIONS, Filter, Grid, Sampler, Xform, pixel_centre,
};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{InputPlan, InputRequest, Node};
use terrane_core::ops::par;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// Number of `coverage_*` outputs.
pub const COVERAGE_OUTPUTS: usize = 8;

/// How a layer is combined with the stack below it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Replace,
    Add,
    Subtract,
    Max,
    Min,
    SmoothMax,
    SmoothMin,
    Multiply,
}

/// Options of the item parameter `mode`: `(id, label)`.
pub const BLEND_OPTIONS: &[(&str, &str)] = &[
    ("replace", "Replace"),
    ("add", "Add"),
    ("subtract", "Subtract"),
    ("max", "Max"),
    ("min", "Min"),
    ("smooth_max", "Smooth max"),
    ("smooth_min", "Smooth min"),
    ("multiply", "Multiply"),
];

impl Blend {
    /// The mode of an option id.
    pub fn parse(s: &str) -> Result<Blend, NodeError> {
        Ok(match s {
            "replace" => Blend::Replace,
            "add" => Blend::Add,
            "subtract" => Blend::Subtract,
            "max" => Blend::Max,
            "min" => Blend::Min,
            "smooth_max" => Blend::SmoothMax,
            "smooth_min" => Blend::SmoothMin,
            "multiply" => Blend::Multiply,
            o => return Err(NodeError::bad_param("mode", format!("unknown mode `{o}`"))),
        })
    }

    /// The layer `l` combined with the value `v` below it; `k` is the width of the smooth
    /// modes in metres (0 gives the sharp max or min).
    #[inline]
    pub fn apply(self, v: f32, l: f32, k: f32) -> f32 {
        match self {
            Blend::Replace => l,
            Blend::Add => v + l,
            Blend::Subtract => v - l,
            Blend::Max => v.max(l),
            Blend::Min => v.min(l),
            Blend::Multiply => v * l,
            Blend::SmoothMax => {
                if k <= 0.0 {
                    return v.max(l);
                }
                let h = (0.5 + 0.5 * (l - v) / k).clamp(0.0, 1.0);
                mix(v, l, h) + k * h * (1.0 - h)
            }
            Blend::SmoothMin => {
                if k <= 0.0 {
                    return v.min(l);
                }
                let h = (0.5 - 0.5 * (l - v) / k).clamp(0.0, 1.0);
                mix(v, l, h) - k * h * (1.0 - h)
            }
        }
    }
}

/// The parameters of one layer (the `LayerList` item).
pub static ITEM: &[ParamSpec] = &[
    ParamSpec::new("name", "Name", ParamKind::Text).help("A name for the layer. Only a label."),
    ParamSpec::new("visible", "Visible", ParamKind::Bool { default: true })
        .help("Off skips the layer."),
    ParamSpec::new("solo", "Solo", ParamKind::Bool { default: false })
        .help("When any layer is solo, only the solo layers are used."),
    ParamSpec::new(
        "mode",
        "Blend mode",
        ParamKind::Enum {
            options: BLEND_OPTIONS,
            default: "add",
        },
    )
    .help(
        "How the layer meets the layers below. Add raises, Subtract cuts, Max keeps the higher, \
         Min the lower, Replace puts the layer on top, Multiply scales the height below. The \
         smooth modes round the seam. Multiply uses the metres of the layer as a factor, so use \
         a very small Z scale.",
    ),
    ParamSpec::float("opacity", "Opacity", 0.0, 1.0, 1.0)
        .help("How much of the layer is used. 0 hides it.")
        .mutation(0.1),
    metres("k", "Smoothness", (0.0, 10_000.0), (0.0, 500.0), 50.0)
        .help("Width of the rounded seam of Smooth max and Smooth min, in metres.")
        .mutation(0.2),
    ParamSpec::new("transform", "Transform", ParamKind::Transform2D).help(
        "Move, turn and scale the layer and its mask. It turns and scales about the world \
         centre.",
    ),
    number("z_scale", "Z scale", (-100.0, 100.0), (0.0, 2.0), 1.0)
        .help("Multiplies the layer height.")
        .mutation(0.1),
    metres(
        "z_offset",
        "Z offset",
        (-100_000.0, 100_000.0),
        (-1000.0, 1000.0),
        0.0,
    )
    .help("Adds this many metres to the layer height.")
    .mutation(0.1),
    ParamSpec::new(
        "edge",
        "Edge",
        ParamKind::Enum {
            options: EDGE_OPTIONS,
            default: "extend",
        },
    )
    .help(
        "What the layer shows where it leaves the world. Extend reads the source there. Clamp \
         repeats the edge. Mirror reflects it. Wrap repeats the whole world. Cut ends the layer \
         at the world edge.",
    ),
];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "layers",
        "Layers",
        ParamKind::LayerList {
            item: ITEM,
            inputs: &["layers", "layer_masks"],
        },
    )
    .help(
        "One entry per connected layer. The first entry is the bottom layer. Each layer has \
         its own blend mode, opacity, placement and height scale.",
    ),
    ParamSpec::new(
        "filter",
        "Filter",
        ParamKind::Enum {
            options: FILTER_OPTIONS,
            default: "bicubic",
        },
    )
    .help("How moved layers are read between pixels. Bicubic is smooth."),
];

static OUTPUTS: &[OutputSpec] = &[
    OutputSpec::new("height", "Height", PortKind::Height),
    OutputSpec::new("coverage_0", "Coverage 1", PortKind::Mask),
    OutputSpec::new("coverage_1", "Coverage 2", PortKind::Mask),
    OutputSpec::new("coverage_2", "Coverage 3", PortKind::Mask),
    OutputSpec::new("coverage_3", "Coverage 4", PortKind::Mask),
    OutputSpec::new("coverage_4", "Coverage 5", PortKind::Mask),
    OutputSpec::new("coverage_5", "Coverage 6", PortKind::Mask),
    OutputSpec::new("coverage_6", "Coverage 7", PortKind::Mask),
    OutputSpec::new("coverage_7", "Coverage 8", PortKind::Mask),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Builds a terrain from layers. Connect height layers and, if you like, a mask for each. \
           Every layer can be moved, turned, scaled and blended in its own way. The Coverage \
           outputs give the strength of each of the first eight layers: its opacity, its mask and \
           its Cut edge.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("base", "Base", PortKind::Height)
            .optional()
            .combine(Combine::Own),
        InputSpec::new("layers", "Layers", PortKind::Height)
            .optional()
            .variadic(),
        InputSpec::new("layer_masks", "Layer masks", PortKind::Mask)
            .optional()
            .variadic(),
    ],
    outputs: OUTPUTS,
    locality: Locality::Pull,
    primary: Some(("base", "height")),
    tags: &["combine"],
    cost: NodeCost {
        ns_per_px: 540.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 10,
    },
    ..NodeSpec::new("compose.layer_stack", "Layer Stack", "Compose")
};

/// One layer's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layer {
    pub visible: bool,
    pub solo: bool,
    pub mode: Blend,
    pub opacity: f32,
    pub k: f32,
    pub xform: Xform,
    pub z_scale: f32,
    pub z_offset: f32,
    pub edge: EdgeMode,
}

impl Layer {
    /// Item `i` of `list` (the item defaults when the list is shorter).
    pub fn item(list: &[Params], i: usize, w: &WorldInfo) -> Result<Layer, NodeError> {
        let p = match list.get(i) {
            Some(raw) => Params::normalize(ITEM, raw)?,
            None => Params::defaults(ITEM),
        };
        Ok(Layer {
            visible: p.bool("visible")?,
            solo: p.bool("solo")?,
            mode: Blend::parse(p.choice("mode")?)?,
            opacity: p.float32("opacity")?,
            k: p.float32("k")?,
            xform: Xform::new(&p.transform2d("transform")?, w, "layers")?,
            z_scale: p.float32("z_scale")?,
            z_offset: p.float32("z_offset")?,
            edge: EdgeMode::parse(p.choice("edge")?, "layers")?,
        })
    }
}

/// The settings of a stack: the listed layers, the default layer of unlisted slots, the filter.
#[derive(Clone, Debug, PartialEq)]
pub struct Stack {
    pub listed: Vec<Layer>,
    pub default: Layer,
    pub filter: Filter,
    any_solo: bool,
}

impl Stack {
    /// Read the parameters.
    pub fn new(p: &Params, w: &WorldInfo) -> Result<Stack, NodeError> {
        let list = p.list("layers")?;
        let listed = (0..list.len())
            .map(|i| Layer::item(list, i, w))
            .collect::<Result<Vec<_>, _>>()?;
        let any_solo = listed.iter().any(|l| l.solo);
        Ok(Stack {
            listed,
            default: Layer::item(&[], 0, w)?,
            filter: Filter::parse(p.choice("filter")?, "filter")?,
            any_solo,
        })
    }

    /// Layer of slot `i`.
    pub fn layer(&self, i: usize) -> &Layer {
        self.listed.get(i).unwrap_or(&self.default)
    }

    /// True when `l` is applied.
    pub fn applied(&self, l: &Layer) -> bool {
        if self.any_solo { l.solo } else { l.visible }
    }

    /// Every layer a slot can have: the listed ones and the default.
    fn candidates(&self) -> impl Iterator<Item = &Layer> {
        self.listed
            .iter()
            .chain(std::iter::once(&self.default))
            .filter(|l| self.applied(l))
    }

    /// The source grid and the region `layers` and `layer_masks` are read on for `out`.
    pub fn plan(&self, out: Region, w: &WorldInfo) -> (Grid, Region) {
        let s = self
            .candidates()
            .map(|l| l.xform.min_scale())
            .fold(1.0f64, f64::min);
        let mut lod = xform::lod_for_scale(s);
        if self.candidates().any(|l| !l.xform.is_identity()) {
            lod = lod.max(xform::world_lod(w, out.px));
        }
        let grid = Grid::new(w, out.px * f64::from(1u32 << lod));
        let region = self
            .candidates()
            .map(|l| xform::source_region(&l.xform, out, &grid, l.edge))
            .reduce(|a, b| xform::union(&a, &b))
            .unwrap_or_else(|| {
                xform::source_region(&Xform::identity(w), out, &grid, EdgeMode::Extend)
            });
        (grid, region)
    }
}

/// One applied layer ready to sample.
pub struct LayerInput<'a> {
    pub layer: Layer,
    /// Output index (`coverage_<slot>` when below 8).
    pub slot: usize,
    pub height: Sampler<'a>,
    pub mask: Option<Sampler<'a>>,
}

/// The stack on `out`: `height` and the coverage of slots `0..8`.
pub fn composite(
    base: Option<&Field>,
    layers: &[LayerInput],
    out: Region,
    cancel: &Cancel,
) -> Result<(Field, Vec<Field>), NodeError> {
    let mut height = match base {
        Some(b) => b.crop(&out)?,
        None => Field::new(FieldKind::Height, out),
    };
    let mut cov: Vec<Field> = (0..COVERAGE_OUTPUTS)
        .map(|_| Field::new(FieldKind::Mask, out))
        .collect();
    let [ox, oy] = out.world_px();
    let w = out.w as usize;
    {
        let mut outs: Vec<&mut Field> =
            std::iter::once(&mut height).chain(cov.iter_mut()).collect();
        par::for_rows_mut_n(&mut outs, |rows, vals| {
            if cancel.is_set() {
                return;
            }
            for (j, y) in rows.enumerate() {
                for x in 0..w {
                    let i = j * w + x;
                    let p = pixel_centre(ox + x as i64, oy + i64::from(y), out.px);
                    let mut v = vals[0][i];
                    for li in layers {
                        let l = &li.layer;
                        let q = l.xform.source(p);
                        let t = li.height.taps(q);
                        let h = li.height.read(&t, 0) * l.z_scale + l.z_offset;
                        let m = match &li.mask {
                            None => 1.0,
                            Some(m) if m.same_layout(&li.height) => m.read(&t, 0),
                            Some(m) => m.sample(q, 0),
                        }
                        .clamp(0.0, 1.0);
                        let a = (l.opacity * m * li.height.coverage(q)).clamp(0.0, 1.0);
                        v = mix(v, l.mode.apply(v, h, l.k), a);
                        if li.slot < COVERAGE_OUTPUTS {
                            vals[1 + li.slot][i] = a;
                        }
                    }
                    vals[0][i] = v;
                }
            }
        });
    }
    if cancel.is_set() {
        return Err(NodeError::Cancelled);
    }
    Ok((height, cov))
}

/// The Layer Stack node.
pub struct LayerStack;

impl Node for LayerStack {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        match Stack::new(p, w) {
            Ok(s) => {
                let (_, r) = s.plan(out, w);
                let lod = crate::placement::level_of(r.px, out.px);
                InputPlan::Explicit(vec![
                    InputRequest {
                        input: "base",
                        region: out,
                        lod: 0,
                    },
                    InputRequest {
                        input: "layers",
                        region: r,
                        lod,
                    },
                    InputRequest {
                        input: "layer_masks",
                        region: r,
                        lod,
                    },
                ])
            }
            // Bad params: eval reports them.
            Err(_) => InputPlan::FromHalo,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let p = ctx.p().clone();
        eval_with(ctx, &p)
    }
}

/// [`LayerStack`]'s eval with the parameters `p` (normalised) instead of `ctx.p()`.
pub fn eval_with(ctx: &mut EvalCtx, p: &Params) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let out = ctx.region();
    let stack = Stack::new(p, ctx.world())?;
    let (grid, r) = stack.plan(out, ctx.world());
    let base = fetch_opt(ctx, "base", out)?;
    // An empty slot keeps its number, so each layer keeps its own settings, mask and Coverage.
    let fields = ctx.slot_fields("layers");
    let masks = ctx.slot_fields("layer_masks");
    for f in fields.values().chain(masks.values()) {
        if !f.region.contains_region(&r) {
            return Err(NodeError::Contract(format!(
                "compose.layer_stack: a layer on {:?} does not cover {r:?}",
                f.region
            )));
        }
    }
    let mut inputs = Vec::with_capacity(fields.len());
    for (&slot, f) in &fields {
        let layer = *stack.layer(slot);
        if !stack.applied(&layer) {
            continue;
        }
        inputs.push(LayerInput {
            layer,
            slot,
            height: Sampler::new(f, grid, layer.edge, stack.filter)?,
            mask: masks
                .get(&slot)
                .map(|m| Sampler::new(m, grid, layer.edge, stack.filter))
                .transpose()?,
        });
    }
    let cancel = Cancel::of(ctx);
    let (height, cov) = composite(base.as_deref(), &inputs, out, &cancel)?;
    ctx.cancelled()?;
    ctx.set("height", height);
    for (o, f) in OUTPUTS[1..].iter().zip(cov) {
        ctx.set(o.id, f);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;
    use terrane_core::params::{ParamValue, Transform2D};

    fn item(set: &[(&str, ParamValue)]) -> Params {
        let mut p = Params::defaults(ITEM);
        for (k, v) in set {
            p.set(*k, v.clone());
        }
        p
    }

    fn e(s: &str) -> ParamValue {
        ParamValue::Enum(s.into())
    }

    #[test]
    fn every_blend_mode() {
        let (v, l) = (10.0f32, 4.0f32);
        assert_eq!(Blend::Replace.apply(v, l, 0.0), 4.0);
        assert_eq!(Blend::Add.apply(v, l, 0.0), 14.0);
        assert_eq!(Blend::Subtract.apply(v, l, 0.0), 6.0);
        assert_eq!(Blend::Max.apply(v, l, 0.0), 10.0);
        assert_eq!(Blend::Min.apply(v, l, 0.0), 4.0);
        assert_eq!(Blend::Multiply.apply(v, l, 0.0), 40.0);
        // smooth modes: sharp with k = 0 or far from the seam, rounded at it
        assert_eq!(Blend::SmoothMax.apply(v, l, 0.0), 10.0);
        assert_eq!(Blend::SmoothMin.apply(v, l, 0.0), 4.0);
        assert_eq!(Blend::SmoothMax.apply(v, l, 2.0), 10.0);
        assert_eq!(Blend::SmoothMin.apply(v, l, 2.0), 4.0);
        assert_eq!(Blend::SmoothMax.apply(5.0, 5.0, 4.0), 6.0);
        assert_eq!(Blend::SmoothMin.apply(5.0, 5.0, 4.0), 4.0);
        for i in 0..200 {
            let d = -10.0 + 0.1 * i as f32;
            let sm = Blend::SmoothMax.apply(0.0, d, 3.0);
            let sn = Blend::SmoothMin.apply(0.0, d, 3.0);
            assert!(sm >= d.max(0.0) - 1e-5 && sm <= d.max(0.0) + 0.75 + 1e-5);
            assert!(sn <= d.min(0.0) + 1e-5 && sn >= d.min(0.0) - 0.75 - 1e-5);
            // symmetric in the two arguments
            assert!((sm - Blend::SmoothMax.apply(d, 0.0, 3.0)).abs() < 1e-5);
            assert!((sn - Blend::SmoothMin.apply(d, 0.0, 3.0)).abs() < 1e-5);
        }
        for (id, _) in BLEND_OPTIONS {
            assert!(Blend::parse(id).is_ok());
        }
        assert!(Blend::parse("nope").is_err());
    }

    fn run_stack(
        list: Vec<Params>,
        base: Option<f32>,
        layers: &[f32],
        masks: &[f32],
        out: Region,
    ) -> MemBackend {
        let w = WorldInfo::default();
        let p = Params::defaults(PARAMS).with("layers", ParamValue::List(list));
        let plan = plan_inputs(&LayerStack, &p, out, &w);
        let r = plan[1].region;
        let mut b = MemBackend::new(&SPEC, out)
            .with_params(&p)
            .unwrap()
            .declare_plan(&LayerStack);
        if let Some(v) = base {
            b = b.fetch_source("base", Field::filled(FieldKind::Height, out, v));
        }
        for v in layers {
            b = b.input("layers", Field::filled(FieldKind::Height, r, *v));
        }
        for v in masks {
            b = b.input("layer_masks", Field::filled(FieldKind::Mask, r, *v));
        }
        b.run(&LayerStack).unwrap();
        b
    }

    fn all(b: &MemBackend, id: &str) -> f32 {
        let f = b.output_field(id).unwrap();
        let v = f.data()[0];
        assert!(f.data().iter().all(|x| (x - v).abs() < 1e-4), "{id}");
        v
    }

    #[test]
    fn layers_apply_in_order_with_masks_and_opacity() {
        let out = Region::on_grid(16.0, 10, 10, 8, 8);
        let list = vec![
            item(&[("mode", e("add"))]),
            item(&[("mode", e("replace")), ("opacity", ParamValue::Float(0.25))]),
        ];
        let b = run_stack(list, Some(10.0), &[5.0, 100.0], &[0.5], out);
        // layer 0: 10 + 5 * 0.5 = 12.5; layer 1 (no mask): 12.5 + (100 - 12.5) * 0.25
        let want = 12.5 + (100.0 - 12.5) * 0.25;
        assert!((all(&b, "height") - want).abs() < 1e-3);
        assert_eq!(all(&b, "coverage_0"), 0.5);
        assert_eq!(all(&b, "coverage_1"), 0.25);
        assert_eq!(all(&b, "coverage_2"), 0.0);
    }

    #[test]
    fn hidden_solo_and_unlisted_layers() {
        let out = Region::on_grid(16.0, 0, 0, 4, 4);
        // hidden layer skipped; the third slot has no item and uses the defaults (add)
        let list = vec![
            item(&[("visible", ParamValue::Bool(false))]),
            item(&[("mode", e("max"))]),
        ];
        let b = run_stack(list, None, &[50.0, 20.0, 3.0], &[], out);
        assert!((all(&b, "height") - 23.0).abs() < 1e-4);
        assert_eq!(all(&b, "coverage_0"), 0.0);
        // solo: only the solo layer
        let list = vec![
            item(&[("solo", ParamValue::Bool(true)), ("mode", e("subtract"))]),
            item(&[]),
        ];
        let b = run_stack(list, Some(10.0), &[4.0, 100.0, 100.0], &[], out);
        assert!((all(&b, "height") - 6.0).abs() < 1e-4);
        assert_eq!(all(&b, "coverage_1"), 0.0);
    }

    #[test]
    fn z_scale_and_offset() {
        let out = Region::on_grid(16.0, 0, 0, 4, 4);
        let list = vec![item(&[
            ("z_scale", ParamValue::Float(3.0)),
            ("z_offset", ParamValue::Float(-1.0)),
        ])];
        let b = run_stack(list, Some(0.0), &[2.0], &[], out);
        assert!((all(&b, "height") - 5.0).abs() < 1e-4);
    }

    #[test]
    fn cut_layer_has_no_coverage_outside_the_world() {
        let out = Region::on_grid(64.0, 0, 100, 256, 2);
        let t = Transform2D {
            translate: [8192.0, 0.0],
            ..Transform2D::default()
        };
        let list = vec![item(&[
            ("transform", ParamValue::Transform2D(t)),
            ("edge", e("cut")),
        ])];
        let b = run_stack(list, Some(1.0), &[9.0], &[], out);
        let c = b.output_field("coverage_0").unwrap();
        assert_eq!(c.get(10, 0, 0), Some(0.0));
        assert_eq!(c.get(200, 0, 0), Some(1.0));
        let h = b.output_field("height").unwrap();
        assert_eq!(h.get(10, 0, 0), Some(1.0));
        assert_eq!(h.get(200, 0, 0), Some(10.0));
    }

    #[test]
    fn plan_covers_every_applied_layer_on_one_level() {
        let w = WorldInfo::default();
        let out = Region::on_grid(16.0, 100, 100, 32, 32);
        let t = Transform2D {
            translate: [2000.0, -500.0],
            rotate_deg: 45.0,
            scale: [0.5, 2.0],
        };
        let list = vec![item(&[("transform", ParamValue::Transform2D(t))])];
        let p = Params::defaults(PARAMS).with("layers", ParamValue::List(list.clone()));
        let s = Stack::new(&p, &w).unwrap();
        let (g, r) = s.plan(out, &w);
        assert_eq!(g.px, 32.0);
        for l in [&s.listed[0], &s.default] {
            let one = xform::source_region(&l.xform, out, &g, l.edge);
            assert!(r.contains_region(&one));
        }
        let plan = plan_inputs(&LayerStack, &p, out, &w);
        assert_eq!(plan.len(), 3);
        assert_eq!((plan[0].region, plan[1].lod), (out, 1));
        assert_eq!(plan[1].region, plan[2].region);
    }

    #[test]
    fn empty_stack_is_the_base() {
        let out = Region::on_grid(16.0, 0, 0, 4, 4);
        let b = run_stack(vec![], Some(7.0), &[], &[], out);
        assert_eq!(all(&b, "height"), 7.0);
        let b = run_stack(vec![], None, &[], &[], out);
        assert_eq!(all(&b, "height"), 0.0);
    }

    #[test]
    fn bad_items_are_errors() {
        let w = WorldInfo::default();
        let list = vec![item(&[("mode", e("nope"))])];
        let p = Params::defaults(PARAMS).with("layers", ParamValue::List(list));
        assert!(Stack::new(&p, &w).is_err());
    }
}
