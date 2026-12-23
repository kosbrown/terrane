//! `paint.paint_mask`: a mask painted with the Paint tool. Pointwise (no inputs).
//!
//! The strokes are the core paint model (`terrane_core::paint`): an analytic stroke list over an
//! optional sparse bake, rendered by [`PaintLayer::render`] as a Mask (clamped to 0..1).
//!
//! `feather` softens the edge by a Gaussian blur with `sigma = feather / FEATHER_TO_SIGMA`
//! (2.56, so `feather` is the 10 %-90 % width of a softened straight edge). The node has no
//! inputs, so it renders the layer itself on the region the blur reads (`ops::blur`'s
//! [`low_pass_plan`]: the exact Gaussian up to 48 px sigma, above that the world-aligned coarse
//! level, rendered there analytically). Every value depends only on its world pixel, so tiles
//! equal the whole image bit for bit. `invert` gives `1 - mask` after the blur.
//!
//! Action "Flatten strokes" ([`flatten`]): bakes the strokes into the layer's sparse raster at
//! `bake_res` pixels across the world and removes them (`ActionResult::ResourceEdit`). At that
//! resolution the node's result is unchanged, bit for bit; at other resolutions the bake is
//! sampled bilinearly.

use crate::common::{Cancel, layer_of, num};
use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::{PortKind, Resource, ResourceId};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ActionResult, Node};
use terrane_core::ops::blur::{LowPassPlan, gaussian, low_pass_lod, low_pass_plan};
use terrane_core::ops::par;
use terrane_core::paint::PaintLayer;
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{ActionNeeds, ActionSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// `sigma = feather / FEATHER_TO_SIGMA`: the 10 %-90 % width of a blurred step is 2.563 sigma.
pub const FEATHER_TO_SIGMA: f64 = 2.563;

/// The resolutions "Flatten strokes" can bake at (pixels across the world).
pub const BAKE_RES: &[(&str, &str)] = &[
    ("1024", "1024 px"),
    ("2048", "2048 px"),
    ("4096", "4096 px"),
    ("8192", "8192 px"),
    ("16384", "16384 px"),
];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "strokes",
        "Strokes",
        ParamKind::Paint {
            kind: FieldKind::Mask,
        },
    )
    .help("The strokes you paint with the Paint tool in the viewport."),
    num(
        "feather",
        "Feather",
        (0.0, 20_000.0),
        (0.0, 500.0),
        0.0,
        Unit::Metres,
    )
    .help("Softens the edge of the mask, in metres. 0 keeps the strokes as painted.")
    .mutation(0.3),
    ParamSpec::new("invert", "Invert", ParamKind::Bool { default: false })
        .help("Gives the unpainted area instead of the painted one."),
    ParamSpec::new(
        "bake_res",
        "Flatten resolution",
        ParamKind::Enum {
            options: BAKE_RES,
            default: "4096",
        },
    )
    .group("Flatten strokes")
    .ui(UiHint::Dropdown)
    .help("Pixels across the world used by Flatten strokes. Builds at this size stay exact."),
];

static ACTIONS: &[ActionSpec] = &[ActionSpec {
    id: "flatten",
    label: "Flatten strokes",
    help: "Turns the strokes into a raster at the flatten resolution. Use it when a layer has \
           very many strokes. You can paint more strokes on top afterwards.",
    needs: ActionNeeds::NOTHING,
}];

/// The spec as a constant (test fixtures copy it).
pub const SPEC_CONST: NodeSpec = NodeSpec {
    help: "A mask you paint with the Paint tool in the viewport. Strokes stay sharp at every \
           resolution. Use it to limit any masked node to an area.",
    tags: &["paint-mask"],
    params: PARAMS,
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    actions: ACTIONS,
    locality: Locality::Pointwise,
    cost: NodeCost {
        ns_per_px: 48.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 1,
    },
    ..NodeSpec::new("paint.paint_mask", "Paint Mask", "paint")
};

pub static SPEC: NodeSpec = SPEC_CONST;

/// Paint Mask settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskSettings {
    /// Metres, >= 0.
    pub feather: f64,
    pub invert: bool,
}

