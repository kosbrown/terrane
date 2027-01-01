//! Why a node has no result, in plain English: what, where, when, why and how to fix.
//!
//! This is the only place that turns a [`NodeError`] into text for the user. The inspector, the
//! node card, the Issues popover and the copied text use it, so they always say the same. It is
//! pure: it reads the graph, the registry and the bridge's [`NodeStatusInfo`], and it draws
//! nothing.
//!
//! Port and setting ids become the labels of the [`NodeSpec`]. A message of a node can hold text
//! made for developers (`Region { ... }`, `NodeId(3)`, "(os error 2)"); [`plain`] removes it.

use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::eval::adjust;
use terrane_core::eval::request::EvalError;
use terrane_core::graph::{GraphDoc, NodeDoc, NodeId, links};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::registry::Registry;
use terrane_core::spec::{NodeSpec, framework};
use terrane_ui_kit::tokens::Status;

use crate::engine_bridge::{Backend, Issue, NodeState, NodeStatusInfo, node_signature};
use crate::guide::chains::Chains;
use crate::guide::pages::kind_word;
use crate::import::STRETCHED_NOTICE;
use crate::wiring;

/// The button of [`STRETCHED_NOTICE`]: the choice of Fit that it sets.
const FIT_INSIDE: &str = "Fit inside world";

/// Title of the place with all answers, and label of what opens it.
pub const TITLE: &str = "Why it failed";
/// Label of the button that copies [`details`].
pub const COPY: &str = "Copy details";
/// Label of the row that says what to do.
pub const FIX_ROW: &str = "How to fix";
/// Toast after a copy.
pub const COPIED: &str = "Details copied.";

/// The last failure of a node in the preview.
#[derive(Clone, Debug, PartialEq)]
pub struct FailureInfo {
    pub error: NodeError,
    /// Resolution of the preview that failed, pixels.
    pub res: u32,
    /// The pixel the failed tile starts at; `None` when the node computed the whole terrain.
    pub tile: Option<[i64; 2]>,
    pub backend: Backend,
    /// When it failed: the clock for the copied text, the instant for "12 s ago".
    pub at: SystemTime,
    pub since: Instant,
    /// [`crate::engine_bridge::node_signature`] of the node that failed: with another signature
    /// this failure is not true any more.
    pub signature: u64,
}

/// What the fix button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixAction {
    /// Run the preview again.
    Retry,
    /// Reset the node's parameters.
    ResetParams,
    /// Select the node that failed first.
    Select(NodeId),
    /// Fit the image of an Import node inside the world, so that it keeps its shape.
    FitInside,
}

/// Why a node has no result.
#[derive(Clone, Debug, PartialEq)]
pub struct Explanation {
    pub status: Status,
    /// A few words for a small place ("No Height input").
    pub short: String,
    pub what: String,
    pub place: String,
    /// `None` when the preview did not run the node yet.
    pub when: Option<String>,
    pub why: String,
    pub fix: Option<String>,
    /// The fix button: its label and what it does.
    pub action: Option<(String, FixAction)>,
}

impl Explanation {
    /// The labelled rows, in reading order.
    pub fn rows(&self) -> Vec<(&'static str, &str)> {
        [
            ("What", Some(&self.what)),
            ("Where", Some(&self.place)),
            ("When", self.when.as_ref()),
            ("Why", Some(&self.why)),
            (FIX_ROW, self.fix.as_ref()),
        ]
        .into_iter()
        .filter_map(|(label, text)| Some((label, text?.as_str())))
        .collect()
    }

    /// Why, and how to fix it on a new line (the banner).
    pub fn summary(&self) -> String {
        match &self.fix {
            Some(fix) => format!("{}\n{fix}", self.why),
            None => self.why.clone(),
        }
    }
}

