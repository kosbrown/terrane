//! Drag-to-create registry sweep (HL28; hesiod-review L28, own design).
//!
//! A wire dragged from a port and dropped on empty canvas opens quick-add filtered to the nodes
//! that fit the wire (plan 4 "Graph", A3), and the picked node is connected at once. This test
//! drags from every port of every node type of the shipping registry (every pack plus the trial
//! pack, as the app with `trial-nodes` has it) and checks, for each drag:
//!
//! 1. **Only compatible nodes are offered.** A node is offered exactly when one of its ports on
//!    the other side takes the wire's kind without a Convert node (`Direct` or `Implicit`,
//!    `PortKind::connect_to`). An offered node without such a port fails the sweep; so does a
//!    fitting node that is not offered.
//! 2. **The offer is ordered and stable.** By label, then type id; what the pop-up lists for an
//!    empty query is the same list.
//! 3. **The first wire follows one fixed rule.** Of the fitting ports of the new node, the primary
//!    port wins, then (for a wire from an output) the port of the chains table, then a port with
//!    the same label, then a port of exactly the wire's kind, then any fitting port; ties go to
//!    the first in card order. The pick must be that port, the plan must add one node and one
//!    wire (no Convert node), and the wired graph must not gain a graph-check issue.
//! 4. **The wires of the other inputs are safe.** A second sweep adds every node type after every
//!    node of a finished terrain and connects its other inputs. Every such wire must go to a free
//!    single input that is no control, must fit without a Convert node, and must add no
//!    graph-check issue; no wire that was there is gone. After a selected node (Tab, the library)
//!    this holds for the first wire too: only a wire that the user pulls goes to a control.
//! 5. **No required input stays open when it has a clear source.** For each required input of the
//!    new node the test looks for the source itself, by the written rule, and compares.
//!
//! The rules are stated here independently of `terrane_app_core::wiring` and `ops`, as a rank, so
//! the test does not just repeat the code under test. The planted tests feed the checks a wrong
//! offer and a wrong wire and require a failure, so the sweep cannot pass vacuously.

use std::collections::BTreeMap;

use terrane_app_core::guide::chains::Chains;
use terrane_app_core::guide::find::{Finder, Scene};
use terrane_app_core::wiring::AddRules;
use terrane_core::data::{Connect, PortKind};
use terrane_core::graph::{
    Edge, GraphDoc, GraphIssue, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef, links,
};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_panel_graph::model::{self, PortInfo, Side};
use terrane_panel_graph::ops::{self, Pending, Plan};
use terrane_panel_graph::quick_add;

/// Node types the shipping registry had at the end of M2.5 (docs/dev/m25-report.md: 84 nodes in
/// 19 packs, without the trial pack). The sweep must see at least these.
const MIN_SHIPPING_NODES: usize = 84;
/// Id of the node the wire is dragged from, in a graph that holds only that node.
const SOURCE_ID: NodeId = NodeId(1);
/// The rules without added nodes: these tests are about the wires.
fn wires_only() -> AddRules {
    AddRules::wires_only(Project::new("Test").world.rect)
}

/// Canvas position of the dropped wire's end (any free spot; snapped by `plan_add`).
const DROP_POS: [f32; 2] = [400.0, 160.0];

/// The shipping registry: every pack, plus the trial pack the fixtures use.
fn shipping_registry() -> Registry {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    if reg.spec("trial.noise").is_none() {
        terrane_pack_trial::register(&mut reg);
    }
    reg
}

/// One drag: a wire pulled from `port` of a lone node of type `source`.
struct Drag {
    source: &'static NodeSpec,
    port: PortInfo,
    graph: GraphDoc,
    pending: Pending,
}

impl Drag {
    fn new(source: &'static NodeSpec, port: PortInfo) -> Self {
        let mut graph = GraphDoc::new();
        // a fresh document has no node with this id; insert_node only fails on a taken id
        let inserted = graph.insert_node(SOURCE_ID, NodeDoc::new(source.type_id));
        assert!(inserted.is_ok(), "cannot place {}", source.type_id);
        let anchor = PortRef::new(SOURCE_ID, port.id);
        let pending = match port.side {
            Side::Out => Pending::FromOutput(anchor),
            Side::In => Pending::FromInput(anchor),
        };
        Self {
            source,
            port,
            graph,
            pending,
        }
    }

    /// The side of the new node that the wire ends on.
    fn far_side(&self) -> Side {
        match self.port.side {
            Side::Out => Side::In,
            Side::In => Side::Out,
        }
    }

