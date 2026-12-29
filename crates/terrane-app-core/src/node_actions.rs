//! Node actions and the application of `ActionResult` (plan 2.3, 2.8). Owner: A1.
//!
//! [`start`] runs a node action (`NodeSpec.actions`) on a worker thread: it evaluates the inputs
//! the action asks for (`Node::action_inputs_res`) with the bridge's engine, then calls
//! `run_action` inside the evaluation pool, guarded against panics. The UI thread polls the
//! [`NodeActionJob`] each frame and hands the result to [`apply_result`], which applies it as one
//! transaction (one undo step) or reports the written file or image:
//!
//! | `ActionResult` | Applied as |
//! |---|---|
//! | `ParamEdits` | `SetParam` edits on the node |
//! | `GraphEdits` | `Edit::Graph` (new node ids made fresh, new nodes placed left of the node) |
//! | `Paths` | the node's first Paths parameter; if it has none, a new node with a Paths parameter, wired to the Path input of the node when there is exactly one (the wire that was there goes) |
//! | `Palette` | `PutPalette` (user palettes) |
//! | `ResourceEdit` | `SetResource` |
//! | `FileWritten` | no edit; a toast with the path |
//! | `Image` | no edit; kept as the node's action image for the viewport |

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::{Receiver, TryRecvError, bounded};
use terrane_core::ctx::{MemBackend, Quality, ViewInfo};
use terrane_core::data::PortKind;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphOp, GraphPatch, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::ActionResult;
use terrane_core::params::{ParamKind, ParamValue};
use terrane_core::registry::Registry;
use terrane_core::spec::InputSpec;
use terrane_core::world::WorldInfo;

use crate::edits::{Edit, EditError, Transaction};
use crate::state::document::Document;

/// Name of the worker thread of a node action.
pub const ACTION_THREAD: &str = "terrane-action";
/// Resolution of inputs when an action asks for inputs without a resolution.
pub const DEFAULT_ACTION_RES: u32 = 512;
/// Offset of nodes an action adds, left of the acting node (canvas units).
pub const NEW_NODE_OFFSET: [f32; 2] = [-240.0, 0.0];

/// Everything a worker needs, captured on the UI thread.
pub struct ActionRequest {
    pub node: NodeId,
    pub action: String,
    pub out_dir: Option<PathBuf>,
    pub view: ViewInfo,
}

/// A running node action.
pub struct NodeActionJob {
    pub node: NodeId,
    pub action: String,
    /// The action's label ("Measure level").
    pub label: String,
    rx: Receiver<Result<ActionResult, String>>,
    cancel: Arc<AtomicBool>,
    token: CancelToken,
}

impl std::fmt::Debug for NodeActionJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NodeActionJob({:?} {})", self.node, self.action)
    }
}

impl NodeActionJob {
    /// The result once it is there (never waits).
    pub fn poll(&self) -> Option<Result<ActionResult, String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the action stopped".into())),
        }
    }

    /// Wait for the result (tests and scripts; never on the UI thread).
    pub fn wait(&self, timeout: std::time::Duration) -> Option<Result<ActionResult, String>> {
        self.rx.recv_timeout(timeout).ok()
    }

    /// Ask the action to stop.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        self.token.cancel();
    }
}

