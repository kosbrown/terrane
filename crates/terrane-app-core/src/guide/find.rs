//! Finding a node type: the filters of the node list, their search words, the counts in the
//! filter menus, and the one score of a search. The node list, quick-add, the stack and the Node
//! guide all use it, so that the same words find the same nodes in the same order. No UI types.
//!
//! # Filters
//!
//! A [`NodeFilter`] has one choice for each [`Field`] (graph type, function, use, input, output,
//! needs), a pack, "Fits the selected node" ([`Fits`]) and "Ready in this graph". A node must
//! match all of them. A [`Finder`] does the work for one graph and one selected node.
//!
//! What a node takes, gives and needs comes from its definition, never from the catalog.
//! **Needs** are the inputs that must have a wire. A few nodes have only optional inputs but make
//! nothing alone (`needs_one` in `assets/guide/chains.json`): they need the input of that list.
//!
//! # Search words
//!
//! `map: fn: use: in: out: needs: pack: after:selected before:selected ready:yes`. A value is the
//! label of the menu entry in lower case with hyphens. Its start is enough, or the start of a
//! later word when no label starts so: `map:3d`, `fn:water`, `map:civilization` ([`parse`]).
//!
//! # After and Before
//!
//! [`after`] and [`before`] list the nodes that get a wire when they are added on that side of
//! the selected node, each with the two ports of that wire ([`Fit`]).

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec2;
use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef, links};
use terrane_core::region::DRect;
use terrane_core::registry::Registry;
use terrane_core::spec::framework::FX_MASK;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

use super::catalog::{Catalog, Role};
use super::chains::Chains;
use super::pages::{kind_word, pack_of};
use crate::import::OUTPUT_TYPE;
use crate::wiring::{self, Wiring};

/// The kinds of the Input and Output menus, in their order.
pub const KINDS: [PortKind; 8] = [
    PortKind::Height,
    PortKind::Mask,
    PortKind::Scalar,
    PortKind::Color,
    PortKind::Path,
    PortKind::Points,
    PortKind::Masks,
    PortKind::Vector2,
];

/// The entries of the Needs menu between "Nothing" and "Two or more inputs".
const NEED_KINDS: [PortKind; 5] = [
    PortKind::Height,
    PortKind::Mask,
    PortKind::Color,
    PortKind::Path,
    PortKind::Points,
];

/// The first entry of the Needs menu.
pub const NEEDS_NOTHING: &str = "Nothing";
/// The last entry of the Needs menu.
pub const NEEDS_TWO: &str = "Two or more inputs";
/// The check box and the chip of the ready filter.
pub const READY: &str = "Ready in this graph";

/// A filter with one choice from a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    Graph,
    Function,
    Use,
    Input,
    Output,
    Needs,
}

impl Field {
    /// The fields in the order of the popover.
    pub const ALL: [Field; 6] = [
        Field::Graph,
        Field::Function,
        Field::Use,
        Field::Input,
        Field::Output,
        Field::Needs,
    ];

    /// The label of its menu.
    pub const fn label(self) -> &'static str {
        match self {
            Field::Graph => "Graph type",
            Field::Function => "Function",
            Field::Use => "Used for",
            Field::Input => "Input",
            Field::Output => "Output",
            Field::Needs => "Needs",
        }
    }

    /// Its search word, without the colon.
    pub const fn word(self) -> &'static str {
        match self {
            Field::Graph => "map",
            Field::Function => "fn",
            Field::Use => "use",
            Field::Input => "in",
            Field::Output => "out",
            Field::Needs => "needs",
        }
    }

    /// The entries of its menu, without "Any".
    pub fn options(self, catalog: &Catalog) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        match self {
            Field::Graph => out.extend(catalog.graphs.iter().map(|n| n.label.as_str())),
            Field::Function => out.extend(catalog.functions.iter().map(|n| n.label.as_str())),
            Field::Use => out.extend(catalog.uses.iter().map(|n| n.label.as_str())),
            Field::Input | Field::Output => out.extend(KINDS.map(kind_word)),
            Field::Needs => {
                out.push(NEEDS_NOTHING);
                out.extend(NEED_KINDS.map(kind_word));
                out.push(NEEDS_TWO);
            }
        }
        out
    }

    /// True when `spec` matches entry `option` of the menu.
    fn matches(self, catalog: &Catalog, spec: &NodeSpec, option: usize) -> bool {
        let entry = catalog.entry(spec.type_id);
        match self {
            Field::Graph => catalog
                .graphs
                .get(option)
                .zip(entry)
                .is_some_and(|(g, e)| e.graphs.contains_key(&g.id)),
            Field::Function => catalog
                .functions
                .get(option)
                .zip(entry)
                .is_some_and(|(f, e)| e.functions.contains(&f.id)),
            Field::Use => catalog
                .uses
                .get(option)
                .zip(entry)
                .is_some_and(|(u, e)| e.uses.contains(&u.id)),
            Field::Input => KINDS
                .get(option)
                .is_some_and(|k| all_inputs(spec).any(|i| i.kind == *k)),
            Field::Output => KINDS
                .get(option)
                .is_some_and(|k| spec.outputs.iter().any(|o| o.kind == *k)),
            Field::Needs => {
                let need = needs(spec);
                match option {
                    0 => need.inputs.is_empty() && !need.send,
                    n => match NEED_KINDS.get(n - 1) {
                        // a Scalar input takes a height or a mask
                        Some(k) => need.inputs.iter().any(|i| wiring::fits(*k, i.kind)),
                        None => need.inputs.len() > 1,
                    },
                }
            }
        }
    }
}