    /// True if a port of the new node of kind `kind` takes this wire without a Convert node.
    fn fits(&self, kind: PortKind) -> bool {
        let (from, to) = match self.port.side {
            Side::Out => (self.port.kind, kind),
            Side::In => (kind, self.port.kind),
        };
        from.connect_to(to) != Connect::NeedsConvert
    }

    fn name(&self) -> String {
        let side = match self.port.side {
            Side::Out => "out",
            Side::In => "in",
        };
        format!("{} {side}:{}", self.source.type_id, self.port.id)
    }
}

/// Every drag of the registry: from each drawn input (with `fx.mask`) and each output of every
/// node type, in type-id order.
fn all_drags(reg: &Registry) -> Vec<Drag> {
    let mut specs: Vec<&'static NodeSpec> = reg.iter().map(|n| n.spec()).collect();
    specs.sort_by_key(|s| s.type_id);
    specs
        .into_iter()
        .flat_map(|s| {
            model::outputs(s)
                .into_iter()
                .chain(model::inputs(s))
                .map(move |p| Drag::new(s, p))
        })
        .collect()
}

/// True if the chains table has the wire from the dragged output to input `port` of `spec`.
fn in_chains(spec: &NodeSpec, drag: &Drag, port: &str) -> bool {
    Chains::builtin().chains.iter().any(|c| {
        (c.from.type_id.as_str(), c.from.port.as_str()) == (drag.source.type_id, drag.port.id)
            && (c.to.type_id.as_str(), c.to.port.as_str()) == (spec.type_id, port)
    })
}

/// The same label, in any case and either spelling of color; "Mask" says only the kind.
fn names_match(a: &str, b: &str) -> bool {
    let word = |s: &str| s.to_ascii_lowercase().replace("colour", "color");
    word(a) == word(b) && word(a) != "mask"
}

/// The fixed rule of the first wire: of the ports of `spec` on the far side that take the wire,
/// the primary port ranks first; then, for a wire from an output, the port of the chains table
/// and a port with the same label; then a port of exactly the wire's kind, then any other fitting
/// port. Ties go to the first in card order. `None` when no port fits. A known mistake goes to the
/// input that the table names instead: water goes to Fresh water, not to Wetness.
fn rule_port(spec: &NodeSpec, drag: &Drag) -> Option<&'static str> {
    let side = drag.far_side();
    let primary = spec
        .primary
        .map(|(i, o)| if side == Side::In { i } else { o });
    model::ports(spec, side)
        .into_iter()
        .enumerate()
        .filter(|(_, p)| drag.fits(p.kind))
        .min_by_key(|(card_row, p)| {
            let new_input = side == Side::In && !p.framework;
            let rank = if Some(p.id) == primary {
                0
            } else if new_input && in_chains(spec, drag, p.id) {
                1
            } else if new_input && names_match(p.label, drag.port.label) {
                2
            } else if p.kind == drag.port.kind {
                3
            } else {
                4
            };
            (rank, *card_row)
        })
        .map(|(_, p)| match side {
            Side::In => meant(spec, drag, p.id),
            Side::Out => p.id,
        })
}