impl MaskSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let feather = p.float("feather")?;
        if !feather.is_finite() {
            return Err(NodeError::bad_param("feather", "must be finite"));
        }
        Ok(Self {
            feather: feather.max(0.0),
            invert: p.bool("invert")?,
        })
    }

    /// Standard deviation of the feather blur in metres.
    pub fn sigma_m(&self) -> f64 {
        self.feather / FEATHER_TO_SIGMA
    }
}

/// The Paint Mask of `layer` (or of an empty layer) on `r`.
pub fn render(
    layer: Option<&PaintLayer>,
    s: &MaskSettings,
    r: Region,
    cancel: &Cancel,
) -> Result<Field, NodeError> {
    let mut out = match layer {
        None => Field::new(FieldKind::Mask, r),
        Some(l) => {
            let sigma = s.sigma_m();
            if sigma <= 0.0 || l.bounds().is_none() {
                l.render(r, FieldKind::Mask)?
            } else {
                let src = match low_pass_plan(sigma, r) {
                    LowPassPlan::Exact { region, .. } => {
                        let full = l.render(region, FieldKind::Mask)?;
                        if cancel.is_set() {
                            return Err(NodeError::Cancelled);
                        }
                        gaussian(&full, r, sigma)?
                    }
                    LowPassPlan::Lod { region, .. } => {
                        let coarse = l.render(region, FieldKind::Mask)?;
                        if cancel.is_set() {
                            return Err(NodeError::Cancelled);
                        }
                        low_pass_lod(&coarse, r, sigma)?
                    }
                };
                let mut m = src;
                m.kind = FieldKind::Mask;
                m
            }
        }
    };
    if cancel.is_set() {
        return Err(NodeError::Cancelled);
    }
    let invert = s.invert;
    par::for_rows_mut(&mut out, |_, band| {
        for v in band.iter_mut() {
            let c = v.clamp(0.0, 1.0);
            *v = if invert { 1.0 - c } else { c };
        }
    });
    Ok(out)
}

/// The pixel size of the bake for `bake_res` (one of [`BAKE_RES`]).
pub fn bake_px(world: &WorldInfo, bake_res: &str) -> Result<f64, NodeError> {
    let res: u32 = bake_res
        .parse()
        .ok()
        .filter(|r| BAKE_RES.iter().any(|(id, _)| *id == bake_res) && *r > 0)
        .ok_or_else(|| {
            NodeError::bad_param("bake_res", format!("unknown resolution `{bake_res}`"))
        })?;
    Ok(world.px_for_res(res))
}

/// "Flatten strokes": `layer` with its strokes baked at `px` (and removed). Errors when there is
/// nothing to flatten or the bake would be too large.
pub fn flatten(layer: &PaintLayer, px: f64) -> Result<PaintLayer, NodeError> {
    if layer.strokes().is_empty() {
        return Err(NodeError::Failed(
            "Flatten strokes: there are no strokes to flatten".into(),
        ));
    }
    let mut out = layer.clone();
    out.flatten(px)?;
    Ok(out)
}

/// The action on a resource: the new resource for `rid`.
pub fn flatten_resource(
    rid: ResourceId,
    res: Option<&Resource>,
    world: &WorldInfo,
    bake_res: &str,
) -> Result<ActionResult, NodeError> {
    let res = res.ok_or_else(|| {
        NodeError::Failed(format!(
            "Flatten strokes: the strokes (resource {}) are missing",
            rid.0
        ))
    })?;
    let layer = PaintLayer::from_resource(res)?;
    let flat = flatten(&layer, bake_px(world, bake_res)?)?;
    Ok(ActionResult::ResourceEdit(rid, flat.to_resource()?))
}

/// Evaluates a Paint Mask with the given layer (the node reads it from its resource).
pub fn eval_with(ctx: &mut EvalCtx, layer: Option<&PaintLayer>) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let s = MaskSettings::from_params(ctx.p())?;
    let r = ctx.region();
    let cancel = Cancel::of(ctx);
    let out = render(layer, &s, r, &cancel)?;
    ctx.cancelled()?;
    ctx.set("mask", out);
    Ok(())
}

/// The Paint Mask node.
pub struct PaintMask;

