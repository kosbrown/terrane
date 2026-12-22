//! The compact graph spec (HL16): a short, line-based text form of a project graph for scripts.
//!
//! Owner: HL16. The format is documented for users in `docs/dev/graph-spec.md`; in short:
//!
//! ```text
//! # comment (anywhere outside a quoted string)
//! terrane-spec 1                      first line: format and version
//! name "Valley"                       project name (a JSON string)
//! world rect 0 0 16384 16384          world rectangle in metres (min x, min y, max x, max y)
//! world height 0 4096                 height range in metres
//! world sea 0                         sea level in metres
//! world seed 0                        document seed
//! settings {"view": {}}               document settings (one JSON object), only if not empty
//!
//! hills: basic.noise "Hills"          node: name, type id, optional label (a JSON string)
//!   period = 5000.0                   parameter = value
//!   kind = ridged
//!   bypass                            optional: the node is bypassed
//!   res 1024                          optional: per-node resolution override
//!   at 260 -80                        optional: position on the graph canvas
//!   note "Main ridge"                 optional: the node's note (a JSON string)
//!
//! hills.height -> erode.height        link: node.port -> node.port [slot N]
//! ```
//!
//! **Values.** A parameter value is written in the short form of its kind: a number, `true` or
//! `false`, an option id or other plain word for an enum, a JSON string for text and file
//! paths, a JSON array for vectors and colours, and the JSON of the value for the structured
//! kinds (gradients, curves, transforms, regions, paths, lists). The kind comes from the
//! registry; where it is not known (a node type the registry lacks, or a stored value whose kind
//! differs from the parameter's), the value carries its kind: `Angle(45.0)`, `Float(1.5)`.
//! Floats are written by `serde_json` with `float_roundtrip`, so they read back bit for bit.
//!
//! **What is kept.** A project turned into a spec and back has an equal graph ([`same_graph`]):
//! the same nodes in the same order (types, stored parameters, bypass, resolution override,
//! label, note), the same links in the same order. Node ids are renumbered 0, 1, 2 ... in spec order
//! (the order of the project's ids). Positions are kept only with [`FromOptions::positions`];
//! without them [`GraphSpec::to_project`] lays the graph out in columns by depth
//! ([`tidy_layout`]). Resources (painted strokes) are not part of a spec: a Paint parameter
//! keeps its resource id, which is empty in a made project. Parts of a file the program does not
//! understand (`Preserved`) are not carried; [`GraphSpec::from_project`] lists them as warnings.
//!
//! **Node names** exist only in the spec. [`GraphSpec::from_project`] derives them from the
//! label, else the type's label, else the type id (lower case, `_` between words, a number
//! appended to repeats), so a generated spec read back and written again is the same text.

use super::format::Project;
use crate::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use crate::params::{ParamSpec, ParamValue, Params};
use crate::registry::Registry;
use crate::spec::{NodeSpec, framework};
use crate::world::WorldInfo;
use glam::DVec2;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// First word of a spec.
pub const SPEC_FORMAT: &str = "terrane-spec";
/// Version of the format written and read.
pub const SPEC_VERSION: u32 = 1;
/// File extension of a spec.
pub const SPEC_EXT: &str = "tspec";
/// Horizontal distance between layout columns, in graph-canvas units (the spacing the
/// fixture projects use).
pub const LAYOUT_COLUMN_STEP: f32 = 260.0;
/// Vertical distance between nodes of one layout column, in graph-canvas units.
pub const LAYOUT_ROW_STEP: f32 = 160.0;
/// Indentation of node lines in a written spec.
const INDENT: &str = "  ";
/// Separator of a link line.
const ARROW: &str = "->";
/// First word of a node's note line (`note "text"`, HL13).
const NOTE_WORD: &str = "note";
/// Project name used when a spec names none.
const DEFAULT_NAME: &str = "Untitled";

/// How serious a [`SpecProblem`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The graph is still valid (for example a required input that is not connected yet);
    /// the app shows the same issue on the node.
    Warning,
    /// The spec cannot be turned into a project.
    Error,
}

/// A problem of a spec, with the line it is on (1-based; 0 = the spec as a whole).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecProblem {
    pub line: usize,
    pub severity: Severity,
    pub msg: String,
}

impl SpecProblem {
    fn error(line: usize, msg: impl Into<String>) -> Self {
        Self {
            line,
            severity: Severity::Error,
            msg: msg.into(),
        }
    }

    fn warning(line: usize, msg: impl Into<String>) -> Self {
        Self {
            line,
            severity: Severity::Warning,
            msg: msg.into(),
        }
    }

    /// True for [`Severity::Error`].
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

impl fmt::Display for SpecProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.severity {
            Severity::Warning => "warning",
            Severity::Error => "error",
        };
        write!(f, "line {}: {what}: {}", self.line, self.msg)
    }
}

/// One parameter line: the id and the value as written.
#[derive(Clone, Debug, PartialEq)]
pub struct SpecParam {
    pub id: String,
    /// The value text (without comment); resolved against the registry by
    /// [`GraphSpec::to_project`].
    pub value: String,
    pub line: usize,
}

/// One node of a spec.
#[derive(Clone, Debug, PartialEq)]
pub struct SpecNode {
    pub name: String,
    pub type_id: String,
    pub label: Option<String>,
    pub bypass: bool,
    pub res: Option<u32>,
    /// Position on the graph canvas; `None` = laid out by [`tidy_layout`].
    pub at: Option<[f32; 2]>,
    /// The node's note (HL13).
    pub note: Option<String>,
    pub params: Vec<SpecParam>,
    /// Line of the header.
    pub line: usize,
}

/// One end of a link: node name and port id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpecEnd {
    pub node: String,
    pub port: String,
}

impl fmt::Display for SpecEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.node, self.port)
    }
}

/// One link line.
#[derive(Clone, Debug, PartialEq)]
pub struct SpecLink {
    pub from: SpecEnd,
    pub to: SpecEnd,
    pub slot: u32,
    pub line: usize,
}

/// A parsed spec.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphSpec {
    /// Project name; `None` = not given.
    pub name: Option<String>,
    pub world: WorldInfo,
    pub settings: Map<String, Value>,
    pub nodes: Vec<SpecNode>,
    pub links: Vec<SpecLink>,
}