/// The name of a node: its own label, else the label of its type.
pub fn node_name(g: &GraphDoc, reg: &Registry, id: NodeId) -> String {
    let Some(n) = g.nodes.get(&id) else {
        return format!("Node {}", id.0);
    };
    n.label
        .clone()
        .filter(|l| !l.trim().is_empty())
        .or_else(|| reg.spec(&n.type_id).map(|s| s.label.to_string()))
        .unwrap_or_else(|| n.type_id.clone())
}

/// Why node `id` has no result; `None` when it did not fail and nothing blocks it.
pub fn explain(
    g: &GraphDoc,
    reg: &Registry,
    statuses: &BTreeMap<NodeId, NodeStatusInfo>,
    id: NodeId,
) -> Option<Explanation> {
    let node = g.nodes.get(&id)?;
    let status = statuses.get(&id);
    let failure = status.and_then(|s| s.failure.as_ref());
    let name = node_name(g, reg, id);
    let Some(spec) = reg.spec(&node.type_id) else {
        return Some(Explanation {
            status: Status::Error,
            short: CANNOT_COMPUTE.into(),
            what: no_result(&name),
            place: name,
            when: failure.map(when),
            why: unknown_type(&node.type_id),
            fix: None,
            action: None,
        });
    };
    // Stored parameters that are not valid stop the node before anything else.
    let invalid = Params::normalize(spec.params, &node.params).err();
    let error = match status.map(|s| &s.state) {
        _ if let Some(e) = invalid => e,
        Some(NodeState::Blocked(first)) => return Some(blocked(g, reg, statuses, id, *first)),
        // While the same node computes again, the last failure stays.
        Some(NodeState::Error(_) | NodeState::Computing) if failure.is_some() => {
            failure?.error.clone()
        }
        Some(NodeState::Error(message)) => NodeError::Failed(message.clone()),
        _ => return None,
    };
    if error.is_cancelled() {
        return None;
    }
    let cause = Cause::of(g, reg, id, &error);
    let mut place = match cause.part {
        Some(part) => format!("{name}, {part}"),
        None => name.clone(),
    };
    if let Some([x, y]) = failure.and_then(|f| f.tile) {
        place += &format!(", tile at x {x}, y {y}");
    }
    Some(Explanation {
        status: Status::Error,
        short: cause.short,
        what: no_result(&name),
        place,
        when: failure.map(when),
        why: cause.why,
        fix: Some(cause.fix),
        action: cause.action.map(|a| (action_label(g, reg, a), a)),
    })
}

/// The text of an issue, without the name of its node: the same Why sentence as the inspector.
pub fn issue_text(g: &GraphDoc, reg: &Registry, issue: &Issue) -> String {
    let node = issue.node.and_then(|id| Some((id, g.nodes.get(&id)?)));
    match (node, &issue.cause) {
        (Some((_, n)), Some(_)) if reg.spec(&n.type_id).is_none() => unknown_type(&n.type_id),
        (Some((id, _)), Some(error)) => Cause::of(g, reg, id, error).why,
        _ => {
            let spec = node.and_then(|(_, n)| reg.spec(&n.type_id));
            sentence(&without_name(&plain(g, reg, &issue.text), spec))
        }
    }
}

/// [`issue_text`], and how to fix it on a new line where the cause is known (the banner).
pub fn issue_summary(g: &GraphDoc, reg: &Registry, issue: &Issue) -> String {
    let text = issue_text(g, reg, issue);
    match (issue.node, &issue.cause) {
        (Some(id), Some(error)) if g.nodes.contains_key(&id) => {
            format!("{text}\n{}", Cause::of(g, reg, id, error).fix)
        }
        _ => text,
    }
}