fn meant(spec: &NodeSpec, drag: &Drag, port: &'static str) -> &'static str {
    let (from, out) = (drag.source.type_id, drag.port.id);
    let wrong = Chains::builtin().wrong(from, out, spec.type_id, port);
    let input = wrong.and_then(|w| spec.input(w.instead.as_ref()?));
    input.map_or(port, |i| i.id)
}

/// Problems of the offer for `drag`: a node offered that does not fit, a fitting node not
/// offered, an order other than label then type id.
fn check_offer(reg: &Registry, drag: &Drag, offered: &[&'static NodeSpec]) -> Vec<String> {
    let mut problems = Vec::new();
    for s in offered {
        if rule_port(s, drag).is_none() {
            problems.push(format!(
                "{}: offers {} but no port of it takes {:?} without a Convert node",
                drag.name(),
                s.type_id,
                drag.port.kind
            ));
        }
    }
    for n in reg.iter() {
        let s = n.spec();
        let listed = offered.iter().any(|o| o.type_id == s.type_id);
        if rule_port(s, drag).is_some() && !listed {
            problems.push(format!(
                "{}: {} fits the wire but is not offered",
                drag.name(),
                s.type_id
            ));
        }
    }
    let in_order = offered
        .windows(2)
        .all(|w| (w[0].label, w[0].type_id) < (w[1].label, w[1].type_id));
    if !in_order {
        problems.push(format!(
            "{}: the offer is not sorted by label, then type id",
            drag.name()
        ));
    }
    problems
}

/// The wire the plan must add between the dragged port and `port` of the new node `id`.
fn expected_edge(drag: &Drag, id: NodeId, port: &str) -> Edge {
    let new_port = PortRef::new(id, port);
    let anchor = PortRef::new(SOURCE_ID, drag.port.id);
    let (from, to) = match drag.port.side {
        Side::Out => (anchor, new_port),
        Side::In => (new_port, anchor),
    };
    Edge { from, to, slot: 0 }
}

/// Problems of the plan that adds `spec` for `drag`: it must add exactly the new node and one
/// wire to the rule's port, with no Convert node.
fn check_auto_connect(drag: &Drag, spec: &NodeSpec, plan: &Plan) -> Vec<String> {
    let mut problems = Vec::new();
    let new_id = NodeId(drag.graph.next_id);
    let Some(port) = rule_port(spec, drag) else {
        return vec![format!(
            "{}: {} has no port for the wire",
            drag.name(),
            spec.type_id
        )];
    };
    let added: Vec<&NodeDoc> = plan
        .ops
        .iter()
        .filter_map(|op| match op {
            GraphOp::AddNode { node, .. } => Some(node),
            _ => None,
        })
        .collect();
    if added.len() != 1 || added[0].type_id != spec.type_id || plan.converted.is_some() {
        problems.push(format!(
            "{}: adding {} must add that node alone (no Convert node)",
            drag.name(),
            spec.type_id
        ));
    }
    let wires: Vec<&Edge> = plan
        .ops
        .iter()
        .filter_map(|op| match op {
            GraphOp::Connect(e) => Some(e),
            _ => None,
        })
        .collect();
    let want = expected_edge(drag, new_id, port);
    if wires != [&want] {
        problems.push(format!(
            "{}: adding {} wires {:?}, the rule says {}",
            drag.name(),
            spec.type_id,
            wires,
            port
        ));
    }
    problems
}

/// Graph-check issues the wire adds: issues of the wired graph that the same two nodes without
/// the wire do not have (a wired required input only removes issues).
fn issues_added_by_wire(reg: &Registry, drag: &Drag, plan: &Plan) -> Result<Vec<String>, String> {
    let mut wired = drag.graph.clone();
    GraphPatch {
        ops: plan.ops.clone(),
    }
    .apply(&mut wired)
    .map_err(|e| format!("{}: the plan does not apply: {e}", drag.name()))?;
    let mut unwired = wired.clone();
    for e in wired.edges.iter() {
        unwired.disconnect(e);
    }
    let before: Vec<GraphIssue> = unwired.check(reg);
    Ok(wired
        .check(reg)
        .into_iter()
        .filter(|i| !before.contains(i))
        .map(|i| format!("{}: wiring adds the issue {:?}", drag.name(), i.msg))
        .collect())
}

/// The type ids of a list of node types, in order.
fn type_ids(specs: &[&'static NodeSpec]) -> Vec<&'static str> {
    specs.iter().map(|s| s.type_id).collect()
}

/// What one sweep saw: drags, offered pairs, and every problem found.
#[derive(Debug, PartialEq)]
struct Sweep {
    drags: usize,
    offers: usize,
    kinds: Vec<PortKind>,
    problems: Vec<String>,
}

/// Drag from every port of every node type; check every offer and every auto-connect.
fn sweep(reg: &Registry) -> Sweep {
    let drags = all_drags(reg);
    let mut out = Sweep {
        drags: drags.len(),
        offers: 0,
        kinds: Vec::new(),
        problems: Vec::new(),
    };
    for drag in &drags {
        if !out.kinds.contains(&drag.port.kind) {
            out.kinds.push(drag.port.kind);
        }
        let offered = ops::addable(reg, &drag.graph, &drag.pending);
        let listed = quick_add::candidates(reg, &drag.graph, "", &drag.pending);
        if type_ids(&listed) != type_ids(&offered) {
            out.problems.push(format!(
                "{}: the pop-up does not list the offer",
                drag.name()
            ));
        }
        out.problems.extend(check_offer(reg, drag, &offered));
        for spec in &offered {
            out.offers += 1;
            match ops::plan_add(&drag.graph, reg, spec.type_id, DROP_POS, &drag.pending) {
                Ok(plan) => {
                    out.problems.extend(check_auto_connect(drag, spec, &plan));
                    match issues_added_by_wire(reg, drag, &plan) {
                        Ok(issues) => out.problems.extend(issues),
                        Err(e) => out.problems.push(e),
                    }
                }
                Err(e) => out.problems.push(format!(
                    "{}: adding {} is refused: {e}",
                    drag.name(),
                    spec.type_id
                )),
            }
        }
    }
    out
}

/// The first drag from an output of `kind`.
fn drag_from_output(reg: &Registry, kind: PortKind) -> Drag {
    all_drags(reg)
        .into_iter()
        .find(|d| d.port.side == Side::Out && d.port.kind == kind)
        .unwrap_or_else(|| panic!("no output of kind {kind:?} in the registry"))
}

#[test]
fn every_drag_offers_only_compatible_nodes_and_connects_by_the_rule() {
    let reg = shipping_registry();
    assert!(
        reg.len() >= MIN_SHIPPING_NODES,
        "the registry has {} node types, expected at least {MIN_SHIPPING_NODES}",
        reg.len()
    );
    let s = sweep(&reg);
    eprintln!(
        "quick-add sweep: {} node types, {} drags, {} offers checked, kinds {:?}",
        reg.len(),
        s.drags,
        s.offers,
        s.kinds
    );
    assert!(
        s.problems.is_empty(),
        "{} problems:\n{}",
        s.problems.len(),
        s.problems.join("\n")
    );
    let output_kinds: Vec<PortKind> = reg
        .iter()
        .flat_map(|n| n.spec().outputs.iter().map(|o| o.kind))
        .collect();
    for k in output_kinds {
        assert!(s.kinds.contains(&k), "no drag from a {k:?} port");
    }
    assert!(s.offers > s.drags, "the sweep checked almost no offers");
}

#[test]
fn the_sweep_is_deterministic() {
    let reg = shipping_registry();
    assert_eq!(sweep(&reg), sweep(&reg));
}

#[test]
fn a_planted_incompatible_offer_fails_the_check() {
    let reg = shipping_registry();
    let drag = drag_from_output(&reg, PortKind::Path);
    let mut offered = ops::addable(&reg, &drag.graph, &drag.pending);
    assert!(check_offer(&reg, &drag, &offered).is_empty());
    let misfit = reg
        .iter()
        .map(|n| n.spec())
        .find(|s| rule_port(s, &drag).is_none())
        .expect("some node takes no path");
    offered.push(misfit);
    offered.sort_by(|a, b| a.label.cmp(b.label).then(a.type_id.cmp(b.type_id)));
    let problems = check_offer(&reg, &drag, &offered);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains(misfit.type_id), "{problems:?}");
}

#[test]
fn a_planted_missing_offer_fails_the_check() {
    let reg = shipping_registry();
    let drag = drag_from_output(&reg, PortKind::Height);
    let mut offered = ops::addable(&reg, &drag.graph, &drag.pending);
    let dropped = offered.remove(0);
    let problems = check_offer(&reg, &drag, &offered);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("is not offered"), "{problems:?}");
    assert!(problems[0].contains(dropped.type_id), "{problems:?}");
}

#[test]
fn a_planted_wire_to_another_port_fails_the_check() {
    let reg = shipping_registry();
    let drag = drag_from_output(&reg, PortKind::Height);
    // a node with two height inputs, so a wire to the other one is still a fitting wire
    let spec = ops::addable(&reg, &drag.graph, &drag.pending)
        .into_iter()
        .find(|s| {
            model::inputs(s)
                .iter()
                .filter(|i| i.kind == PortKind::Height)
                .count()
                > 1
        })
        .expect("a node with two height inputs");
    let mut plan = ops::plan_add(&drag.graph, &reg, spec.type_id, DROP_POS, &drag.pending)
        .expect("the offered node is added");
    assert!(check_auto_connect(&drag, spec, &plan).is_empty());
    let rule = rule_port(spec, &drag).expect("the rule picks a port");
    let other = model::inputs(spec)
        .into_iter()
        .find(|i| i.kind == PortKind::Height && i.id != rule)
        .expect("a second height input");
    for op in &mut plan.ops {
        if let GraphOp::Connect(e) = op {
            e.to.port = other.id.to_string();
        }
    }
    let problems = check_auto_connect(&drag, spec, &plan);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("the rule says"), "{problems:?}");
}

/// The terrain of lesson 4, finished: every kind of node that makes, changes or shows ground.
fn finished_terrain(reg: &Registry) -> GraphDoc {
    let types = [
        "landform.landform",
        "erosion.hydraulic_erosion",
        "erosion.thermal_erosion",
        "water.water_bodies",
        "color.palette_map",
        "color.water_tint",
        "basic.output",
        "datamaps.slope",
        "path.path",
        "surface.rock_layers",
    ];
    let wires = [
        (0, "height", 9, "height"),
        (9, "height", 1, "height"),
        (1, "height", 2, "height"),
        (2, "height", 3, "height"),
        (3, "height", 4, "value"),
        (1, "flow", 4, "flow"),
        (4, "color", 5, "color"),
        (3, "water_depth", 5, "water_depth"),
        (3, "height", 6, "height"),
        (5, "color", 6, "color"),
        (2, "height", 7, "height"),
    ];
    let mut g = GraphDoc::new();
    for (i, t) in types.iter().enumerate() {
        let mut n = NodeDoc::new(t);
        n.pos = [i as f32 * 240.0, 0.0];
        g.add_node(n);
    }
    for (a, ap, b, bp) in wires {
        let e = Edge {
            from: PortRef::new(NodeId(a), ap),
            to: PortRef::new(NodeId(b), bp),
            slot: 0,
        };
        g.connect(e).expect("test wire");
    }
    assert!(g.check(reg).is_empty(), "{:?}", g.check(reg));
    g
}

/// Nodes that hand their inputs on without a change: an optional input is no control there.
const HANDS_ON: [&str; 4] = [
    "basic.output",
    "basic.convert",
    "compose.placement",
    "compose.seamless_tile",
];

/// Problems of the first wire of a node added after a selected node (`plan.ops[..first]`): the
/// user named no input, so it may go to the primary input, but to no control and no mask input
/// of the framework.
fn check_selected_wire(reg: &Registry, g: &GraphDoc, first: usize, plan: &Plan) -> Vec<String> {
    let new_id = NodeId(g.next_id);
    let mut problems = Vec::new();
    for op in &plan.ops[..first] {
        let GraphOp::Connect(e) = op else { continue };
        let Some(spec) = added_spec(reg, plan).filter(|_| e.to.node == new_id) else {
            problems.push(format!("{e:?} is not a wire to the new node"));
            continue;
        };
        let name = format!("{}: {:?} -> {}", spec.type_id, e.from, e.to.port);
        let Some(input) = spec.input(&e.to.port) else {
            problems.push(format!("{name} is a mask input that nobody asked for"));
            continue;
        };
        let primary = spec.primary.is_some_and(|(i, _)| i == input.id);
        let control = !input.required && makes_ground(spec);
        if control && !primary && !HANDS_ON.contains(&spec.type_id) {
            problems.push(format!("{name} is a control"));
        }
    }
    problems
}

/// The type of the node that `plan` adds.
fn added_spec(reg: &Registry, plan: &Plan) -> Option<&'static NodeSpec> {
    plan.ops.iter().find_map(|op| match op {
        GraphOp::AddNode { node, .. } => reg.spec(&node.type_id),
        _ => None,
    })
}

