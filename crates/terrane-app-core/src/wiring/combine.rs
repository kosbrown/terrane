//! What a second wire on an input that takes one wire does.
//!
//! The app used to replace the old wire without a word. Now the two sources come together: the
//! app puts the node between them that has this meaning for the input. The meaning is a property
//! of the input ([`Combine`], set in the spec of the node), and `combine` in the chains table has
//! the few facts about sources that their kind does not tell ([`SourceFacts`]).
//!
//! # The rules
//!
//! - **Color**: Color Layers. The old color is Base, the new one is a layer with Opacity 1/(number
//!   of colors), so that both show. A color that is good only in a part of the world covers that
//!   part fully: it has its own mask, which gets a wire too, or its own transparency. When it is
//!   the old source, the full color goes below it.
//! - **Ground**: Layer Stack. Two different grounds add. Two versions of one ground (two erosions
//!   of one Landform) must not add, because the height doubles: the layer replaces, with Opacity
//!   1/(number). A branch that puts a new shape on the shared ground is no version of it, and half
//!   of a mountain is wrong: Smooth max.
//! - **Mask**: Combine Masks. **Mask set**: Mask Collector.
//! - A **later step** of the old source replaces it, and so does an earlier one: the user puts a
//!   node into the line, or takes it out.
//! - An input that reads a value (`Choose`) replaces, and the user can ask for the combination.
//!
//! When a node that combines feeds the input already, a third source becomes one more layer
//! there, unless that would change something else ([`Site`]).
//!
//! [`clean_up`] is the way back: when one of two sources goes, the node that the app put between
//! them goes too, if the user did not change it. Settings that the user made are never thrown away:
//! a layer that has some stays a layer, also when the Base is empty then.
//!
//! All of it is a pure function of the graph: [`combine_plan`] gives one list of graph operations,
//! which the caller commits as one undo step.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphDoc, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params};
use terrane_core::registry::Registry;
use terrane_core::spec::framework::FX_MASK;
use terrane_core::spec::{Combine, InputSpec, NodeSpec};

use super::missing::place_left_of;
use super::slots::{ListOp, remap_slots};
use super::{LOOP_MESSAGE, Link, Wiring, all_inputs, hands_on, kind_word, link, main_output};
use crate::failure::node_name;
use crate::guide::chains::{Chains, End, SourceFacts};

mod fit;

pub use fit::{Fit, Fits, port_fits};

/// The tag of a node whose output holds the data of each of its inputs.
const COMBINE_TAG: &str = "combine";
const COLOR_LAYERS: &str = "color.color_layers";
const LAYER_STACK: &str = "compose.layer_stack";
const COMBINE_MASKS: &str = "basic.combine_masks";
const MASK_COLLECTOR: &str = "life.mask_collector";
const SWITCH: &str = "basic.switch";

/// The inputs of Color Layers and Layer Stack, and their list of settings.
const BASE: &str = "base";
const LAYERS: &str = "layers";
const LAYER_MASKS: &str = "layer_masks";
/// Color Layers draws this many layers (a test compares it with the node).
const MAX_COLOR_LAYERS: usize = 16;
/// The width of the seam of a new Smooth max layer, in metres: the default of the node.
const SEAM_M: f64 = 50.0;

/// What the user asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Choice {
    /// What the rules say.
    #[default]
    Auto,
    Combine,
    Replace,
}

/// What a plan does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The input was free, or it takes many wires: only a wire.
    Free,
    /// A new node combines the two sources.
    New,
    /// The source is one more layer of a node that combines already.
    Extended,
    /// The new wire is in the place of the old one.
    Replaced,
}

/// A wire onto an input and all that comes with it: one undo step.
#[derive(Clone, Debug, PartialEq)]
pub struct CombinePlan {
    pub outcome: Outcome,
    pub ops: Vec<GraphOp>,
    /// The node to select: the one that combines, or the one that got the wire.
    pub node: NodeId,
    /// The Convert node that the wire needed.
    pub converted: Option<NodeId>,
    /// The node that fed the input before.
    pub old: Option<NodeId>,
    /// The wires that lose their place at this input.
    pub gone: Vec<Edge>,
    /// The other choice (Combine after a replace, Replace after a combine) is possible too.
    pub other: bool,
}

impl CombinePlan {
    /// The undo label.
    pub fn label(&self) -> &'static str {
        match self.outcome {
            Outcome::New | Outcome::Extended => "Combine",
            Outcome::Replaced => "Replace",
            Outcome::Free if self.converted.is_some() => "Connect through Convert",
            Outcome::Free => "Connect",
        }
    }
}

/// The text at the pointer for `plan`, one line for each entry: what the drop does, and that
/// Shift replaces. Empty for a free input.
pub fn combine_text(g: &GraphDoc, reg: &Registry, plan: &CombinePlan) -> Vec<String> {
    let name = |id| node_name(g, reg, id);
    let old = plan.old;
    let mut lines = Vec::new();
    match plan.outcome {
        Outcome::Free => return lines,
        Outcome::Replaced => {
            let gone = plan.gone.first().map(|e| e.from.node).or(old);
            lines.extend(gone.map(|id| format!("Replaces {}", name(id))));
        }
        Outcome::New => lines.extend(old.map(|id| format!("Combine with {}", name(id)))),
        Outcome::Extended => {
            let type_id = g.nodes.get(&plan.node).map(|n| n.type_id.as_str());
            lines.push(match type_id {
                Some(SWITCH) => "Switch keeps both and shows one.".to_string(),
                Some(COMBINE_MASKS | MASK_COLLECTOR) => {
                    format!("Adds a mask to {}", name(plan.node))
                }
                _ => format!("Adds a layer to {}", name(plan.node)),
            });
        }
    }
    if plan.converted.is_some() {
        lines.push("Adds a Convert node".to_string());
    }
    if matches!(plan.outcome, Outcome::New | Outcome::Extended) {
        lines.push("Shift: replace".to_string());
    }
    lines
}

/// The input `port` of `spec` and what a second wire on it means.
fn rule_of(spec: &NodeSpec, port: &str) -> Option<(&'static InputSpec, Combine)> {
    let input = all_inputs(spec).find(|i| i.id == port)?;
    let primary = spec.primary.is_some_and(|(p, _)| p == port);
    Some((input, input.combine_rule(primary).unwrap_or(Combine::One)))
}