/// The text of "Copy details": the rows, with the UTC time, and a line for a problem report. `clean`
/// removes private names from the values; the labels are ours, also when a project has the name
/// "Why".
pub(crate) fn details(
    g: &GraphDoc,
    reg: &Registry,
    statuses: &BTreeMap<NodeId, NodeStatusInfo>,
    id: NodeId,
    clean: impl Fn(&str) -> String,
) -> Option<String> {
    let e = explain(g, reg, statuses, id)?;
    // A blocked node has no failure of its own: the report is about the first node that failed.
    let from = match statuses.get(&id).map(|s| &s.state) {
        Some(NodeState::Blocked(first)) => *first,
        _ => id,
    };
    let failure = statuses.get(&from).and_then(|s| s.failure.as_ref());
    let mut out = String::new();
    for (label, text) in e.rows() {
        out += &format!("{label}: {}", clean(text));
        if label == "When"
            && let Some(f) = failure
        {
            out += &format!(" ({})", utc(f.at));
        }
        out.push('\n');
    }
    // an unknown type comes from a file and can be any text
    let known = g.nodes.get(&from).and_then(|n| reg.spec(&n.type_id));
    let type_id = known.map_or("unknown type", |s| s.type_id);
    out += &format!(
        "Terrane {}, {type_id}, node {}",
        env!("CARGO_PKG_VERSION"),
        from.0
    );
    if let Some(f) = failure {
        let raw = clean(&plain(g, reg, &f.error.to_string()));
        out += &format!(", {}: {raw}", f.backend.label());
    }
    out.push('\n');
    Some(out)
}

/// When and how a small preview of a card failed ([`add_card_failure`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardRun {
    pub res: u32,
    pub backend: Backend,
    pub at: SystemTime,
    pub since: Instant,
}

/// Put the failure of the card preview of node `id` in `out`, in the form that [`explain`] reads.
/// The main preview knows only the nodes before the viewed one; a card also shows its picture
/// when it is not there, and its reason must have the same words. A failure of a node before `id`
/// also explains that node.
pub fn add_card_failure(
    out: &mut BTreeMap<NodeId, NodeStatusInfo>,
    g: &GraphDoc,
    reg: &Registry,
    id: NodeId,
    error: &EvalError,
    run: CardRun,
) {
    let failed = |node: NodeId, error: NodeError| NodeStatusInfo {
        state: NodeState::Error(error.to_string()),
        backend: run.backend,
        failure: Some(FailureInfo {
            error,
            res: run.res,
            tile: None,
            backend: run.backend,
            at: run.at,
            since: run.since,
            signature: node_signature(g, node),
        }),
        ..NodeStatusInfo::default()
    };
    let (first, own) = match error {
        EvalError::Cancelled => return,
        EvalError::Node { node, error } => (*node, Some(error.clone())),
        EvalError::Gpu { node, error } => (*node, Some(NodeError::Failed(error.to_string()))),
        EvalError::Blocked { by, .. } => (*by, None),
        e => (id, Some(NodeError::Failed(request_reason(g, reg, e)))),
    };
    if let Some(error) = own {
        out.insert(first, failed(first, error));
    }
    if first != id {
        let waits = NodeStatusInfo {
            state: NodeState::Blocked(first),
            backend: run.backend,
            ..NodeStatusInfo::default()
        };
        out.insert(id, waits);
    }
}

/// The reason of a preview that could not run and names no node.
pub fn request_reason(g: &GraphDoc, reg: &Registry, e: &EvalError) -> String {
    match e {
        EvalError::NoNode(_) => "the node has no result".into(),
        EvalError::NoOutput { node, .. } | EvalError::Blocked { node, .. } => {
            format!("{} has no result", node_name(g, reg, *node))
        }
        EvalError::BadRegion(_) => "the setting World width or World depth is not valid".into(),
        EvalError::Node { error, .. } => trim_stop(&plain(g, reg, &error.to_string())),
        EvalError::Gpu { error, .. } => trim_stop(&error.to_string()),
        EvalError::Threads(m) => trim_stop(&plain(g, reg, m)),
        EvalError::Cycle | EvalError::Cancelled => e.to_string(),
    }
}

const CANNOT_COMPUTE: &str = "Cannot compute";
const TRY_AGAIN: &str = "Try again";
const CHANGE_AND_RETRY: &str = "Change the settings or the inputs, then try again.";