impl Node for PaintMask {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let layer = layer_of(ctx, "strokes", "Paint Mask")?;
        eval_with(ctx, layer.as_ref())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        match id {
            "flatten" => {
                ctx.cancelled()?;
                let rid = ctx.p().paint("strokes")?.ok_or_else(|| {
                    NodeError::Failed("Flatten strokes: nothing is painted yet".into())
                })?;
                let bake_res = ctx.p().choice("bake_res")?.to_string();
                let res = ctx.resource(rid);
                flatten_resource(rid, res.as_deref(), ctx.world(), &bake_res)
            }
            other => Err(NodeError::Contract(format!("unknown action `{other}`"))),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::testutil::mask_layer;
    use std::sync::Arc;
    use terrane_core::ctx::{MemBackend, ViewInfo};
    use terrane_core::data::Data;
    use terrane_core::eval::budget::Budget;
    use terrane_core::eval::engine::Engine;
    use terrane_core::eval::request::{CancelToken, EvalOpts};
    use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeDoc, PortRef};
    use terrane_core::paint::{PaintOp, Stroke};
    use terrane_core::params::ParamValue;
    use terrane_core::project::resources::ResourceStore;
    use terrane_core::registry::Registry;

    fn settings(feather: f64, invert: bool) -> MaskSettings {
        MaskSettings { feather, invert }
    }

    fn whole(res: u32) -> Region {
        WorldInfo::default().grid_region(res)
    }

    fn max_diff(a: &Field, b: &Field) -> f32 {
        assert_eq!(a.region, b.region);
        a.data()
            .iter()
            .zip(b.data())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }

    /// Runs the node through `MemBackend` with `layer` stored as resource 1.
    fn run_node(layer: Option<&PaintLayer>, p: &[(&str, ParamValue)], r: Region) -> Field {
        let mut params = Params::defaults(SPEC.params);
        for (k, v) in p {
            params.set(*k, v.clone());
        }
        if layer.is_some() {
            params.set("strokes", ParamValue::Paint(Some(ResourceId(1))));
        }
        let mut b = MemBackend::new(&SPEC, r).with_params(&params).unwrap();
        if let Some(l) = layer {
            b = b.resource(ResourceId(1), l.to_resource().unwrap());
        }
        b.run(&PaintMask).unwrap();
        (**b.output_field("mask").unwrap()).clone()
    }

    #[test]
    fn empty_layer_is_zero_and_invert_is_one() {
        let r = whole(64);
        let c = Cancel::default();
        let m = render(None, &settings(0.0, false), r, &c).unwrap();
        assert!(m.data().iter().all(|&v| v == 0.0));
        let m = render(None, &settings(100.0, true), r, &c).unwrap();
        assert!(m.data().iter().all(|&v| v == 1.0));
        assert_eq!(m.kind, FieldKind::Mask);
        // The node without a layer and with a missing resource.
        let f = run_node(None, &[], r);
        assert!(f.data().iter().all(|&v| v == 0.0));
        let mut params = Params::defaults(SPEC.params);
        params.set("strokes", ParamValue::Paint(Some(ResourceId(9))));
        let mut b = MemBackend::new(&SPEC, r).with_params(&params).unwrap();
        b.run(&PaintMask).unwrap();
        assert_eq!(b.warnings().len(), 1, "{:?}", b.warnings());
    }

    #[test]
    fn no_feather_equals_the_core_render() {
        let l = mask_layer();
        for res in [100, 256, 333] {
            let r = whole(res);
            let core = l.render(r, FieldKind::Mask).unwrap();
            let m = render(Some(&l), &settings(0.0, false), r, &Cancel::default()).unwrap();
            assert!(m.bits_eq(&core), "res {res}");
            let inv = render(Some(&l), &settings(0.0, true), r, &Cancel::default()).unwrap();
            for (a, b) in inv.data().iter().zip(core.data()) {
                assert_eq!(*a, 1.0 - *b);
            }
        }
    }

    #[test]
    fn a_hard_dab_is_one_inside_and_zero_outside() {
        let mut l = PaintLayer::new();
        l.push(Stroke::dab(PaintOp::Paint, [8000.0, 8000.0], 1000.0).hardness(1.0))
            .unwrap();
        let r = whole(128); // 128 m pixels
        let m = run_node(Some(&l), &[], r);
        let at = |x: f64, y: f64| m.get((x / 128.0) as u32, (y / 128.0) as u32, 0).unwrap();
        assert_eq!(at(8000.0, 8000.0), 1.0);
        assert_eq!(at(8000.0, 8800.0), 1.0);
        assert_eq!(at(8000.0, 9300.0), 0.0);
        assert_eq!(at(1000.0, 1000.0), 0.0);
    }

