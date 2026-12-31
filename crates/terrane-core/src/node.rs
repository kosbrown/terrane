//! The Node trait and the types it returns (plan 2.3).
//!
//! Owner: E0b. Draft until the freeze in E1b; see `docs/node-contract.md`.

use crate::ctx::{ActionCtx, EvalCtx, PrepareCtx};
use crate::data::{Resource, ResourceId};
use crate::error::NodeError;
use crate::field::Field;
use crate::graph::GraphPatch;
use crate::params::{ParamValue, Params};
use crate::paths::PathSet;
use crate::region::{PX_RATIO_EPS, Region};
use crate::spec::{Locality, NodeSpec};
use crate::world::WorldInfo;
use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

pub mod offload;
pub use terrane_color::Palette;

/// A node type. Implementations hold no mutable state: `eval` and `prepare` may run for several
/// regions at the same time on different threads (plan 2.9).
pub trait Node: Send + Sync + 'static {
    fn spec(&self) -> &'static NodeSpec;

    /// Halo in metres for one input. The evaluator converts to pixels (ceil).
    fn halo_m(&self, _p: &Params, _px: f64, _input: &str) -> f64 {
        0.0
    }

    /// The input region's origin and size are multiples of this on the world pixel grid.
    fn align_px(&self, _p: &Params) -> u32 {
        1
    }

    /// Pure planning: which input regions does `out` need? Default: derived from `halo_m` and
    /// `align_px` ([`default_input_requests`]).
    fn input_regions(&self, _p: &Params, _out: Region, _w: &WorldInfo) -> InputPlan {
        InputPlan::FromHalo
    }

    /// Global nodes only. Runs once on the world rect plus a 5 % margin at the simulation
    /// resolution.
    fn prepare(&self, _ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        Err(NodeError::Contract("no prepare".into()))
    }

    /// Global nodes only: the parameters that only `eval` uses. `prepare` always gets their
    /// default values, so a change of one of them keeps the state of the last `prepare`.
    fn eval_only_params(&self) -> &'static [&'static str] {
        &[]
    }

    /// Every node. Writes outputs exactly on `ctx.region()`. For Global nodes this is the tile
    /// phase.
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError>;

    /// Node-specific commands listed in `spec().actions`.
    fn run_action(&self, _id: &str, _ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        Err(NodeError::Contract("no action".into()))
    }

    /// The resolution at which the action reads its inputs (pixels across the world), for these
    /// params: `inputs_res` of its spec, unless the node needs less for a small result.
    fn action_inputs_res(&self, id: &str, _p: &Params) -> Option<u32> {
        self.spec().action(id)?.needs.inputs_res
    }

    /// Test sizes, iteration cuts and tolerances for the conformance harness.
    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg::for_locality(self.spec().locality)
    }
}

/// One declared input region (`lod` 0 = the request's pixel size, `n` = `px * 2^n`).
#[derive(Clone, Debug, PartialEq)]
pub struct InputRequest {
    pub input: &'static str,
    pub region: Region,
    pub lod: u32,
}

/// The answer of [`Node::input_regions`].
#[derive(Clone, Debug, PartialEq)]
pub enum InputPlan {
    /// Derive from `halo_m` and `align_px`.
    FromHalo,
    /// Exactly these regions (Pull nodes). `ctx.fetch` outside them is a Contract error.
    Explicit(Vec<InputRequest>),
}

/// Halo in pixels for `halo_m` metres at pixel size `px` (ceil; tiny float noise ignored).
pub fn halo_px(halo_m: f64, px: f64) -> u32 {
    if !(halo_m > 0.0 && px > 0.0) {
        return 0;
    }
    let p = halo_m / px;
    let r = p.round();
    let v = if (p - r).abs() < PX_RATIO_EPS {
        r
    } else {
        p.ceil()
    };
    v.min(u32::MAX as f64) as u32
}

/// The default input regions of [`InputPlan::FromHalo`]: for every input of the spec, `out` grown
/// by its halo in pixels and then aligned to `align_px`.
pub fn default_input_requests(node: &dyn Node, p: &Params, out: Region) -> Vec<InputRequest> {
    let a = node.align_px(p);
    node.spec()
        .inputs
        .iter()
        .map(|i| InputRequest {
            input: i.id,
            region: out
                .expand_px(halo_px(node.halo_m(p, out.px, i.id), out.px))
                .align_to(a),
            lod: 0,
        })
        .collect()
}