/// "Fits the selected node".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fits {
    #[default]
    Off,
    /// Nodes that can follow the selected node.
    After,
    /// Nodes that can come before it.
    Before,
}

impl Fits {
    /// The choices in their order.
    pub const ALL: [Fits; 3] = [Fits::Off, Fits::After, Fits::Before];

    pub const fn label(self) -> &'static str {
        match self {
            Fits::Off => "Off",
            Fits::After => "After",
            Fits::Before => "Before",
        }
    }

    /// The probe id and the search word.
    pub const fn id(self) -> &'static str {
        match self {
            Fits::Off => "off",
            Fits::After => "after",
            Fits::Before => "before",
        }
    }
}

/// The filters of a node list. The default lets every node through.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeFilter {
    /// The chosen entry of each menu ([`Field::options`]), in the order of [`Field::ALL`].
    picks: [Option<usize>; Field::ALL.len()],
    /// The start of a pack name. Only a search word sets it.
    pub pack: Option<String>,
    pub fits: Fits,
    pub ready: bool,
}

/// One part of a filter, for a chip that removes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Field(Field),
    Pack,
    Fits,
    Ready,
}

impl NodeFilter {
    pub fn get(&self, field: Field) -> Option<usize> {
        self.picks[field as usize]
    }

    pub fn set(&mut self, field: Field, option: Option<usize>) {
        self.picks[field as usize] = option;
    }

    /// The parts that are set, in the order of the popover.
    pub fn parts(&self) -> Vec<Part> {
        let fields = Field::ALL.into_iter().filter(|f| self.get(*f).is_some());
        let mut out: Vec<Part> = fields.map(Part::Field).collect();
        out.extend(self.pack.is_some().then_some(Part::Pack));
        out.extend((self.fits != Fits::Off).then_some(Part::Fits));
        out.extend(self.ready.then_some(Part::Ready));
        out
    }

    /// How many parts are set: the number in the Filter button.
    pub fn count(&self) -> usize {
        self.parts().len()
    }

    pub fn is_off(&self) -> bool {
        *self == NodeFilter::default()
    }

    /// Take one part out.
    pub fn clear(&mut self, part: Part) {
        match part {
            Part::Field(f) => self.set(f, None),
            Part::Pack => self.pack = None,
            Part::Fits => self.fits = Fits::Off,
            Part::Ready => self.ready = false,
        }
    }

    /// Set every part that `other` has.
    pub fn add(&mut self, other: &NodeFilter) {
        for f in Field::ALL {
            if let Some(i) = other.get(f) {
                self.set(f, Some(i));
            }
        }
        if other.pack.is_some() {
            self.pack.clone_from(&other.pack);
        }
        if other.fits != Fits::Off {
            self.fits = other.fits;
        }
        self.ready |= other.ready;
    }

    /// The search word of one part, as short as it can be: `map:3d`, `after:selected`.
    pub fn word(&self, catalog: &Catalog, part: Part) -> Option<String> {
        match part {
            Part::Field(f) => self.get(f).map(|i| option_word(catalog, f, i)),
            Part::Pack => self.pack.as_ref().map(|p| format!("pack:{p}")),
            Part::Fits => (self.fits != Fits::Off).then(|| format!("{}:selected", self.fits.id())),
            Part::Ready => self.ready.then(|| "ready:yes".to_string()),
        }
    }

    /// The whole filter as search words; [`parse`] gives the same filter back.
    pub fn words(&self, catalog: &Catalog) -> String {
        let words = self.parts().into_iter();
        let words: Vec<String> = words.filter_map(|p| self.word(catalog, p)).collect();
        words.join(" ")
    }