/// The plan for a wire from `from` (an output) to `to` (an input), see the module text. An error
/// is the message for the user: a loop, a wire that is there already, kinds that nothing converts.
pub fn combine_plan(
    g: &GraphDoc,
    reg: &Registry,
    from: &PortRef,
    to: &PortRef,
    choice: Choice,
) -> Result<CombinePlan, String> {
    let spec = |id: NodeId| g.nodes.get(&id).and_then(|n| reg.spec(&n.type_id));
    let fs = spec(from.node).ok_or("The source node is not installed.")?;
    let ts = spec(to.node).ok_or("The target node is not installed.")?;
    let ports = "Connect an output to an input.";
    let out = fs.output(&from.port).ok_or(ports)?;
    let (input, rule) = rule_of(ts, &to.port).ok_or(ports)?;
    if g.would_create_cycle(from.node, to.node) {
        return Err(LOOP_MESSAGE.into());
    }
    let lines = Lines::new(g, reg);
    let mut d = Draft::new(g, reg);
    let step = decide(&lines, from, out.kind, to, input, rule, choice)?;
    d.old = step.old().map(|e| e.from.node);
    match step {
        Step::Free => {
            let open = open_mask_slot(g, to);
            let slot = match open {
                Some(layer) => layer,
                None if input.variadic => next_slot(g, to.node, &[&to.port]),
                None => 0,
            };
            d.wire(from, out.kind, to, input.kind, slot)?;
            if let Some(op) = open.and_then(|layer| full_layer(g, reg, to.node, layer)) {
                d.push(op);
            }
            Ok(d.plan(Outcome::Free, to.node, Vec::new(), false))
        }
        Step::TakePlace { site, of, .. } => {
            d.disconnect(&of);
            d.wire(from, out.kind, &of.to, PortKind::Masks, of.slot)?;
            Ok(d.plan(Outcome::Replaced, site, vec![of], false))
        }
        Step::Combine { how, site, old } => {
            let (outcome, node) = match site {
                Some(s) => (
                    Outcome::Extended,
                    d.extend(&how, s, &lines, from, out.kind)?,
                ),
                None => (
                    Outcome::New,
                    d.insert(&how, &lines, from, out.kind, &old, to)?,
                ),
            };
            Ok(d.plan(outcome, node, Vec::new(), true))
        }
        Step::Replace { old, other } => {
            d.disconnect(&old);
            d.wire(from, out.kind, to, input.kind, 0)?;
            Ok(d.plan(Outcome::Replaced, to.node, vec![old], other))
        }
    }
}

/// What the rules do with a wire, before any graph operation is made.
enum Step {
    /// The input is free, or it takes many wires.
    Free,
    /// A mask set takes the place of the wire `of` on the node `site` that collects them.
    TakePlace { site: NodeId, of: Edge, old: Edge },
    /// The two sources come together, on the node `site` or on a new one.
    Combine {
        how: How,
        site: Option<NodeId>,
        old: Edge,
    },
    /// The old wire goes; `other`: the two could come together too.
    Replace { old: Edge, other: bool },
}

impl Step {
    /// The wire that is in the input now.
    fn old(&self) -> Option<&Edge> {
        match self {
            Step::Free => None,
            Step::TakePlace { old, .. } | Step::Combine { old, .. } | Step::Replace { old, .. } => {
                Some(old)
            }
        }
    }
}

/// What a wire from `from` (an output of `kind`) to the input `to` does. The caller has checked
/// that it makes no loop. This is the one place for the choice: the plan of a drop and the marks
/// of a held wire ([`super::port_fits`]) come from it.
fn decide(
    lines: &Lines<'_>,
    from: &PortRef,
    kind: PortKind,
    to: &PortRef,
    input: &InputSpec,
    rule: Combine,
    choice: Choice,
) -> Result<Step, String> {
    let (g, reg) = (lines.g, lines.reg);
    let already = "These ports are already connected.";
    let wires = || lines.wires_to(to);
    if wires().any(|e| &e.from == from) {
        return Err(already.into());
    }
    // the kinds must fit in each case
    if lines.link(kind, input.kind) == Link::Impossible {
        return Err(impossible(kind, input.kind));
    }
    let Some(old) = wires().next().filter(|_| !input.variadic).cloned() else {
        return Ok(Step::Free);
    };
    let how = how(lines, from, kind, &old, to, input, rule);
    let site = how
        .as_ref()
        .and_then(|h| h.site(g, reg, from, &old, to, rule));
    // the same picture twice does nothing
    let twice = site.is_some_and(|s| sources(g, s).iter().any(|e| &e.from == from));
    if twice && choice != Choice::Replace {
        return Err(already.into());
    }
    // a mask set that has all of one of the collected sets takes its place: the depths of the
    // two would add
    if let (Some(How::Collect), Some(site), Choice::Auto) = (&how, site, choice)
        && let Some(of) = sources(g, site)
            .into_iter()
            .find(|e| lines.back(from).contains(&e.from))
    {
        return Ok(Step::TakePlace { site, of, old });
    }
    // a Switch keeps all versions, so a later step is one more of them
    let same_line = || {
        !matches!(how, Some(How::Switch))
            && (lines.back(from).contains(&old.from) || lines.back(&old.from).contains(from))
    };
    let replace = match (choice, &how) {
        (Choice::Replace, _) | (_, None) => true,
        (Choice::Combine, Some(_)) => false,
        (Choice::Auto, Some(_)) => rule == Combine::Choose || same_line(),
    };
    Ok(match how {
        Some(how) if !replace => Step::Combine { how, site, old },
        how => Step::Replace {
            old,
            other: how.is_some(),
        },
    })
}

/// [`combine_plan`] for a wire whose end the user moved from another input: `moved` goes in the
/// same step, with the clean-up that a removed wire gets ([`clean_up`]).
pub fn move_plan(
    g: &GraphDoc,
    reg: &Registry,
    from: &PortRef,
    to: &PortRef,
    moved: Option<&Edge>,
    choice: Choice,
) -> Result<CombinePlan, String> {
    let Some(moved) = moved else {
        return combine_plan(g, reg, from, to, choice);
    };
    let bases = Bases::new(g, reg, moved)?;
    let (ops, base) = bases.of(from, to);
    let mut plan = combine_plan(base, reg, from, to, choice)?;
    let mut ops = ops.clone();
    ops.append(&mut plan.ops);
    plan.ops = ops;
    Ok(plan)
}