/// The parts of a text that follow from the error of the node.
struct Cause {
    short: String,
    /// "input Height" or "setting File".
    part: Option<String>,
    why: String,
    fix: String,
    action: Option<FixAction>,
}

impl Cause {
    fn of(g: &GraphDoc, reg: &Registry, id: NodeId, error: &NodeError) -> Self {
        let node = g.nodes.get(&id);
        let spec = node.and_then(|n| reg.spec(&n.type_id));
        match error {
            NodeError::MissingInput(port) => missing_input(g, reg, id, node, spec, port),
            NodeError::BadParam { id: param, msg } => {
                let reason = trim_stop(&plain(g, reg, msg));
                match spec.and_then(|s| setting_label(s, param)) {
                    Some(label) => Self {
                        short: format!("Check {label}"),
                        part: Some(format!("setting {label}")),
                        why: format!("The setting {label} is not valid: {reason}."),
                        fix: format!("Change {label}, or reset the parameters."),
                        action: Some(FixAction::ResetParams),
                    },
                    None => Self::other(sentence(&reason)),
                }
            }
            NodeError::OutOfBudget { bytes } => Self {
                short: "Not enough memory".into(),
                part: None,
                why: format!(
                    "The node needs {:.1} GB, which is more than the free memory.",
                    gigabytes(*bytes)
                ),
                fix: "Use a lower preview resolution.".into(),
                action: Some(FixAction::Retry),
            },
            NodeError::Io(msg) => Self {
                short: "File problem".into(),
                part: None,
                why: sentence(&without_name(&plain(g, reg, msg), spec)),
                fix: "Make sure that the file exists and that you can open it.".into(),
                action: Some(FixAction::Retry),
            },
            NodeError::Contract(msg) | NodeError::Panic(msg) => Self {
                short: "Node fault".into(),
                part: None,
                why: format!("The node has a fault: {}.", trim_stop(&plain(g, reg, msg))),
                fix: "Try again. If it fails again, copy the details and report the problem."
                    .into(),
                action: Some(FixAction::Retry),
            },
            NodeError::Failed(msg) => {
                Self::other(sentence(&without_name(&plain(g, reg, msg), spec)))
            }
            // Cancelled is no failure: `explain` never asks for it.
            NodeError::Cancelled => Self::other(sentence(&error.to_string())),
        }
    }

    /// A failure with no better text than its own message.
    fn other(why: String) -> Self {
        Self {
            short: CANNOT_COMPUTE.into(),
            part: None,
            why,
            fix: CHANGE_AND_RETRY.into(),
            action: Some(FixAction::Retry),
        }
    }
}

fn missing_input(
    g: &GraphDoc,
    reg: &Registry,
    id: NodeId,
    node: Option<&NodeDoc>,
    spec: Option<&NodeSpec>,
    port: &str,
) -> Cause {
    // Some nodes add how they read the port: "height (context)".
    let port = port.split_once(" (").map_or(port, |(p, _)| p);
    let Some((label, kind)) = spec.and_then(|s| input_label(s, port)) else {
        // Not a port: the message names what is missing.
        return Cause::other(format!("Missing input `{}`.", port.replace('`', "")));
    };
    // The input of a Receive comes from a Send, never from a wire.
    if let Some(reason) = node.and_then(|n| links::unlinked(n, &links::senders(g))) {
        return Cause {
            part: Some(format!("input {label}")),
            action: None,
            ..Cause::other(sentence(&reason))
        };
    }
    if g.edges.iter().any(|e| e.to.node == id && e.to.port == port) {
        // There is a wire, but it brought nothing.
        return Cause {
            part: Some(format!("input {label}")),
            ..Cause::other(format!("Missing input `{label}`."))
        };
    }
    let usual = spec.and_then(|s| wiring::usual_text(reg, Chains::builtin(), s, s.input(port)?));
    Cause {
        short: format!("No {label} input"),
        part: Some(format!("input {label}")),
        why: format!("The input {label} has no wire."),
        fix: usual
            .unwrap_or_else(|| format!("Connect a {} output to {label}.", accepted_kinds(kind))),
        action: None,
    }
}