    /// The text of the chip of one part. `selected` is the name of the selected node.
    pub fn chip(&self, catalog: &Catalog, part: Part, selected: Option<&str>) -> String {
        match part {
            Part::Field(f) => {
                let options = f.options(catalog);
                let label = self.get(f).and_then(|i| options.get(i).copied());
                let label = label.unwrap_or_default();
                match f {
                    Field::Graph | Field::Function | Field::Use => label.to_string(),
                    Field::Input | Field::Output | Field::Needs => {
                        format!("{}: {label}", f.label())
                    }
                }
            }
            Part::Fits => match selected {
                Some(name) => format!("{} {name}", self.fits.label()),
                None => format!("{}: no node", self.fits.label()),
            },
            Part::Pack => self.word(catalog, Part::Pack).unwrap_or_default(),
            Part::Ready => READY.to_string(),
        }
    }
}

/// `"Water, weather and life"` gives `"water-weather-and-life"`.
fn slug(label: &str) -> String {
    let words = label.split(|c: char| !c.is_alphanumeric());
    let words: Vec<String> = words
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.join("-")
}

/// The entry of a menu that `value` names: the whole label, else the first label that starts with
/// it, else the first label with a later word that starts with it.
fn resolve(catalog: &Catalog, field: Field, value: &str) -> Option<usize> {
    if value.is_empty() {
        return None;
    }
    let slugs: Vec<String> = field.options(catalog).into_iter().map(slug).collect();
    let later = |s: &String| {
        s.match_indices('-')
            .any(|(i, _)| s[i + 1..].starts_with(value))
    };
    slugs
        .iter()
        .position(|s| s == value)
        .or_else(|| slugs.iter().position(|s| s.starts_with(value)))
        .or_else(|| slugs.iter().position(later))
}

/// The search word of entry `option` of a menu: the fewest words of its label that name it.
pub fn option_word(catalog: &Catalog, field: Field, option: usize) -> String {
    let options = field.options(catalog);
    let whole = options.get(option).map(|l| slug(l)).unwrap_or_default();
    let ends = whole.match_indices('-').map(|(i, _)| i);
    let short = ends
        .map(|i| &whole[..i])
        .find(|s| resolve(catalog, field, s) == Some(option))
        .unwrap_or(&whole);
    format!("{}:{short}", field.word())
}

/// What a search field holds: the filters of its search words and the rest of its text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub filter: NodeFilter,
    /// The text without the search words, with one space between the words.
    pub text: String,
    /// The words that look like a filter but have no such value. They filter nothing.
    pub unknown: Vec<String>,
    /// Words with a key and no value yet ("map:").
    pub open: bool,
}

/// What one word of a search field is.
enum Word {
    Text,
    Filter(NodeFilter),
    Unknown,
    Open,
}

fn word(catalog: &Catalog, reg: &Registry, raw: &str) -> Word {
    let lower = raw.to_lowercase();
    let Some((key, value)) = lower.split_once(':') else {
        return Word::Text;
    };
    let mut filter = NodeFilter::default();
    let starts = |whole: &str| !value.is_empty() && whole.starts_with(value);
    let known = if let Some(f) = Field::ALL.into_iter().find(|f| f.word() == key) {
        let option = resolve(catalog, f, value);
        filter.set(f, option);
        option.is_some()
    } else {
        match key {
            "pack" => {
                filter.pack = Some(value.to_string());
                reg.iter().any(|n| starts(pack_of(n.spec().type_id)))
            }
            "after" | "before" => {
                filter.fits = if key == "after" {
                    Fits::After
                } else {
                    Fits::Before
                };
                starts("selected")
            }
            "ready" => {
                filter.ready = true;
                starts("yes")
            }
            _ => return Word::Text,
        }
    };
    match (known, value.is_empty()) {
        (true, _) => Word::Filter(filter),
        (false, true) => Word::Open,
        (false, false) => Word::Unknown,
    }
}

/// Read a search field. When a filter is there twice, the last word wins.
pub fn parse(catalog: &Catalog, reg: &Registry, field: &str) -> Query {
    let mut q = Query::default();
    let mut text = Vec::new();
    for raw in field.split_whitespace() {
        match word(catalog, reg, raw) {
            Word::Text => text.push(raw),
            Word::Filter(f) => q.filter.add(&f),
            Word::Unknown => q.unknown.push(raw.to_string()),
            Word::Open => q.open = true,
        }
    }
    q.text = text.join(" ");
    q
}

/// Take the finished filter words out of a search field and give their filter. A word is
/// finished when a space follows it, or with `all` (Enter). `None` when there is none; then the
/// field stays as it is.
pub fn take_words(
    catalog: &Catalog,
    reg: &Registry,
    field: &mut String,
    all: bool,
) -> Option<NodeFilter> {
    let mut taken = NodeFilter::default();
    let mut rest = String::new();
    let mut found = false;
    for part in field.split_inclusive(char::is_whitespace) {
        let done = all || part.ends_with(char::is_whitespace);
        match word(catalog, reg, part.trim()) {
            Word::Filter(f) if done => {
                taken.add(&f);
                found = true;
            }
            _ => rest.push_str(part),
        }
    }
    if !found {
        return None;
    }
    *field = if all {
        rest.trim().to_string()
    } else {
        rest.trim_start().to_string()
    };
    Some(taken)
}