/// The graph without a wire that the user picked up, and the operations that give it.
struct Bases<'a> {
    moved: &'a Edge,
    /// Only the wire is gone.
    bare: (Vec<GraphOp>, GraphDoc),
    /// What the wire leaves is cleaned up too ([`clean_up`]).
    cleaned: Option<(Vec<GraphOp>, GraphDoc)>,
}

impl<'a> Bases<'a> {
    fn new(g: &GraphDoc, reg: &Registry, moved: &'a Edge) -> Result<Self, String> {
        let without = |ops: Vec<GraphOp>| {
            let mut base = g.clone();
            let patch = GraphPatch { ops };
            patch.apply(&mut base).map(|_| (patch.ops, base))
        };
        let ops = vec![GraphOp::Disconnect(moved.clone())];
        let mut cleaned = ops.clone();
        clean_up(g, reg, &mut cleaned);
        Ok(Self {
            moved,
            bare: without(ops).map_err(|e| e.to_string())?,
            cleaned: without(cleaned).ok(),
        })
    }

    /// The one for a wire from `from` to `to`. On the same node the other wires keep their slots:
    /// the target is one of them. And the wire can start at a node that the clean-up takes away,
    /// or end there.
    fn of(&self, from: &PortRef, to: &PortRef) -> &(Vec<GraphOp>, GraphDoc) {
        self.cleaned_for(from, to).unwrap_or(&self.bare)
    }

    fn cleaned_for(&self, from: &PortRef, to: &PortRef) -> Option<&(Vec<GraphOp>, GraphDoc)> {
        let there = |g: &GraphDoc| [from, to].iter().all(|p| g.nodes.contains_key(&p.node));
        let cleaned = self.cleaned.as_ref().filter(|(_, g)| there(g));
        cleaned.filter(|_| self.moved.to.node != to.node)
    }
}

fn impossible(from: PortKind, to: PortKind) -> String {
    format!(
        "{} cannot be wired to {}: no Convert node for this pair is installed.",
        kind_word(from),
        kind_word(to)
    )
}

/// How two sources come together.
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// Color Layers.
    Color,
    /// Layer Stack; `None` takes the mode from the lines of the sources.
    Height(Option<&'static str>),
    /// Combine Masks with this operation.
    Mask(&'static str),
    /// Mask Collector.
    Collect,
    /// The next input of the Switch itself.
    Switch,
}

/// How the rule of the input works for these two sources; `None` when it only replaces.
fn how(
    lines: &Lines<'_>,
    from: &PortRef,
    kind: PortKind,
    old: &Edge,
    to: &PortRef,
    input: &InputSpec,
    rule: Combine,
) -> Option<How> {
    let (g, reg) = (lines.g, lines.reg);
    // the layers of Layer Stack are heights: an input for a value combines only two of them
    let grounds = || {
        let ok = kind == PortKind::Height && lines.kind(&old.from) == Some(PortKind::Height);
        (ok && lines.kind(from) == Some(kind)).then_some(())
    };
    let how = match rule {
        Combine::Union => How::Mask("union"),
        Combine::Overlap => How::Mask("overlap"),
        Combine::Mix => How::Color,
        Combine::Collect => How::Collect,
        Combine::Ground => How::Height(None),
        Combine::Add => How::Height(Some("add")),
        Combine::Max => {
            // one class input tells what this value is (the type of the water of a depth): two
            // values under one class have no meaning
            let node = g.nodes.get(&to.node)?;
            let class = |port: &str| {
                rule_of(reg.spec(&node.type_id)?, port).filter(|(_, r)| *r == Combine::One)
            };
            let mut wires = g.edges.iter().filter(|e| e.to.node == to.node);
            if wires.any(|e| class(&e.to.port).is_some()) {
                return None;
            }
            if input.kind != PortKind::Height {
                grounds()?;
            }
            How::Height(Some("max"))
        }
        Combine::Same => {
            grounds()?;
            How::Height(Some(match_operation(g.nodes.get(&to.node)?)))
        }
        Combine::Choose if input.kind == PortKind::Color => How::Color,
        Combine::Choose => {
            grounds()?;
            How::Height(None)
        }
        Combine::Own => match g.nodes.get(&to.node)?.type_id.as_str() {
            COLOR_LAYERS => How::Color,
            LAYER_STACK => How::Height(None),
            MASK_COLLECTOR => How::Collect,
            SWITCH => How::Switch,
            _ => return None,
        },
        Combine::One | Combine::Auto => return None,
    };
    // the node may be missing in a build with fewer packs
    how.type_id()
        .is_none_or(|t| reg.spec(t).is_some())
        .then_some(how)
}

/// The mode of a layer on B of Field Math: `A op (B op new)` is `(A op B) op new`. The operations
/// without such a mode add.
fn match_operation(math: &NodeDoc) -> &'static str {
    let operation = match math.params.get("operation") {
        Some(ParamValue::Enum(s)) => s.as_str(),
        _ => "add",
    };
    ["multiply", "max", "min", "smooth_max", "smooth_min"]
        .into_iter()
        .find(|m| *m == operation)
        .unwrap_or("add")
}

impl How {
    /// The type of the node that combines; `None` when it is always there already.
    fn type_id(self) -> Option<&'static str> {
        Some(match self {
            How::Color => COLOR_LAYERS,
            How::Height(_) => LAYER_STACK,
            How::Mask(_) => COMBINE_MASKS,
            How::Collect => MASK_COLLECTOR,
            How::Switch => return None,
        })
    }

    /// The kind of the inputs that the sources come to.
    fn kind(self) -> PortKind {
        match self {
            How::Color => PortKind::Color,
            How::Height(_) | How::Switch => PortKind::Height,
            How::Mask(_) => PortKind::Mask,
            How::Collect => PortKind::Masks,
        }
    }

    /// The node that takes the source as one more layer: the node of the input itself, when it
    /// combines, or the node that feeds the input. Not when the user would lose something: the
    /// node feeds other inputs too, it is off, a layer has Solo, the node works only in a mask,
    /// it is full, or the wire holds one of its Coverage outputs.
    fn site(
        self,
        g: &GraphDoc,
        reg: &Registry,
        from: &PortRef,
        old: &Edge,
        to: &PortRef,
        rule: Combine,
    ) -> Option<NodeId> {
        if self == How::Switch {
            return Some(to.node);
        }
        if rule == Combine::Own && open_site(g, reg, to.node) {
            return Some(to.node);
        }
        let id = old.from.node;
        let node = g.nodes.get(&id)?;
        let main = main_output(reg.spec(&node.type_id)?)?.id;
        let ok = Some(node.type_id.as_str()) == self.type_id()
            && old.from.port == main
            && g.outgoing(id).len() == 1
            && !g.edges.iter().any(|e| e.to == PortRef::new(id, FX_MASK))
            && open_site(g, reg, id)
            && !g.would_create_cycle(from.node, id);
        ok.then_some(id)
    }
}