/// Options of [`GraphSpec::from_project`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FromOptions {
    /// Write each node's position (`at x y`).
    pub positions: bool,
}

// ---------------------------------------------------------------------------------------------
// Parsing

impl GraphSpec {
    /// Parse a spec. Syntax only: types, ports and values are checked by [`Self::validate`].
    /// Every syntax error is reported, each with its line.
    pub fn parse(text: &str) -> Result<GraphSpec, Vec<SpecProblem>> {
        let mut p = Parser::default();
        for (i, raw) in text.lines().enumerate() {
            p.line(i + 1, raw);
        }
        p.finish()
    }
}

/// Parser state: what has been read so far and the problems found.
#[derive(Default)]
struct Parser {
    seen_header: bool,
    name: Option<String>,
    world: WorldInfo,
    settings: Map<String, Value>,
    nodes: Vec<SpecNode>,
    links: Vec<SpecLink>,
    problems: Vec<SpecProblem>,
}

impl Parser {
    fn line(&mut self, n: usize, raw: &str) {
        let text = strip_comment(raw);
        if text.trim().is_empty() {
            return;
        }
        let indented = text.starts_with([' ', '\t']);
        let text = text.trim();
        let result = if !self.seen_header {
            self.format_line(text)
        } else if indented {
            self.node_line(n, text)
        } else {
            self.top_line(n, text)
        };
        if let Err(msg) = result {
            self.problems.push(SpecProblem::error(n, msg));
        }
    }

    /// The first line: `terrane-spec 1`.
    fn format_line(&mut self, text: &str) -> Result<(), String> {
        self.seen_header = true;
        let mut words = text.split_whitespace();
        if words.next() != Some(SPEC_FORMAT) {
            return Err(format!("a spec starts with `{SPEC_FORMAT} {SPEC_VERSION}`"));
        }
        let version: u32 = parse_word(words.next(), "version")?;
        if version != SPEC_VERSION {
            return Err(format!(
                "spec version {version} is not supported (this program reads {SPEC_VERSION})"
            ));
        }
        no_more(words)
    }

    /// An unindented line: a directive, a node header or a link.
    fn top_line(&mut self, n: usize, text: &str) -> Result<(), String> {
        if text.contains(ARROW) {
            return self.link_line(n, text);
        }
        if let Some((name, rest)) = header_parts(text) {
            return self.header_line(n, name, rest);
        }
        let (word, rest) = split_word(text);
        match word {
            "name" => self.name = Some(parse_json_string(rest)?),
            "world" => self.world_line(rest)?,
            "settings" => self.settings = parse_settings(rest)?,
            _ => {
                return Err(format!(
                    "`{word}` is not a spec line (expected `name`, `world`, `settings`, \
                     `node: type`, `node.port -> node.port` or an indented node line)"
                ));
            }
        }
        Ok(())
    }

    fn world_line(&mut self, rest: &str) -> Result<(), String> {
        let (what, rest) = split_word(rest);
        let mut words = rest.split_whitespace();
        let w = &mut self.world;
        match what {
            "rect" => {
                let v: [f64; 4] = [
                    parse_word(words.next(), "min x")?,
                    parse_word(words.next(), "min y")?,
                    parse_word(words.next(), "max x")?,
                    parse_word(words.next(), "max y")?,
                ];
                w.rect.min = DVec2::new(v[0], v[1]);
                w.rect.max = DVec2::new(v[2], v[3]);
            }
            "height" => {
                w.height_range = (
                    parse_word(words.next(), "lowest height")?,
                    parse_word(words.next(), "highest height")?,
                );
            }
            "sea" => w.sea_level = parse_word(words.next(), "sea level")?,
            "seed" => w.seed = parse_word(words.next(), "seed")?,
            _ => {
                return Err(format!(
                    "`world {what}`: expected rect, height, sea or seed"
                ));
            }
        }
        no_more(words)
    }

    /// `name: type.id ["Label"]`.
    fn header_line(&mut self, n: usize, name: &str, rest: &str) -> Result<(), String> {
        if !is_name(name) {
            return Err(format!(
                "node name `{name}`: use letters, digits and `_`, not starting with a digit"
            ));
        }
        let (type_id, label_text) = split_word(rest);
        if type_id.is_empty() {
            return Err(format!("node `{name}` has no type id"));
        }
        let label = (!label_text.is_empty())
            .then(|| parse_json_string(label_text))
            .transpose()?;
        if let Some(other) = self.nodes.iter().find(|x| x.name == name) {
            return Err(format!(
                "node `{name}` is already defined on line {}",
                other.line
            ));
        }
        self.nodes.push(SpecNode {
            name: name.to_string(),
            type_id: type_id.to_string(),
            label,
            bypass: false,
            res: None,
            at: None,
            note: None,
            params: Vec::new(),
            line: n,
        });
        Ok(())
    }

    /// An indented line below a node header.
    fn node_line(&mut self, n: usize, text: &str) -> Result<(), String> {
        let Some(node) = self.nodes.last_mut() else {
            return Err("an indented line must follow a node line `name: type`".into());
        };
        let (word, rest) = split_word(text);
        // Before the `=` test: a note's text may contain `=`.
        if word == NOTE_WORD && rest.starts_with('"') {
            node.note = Some(parse_json_string(rest)?);
            return Ok(());
        }
        if let Some((id, value)) = text.split_once('=') {
            return add_param(node, n, id.trim(), value.trim());
        }
        let mut words = rest.split_whitespace();
        match word {
            "bypass" => node.bypass = true,
            "res" => node.res = Some(parse_word(words.next(), "resolution")?),
            "at" => {
                node.at = Some([
                    parse_word(words.next(), "x")?,
                    parse_word(words.next(), "y")?,
                ]);
            }
            _ => {
                return Err(format!(
                    "`{word}`: expected `param = value`, `bypass`, `res N`, `at X Y` or `note \"text\"`"
                ));
            }
        }
        no_more(words)
    }

    /// `from.port -> to.port [slot N]`.
    fn link_line(&mut self, n: usize, text: &str) -> Result<(), String> {
        let (from, to) = text.split_once(ARROW).unwrap_or((text, ""));
        let from = parse_end(from.trim())?;
        let mut words = to.split_whitespace();
        let to = parse_end(words.next().unwrap_or(""))?;
        let slot = match words.next() {
            None => 0,
            Some("slot") => parse_word(words.next(), "slot")?,
            Some(w) => return Err(format!("`{w}`: a link ends with its port or `slot N`")),
        };
        no_more(words)?;
        self.links.push(SpecLink {
            from,
            to,
            slot,
            line: n,
        });
        Ok(())
    }