/// The inputs of a type that a wire can go to, without the hidden input of Receive.
fn open_inputs(spec: &NodeSpec) -> impl Iterator<Item = &'static InputSpec> {
    let type_id = spec.type_id;
    spec.inputs
        .iter()
        .filter(move |i| !links::is_hidden_input(type_id, i.id))
}

/// The framework mask input, which is not in the list of a spec.
static FRAME_MASK: InputSpec = InputSpec::new(FX_MASK, "Mask", PortKind::Mask).optional();

/// [`open_inputs`] and, for a node that has it, the framework mask input after them.
fn all_inputs(spec: &NodeSpec) -> impl Iterator<Item = &'static InputSpec> {
    open_inputs(spec).chain(spec.maskable.then_some(&FRAME_MASK))
}

/// The input that a node works on: its primary input, else its first one.
fn main_input(spec: &NodeSpec) -> Option<&'static InputSpec> {
    let primary = spec.primary.map(|(i, _)| i);
    open_inputs(spec)
        .find(|i| Some(i.id) == primary)
        .or_else(|| open_inputs(spec).next())
}

/// What a node needs before it makes something.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// The inputs that must have a wire.
    pub inputs: Vec<&'static InputSpec>,
    /// A Send node: Receive has no wire.
    pub send: bool,
}

/// What a node type needs: its required inputs, or the input that [`Chains::needs_one`] names.
pub fn needs(spec: &NodeSpec) -> Needs {
    let mut inputs: Vec<_> = open_inputs(spec).filter(|i| i.required).collect();
    if inputs.is_empty() {
        let one = Chains::builtin().needs_one(spec.type_id);
        inputs.extend(one.and_then(|p| open_inputs(spec).find(|i| i.id == p)));
    }
    Needs {
        inputs,
        send: spec.type_id == links::RECEIVE_TYPE,
    }
}

/// The line of the help card: "Needs: Value.", "Needs: a Send node."; `None` for a node that
/// needs nothing.
pub fn needs_line(spec: &NodeSpec) -> Option<String> {
    let need = needs(spec);
    if need.send {
        return Some("Needs: a Send node.".into());
    }
    let labels: Vec<&str> = need.inputs.iter().map(|i| i.label).collect();
    (!labels.is_empty()).then(|| format!("Needs: {}.", labels.join(", ")))
}

/// A node type that gets a wire when it is added after or before the selected node.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub type_id: &'static str,
    /// The output of the wire: of the selected node ([`after`]) or of the new one ([`before`]).
    pub from: &'static str,
    /// The input of the wire: of the new node ([`after`]) or of the selected one ([`before`]).
    pub to: &'static str,
    /// The chains table has this pair, or it is a usual step for the kind.
    pub usual: bool,
    /// [`before`] only: the wire that the new node goes into, when the input has one.
    pub wire: Option<Edge>,
}

/// The graph and the selected node that a node list is for.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub catalog: &'a Catalog,
    pub registry: &'a Registry,
    pub graph: &'a GraphDoc,
    pub selected: Option<NodeId>,
}

impl<'a> Scene<'a> {
    /// A scene with the built-in catalog.
    pub fn new(registry: &'a Registry, graph: &'a GraphDoc, selected: Option<NodeId>) -> Self {
        Self {
            catalog: Catalog::builtin(),
            registry,
            graph,
            selected: selected.filter(|n| graph.nodes.contains_key(n)),
        }
    }

    fn spec(&self, id: NodeId) -> Option<&'static NodeSpec> {
        let node = self.graph.nodes.get(&id)?;
        self.registry.spec(&node.type_id)
    }

    /// The name of the selected node: the user's name for it, else the one of its type.
    pub fn selected_name(&self) -> Option<&'a str> {
        let id = self.selected?;
        let node = self.graph.nodes.get(&id)?;
        node.label
            .as_deref()
            .or_else(|| self.spec(id).map(|s| s.label))
    }

    fn has_wire(&self, node: NodeId, port: &str) -> bool {
        let mut edges = self.graph.edges.iter();
        edges.any(|e| e.to.node == node && e.to.port == port)
    }

    /// True for an output that only hands on an input without a wire (Convert, Placement).
    fn is_empty(&self, node: NodeId, spec: &NodeSpec, out: &OutputSpec) -> bool {
        spec.outputs.len() > 1
            && spec
                .input(out.id)
                .is_some_and(|i| !i.required && i.kind == out.kind)
            && !self.has_wire(node, out.id)
    }
}