/// True when the node is on, has room and has no layer with Solo.
fn open_site(g: &GraphDoc, reg: &Registry, id: NodeId) -> bool {
    let Some(node) = g.nodes.get(&id) else {
        return false;
    };
    let solo = items(node)
        .iter()
        .any(|i| i.get("solo") == Some(&ParamValue::Bool(true)));
    let room = match node.type_id.as_str() {
        COLOR_LAYERS => (next_slot(g, id, &[LAYERS, LAYER_MASKS]) as usize) < MAX_COLOR_LAYERS,
        MASK_COLLECTOR => free_input(g, reg, id).is_some(),
        _ => true,
    };
    !node.bypass && !solo && room
}

/// The first input of a node with fixed inputs that has no wire.
fn free_input(g: &GraphDoc, reg: &Registry, id: NodeId) -> Option<&'static str> {
    let spec = reg.spec(&g.nodes.get(&id)?.type_id)?;
    let free = |i: &&InputSpec| {
        let port = PortRef::new(id, i.id);
        !i.variadic && !g.edges.iter().any(|e| e.to == port)
    };
    spec.inputs.iter().find(free).map(|i| i.id)
}

/// The wires that a node combines, without the masks of its layers.
fn sources(g: &GraphDoc, id: NodeId) -> Vec<Edge> {
    let own = |e: &&Edge| e.to.node == id && e.to.port != LAYER_MASKS && e.to.port != FX_MASK;
    g.edges.iter().filter(own).cloned().collect()
}

/// The next free slot after all wires of `ports`.
fn next_slot(g: &GraphDoc, node: NodeId, ports: &[&str]) -> u32 {
    let used = |e: &&Edge| e.to.node == node && ports.contains(&e.to.port.as_str());
    let slots = g.edges.iter().filter(used).map(|e| e.slot + 1);
    slots.max().unwrap_or(0)
}

/// The layer settings of a node.
fn items(node: &NodeDoc) -> &[Params] {
    match node.params.get(LAYERS) {
        Some(ParamValue::List(v)) => v,
        _ => &[],
    }
}

/// Is `port` in a list of the chains table?
fn listed(list: &[End], type_id: &str, port: &str) -> bool {
    list.iter().any(|e| e.type_id == type_id && e.port == port)
}

/// The main lines of the graph: which outputs an output is a later step of.
struct Lines<'a> {
    g: &'a GraphDoc,
    reg: &'a Registry,
    facts: &'a SourceFacts,
    /// Drawn wires and the hidden links of Send and Receive, by the node that they feed.
    into: BTreeMap<NodeId, Vec<Edge>>,
    /// The kinds that were asked for: to find a Convert node looks at every installed node.
    links: RefCell<HashMap<(PortKind, PortKind), Link>>,
}

impl<'a> Lines<'a> {
    fn new(g: &'a GraphDoc, reg: &'a Registry) -> Self {
        let mut into: BTreeMap<NodeId, Vec<Edge>> = BTreeMap::new();
        for e in g.edges_with_links() {
            into.entry(e.to.node).or_default().push(e);
        }
        Self {
            g,
            reg,
            facts: &Chains::builtin().combine,
            into,
            links: RefCell::default(),
        }
    }

    /// [`link`], asked once for each pair of kinds.
    fn link(&self, from: PortKind, to: PortKind) -> Link {
        let mut known = self.links.borrow_mut();
        *known
            .entry((from, to))
            .or_insert_with(|| link(self.reg, from, to))
    }

    /// The wires on the input `to`.
    fn wires_to(&self, to: &PortRef) -> impl Iterator<Item = &Edge> {
        let into = self.into.get(&to.node).into_iter().flatten();
        into.filter(move |e| &e.to == to)
    }