/// The input requests of a node for `out`, resolving [`InputPlan::FromHalo`].
pub fn plan_inputs(node: &dyn Node, p: &Params, out: Region, w: &WorldInfo) -> Vec<InputRequest> {
    match node.input_regions(p, out, w) {
        InputPlan::FromHalo => default_input_requests(node, p, out),
        InputPlan::Explicit(v) => v,
    }
}

/// State a Global node computes in `prepare` and reads in its tile phase (`ctx.global::<T>()`).
pub trait SimState: Any + Send + Sync {
    /// Bytes held, for the memory budget.
    fn bytes(&self) -> u64;

    /// A named field of the state, for readers that cannot name the state's type: the GPU
    /// kernel of the node lives in another crate and uploads it (plan 2.10, GPU contract B2).
    /// Default: none. Additive (node contract change log, row 12).
    fn field(&self, _id: &str) -> Option<&Field> {
        None
    }

    /// The node's tile phase with its Jacobi loops offered to `off`, for the node's GPU kernel
    /// (plan 2.10, GP7): the kernel cannot call the pack's CPU steps, so the state runs the tile
    /// phase and the kernel runs the loops it knows ([`offload::TileOffload`]). `ctx` is the
    /// node's evaluation context. Default: `None` (the state offers no tile phase). Additive
    /// (node contract change log, row 17).
    fn tile_phase(
        &self,
        _ctx: &mut EvalCtx,
        _off: &mut dyn offload::TileOffload,
    ) -> Option<Result<(), NodeError>> {
        None
    }
}

/// The result of `prepare`: shared, type-erased [`SimState`].
#[derive(Clone)]
pub struct GlobalState(pub Arc<dyn SimState>);

impl GlobalState {
    pub fn new<T: SimState>(s: T) -> Self {
        GlobalState(Arc::new(s))
    }

    /// The state as `T`, if it is one.
    pub fn get<T: SimState>(&self) -> Option<&T> {
        let any: &dyn Any = self.0.as_ref();
        any.downcast_ref::<T>()
    }

    pub fn bytes(&self) -> u64 {
        self.0.bytes()
    }

    /// A named field of the state ([`SimState::field`]).
    pub fn field(&self, id: &str) -> Option<&Field> {
        self.0.field(id)
    }
}

impl std::fmt::Debug for GlobalState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GlobalState({} bytes)", self.bytes())
    }
}

/// One parameter change returned by an action.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamEdit {
    pub param: String,
    pub value: ParamValue,
}

/// What an action returns; the app applies it as one undo step.
#[derive(Clone, Debug)]
pub enum ActionResult {
    ParamEdits(Vec<ParamEdit>),
    GraphEdits(GraphPatch),
    FileWritten(PathBuf),
    Paths(PathSet),
    Palette(Palette),
    ResourceEdit(ResourceId, Resource),
    Image(Field),
}

/// Sizes, iteration cuts and tolerances for the conformance harness (plan 2.3, rules 1-11).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConformanceCfg {
    /// Edge length of the direct test request in pixels.
    pub size: u32,
    /// Simulation resolution range for Global nodes (`min`, `max`); unused for others.
    pub sim_res: (u32, u32),
    /// Random parameter sets in the quick tier.
    pub param_sets_quick: u32,
    /// Random parameter sets in the full tier.
    pub param_sets_full: u32,
    /// Fraction of the node's iterations to run in tests (1.0 = all).
    pub iteration_scale: f32,
    /// Tile invariance bound as a fraction of the value range (0 = bit-exact).
    pub tile_tol: f32,
    /// Resolution coherence: RMS bound as a fraction of the range; `None` = structural test or exempt.
    pub coherence_rms: Option<f32>,
    /// Speed guideline in ns per pixel per core; `None` = no guideline.
    pub max_ns_per_px: Option<f32>,
    /// The node conserves volume (rule 8).
    pub volume: bool,
    /// Far-field node (occlusion, sun shadow, light bake): rule 3 set-up 3b applies and its
    /// bound is [`FAR_FIELD_TILE_TOL`] (4/255). Added at the freeze (E1b, request of E7).
    pub far_field: bool,
    /// Rule 4 for simulations: a structural test instead of `coherence_rms`. Added at the freeze
    /// (E1b, request of E7).
    pub structural: Option<StructuralTest>,
    /// Rule 9: the node has no primary pair on purpose, because its first output is something
    /// else than its input (a picture of the ground, for example). Muted, it gives zeros
    /// (contract change log, row 23).
    pub no_primary: bool,
}