/// True for a height that is not the ground, such as the depth of the debris. A usual step for
/// the kind Height is about the ground, so it does not count for this output.
fn is_side_height(out: &OutputSpec) -> bool {
    out.kind == PortKind::Height && !out.label.eq_ignore_ascii_case("height")
}

/// The nodes that can follow the selected node, the usual ones first in the order of the chains
/// table, then the others by name. The Output node ends a chain, so nothing follows it.
pub fn after(scene: &Scene<'_>) -> Vec<Fit> {
    let chains = Chains::builtin();
    let selected = scene.selected.and_then(|n| Some((n, scene.spec(n)?)));
    let Some((node, spec)) = selected.filter(|(_, s)| s.type_id != OUTPUT_TYPE) else {
        return Vec::new();
    };
    let mut found: Vec<Fit> = Vec::new();
    // a node that hands its inputs on has data only behind a wired input; before the first wire
    // its first output stands for all
    let mut outs: Vec<&'static OutputSpec> = spec.outputs.iter().collect();
    outs.retain(|o| !scene.is_empty(node, spec, o));
    if outs.is_empty() {
        outs.extend(spec.outputs.first());
    }
    for out in outs {
        for next in chains.next(spec.type_id, out.id, out.kind) {
            let Some(to) = scene.registry.spec(&next.to.type_id) else {
                continue;
            };
            let Some(input) = all_inputs(to).find(|i| i.id == next.to.port) else {
                continue;
            };
            let no_ground =
                next.why.is_none() && input.kind == PortKind::Height && is_side_height(out);
            if no_ground
                || !wiring::fits(out.kind, input.kind)
                || found.iter().any(|f| f.type_id == to.type_id)
            {
                continue;
            }
            found.push(Fit {
                type_id: to.type_id,
                from: out.id,
                to: input.id,
                usual: true,
                wire: None,
            });
        }
    }
    others(scene, found, |to| {
        let (from, to) = wiring::first_link(chains, spec, to)?;
        Some((from, to, None))
    })
}

/// The nodes that can come before the selected node, in the order of [`after`]. They go to an
/// input without a wire. When the main input has a wire, the new node goes into that wire.
pub fn before(scene: &Scene<'_>) -> Vec<Fit> {
    let chains = Chains::builtin();
    let Some((node, spec)) = scene.selected.and_then(|n| Some((n, scene.spec(n)?))) else {
        return Vec::new();
    };
    let main = main_input(spec).map(|i| i.id);
    // where the output of a new node can go at `input`: `None` when there is no place, else the
    // wire that the node goes into
    let place = |new: &NodeSpec, input: &InputSpec| -> Option<Option<Edge>> {
        if input.variadic || !scene.has_wire(node, input.id) {
            return Some(None);
        }
        if main != Some(input.id) {
            return None;
        }
        let mut edges = scene.graph.edges.iter();
        let wire = edges.find(|e| e.to.node == node && e.to.port == input.id)?;
        wire_input(scene, new, wire).map(|_| Some(wire.clone()))
    };
    let mut found: Vec<Fit> = Vec::new();
    for input in all_inputs(spec) {
        for link in chains.to(spec.type_id, input.id) {
            let Some(new) = scene.registry.spec(&link.from.type_id) else {
                continue;
            };
            let out = new.output(&link.from.port);
            let Some(out) = out.filter(|o| wiring::fits(o.kind, input.kind)) else {
                continue;
            };
            if found.iter().any(|f| f.type_id == new.type_id) {
                continue;
            }
            if let Some(wire) = place(new, input) {
                found.push(Fit {
                    type_id: new.type_id,
                    from: out.id,
                    to: input.id,
                    usual: true,
                    wire,
                });
            }
        }
    }
    others(scene, found, |new| {
        if new.type_id == OUTPUT_TYPE {
            return None;
        }
        let (from, to) = wiring::first_link(chains, new, spec)?;
        let input = spec.input(to)?;
        Some((from, to, place(new, input)?))
    })
}

