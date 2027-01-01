//! The common chains (design part E): which output of a node usually goes to which input of
//! another node, with one sentence that says why. The table is `assets/guide/chains.json`,
//! built into the program.
//!
//! The order of the file is meaningful: the first entries for a port are the first suggestions
//! of the graph hints ("Connect to:", "Add next" and the quick-add list on a wire drop).
//!
//! `defaults` has the inputs that usually take an output of one kind. [`Chains::next`] uses them
//! for a port without an entry of its own, so that every node type has a next step.
//!
//! The other lists are for the wires and nodes that the program adds by itself
//! ([`crate::wiring`]): `only`, `no_label`, `follow` and `moves` limit what an input takes, `wrong`,
//! `estimates`, `tints` and `drop_masks` are for [`crate::wiring::Wiring::auto_connect`], and `sources`,
//! `needs_one`, `never_add`, `set` and `content` say what a node needs to give a result
//! ([`crate::wiring::Wiring::missing_plan`]). `combine` says what an output holds when two
//! sources come together on one input ([`crate::wiring::combine`]). A table can leave out each of
//! them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::Deserialize;
use terrane_core::data::{Connect, PortKind};
use terrane_core::graph::NodeDoc;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Transform2D};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::region::DRect;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;

use crate::tutorial::lesson::MAX_SENTENCE_WORDS;

/// The built-in table.
pub const CHAINS_JSON: &str = include_str!("../../../../assets/guide/chains.json");
/// The version of the table format that this program reads.
pub const VERSION: u32 = 1;

/// One end of a chain entry: a node type and one of its ports.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct End {
    #[serde(rename = "type")]
    pub type_id: String,
    pub port: String,
}

/// One entry: the output `from` usually goes to the input `to`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ChainLink {
    pub from: End,
    pub to: End,
    /// One sentence that says why.
    pub why: String,
}

/// The table of common chains.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Chains {
    pub version: u32,
    pub chains: Vec<ChainLink>,
    /// The usual inputs for an output of each kind, best first; a table can leave them out.
    #[serde(default)]
    pub defaults: BTreeMap<PortKind, Vec<End>>,
    /// Inputs that get a wire by itself only from an entry of the table or from an output with
    /// the same label. The kind alone says too little: a height is not a water depth.
    #[serde(default)]
    pub only: Vec<End>,
    /// Outputs and inputs whose label is not enough for a wire by itself: only an entry of the
    /// table connects them. The Water of Resource Map is a score, and the Exposure of Natural
    /// Ways is about waves, not about the sun.
    #[serde(default)]
    pub no_label: Vec<End>,
    /// Pairs of ports that fit by their kind, but give a wrong result.
    #[serde(default)]
    pub wrong: Vec<Wrong>,
    /// Optional inputs that replace an estimate: without a wire, the node looks at its ground. So
    /// an open one can be meant, and no map at all is better than a map of an old ground.
    #[serde(default)]
    pub estimates: Vec<End>,
    /// Types that put one more color on the color in their input `color`, such as the water.
    #[serde(default)]
    pub tints: Vec<String>,
    /// Types whose Masks output leaves out masks of the nodes before them.
    #[serde(default)]
    pub drop_masks: Vec<String>,
    /// Types that put their own masks in the place of masks that say more: River Channel knows
    /// only its river, not the lakes and the sea.
    #[serde(default)]
    pub replace_masks: Vec<String>,
    /// Inputs that belong to another input of their node.
    #[serde(default)]
    pub follow: Vec<Follow>,
    /// Inputs of nodes that put the ground in another place.
    #[serde(default)]
    pub moves: Vec<Moves>,
    /// The usual source for an input of each kind, best first: the mirror of `defaults`.
    #[serde(default)]
    pub sources: BTreeMap<PortKind, Vec<End>>,
    /// Nodes that have no required input but make nothing without a wire, and the input to fill.
    #[serde(default)]
    pub needs_one: Vec<End>,
    /// Types that are never added by themselves: they are empty until the user gives a file or
    /// paints.
    #[serde(default)]
    pub never_add: Vec<String>,
    /// Start values of a node that is added because another one needs it; the first entry that
    /// fits is used.
    #[serde(default)]
    pub set: Vec<StartValues>,
    /// Nodes that need something which only the user can give.
    #[serde(default)]
    pub content: Vec<Content>,
    /// Facts about outputs that a second wire needs.
    #[serde(default)]
    pub combine: SourceFacts,
}

/// A pair of ports that a user connects by mistake.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Wrong {
    pub from: End,
    pub to: End,
    /// The right source. With it, the pair is only wrong while the graph has this source, and
    /// without it the pair is always wrong.
    #[serde(default)]
    pub better: Option<End>,
    /// The input of the same node that the user meant: a wire that is dropped on the card goes
    /// there ([`crate::wiring::first_input`]).
    #[serde(default)]
    pub instead: Option<String>,
    /// What the user reads: what is wrong, one or two sentences.
    pub why: String,
}

