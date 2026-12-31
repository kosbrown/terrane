//! The CPU conformance harness: rules 1-11 of plan 2.3 and `check_pack`.
//!
//! Owner: E7. Rule 12 (GPU parity) lives in `terrane-testkit-gpu` (GP1c).
//!
//! The harness runs the node under test through the real evaluator ([`Engine`], E1) in a small
//! graph: one fixture source node ([`crate::fixtures`]) per input (two for a variadic input),
//! the node, and the output port as target. Every run uses `bypass_cache`, so every result is
//! computed afresh. Sizes, tolerances and tiers come from the node's
//! [`ConformanceCfg`] through [`TestSetup`].
//!
//! | Rule | What runs |
//! |---|---|
//! | 1 Output size | default params on the test region; the engine validates every output against the region |
//! | 2 Determinism | every parameter set at 1 and 4 threads (bits equal); full tier: set 0 also at 2, 3 and 7 threads ([`crate::cfg::THREADS_FULL_EXTRA`]) |
//! | 3a Tiles | whole against the 3 x 3 layout at an odd offset, direct path (S = request for Global nodes) |
//! | 3b Coarse path | Global, Halo and context-input nodes: whole against tiles with `context_res` = request/4 and request/16 and halo cap 32; reference = whole with the same context; the difference to the direct whole result is reported ([`NodeReport::accuracy`]) |
//! | 4 Coherence | `size/2` against `size` box-filtered, whole world, RMS within `coherence_rms` of the range; skipped for `detail` nodes and for nodes without `coherence_rms` (simulations: the pack's structural test with [`crate::metrics::stream_overlap`]) |
//! | 5 Cancel | cancel 20 ms after the start; the request must return within 100 ms of the cancel |
//! | 6 Hidden state | set 0, another set, set 0 again: bits equal; optional inputs left unconnected must not fail; the same evaluations once more in a child process with a fresh temporary cwd, `TMPDIR`, `HOME` and `XDG_*`: no file may appear, change or vanish there ([`crate::sandbox`]) |
//! | 7 Finite | every parameter set, and the far corner of a 256K grid |
//! | 8 Volume | nodes with `cfg.volume`: mean height kept on a compact hill, plain and with a painted disc mask |
//! | 9 Bypass | a node with a field input and an output of the same kind declares `primary`; bypass gives the primary input's bits; params round-trip through JSON |
//! | 10 Declared regions | the output on the region equals the crop of the output on the region grown by 16 px (reads beyond the declared input regions show at the edge); undeclared fetches are contract errors |
//! | 11 Speed | nodes with `max_ns_per_px`: best of 3 single-thread runs |

use crate::cfg::{PARAM_SEED, TestSetup, Tier, random_params};
use crate::fixtures::{self, MaskShape, Terrain, source_type};
use crate::metrics::{Accuracy, FieldDiff, box_down, field_diff};
use crate::sandbox;
use crate::seams;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use terrane_core::data::{Data, PortKind};
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::{Engine, EvalOutcome};
use terrane_core::eval::mask_blend::MASK_PORT;
use terrane_core::eval::request::{CancelToken, DEFAULT_CONTEXT_RES, EvalError, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::maskset::MaskSet;
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::volume;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{Locality, NodeSpec};
use terrane_core::world::WorldInfo;

/// Delay before the cancel of rule 5.
pub const CANCEL_AFTER: Duration = Duration::from_millis(20);
/// Rule 5 bound: the request returns within this time of the cancel.
pub const CANCEL_WITHIN: Duration = Duration::from_millis(100);
/// Rule 10: margin of the grown request.
pub const PROBE_MARGIN_PX: u32 = 16;
/// Rule 8: `|mean change| <= VOLUME_TOL * mean |out - in|` (plan 3.6, coarse-path bound).
pub const VOLUME_TOL: f64 = 0.01;
/// Rule 8: absolute floor of the volume bound, metres, so that f32 rounding of a node that
/// changes (almost) nothing does not fail the relative bound.
pub const VOLUME_ABS_TOL_M: f64 = 1e-6;
/// Rule 11: runs per measurement (the best one counts).
pub const SPEED_RUNS: u32 = 3;
/// Memory budget of the harness engine.
pub const HARNESS_BUDGET: u64 = 4 << 30;

/// One conformance rule. Rule 3 has two set-ups, reported separately.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Rule {
    OutputSize,
    Determinism,
    TilesA,
    TilesB,
    Coherence,
    Cancel,
    HiddenState,
    Finite,
    Volume,
    Bypass,
    DeclaredRegions,
    Speed,
}

impl Rule {
    pub const ALL: [Rule; 12] = [
        Rule::OutputSize,
        Rule::Determinism,
        Rule::TilesA,
        Rule::TilesB,
        Rule::Coherence,
        Rule::Cancel,
        Rule::HiddenState,
        Rule::Finite,
        Rule::Volume,
        Rule::Bypass,
        Rule::DeclaredRegions,
        Rule::Speed,
    ];

    /// The rule number of plan 2.3 ("3a" and "3b" for the two set-ups of rule 3).
    pub fn number(self) -> &'static str {
        match self {
            Rule::OutputSize => "1",
            Rule::Determinism => "2",
            Rule::TilesA => "3a",
            Rule::TilesB => "3b",
            Rule::Coherence => "4",
            Rule::Cancel => "5",
            Rule::HiddenState => "6",
            Rule::Finite => "7",
            Rule::Volume => "8",
            Rule::Bypass => "9",
            Rule::DeclaredRegions => "10",
            Rule::Speed => "11",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Rule::OutputSize => "output size",
            Rule::Determinism => "determinism across thread counts",
            Rule::TilesA => "tile invariance (direct)",
            Rule::TilesB => "tile invariance (coarse path)",
            Rule::Coherence => "resolution coherence",
            Rule::Cancel => "cancel",
            Rule::HiddenState => "no hidden state",
            Rule::Finite => "finite output",
            Rule::Volume => "volume",
            Rule::Bypass => "bypass and params JSON",
            Rule::DeclaredRegions => "declared regions",
            Rule::Speed => "speed guideline",
        }
    }
}

/// The outcome of one rule.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Outcome {
    Pass,
    Fail(String),
    Skip(String),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RuleResult {
    pub rule: Rule,
    pub outcome: Outcome,
    /// Measured values and remarks (also for passes).
    pub notes: Vec<String>,
}

/// The result of checking one node.
#[derive(Clone, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct NodeReport {
    pub type_id: String,
    /// Spec problems (invalid spec); the rules do not run when this is not empty.
    pub spec_problems: Vec<String>,
    pub results: Vec<RuleResult>,
    /// The reported accuracy of set-up 3b (not gated).
    pub accuracy: Vec<Accuracy>,
}

impl NodeReport {
    pub fn outcome(&self, rule: Rule) -> Option<&Outcome> {
        self.results
            .iter()
            .find(|r| r.rule == rule)
            .map(|r| &r.outcome)
    }