/// The input of a new `spec` node that takes the source of `wire`, for a node that goes into it.
/// Never the framework mask: the node would not work on that data.
pub fn wire_input(scene: &Scene<'_>, spec: &NodeSpec, wire: &Edge) -> Option<&'static str> {
    let from = scene.spec(wire.from.node)?;
    let out = from.output(&wire.from.port)?;
    wiring::first_input(Chains::builtin(), from, out, spec).filter(|i| *i != FX_MASK)
}

/// `found` and, by name, each other type that `link` gives a wire for.
fn others(
    scene: &Scene<'_>,
    mut found: Vec<Fit>,
    link: impl Fn(&'static NodeSpec) -> Option<(&'static str, &'static str, Option<Edge>)>,
) -> Vec<Fit> {
    let usual: BTreeSet<&str> = found.iter().map(|f| f.type_id).collect();
    let mut rest: Vec<&'static NodeSpec> = scene
        .registry
        .iter()
        .map(|n| n.spec())
        .filter(|s| !usual.contains(s.type_id))
        .collect();
    rest.sort_by_key(|s| (s.label, s.type_id));
    found.extend(rest.into_iter().filter_map(|s| {
        let (from, to, wire) = link(s)?;
        Some(Fit {
            type_id: s.type_id,
            from,
            to,
            usual: false,
            wire,
        })
    }));
    found
}

/// The node types that are ready in the graph: the planner ([`Wiring::missing_plan`]) connects
/// each input that they need to a node that is there. It adds no node, and the user has nothing
/// to choose. Receive needs a Send.
///
/// As in an add, the first wire comes from the selected node: with two equal terrains, the user
/// has to choose only when no node is selected.
pub fn ready_types(scene: &Scene<'_>) -> BTreeSet<&'static str> {
    let has_send = !links::senders(scene.graph).is_empty();
    let mut g = scene.graph.clone();
    let id = NodeId(g.next_id);
    let start: Vec<NodeId> = scene.selected.into_iter().collect();
    let selected = scene.selected.and_then(|n| Some((n, scene.spec(n)?)));
    let wires = g.edges.len();
    let specs = scene.registry.iter().map(|n| n.spec());
    specs
        .filter(|s| {
            if s.type_id == links::RECEIVE_TYPE {
                return has_send;
            }
            g.nodes.insert(id, NodeDoc::new(s.type_id));
            g.next_id = id.0 + 1;
            g.edges.truncate(wires);
            let first = selected.and_then(|(n, from)| {
                let (o, i) = wiring::first_link(Chains::builtin(), from, s)?;
                Some(Edge {
                    from: PortRef::new(n, o),
                    to: PortRef::new(id, i),
                    slot: 0,
                })
            });
            g.edges.extend(first);
            is_ready(&g, scene.registry, id, &start)
        })
        .map(|s| s.type_id)
        .collect()
}

/// True when the planner completes node `id` with the nodes of `g` alone.
fn is_ready(g: &GraphDoc, registry: &Registry, id: NodeId, start: &[NodeId]) -> bool {
    // only a new path reads the world, and a plan with a new node does not count
    let world = DRect::new(DVec2::ZERO, DVec2::ONE);
    let wiring = Wiring::new(g, registry);
    let Some(plan) = wiring.missing_plan(id, start, world) else {
        return true;
    };
    if !plan.nodes.is_empty() || !plan.unclear.is_empty() {
        return false;
    }
    let mut done = g.clone();
    done.edges.extend(plan.wires);
    Wiring::new(&done, registry).needs(id).is_empty()
}

/// The words of an entry that a search looks at.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    pub label: &'a str,
    pub id: &'a str,
    /// Its groups: the function heading, the category and the tags.
    pub groups: &'a [&'a str],
    /// Its port names, the outputs first. The names in [`COMMON_PORTS`] do not count.
    pub ports: &'a [&'a str],
    pub help: &'a str,
}

/// Port names that so many nodes have that they say nothing about a node.
const COMMON_PORTS: [&str; 10] = [
    "height", "mask", "masks", "color", "points", "places", "value", "map", "a", "b",
];

/// A port name counts from this many letters on.
const PORT_LETTERS: usize = 3;

/// The best port for the text `q` (lower case) and its score: 280 for the whole name, 250 when
/// a word of the name starts with the text.
fn port_score<'a>(ports: &[&'a str], q: &str) -> Option<(u32, &'a str)> {
    if q.chars().count() < PORT_LETTERS {
        return None;
    }
    let mut best: Option<(u32, &str)> = None;
    for port in ports {
        let name = port.to_lowercase();
        if COMMON_PORTS.contains(&name.as_str()) {
            continue;
        }
        let word = || {
            let mut starts = name.match_indices(' ').map(|(i, _)| i + 1);
            name.starts_with(q) || starts.any(|i| name[i..].starts_with(q))
        };
        let s = if name == q {
            280
        } else if word() {
            250
        } else {
            continue;
        };
        // of two equal ones the first
        if best.is_none_or(|(b, _)| s > b) {
            best = Some((s, port));
        }
    }
    best
}