/// An input whose ground comes out of its node in another place, so a mask made before the node
/// does not fit the ground after it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Moves {
    #[serde(flatten)]
    pub input: End,
    /// The setting that moves the ground: a transform, or a list whose items have one. `None`
    /// when the node always moves it.
    #[serde(default)]
    pub by: Option<String>,
}

/// True when a setting has a transform that moves something.
fn has_move(v: &ParamValue) -> bool {
    match v {
        ParamValue::Transform2D(t) => *t != Transform2D::default(),
        ParamValue::List(items) => items.iter().any(|i| i.iter().any(|(_, v)| has_move(v))),
        _ => false,
    }
}

/// Facts about outputs that their kind does not tell, for a second wire on an input.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SourceFacts {
    /// Colors that are good only in a part of the world, with the mask output of that part.
    pub own_mask: Vec<MaskedColor>,
    /// Colors with their own transparency.
    pub own_alpha: Vec<End>,
    /// Heights that add a new shape to the ground of their input: not a version of that ground.
    pub new_shape: Vec<End>,
    /// Heights besides the main output that are the full ground too, not a depth.
    pub ground: Vec<End>,
}

/// A color output and the mask output that says where the color is good.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MaskedColor {
    #[serde(flatten)]
    pub color: End,
    pub mask: String,
}

/// The start values of an added node: a node with its defaults is not always a good source. A
/// new Path has no line, and a coast needs ground below the sea.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct StartValues {
    #[serde(rename = "type")]
    pub type_id: String,
    /// The input that the added node feeds; `None` for each input.
    #[serde(default)]
    pub to: Option<End>,
    /// Settings: a number, true or false, or the id of an option.
    #[serde(default)]
    pub values: BTreeMap<String, serde_json::Value>,
    /// Lines for the path setting of the type.
    #[serde(default)]
    pub paths: Vec<StartPath>,
}

/// A line in fractions of the world, so that it fits a world of each size.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct StartPath {
    #[serde(flatten)]
    pub shape: PathShape,
    /// Height of the knots in metres.
    #[serde(default)]
    pub elevation: Option<f32>,
}

/// The shape of a [`StartPath`].
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathShape {
    /// A closed circle around the centre: its radius as a part of the shorter side of the world.
    Ring(f64),
    /// An open line through these points.
    Line(Vec<[f64; 2]>),
}

/// Knots of a [`PathShape::Ring`].
const RING_KNOTS: u32 = 16;

/// What only the user can give to a node: a file, a line, strokes of the brush.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Content {
    #[serde(rename = "type")]
    pub type_id: String,
    /// The setting that keeps it.
    pub param: String,
    /// An input that can give it in place of the setting.
    #[serde(default)]
    pub input: Option<String>,
    /// The word after "Missing:".
    pub label: String,
}

impl StartPath {
    /// The line in the metres of `world`.
    pub fn curve(&self, world: DRect) -> PathCurve {
        let size = world.max - world.min;
        let (points, closed): (Vec<_>, bool) = match &self.shape {
            PathShape::Ring(r) => {
                let radius = r * size.x.min(size.y);
                let centre = world.min + size * 0.5;
                let knot = |i| {
                    let a = f64::from(i) * std::f64::consts::TAU / f64::from(RING_KNOTS);
                    centre + glam::DVec2::from_angle(a) * radius
                };
                ((0..RING_KNOTS).map(knot).collect(), true)
            }
            PathShape::Line(p) => {
                let points = p.iter().map(|p| world.min + size * glam::DVec2::from(*p));
                (points.collect(), false)
            }
        };
        let knots = points.into_iter().map(|p| Knot {
            elevation: self.elevation,
            ..Knot::at(p)
        });
        PathCurve {
            knots: knots.collect(),
            closed,
            kind: CurveKind::Polyline,
        }
    }
}

impl StartValues {
    /// The settings with their values for a node of `spec` in `world`. A value that does not
    /// fit is left out; [`Chains::check`] finds it.
    pub fn params(&self, spec: &NodeSpec, world: DRect) -> Vec<(&'static str, ParamValue)> {
        let given = self.values.iter().filter_map(|(id, v)| {
            let p = spec.params.iter().find(|p| p.id == id)?;
            Some((p.id, setting(p, v)?))
        });
        let mut out: Vec<_> = given.collect();
        if let Some(p) = path_param(spec).filter(|_| !self.paths.is_empty()) {
            let paths = self.paths.iter().map(|p| p.curve(world)).collect();
            out.push((p.id, ParamValue::Paths(PathSet { paths })));
        }
        out
    }
}

/// The setting of a type that keeps lines.
fn path_param(spec: &NodeSpec) -> Option<&'static ParamSpec> {
    spec.params
        .iter()
        .find(|p| matches!(p.kind, ParamKind::Paths { .. }))
}