    fn finish(mut self) -> Result<GraphSpec, Vec<SpecProblem>> {
        if !self.seen_header {
            self.problems.push(SpecProblem::error(
                0,
                format!("the spec is empty (it starts with `{SPEC_FORMAT} {SPEC_VERSION}`)"),
            ));
        }
        if !self.problems.is_empty() {
            return Err(self.problems);
        }
        Ok(GraphSpec {
            name: self.name,
            world: self.world,
            settings: self.settings,
            nodes: self.nodes,
            links: self.links,
        })
    }
}

fn add_param(node: &mut SpecNode, n: usize, id: &str, value: &str) -> Result<(), String> {
    if id.is_empty() || id.contains(char::is_whitespace) {
        return Err(format!("`{id}` is not a parameter id"));
    }
    if value.is_empty() {
        return Err(format!("parameter `{id}` has no value"));
    }
    if let Some(p) = node.params.iter().find(|p| p.id == id) {
        return Err(format!(
            "parameter `{id}` is already set on line {}",
            p.line
        ));
    }
    node.params.push(SpecParam {
        id: id.to_string(),
        value: value.to_string(),
        line: n,
    });
    Ok(())
}

/// The text before a `#` that is not inside a JSON string.
fn strip_comment(line: &str) -> &str {
    let mut in_string = false;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            '#' if !in_string => return &line[..i],
            _ => {}
        }
    }
    line
}

/// `name: rest` when the line starts with a word ending in `:`.
fn header_parts(text: &str) -> Option<(&str, &str)> {
    let (word, rest) = split_word(text);
    let name = word.strip_suffix(':')?;
    Some((name, rest))
}

/// The first word and the trimmed rest.
fn split_word(text: &str) -> (&str, &str) {
    let text = text.trim();
    match text.split_once(char::is_whitespace) {
        Some((w, rest)) => (w, rest.trim()),
        None => (text, ""),
    }
}

/// A node name: ASCII letters, digits and `_`, not starting with a digit.
fn is_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `node.port` (the port may contain dots, as `fx.mask` does).
fn parse_end(text: &str) -> Result<SpecEnd, String> {
    let Some((node, port)) = text.split_once('.') else {
        return Err(format!("`{text}` is not `node.port`"));
    };
    if !is_name(node) || port.is_empty() {
        return Err(format!("`{text}` is not `node.port`"));
    }
    Ok(SpecEnd {
        node: node.to_string(),
        port: port.to_string(),
    })
}

fn parse_word<T: std::str::FromStr>(word: Option<&str>, what: &str) -> Result<T, String> {
    let w = word.ok_or_else(|| format!("{what} is missing"))?;
    w.parse()
        .map_err(|_| format!("`{w}` is not a valid {what}"))
}

fn no_more<'a>(mut words: impl Iterator<Item = &'a str>) -> Result<(), String> {
    match words.next() {
        None => Ok(()),
        Some(w) => Err(format!("unexpected `{w}` at the end of the line")),
    }
}

fn parse_json_string(text: &str) -> Result<String, String> {
    serde_json::from_str(text).map_err(|_| format!("`{text}` is not a quoted string"))
}

fn parse_settings(text: &str) -> Result<Map<String, Value>, String> {
    match serde_json::from_str(text) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err("settings must be one JSON object on one line".into()),
    }
}

// ---------------------------------------------------------------------------------------------
// Values

/// The value-kind name (as [`ParamValue::type_name`]) a node expects for a parameter id: its own
/// parameters, then the framework parameters (mask strength, preview simulation resolution,
/// the Output-adjust group).
fn expected_param(spec: &NodeSpec, id: &str) -> Option<ExpectedParam> {
    let params: &'static [ParamSpec] = spec.params;
    if let Some(p) = params.iter().find(|p| p.id == id) {
        return Some(ExpectedParam::Spec(p));
    }
    if id.starts_with(framework::FX_ADJUST_PREFIX) && crate::eval::adjust::supports(spec) {
        return crate::eval::adjust::PARAMS
            .iter()
            .find(|p| p.id == id)
            .map(ExpectedParam::Spec);
    }
    match id {
        framework::FX_STRENGTH if spec.maskable => Some(ExpectedParam::Kind("Float")),
        framework::FX_PREVIEW_SIM_RES => Some(ExpectedParam::Kind("Int")),
        _ => None,
    }
}