/// How well `query` matches an entry; `None` = no match. Higher is better.
///
/// Label equal 1000, label prefix 800, word prefix 600, label substring 400, id substring 300,
/// port name 280, word prefix of a port name 250, group 200, help text 100, letters in order 50. A shorter label adds up to 63.
pub fn score(e: &Words<'_>, query: &str) -> Option<u32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let label = e.label.to_lowercase();
    let base = if label == q {
        1000
    } else if label.starts_with(&q) {
        800
    } else if label.split_whitespace().any(|w| w.starts_with(&q)) {
        600
    } else if label.contains(&q) {
        400
    } else if e.id.to_lowercase().contains(&q) {
        300
    } else if let Some((s, _)) = port_score(e.ports, &q) {
        s
    } else if e.groups.iter().any(|g| g.to_lowercase().contains(&q)) {
        200
    } else if e.help.to_lowercase().contains(&q) {
        100
    } else if subsequence(&q, &label) {
        50
    } else {
        return None;
    };
    let short = 64u32.saturating_sub(label.chars().count().min(64) as u32);
    Some(base + short)
}

/// True if the letters of `needle` appear in `hay` in order (spaces ignored).
pub fn subsequence(needle: &str, hay: &str) -> bool {
    let mut h = hay.chars();
    needle
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|c| h.any(|x| x == c))
}

/// The port names of a node type, the outputs first.
fn port_names(spec: &NodeSpec) -> Vec<&'static str> {
    let outputs = spec.outputs.iter().map(|p| p.label);
    outputs.chain(spec.inputs.iter().map(|p| p.label)).collect()
}

/// The port that `query` finds, when neither the name nor the id of the node has the text.
pub fn found_port(spec: &NodeSpec, query: &str) -> Option<&'static str> {
    let q = query.trim().to_lowercase();
    let has = |s: &str| s.to_lowercase().contains(&q);
    if has(spec.label) || has(spec.type_id) {
        return None;
    }
    port_score(&port_names(spec), &q).map(|(_, port)| port)
}

/// [`score`] of a node type.
pub fn score_node(catalog: &Catalog, spec: &NodeSpec, query: &str) -> Option<u32> {
    let mut groups = vec![catalog.group_label(spec.type_id), spec.category];
    groups.extend(spec.tags);
    let words = Words {
        label: spec.label,
        id: spec.type_id,
        groups: &groups,
        ports: &port_names(spec),
        help: spec.help,
    };
    score(&words, query)
}

/// One heading of a node list with its nodes.
#[derive(Clone, Debug)]
pub struct Group {
    pub title: String,
    /// The group starts open.
    pub open: bool,
    pub specs: Vec<&'static NodeSpec>,
}

/// The filters and the text of one node list, made ready for a graph.
pub struct Finder<'a> {
    scene: Scene<'a>,
    filter: NodeFilter,
    text: String,
    /// The nodes of After or Before; `None` when that filter is off or no node is selected (it
    /// then waits and lets every node through).
    fits: Option<Vec<Fit>>,
    ready: Option<BTreeSet<&'static str>>,
    /// A filter word has no such value, so no node matches.
    unknown: bool,
}

impl<'a> Finder<'a> {
    /// `ready` is [`ready_types`] of the scene when the caller keeps it; else it is made here
    /// when the filter needs it.
    pub fn new(
        scene: Scene<'a>,
        filter: NodeFilter,
        text: &str,
        ready: Option<&BTreeSet<&'static str>>,
    ) -> Self {
        let fits = scene.selected.and_then(|_| match filter.fits {
            Fits::Off => None,
            Fits::After => Some(after(&scene)),
            Fits::Before => Some(before(&scene)),
        });
        let ready = filter
            .ready
            .then(|| ready.cloned().unwrap_or_else(|| ready_types(&scene)));
        Self {
            text: text.trim().to_string(),
            scene,
            filter,
            fits,
            ready,
            unknown: false,
        }
    }

    /// A finder for a search field: its filter words and its text. Used where the words stay in
    /// the field (quick-add, the stack). A wrong filter word finds nothing there: Enter must not
    /// add a node that the user did not ask for.
    pub fn of_field(scene: Scene<'a>, field: &str) -> Self {
        let q = parse(scene.catalog, scene.registry, field);
        Self {
            unknown: !q.unknown.is_empty(),
            ..Self::new(scene, q.filter, &q.text, None)
        }
    }

    /// True when `spec` matches all filters. The text does not count.
    pub fn matches(&self, spec: &NodeSpec) -> bool {
        self.matches_without(spec, None)
    }

    fn matches_without(&self, spec: &NodeSpec, skip: Option<Field>) -> bool {
        let f = &self.filter;
        let pack = f.pack.as_deref();
        !self.unknown
            && Field::ALL
                .into_iter()
                .filter(|x| Some(*x) != skip)
                .filter_map(|x| Some((x, f.get(x)?)))
                .all(|(x, i)| x.matches(self.scene.catalog, spec, i))
            && pack.is_none_or(|p| pack_of(spec.type_id).starts_with(p))
            && self.ready.as_ref().is_none_or(|r| r.contains(spec.type_id))
            && self
                .fits
                .as_ref()
                .is_none_or(|v| v.iter().any(|x| x.type_id == spec.type_id))
    }