    #[test]
    fn feather_softens_the_edge_and_keeps_the_mean() {
        let mut l = PaintLayer::new();
        l.push(Stroke::dab(PaintOp::Paint, [8000.0, 8000.0], 3000.0).hardness(1.0))
            .unwrap();
        let r = whole(256); // 64 m pixels
        let sharp = run_node(Some(&l), &[], r);
        let soft = run_node(Some(&l), &[("feather", ParamValue::Float(800.0))], r);
        let mean = |f: &Field| f.data().iter().map(|&v| v as f64).sum::<f64>();
        // A blur keeps the sum (the dab is far from the world edge).
        assert!((mean(&sharp) - mean(&soft)).abs() / mean(&sharp) < 1e-3);
        // The edge row through the centre: monotone, between 0 and 1, wider than one pixel.
        let row = 125u32;
        let vals: Vec<f32> = (125..200).map(|x| soft.get(x, row, 0).unwrap()).collect();
        assert!(vals.windows(2).all(|w| w[1] <= w[0] + 1e-6), "{vals:?}");
        let partial = vals.iter().filter(|&&v| v > 0.05 && v < 0.95).count();
        // 10-90 % width = 800 m = 12.5 px; 5-95 % is wider.
        assert!((12..=25).contains(&partial), "{partial}");
    }

    #[test]
    fn large_feather_takes_the_coarse_path_and_tiles_equal_the_whole() {
        let l = mask_layer();
        let s = settings(6000.0, false);
        let r = whole(512); // 32 m pixels, sigma 73 px > 48: LOD path
        assert!(matches!(
            low_pass_plan(s.sigma_m(), r),
            LowPassPlan::Lod { .. }
        ));
        let c = Cancel::default();
        let full = render(Some(&l), &s, r, &c).unwrap();
        assert!(full.all_finite());
        let [ix, iy] = r.world_px();
        for (x0, y0, w, h) in [(0, 0, 200, 170), (200, 170, 312, 342), (37, 301, 101, 99)] {
            let t = Region::on_grid(r.px, ix + x0, iy + y0, w, h);
            let tile = render(Some(&l), &s, t, &c).unwrap();
            assert!(tile.bits_eq(&full.crop(&t).unwrap()), "tile {x0} {y0}");
        }
    }

    #[test]
    fn cancel_is_reported() {
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let e = render(
            Some(&mask_layer()),
            &settings(100.0, false),
            whole(64),
            &Cancel(Some(flag)),
        );
        assert!(matches!(e, Err(NodeError::Cancelled)));
    }

    #[test]
    fn bake_px_and_bad_resolution() {
        let w = WorldInfo::default();
        assert_eq!(bake_px(&w, "4096").unwrap(), 4.0);
        assert_eq!(bake_px(&w, "1024").unwrap(), 16.0);
        assert!(bake_px(&w, "4000").is_err());
        assert!(bake_px(&w, "x").is_err());
    }

    /// Definition of done: the flatten action returns a resource edit that renders within 1/255
    /// of the strokes (bit for bit at the bake resolution, with and without feather).
    #[test]
    fn flatten_action_renders_like_the_strokes() {
        let l = mask_layer();
        let w = WorldInfo::default();
        for (bake_res, feather, invert) in [("1024", 0.0, false), ("2048", 300.0, true)] {
            let mut params = Params::defaults(SPEC.params);
            params.set("strokes", ParamValue::Paint(Some(ResourceId(1))));
            params.set("bake_res", ParamValue::Enum(bake_res.into()));
            params.set("feather", ParamValue::Float(feather));
            params.set("invert", ParamValue::Bool(invert));
            let mut b = MemBackend::new(&SPEC, w.grid_region(512))
                .with_params(&params)
                .unwrap()
                .resource(ResourceId(1), l.to_resource().unwrap());
            let res = b
                .run_action(&PaintMask, "flatten", ViewInfo::default(), None)
                .unwrap();
            let ActionResult::ResourceEdit(rid, new) = res else {
                panic!("not a resource edit");
            };
            assert_eq!(rid, ResourceId(1));
            let flat = PaintLayer::from_resource(&new).unwrap();
            assert!(flat.strokes().is_empty(), "the strokes are removed");
            assert!(flat.bake().is_some());
            let res: u32 = bake_res.parse().unwrap();
            let full = w.grid_region(res);
            // The whole world and an odd tile at the bake resolution.
            let [ix, iy] = full.world_px();
            for r in [full, Region::on_grid(full.px, ix + 301, iy + 77, 257, 190)] {
                let p = [
                    ("feather", ParamValue::Float(feather)),
                    ("invert", ParamValue::Bool(invert)),
                ];
                let before = run_node(Some(&l), &p, r);
                let after = run_node(Some(&flat), &p, r);
                let d = max_diff(&before, &after);
                assert!(d <= 1.0 / 255.0, "{bake_res}: {d}");
                assert_eq!(d, 0.0, "exact at the bake resolution");
            }
            // Painting on after the flatten still composites over the bake.
            let mut more = flat.clone();
            more.push(Stroke::dab(PaintOp::Erase, [8000.0, 8000.0], 500.0))
                .unwrap();
            let mut l2 = l.clone();
            l2.push(Stroke::dab(PaintOp::Erase, [8000.0, 8000.0], 500.0))
                .unwrap();
            let r = w.grid_region(res);
            assert_eq!(
                max_diff(&run_node(Some(&l2), &[], r), &run_node(Some(&more), &[], r)),
                0.0
            );
        }
    }