/// What a parameter id of a node takes.
#[derive(Clone, Copy)]
enum ExpectedParam {
    /// A declared parameter: its kind and its check.
    Spec(&'static ParamSpec),
    /// A framework parameter known only by its value kind.
    Kind(&'static str),
}

impl ExpectedParam {
    fn type_name(self) -> &'static str {
        match self {
            ExpectedParam::Spec(p) => p.default_value().type_name(),
            ExpectedParam::Kind(k) => k,
        }
    }
}

/// Write a value: the short form when its kind is `expected`, else `Kind(json)`.
fn write_value(v: &ParamValue, expected: Option<&str>) -> String {
    let tagged = serde_json::to_value(v).unwrap_or(Value::Null);
    let inner = tagged.get("v").cloned().unwrap_or(Value::Null);
    if expected == Some(v.type_name()) {
        match &inner {
            Value::String(s) if is_plain_word(s) => s.clone(),
            other => other.to_string(),
        }
    } else {
        format!("{}({inner})", v.type_name())
    }
}

/// A string written without quotes: a word that cannot read as JSON or as a typed value.
fn is_plain_word(s: &str) -> bool {
    let mut chars = s.chars();
    let starts_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    starts_ok
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !matches!(s, "true" | "false" | "null" | "NaN" | "inf")
}

/// Read a value text: `Kind(json)`, else the short form of the `expected` kind.
fn read_value(text: &str, expected: Option<&str>) -> Result<ParamValue, String> {
    let (kind, inner) = match typed_parts(text) {
        Some((k, inner)) => (k, inner),
        None => match expected {
            Some(k) => (k, text),
            None => {
                return Err(format!(
                    "the kind of `{text}` is not known here; write it as `Kind(value)`, \
                     for example `Float(1.5)`"
                ));
            }
        },
    };
    let v = short_json(inner)?;
    serde_json::from_value(json!({ "t": kind, "v": v }))
        .map_err(|e| format!("`{text}` is not a {kind} value: {e}"))
}

/// `Kind(inner)` when the text has that shape.
fn typed_parts(text: &str) -> Option<(&str, &str)> {
    let (kind, rest) = text.split_once('(')?;
    let inner = rest.strip_suffix(')')?;
    let is_kind = kind.starts_with(|c: char| c.is_ascii_uppercase())
        && kind.chars().all(|c| c.is_ascii_alphanumeric());
    is_kind.then_some((kind, inner))
}

/// The JSON of a short-form value: JSON as written, else a plain word as a string.
fn short_json(text: &str) -> Result<Value, String> {
    let text = text.trim();
    match serde_json::from_str(text) {
        Ok(v) => Ok(v),
        Err(_) if is_plain_word(text) => Ok(Value::String(text.to_string())),
        Err(_) if matches!(text, "NaN" | "inf" | "-inf") => {
            Err(format!("`{text}`: values must be finite"))
        }
        Err(e) => Err(format!("`{text}` is not a value: {e}")),
    }
}

// ---------------------------------------------------------------------------------------------
// Spec -> project

/// Node ids by name, assigned in spec order.
type NameIds = BTreeMap<String, NodeId>;

impl GraphSpec {
    /// Check the spec against a registry: node types, parameter ids and values, link ports,
    /// then the graph check of the app ([`GraphDoc::check`]: required inputs, wires that need a
    /// Convert node, ...). Every problem carries the line it is on.
    pub fn validate(&self, reg: &Registry) -> Vec<SpecProblem> {
        let (doc, mut problems) = self.build_graph(reg);
        if problems.iter().all(|p| !p.is_error()) {
            problems.extend(self.graph_issues(&doc, reg));
        }
        problems.sort_by_key(|p| p.line);
        problems
    }

    /// Turn the spec into a project. Fails with every error found (warnings of the graph check
    /// do not stop it; see [`Self::validate`]).
    pub fn to_project(&self, reg: &Registry) -> Result<Project, Vec<SpecProblem>> {
        let (mut graph, problems) = self.build_graph(reg);
        let errors: Vec<SpecProblem> = problems.into_iter().filter(|p| p.is_error()).collect();
        if !errors.is_empty() {
            return Err(errors);
        }
        self.place_nodes(&mut graph);
        let mut project = Project::new(self.name.as_deref().unwrap_or(DEFAULT_NAME));
        project.world = self.world.clone();
        project.settings = self.settings.clone();
        project.graph = graph;
        Ok(project)
    }

    /// The graph (without positions) and the problems found building it.
    fn build_graph(&self, reg: &Registry) -> (GraphDoc, Vec<SpecProblem>) {
        let mut doc = GraphDoc::new();
        let mut problems = Vec::new();
        let mut ids = NameIds::new();
        for node in &self.nodes {
            let doc_node = node_doc(node, reg, &mut problems);
            ids.insert(node.name.clone(), doc.add_node(doc_node));
        }
        for link in &self.links {
            if let Err(msg) = self.add_link(&mut doc, &ids, link, reg) {
                problems.push(SpecProblem::error(link.line, msg));
            }
        }
        (doc, problems)
    }

    fn add_link(
        &self,
        doc: &mut GraphDoc,
        ids: &NameIds,
        link: &SpecLink,
        reg: &Registry,
    ) -> Result<(), String> {
        let from = self.link_end(ids, &link.from)?;
        let to = self.link_end(ids, &link.to)?;
        check_output_port(reg, &doc.nodes[&from], &link.from)?;
        check_input_port(reg, &doc.nodes[&to], &link.to)?;
        let edge = Edge {
            from: PortRef::new(from, &link.from.port),
            to: PortRef::new(to, &link.to.port),
            slot: link.slot,
        };
        doc.connect(edge)
            .map_err(|e| format!("`{} -> {}`: {e}", link.from, link.to))
    }

    fn link_end(&self, ids: &NameIds, end: &SpecEnd) -> Result<NodeId, String> {
        ids.get(&end.node).copied().ok_or_else(|| {
            format!(
                "no node `{}` (nodes: {})",
                end.node,
                list(self.nodes.iter().map(|n| n.name.as_str()))
            )
        })
    }

    /// Issues of [`GraphDoc::check`], on the line of the node they belong to.
    fn graph_issues(&self, doc: &GraphDoc, reg: &Registry) -> Vec<SpecProblem> {
        let lines: BTreeMap<NodeId, (usize, &str)> = doc
            .nodes
            .keys()
            .zip(&self.nodes)
            .map(|(id, n)| (*id, (n.line, n.name.as_str())))
            .collect();
        doc.check(reg)
            .into_iter()
            .map(|issue| match lines.get(&issue.node) {
                Some((line, name)) => SpecProblem::warning(*line, format!("{name}: {}", issue.msg)),
                None => SpecProblem::warning(0, issue.msg),
            })
            .collect()
    }