    pub fn failed(&self, rule: Rule) -> bool {
        matches!(self.outcome(rule), Some(Outcome::Fail(_)))
    }

    pub fn passed(&self, rule: Rule) -> bool {
        matches!(self.outcome(rule), Some(Outcome::Pass))
    }

    pub fn skipped(&self, rule: Rule) -> bool {
        matches!(self.outcome(rule), Some(Outcome::Skip(_)))
    }

    /// The rules that failed.
    pub fn failures(&self) -> Vec<Rule> {
        self.results
            .iter()
            .filter(|r| matches!(r.outcome, Outcome::Fail(_)))
            .map(|r| r.rule)
            .collect()
    }

    /// No spec problem and no failed rule.
    pub fn is_ok(&self) -> bool {
        self.spec_problems.is_empty() && self.failures().is_empty()
    }

    /// A readable multi-line summary.
    pub fn summary(&self) -> String {
        let mut s = format!("{}:\n", self.type_id);
        for p in &self.spec_problems {
            s.push_str(&format!("  spec: {p}\n"));
        }
        for r in &self.results {
            let (tag, msg) = match &r.outcome {
                Outcome::Pass => ("pass", String::new()),
                Outcome::Fail(m) => ("FAIL", format!(": {m}")),
                Outcome::Skip(m) => ("skip", format!(": {m}")),
            };
            s.push_str(&format!(
                "  rule {:>3} {:<34} {tag}{msg}\n",
                r.rule.number(),
                r.rule.title()
            ));
            for n in &r.notes {
                s.push_str(&format!("             {n}\n"));
            }
        }
        for a in &self.accuracy {
            s.push_str(&format!(
                "  accuracy (reported) `{}` at context {}: rms {:.2e}, max {:.2e} of the range\n",
                a.port, a.context_res, a.rel_rms, a.rel_max
            ));
        }
        s
    }
}

/// The result of [`check_pack`].
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PackReport {
    /// Problems the registry recorded (invalid specs, duplicate type ids).
    pub problems: Vec<String>,
    pub nodes: Vec<NodeReport>,
}

impl PackReport {
    pub fn is_ok(&self) -> bool {
        self.problems.is_empty() && self.nodes.iter().all(NodeReport::is_ok)
    }

    pub fn summary(&self) -> String {
        let mut s = String::new();
        for p in &self.problems {
            s.push_str(&format!("registry: {p}\n"));
        }
        for n in &self.nodes {
            s.push_str(&n.summary());
        }
        s
    }

    /// Panic with the summary unless every node passed (for a pack's `#[test]`).
    pub fn assert_ok(&self) {
        assert!(self.is_ok(), "conformance failed:\n{}", self.summary());
    }
}

/// Rule 6 when the file-write check could not run: a pass with a note, or a failure in
/// [`sandbox::FilesMode::Require`].
fn not_checked(notes: &mut Vec<String>, why: String, mode: sandbox::FilesMode) -> Outcome {
    if mode == sandbox::FilesMode::Require {
        return Outcome::Fail(format!(
            "file writes outside ctx not checked ({}=require): {why}",
            sandbox::FILES_ENV
        ));
    }
    notes.push(format!("file writes outside ctx not checked: {why}"));
    Outcome::Pass
}

/// Run every rule on every node a pack registers. Only the pack's own nodes are checked.
pub fn check_pack(register: impl FnOnce(&mut Registry), tier: Tier) -> PackReport {
    let mut reg = Registry::new();
    register(&mut reg);
    let problems = reg.problems().to_vec();
    let nodes = reg
        .iter()
        .map(|n| Checker::new(n.clone()).tier(tier).run())
        .collect();
    PackReport { problems, nodes }
}

/// Run every rule on one node.
pub fn check_node(node: Arc<dyn Node>, tier: Tier) -> NodeReport {
    Checker::new(node).tier(tier).run()
}

/// Configurable run of the harness on one node.
pub struct Checker {
    node: Arc<dyn Node>,
    tier: Tier,
    rules: Vec<Rule>,
    cfg: Option<ConformanceCfg>,
    world: WorldInfo,
}

impl Checker {
    /// All rules, quick tier, the node's own `ConformanceCfg`, the default world.
    pub fn new(node: Arc<dyn Node>) -> Self {
        Checker {
            node,
            tier: Tier::Quick,
            rules: Rule::ALL.to_vec(),
            cfg: None,
            world: WorldInfo::default(),
        }
    }

    pub fn tier(mut self, t: Tier) -> Self {
        self.tier = t;
        self
    }

    /// Run only these rules.
    pub fn only(mut self, rules: &[Rule]) -> Self {
        self.rules = rules.to_vec();
        self
    }

    /// Replace the node's `ConformanceCfg`.
    pub fn cfg(mut self, cfg: ConformanceCfg) -> Self {
        self.cfg = Some(cfg);
        self
    }

    pub fn world(mut self, w: WorldInfo) -> Self {
        self.world = w;
        self
    }

    pub fn run(&self) -> NodeReport {
        let index = RUNS.with(|r| r.borrow().len());
        let report = self.run_at(index);
        RUNS.with(|r| r.borrow_mut().push(report.clone()));
        report
    }

    /// `run` as the `index`-th run of this thread.
    fn run_at(&self, index: usize) -> NodeReport {
        let spec = self.node.spec();
        let mut report = NodeReport {
            type_id: spec.type_id.to_string(),
            ..NodeReport::default()
        };
        let child = sandbox::child_target();
        if let Some(t) = &child
            && let Some(prior) = self.replay_in_child(t, index)
        {
            return prior;
        }
        let rig = match self.make_rig() {
            Ok(rig) => rig,
            Err(problems) => {
                report.spec_problems = problems;
                return report;
            }
        };
        if let Some(t) = child {
            rig.finish_in_child(&t);
        }
        self.run_rules(&rig, &mut report);
        report
    }

    /// In a rule-6 child process, the runs before the target give the parent's reports back
    /// (`Some`); any run other than the target ends the process. `None`: this is the target.
    fn replay_in_child(&self, t: &sandbox::ChildTarget, index: usize) -> Option<NodeReport> {
        let spec = self.node.spec();
        if index < t.index {
            if let Some(r) = t.prior::<NodeReport>(index) {
                return Some(r);
            }
            t.finish_unreached(&format!("no report of run {index} from the parent"));
        }
        if index > t.index || t.type_id != spec.type_id || !self.rules.contains(&Rule::HiddenState)
        {
            t.finish_unreached(&format!(
                "run {index} is `{}`, not the target `{}` (run {})",
                spec.type_id, t.type_id, t.index
            ));
        }
        None
    }

    /// The engine with the fixtures and the node under test, and the test set-up; the spec
    /// problems when the registry refuses the node.
    fn make_rig(&self) -> Result<Rig, Vec<String>> {
        let spec = self.node.spec();
        let mut reg = Registry::new();
        fixtures::register(&mut reg);
        reg.try_add(self.node.clone())?;
        let cfg = self.cfg.unwrap_or_else(|| self.node.conformance());
        Ok(Rig {
            engine: Engine::new(Arc::new(reg), Budget::new(HARNESS_BUDGET)),
            spec,
            setup: TestSetup::new(cfg, self.tier, self.world.clone()),
            global: matches!(spec.locality, Locality::Global { .. }),
        })
    }