/// True for a node whose main output is a height, except the nodes that only show their inputs.
fn makes_ground(spec: &NodeSpec) -> bool {
    spec.category != "render"
        && spec
            .primary
            .and_then(|(_, o)| spec.output(o))
            .or(spec.outputs.first())
            .is_some_and(|o| o.kind == PortKind::Height)
}

/// Wires from each node above the new node `id` down to it; the nodes of `start` are one away.
fn wires_away(g: &GraphDoc, id: NodeId, start: &[NodeId]) -> BTreeMap<NodeId, usize> {
    let mut away: BTreeMap<NodeId, usize> = start.iter().map(|s| (*s, 1)).collect();
    away.insert(id, 0);
    // as many rounds as nodes: every shortest way is found
    for _ in 0..g.nodes.len() {
        for e in &g.edges {
            if let Some(d) = away.get(&e.to.node).map(|d| d + 1) {
                let old = away.entry(e.from.node).or_insert(d);
                *old = d.min(*old);
            }
        }
    }
    away.remove(&id);
    away
}

/// The clear source of the required input `port` of the new node, by the written rule: of the
/// outputs above the node, a Height for the first required height or number, else an output
/// from the chains table, else one with the same label; the nearest; of two as near the one that
/// is after the other. `None` when none or more than one is left. The mask of a blend (an input
/// that follows another one in the chains table) has a clear source only in the node that feeds
/// that other input, and only when the table has the pair. The ground that another input reads
/// already, before or after a change, is no source for a second height or number.
fn clear_source(
    reg: &Registry,
    g: &GraphDoc,
    id: NodeId,
    port: &str,
    start: &[NodeId],
) -> Option<PortRef> {
    let spec = reg.spec(&g.nodes[&id].type_id)?;
    let input = spec.input(port)?;
    let away = wires_away(g, id, start);
    let first_required = spec.inputs.iter().find(|i| i.required)?.id == port;
    let reads_ground = first_required && matches!(input.kind, PortKind::Height | PortKind::Scalar);
    let table = |t: &str, o: &str| {
        Chains::builtin().chains.iter().any(|c| {
            (c.from.type_id.as_str(), c.from.port.as_str()) == (t, o)
                && (c.to.type_id.as_str(), c.to.port.as_str()) == (spec.type_id, port)
        })
    };
    let follows = Chains::builtin().follows(spec.type_id, port);
    let leader = match follows {
        Some(of) => {
            let to = PortRef::new(id, of);
            Some(g.edges.iter().find(|e| e.to == to)?.from.node)
        }
        None => None,
    };
    let is_ground = |p: &PortRef| {
        reg.spec(&g.nodes[&p.node].type_id)
            .and_then(|s| s.output(&p.port))
            .is_some_and(|o| o.kind == PortKind::Height && names_match(o.label, "Height"))
    };
    let above = |a: NodeId, b: NodeId| a == b || wires_away(g, a, &[]).contains_key(&b);
    let read_already = |n: NodeId| {
        matches!(input.kind, PortKind::Height | PortKind::Scalar)
            && g.edges.iter().any(|e| {
                (e.to.node == id && e.to.port != port)
                    && is_ground(&e.from)
                    && (above(e.from.node, n) || above(n, e.from.node))
            })
    };
    // (how well it fits, wires away, output)
    let mut found: Vec<(u8, usize, PortRef)> = Vec::new();
    for (n, d) in away.iter().filter(|(n, _)| leader.is_none_or(|l| l == **n)) {
        let from = reg.spec(&g.nodes[n].type_id)?;
        for o in from.outputs {
            let out = PortRef::new(*n, o.id);
            // one output gives the same shape to two inputs of a kind: no use
            let used = g.edges.iter().any(|e| {
                e.to.node == id
                    && e.from == out
                    && spec.input(&e.to.port).is_some_and(|i| i.kind == input.kind)
                    && e.to.port != port
            });
            if used || o.kind.connect_to(input.kind) == Connect::NeedsConvert {
                continue;
            }
            let ground = o.kind == PortKind::Height && names_match(o.label, "Height");
            if ground && read_already(*n) {
                continue;
            }
            let fit = if reads_ground && ground {
                0
            } else if table(from.type_id, o.id) {
                1
            } else if leader.is_none() && names_match(o.label, input.label) {
                2
            } else {
                continue;
            };
            found.push((fit, *d, out));
        }
    }
    let best = found.iter().map(|(f, d, _)| (*f, *d)).min()?;
    let near: Vec<&PortRef> = found
        .iter()
        .filter(|(f, d, _)| (*f, *d) == best)
        .map(|(_, _, p)| p)
        .collect();
    let mut last = near.iter().filter(|p| {
        !near
            .iter()
            .any(|q| wires_away(g, q.node, &[]).contains_key(&p.node))
    });
    let one = last.next()?;
    last.next().is_none().then(|| (**one).clone())
}