/// The text of a node that waits for `first`, the first node that failed.
fn blocked(
    g: &GraphDoc,
    reg: &Registry,
    statuses: &BTreeMap<NodeId, NodeStatusInfo>,
    id: NodeId,
    first: NodeId,
) -> Explanation {
    let origin = node_name(g, reg, first);
    // Only a node that failed itself: a damaged status must not send us round in a loop.
    let its = statuses
        .get(&first)
        .filter(|s| !matches!(s.state, NodeState::Blocked(_)))
        .and_then(|_| explain(g, reg, statuses, first));
    let mut why = format!("{origin} failed, so this node has no result.");
    if let Some(e) = &its {
        why += &format!(" {}", e.why);
    }
    let action = FixAction::Select(first);
    Explanation {
        status: Status::Warning,
        short: format!("{origin} failed"),
        what: no_result(&node_name(g, reg, id)),
        place: format!("{origin}, before this node"),
        when: its.and_then(|e| e.when),
        why,
        fix: Some(format!("Repair {origin} first.")),
        action: Some((action_label(g, reg, action), action)),
    }
}

fn action_label(g: &GraphDoc, reg: &Registry, a: FixAction) -> String {
    match a {
        FixAction::Retry => TRY_AGAIN.into(),
        FixAction::ResetParams => "Reset parameters".into(),
        FixAction::Select(n) => format!("Select {}", node_name(g, reg, n)),
        FixAction::FitInside => FIT_INSIDE.into(),
    }
}

/// The button for a notice of a node that has a result, when one step can end it.
pub fn notice_action(issue: &Issue) -> Option<(String, FixAction)> {
    (issue.text == STRETCHED_NOTICE).then(|| (FIT_INSIDE.into(), FixAction::FitInside))
}

fn no_result(name: &str) -> String {
    format!("{name} has no result.")
}

fn unknown_type(type_id: &str) -> String {
    format!("The node type `{type_id}` is not installed. The node is kept as it is.")
}

/// "12 s ago, in the 512 px preview".
fn when(f: &FailureInfo) -> String {
    format!(
        "{} ago, in the {} px preview",
        age(f.since.elapsed()),
        f.res
    )
}

fn age(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..60 => format!("{s} s"),
        s @ 60..3600 => format!("{} min", s / 60),
        s => format!("{} h", s / 3600),
    }
}

/// Gigabytes as the status bar shows them, never 0.0.
fn gigabytes(bytes: u64) -> f64 {
    (bytes as f64 / f64::from(1u32 << 30)).max(0.1)
}

/// The label and kind of an input port.
fn input_label(spec: &NodeSpec, port: &str) -> Option<(&'static str, PortKind)> {
    spec.input(port)
        .map(|i| (i.label, i.kind))
        .or_else(|| Some(("Mask", spec.framework_input(port)?)))
}

/// The kinds of output that fit an input without a conversion.
fn accepted_kinds(kind: PortKind) -> String {
    match kind {
        PortKind::Scalar => "Height, Mask or Scalar".into(),
        k => kind_word(k).into(),
    }
}

/// The label of a setting: a parameter of the node, of an item of its lists and tables, or of
/// the groups every node can have.
fn setting_label(spec: &NodeSpec, id: &str) -> Option<&'static str> {
    fn find(specs: &[ParamSpec], id: &str) -> Option<&'static str> {
        specs.iter().find(|p| p.id == id).map(|p| p.label)
    }
    if id == framework::FX_STRENGTH {
        return Some("Mask strength");
    }
    find(spec.params, id)
        .or_else(|| find(&adjust::PARAMS, id))
        .or_else(|| {
            spec.params.iter().find_map(|p| match p.kind {
                ParamKind::LayerList { item, .. } => find(item, id),
                ParamKind::Table { columns, .. } => find(columns, id),
                _ => None,
            })
        })
}