    /// Set every node's position: its `at`, else the tidy layout.
    fn place_nodes(&self, doc: &mut GraphDoc) {
        let tidy = tidy_layout(doc);
        for ((id, n), sn) in doc.nodes.iter_mut().zip(&self.nodes) {
            n.pos = sn.at.or_else(|| tidy.get(id).copied()).unwrap_or([0.0; 2]);
        }
    }
}

/// The document node of a spec node; problems of its type and parameters go to `problems`.
fn node_doc(node: &SpecNode, reg: &Registry, problems: &mut Vec<SpecProblem>) -> NodeDoc {
    let spec = reg.spec(&node.type_id);
    if spec.is_none() {
        problems.push(SpecProblem::error(
            node.line,
            format!("unknown node type `{}`", node.type_id),
        ));
    }
    let mut doc = NodeDoc::new(&node.type_id);
    doc.label = node.label.clone();
    doc.bypass = node.bypass;
    doc.override_res = node.res;
    doc.note = node.note.clone();
    for p in &node.params {
        if spec.is_none() && typed_parts(&p.value).is_none() {
            continue; // nothing to check it against; the node line reports the unknown type
        }
        match param_value(spec, p) {
            Ok(v) => doc.params.set(p.id.clone(), v),
            Err(msg) => problems.push(SpecProblem::error(p.line, msg)),
        }
    }
    doc
}

/// Resolve one parameter line against the node's spec (if the type is known).
fn param_value(spec: Option<&NodeSpec>, p: &SpecParam) -> Result<ParamValue, String> {
    let expected = match spec {
        Some(s) => Some(expected_param(s, &p.id).ok_or_else(|| {
            format!(
                "`{}` has no parameter `{}` (parameters: {})",
                s.type_id,
                p.id,
                list(s.params.iter().map(|x| x.id))
            )
        })?),
        None => None,
    };
    let v = read_value(&p.value, expected.map(ExpectedParam::type_name))?;
    if let Some(ExpectedParam::Spec(ps)) = expected {
        ps.check(&v).map_err(|e| format!("`{}`: {e}", p.id))?;
    } else if let Some(e) = expected.filter(|e| e.type_name() != v.type_name()) {
        return Err(format!(
            "`{}` takes a {}, not a {}",
            p.id,
            e.type_name(),
            v.type_name()
        ));
    }
    Ok(v)
}

fn check_output_port(reg: &Registry, node: &NodeDoc, end: &SpecEnd) -> Result<(), String> {
    let Some(spec) = reg.spec(&node.type_id) else {
        return Ok(()); // the unknown type is reported on its node line
    };
    if spec.output(&end.port).is_some() {
        return Ok(());
    }
    Err(format!(
        "node `{}` ({}) has no output port `{}` (outputs: {})",
        end.node,
        spec.type_id,
        end.port,
        list(spec.outputs.iter().map(|o| o.id))
    ))
}

fn check_input_port(reg: &Registry, node: &NodeDoc, end: &SpecEnd) -> Result<(), String> {
    let Some(spec) = reg.spec(&node.type_id) else {
        return Ok(());
    };
    if spec.input(&end.port).is_some() || spec.framework_input(&end.port).is_some() {
        return Ok(());
    }
    let mut inputs: Vec<&str> = spec.inputs.iter().map(|i| i.id).collect();
    if spec.maskable {
        inputs.push(framework::FX_MASK);
    }
    Err(format!(
        "node `{}` ({}) has no input port `{}` (inputs: {})",
        end.node,
        spec.type_id,
        end.port,
        list(inputs.into_iter())
    ))
}

/// `a, b, c`, or `none`.
fn list<'a>(items: impl Iterator<Item = &'a str>) -> String {
    let v: Vec<&str> = items.collect();
    if v.is_empty() {
        "none".into()
    } else {
        v.join(", ")
    }
}

/// Positions in columns by depth: a node's column is one more than the deepest node feeding
/// it; nodes of a column are stacked in id order, centred on y = 0.
pub fn tidy_layout(doc: &GraphDoc) -> BTreeMap<NodeId, [f32; 2]> {
    let depth = depths(doc);
    let mut columns: BTreeMap<usize, Vec<NodeId>> = BTreeMap::new();
    for (id, d) in &depth {
        columns.entry(*d).or_default().push(*id);
    }
    let mut out = BTreeMap::new();
    for (d, ids) in columns {
        let centre = (ids.len() as f32 - 1.0) / 2.0;
        for (row, id) in ids.into_iter().enumerate() {
            let x = d as f32 * LAYOUT_COLUMN_STEP;
            let y = (row as f32 - centre) * LAYOUT_ROW_STEP;
            out.insert(id, [x, y]);
        }
    }
    out
}

/// Longest path from a source to each node (0 for sources). Nodes on a loop (which a graph made
/// through [`GraphDoc::connect`] cannot have) stay in column 0.
fn depths(doc: &GraphDoc) -> BTreeMap<NodeId, usize> {
    let mut depth: BTreeMap<NodeId, usize> = doc.nodes.keys().map(|id| (*id, 0)).collect();
    let order = doc.topo_order().unwrap_or_default();
    for id in order {
        let d = depth.get(&id).copied().unwrap_or(0);
        for e in doc.outgoing(id) {
            let to = depth.entry(e.to.node).or_insert(0);
            *to = (*to).max(d + 1);
        }
    }
    depth
}

// ---------------------------------------------------------------------------------------------
// Project -> spec

impl GraphSpec {
    /// The spec of a project, and warnings for the parts a spec does not carry.
    pub fn from_project(
        project: &Project,
        reg: &Registry,
        opts: FromOptions,
    ) -> (GraphSpec, Vec<String>) {
        let names = node_names(&project.graph, reg);
        let nodes = project
            .graph
            .nodes
            .iter()
            .map(|(id, n)| spec_node(&names[id], n, reg, opts))
            .collect();
        let links = project
            .graph
            .edges
            .iter()
            .map(|e| SpecLink {
                from: spec_end(&names, &e.from),
                to: spec_end(&names, &e.to),
                slot: e.slot,
                line: 0,
            })
            .collect();
        let spec = GraphSpec {
            name: Some(project.name.clone()),
            world: project.world.clone(),
            settings: project.settings.clone(),
            nodes,
            links,
        };
        (spec, lost_parts(project, &names))
    }

    /// The spec as text (the format of [`Self::parse`]).
    pub fn to_text(&self) -> String {
        let mut out = String::from("# Terrane graph spec (docs/dev/graph-spec.md)\n");
        out.push_str(&format!("{SPEC_FORMAT} {SPEC_VERSION}\n"));
        if let Some(name) = &self.name {
            out.push_str(&format!("name {}\n", json_string(name)));
        }
        write_world(&mut out, &self.world);
        if !self.settings.is_empty() {
            out.push_str(&format!(
                "settings {}\n",
                Value::Object(self.settings.clone())
            ));
        }
        for node in &self.nodes {
            out.push('\n');
            write_node(&mut out, node);
        }
        if !self.links.is_empty() {
            out.push('\n');
        }
        for link in &self.links {
            out.push_str(&format!("{} {ARROW} {}", link.from, link.to));
            if link.slot != 0 {
                out.push_str(&format!(" slot {}", link.slot));
            }
            out.push('\n');
        }
        out
    }
}