/// A plain JSON value as a value of the setting `p`; `None` when the type is wrong, the option
/// is unknown or a number is out of the range.
fn setting(p: &ParamSpec, v: &serde_json::Value) -> Option<ParamValue> {
    let value = match p.kind {
        ParamKind::Float { .. } => ParamValue::Float(v.as_f64()?),
        ParamKind::Angle { .. } => ParamValue::Angle(v.as_f64()?),
        ParamKind::Int { .. } => ParamValue::Int(v.as_i64()?),
        ParamKind::Bool { .. } => ParamValue::Bool(v.as_bool()?),
        ParamKind::Enum { .. } => ParamValue::Enum(v.as_str()?.into()),
        _ => return None,
    };
    p.check(&value).ok().filter(|ok| *ok == value)
}

/// An input that takes its wire only from the node that feeds another input of the same node:
/// the mask of a blend is the footprint of the shape in B, not of the ground in A.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Follow {
    #[serde(flatten)]
    pub input: End,
    /// The id of the other input.
    pub of: String,
}

/// A usual next step after an output ([`Chains::next`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Next<'a> {
    pub to: &'a End,
    /// The sentence of the entry; `None` for a default, which is too general for a reason.
    pub why: Option<&'a str>,
}

impl Chains {
    /// Parse a table.
    pub fn parse(json: &str) -> Result<Chains, String> {
        let c: Chains = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if c.version != VERSION {
            return Err(format!(
                "chains version {}; this program reads {VERSION}",
                c.version
            ));
        }
        Ok(c)
    }