/// Required inputs of the new node that are open, or that `plan` wired after its first `first`
/// operations to another output, although they have a [`clear_source`]. The inputs get their
/// wires in the order of the card, so the source is looked for without the wires of this input
/// and the ones after it. The input of Receive is not drawn and gets no wire.
fn check_required(
    reg: &Registry,
    g: &GraphDoc,
    first: usize,
    plan: &Plan,
    start: &[NodeId],
) -> Vec<String> {
    let id = NodeId(g.next_id);
    let mut after = g.clone();
    let patch = GraphPatch {
        ops: plan.ops.clone(),
    };
    if let Err(e) = patch.apply(&mut after) {
        return vec![format!("the plan does not apply: {e}")];
    }
    let Some(spec) = added_spec(reg, plan) else {
        return vec!["the plan adds no node".into()];
    };
    let by_user = |port: &str| {
        plan.ops[..first]
            .iter()
            .any(|op| matches!(op, GraphOp::Connect(e) if e.to == PortRef::new(id, port)))
    };
    spec.inputs
        .iter()
        .filter(|i| i.required && !i.variadic && i.kind != PortKind::Masks && !by_user(i.id))
        .filter(|i| !links::is_hidden_input(spec.type_id, i.id))
        .filter_map(|i| {
            let to = PortRef::new(id, i.id);
            let got = after.edges.iter().find(|e| e.to == to).map(|e| &e.from);
            let mut without = after.clone();
            let later: Vec<&str> = spec
                .inputs
                .iter()
                .skip_while(|other| other.id != i.id)
                .map(|other| other.id)
                .filter(|port| !by_user(port))
                .collect();
            without
                .edges
                .retain(|e| e.to.node != id || !later.contains(&e.to.port.as_str()));
            let want = clear_source(reg, &without, id, i.id, start)?;
            (got != Some(&want)).then(|| {
                format!(
                    "{}: {} has {got:?}, the clear source is {want:?}",
                    spec.type_id, i.id
                )
            })
        })
        .collect()
}