    fn type_id(&self, id: NodeId) -> Option<&'a str> {
        self.g.nodes.get(&id).map(|n| n.type_id.as_str())
    }

    fn kind(&self, p: &PortRef) -> Option<PortKind> {
        let spec = self.reg.spec(self.type_id(p.node)?)?;
        spec.output(&p.port).map(|o| o.kind)
    }

    /// The outputs one step back on the main line of `p`: what this output is a new version of.
    fn step(&self, p: &PortRef) -> Vec<PortRef> {
        let Some(spec) = self.type_id(p.node).and_then(|t| self.reg.spec(t)) else {
            return Vec::new();
        };
        let Some(kind) = spec.output(&p.port).map(|o| o.kind) else {
            return Vec::new();
        };
        let main = main_output(spec).is_some_and(|o| o.id == p.port);
        let ground = listed(&self.facts.ground, spec.type_id, &p.port);
        let takes = |i: &InputSpec| {
            // Field Math reads a height as a plain value
            let same = i.kind == kind || (i.kind, kind) == (PortKind::Scalar, PortKind::Height);
            if kind == PortKind::Masks {
                i.kind == kind
            } else if spec.has_tag(COMBINE_TAG) {
                main && same
            } else if hands_on(spec) {
                i.id == p.port
            } else {
                let primary = spec.primary.is_some_and(|(input, _)| input == i.id);
                (main || ground) && primary && i.kind == kind
            }
        };
        let wires = self.into.get(&p.node).into_iter().flatten();
        wires
            .filter(|e| spec.input(&e.to.port).is_some_and(takes))
            .map(|e| e.from.clone())
            .collect()
    }

    /// `p` and every output that it is a later step of.
    fn back(&self, p: &PortRef) -> BTreeSet<PortRef> {
        let mut seen = BTreeSet::new();
        let mut todo = vec![p.clone()];
        while let Some(p) = todo.pop() {
            if seen.insert(p.clone()) {
                todo.extend(self.step(&p));
            }
        }
        seen
    }

    /// The two ground outputs of one node (the ground and the bedrock below the sand) are one
    /// ground.
    fn ground_key(&self, p: PortRef) -> PortRef {
        let spec = self.type_id(p.node).and_then(|t| self.reg.spec(t));
        let main = spec.and_then(main_output);
        match (spec, main) {
            (Some(s), Some(m)) if listed(&self.facts.ground, s.type_id, &p.port) => {
                PortRef::new(p.node, m.id)
            }
            _ => p,
        }
    }

    /// The grounds that `p` is a version of. The walk ends at a node that puts a new shape on its
    /// ground, and goes through a node that combines only to a ground that all of its sources
    /// share: a mountain on a plain is no version of the plain.
    fn versions(
        &self,
        p: &PortRef,
        known: &mut BTreeMap<PortRef, BTreeSet<PortRef>>,
    ) -> BTreeSet<PortRef> {
        if let Some(v) = known.get(p) {
            return v.clone();
        }
        // a damaged graph can have a loop
        known.insert(p.clone(), BTreeSet::new());
        let type_id = self.type_id(p.node).unwrap_or_default();
        let before = if listed(&self.facts.new_shape, type_id, &p.port) {
            Vec::new()
        } else {
            self.step(p)
        };
        let shared = before
            .iter()
            .map(|b| self.versions(b, known))
            .reduce(|a, b| &a & &b);
        let mut all = shared.unwrap_or_default();
        all.insert(self.ground_key(p.clone()));
        known.insert(p.clone(), all.clone());
        all
    }

    /// The mode and the opacity of a new ground over `below`.
    fn ground_layer(&self, from: &PortRef, below: &[PortRef]) -> (&'static str, f64) {
        let mut known = BTreeMap::new();
        let new = self.versions(from, &mut known);
        let mut version = |p: &PortRef| !new.is_disjoint(&self.versions(p, &mut known));
        if !below.is_empty() && below.iter().all(&mut version) {
            return ("replace", 1.0 / (below.len() + 1) as f64);
        }
        let keys = |p: &PortRef| -> BTreeSet<PortRef> {
            let back = self.back(p).into_iter();
            back.map(|p| self.ground_key(p)).collect()
        };
        let new = keys(from);
        if below.iter().any(|p| !new.is_disjoint(&keys(p))) {
            ("smooth_max", 1.0)
        } else {
            ("add", 1.0)
        }
    }

    /// A color that is good only in a part of the world.
    fn part(&self, p: &PortRef) -> Option<Part> {
        let t = self.type_id(p.node)?;
        let masked =
            |m: &&crate::guide::chains::MaskedColor| m.color.type_id == t && m.color.port == p.port;
        if let Some(m) = self.facts.own_mask.iter().find(masked) {
            return Some(Part {
                mask: Some(PortRef::new(p.node, &m.mask)),
            });
        }
        listed(&self.facts.own_alpha, t, &p.port).then_some(Part { mask: None })
    }
}

/// A color for a part of the world: its mask, or `None` when it has its own transparency.
struct Part {
    mask: Option<PortRef>,
}

/// One layer to add: its settings and its mask.
struct Layer {
    item: Params,
    mask: Option<PortRef>,
}

/// The settings are written in full, also when they are the defaults: [`clean_up`] knows a layer
/// by them that the user did not make.
fn color_layer(opacity: f64, part: Option<Part>) -> Layer {
    let opacity = if part.is_some() { 1.0 } else { opacity };
    Layer {
        item: Params::new()
            .with("blend", ParamValue::Enum("normal".into()))
            .with("opacity", ParamValue::Float(opacity)),
        mask: part.and_then(|p| p.mask),
    }
}

fn height_layer((mode, opacity): (&str, f64)) -> Layer {
    Layer {
        item: Params::new()
            .with("mode", ParamValue::Enum(mode.into()))
            .with("opacity", ParamValue::Float(opacity))
            .with("k", ParamValue::Float(SEAM_M)),
        mask: None,
    }
}

/// The graph while the plan is made: each operation runs on a copy, so the next one sees it.
struct Draft<'a> {
    g: GraphDoc,
    reg: &'a Registry,
    ops: Vec<GraphOp>,
    converted: Option<NodeId>,
    old: Option<NodeId>,
}

impl<'a> Draft<'a> {
    fn new(g: &GraphDoc, reg: &'a Registry) -> Self {
        Self {
            g: g.clone(),
            reg,
            ops: Vec::new(),
            converted: None,
            old: None,
        }
    }

    fn plan(self, outcome: Outcome, node: NodeId, gone: Vec<Edge>, other: bool) -> CombinePlan {
        let old = self.old;
        CombinePlan {
            outcome,
            ops: self.ops,
            node,
            converted: self.converted,
            old,
            gone,
            other,
        }
    }

    fn push(&mut self, op: GraphOp) {
        let patch = GraphPatch { ops: vec![op] };
        // each operation comes from the draft itself, so it applies
        if patch.apply(&mut self.g).is_ok() {
            self.ops.extend(patch.ops);
        }
    }

    fn add(&mut self, node: NodeDoc) -> NodeId {
        let id = NodeId(self.g.next_id);
        self.push(GraphOp::AddNode { id, node });
        id
    }

    fn connect(&mut self, from: &PortRef, to: PortRef, slot: u32) {
        self.push(GraphOp::Connect(Edge {
            from: from.clone(),
            to,
            slot,
        }));
    }

    fn disconnect(&mut self, e: &Edge) {
        self.push(GraphOp::Disconnect(e.clone()));
    }

    fn set(&mut self, node: NodeId, param: &str, value: ParamValue) {
        self.push(GraphOp::SetParam {
            node,
            param: param.into(),
            value: Some(value),
        });
    }

    /// Connect an output of kind `from_kind` to an input of kind `to_kind`, through a Convert node
    /// where the kinds need one.
    fn wire(
        &mut self,
        from: &PortRef,
        from_kind: PortKind,
        to: &PortRef,
        to_kind: PortKind,
        slot: u32,
    ) -> Result<(), String> {
        match link(self.reg, from_kind, to_kind) {
            Link::Direct | Link::Implicit => self.connect(from, to.clone(), slot),
            Link::Convert(c) => {
                let mut node = NodeDoc::new(c.type_id);
                let at = self.g.nodes.get(&to.node).map_or([0.0; 2], |n| n.pos);
                if let Some(spec) = self.reg.spec(c.type_id) {
                    node.pos = place_left_of(&self.g, self.reg, at, spec);
                }
                let id = self.add(node);
                self.connect(from, PortRef::new(id, c.input), 0);
                self.connect(&PortRef::new(id, c.output), to.clone(), slot);
                self.converted = Some(id);
            }
            Link::Impossible => return Err(impossible(from_kind, to_kind)),
        }
        Ok(())
    }