    /// The built-in table, parsed once. A table that does not parse gives an empty table (the
    /// test `the_built_in_table_parses` keeps it from shipping).
    pub fn builtin() -> &'static Chains {
        static TABLE: OnceLock<Chains> = OnceLock::new();
        TABLE.get_or_init(|| Chains::parse(CHAINS_JSON).unwrap_or_default())
    }

    /// The entries that start at output `port` of `type_id`, in file order.
    pub fn from<'a>(
        &'a self,
        type_id: &'a str,
        port: &'a str,
    ) -> impl Iterator<Item = &'a ChainLink> + 'a {
        self.chains
            .iter()
            .filter(move |c| c.from.type_id == type_id && c.from.port == port)
    }

    /// The entries that end at input `port` of `type_id`, in file order.
    pub fn to<'a>(
        &'a self,
        type_id: &'a str,
        port: &'a str,
    ) -> impl Iterator<Item = &'a ChainLink> + 'a {
        self.chains
            .iter()
            .filter(move |c| c.to.type_id == type_id && c.to.port == port)
    }

    /// True when input `port` of `type_id` gets a wire by itself only from an entry of the table
    /// or from an output with the same label.
    pub fn is_only(&self, type_id: &str, port: &str) -> bool {
        self.only
            .iter()
            .any(|e| e.type_id == type_id && e.port == port)
    }

    /// True for a type of the list [`Chains::replace_masks`].
    pub fn replaces_masks(&self, type_id: &str) -> bool {
        self.replace_masks.iter().any(|t| t == type_id)
    }

    /// False when the same label is no reason for a wire from output `out` of `from` to input
    /// `input` of `to` ([`Chains::no_label`]).
    pub fn by_label(&self, from: &str, out: &str, to: &str, input: &str) -> bool {
        let is = |e: &End, type_id: &str, port: &str| e.type_id == type_id && e.port == port;
        let mut list = self.no_label.iter();
        !list.any(|e| is(e, from, out) || is(e, to, input))
    }

    /// The entry of [`Chains::wrong`] for output `out` of `from` and input `input` of `to`.
    pub fn wrong(&self, from: &str, out: &str, to: &str, input: &str) -> Option<&Wrong> {
        let is = |e: &End, type_id: &str, port: &str| e.type_id == type_id && e.port == port;
        let mut all = self.wrong.iter();
        all.find(|w| is(&w.from, from, out) && is(&w.to, to, input))
    }

    /// True for a pair that is always wrong, so the program never makes or suggests this wire.
    pub fn is_wrong(&self, from: &str, out: &str, to: &str, input: &str) -> bool {
        let wrong = self.wrong(from, out, to, input);
        wrong.is_some_and(|w| w.better.is_none())
    }

    /// True for an input of the list [`Chains::estimates`].
    pub fn is_estimate(&self, type_id: &str, port: &str) -> bool {
        let mut all = self.estimates.iter();
        all.any(|e| e.type_id == type_id && e.port == port)
    }

    /// True for a type of the list [`Chains::tints`].
    pub fn is_tint(&self, type_id: &str) -> bool {
        self.tints.iter().any(|t| t == type_id)
    }

    /// The input that input `port` of `type_id` follows ([`Follow`]).
    pub fn follows(&self, type_id: &str, port: &str) -> Option<&str> {
        self.follow
            .iter()
            .find(|f| f.input.type_id == type_id && f.input.port == port)
            .map(|f| f.of.as_str())
    }

    /// True when `node` puts the ground of its input `port` in another place.
    pub fn moves(&self, node: &NodeDoc, port: &str) -> bool {
        let mut entries = self.moves.iter();
        let entry = entries.find(|m| m.input.type_id == node.type_id && m.input.port == port);
        entry.is_some_and(|m| match &m.by {
            Some(id) => node.params.get(id).is_some_and(has_move),
            None => true,
        })
    }

    /// The outputs that can supply input `port` (kind `kind`) of `type_id` as a new node, best
    /// first: the entries of the table that end there, then the usual sources of the kind. An
    /// `only` input takes no usual source. A type never feeds itself.
    pub fn suppliers(&self, type_id: &str, port: &str, kind: PortKind) -> Vec<&End> {
        let usual = self.sources.get(&kind).into_iter().flatten();
        let mut out: Vec<&End> = Vec::new();
        let table = self
            .chains
            .iter()
            .filter(|c| c.to.type_id == type_id && c.to.port == port);
        let usual = usual.filter(|_| !self.is_only(type_id, port));
        for end in table.map(|c| &c.from).chain(usual) {
            if end.type_id != type_id
                && !self.never_add.contains(&end.type_id)
                && !out.contains(&end)
            {
                out.push(end);
            }
        }
        out
    }

    /// The input to fill of a type that has no required input but makes nothing alone.
    pub fn needs_one(&self, type_id: &str) -> Option<&str> {
        let mut entries = self.needs_one.iter();
        entries
            .find(|e| e.type_id == type_id)
            .map(|e| e.port.as_str())
    }

    /// The start values of an added `type_id` that feeds the inputs `to` (type, port).
    pub fn start_values(&self, type_id: &str, to: &[(&str, &str)]) -> Option<&StartValues> {
        self.set.iter().find(|s| {
            let fits = |e: &End| to.contains(&(e.type_id.as_str(), e.port.as_str()));
            s.type_id == type_id && s.to.as_ref().is_none_or(fits)
        })
    }

    /// What only the user can give to a `type_id` node.
    pub fn content(&self, type_id: &str) -> Option<&Content> {
        self.content.iter().find(|c| c.type_id == type_id)
    }

    /// The usual next steps after output `port` of `type_id`, which has the kind `kind`: the
    /// entries of the table in file order, else the defaults of the kind. A default never names
    /// `type_id` itself: a second node of the same type is seldom the next step.
    pub fn next(&self, type_id: &str, port: &str, kind: PortKind) -> Vec<Next<'_>> {
        let of_port = |c: &&ChainLink| c.from.type_id == type_id && c.from.port == port;
        let table: Vec<Next<'_>> = self
            .chains
            .iter()
            .filter(of_port)
            .map(|c| Next {
                to: &c.to,
                why: Some(&c.why),
            })
            .collect();
        if !table.is_empty() {
            return table;
        }
        let defaults = self.defaults.get(&kind).into_iter().flatten();
        defaults
            .filter(|to| to.type_id != type_id)
            .map(|to| Next { to, why: None })
            .collect()
    }

    /// The problems of the table against `reg`: an unknown type or port, an output used as an
    /// input (or the other way), kinds that need a Convert node, an entry that is there twice,
    /// and a `why` that is not one short sentence. The defaults are checked in the same way.
    /// Empty when the table is good.
    pub fn check(&self, reg: &Registry) -> Vec<String> {
        let mut errors = Vec::new();
        let mut seen = BTreeSet::new();
        for c in &self.chains {
            let name = format!(
                "{}:{} -> {}:{}",
                c.from.type_id, c.from.port, c.to.type_id, c.to.port
            );
            if !seen.insert((c.from.clone(), c.to.clone())) {
                errors.push(format!("{name}: the entry is there twice"));
            }
            let out = reg
                .spec(&c.from.type_id)
                .and_then(|s| s.output(&c.from.port));
            match (out, input_kind(reg, &c.to)) {
                (None, _) => errors.push(format!("{name}: no such output")),
                (_, None) => errors.push(format!("{name}: no such input")),
                (Some(o), Some(i)) if o.kind.connect_to(i) == Connect::NeedsConvert => {
                    errors.push(format!("{name}: the kinds need a Convert node"));
                }
                _ => {}
            }
            errors.extend(
                check_why(&c.why)
                    .into_iter()
                    .map(|e| format!("{name}: {e}")),
            );
        }
        for (kind, ends) in &self.defaults {
            let mut seen = BTreeSet::new();
            for to in ends {
                let name = format!("default {kind:?} -> {}:{}", to.type_id, to.port);
                if !seen.insert(to) {
                    errors.push(format!("{name}: the entry is there twice"));
                }
                match input_kind(reg, to) {
                    None => errors.push(format!("{name}: no such input")),
                    Some(i) if kind.connect_to(i) == Connect::NeedsConvert => {
                        errors.push(format!("{name}: the kinds need a Convert node"));
                    }
                    _ => {}
                }
            }
        }
        let known = |e: &End| input_kind(reg, e).is_some();
        for e in self.only.iter().filter(|e| !known(e)) {
            errors.push(format!("only {}:{}: no such input", e.type_id, e.port));
        }
        let is_output = |e: &End| {
            let spec = reg.spec(&e.type_id);
            spec.is_some_and(|s| s.output(&e.port).is_some())
        };
        for e in self.no_label.iter().filter(|e| !known(e) && !is_output(e)) {
            errors.push(format!("no_label {}:{}: no such port", e.type_id, e.port));
        }
        for w in &self.wrong {
            let name = format!(
                "wrong {}:{} -> {}:{}",
                w.from.type_id, w.from.port, w.to.type_id, w.to.port
            );
            if !is_output(&w.from)
                || !known(&w.to)
                || w.better.as_ref().is_some_and(|b| !is_output(b))
                || w.instead.as_ref().is_some_and(|port| {
                    let (type_id, port) = (w.to.type_id.clone(), port.clone());
                    !known(&End { type_id, port })
                })
            {
                errors.push(format!("{name}: no such port"));
            }
            if self.chains.iter().any(|c| c.from == w.from && c.to == w.to) && w.better.is_none() {
                errors.push(format!("{name}: the pair is a good one too"));
            }
            let sentences = w.why.split_inclusive(". ").map(str::trim);
            errors.extend(
                sentences
                    .flat_map(check_why)
                    .map(|e| format!("{name}: {e}")),
            );
        }
        for t in self
            .tints
            .iter()
            .chain(&self.drop_masks)
            .chain(&self.replace_masks)
            .filter(|t| reg.spec(t).is_none())
        {
            errors.push(format!("{t}: no such type"));
        }
        for e in self.estimates.iter().filter(|e| !known(e)) {
            errors.push(format!("estimate {}:{}: no such input", e.type_id, e.port));
        }
        for f in &self.follow {
            let of = End {
                type_id: f.input.type_id.clone(),
                port: f.of.clone(),
            };
            if !known(&f.input) || !known(&of) || f.input == of {
                errors.push(format!(
                    "follow {}:{} -> {}: no such pair of inputs",
                    f.input.type_id, f.input.port, f.of
                ));
            }
        }
        for m in &self.moves {
            let name = format!("moves {}:{}", m.input.type_id, m.input.port);
            if input_kind(reg, &m.input).is_none() {
                errors.push(format!("{name}: no such input"));
            }
            let has = |id: &String| {
                let spec = reg.spec(&m.input.type_id);
                spec.is_some_and(|s| s.params.iter().any(|p| p.id == id))
            };
            if m.by.as_ref().is_some_and(|id| !has(id)) {
                errors.push(format!("{name}: no such setting"));
            }
        }
        errors.extend(self.check_needs(reg));
        errors
    }

    /// The part of [`Chains::check`] for the lists of the missing nodes.
    fn check_needs(&self, reg: &Registry) -> Vec<String> {
        let mut errors = Vec::new();
        for (kind, ends) in &self.sources {
            for from in ends {
                let name = format!("source {kind:?} <- {}:{}", from.type_id, from.port);
                let out = reg.spec(&from.type_id).and_then(|s| s.output(&from.port));
                match out.map(|o| o.kind.connect_to(*kind)) {
                    None => errors.push(format!("{name}: no such output")),
                    Some(Connect::NeedsConvert) => {
                        errors.push(format!("{name}: the kinds need a Convert node"));
                    }
                    _ => {}
                }
                if self.never_add.contains(&from.type_id) {
                    errors.push(format!("{name}: this type is never added"));
                }
            }
        }
        for e in &self.needs_one {
            let name = format!("needs_one {}:{}", e.type_id, e.port);
            if input_kind(reg, e).is_none() {
                errors.push(format!("{name}: no such input"));
            } else if reg
                .spec(&e.type_id)
                .is_some_and(|s| s.inputs.iter().any(|i| i.required))
            {
                errors.push(format!("{name}: the type has a required input"));
            }
        }
        for t in self.never_add.iter().filter(|t| reg.spec(t).is_none()) {
            errors.push(format!("never_add {t}: no such type"));
        }
        for s in &self.set {
            let name = format!("set {}", s.type_id);
            let Some(spec) = reg.spec(&s.type_id) else {
                errors.push(format!("{name}: no such type"));
                continue;
            };
            if s.to.as_ref().is_some_and(|e| input_kind(reg, e).is_none()) {
                errors.push(format!("{name}: no such input"));
            }
            for (id, v) in &s.values {
                let p = spec.params.iter().find(|p| p.id == id);
                if p.and_then(|p| setting(p, v)).is_none() {
                    errors.push(format!("{name}: {id} cannot be {v}"));
                }
            }
            if !s.paths.is_empty() && path_param(spec).is_none() {
                errors.push(format!("{name}: no setting for a path"));
            }
        }
        for c in &self.content {
            let known = reg.spec(&c.type_id).is_some_and(|s| {
                s.params.iter().any(|p| p.id == c.param)
                    && c.input.as_ref().is_none_or(|i| s.input(i).is_some())
            });
            if !known {
                errors.push(format!("content {}: no such setting or input", c.type_id));
            }
        }
        errors.extend(self.check_combine(reg));
        errors
    }

    /// The part of [`Chains::check`] for [`SourceFacts`].
    fn check_combine(&self, reg: &Registry) -> Vec<String> {
        let facts = &self.combine;
        let kind = |type_id: &str, port: &str| {
            let out = reg.spec(type_id).and_then(|s| s.output(port));
            out.map(|o| o.kind)
        };
        let mut errors = Vec::new();
        let mut check = |list: &str, e: &End, want: PortKind| {
            if kind(&e.type_id, &e.port) != Some(want) {
                errors.push(format!(
                    "{list} {}:{}: no such {want:?} output",
                    e.type_id, e.port
                ));
            }
        };
        for m in &facts.own_mask {
            check("own_mask", &m.color, PortKind::Color);
            let mask = End {
                type_id: m.color.type_id.clone(),
                port: m.mask.clone(),
            };
            check("own_mask", &mask, PortKind::Mask);
        }
        for e in &facts.own_alpha {
            check("own_alpha", e, PortKind::Color);
        }
        for e in &facts.new_shape {
            check("new_shape", e, PortKind::Height);
        }
        for e in &facts.ground {
            check("ground", e, PortKind::Height);
        }
        errors
    }
}