/// Problems of the wires that `plan` makes after its first `first` operations, in graph `g`.
fn check_extra_wires(reg: &Registry, g: &GraphDoc, first: usize, plan: &Plan) -> Vec<String> {
    let new_id = NodeId(g.next_id);
    let mut after = g.clone();
    let mut problems = Vec::new();
    let mut apply = |after: &mut GraphDoc, ops: &[GraphOp]| {
        let patch = GraphPatch { ops: ops.to_vec() };
        if let Err(e) = patch.apply(after) {
            problems.push(format!("the plan does not apply: {e}"));
        }
    };
    apply(&mut after, &plan.ops[..first]);
    let before = after.clone();
    apply(&mut after, &plan.ops[first..]);
    let spec = reg.spec(&before.nodes[&new_id].type_id).expect("installed");
    for op in &plan.ops[first..] {
        let GraphOp::Connect(e) = op else {
            problems.push(format!("{op:?} is not a new wire"));
            continue;
        };
        let name = format!("{}: {:?} -> {}", spec.type_id, e.from, e.to.port);
        let Some(input) = spec.input(&e.to.port).filter(|_| e.to.node == new_id) else {
            problems.push(format!("{name} is not an input of the new node"));
            continue;
        };
        // the masks go along the ground, from one Masks output to the Masks input of the next node
        let bag = input.kind == PortKind::Masks
            && spec.output("masks").is_some()
            && e.from.port == "masks";
        let named = bag || Chains::builtin().is_only(spec.type_id, input.id);
        if input.variadic || (input.kind == PortKind::Masks && !named) {
            problems.push(format!("{name} takes many wires or many masks"));
        }
        if !input.required && makes_ground(spec) && !bag {
            problems.push(format!("{name} is a control"));
        }
        if before.edges.iter().any(|x| x.to == e.to) {
            problems.push(format!("{name} has a wire"));
        }
    }
    problems.extend(
        before
            .edges
            .iter()
            .filter(|e| !after.edges.contains(e))
            .map(|e| format!("{}: {e:?} is gone", spec.type_id)),
    );
    let known = before.check(reg);
    problems.extend(
        after
            .check(reg)
            .into_iter()
            .filter(|i| !known.contains(i))
            .map(|i| format!("{}: new issue {:?}", spec.type_id, i.msg)),
    );
    problems
}

