//! Where a held wire fits: what a drop would do, for every port of the graph at once.
//!
//! The answer for a port is the one of [`move_plan`](super::move_plan), because both come from
//! [`decide`]. A plan for each port would walk and copy the graph each time; here the walks are
//! made once, so the map of a large graph is ready in the frame in which the drag starts.

use std::collections::{BTreeMap, BTreeSet};

use terrane_core::graph::{Edge, GraphDoc, NodeId, PortRef};
use terrane_core::registry::Registry;

use super::super::Links;
use super::{Bases, Choice, Lines, Link, Step, all_inputs, decide, rule_of};

/// What a drop of the held wire on a port does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fit {
    /// The port takes the wire, and no other wire is lost: the input is free, it takes many
    /// wires, or its two sources come together.
    Fits,
    /// The port takes the wire through a Convert node.
    Converts,
    /// The port takes the wire in the place of the one that it has.
    Replaces,
    /// The port does not take the wire: another kind, a loop, or the same wire again.
    No,
}

/// The ports that take the held wire. A port that is not here does not ([`Fit::No`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fits {
    ports: BTreeMap<NodeId, Vec<(&'static str, Fit)>>,
}

impl Fits {
    /// What the port `id` of `node` does with the wire. The side is the one that the wire looks
    /// for: an input for a wire from an output.
    pub fn of(&self, node: NodeId, id: &str) -> Fit {
        let ports = self.ports.get(&node).into_iter().flatten();
        let mut found = ports.filter(|(p, _)| *p == id);
        found.next().map_or(Fit::No, |(_, f)| *f)
    }

    /// The ports of `node` that take the wire, in the order of its card.
    pub fn of_node(&self, node: NodeId) -> &[(&'static str, Fit)] {
        self.ports.get(&node).map_or(&[], Vec::as_slice)
    }

    /// Every port that takes the wire.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, &'static str, Fit)> {
        let all = self.ports.iter();
        all.flat_map(|(id, ports)| ports.iter().map(|(p, f)| (*id, *p, *f)))
    }
}

/// The end of the held wire that stays where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Anchor<'a> {
    Output(&'a PortRef),
    Input(&'a PortRef),
}

/// Where a wire fits that the user holds at one end: `anchor` is the other end, an output with
/// `from_output`, else an input. `moved` is the wire when the user picked up a present one: its
/// old input takes it back. An input in `wanted` is one that a lesson waits for: a drop there
/// replaces, as the lesson says, so it counts as [`Fit::Fits`].
pub fn port_fits(
    g: &GraphDoc,
    reg: &Registry,
    anchor: &PortRef,
    from_output: bool,
    moved: Option<&Edge>,
    wanted: impl Fn(&PortRef) -> bool,
) -> Fits {
    let anchor = if from_output {
        Anchor::Output(anchor)
    } else {
        Anchor::Input(anchor)
    };
    let bases = match moved.map(|m| Bases::new(g, reg, m)) {
        None => None,
        Some(Ok(b)) => Some(b),
        // the wire is gone already
        Some(Err(_)) => return Fits::default(),
    };
    let look = |g| Look::new(g, reg, anchor);
    let bare = look(bases.as_ref().map_or(g, |b| &b.bare.1));
    let cleaned = bases.as_ref().and_then(|b| b.cleaned.as_ref());
    let cleaned = cleaned.map(|(_, g)| look(g));

    let mut out = Fits::default();
    for (id, n) in &g.nodes {
        let Some(spec) = reg.spec(&n.type_id) else {
            continue;
        };
        let ids: Vec<&'static str> = match anchor {
            Anchor::Output(_) => all_inputs(spec).map(|i| i.id).collect(),
            Anchor::Input(_) => spec.outputs.iter().map(|o| o.id).collect(),
        };
        let fit = |port: &'static str| {
            let port = PortRef::new(*id, port);
            let (from, to) = match anchor {
                Anchor::Output(from) => (from, &port),
                Anchor::Input(to) => (&port, to),
            };
            if moved.is_some_and(|m| &m.to == to) {
                return Fit::Fits;
            }
            let clean = bases.as_ref().and_then(|b| b.cleaned_for(from, to));
            let look = cleaned.as_ref().filter(|_| clean.is_some());
            match look.unwrap_or(&bare).fit(from, to) {
                Fit::Replaces if wanted(to) => Fit::Fits,
                f => f,
            }
        };
        let ports: Vec<_> = ids
            .into_iter()
            .map(|p| (p, fit(p)))
            .filter(|(_, f)| *f != Fit::No)
            .collect();
        if !ports.is_empty() {
            out.ports.insert(*id, ports);
        }
    }
    out
}

/// One graph, with the walks that every port needs.
struct Look<'a> {
    lines: Lines<'a>,
    /// A wire to (or from) one of these nodes makes a loop.
    loops: BTreeSet<NodeId>,
    from_output: bool,
}

impl<'a> Look<'a> {
    fn new(g: &'a GraphDoc, reg: &'a Registry, anchor: Anchor<'_>) -> Self {
        let links = Links::of(g);
        let (loops, from_output) = match anchor {
            Anchor::Output(p) => (links.all_before(p.node), true),
            Anchor::Input(p) => (links.all_after(p.node), false),
        };
        Self {
            lines: Lines::new(g, reg),
            loops,
            from_output,
        }
    }

    fn fit(&self, from: &PortRef, to: &PortRef) -> Fit {
        let reg = self.lines.reg;
        let other = if self.from_output { to.node } else { from.node };
        if self.loops.contains(&other) {
            return Fit::No;
        }
        let input = self.lines.type_id(to.node).and_then(|t| reg.spec(t));
        let input = input.and_then(|s| rule_of(s, &to.port));
        let (Some((input, rule)), Some(kind)) = (input, self.lines.kind(from)) else {
            return Fit::No;
        };
        let step = decide(&self.lines, from, kind, to, input, rule, Choice::Auto);
        let into = match step {
            Err(_) => return Fit::No,
            Ok(Step::Replace { .. } | Step::TakePlace { .. }) => return Fit::Replaces,
            Ok(Step::Free) => input.kind,
            Ok(Step::Combine { how, .. }) => how.kind(),
        };
        match self.lines.link(kind, into) {
            Link::Convert(_) => Fit::Converts,
            Link::Direct | Link::Implicit => Fit::Fits,
            Link::Impossible => Fit::No,
        }
    }
}