fn json_string(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

fn write_world(out: &mut String, w: &WorldInfo) {
    let r = &w.rect;
    out.push_str(&format!(
        "world rect {} {} {} {}\n",
        r.min.x, r.min.y, r.max.x, r.max.y
    ));
    out.push_str(&format!(
        "world height {} {}\n",
        w.height_range.0, w.height_range.1
    ));
    out.push_str(&format!("world sea {}\n", w.sea_level));
    out.push_str(&format!("world seed {}\n", w.seed));
}

fn write_node(out: &mut String, n: &SpecNode) {
    out.push_str(&format!("{}: {}", n.name, n.type_id));
    if let Some(label) = &n.label {
        out.push_str(&format!(" {}", json_string(label)));
    }
    out.push('\n');
    if n.bypass {
        out.push_str(&format!("{INDENT}bypass\n"));
    }
    if let Some(res) = n.res {
        out.push_str(&format!("{INDENT}res {res}\n"));
    }
    if let Some([x, y]) = n.at {
        out.push_str(&format!("{INDENT}at {x} {y}\n"));
    }
    if let Some(note) = &n.note {
        out.push_str(&format!("{INDENT}{NOTE_WORD} {}\n", json_string(note)));
    }
    for p in &n.params {
        out.push_str(&format!("{INDENT}{} = {}\n", p.id, p.value));
    }
}

fn spec_node(name: &str, n: &NodeDoc, reg: &Registry, opts: FromOptions) -> SpecNode {
    let spec = reg.spec(&n.type_id);
    let params = n
        .params
        .iter()
        .map(|(id, v)| {
            let expected = spec.and_then(|s| expected_param(s, id));
            SpecParam {
                id: id.to_string(),
                value: write_value(v, expected.map(ExpectedParam::type_name)),
                line: 0,
            }
        })
        .collect();
    SpecNode {
        name: name.to_string(),
        type_id: n.type_id.clone(),
        label: n.label.clone(),
        bypass: n.bypass,
        res: n.override_res,
        at: opts.positions.then_some(n.pos),
        note: n.note.clone(),
        params,
        line: 0,
    }
}

fn spec_end(names: &BTreeMap<NodeId, String>, p: &PortRef) -> SpecEnd {
    SpecEnd {
        node: names
            .get(&p.node)
            .cloned()
            .unwrap_or_else(|| format!("missing_{}", p.node.0)),
        port: p.port.clone(),
    }
}

/// Unique spec names for every node, in id order.
fn node_names(doc: &GraphDoc, reg: &Registry) -> BTreeMap<NodeId, String> {
    let mut used = BTreeSet::new();
    doc.nodes
        .iter()
        .map(|(id, n)| {
            let base = name_base(n, reg);
            let name = unique_name(&base, &used);
            used.insert(name.clone());
            (*id, name)
        })
        .collect()
}

/// The name a node would get alone: its label, else its type's label, else its type id.
fn name_base(n: &NodeDoc, reg: &Registry) -> String {
    let source = n
        .label
        .clone()
        .or_else(|| reg.spec(&n.type_id).map(|s| s.label.to_string()))
        .unwrap_or_else(|| n.type_id.rsplit('.').next().unwrap_or("").to_string());
    let slug = slug(&source);
    match slug.chars().next() {
        None => "node".into(),
        Some(c) if c.is_ascii_digit() => format!("n_{slug}"),
        Some(_) => slug,
    }
}

/// Lower case ASCII letters and digits, one `_` for every run of anything else.
fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_end_matches('_').to_string()
}

/// `base`, else `base_2`, `base_3`, ... the first one not used.
fn unique_name(base: &str, used: &BTreeSet<String>) -> String {
    if !used.contains(base) {
        return base.to_string();
    }
    (2..)
        .map(|i| format!("{base}_{i}"))
        .find(|n| !used.contains(n))
        .unwrap_or_else(|| base.to_string())
}

/// Warnings for the parts of a project a spec does not carry.
fn lost_parts(project: &Project, names: &BTreeMap<NodeId, String>) -> Vec<String> {
    let mut out = Vec::new();
    let kept = &project.preserved;
    if !kept.top.is_empty() || !kept.graph.is_empty() {
        out.push("unknown top-level or graph keys of the file are not carried".to_string());
    }
    for (id, node) in &kept.nodes {
        if node.is_empty() {
            continue;
        }
        let name = names.get(id).map_or("?", String::as_str);
        out.push(format!(
            "node `{name}`: unreadable parameters or unknown keys are not carried"
        ));
    }
    if !kept.edges.is_empty() {
        out.push(format!(
            "{} unreadable links are not carried",
            kept.edges.len()
        ));
    }
    if !project.resources.is_empty() {
        out.push(format!(
            "{} resources (painted strokes, files) are not carried; parameters keep their ids",
            project.resources.len()
        ));
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Graph comparison

/// Check that two graphs are equal up to node ids and positions: the same nodes in id order
/// (type, stored parameters, bypass, resolution override, label, note) and the same links in the
/// same order. The error names the first difference.
pub fn same_graph(a: &GraphDoc, b: &GraphDoc) -> Result<(), String> {
    if a.nodes.len() != b.nodes.len() {
        return Err(format!("{} nodes, not {}", b.nodes.len(), a.nodes.len()));
    }
    let map: BTreeMap<NodeId, NodeId> = a
        .nodes
        .keys()
        .copied()
        .zip(b.nodes.keys().copied())
        .collect();
    for ((ia, na), (ib, nb)) in a.nodes.iter().zip(&b.nodes) {
        same_node(na, nb).map_err(|m| format!("node {} / {}: {m}", ia.0, ib.0))?;
    }
    if a.edges.len() != b.edges.len() {
        return Err(format!("{} links, not {}", b.edges.len(), a.edges.len()));
    }
    for (i, (ea, eb)) in a.edges.iter().zip(&b.edges).enumerate() {
        let mapped = Edge {
            from: PortRef::new(map_id(&map, ea.from.node), &ea.from.port),
            to: PortRef::new(map_id(&map, ea.to.node), &ea.to.port),
            slot: ea.slot,
        };
        if &mapped != eb {
            return Err(format!("link {i}: {ea:?} became {eb:?}"));
        }
    }
    Ok(())
}

fn map_id(map: &BTreeMap<NodeId, NodeId>, id: NodeId) -> NodeId {
    map.get(&id).copied().unwrap_or(NodeId(u64::MAX))
}

fn same_node(a: &NodeDoc, b: &NodeDoc) -> Result<(), String> {
    if a.type_id != b.type_id {
        return Err(format!("type {} became {}", a.type_id, b.type_id));
    }
    if !same_params(&a.params, &b.params) {
        return Err(format!(
            "parameters {} became {}",
            a.params.to_json(),
            b.params.to_json()
        ));
    }
    if (a.bypass, a.override_res, &a.label) != (b.bypass, b.override_res, &b.label) {
        return Err("bypass, resolution override or label differ".into());
    }
    if a.note != b.note {
        return Err(format!("note {:?} became {:?}", a.note, b.note));
    }
    Ok(())
}

/// Parameters equal bit for bit (the canonical bytes compare floats by their exact text).
fn same_params(a: &Params, b: &Params) -> bool {
    a.canonical_bytes() == b.canonical_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::EvalCtx;
    use crate::data::PortKind;
    use crate::error::NodeError;
    use crate::node::Node;
    use crate::params::ParamKind;
    use crate::spec::{InputSpec, OutputSpec};

    /// A test node: one optional height input, one height output, a few parameters.
    struct Probe;

    static PROBE_PARAMS: &[ParamSpec] = &[
        ParamSpec::float("period", "Period", 1.0, 1e6, 100.0),
        ParamSpec::new(
            "kind",
            "Kind",
            ParamKind::Enum {
                options: &[("plain", "Plain"), ("ridged", "Ridged")],
                default: "plain",
            },
        ),
        ParamSpec::new("seed", "Seed", ParamKind::Seed),
        ParamSpec::new("note", "Note", ParamKind::Text),
        ParamSpec::new("dir", "Direction", ParamKind::Angle { default: 0.0 }),
        ParamSpec::new("tint", "Tint", ParamKind::Color { default: [1.0; 4] }),
    ];

    static PROBE: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("height", "Height", PortKind::Height).optional()],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        params: PROBE_PARAMS,
        ..NodeSpec::new("test.probe", "Probe", "Test")
    };

    impl Node for Probe {
        fn spec(&self) -> &'static NodeSpec {
            &PROBE
        }
        fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
            Ok(())
        }
    }

    fn reg() -> Registry {
        let mut r = Registry::new();
        r.add(Probe);
        r
    }

    const GOOD: &str = r#"terrane-spec 1