    /// The settings `item` for the layer in `slot`. Settings that the user made for this slot
    /// before it had a wire stay.
    fn set_item(&mut self, node: NodeId, slot: u32, item: Params) {
        let Some(n) = self.g.nodes.get(&node) else {
            return;
        };
        let mut list = items(n).to_vec();
        let slot = slot as usize;
        if list.len() <= slot {
            list.resize(slot + 1, Params::new());
        }
        if list[slot].is_empty() {
            list[slot] = item;
            self.set(node, LAYERS, ParamValue::List(list));
        }
    }

    /// Put `layer` with the source `from` into `slot` of Color Layers or Layer Stack.
    fn put_layer(
        &mut self,
        node: NodeId,
        slot: u32,
        layer: Layer,
        from: &PortRef,
        kind: PortKind,
        layers: PortKind,
    ) -> Result<(), String> {
        self.wire(from, kind, &PortRef::new(node, LAYERS), layers, slot)?;
        if let Some(mask) = &layer.mask {
            self.connect(mask, PortRef::new(node, LAYER_MASKS), slot);
        }
        self.set_item(node, slot, layer.item);
        Ok(())
    }

    /// Apply `op` to the layers of a node: the wires and the settings.
    fn move_layers(&mut self, node: NodeId, op: ListOp) {
        for o in remap_slots(&self.g, node, &[LAYERS, LAYER_MASKS], op) {
            self.push(o);
        }
        let Some(n) = self.g.nodes.get(&node) else {
            return;
        };
        let mut list = items(n).to_vec();
        op.apply(&mut list, Params::new);
        if list != items(n) {
            self.set(node, LAYERS, ParamValue::List(list));
        }
    }

    /// Add `from` to the node `site`; returns the node.
    fn extend(
        &mut self,
        how: &How,
        site: NodeId,
        lines: &Lines<'_>,
        from: &PortRef,
        kind: PortKind,
    ) -> Result<NodeId, String> {
        let below: Vec<Edge> = sources(&self.g, site);
        let slot = next_slot(&self.g, site, &[LAYERS, LAYER_MASKS]);
        match how {
            How::Color => {
                let base = below.iter().find(|e| e.to.port == BASE).cloned();
                let old = base.as_ref().and_then(|e| lines.part(&e.from));
                let part = lines.part(from);
                if let (Some(base), Some(old), None) = (base, old, &part) {
                    // the full color goes below the one that covers only a part
                    self.disconnect(&base);
                    self.move_layers(site, ListOp::Insert(0));
                    let layer = color_layer(1.0, Some(old));
                    let color = PortKind::Color;
                    self.put_layer(site, 0, layer, &base.from, color, color)?;
                    self.wire(from, kind, &base.to, color, 0)?;
                } else {
                    let layer = color_layer(1.0 / (below.len() + 1) as f64, part);
                    self.put_layer(site, slot, layer, from, kind, PortKind::Color)?;
                }
            }
            How::Height(mode) => {
                let below: Vec<PortRef> = below.into_iter().map(|e| e.from).collect();
                let layer = mode.map_or_else(|| lines.ground_layer(from, &below), |m| (m, 1.0));
                let height = PortKind::Height;
                self.put_layer(site, slot, height_layer(layer), from, kind, height)?;
            }
            How::Mask(_) => {
                let port = PortRef::new(site, "masks");
                let slot = next_slot(&self.g, site, &["masks"]);
                self.wire(from, kind, &port, PortKind::Mask, slot)?;
            }
            How::Collect => {
                let free = free_input(&self.g, self.reg, site).ok_or("The node is full.")?;
                self.wire(from, kind, &PortRef::new(site, free), PortKind::Masks, 0)?;
            }
            How::Switch => {
                // the Index moves to the new wire, so that the user sees it
                let (port, slot, index) = match free_input(&self.g, self.reg, site) {
                    Some("a") => ("a", 0, 1),
                    Some(b) => (b, 0, 2),
                    None => {
                        let slot = next_slot(&self.g, site, &["more"]);
                        ("more", slot, i64::from(slot) + 3)
                    }
                };
                self.wire(
                    from,
                    kind,
                    &PortRef::new(site, port),
                    PortKind::Height,
                    slot,
                )?;
                self.set(site, "index", ParamValue::Int(index));
            }
        }
        Ok(site)
    }

    /// Put a new node that combines `old` and `from` before the input `to`; returns the node.
    fn insert(
        &mut self,
        how: &How,
        lines: &Lines<'_>,
        from: &PortRef,
        kind: PortKind,
        old: &Edge,
        to: &PortRef,
    ) -> Result<NodeId, String> {
        let spec = how
            .type_id()
            .and_then(|t| self.reg.spec(t))
            .ok_or("The node is not installed.")?;
        let out = main_output(spec).ok_or("The node is not installed.")?.id;
        let at = self.g.nodes.get(&to.node).map_or([0.0; 2], |n| n.pos);
        let mut node = NodeDoc::new(spec.type_id);
        node.pos = place_left_of(&self.g, self.reg, at, spec);
        if let How::Mask(operation) = how {
            node.params = Params::new().with("operation", ParamValue::Enum((*operation).into()));
        }
        self.disconnect(old);
        let id = self.add(node);
        let port = |p: &str| PortRef::new(id, p);
        match how {
            How::Color => {
                let color = PortKind::Color;
                let (new, before) = (lines.part(from), lines.part(&old.from));
                if let (None, Some(before)) = (&new, before) {
                    self.wire(from, kind, &port(BASE), color, 0)?;
                    let layer = color_layer(1.0, Some(before));
                    self.put_layer(id, 0, layer, &old.from, color, color)?;
                } else {
                    self.connect(&old.from, port(BASE), 0);
                    self.put_layer(id, 0, color_layer(0.5, new), from, kind, color)?;
                }
            }
            How::Height(mode) => {
                let below = [old.from.clone()];
                let layer = mode.map_or_else(|| lines.ground_layer(from, &below), |m| (m, 1.0));
                self.connect(&old.from, port(BASE), 0);
                let height = PortKind::Height;
                self.put_layer(id, 0, height_layer(layer), from, kind, height)?;
            }
            How::Mask(_) => {
                self.connect(&old.from, port("masks"), 0);
                self.wire(from, kind, &port("masks"), PortKind::Mask, 1)?;
            }
            How::Collect => {
                self.connect(&old.from, port("masks"), 0);
                self.wire(from, kind, &port("masks_2"), PortKind::Masks, 0)?;
            }
            How::Switch => return Err("The node is not installed.".into()),
        }
        self.connect(&PortRef::new(id, out), to.clone(), 0);
        Ok(id)
    }
}