    /// Runs every selected rule and records its result.
    fn run_rules(&self, rig: &Rig, report: &mut NodeReport) {
        for rule in Rule::ALL {
            if !self.rules.contains(&rule) {
                continue;
            }
            let mut notes = Vec::new();
            let outcome = match rig.rule(rule, &mut notes, &mut report.accuracy) {
                Ok(o) => o,
                Err(msg) => Outcome::Fail(msg),
            };
            report.results.push(RuleResult {
                rule,
                outcome,
                notes,
            });
        }
    }
}

// ---- internals ------------------------------------------------------------------------------

thread_local! {
    /// The reports of the `Checker::run` calls of this thread so far (libtest runs every test
    /// on its own thread). A rule-6 child process replays them up to its target run.
    static RUNS: std::cell::RefCell<Vec<NodeReport>> = const { std::cell::RefCell::new(Vec::new()) };
}

type Outputs = BTreeMap<String, Data>;

/// How the test graph is wired.
#[derive(Clone, Debug, Default)]
struct Wiring {
    bypass: bool,
    skip_optional: bool,
    height: Option<Terrain>,
    painted_mask: bool,
}

struct Built {
    graph: GraphSnapshot,
    target: NodeId,
    /// (input, slot, source node)
    sources: Vec<(String, u32, NodeId)>,
    /// A note about the wiring (for example: no mask input for the painted mask).
    note: Option<String>,
}

struct Rig {
    engine: Engine,
    spec: &'static NodeSpec,
    setup: TestSetup,
    global: bool,
}

fn eval_err(e: &EvalError) -> String {
    e.to_string()
}

/// Fixture sources wired to a variadic input: two, so that the node sees more than one item.
const VARIADIC_SOURCES: u32 = 2;
/// Salt step between inputs: input `k`, slot `s` gets salt `k * 16 + s + 1`, so every source
/// of a node (up to 16 slots an input) gets its own fixture variant.
const SALT_STRIDE_PER_INPUT: i64 = 16;
/// Salt of the painted mask on the mask port: far above any input's salt range.
const PAINTED_MASK_SALT: i64 = 999;

/// The fixture source node of `kind` with the given variant and salt.
fn fixture_source(kind: PortKind, variant: i64, salt: i64) -> NodeDoc {
    let mut s = NodeDoc::new(source_type(kind));
    s.params.set("variant", ParamValue::Int(variant));
    s.params.set("salt", ParamValue::Int(salt));
    s
}

/// Adds `source` to `g` and wires its output to input `to`, slot `slot`, of `target`.
fn connect_source(
    g: &mut GraphDoc,
    source: NodeDoc,
    target: NodeId,
    to: &str,
    slot: u32,
) -> Result<NodeId, String> {
    let id = g.add_node(source);
    g.connect(Edge {
        from: PortRef::new(id, "out"),
        to: PortRef::new(target, to),
        slot,
    })
    .map_err(|e| format!("wiring `{to}`: {e:?}"))?;
    Ok(id)
}

/// The Height pair rule 8 measures: the primary pair, or else the first Height input and the
/// first Height output.
fn height_pair(spec: &NodeSpec) -> Option<(&'static str, &'static str)> {
    spec.primary.or_else(|| {
        let i = spec.inputs.iter().find(|i| i.kind == PortKind::Height)?;
        let o = spec.outputs.iter().find(|o| o.kind == PortKind::Height)?;
        Some((i.id, o.id))
    })
}

fn first_field(o: &Outputs) -> Option<(&String, &Arc<Field>)> {
    o.iter().find_map(|(k, d)| d.as_field().map(|f| (k, f)))
}

/// Compare two values; `Ok` when they agree within `tol` (fraction of the range, 0 = bits).
fn compare_data(a: &Data, b: &Data, tol: f32) -> Result<(), String> {
    let field = |x: &Field, y: &Field| -> Result<(), String> {
        let d: FieldDiff = field_diff(x, y)?;
        if d.within(tol) {
            Ok(())
        } else {
            Err(format!(
                "max difference {:.3e} ({:.3e} of the range {:.3e}), rms {:.3e}, {} non-finite mismatches, tolerance {tol:e}",
                d.max_abs,
                d.rel_max(),
                d.range,
                d.rms,
                d.nonfinite_mismatch
            ))
        }
    };
    match (a, b) {
        (Data::Field(x), Data::Field(y)) => field(x, y),
        (Data::Masks(x), Data::Masks(y)) => {
            let kx: Vec<_> = x.keys().collect();
            let ky: Vec<_> = y.keys().collect();
            if kx != ky {
                return Err(format!("mask keys {kx:?} and {ky:?}"));
            }
            for (k, f) in &x.maps {
                let g = y.maps.get(k).ok_or_else(|| format!("no mask `{k}`"))?;
                field(f, g).map_err(|e| format!("mask `{k}`: {e}"))?;
            }
            Ok(())
        }
        (Data::Paths(x), Data::Paths(y)) => {
            if x == y {
                Ok(())
            } else {
                Err("paths differ".into())
            }
        }
        (Data::Points(x), Data::Points(y)) => {
            if x == y {
                Ok(())
            } else {
                Err("points differ".into())
            }
        }
        _ => Err(format!("kinds differ: {:?} and {:?}", a.kind(), b.kind())),
    }
}

fn compare_outputs(a: &Outputs, b: &Outputs, tol: f32) -> Result<(), String> {
    for (port, x) in a {
        let Some(y) = b.get(port) else {
            continue;
        };
        compare_data(x, y, tol).map_err(|e| format!("output `{port}`: {e}"))?;
    }
    Ok(())
}

/// Crop field-like outputs to `r` (paths and points pass through).
fn crop_outputs(o: &Outputs, r: &Region) -> Result<Outputs, String> {
    let mut out = Outputs::new();
    for (k, d) in o {
        let c = match d {
            Data::Field(f) => Data::from(f.crop(r).map_err(|e| e.to_string())?),
            Data::Masks(m) => {
                let mut n = MaskSet::default();
                for (key, f) in &m.maps {
                    n.maps
                        .insert(key.clone(), Arc::new(f.crop(r).map_err(|e| e.to_string())?));
                }
                Data::Masks(Arc::new(n))
            }
            other => other.clone(),
        };
        out.insert(k.clone(), c);
    }
    Ok(out)
}