/// Where a new node can go in `g`: after each node, on each wire and before each free input.
fn places(reg: &Registry, g: &GraphDoc) -> Vec<Pending> {
    let port = PortRef::new;
    let mut v: Vec<Pending> = g.edges.iter().cloned().map(Pending::Wire).collect();
    for (id, n) in &g.nodes {
        v.push(Pending::Node(*id));
        let spec = reg.spec(&n.type_id).expect("installed");
        for o in model::outputs(spec) {
            v.push(Pending::FromOutput(port(*id, o.id)));
        }
        for i in model::inputs(spec) {
            v.push(Pending::FromInput(port(*id, i.id)));
        }
    }
    v
}

#[test]
fn the_other_inputs_of_every_node_get_safe_wires() {
    let reg = shipping_registry();
    let g = finished_terrain(&reg);
    let (mut adds, mut wires) = (0, 0);
    let mut problems = Vec::new();
    for pending in places(&reg, &g) {
        let start = ops::start_nodes(&g, &pending).expect("not a loose node");
        for spec in ops::addable(&reg, &g, &pending) {
            // a wire into an input that would make a loop is refused before this step
            let Ok(mut plan) = ops::plan_add(&g, &reg, spec.type_id, DROP_POS, &pending) else {
                continue;
            };
            let first = plan.ops.len();
            ops::connect_inputs(&g, &reg, &mut plan, &start, &wires_only());
            adds += 1;
            wires += plan.ops.len() - first;
            let mut found = check_extra_wires(&reg, &g, first, &plan);
            found.extend(check_required(&reg, &g, first, &plan, &start));
            if matches!(pending, Pending::Node(_)) {
                found.extend(check_selected_wire(&reg, &g, first, &plan));
            }
            problems.extend(found.into_iter().map(|p| format!("{pending:?}: {p}")));
        }
    }
    eprintln!("quick-add sweep: {adds} adds to a terrain, {wires} more wires");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert!(wires > 100, "the sweep saw almost no wires");
}