/// What layer `slot` of `node` needs when it gets a mask: a mask says where the layer is, so a
/// layer that the app made half transparent, because it had no mask, covers its area fully now.
/// `None` when it is full already, or when the user set it.
pub fn full_layer(g: &GraphDoc, reg: &Registry, node: NodeId, slot: u32) -> Option<GraphOp> {
    let mut list = items(g.nodes.get(&node)?).to_vec();
    let item = list.get_mut(slot as usize)?;
    let full = ParamValue::Float(1.0);
    if !written(item, &app_modes(g, reg, node)) || item.get("opacity") == Some(&full) {
        return None;
    }
    item.set("opacity", full);
    Some(GraphOp::SetParam {
        node,
        param: LAYERS.into(),
        value: Some(ParamValue::List(list)),
    })
}

/// The highest layer without a mask, for a wire to the masks of a node with layers (`to`); `None`
/// for another input, and when each layer has its mask. A mask in a slot without a layer would do
/// nothing.
pub fn open_mask_slot(g: &GraphDoc, to: &PortRef) -> Option<u32> {
    let type_id = &g.nodes.get(&to.node)?.type_id;
    if to.port != LAYER_MASKS || !matches!(type_id.as_str(), COLOR_LAYERS | LAYER_STACK) {
        return None;
    }
    let layers = PortRef::new(to.node, LAYERS);
    let masked = |slot: u32| g.edges.iter().any(|m| m.to == *to && m.slot == slot);
    let open = g.edges.iter().filter(|e| e.to == layers && !masked(e.slot));
    open.map(|e| e.slot).max()
}

/// A wired input of a node, and what can come to it as one more source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CombineInput {
    pub to: PortRef,
    pub label: &'static str,
    /// The outputs, best first, with the text for the menu.
    pub sources: Vec<(PortRef, String)>,
}

/// The most sources for one input in the menu.
const MAX_SOURCES: usize = 12;

/// The wired inputs of node `id` that can take one more source of the graph.
pub fn combine_inputs(g: &GraphDoc, reg: &Registry, id: NodeId) -> Vec<CombineInput> {
    let Some(spec) = g.nodes.get(&id).and_then(|n| reg.spec(&n.type_id)) else {
        return Vec::new();
    };
    let wiring = Wiring::new(g, reg);
    let text = |p: &PortRef| {
        let node = g.nodes.get(&p.node)?;
        let out = reg.spec(&node.type_id)?.output(&p.port)?;
        Some(format!("{}: {}", node_name(g, reg, p.node), out.label))
    };
    let of = |input: &'static InputSpec| {
        let to = PortRef::new(id, input.id);
        if input.variadic || !g.edges.iter().any(|e| e.to == to) {
            return None;
        }
        let combines = |p: &PortRef| {
            combine_plan(g, reg, p, &to, Choice::Combine)
                .is_ok_and(|p| matches!(p.outcome, Outcome::New | Outcome::Extended))
        };
        let sources: Vec<(PortRef, String)> = wiring
            .sources_for(&to, &[])
            .into_iter()
            .map(|s| s.from)
            .filter(|p| combines(p))
            .take(MAX_SOURCES)
            .filter_map(|p| Some((p.clone(), text(&p)?)))
            .collect();
        (!sources.is_empty()).then_some(CombineInput {
            to,
            label: input.label,
            sources,
        })
    };
    all_inputs(spec).filter_map(of).collect()
}

/// The modes that [`combine_plan`] gives to the layers of node `id`: they follow from the inputs
/// that the node feeds. Another mode is a choice of the user.
fn app_modes(g: &GraphDoc, reg: &Registry, id: NodeId) -> Vec<&'static str> {
    let ground = ["add", "replace", "smooth_max"];
    let of = |e: &Edge| {
        let node = g.nodes.get(&e.to.node)?;
        let (_, rule) = rule_of(reg.spec(&node.type_id)?, &e.to.port)?;
        Some(match rule {
            Combine::Add => vec!["add"],
            Combine::Max => vec!["max"],
            Combine::Same => vec![match_operation(node)],
            _ => ground.to_vec(),
        })
    };
    let fed = g.outgoing(id);
    if fed.is_empty() {
        return ground.to_vec();
    }
    fed.into_iter().filter_map(of).flatten().collect()
}

/// True for the settings of a layer as [`combine_plan`] writes them, with one of `modes`: the user
/// changed nothing.
fn written(item: &Params, modes: &[&str]) -> bool {
    let Some(ParamValue::Float(opacity)) = item.get("opacity") else {
        return false;
    };
    let share = |n: usize| (opacity - 1.0 / n as f64).abs() < 1e-9;
    let mode = |id: &str| match item.get(id) {
        Some(ParamValue::Enum(m)) => Some(m.as_str()),
        _ => None,
    };
    let known = match (mode("blend"), mode("mode")) {
        (Some("normal"), None) => item.iter().count() == 2,
        (None, Some(m)) => {
            modes.contains(&m)
                && (m == "replace") == (*opacity < 1.0)
                && item.get("k") == Some(&ParamValue::Float(SEAM_M))
                && item.iter().count() == 3
        }
        _ => false,
    };
    known && (1..=MAX_COLOR_LAYERS + 1).any(share)
}