/// Tile bound of far-field nodes (plan 2.3, rule 3): 4/255 of the range.
pub const FAR_FIELD_TILE_TOL: f32 = 4.0 / 255.0;

/// Stream-overlap target of rule 4 (plan 2.3): the coarse stream mask, dilated by
/// [`STREAM_OVERLAP_DILATE`] cells, covers at least this fraction of the fine result's main
/// streams. Confirmed at the contract freeze (E1b); see `docs/node-contract.md`.
pub const STREAM_OVERLAP_MIN_COVER: f32 = 0.8;
/// Dilation of the coarse stream mask in coarse cells (plan 2.3, rule 4).
pub const STREAM_OVERLAP_DILATE: u32 = 2;

/// A structural resolution-coherence test (rule 4 for simulations).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StructuralTest {
    /// `output > threshold` at the coarse resolution, dilated by `dilate_cells` coarse cells,
    /// covers at least `min_cover` of the pixels with `output > threshold` of the fine result
    /// (`terrane_testkit::metrics::stream_overlap`).
    StreamOverlap {
        output: &'static str,
        threshold: f32,
        dilate_cells: u32,
        min_cover: f32,
    },
}

impl StructuralTest {
    /// Stream overlap of `output` above `threshold` with the plan's dilation and target.
    pub const fn stream_overlap(output: &'static str, threshold: f32) -> Self {
        StructuralTest::StreamOverlap {
            output,
            threshold,
            dilate_cells: STREAM_OVERLAP_DILATE,
            min_cover: STREAM_OVERLAP_MIN_COVER,
        }
    }
}

impl ConformanceCfg {
    /// The default sizes of plan 2.3 for a locality class.
    pub fn for_locality(l: Locality) -> Self {
        let base = ConformanceCfg {
            size: 512,
            sim_res: (0, 0),
            param_sets_quick: 4,
            param_sets_full: 16,
            iteration_scale: 1.0,
            tile_tol: 1e-5,
            coherence_rms: Some(0.02),
            max_ns_per_px: None,
            volume: false,
            far_field: false,
            structural: None,
            no_primary: false,
        };
        match l {
            Locality::Pointwise => ConformanceCfg {
                size: 1024,
                tile_tol: 0.0,
                max_ns_per_px: Some(100.0),
                ..base
            },
            Locality::Halo | Locality::Pull => base,
            Locality::Global { .. } => ConformanceCfg {
                size: 256,
                sim_res: (64, 128),
                iteration_scale: 0.25,
                coherence_rms: None,
                ..base
            },
            Locality::Vector => ConformanceCfg {
                coherence_rms: None,
                ..base
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::PortKind;
    use crate::spec::{InputSpec, OutputSpec};

    struct Blur;
    const INS: &[InputSpec] = &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("mask", "Mask", PortKind::Mask),
    ];
    const OUTS: &[OutputSpec] = &[OutputSpec::new("height", "Height", PortKind::Height)];
    static SPEC: NodeSpec = NodeSpec {
        inputs: INS,
        outputs: OUTS,
        locality: Locality::Halo,
        ..NodeSpec::new("t.blur", "Blur", "t")
    };
    impl Node for Blur {
        fn spec(&self) -> &'static NodeSpec {
            &SPEC
        }
        fn halo_m(&self, _p: &Params, _px: f64, input: &str) -> f64 {
            if input == "height" { 10.0 } else { 0.0 }
        }
        fn align_px(&self, _p: &Params) -> u32 {
            4
        }
        fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
            Ok(())
        }
    }

    #[test]
    fn halo_px_ceil() {
        assert_eq!(halo_px(10.0, 4.0), 3);
        assert_eq!(halo_px(8.0, 4.0), 2);
        assert_eq!(halo_px(0.3, 0.1), 3); // 0.3 / 0.1 = 2.9999999999999996
        assert_eq!(halo_px(0.0, 1.0), 0);
        assert_eq!(halo_px(-1.0, 1.0), 0);
    }