#[test]
fn a_planted_wire_to_a_control_fails_the_check() {
    let reg = shipping_registry();
    let g = finished_terrain(&reg);
    let after = Pending::Node(NodeId(2));
    let mut plan = ops::plan_add(&g, &reg, "erosion.hydraulic_erosion", DROP_POS, &after)
        .expect("Hydraulic Erosion after Thermal Erosion");
    let first = plan.ops.len();
    ops::connect_inputs(&g, &reg, &mut plan, &[NodeId(2)], &wires_only());
    assert!(
        matches!(&plan.ops[first..], [GraphOp::Connect(e)] if e.to.port == "masks"),
        "every other input is a control"
    );
    plan.ops.push(GraphOp::Connect(Edge {
        from: PortRef::new(NodeId(9), "hardness"),
        to: PortRef::new(NodeId(g.next_id), "hardness"),
        slot: 0,
    }));
    let problems = check_extra_wires(&reg, &g, first, &plan);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("is a control"), "{problems:?}");
}

#[test]
fn a_planted_control_after_a_selected_node_fails_the_check() {
    let reg = shipping_registry();
    let g = finished_terrain(&reg);
    // Slope is selected; a wire pulled from its mask may go to Hardness, a selected node may not
    let pull = Pending::FromOutput(PortRef::new(NodeId(7), "mask"));
    for (new, input) in [
        ("erosion.hydraulic_erosion", "hardness"),
        ("basic.blur", "fx.mask"),
    ] {
        let plan = ops::plan_add(&g, &reg, new, DROP_POS, &pull).expect("a mask fits");
        assert!(
            matches!(&plan.ops[1], GraphOp::Connect(e) if e.to.port == input),
            "{:?}",
            plan.ops
        );
        let problems = check_selected_wire(&reg, &g, plan.ops.len(), &plan);
        assert_eq!(problems.len(), 1, "{problems:?}");
    }
}

#[test]
fn a_planted_open_input_with_a_clear_source_fails_the_check() {
    let reg = shipping_registry();
    let g = finished_terrain(&reg);
    // Palette Map (4) reads Water Bodies (3) and Hydraulic Erosion (1)
    let start = [NodeId(4)];
    let after = Pending::Node(start[0]);
    let mut plan = ops::plan_add(&g, &reg, "render.light_bake", DROP_POS, &after)
        .expect("Light Bake after Palette Map");
    let first = plan.ops.len();
    let open = check_required(&reg, &g, first, &plan, &start);
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(open[0].contains("height has None"), "{open:?}");
    let mut wrong = plan.clone();
    wrong.ops.push(GraphOp::Connect(Edge {
        from: PortRef::new(NodeId(1), "height"),
        to: PortRef::new(NodeId(g.next_id), "height"),
        slot: 0,
    }));
    assert_eq!(check_required(&reg, &g, first, &wrong, &start).len(), 1);
    ops::connect_inputs(&g, &reg, &mut plan, &start, &wires_only());
    assert_eq!(
        check_required(&reg, &g, first, &plan, &start),
        Vec::<String>::new()
    );
}

#[test]
fn a_row_names_the_output_that_the_text_found() {
    let reg = shipping_registry();
    let g = GraphDoc::new();
    let row = |text: &str, t: &str| {
        let finder = Finder::of_field(Scene::new(&reg, &g, None), text);
        let list = quick_add::candidates(&reg, &g, text, &Pending::None);
        let s = list.iter().find(|s| s.type_id == t).expect(text);
        quick_add::row_text(&finder, s)
    };
    let map = "resources.resource_map";
    assert_eq!(row("firewood", map), "Resource Map: Firewood and Coal");
    assert_eq!(row("fuel", map), "Resource Map", "a tag");
    assert_eq!(row("resource", map), "Resource Map", "its name");
    let first = quick_add::candidates(&reg, &g, "firewood", &Pending::None);
    assert_eq!(first[0].type_id, map);
}