/// Add to `ops` what a node that combines needs after them, when they take away one of its
/// sources (a deleted node, a removed wire):
///
/// - the layers after it move down with their settings, so there is no gap;
/// - without its Base, the lowest layer becomes the Base, if the user did not change this layer:
///   the Base has no settings, so those of the user would be lost;
/// - when one source is left, and the user did not change the node, the node goes and the source
///   feeds its targets.
pub fn clean_up(g: &GraphDoc, reg: &Registry, ops: &mut Vec<GraphOp>) {
    let mut after = g.clone();
    let patch = GraphPatch { ops: ops.clone() };
    if patch.apply(&mut after).is_err() {
        return;
    }
    let takes = |g: &GraphDoc, id: &NodeId| {
        let t = g.nodes.get(id).map(|n| n.type_id.as_str());
        matches!(
            t,
            Some(COLOR_LAYERS | LAYER_STACK | COMBINE_MASKS | MASK_COLLECTOR)
        )
    };
    let mut lost: BTreeMap<NodeId, Vec<(String, u32)>> = BTreeMap::new();
    for e in &g.edges {
        let free = !after.edges.iter().any(|a| a.to == e.to && a.slot == e.slot);
        if free && takes(&after, &e.to.node) && e.to.port != LAYER_MASKS && e.to.port != FX_MASK {
            let node = lost.entry(e.to.node).or_default();
            node.push((e.to.port.clone(), e.slot));
        }
    }
    if lost.is_empty() {
        return;
    }
    let mut d = Draft {
        g: after,
        reg,
        ops: std::mem::take(ops),
        converted: None,
        old: None,
    };
    for (id, ports) in lost {
        let made = made_by_combine(g, reg, id);
        d.close_gaps(id, ports, &app_modes(g, reg, id));
        if made {
            d.remove_single(id);
        }
    }
    *ops = d.ops;
}

/// True when node `id` is as [`combine_plan`] made it: no name, note, setting or mask of the user.
fn made_by_combine(g: &GraphDoc, reg: &Registry, id: NodeId) -> bool {
    let Some(n) = g.nodes.get(&id) else {
        return false;
    };
    let plain = n.label.is_none() && n.note.is_none() && !n.bypass && n.override_res.is_none();
    let settings = match n.type_id.as_str() {
        MASK_COLLECTOR => n.params.is_empty(),
        // the operation is written also when it is the default
        COMBINE_MASKS => {
            let written = matches!(n.params.get("operation"),
                Some(ParamValue::Enum(o)) if o == "union" || o == "overlap");
            written && n.params.iter().count() == 1
        }
        _ => {
            let wired = g.edges.iter().filter(|e| e.to == PortRef::new(id, LAYERS));
            let (list, modes) = (items(n), app_modes(g, reg, id));
            wired
                .map(|e| list.get(e.slot as usize))
                .all(|i| i.is_some_and(|i| written(i, &modes)))
                && n.params.iter().count() == 1
        }
    };
    plain && settings && sources(g, id).len() > 1
}

impl Draft<'_> {
    /// Close the gaps that the sources in `ports` leave. `modes`: see [`app_modes`].
    fn close_gaps(&mut self, id: NodeId, mut ports: Vec<(String, u32)>, modes: &[&str]) {
        ports.sort_by_key(|(_, slot)| std::cmp::Reverse(*slot));
        for (port, slot) in &ports {
            let op = ListOp::Remove(*slot as usize);
            match port.as_str() {
                LAYERS => self.move_layers(id, op),
                "masks" if self.is(id, COMBINE_MASKS) => {
                    for o in remap_slots(&self.g, id, &["masks"], op) {
                        self.push(o);
                    }
                }
                _ => {}
            }
        }
        if ports.iter().any(|(p, _)| p == BASE) {
            self.lower_first_layer(id, modes);
        }
    }

    fn is(&self, id: NodeId, type_id: &str) -> bool {
        self.g.nodes.get(&id).is_some_and(|n| n.type_id == type_id)
    }

    /// Move the lowest layer to Base. A layer with a mask or with settings of the user stays: the
    /// Base has neither, so the work of the user would be lost.
    fn lower_first_layer(&mut self, id: NodeId, modes: &[&str]) {
        let layers = PortRef::new(id, LAYERS);
        let wires = self.g.edges.iter().filter(|e| e.to == layers);
        let Some(first) = wires.min_by_key(|e| e.slot).cloned() else {
            return;
        };
        let masks = PortRef::new(id, LAYER_MASKS);
        let masked = |e: &Edge| e.to == masks && e.slot == first.slot;
        let list = self.g.nodes.get(&id).map(items).unwrap_or_default();
        let item = list.get(first.slot as usize);
        let set = item.is_some_and(|i| !i.is_empty() && !written(i, modes));
        if set || self.g.edges.iter().any(masked) {
            return;
        }
        self.disconnect(&first);
        for slot in (0..=first.slot).rev() {
            self.move_layers(id, ListOp::Remove(slot as usize));
        }
        self.connect(&first.from, PortRef::new(id, BASE), 0);
    }

    /// Take a node with one source out of the line.
    fn remove_single(&mut self, id: NodeId) {
        let into: Vec<Edge> = self.g.incoming(id).into_iter().cloned().collect();
        let [source] = into.as_slice() else {
            return;
        };
        let source = source.from.clone();
        let Some(main) = self
            .g
            .nodes
            .get(&id)
            .and_then(|n| self.reg.spec(&n.type_id))
            .and_then(main_output)
        else {
            return;
        };
        let out: Vec<Edge> = self.g.outgoing(id).into_iter().cloned().collect();
        // a Coverage output has no other source
        if out.iter().any(|e| e.from.port != main.id) {
            return;
        }
        self.push(GraphOp::RemoveNode { id });
        for e in out {
            self.connect(&source, e.to, e.slot);
        }
    }
}

/// True when a wire from `from` into the node `to` that combines says nothing new: `from` is a
/// step before one of the other sources. Deleting a branch then removes its layer, and does not
/// put the ground before the branch there.
pub fn is_step_before(
    g: &GraphDoc,
    reg: &Registry,
    from: &PortRef,
    to: &PortRef,
    slot: u32,
) -> bool {
    let combines = g.nodes.get(&to.node).is_some_and(|n| {
        matches!(
            n.type_id.as_str(),
            COLOR_LAYERS | LAYER_STACK | COMBINE_MASKS | MASK_COLLECTOR
        )
    });
    if !combines || to.port == LAYER_MASKS || to.port == FX_MASK {
        return false;
    }
    let lines = Lines::new(g, reg);
    let others = sources(g, to.node);
    others
        .iter()
        .filter(|e| !(&e.to == to && e.slot == slot))
        .any(|e| lines.back(&e.from).contains(from))
}

#[cfg(test)]
mod tests;