/// Start a node action on a worker. Checks the node and the action on the calling thread.
pub fn start(
    doc: &Document,
    registry: &Arc<Registry>,
    engine: &Arc<Engine>,
    opts: EvalOpts,
    req: ActionRequest,
) -> Result<NodeActionJob, String> {
    let nd = doc
        .project
        .graph
        .nodes
        .get(&req.node)
        .ok_or_else(|| format!("There is no node {}.", req.node.0))?;
    let node = registry
        .get(&nd.type_id)
        .cloned()
        .ok_or_else(|| format!("The node type `{}` is not installed.", nd.type_id))?;
    let spec = node.spec();
    let aspec = spec
        .action(&req.action)
        .ok_or_else(|| format!("{} has no action `{}`.", spec.label, req.action))?;
    if aspec.needs.out_dir && req.out_dir.is_none() {
        return Err(format!("{}: choose an output folder first.", aspec.label));
    }
    let params = nd.params.clone();
    let world: WorldInfo = doc.project.world.clone();
    let snap = doc.snapshot();
    let label = aspec.label.to_string();
    let inputs_res = node.action_inputs_res(&req.action, &params);
    let (tx, rx) = bounded(1);
    let cancel = Arc::new(AtomicBool::new(false));
    let token = CancelToken::new();
    let job = NodeActionJob {
        node: req.node,
        action: req.action.clone(),
        label,
        rx,
        cancel: cancel.clone(),
        token: token.clone(),
    };
    let engine = engine.clone();
    let id = req.node;
    let work = move || {
        let res = inputs_res.unwrap_or(DEFAULT_ACTION_RES);
        let region = world.preview_region(world.preview_res(res));
        let run = || -> Result<ActionResult, String> {
            let mut b = MemBackend::new(spec, region)
                .with_world(world.clone())
                .with_seed(world.seed)
                .with_quality(Quality::Final)
                .with_params(&params)
                .map_err(|e| e.to_string())?
                .with_action_target(id, Arc::new(snap.doc().clone()));
            for (_, v) in params.iter() {
                if let ParamValue::Paint(Some(rid)) = v
                    && let Some(r) = opts.resources.get(*rid)
                {
                    b = b.resource(*rid, (*r).clone());
                }
            }
            if inputs_res.is_some() {
                for inp in spec.inputs {
                    for src in snapshot_inputs(&snap, id, inp.id) {
                        let d = engine
                            .evaluate(&snap, &src, region, &opts, &token)
                            .map_err(|e| format!("input `{}`: {e}", inp.id))?;
                        b = b.input(inp.id, d);
                    }
                }
            }
            if cancel.load(Ordering::Acquire) {
                return Err("cancelled".into());
            }
            let threads = opts.threads.unwrap_or(1);
            let pool = engine.pool_for(threads).map_err(|e| e.to_string())?;
            pool.install(|| b.run_action(node.as_ref(), &req.action, req.view, req.out_dir.clone()))
                .map_err(|e| e.to_string())
        };
        let _ = tx.send(run());
    };
    std::thread::Builder::new()
        .name(ACTION_THREAD.into())
        .spawn(work)
        .map_err(|e| format!("cannot start the action: {e}"))?;
    Ok(job)
}

fn snapshot_inputs(
    snap: &GraphSnapshot,
    id: NodeId,
    port: &str,
) -> Vec<terrane_core::graph::PortRef> {
    snap.inputs(id, port).into_iter().cloned().collect()
}

/// What applying a result did.
#[derive(Debug)]
pub enum Applied {
    /// A transaction to commit as one undo step; `select` are nodes it adds.
    Edits {
        tx: Transaction,
        select: Vec<NodeId>,
    },
    /// The action wrote a file.
    File(PathBuf),
    /// The action made an image (shown by the viewport).
    Image(Field),
}