name "Valley # one"   # a comment
world rect 0 0 8192 4096
world height -100 2000.5
world sea 12.25
world seed 42

hills: test.probe "Big Hills"
  period = 5000
  kind = ridged
  note = "a # inside"
  dir = 45.5
  tint = [0.5, 0.25, 1.0, 1.0]
  seed = 7

flat: test.probe
  bypass
  res 1024
  at 10 -20

hills.height -> flat.height
"#;

    #[test]
    fn parses_every_line_kind() {
        let s = GraphSpec::parse(GOOD).expect("parses");
        assert_eq!(s.name.as_deref(), Some("Valley # one"));
        assert_eq!(s.world.rect.max, DVec2::new(8192.0, 4096.0));
        assert_eq!(s.world.height_range, (-100.0, 2000.5));
        assert_eq!(s.world.seed, 42);
        assert_eq!(s.nodes.len(), 2);
        assert_eq!(s.nodes[0].label.as_deref(), Some("Big Hills"));
        assert_eq!(s.nodes[0].params[2].value, "\"a # inside\"");
        assert!(s.nodes[1].bypass);
        assert_eq!(s.nodes[1].res, Some(1024));
        assert_eq!(s.nodes[1].at, Some([10.0, -20.0]));
        assert_eq!(s.links[0].to.to_string(), "flat.height");
        assert_eq!(s.links[0].line, 21);
    }

    #[test]
    fn makes_a_project_with_typed_values() {
        let p = GraphSpec::parse(GOOD).unwrap().to_project(&reg()).unwrap();
        let hills = &p.graph.nodes[&NodeId(0)];
        assert_eq!(hills.params.get("period"), Some(&ParamValue::Float(5000.0)));
        assert_eq!(
            hills.params.get("kind"),
            Some(&ParamValue::Enum("ridged".into()))
        );
        assert_eq!(hills.params.get("seed"), Some(&ParamValue::Seed(7)));
        assert_eq!(hills.params.get("dir"), Some(&ParamValue::Angle(45.5)));
        assert_eq!(p.graph.edges.len(), 1);
        assert_eq!(p.graph.nodes[&NodeId(1)].pos, [10.0, -20.0]);
        assert_eq!(p.world.sea_level, 12.25);
    }

    #[test]
    fn project_to_spec_and_back_is_the_same_graph_and_text() {
        let r = reg();
        let p = GraphSpec::parse(GOOD).unwrap().to_project(&r).unwrap();
        let (spec, warnings) = GraphSpec::from_project(&p, &r, FromOptions::default());
        assert!(warnings.is_empty(), "{warnings:?}");
        let text = spec.to_text();
        let back = GraphSpec::parse(&text).unwrap().to_project(&r).unwrap();
        same_graph(&p.graph, &back.graph).unwrap();
        assert_eq!(back.world, p.world);
        assert_eq!(back.name, p.name);
        let (again, _) = GraphSpec::from_project(&back, &r, FromOptions::default());
        assert_eq!(again.to_text(), text);
        assert!(text.contains("big_hills: test.probe \"Big Hills\""));
        assert!(text.contains("probe: test.probe"));
    }

    #[test]
    fn mismatched_kinds_are_written_typed() {
        let r = reg();
        let mut p = Project::new("t");
        let mut n = NodeDoc::new("test.probe");
        n.params.set("period", ParamValue::Int(3));
        n.params.set("x", ParamValue::Float(f64::MIN_POSITIVE));
        p.graph.add_node(n);
        let mut u = NodeDoc::new("other.unknown");
        u.params.set("v", ParamValue::Vec2([0.1, 1e300]));
        p.graph.add_node(u);
        let (spec, _) = GraphSpec::from_project(&p, &r, FromOptions::default());
        let text = spec.to_text();
        assert!(text.contains("period = Int(3)"), "{text}");
        assert!(text.contains("v = Vec2([0.1,1e+300])"), "{text}");
        // Unknown types cannot be made, but the typed values read back exactly.
        let back = GraphSpec::parse(&text).unwrap();
        let v = read_value(&back.nodes[1].params[0].value, None).unwrap();
        assert_eq!(v, ParamValue::Vec2([0.1, 1e300]));
        let x = read_value(&back.nodes[0].params[1].value, None).unwrap();
        assert_eq!(x, ParamValue::Float(f64::MIN_POSITIVE));
    }

    #[test]
    fn a_wrong_port_is_reported_with_its_line() {
        let text = GOOD.replace("-> flat.height", "-> flat.heigth");
        let problems = GraphSpec::parse(&text).unwrap().validate(&reg());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!(problems[0].line, 21);
        assert!(problems[0].msg.contains("no input port `heigth`"));
        assert!(problems[0].msg.contains("inputs: height"));
        let text = GOOD.replace("hills.height ->", "hills.out ->");
        let problems = GraphSpec::parse(&text).unwrap().validate(&reg());
        assert!(
            problems[0].msg.contains("no output port `out`"),
            "{problems:?}"
        );
    }

    #[test]
    fn validate_reports_types_params_and_nodes_by_line() {
        let text = GOOD
            .replace("test.probe \"Big", "test.nope \"Big")
            .replace("  kind = ridged", "  kind = jagged")
            .replace("  at 10 -20", "  colour = 3")
            .replace("flat.height\n", "lake.height\n");
        let problems = GraphSpec::parse(&text).unwrap().validate(&reg());
        let lines: Vec<usize> = problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, vec![8, 19, 21], "{problems:?}");
        assert!(problems[0].msg.contains("unknown node type `test.nope`"));
        assert!(problems[1].msg.contains("no parameter `colour`"));
        assert!(problems[2].msg.contains("no node `lake`"));
        let text = GOOD.replace("  kind = ridged", "  kind = jagged");
        let problems = GraphSpec::parse(&text).unwrap().validate(&reg());
        assert_eq!(problems[0].line, 10, "{problems:?}");
    }

    #[test]
    fn syntax_errors_carry_their_lines() {
        let text =
            "terrane-spec 1\nworld rect 0 0\n  stray = 1\nn: test.probe\n  =\nwat\na.b -> c\n";
        let problems = GraphSpec::parse(text).unwrap_err();
        let lines: Vec<usize> = problems.iter().map(|p| p.line).collect();
        assert_eq!(lines, vec![2, 3, 5, 6, 7], "{problems:?}");
        assert!(GraphSpec::parse("").is_err());
        assert!(GraphSpec::parse("terrane-spec 2\n").is_err());
        let dup = "terrane-spec 1\na: x.y\na: x.y\n";
        assert_eq!(GraphSpec::parse(dup).unwrap_err()[0].line, 3);
    }

    #[test]
    fn loops_and_double_wires_are_refused() {
        let text = format!("{GOOD}flat.height -> hills.height\n");
        let problems = GraphSpec::parse(&text).unwrap().validate(&reg());
        assert!(problems[0].msg.contains("loop"), "{problems:?}");
        assert_eq!(problems[0].line, 22);
    }

    #[test]
    fn missing_required_input_is_a_warning() {
        static NEEDS: NodeSpec = NodeSpec {
            inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
            outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
            ..NodeSpec::new("test.needs", "Needs", "Test")
        };
        struct Needs;
        impl Node for Needs {
            fn spec(&self) -> &'static NodeSpec {
                &NEEDS
            }
            fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
                Ok(())
            }
        }
        let mut r = reg();
        r.add(Needs);
        let spec = GraphSpec::parse("terrane-spec 1\nlone: test.needs\n").unwrap();
        let problems = spec.validate(&r);
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].severity, Severity::Warning);
        assert_eq!(problems[0].line, 2);
        assert!(spec.to_project(&r).is_ok());
    }

    #[test]
    fn tidy_layout_puts_nodes_in_columns_by_depth() {
        let text = "terrane-spec 1\na: test.probe\nb: test.probe\nc: test.probe\n\
                    a.height -> c.height\n";
        let p = GraphSpec::parse(text).unwrap().to_project(&reg()).unwrap();
        let pos = |i| p.graph.nodes[&NodeId(i)].pos;
        assert_eq!(pos(0), [0.0, -LAYOUT_ROW_STEP / 2.0]);
        assert_eq!(pos(1), [0.0, LAYOUT_ROW_STEP / 2.0]);
        assert_eq!(pos(2), [LAYOUT_COLUMN_STEP, 0.0]);
    }

    #[test]
    fn names_are_slugs_made_unique() {
        assert_eq!(slug("Tile Cut (2)"), "tile_cut_2");
        assert_eq!(slug("--"), "");
        let used: BTreeSet<String> = ["a".to_string(), "a_2".to_string()].into();
        assert_eq!(unique_name("a", &used), "a_3");
        let mut n = NodeDoc::new("x.y");
        n.label = Some("3D view".into());
        assert_eq!(name_base(&n, &reg()), "n_3d_view");
    }

    /// M3 cross-pack check: a node note (HL13) survives the spec (it once was dropped silently,
    /// and `same_graph` did not see it). The text may hold `=`, `#` and quotes.
    #[test]
    fn a_node_note_survives_the_spec() {
        let r = reg();
        let mut p = GraphSpec::parse(GOOD).unwrap().to_project(&r).unwrap();
        let note = "ridge = main # keep \"as is\"";
        p.graph.nodes.get_mut(&NodeId(1)).unwrap().note = Some(note.into());
        let (spec, _) = GraphSpec::from_project(&p, &r, FromOptions::default());
        let back = GraphSpec::parse(&spec.to_text())
            .unwrap()
            .to_project(&r)
            .unwrap();
        same_graph(&p.graph, &back.graph).unwrap();
        assert_eq!(back.graph.nodes[&NodeId(1)].note.as_deref(), Some(note));
        let mut without = back.graph.clone();
        without.nodes.get_mut(&NodeId(1)).unwrap().note = None;
        assert!(
            same_graph(&back.graph, &without)
                .unwrap_err()
                .contains("note")
        );
    }

    #[test]
    fn same_graph_names_the_difference() {
        let r = reg();
        let a = GraphSpec::parse(GOOD)
            .unwrap()
            .to_project(&r)
            .unwrap()
            .graph;
        let mut b = a.clone();
        b.nodes.get_mut(&NodeId(1)).unwrap().bypass = false;
        assert!(same_graph(&a, &b).unwrap_err().contains("node 1"));
        let mut c = a.clone();
        c.nodes.get_mut(&NodeId(0)).unwrap().pos = [99.0, 99.0];
        assert!(same_graph(&a, &c).is_ok());
    }
}