/// A message as a sentence: capital first letter, full stop.
pub fn sentence(t: &str) -> String {
    let mut c = t.trim().chars();
    let mut s = match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => return String::new(),
    };
    if !s.ends_with(['.', '!', '?']) {
        s.push('.');
    }
    s
}

fn trim_stop(t: &str) -> String {
    t.trim().trim_end_matches('.').to_string()
}

/// `msg` without the name of the node type in front ("Import: cannot open ...").
fn without_name(msg: &str, spec: Option<&NodeSpec>) -> String {
    let short_id = |s: &NodeSpec| s.type_id.rsplit('.').next().unwrap_or("").to_string();
    match (msg.split_once(": "), spec) {
        (Some((head, rest)), Some(s))
            if head.eq_ignore_ascii_case(s.label) || head.eq_ignore_ascii_case(&short_id(s)) =>
        {
            rest.to_string()
        }
        _ => msg.to_string(),
    }
}

/// Names of Rust types that a `{:?}` in a message can print with round brackets.
const TUPLE_TYPES: [&str; 5] = ["NodeId", "ResourceId", "Some", "DVec2", "Vec2"];

/// `msg` without the text that Rust makes for developers: a node id becomes the node's name, a
/// printed structure becomes "...", and the number of a system error goes. Text in backticks
/// (file names) stays as it is.
pub fn plain(g: &GraphDoc, reg: &Registry, msg: &str) -> String {
    let mut out = String::with_capacity(msg.len());
    let mut rest = msg;
    let mut quoted = false;
    while let Some(c) = rest.chars().next() {
        if c == '`' {
            quoted = !quoted;
        }
        let word_start = !out.ends_with(|p: char| p.is_alphanumeric() || p == '_');
        if !quoted
            && let Some(after) = rest.strip_prefix(" (os error ")
            && let Some(end) = after.find(')')
        {
            rest = &after[end + 1..];
        } else if !quoted
            && word_start
            && c.is_ascii_uppercase()
            && let Some((name, body, after)) = printed_structure(rest)
        {
            let node = (name == "NodeId").then(|| body.parse().ok()).flatten();
            match node {
                Some(id) => out += &node_name(g, reg, NodeId(id)),
                None => out += "...",
            }
            rest = after;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// `Name { ... }` or `Name(...)` at the start of `t`: the name, the inside and the text after it.
fn printed_structure(t: &str) -> Option<(&str, &str, &str)> {
    let end = t.find(|c: char| !c.is_ascii_alphanumeric())?;
    let (name, tail) = t.split_at(end);
    let (open, close, inner) = if let Some(inner) = tail.strip_prefix(" { ") {
        ('{', '}', inner)
    } else if TUPLE_TYPES.contains(&name) {
        ('(', ')', tail.strip_prefix('(')?)
    } else {
        return None;
    };
    let mut depth = 1;
    for (i, c) in inner.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some((name, inner[..i].trim(), &inner[i + 1..]));
            }
        }
    }
    None
}

/// "2026-12-27 10:11:12 UTC".
pub fn utc(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (mut day, clock) = (secs / 86_400, secs % 86_400);
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let mut year = 1970;
    while day >= 365 + u64::from(leap(year)) {
        day -= 365 + u64::from(leap(year));
        year += 1;
    }
    let feb = 28 + u64::from(leap(year));
    let mut month = 1;
    for len in [31, feb, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if day < len {
            break;
        }
        day -= len;
        month += 1;
    }
    format!(
        "{year:04}-{month:02}-{:02} {:02}:{:02}:{:02} UTC",
        day + 1,
        clock / 3600,
        clock / 60 % 60,
        clock % 60
    )
}

#[cfg(test)]
mod tests;