    /// The score of `spec` when it matches the filters and the text; higher is better.
    pub fn score(&self, spec: &NodeSpec) -> Option<u32> {
        if !self.matches(spec) {
            return None;
        }
        score_node(self.scene.catalog, spec, &self.text)
    }

    /// The port of `spec` that the text finds ([`found_port`]).
    pub fn port(&self, spec: &NodeSpec) -> Option<&'static str> {
        found_port(spec, &self.text)
    }

    /// The nodes of `specs` that match the filters and the text, best first, then by name.
    pub fn search(
        &self,
        specs: impl IntoIterator<Item = &'static NodeSpec>,
    ) -> Vec<&'static NodeSpec> {
        let mut found: Vec<(u32, &'static NodeSpec)> = specs
            .into_iter()
            .filter_map(|s| Some((self.score(s)?, s)))
            .collect();
        found.sort_by(|(a, x), (b, y)| {
            b.cmp(a)
                .then(x.label.cmp(y.label))
                .then(x.type_id.cmp(y.type_id))
        });
        found.into_iter().map(|(_, s)| s).collect()
    }

    pub fn catalog(&self) -> &'a Catalog {
        self.scene.catalog
    }

    /// Which side of the selected node the list is for.
    pub fn side(&self) -> Fits {
        self.filter.fits
    }

    /// The ports for `type_id` while After or Before is on.
    pub fn fit(&self, type_id: &str) -> Option<&Fit> {
        self.fits.as_ref()?.iter().find(|f| f.type_id == type_id)
    }

    /// How many of `specs` each entry of the menu of `field` would leave, with the other filters
    /// as they are: first "Any", then the entries of [`Field::options`].
    pub fn counts(&self, field: Field, specs: &[&'static NodeSpec]) -> Vec<usize> {
        let catalog = self.scene.catalog;
        let mut left = specs.to_vec();
        left.retain(|s| self.matches_without(s, Some(field)));
        let of = |i: usize| {
            let left = left.iter();
            left.filter(|s| field.matches(catalog, s, i)).count()
        };
        let options = 0..field.options(catalog).len();
        std::iter::once(left.len()).chain(options.map(of)).collect()
    }

    /// The nodes of `specs` that match the filters, under their headings. The text does not
    /// count: a search is one list ([`Finder::search`]). Groups without a node are left out.
    ///
    /// The headings say why a node is there: with After or Before the usual nodes and the other
    /// ones, with a graph type its main and its optional nodes, with a function that function,
    /// else the eight functions.
    pub fn groups(&self, specs: &[&'static NodeSpec]) -> Vec<Group> {
        let catalog = self.scene.catalog;
        let mut specs = specs.to_vec();
        specs.retain(|s| self.matches(s));
        specs.sort_by_key(|s| (s.label, s.type_id));
        let group = |title: &str, open, specs: Vec<_>| Group {
            title: title.to_string(),
            open,
            specs,
        };
        let graph = self.filter.get(Field::Graph);
        let mut groups = if let Some(fits) = &self.fits {
            let at = |s: &&NodeSpec| fits.iter().position(|f| f.type_id == s.type_id);
            specs.sort_by_key(at);
            let usual = |s: &&'static NodeSpec| self.fit(s.type_id).is_some_and(|f| f.usual);
            let (first, other): (Vec<_>, Vec<_>) = specs.into_iter().partition(usual);
            let title = if self.filter.fits == Fits::Before {
                "Usual before"
            } else {
                "Usual next"
            };
            let none = first.is_empty();
            vec![
                group(title, true, first),
                group("Other nodes that fit", none, other),
            ]
        } else if let Some(graph) = graph.and_then(|i| catalog.graphs.get(i)) {
            let main = |s: &&'static NodeSpec| {
                let role = catalog
                    .entry(s.type_id)
                    .and_then(|e| e.graphs.get(&graph.id));
                role == Some(&Role::Main)
            };
            let (first, other): (Vec<_>, Vec<_>) = specs.into_iter().partition(main);
            vec![
                group("Main nodes", true, first),
                group("Optional nodes", true, other),
            ]
        } else if let Some(i) = self.filter.get(Field::Function) {
            vec![group(catalog.heading(i), true, specs)]
        } else {
            let mut by: BTreeMap<usize, Vec<&'static NodeSpec>> = BTreeMap::new();
            for s in specs {
                by.entry(catalog.group(s.type_id)).or_default().push(s);
            }
            // the whole list is long: its headings are the first thing to read
            let open = !self.filter.is_off() || by.len() == 1;
            by.into_iter()
                .map(|(at, v)| group(catalog.heading(at), open, v))
                .collect()
        };
        groups.retain(|g| !g.specs.is_empty());
        groups
    }
}

#[cfg(test)]
mod tests;