/// Turn an action result into a transaction (or a file or image). The caller commits the
/// transaction; nothing is applied here.
pub fn apply_result(
    doc: &Document,
    registry: &Registry,
    node: NodeId,
    label: &str,
    result: ActionResult,
) -> Result<Applied, EditError> {
    let nd = doc
        .project
        .graph
        .nodes
        .get(&node)
        .ok_or(EditError::NoNode(node))?;
    let mut tx = Transaction::new(label);
    let mut select = Vec::new();
    match result {
        ActionResult::ParamEdits(edits) => {
            for e in edits {
                tx.push(Edit::SetParam {
                    node,
                    param: e.param,
                    value: Some(e.value),
                });
            }
        }
        ActionResult::GraphEdits(patch) => {
            let mut patch = patch.with_fresh_ids(&doc.project.graph);
            let base = nd.pos;
            for op in &mut patch.ops {
                if let GraphOp::AddNode { id, node: n } = op {
                    if n.pos == [0.0, 0.0] {
                        n.pos = [base[0] + NEW_NODE_OFFSET[0], base[1] + NEW_NODE_OFFSET[1]];
                    }
                    select.push(*id);
                }
            }
            tx.push(Edit::Graph(patch));
        }
        ActionResult::Paths(paths) => {
            let own = registry.spec(&nd.type_id).and_then(|s| {
                s.params
                    .iter()
                    .find(|p| matches!(p.kind, ParamKind::Paths { .. }))
            });
            match own {
                Some(p) => tx.push(Edit::SetParam {
                    node,
                    param: p.id.into(),
                    value: Some(ParamValue::Paths(paths)),
                }),
                None => {
                    let (type_id, param) = paths_source(registry).ok_or_else(|| {
                        EditError::Refused(
                            "No installed node can hold paths; the result was not kept.".into(),
                        )
                    })?;
                    let mut n = NodeDoc::new(type_id);
                    n.params.set(param, ParamValue::Paths(paths));
                    n.pos = [nd.pos[0] + NEW_NODE_OFFSET[0], nd.pos[1] + 120.0];
                    let id = NodeId(doc.project.graph.next_id);
                    select.push(id);
                    let mut ops = vec![GraphOp::AddNode { id, node: n }];
                    ops.extend(paths_wire(doc, registry, (id, type_id), node));
                    tx.push(Edit::Graph(GraphPatch { ops }));
                }
            }
        }
        ActionResult::Palette(p) => tx.push(Edit::PutPalette(p)),
        ActionResult::ResourceEdit(id, r) => {
            let name = doc
                .project
                .resources
                .meta(id)
                .map(|m| m.name.clone())
                .unwrap_or_else(|| match &r {
                    terrane_core::data::Resource::Bytes { name, .. } => name.clone(),
                    _ => format!("resource {}", id.0),
                });
            tx.push(Edit::SetResource {
                id,
                value: Some((name, r)),
            });
        }
        ActionResult::FileWritten(p) => return Ok(Applied::File(p)),
        ActionResult::Image(f) => return Ok(Applied::Image(f)),
    }
    Ok(Applied::Edits { tx, select })
}

/// The edits that connect the new paths node `source` (id and type) to the Path input of `node`,
/// so that the result of the action has an effect at once. The node that was wired there keeps
/// its paths, but loses this wire. Empty when the node has no Path input, or more than one: then
/// it is not clear where the paths belong.
fn paths_wire(
    doc: &Document,
    registry: &Registry,
    source: (NodeId, &str),
    node: NodeId,
) -> Vec<GraphOp> {
    let graph = &doc.project.graph;
    let spec_of = |type_id: &str| registry.spec(type_id);
    let output =
        spec_of(source.1).and_then(|s| s.outputs.iter().find(|o| o.kind == PortKind::Path));
    let inputs: Vec<&InputSpec> = (graph.nodes.get(&node))
        .and_then(|n| spec_of(&n.type_id))
        .map(|s| {
            s.inputs
                .iter()
                .filter(|i| i.kind == PortKind::Path)
                .collect()
        })
        .unwrap_or_default();
    let (Some(output), [input]) = (output, inputs.as_slice()) else {
        return Vec::new();
    };
    if input.variadic {
        return Vec::new();
    }
    let to = PortRef::new(node, input.id);
    let mut ops: Vec<GraphOp> = (graph.edges.iter())
        .filter(|e| e.to == to)
        .map(|e| GraphOp::Disconnect(e.clone()))
        .collect();
    ops.push(GraphOp::Connect(Edge {
        from: PortRef::new(source.0, output.id),
        to,
        slot: 0,
    }));
    ops
}