    #[test]
    fn default_requests_grow_and_align() {
        let out = Region::on_grid(4.0, 5, -3, 10, 10);
        let r = plan_inputs(&Blur, &Params::new(), out, &WorldInfo::default());
        assert_eq!(r.len(), 2);
        let h = &r[0];
        assert_eq!(h.input, "height");
        assert!(h.region.contains_region(&out.expand_px(3)));
        assert!(h.region.is_aligned(4));
        assert_eq!(h.region, out.expand_px(3).align_to(4));
        assert_eq!(r[1].region, out.align_to(4));
        assert_eq!(
            Blur.input_regions(&Params::new(), out, &WorldInfo::default()),
            InputPlan::FromHalo
        );
    }

    #[test]
    fn default_trait_methods() {
        let mut b = crate::ctx::MemBackend::new(&SPEC, Region::on_grid(1.0, 0, 0, 2, 2));
        let mut ctx = PrepareCtx::new(&mut b);
        assert!(matches!(
            Blur.prepare(&mut ctx),
            Err(NodeError::Contract(_))
        ));
        let mut a = ActionCtx::new(&mut b);
        assert!(matches!(
            Blur.run_action("x", &mut a),
            Err(NodeError::Contract(_))
        ));
        assert_eq!(
            Blur.conformance(),
            ConformanceCfg::for_locality(Locality::Halo)
        );
    }

    struct S(u64);
    impl SimState for S {
        fn bytes(&self) -> u64 {
            self.0
        }
    }

    #[test]
    fn global_state_downcast() {
        let g = GlobalState::new(S(42));
        assert_eq!(g.get::<S>().map(|s| s.0), Some(42));
        assert_eq!(g.bytes(), 42);
        struct T;
        impl SimState for T {
            fn bytes(&self) -> u64 {
                0
            }
        }
        assert!(g.get::<T>().is_none());
        assert_eq!(format!("{g:?}"), "GlobalState(42 bytes)");
        // named fields: none by default, the state's own when it has them
        assert!(g.field("delta").is_none());
        struct F(Field);
        impl SimState for F {
            fn bytes(&self) -> u64 {
                self.0.bytes()
            }
            fn field(&self, id: &str) -> Option<&Field> {
                (id == "delta").then_some(&self.0)
            }
        }
        let r = Region::on_grid(1.0, 0, 0, 2, 2);
        let f = GlobalState::new(F(Field::filled(crate::field::FieldKind::Height, r, 3.0)));
        assert_eq!(f.field("delta").map(|f| f.data()[0]), Some(3.0));
        assert!(f.field("other").is_none());
    }

    #[test]
    fn tile_phase_is_none_by_default() {
        let g = GlobalState::new(S(1));
        let mut b = crate::ctx::MemBackend::new(&SPEC, Region::on_grid(1.0, 0, 0, 2, 2));
        let mut ctx = crate::ctx::EvalCtx::new(&mut b);
        let mut off = offload::CpuOnly;
        assert!(g.0.tile_phase(&mut ctx, &mut off).is_none());
    }

    #[test]
    fn conformance_defaults() {
        let p = ConformanceCfg::for_locality(Locality::Pointwise);
        assert_eq!(
            (p.size, p.tile_tol, p.max_ns_per_px),
            (1024, 0.0, Some(100.0))
        );
        let g = ConformanceCfg::for_locality(Locality::Global {
            base_res: 512,
            default_res: 1024,
            max_res: 8192,
        });
        assert_eq!((g.size, g.sim_res, g.coherence_rms), (256, (64, 128), None));
        assert_eq!(ConformanceCfg::for_locality(Locality::Halo).size, 512);
        assert_eq!(
            ConformanceCfg::for_locality(Locality::Vector).param_sets_full,
            16
        );
    }

    #[test]
    fn freeze_additions_default_off_and_stream_overlap_target() {
        for l in [
            Locality::Pointwise,
            Locality::Halo,
            Locality::Pull,
            Locality::Vector,
        ] {
            let c = ConformanceCfg::for_locality(l);
            assert!(!c.far_field);
            assert_eq!(c.structural, None);
        }
        assert!((FAR_FIELD_TILE_TOL - 4.0 / 255.0).abs() < f32::EPSILON);
        assert_eq!(
            StructuralTest::stream_overlap("flow", 2.5),
            StructuralTest::StreamOverlap {
                output: "flow",
                threshold: 2.5,
                dilate_cells: 2,
                min_cover: 0.8,
            }
        );
    }
}