/// The kind of the input `to`; an entry can also name the framework mask input.
fn input_kind(reg: &Registry, to: &End) -> Option<PortKind> {
    let spec = reg.spec(&to.type_id)?;
    spec.input(&to.port)
        .map(|i| i.kind)
        .or_else(|| spec.framework_input(&to.port))
}

/// The ASD checks of a `why` text: one sentence, at most [`MAX_SENTENCE_WORDS`] words, a final
/// period.
fn check_why(why: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let why = why.trim();
    if !why.ends_with('.') {
        errors.push(format!("{why:?} must end with a period"));
    }
    if why.trim_end_matches('.').contains(". ") {
        errors.push(format!("{why:?} must be one sentence"));
    }
    let words = why.split_whitespace().count();
    if words == 0 || words > MAX_SENTENCE_WORDS {
        errors.push(format!(
            "{why:?} has {words} words; 1 to {MAX_SENTENCE_WORDS}"
        ));
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    #[test]
    fn the_built_in_table_parses() {
        let c = Chains::parse(CHAINS_JSON).expect("assets/guide/chains.json parses");
        assert!(!c.chains.is_empty());
        assert_eq!(Chains::builtin(), &c);
    }

    #[test]
    fn every_chain_fits_the_registry() {
        let errors = Chains::builtin().check(&registry());
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }

    /// The wires of lesson 4, "Build a terrain from scratch" (design A.1).
    #[test]
    fn the_lesson_chain_is_in_the_table() {
        let lesson = [
            ("landform.landform:height", "compose.layer_stack:layers"),
            ("basic.noise:height", "compose.layer_stack:layers"),
            (
                "compose.layer_stack:height",
                "erosion.hydraulic_erosion:height",
            ),
            (
                "erosion.hydraulic_erosion:height",
                "erosion.thermal_erosion:height",
            ),
            (
                "erosion.thermal_erosion:height",
                "water.water_bodies:height",
            ),
            ("water.water_bodies:height", "color.palette_map:value"),
            ("erosion.hydraulic_erosion:flow", "color.palette_map:flow"),
            ("color.palette_map:color", "color.water_tint:color"),
            (
                "water.water_bodies:water_depth",
                "color.water_tint:water_depth",
            ),
            (
                "water.water_bodies:water_type",
                "color.water_tint:water_type",
            ),
            ("water.water_bodies:height", "basic.output:height"),
            ("color.water_tint:color", "basic.output:color"),
        ];
        let c = Chains::builtin();
        for (from, to) in lesson {
            let (ft, fp) = from.split_once(':').expect("type:port");
            let (tt, tp) = to.split_once(':').expect("type:port");
            assert!(
                c.from(ft, fp)
                    .any(|l| l.to.type_id == tt && l.to.port == tp),
                "{from} -> {to} is not in assets/guide/chains.json"
            );
        }
    }

    #[test]
    fn from_and_to_keep_the_file_order() {
        let c = Chains::parse(
            r#"{"version": 1, "chains": [
                {"from": {"type": "a", "port": "o"}, "to": {"type": "b", "port": "i"}, "why": "One."},
                {"from": {"type": "x", "port": "o"}, "to": {"type": "b", "port": "i"}, "why": "Two."},
                {"from": {"type": "a", "port": "o"}, "to": {"type": "c", "port": "i"}, "why": "Three."}
            ]}"#,
        )
        .expect("parses");
        let to: Vec<&str> = c.from("a", "o").map(|l| l.to.type_id.as_str()).collect();
        assert_eq!(to, ["b", "c"]);
        let from: Vec<&str> = c.to("b", "i").map(|l| l.from.type_id.as_str()).collect();
        assert_eq!(from, ["a", "x"]);
        assert_eq!(c.from("a", "other").count(), 0);
    }

    #[test]
    fn the_check_finds_bad_entries() {
        let c = Chains::parse(
            r#"{"version": 1, "chains": [
                {"from": {"type": "basic.noise", "port": "nope"}, "to": {"type": "basic.blur", "port": "height"}, "why": "Bad port."},
                {"from": {"type": "basic.noise", "port": "height"}, "to": {"type": "basic.blur", "port": "height"}, "why": "no period"},
                {"from": {"type": "basic.noise", "port": "height"}, "to": {"type": "basic.blur", "port": "height"}, "why": "Twice."},
                {"from": {"type": "color.palette_map", "port": "color"}, "to": {"type": "basic.blur", "port": "height"}, "why": "Two. Sentences."}
            ]}"#,
        )
        .expect("parses");
        let e = c.check(&registry()).join("\n");
        assert!(e.contains("no such output"), "{e}");
        assert!(e.contains("must end with a period"), "{e}");
        assert!(e.contains("twice"), "{e}");
        assert!(e.contains("Convert node"), "{e}");
        assert!(e.contains("one sentence"), "{e}");
        assert!(Chains::parse(r#"{"version": 2, "chains": []}"#).is_err());
    }

    const ALL_KINDS: [PortKind; 8] = [
        PortKind::Height,
        PortKind::Mask,
        PortKind::Scalar,
        PortKind::Vector2,
        PortKind::Color,
        PortKind::Path,
        PortKind::Points,
        PortKind::Masks,
    ];

    #[test]
    fn every_kind_has_defaults() {
        let c = Chains::builtin();
        for kind in ALL_KINDS {
            assert!(!c.next("no.type", "o", kind).is_empty(), "{kind:?}");
        }
        assert_eq!(c.defaults.len(), ALL_KINDS.len());
    }

    #[test]
    fn a_table_entry_wins_over_the_default() {
        let c = Chains::builtin();
        let types = |t: &str, p: &str, k| -> Vec<&str> {
            let next = c.next(t, p, k);
            next.iter().map(|n| n.to.type_id.as_str()).collect()
        };
        // the table: Plane has no entry, River Channel has one of its own
        assert_eq!(
            types("landform.plane", "height", PortKind::Height),
            [
                "erosion.hydraulic_erosion",
                "color.palette_map",
                "basic.output"
            ]
        );
        let river = c.next("water.river_channel", "height", PortKind::Height);
        assert_eq!(
            types("water.river_channel", "height", PortKind::Height),
            ["color.palette_map", "basic.output"]
        );
        assert_eq!(
            river[0].why,
            Some("Palette Map turns the heights into colors.")
        );
        // a default has no sentence and never names the node's own type
        let own = c.next("basic.mask_morphology", "mask", PortKind::Mask);
        assert!(own.iter().all(|n| n.why.is_none()));
        assert_eq!(
            types("basic.mask_morphology", "mask", PortKind::Mask),
            ["basic.mask_blend", "basic.output"]
        );
    }

    #[test]
    fn the_check_finds_bad_only_and_follow_inputs() {
        let c = Chains::parse(
            r#"{"version": 1, "chains": [],
                "only": [
                    {"type": "color.water_tint", "port": "water_depth"},
                    {"type": "color.water_tint", "port": "nope"}
                ],
                "no_label": [
                    {"type": "resources.resource_map", "port": "water"},
                    {"type": "resources.natural_ways", "port": "exposure"},
                    {"type": "resources.resource_map", "port": "nope"}
                ],
                "follow": [
                    {"type": "basic.mask_blend", "port": "mask", "of": "b"},
                    {"type": "basic.mask_blend", "port": "mask", "of": "nope"},
                    {"type": "basic.mask_blend", "port": "mask", "of": "mask"}
                ],
                "moves": [
                    {"type": "compose.placement", "port": "height", "by": "transform"},
                    {"type": "compose.placement", "port": "nope"},
                    {"type": "compose.placement", "port": "scalar", "by": "nope"}
                ]
            }"#,
        )
        .expect("parses");
        let e = c.check(&registry());
        assert_eq!(e.len(), 6, "{e:?}");
        let to_sheet = |out| c.by_label("resources.resource_map", out, "carto.map_sheet", "water");
        assert!(!to_sheet("water") && to_sheet("food"));
        let to_ways = |input| {
            let ways = "resources.natural_ways";
            c.by_label("datamaps.sun_exposure", "mask", ways, input)
        };
        assert!(!to_ways("exposure") && to_ways("area"));
        assert!(c.is_only("color.water_tint", "water_depth"));
        assert!(!c.is_only("color.water_tint", "color"));
        assert_eq!(c.follows("basic.mask_blend", "mask"), Some("b"));
        assert_eq!(c.follows("basic.mask_blend", "a"), None);
    }

    #[test]
    fn the_check_finds_bad_lists_for_missing_nodes() {
        let c = Chains::parse(
            r#"{"version": 1, "chains": [],
                "sources": {"Mask": [
                    {"type": "datamaps.slope", "port": "mask"},
                    {"type": "datamaps.slope", "port": "nope"},
                    {"type": "basic.noise", "port": "height"},
                    {"type": "paint.paint_mask", "port": "mask"}
                ]},
                "needs_one": [
                    {"type": "basic.output", "port": "height"},
                    {"type": "basic.blur", "port": "height"},
                    {"type": "basic.output", "port": "nope"}
                ],
                "never_add": ["paint.paint_mask", "no.type"],
                "set": [
                    {"type": "landform.landform", "values": {"kind": "isle", "size": 5500}},
                    {"type": "landform.landform", "values": {"kind": "nope", "size": -1, "x": 1}},
                    {"type": "basic.noise", "paths": [{"ring": 0.2}]}
                ],
                "content": [
                    {"type": "import.import", "param": "file", "label": "File"},
                    {"type": "import.import", "param": "nope", "label": "File"}
                ]
            }"#,
        )
        .expect("parses");
        let e = c.check(&registry());
        assert_eq!(e.len(), 11, "{e:#?}");
        assert_eq!(c.needs_one("basic.output"), Some("height"));
        assert_eq!(c.needs_one("basic.noise"), None);
        // a usual source is not for the type itself, and a type that is never added is left out
        let types = |t: &str| -> Vec<&str> {
            let s = c.suppliers(t, "mask", PortKind::Mask);
            s.iter().map(|e| e.type_id.as_str()).collect()
        };
        assert_eq!(types("basic.mask_blend")[0], "datamaps.slope");
        assert_eq!(types("datamaps.slope"), ["basic.noise"]);
    }

    #[test]
    fn a_start_path_fits_the_world() {
        let world = DRect::new(
            glam::DVec2::new(100.0, 0.0),
            glam::DVec2::new(1100.0, 400.0),
        );
        let start = |json: &str| -> PathCurve {
            serde_json::from_str::<StartPath>(json)
                .expect("a start path")
                .curve(world)
        };
        let ring = start(r#"{"ring": 0.25, "elevation": 200}"#);
        assert!(ring.closed && ring.knots.len() == 16);
        for k in &ring.knots {
            assert!((k.pos.distance(glam::DVec2::new(600.0, 200.0)) - 100.0).abs() < 1e-9);
            assert_eq!(k.elevation, Some(200.0));
        }
        let line = start(r#"{"line": [[0, 0.5], [1, 1]]}"#);
        let ends = [line.knots[0].pos, line.knots[1].pos];
        assert_eq!(
            ends,
            [
                glam::DVec2::new(100.0, 200.0),
                glam::DVec2::new(1100.0, 400.0)
            ]
        );
        assert!(!line.closed && line.knots[0].elevation.is_none());
    }

    #[test]
    fn a_table_without_defaults_still_parses() {
        let c = Chains::parse(r#"{"version": 1, "chains": []}"#).expect("parses");
        assert!(c.next("a", "o", PortKind::Height).is_empty());
    }

    #[test]
    fn the_check_finds_bad_defaults() {
        let c = Chains::parse(
            r#"{"version": 1, "chains": [], "defaults": {
                "Height": [
                    {"type": "basic.blur", "port": "height"},
                    {"type": "basic.blur", "port": "height"},
                    {"type": "basic.blur", "port": "nope"},
                    {"type": "no.type", "port": "height"},
                    {"type": "basic.blur", "port": "fx.mask"}
                ],
                "Mask": [{"type": "basic.blur", "port": "fx.mask"}]
            }}"#,
        )
        .expect("parses");
        let e = c.check(&registry());
        assert_eq!(e.len(), 4, "{e:?}");
        assert!(e[0].contains("twice"), "{e:?}");
        assert!(e[1].contains("no such input"), "{e:?}");
        assert!(e[2].contains("no such input"), "{e:?}");
        assert!(e[3].contains("Convert node"), "{e:?}");
        let unknown = r#"{"version": 1, "chains": [], "defaults": {"Heat": []}}"#;
        assert!(Chains::parse(unknown).is_err());
    }
}