/// A node type that holds paths: a Vector node with a Paths parameter and no required input
/// (the first by type id). Returns the type id and the parameter id.
pub fn paths_source(registry: &Registry) -> Option<(&'static str, &'static str)> {
    let mut v: Vec<(&'static str, &'static str)> = registry
        .iter()
        .map(|n| n.spec())
        .filter(|s| s.inputs.iter().all(|i| !i.required))
        .filter(|s| matches!(s.locality, terrane_core::spec::Locality::Vector))
        .filter_map(|s| {
            s.params
                .iter()
                .find(|p| matches!(p.kind, ParamKind::Paths { .. }))
                .map(|p| (s.type_id, p.id))
        })
        .collect();
    v.sort();
    v.first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edits::apply_all;
    use std::time::Duration;
    use terrane_core::eval::budget::Budget;
    use terrane_core::node::ParamEdit;
    use terrane_core::paths::PathSet;

    fn registry() -> Arc<Registry> {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        Arc::new(r)
    }

    fn doc_with(type_id: &str) -> (Document, NodeId) {
        let mut d = Document::new("t");
        let id = NodeId(d.project.graph.next_id);
        d.project.graph.next_id += 1;
        d.project.graph.nodes.insert(id, NodeDoc::new(type_id));
        (d, id)
    }

    fn req(node: NodeId, action: &str) -> ActionRequest {
        ActionRequest {
            node,
            action: action.into(),
            out_dir: None,
            view: ViewInfo::default(),
        }
    }

    #[test]
    fn start_checks_on_the_calling_thread_and_runs_on_a_worker() {
        let reg = registry();
        let engine = Arc::new(Engine::new(reg.clone(), Budget::default()));
        let (d, a) = doc_with("trial.actions");
        let opts = EvalOpts::default();
        assert!(start(&d, &reg, &engine, opts.clone(), req(NodeId(99), "measure")).is_err());
        assert!(start(&d, &reg, &engine, opts.clone(), req(a, "nope")).is_err());
        let e = start(&d, &reg, &engine, opts.clone(), req(a, "export_stats")).unwrap_err();
        assert!(e.contains("output folder"), "{e}");
        let job = start(&d, &reg, &engine, opts.clone(), req(a, "palette")).expect("start");
        assert_eq!(job.label, "Make palette");
        assert!(format!("{job:?}").contains("palette"));
        let r = job.wait(Duration::from_secs(60)).expect("done");
        assert!(matches!(r, Ok(ActionResult::Palette(_))));
        // a cancelled job reports an error or its result, never hangs
        let job = start(&d, &reg, &engine, opts, req(a, "add_source")).expect("start");
        job.cancel();
        assert!(job.wait(Duration::from_secs(60)).is_some());
        // the worker closes its channel a moment after it sent the result
        let end = std::time::Instant::now() + Duration::from_secs(60);
        while job.poll().is_none() {
            assert!(std::time::Instant::now() < end, "the worker does not end");
            std::thread::yield_now();
        }
    }

    #[test]
    fn results_become_transactions() {
        let reg = registry();
        let (d, a) = doc_with("trial.actions");
        let edits = ActionResult::ParamEdits(vec![ParamEdit {
            param: "level".into(),
            value: ParamValue::Float(5.0),
        }]);
        match apply_result(&d, &reg, a, "Measure level", edits).expect("apply") {
            Applied::Edits { tx, select } => {
                assert_eq!(tx.label, "Measure level");
                assert_eq!(tx.edits.len(), 1);
                assert!(select.is_empty());
            }
            other => panic!("{other:?}"),
        }
        // paths on a node without a Paths parameter make a new path node
        match apply_result(
            &d,
            &reg,
            a,
            "Trace",
            ActionResult::Paths(PathSet::default()),
        )
        .expect("apply")
        {
            Applied::Edits { select, .. } => assert_eq!(select.len(), 1),
            other => panic!("{other:?}"),
        }
        // on a node with one, the parameter is set
        let (pd, p) = doc_with("trial.path");
        match apply_result(
            &pd,
            &reg,
            p,
            "Trace",
            ActionResult::Paths(PathSet::default()),
        )
        .expect("apply")
        {
            Applied::Edits { tx, select } => {
                assert!(select.is_empty());
                assert!(matches!(tx.edits[0], Edit::SetParam { .. }));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            apply_result(&d, &reg, a, "F", ActionResult::FileWritten("x".into())),
            Ok(Applied::File(_))
        ));
        assert!(
            apply_result(
                &d,
                &reg,
                NodeId(77),
                "F",
                ActionResult::Paths(PathSet::default())
            )
            .is_err()
        );
        // no node can hold paths
        let empty = Registry::new();
        assert!(apply_result(&d, &empty, a, "T", ActionResult::Paths(PathSet::default())).is_err());
        assert_eq!(paths_source(&reg), Some(("trial.path", "paths")));
        assert_eq!(paths_source(&empty), None);
    }

    /// A node like Route Grade: it reads its route from a wire.
    struct Road;
    static ROAD: terrane_core::spec::NodeSpec = terrane_core::spec::NodeSpec {
        inputs: &[
            InputSpec::new("height", "Height", PortKind::Height),
            InputSpec::new("route", "Route", PortKind::Path),
        ],
        outputs: &[terrane_core::spec::OutputSpec::new(
            "height",
            "Height",
            PortKind::Height,
        )],
        ..terrane_core::spec::NodeSpec::new("test.road", "Road", "test")
    };
    impl terrane_core::node::Node for Road {
        fn spec(&self) -> &'static terrane_core::spec::NodeSpec {
            &ROAD
        }
        fn eval(
            &self,
            _: &mut terrane_core::ctx::EvalCtx,
        ) -> Result<(), terrane_core::error::NodeError> {
            Ok(())
        }
    }

    #[test]
    fn new_paths_take_the_wire_of_the_only_path_input() {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        r.add(Road);
        assert!(r.spec("test.road").is_some(), "the stub is not valid");
        for wired in [false, true] {
            let mut d = Document::new("t");
            let g = &mut d.project.graph;
            let old = g.add_node(NodeDoc::new("trial.path"));
            let road = g.add_node(NodeDoc::new("test.road"));
            let e = |a: NodeId| Edge {
                from: PortRef::new(a, "paths"),
                to: PortRef::new(road, "route"),
                slot: 0,
            };
            if wired {
                g.connect(e(old)).expect("wire");
            }
            let before = g.clone();
            let paths = ActionResult::Paths(PathSet::default());
            let Applied::Edits { tx, select } =
                apply_result(&d, &r, road, "Assist route", paths).expect("apply")
            else {
                panic!("not edits");
            };
            assert_eq!(tx.edits.len(), 1, "one undo step");
            let inverse = apply_all(&tx.edits, &mut d).expect("commit");
            let g = &d.project.graph;
            assert_eq!(g.edges, vec![e(select[0])], "wired: {wired}");
            assert!(g.nodes.contains_key(&old), "the old paths stay");
            apply_all(&inverse, &mut d).expect("undo");
            assert_eq!(d.project.graph.edges, before.edges);
            assert_eq!(d.project.graph.nodes, before.nodes);
        }
    }

    #[test]
    fn expand_replaces_the_node_and_rewires_it() {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        terrane_pack_surface::register(&mut r);
        let reg = Arc::new(r);
        let engine = Arc::new(Engine::new(reg.clone(), Budget::default()));
        let mut d = Document::new("t");
        let g = &mut d.project.graph;
        let src = g.add_node(NodeDoc::new("trial.noise"));
        let mut n = NodeDoc::new("surface.surface_style");
        n.pos = [100.0, 50.0];
        let ss = g.add_node(n);
        let sink = g.add_node(NodeDoc::new("trial.blur"));
        let e = |a: NodeId, b: NodeId| Edge {
            from: PortRef::new(a, "height"),
            to: PortRef::new(b, "height"),
            slot: 0,
        };
        g.connect(e(src, ss)).expect("wire in");
        g.connect(e(ss, sink)).expect("wire out");
        let before = d.project.graph.clone();
        let job = start(&d, &reg, &engine, EvalOpts::default(), req(ss, "expand")).expect("start");
        let res = job
            .wait(Duration::from_secs(60))
            .expect("done")
            .expect("expand");
        let Applied::Edits { tx, select } =
            apply_result(&d, &reg, ss, "Expand", res).expect("apply")
        else {
            panic!("not edits");
        };
        assert_eq!(tx.edits.len(), 1, "one undo step");
        let mut after = d.clone();
        let inverse = apply_all(&tx.edits, &mut after).expect("commit");
        let g = &after.project.graph;
        assert!(!g.nodes.contains_key(&ss), "the node is replaced");
        assert_eq!(select.len(), g.nodes.len() - 2);
        assert!(select.len() >= 2);
        let first = select[0];
        let last = *select.last().expect("stages");
        assert!(g.nodes[&first].type_id.starts_with("surface."));
        assert!(g.edges.contains(&e(src, first)), "input rewired");
        assert!(g.edges.contains(&e(last, sink)), "output rewired");
        for w in select.windows(2) {
            assert!(g.edges.contains(&e(w[0], w[1])), "stages chained");
        }
        assert!(g.check(&reg).is_empty(), "{:?}", g.check(&reg));
        apply_all(&inverse, &mut after).expect("undo");
        assert_eq!(after.project.graph.nodes, before.nodes);
    }
}