    #[test]
    fn flatten_errors() {
        let w = WorldInfo::default();
        let r = w.grid_region(64);
        // Nothing painted.
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&Params::defaults(SPEC.params))
            .unwrap();
        assert!(
            b.run_action(&PaintMask, "flatten", ViewInfo::default(), None)
                .is_err()
        );
        // Missing resource, empty layer, unknown action.
        let rid = ResourceId(3);
        assert!(flatten_resource(rid, None, &w, "4096").is_err());
        let empty = PaintLayer::new().to_resource().unwrap();
        assert!(flatten_resource(rid, Some(&empty), &w, "4096").is_err());
        let ok = mask_layer().to_resource().unwrap();
        assert!(flatten_resource(rid, Some(&ok), &w, "4096").is_ok());
        assert!(flatten_resource(rid, Some(&ok), &w, "17").is_err());
        let ctx_err = b.run_action(&PaintMask, "nope", ViewInfo::default(), None);
        assert!(ctx_err.is_err());
    }

    /// Definition of done: a changed stroke revision invalidates the cache.
    #[test]
    fn a_new_stroke_revision_reevaluates_the_node() {
        let mut reg = Registry::new();
        crate::register(&mut reg);
        let engine = Engine::new(Arc::new(reg), Budget::new(1 << 28));
        let mut store = ResourceStore::new();
        let mut layer = PaintLayer::new();
        layer
            .push(Stroke::dab(PaintOp::Paint, [4000.0, 4000.0], 1500.0))
            .unwrap();
        let rid = store
            .insert("Mask strokes", layer.to_resource().unwrap())
            .unwrap();
        let mut g = GraphDoc::default();
        let mut n = NodeDoc::new("paint.paint_mask");
        n.params.set("strokes", ParamValue::Paint(Some(rid)));
        let id = g.add_node(n);
        let snap = GraphSnapshot::new(g, 0);
        let region = WorldInfo::default().grid_region(128);
        let eval = |store: &ResourceStore| -> Field {
            let opts = EvalOpts {
                resources: Arc::new(store.table()),
                ..EvalOpts::build(128)
            };
            match engine
                .evaluate(
                    &snap,
                    &PortRef::new(id, "mask"),
                    region,
                    &opts,
                    &CancelToken::new(),
                )
                .unwrap()
            {
                Data::Field(f) => (*f).clone(),
                other => panic!("{other:?}"),
            }
        };
        let first = eval(&store);
        let rev = store.revision(rid).unwrap();
        // Same revision: the same result (from the cache).
        assert!(eval(&store).bits_eq(&first));
        // A new stroke: a new revision and a new result.
        layer
            .push(Stroke::dab(PaintOp::Paint, [12000.0, 12000.0], 1500.0))
            .unwrap();
        assert!(store.set(rid, layer.to_resource().unwrap()).unwrap());
        assert!(store.revision(rid).unwrap() > rev);
        let second = eval(&store);
        assert!(!second.bits_eq(&first), "the cached result was reused");
        let direct = layer.render(region, FieldKind::Mask).unwrap();
        assert!(second.bits_eq(&direct));
    }
}