/// Paste tiles of field-like outputs into one result on `region`. Paths and points are left
/// out (they are not region-bound).
fn assemble(parts: &[Outputs], region: Region) -> Result<Outputs, String> {
    let paste = |acc: &mut Option<Field>, f: &Field| -> Result<(), String> {
        let a = acc.get_or_insert_with(|| {
            Field::with_channels(f.kind, region, f.channels).with_unit(f.unit)
        });
        a.paste(f).map(|_| ()).map_err(|e| e.to_string())
    };
    let mut fields: BTreeMap<String, Option<Field>> = BTreeMap::new();
    let mut masks: BTreeMap<String, BTreeMap<String, Option<Field>>> = BTreeMap::new();
    for p in parts {
        for (k, d) in p {
            match d {
                Data::Field(f) => paste(fields.entry(k.clone()).or_default(), f)?,
                Data::Masks(m) => {
                    let e = masks.entry(k.clone()).or_default();
                    for (key, f) in &m.maps {
                        paste(e.entry(key.to_string()).or_default(), f)?;
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Outputs::new();
    for (k, f) in fields {
        if let Some(f) = f {
            out.insert(k, Data::from(f));
        }
    }
    for (k, m) in masks {
        let mut set = MaskSet::default();
        for (key, f) in m {
            if let Some(f) = f {
                set.insert(key, Arc::new(f)).map_err(|e| e.to_string())?;
            }
        }
        out.insert(k, Data::Masks(Arc::new(set)));
    }
    Ok(out)
}

fn all_finite(o: &Outputs) -> Result<(), String> {
    for (k, d) in o {
        match d {
            Data::Field(f) if !f.all_finite() => return Err(format!("output `{k}` is not finite")),
            Data::Masks(m) => {
                for (key, f) in &m.maps {
                    if !f.all_finite() {
                        return Err(format!("output `{k}` mask `{key}` is not finite"));
                    }
                }
            }
            Data::Points(p) => {
                let ok = p.pos.iter().all(|q| q[0].is_finite() && q[1].is_finite())
                    && p.z
                        .iter()
                        .chain(&p.scale)
                        .chain(&p.yaw)
                        .all(|v| v.is_finite());
                if !ok {
                    return Err(format!("output `{k}`: points are not finite"));
                }
            }
            Data::Paths(ps) => {
                let ok = ps.paths.iter().flat_map(|c| &c.knots).all(|n| {
                    n.pos.is_finite() && n.handle_in.is_finite() && n.handle_out.is_finite()
                });
                if !ok {
                    return Err(format!("output `{k}`: paths are not finite"));
                }
            }
            _ => {}
        }
    }
    Ok(())
}

impl Rig {
    /// The target run of a rule-6 child process: the rule-6 evaluations under a file
    /// snapshot; reports the changes to the parent and ends the process.
    fn finish_in_child(&self, t: &sandbox::ChildTarget) -> ! {
        let before = sandbox::Snapshot::take(&t.root);
        let r = self.hidden_state_evals(&mut Vec::new());
        let changes = sandbox::Snapshot::take(&t.root).changes_since(&before);
        let err = match r {
            Ok(Outcome::Fail(m)) | Err(m) => Some(m),
            Ok(_) => None,
        };
        t.finish(err.as_deref(), &changes);
    }

    fn params(&self, set: u32) -> Params {
        random_params(self.spec.params, set, PARAM_SEED)
    }

    fn opts_common(&self, context_res: u32) -> EvalOpts {
        EvalOpts {
            world: self.setup.world.clone(),
            bypass_cache: true,
            ..EvalOpts::build(context_res)
        }
    }

    /// Ordinary runs: Global nodes at `cfg.sim_res.1`.
    fn opts_base(&self) -> EvalOpts {
        if self.global {
            self.opts_common(self.setup.sim_res)
        } else {
            self.opts_common(DEFAULT_CONTEXT_RES)
        }
    }

    /// The direct path: S = the request resolution for Global nodes (no refine levels).
    fn opts_direct(&self) -> EvalOpts {
        if self.global {
            self.opts_common(self.setup.grid_res)
        } else {
            self.opts_common(DEFAULT_CONTEXT_RES)
        }
    }

    /// Set-up 3b: forced context resolution and halo cap.
    fn opts_coarse(&self, context_res: u32) -> EvalOpts {
        EvalOpts {
            halo_cap_px: self.setup.coarse_halo_cap,
            ..self.opts_common(context_res)
        }
    }

    fn build(&self, params: &Params, w: &Wiring) -> Result<Built, String> {
        let mut g = GraphDoc::new();
        let mut doc = NodeDoc::new(self.spec.type_id);
        doc.params = params.clone();
        doc.bypass = w.bypass;
        let target = g.add_node(doc);
        let mut sources = Vec::new();
        let mut note = None;
        let mask_input = self
            .spec
            .inputs
            .iter()
            .find(|i| i.id == "mask" && i.kind == PortKind::Mask)
            .map(|i| i.id);
        for (k, inp) in self.spec.inputs.iter().enumerate() {
            if w.skip_optional && !inp.required {
                continue;
            }
            let variant = match inp.kind {
                PortKind::Height => w.height.unwrap_or(Terrain::Rolling).variant(),
                PortKind::Mask if w.painted_mask && Some(inp.id) == mask_input => {
                    MaskShape::Disc.variant()
                }
                _ => 0,
            };
            let slots = if inp.variadic { VARIADIC_SOURCES } else { 1 };
            for slot in 0..slots {
                let salt = (k as i64) * SALT_STRIDE_PER_INPUT + slot as i64 + 1;
                let source = fixture_source(inp.kind, variant, salt);
                let id = connect_source(&mut g, source, target, inp.id, slot)?;
                sources.push((inp.id.to_string(), slot, id));
            }
        }
        if w.painted_mask && mask_input.is_none() {
            if self.spec.maskable {
                let source =
                    fixture_source(PortKind::Mask, MaskShape::Disc.variant(), PAINTED_MASK_SALT);
                let id = connect_source(&mut g, source, target, MASK_PORT, 0)?;
                sources.push((MASK_PORT.to_string(), 0, id));
            } else {
                note = Some(
                    "no `mask` input and not maskable: the painted-mask run is the plain run"
                        .into(),
                );
            }
        }
        Ok(Built {
            graph: GraphSnapshot::new(g, 0),
            target,
            sources,
            note,
        })
    }

    fn eval_port(
        &self,
        b: &Built,
        node: NodeId,
        port: &str,
        r: Region,
        o: &EvalOpts,
        c: &CancelToken,
    ) -> EvalOutcome {
        self.engine
            .evaluate_full(&b.graph, &PortRef::new(node, port), r, o, c)
    }

    /// Every output of the node under test on `r`.
    fn eval(&self, b: &Built, r: Region, o: &EvalOpts) -> Result<Outputs, String> {
        let mut out = Outputs::new();
        for p in self.spec.outputs {
            let res = self
                .eval_port(b, b.target, p.id, r, o, &CancelToken::new())
                .result
                .map_err(|e| eval_err(&e))?;
            out.insert(p.id.to_string(), res);
        }
        Ok(out)
    }

    fn run(&self, set: u32, r: Region, o: &EvalOpts) -> Result<Outputs, String> {
        let b = self.build(&self.params(set), &Wiring::default())?;
        self.eval(&b, r, o)
            .map_err(|e| format!("param set {set}: {e}"))
    }

    /// The value of the source feeding `input` (slot 0) on `r`.
    fn source(&self, b: &Built, input: &str, r: Region, o: &EvalOpts) -> Result<Data, String> {
        let id = b
            .sources
            .iter()
            .find(|(i, s, _)| i == input && *s == 0)
            .map(|(_, _, id)| *id)
            .ok_or_else(|| format!("input `{input}` is not wired"))?;
        self.eval_port(b, id, "out", r, o, &CancelToken::new())
            .result
            .map_err(|e| eval_err(&e))
    }

    fn rule(
        &self,
        rule: Rule,
        notes: &mut Vec<String>,
        acc: &mut Vec<Accuracy>,
    ) -> Result<Outcome, String> {
        match rule {
            Rule::OutputSize => self.output_size(),
            Rule::Determinism => self.determinism(notes),
            Rule::TilesA => self.tiles_a(notes),
            Rule::TilesB => self.tiles_b(notes, acc),
            Rule::Coherence => self.coherence(notes),
            Rule::Cancel => self.cancel(notes),
            Rule::HiddenState => self.hidden_state(notes),
            Rule::Finite => self.finite(),
            Rule::Volume => self.volume(notes),
            Rule::Bypass => self.bypass(notes),
            Rule::DeclaredRegions => self.declared(),
            Rule::Speed => self.speed(notes),
        }
    }

    // ---- rule 1
    fn output_size(&self) -> Result<Outcome, String> {
        let r = self.setup.region;
        let o = self.run(0, r, &self.opts_base())?;
        for (k, d) in &o {
            match d {
                Data::Field(f) if f.region != r => {
                    return Ok(Outcome::Fail(format!("output `{k}` covers {:?}", f.region)));
                }
                Data::Masks(m) => {
                    if let Some((key, f)) = m.maps.iter().find(|(_, f)| f.region != r) {
                        return Ok(Outcome::Fail(format!(
                            "output `{k}` mask `{key}` covers {:?}",
                            f.region
                        )));
                    }
                }
                _ => {}
            }
        }
        Ok(Outcome::Pass)
    }

    // ---- rule 2
    fn determinism(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let r = self.setup.region;
        let with_threads = |n: u32| EvalOpts {
            threads: Some(n),
            ..self.opts_base()
        };
        let mut compared = 0;
        for set in 0..self.setup.param_sets {
            let mut counts = self.setup.threads.clone();
            if set == 0 {
                counts.extend(self.setup.extra_threads.iter().copied());
            }
            let Some((&first, rest)) = counts.split_first() else {
                continue;
            };
            let base = self.run(set, r, &with_threads(first))?;
            for &n in rest {
                let other = self.run(set, r, &with_threads(n))?;
                if let Err(e) = compare_outputs(&base, &other, 0.0) {
                    return Ok(Outcome::Fail(format!(
                        "param set {set}: {first} and {n} threads differ: {e}"
                    )));
                }
                compared += 1;
            }
        }
        notes.push(format!(
            "{compared} comparisons, thread counts {:?} (+{:?} for set 0)",
            self.setup.threads, self.setup.extra_threads
        ));
        Ok(Outcome::Pass)
    }

    fn tiles_with(
        &self,
        set: u32,
        o: &EvalOpts,
        tol: f32,
    ) -> Result<(Outputs, Outputs, Option<String>), String> {
        let b = self.build(&self.params(set), &Wiring::default())?;
        let whole = self.eval(&b, self.setup.region, o)?;
        let mut parts = Vec::new();
        for t in &self.setup.tiles {
            parts.push(
                self.eval(&b, *t, o)
                    .map_err(|e| format!("tile {t:?}: {e}"))?,
            );
        }
        let tiled = assemble(&parts, self.setup.region)?;
        let fail = compare_outputs(&whole, &tiled, tol).err().map(|e| {
            let seam = match (first_field(&whole), first_field(&tiled)) {
                (Some((_, a)), Some((_, b))) => seams::seam_diff(a, b, &self.setup.tiles, 1)
                    .map(|d| {
                        format!(
                            "; largest error next to a seam {:.3e}, elsewhere {:.3e}, {} pixels differ",
                            d.max_near_seams, d.max_elsewhere, d.differing_pixels
                        )
                    })
                    .unwrap_or_default(),
                _ => String::new(),
            };
            format!("param set {set}: {e}{seam}")
        });
        Ok((whole, tiled, fail))
    }

    fn tile_sets(&self) -> Vec<u32> {
        match self.setup.tier {
            Tier::Quick => vec![0],
            Tier::Full => (0..self.setup.param_sets.min(2)).collect(),
        }
    }

    // ---- rule 3a
    fn tiles_a(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let o = self.opts_direct();
        for set in self.tile_sets() {
            let (_, _, fail) = self.tiles_with(set, &o, self.setup.cfg.tile_tol)?;
            if let Some(f) = fail {
                return Ok(Outcome::Fail(f));
            }
        }
        notes.push(format!(
            "{} tiles at world offset {:?}, tolerance {:e}",
            self.setup.tiles.len(),
            self.setup.region.world_px(),
            self.setup.cfg.tile_tol
        ));
        Ok(Outcome::Pass)
    }

    // ---- rule 3b
    fn tiles_b(&self, notes: &mut Vec<String>, acc: &mut Vec<Accuracy>) -> Result<Outcome, String> {
        let applies = self.global
            || matches!(self.spec.locality, Locality::Halo)
            || !self.spec.context_inputs.is_empty();
        if !applies {
            return Ok(Outcome::Skip(
                "not a Global, Halo or context-input node".into(),
            ));
        }
        let direct = self.run(0, self.setup.region, &self.opts_direct())?;
        for &ctx in &self.setup.coarse_context {
            let o = self.opts_coarse(ctx);
            let (_, tiled, fail) = self.tiles_with(0, &o, self.setup.cfg.tile_tol)?;
            if let Some(f) = fail {
                return Ok(Outcome::Fail(format!(
                    "context {ctx}, halo cap {}: {f}",
                    self.setup.coarse_halo_cap
                )));
            }
            for (port, d) in &direct {
                if let (Data::Field(a), Some(Data::Field(b))) = (d, tiled.get(port))
                    && let Ok(diff) = field_diff(a, b)
                {
                    acc.push(Accuracy::from_diff(port, ctx, &diff));
                }
            }
        }
        notes.push(format!(
            "context resolutions {:?}, halo cap {}",
            self.setup.coarse_context, self.setup.coarse_halo_cap
        ));
        Ok(Outcome::Pass)
    }

    // ---- rule 4
    fn coherence(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        if self.spec.detail {
            return Ok(Outcome::Skip("detail node (exempt)".into()));
        }
        let Some(bound) = self.setup.cfg.coherence_rms else {
            return Ok(Outcome::Skip(
                "no coherence_rms: the pack's structural test (metrics::stream_overlap) applies"
                    .into(),
            ));
        };
        let (lo_res, hi_res) = self.setup.coherence_res;
        let o = self.opts_base();
        let hi = self.run(0, self.setup.world.grid_region(hi_res), &o)?;
        let lo = self.run(0, self.setup.world.grid_region(lo_res), &o)?;
        let mut checked = 0;
        for (port, d) in &hi {
            let pairs: Vec<(String, &Field, &Field)> = match (d, lo.get(port)) {
                (Data::Field(a), Some(Data::Field(b))) => vec![(port.clone(), a, b)],
                (Data::Masks(a), Some(Data::Masks(b))) => a
                    .maps
                    .iter()
                    .filter_map(|(k, f)| {
                        b.maps
                            .get(k)
                            .map(|g| (format!("{port}/{k}"), f.as_ref(), g.as_ref()))
                    })
                    .collect(),
                _ => Vec::new(),
            };
            for (name, a, b) in pairs {
                let down = box_down(a, hi_res / lo_res.max(1))?;
                let mut diff = field_diff(&down, b)?;
                diff.range = crate::metrics::value_range(a);
                notes.push(format!(
                    "`{name}`: rms {:.3e} of the range (bound {bound})",
                    diff.rel_rms()
                ));
                if diff.nonfinite_mismatch > 0 || diff.rel_rms() > bound as f64 {
                    return Ok(Outcome::Fail(format!(
                        "`{name}`: {lo_res} against {hi_res} box-filtered: rms {:.3e} of the range, bound {bound}",
                        diff.rel_rms()
                    )));
                }
                checked += 1;
            }
        }
        if checked == 0 {
            return Ok(Outcome::Skip("no field outputs".into()));
        }
        Ok(Outcome::Pass)
    }

    // ---- rule 5
    fn cancel(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let b = self.build(&self.params(0), &Wiring::default())?;
        let port = self.spec.outputs.first().map(|o| o.id).unwrap_or("out");
        let o = self.opts_base();
        let token = CancelToken::new();
        let done = AtomicBool::new(false);
        let (res, cancelled_at, returned_at) = std::thread::scope(|sc| {
            let h = sc.spawn(|| {
                let r = self
                    .eval_port(&b, b.target, port, self.setup.region, &o, &token)
                    .result;
                done.store(true, Ordering::SeqCst);
                (r, Instant::now())
            });
            let start = Instant::now();
            while start.elapsed() < CANCEL_AFTER && !done.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            let at = if done.load(Ordering::SeqCst) {
                None
            } else {
                token.cancel();
                Some(Instant::now())
            };
            match h.join() {
                Ok((r, t)) => (Ok(r), at, t),
                Err(_) => (Err("the request panicked".to_string()), at, Instant::now()),
            }
        });
        let res = res?;
        let Some(at) = cancelled_at else {
            notes.push("finished before the cancel (nothing to measure)".into());
            return Ok(match res {
                Ok(_) => Outcome::Pass,
                Err(e) => Outcome::Fail(eval_err(&e)),
            });
        };
        let lat = returned_at.saturating_duration_since(at);
        notes.push(format!(
            "returned {:.1} ms after the cancel",
            lat.as_secs_f64() * 1e3
        ));
        match res {
            Err(EvalError::Cancelled) | Ok(_) if lat <= CANCEL_WITHIN => Ok(Outcome::Pass),
            Err(EvalError::Cancelled) | Ok(_) => Ok(Outcome::Fail(format!(
                "returned {:.0} ms after the cancel (bound {} ms)",
                lat.as_secs_f64() * 1e3,
                CANCEL_WITHIN.as_millis()
            ))),
            Err(EvalError::Node { error, .. }) if error.is_cancelled() && lat <= CANCEL_WITHIN => {
                Ok(Outcome::Pass)
            }
            Err(e) => Ok(Outcome::Fail(format!("after cancel: {}", eval_err(&e)))),
        }
    }

    // ---- rule 6
    fn hidden_state(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let o = self.hidden_state_evals(notes)?;
        if o != Outcome::Pass {
            return Ok(o);
        }
        // The same evaluations in a sandboxed child process: no file writes outside ctx.
        let prior = RUNS.with(|r| serde_json::to_string(&*r.borrow()));
        let prior = match prior {
            Ok(p) => p,
            Err(e) => {
                return Ok(not_checked(
                    notes,
                    format!("earlier reports: {e}"),
                    sandbox::FilesMode::from_env(),
                ));
            }
        };
        match sandbox::run_child(self.spec.type_id, &prior) {
            sandbox::ChildOutcome::Checked(c) if c.is_empty() => {
                notes.push(
                    "no file written in the sandbox (cwd, TMPDIR, HOME, XDG_* of a child process)"
                        .into(),
                );
                Ok(Outcome::Pass)
            }
            sandbox::ChildOutcome::Checked(c) => Ok(Outcome::Fail(format!(
                "files written outside ctx (sandbox of a child process): {}",
                c.join(", ")
            ))),
            sandbox::ChildOutcome::TimedOut => Ok(Outcome::Fail(format!(
                "the sandboxed child process did not finish within {} s (set {} to allow more)",
                sandbox::child_timeout().as_secs(),
                sandbox::TIMEOUT_ENV
            ))),
            sandbox::ChildOutcome::NotChecked(why) => {
                Ok(not_checked(notes, why, sandbox::FilesMode::from_env()))
            }
        }
    }

    /// The evaluations of rule 6 (also run in the sandboxed child process).
    fn hidden_state_evals(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let r = self.setup.region;
        let o = self.opts_base();
        let other = if self.setup.param_sets > 1 { 1 } else { 0 };
        let a1 = self.run(0, r, &o)?;
        let _ = self.run(other, r, &o)?;
        let a2 = self.run(0, r, &o)?;
        if let Err(e) = compare_outputs(&a1, &a2, 0.0) {
            return Ok(Outcome::Fail(format!(
                "the same request gave other bits after another run (hidden state): {e}"
            )));
        }
        let optional: Vec<&str> = self
            .spec
            .inputs
            .iter()
            .filter(|i| !i.required)
            .map(|i| i.id)
            .collect();
        if !optional.is_empty() {
            let b = self.build(
                &self.params(0),
                &Wiring {
                    skip_optional: true,
                    ..Wiring::default()
                },
            )?;
            if let Err(e) = self.eval(&b, r, &o) {
                return Ok(Outcome::Fail(format!(
                    "optional inputs {optional:?} not connected: {e}"
                )));
            }
            notes.push(format!("ran without optional inputs {optional:?}"));
        }
        Ok(Outcome::Pass)
    }

    // ---- rule 7
    fn finite(&self) -> Result<Outcome, String> {
        let o = self.opts_base();
        for set in 0..self.setup.param_sets {
            let out = self.run(set, self.setup.region, &o)?;
            if let Err(e) = all_finite(&out) {
                return Ok(Outcome::Fail(format!("param set {set}: {e}")));
            }
        }
        let far = self.run(0, self.setup.far_corner, &o)?;
        if let Err(e) = all_finite(&far) {
            return Ok(Outcome::Fail(format!(
                "far corner of the 256K grid {:?}: {e}",
                self.setup.far_corner.world_px()
            )));
        }
        Ok(Outcome::Pass)
    }

    // ---- rule 8
    fn volume(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        if !self.setup.cfg.volume {
            return Ok(Outcome::Skip("the node does not declare volume".into()));
        }
        let Some((pin, pout)) = height_pair(self.spec) else {
            return Err("volume declared but no Height input/output pair".into());
        };
        let r = self.setup.world.grid_region(self.setup.size);
        let o = self.opts_base();
        for painted in [false, true] {
            let w = Wiring {
                height: Some(Terrain::CompactHill),
                painted_mask: painted,
                ..Wiring::default()
            };
            let b = self.build(&self.params(0), &w)?;
            if let Some(n) = &b.note
                && painted
            {
                notes.push(n.clone());
                continue;
            }
            let before = self.source(&b, pin, r, &o)?;
            let after = self
                .eval_port(&b, b.target, pout, r, &o, &CancelToken::new())
                .result
                .map_err(|e| eval_err(&e))?;
            let (Some(before), Some(after)) = (before.as_field(), after.as_field()) else {
                return Err("volume: primary pair is not a field".into());
            };
            let before = before.crop(&r).map_err(|e| e.to_string())?;
            let dm = volume::mean_change(&before, after, r).map_err(|e| e.to_string())?;
            let mut d = after.as_ref().clone();
            for (v, b0) in d.data_mut().iter_mut().zip(before.data()) {
                *v -= b0;
            }
            let ma = volume::mean_abs(&d, r).map_err(|e| e.to_string())?;
            let which = if painted { "painted mask" } else { "plain" };
            notes.push(format!(
                "{which}: mean change {dm:.3e} m, mean |change| {ma:.3e} m"
            ));
            if dm.is_nan() || dm.abs() > VOLUME_TOL * ma + VOLUME_ABS_TOL_M {
                return Ok(Outcome::Fail(format!(
                    "{which}: mean height changed by {dm:.3e} m, bound {VOLUME_TOL} x mean |change| = {:.3e} m",
                    VOLUME_TOL * ma
                )));
            }
        }
        Ok(Outcome::Pass)
    }

    // ---- rule 9
    fn bypass(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        if let Some(fail) = self.check_primary_bypass(notes)? {
            return Ok(fail);
        }
        Ok(self.check_param_round_trip()?.unwrap_or(Outcome::Pass))
    }

    /// Bypass gives the primary input's bits; a node without a primary pair fails when it has
    /// a field input with a matching output. `Some` is a failure.
    fn check_primary_bypass(&self, notes: &mut Vec<String>) -> Result<Option<Outcome>, String> {
        let spec = self.spec;
        match spec.primary {
            None => {
                let pair = spec
                    .inputs
                    .iter()
                    .filter(|i| !i.variadic && i.kind.field_kind().is_some())
                    .find_map(|i| {
                        spec.outputs
                            .iter()
                            .find(|o| o.kind == i.kind)
                            .map(|o| (i.id, o.id))
                    });
                if let Some((i, o)) = pair
                    && self.setup.cfg.no_primary
                {
                    notes.push(format!(
                        "no primary pair on purpose (`{i}`, `{o}`): muted, the node gives zeros"
                    ));
                    return Ok(None);
                }
                if let Some((i, o)) = pair {
                    return Ok(Some(Outcome::Fail(format!(
                        "no primary pair: bypass would give zeros; declare primary (`{i}`, `{o}`)"
                    ))));
                }
                notes.push("no primary pair (no field input with a matching output)".into());
            }
            Some((pin, pout)) => {
                let r = self.setup.region;
                let o = self.opts_base();
                let b = self.build(
                    &self.params(0),
                    &Wiring {
                        bypass: true,
                        ..Wiring::default()
                    },
                )?;
                let out = self
                    .eval_port(&b, b.target, pout, r, &o, &CancelToken::new())
                    .result
                    .map_err(|e| format!("bypass: {}", eval_err(&e)))?;
                let src = self.source(&b, pin, r, &o)?;
                if let Err(e) = compare_data(&src, &out, 0.0) {
                    return Ok(Some(Outcome::Fail(format!(
                        "bypass output `{pout}` is not the input `{pin}`: {e}"
                    ))));
                }
            }
        }
        Ok(None)
    }

    /// Every parameter set round-trips through JSON, bytes and normal form. `Some` is a
    /// failure.
    fn check_param_round_trip(&self) -> Result<Option<Outcome>, String> {
        let spec = self.spec;
        for set in 0..self.setup.param_sets {
            let p = self.params(set);
            let back = Params::from_json(&p.to_json()).map_err(|e| e.to_string())?;
            if back != p || back.canonical_bytes() != p.canonical_bytes() {
                return Ok(Some(Outcome::Fail(format!(
                    "param set {set} does not round-trip through JSON"
                ))));
            }
            let (a, b) = (
                Params::normalize(spec.params, &p),
                Params::normalize(spec.params, &back),
            );
            if a != b {
                return Ok(Some(Outcome::Fail(format!(
                    "param set {set}: normal forms differ after JSON"
                ))));
            }
        }
        Ok(None)
    }

    // ---- rule 10
    fn declared(&self) -> Result<Outcome, String> {
        let r = self.setup.region;
        let big = r.expand_px(PROBE_MARGIN_PX);
        let o = self.opts_direct();
        let a = self.run(0, r, &o)?;
        let b = crop_outputs(&self.run(0, big, &o)?, &r)?;
        match compare_outputs(&b, &a, self.setup.cfg.tile_tol) {
            Ok(()) => Ok(Outcome::Pass),
            Err(e) => Ok(Outcome::Fail(format!(
                "the result at the region's edge depends on the request (reads outside the declared input regions?): {e}"
            ))),
        }
    }

    // ---- rule 11
    fn speed(&self, notes: &mut Vec<String>) -> Result<Outcome, String> {
        let Some(max) = self.setup.cfg.max_ns_per_px else {
            return Ok(Outcome::Skip("no speed guideline for this node".into()));
        };
        let b = self.build(&self.params(0), &Wiring::default())?;
        let port = self.spec.outputs.first().map(|o| o.id).unwrap_or("out");
        let o = EvalOpts {
            threads: Some(1),
            fuse: false,
            ..self.opts_base()
        };
        let mut best = Duration::MAX;
        for _ in 0..SPEED_RUNS {
            let out = self.eval_port(
                &b,
                b.target,
                port,
                self.setup.region,
                &o,
                &CancelToken::new(),
            );
            out.result.map_err(|e| eval_err(&e))?;
            let t: Duration = out
                .report
                .timings
                .iter()
                .filter(|t| t.node == b.target && !t.cached)
                .map(|t| t.time)
                .sum();
            best = best.min(t);
        }
        let ns = best.as_secs_f64() * 1e9 / self.setup.region.pixel_count().max(1) as f64;
        notes.push(format!(
            "{ns:.1} ns per pixel on one thread (best of {SPEED_RUNS})"
        ));
        if ns > max as f64 {
            Ok(Outcome::Fail(format!(
                "{ns:.0} ns per pixel, guideline {max} ns (a slower node says so in its docs page and sets max_ns_per_px)"
            )))
        } else {
            Ok(Outcome::Pass)
        }
    }
}

/// A field-kind helper for packs' own tests: the fixture value a harness source gives for an
/// input of `kind` on `r` (slot 0 of input number `k` in the spec's input list).
pub fn fixture_input(kind: FieldKind, k: usize, world: &WorldInfo, r: Region) -> Field {
    fixtures::field_of(kind, (k as u32) * 16 + 1, world, r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::EvalCtx;
    use terrane_core::error::NodeError;
    use terrane_core::params::ParamSpec;
    use terrane_core::spec::{InputSpec, OutputSpec};

    #[test]
    fn a_skipped_file_check_passes_with_a_note_unless_required() {
        for mode in [sandbox::FilesMode::Auto, sandbox::FilesMode::Off] {
            let mut notes = Vec::new();
            let o = not_checked(&mut notes, "no test thread".into(), mode);
            assert_eq!(o, Outcome::Pass);
            assert_eq!(
                notes,
                ["file writes outside ctx not checked: no test thread"]
            );
        }
        let mut notes = Vec::new();
        let o = not_checked(
            &mut notes,
            "no test thread".into(),
            sandbox::FilesMode::Require,
        );
        assert!(
            matches!(&o, Outcome::Fail(m) if m.contains("TERRANE_RULE6_FILES=require") && m.contains("no test thread")),
            "{o:?}"
        );
        assert!(notes.is_empty());
    }

    static P_GAIN: &[ParamSpec] = &[ParamSpec::float("gain", "Gain", 0.0, 4.0, 1.0)];
    static GAIN: NodeSpec = NodeSpec {
        params: P_GAIN,
        inputs: &[
            InputSpec::new("height", "Height", PortKind::Height),
            InputSpec::new("detail", "Detail", PortKind::Mask).optional(),
        ],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        primary: Some(("height", "height")),
        maskable: true,
        ..NodeSpec::new("unit.gain", "Gain", "unit")
    };
    /// out = height * gain (+ detail if connected).
    struct Gain;
    impl Node for Gain {
        fn spec(&self) -> &'static NodeSpec {
            &GAIN
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let g = ctx.p().float32("gain")?;
            let r = ctx.region();
            let h = ctx
                .field("height")
                .ok_or(NodeError::MissingInput("height".into()))?;
            let mut o = h.crop(&r)?;
            let d = ctx.field("detail").map(|d| d.crop(&r)).transpose()?;
            for (i, v) in o.data_mut().iter_mut().enumerate() {
                *v = *v * g + d.as_ref().map_or(0.0, |d| d.data()[i]);
            }
            ctx.set("height", o);
            Ok(())
        }
    }

    #[test]
    fn rule_numbers_and_titles() {
        let n: Vec<_> = Rule::ALL.iter().map(|r| r.number()).collect();
        assert_eq!(
            n,
            [
                "1", "2", "3a", "3b", "4", "5", "6", "7", "8", "9", "10", "11"
            ]
        );
        assert!(Rule::ALL.iter().all(|r| !r.title().is_empty()));
    }

    #[test]
    fn a_good_pointwise_node_passes_every_rule() {
        let small = ConformanceCfg {
            size: 128,
            ..ConformanceCfg::for_locality(Locality::Pointwise)
        };
        let rep = Checker::new(Arc::new(Gain)).cfg(small).run();
        assert!(rep.is_ok(), "{}", rep.summary());
        assert!(rep.passed(Rule::TilesA) && rep.skipped(Rule::TilesB));
        assert!(rep.skipped(Rule::Volume));
        assert!(rep.passed(Rule::Speed));
        assert!(rep.summary().contains("rule  3a"));
    }

    #[test]
    fn only_runs_the_chosen_rules_and_check_pack_reports_problems() {
        let rep = Checker::new(Arc::new(Gain)).only(&[Rule::Bypass]).run();
        assert_eq!(rep.results.len(), 1);
        assert!(rep.passed(Rule::Bypass));
        assert_eq!(rep.outcome(Rule::Cancel), None);

        static BAD: NodeSpec = NodeSpec::new("Bad-Id", "", "x");
        struct Bad;
        impl Node for Bad {
            fn spec(&self) -> &'static NodeSpec {
                &BAD
            }
            fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
                Ok(())
            }
        }
        let pack = check_pack(|r| r.add(Bad), Tier::Quick);
        assert!(!pack.is_ok());
        assert!(!pack.problems.is_empty());
        assert!(pack.nodes.is_empty());
        let rep = check_node(Arc::new(Bad), Tier::Quick);
        assert!(!rep.spec_problems.is_empty() && !rep.is_ok() && rep.results.is_empty());
        assert!(pack.summary().contains("registry:"));
    }

    #[test]
    fn compare_and_assemble_helpers() {
        let r = Region::on_grid(1.0, 1, 1, 6, 6);
        let w = WorldInfo::default();
        let f = fixtures::terrain(Terrain::Rolling, 0, &w, r);
        let tiles = crate::cfg::tile_layout(&r);
        let parts: Vec<Outputs> = tiles
            .iter()
            .map(|t| {
                let mut o = Outputs::new();
                o.insert("h".into(), Data::from(f.crop(t).unwrap()));
                o.insert(
                    "m".into(),
                    Data::Masks(Arc::new(fixtures::masks(&w, 0, *t).unwrap())),
                );
                o
            })
            .collect();
        let a = assemble(&parts, r).unwrap();
        let mut whole = Outputs::new();
        whole.insert("h".into(), Data::from(f.clone()));
        whole.insert(
            "m".into(),
            Data::Masks(Arc::new(fixtures::masks(&w, 0, r).unwrap())),
        );
        compare_outputs(&whole, &a, 0.0).unwrap();
        let mut g = f.clone();
        g.data_mut()[0] += 1.0;
        assert!(compare_data(&Data::from(f.clone()), &Data::from(g.clone()), 0.0).is_err());
        assert!(compare_data(&Data::from(f.clone()), &Data::from(g), 1.0).is_ok());
        assert!(compare_data(&Data::from(f.clone()), &whole["m"], 1.0).is_err());
        let c = crop_outputs(&whole, &tiles[4]).unwrap();
        assert_eq!(c["h"].as_field().unwrap().region, tiles[4]);
        assert!(all_finite(&whole).is_ok());
        let mut nan = Outputs::new();
        nan.insert(
            "x".into(),
            Data::from(Field::filled(FieldKind::Mask, r, f32::NAN)),
        );
        assert!(all_finite(&nan).is_err());
        assert_eq!(fixture_input(FieldKind::Height, 0, &w, r).region, r);
    }
}
