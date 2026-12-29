//! Suggestions for a node in the graph: where its ports can connect, and which node usually comes
//! next. The graph panel shows them under the selected card, in the card menu and as ghost wires.
//!
//! The order of the sources and targets is the one of the module above ([`super::rank`], then the
//! number of wires, the distance and the node id). A suggestion is advice, so it is stricter than
//! a wire that the user pulls:
//!
//! - only the ranks down to [`Match::Primary`]: that the kinds fit is no reason for a wire;
//! - an input that has a wire is never offered, except one that takes many wires;
//! - no loop, and no output that already feeds an input of the same kind on that node;
//! - a control ([`is_control`]) and the framework mask only for a pair of the chains table;
//! - a height that is no ground, such as the depth of the debris, does not go to a height input
//!   only because that input is required;
//! - the Output node is the end of a chain, so nothing is taken from it.

use super::*;
use crate::guide::chains::Next;

/// At most this many entries in one group, and for one port.
pub const MAX_SUGGESTIONS: usize = 3;

/// What a suggestion does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Make a wire between two nodes that are in the graph. The input is free, or takes many
    /// wires (then the caller picks the slot).
    Connect { from: PortRef, to: PortRef },
    /// Add a node after `from`, with a wire from it to input `to_port` of the new node.
    AddAfter {
        from: PortRef,
        type_id: &'static str,
        to_port: &'static str,
    },
    /// Add a node before `to`, with a wire from output `from_port` of the new node.
    AddBefore {
        type_id: &'static str,
        from_port: &'static str,
        to: PortRef,
    },
    /// Open the Build tab. This starts no build.
    OpenBuild,
}

/// One suggestion, with its texts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub step: Step,
    /// The kind of group it belongs to; it gives the first words of [`Suggestion::name`].
    pub kind: GroupKind,
    /// The short text of a chip or a menu entry: "Hydraulic Erosion, Height" for a port in the
    /// graph, "Hydraulic Erosion" for a new node.
    pub text: String,
    /// The sentence of the chains table that says why, when the pair is in it.
    pub why: Option<String>,
}

/// What a group of suggestions is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroupKind {
    ConnectFrom,
    AddNext,
    ConnectTo,
    OpenBuild,
}

/// The suggestions below one caption, 1 to [`MAX_SUGGESTIONS`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub kind: GroupKind,
    pub entries: Vec<Suggestion>,
}

impl GroupKind {
    /// The caption before the entries, and the first words of their accessible names.
    pub fn caption(self) -> Option<&'static str> {
        match self {
            GroupKind::ConnectFrom => Some("Connect from:"),
            GroupKind::AddNext => Some("Add next:"),
            GroupKind::ConnectTo => Some("Connect to:"),
            GroupKind::OpenBuild => None,
        }
    }
}

impl Suggestion {
    /// The accessible name: "Connect to: Hydraulic Erosion, Height", "Add next: Blur".
    pub fn name(&self) -> String {
        match self.kind.caption() {
            Some(c) => format!("{c} {}", self.text),
            None => self.text.clone(),
        }
    }

    /// A text that is the same for the same step in each revision of the graph, for widget ids
    /// and probes: "3:out:height>5:in:height"; a new node has "+type" in place of its id.
    pub fn key(&self) -> String {
        match &self.step {
            Step::Connect { from, to } => format!(
                "{}:out:{}>{}:in:{}",
                from.node.0, from.port, to.node.0, to.port
            ),
            Step::AddAfter {
                from,
                type_id,
                to_port,
            } => format!("{}:out:{}>+{type_id}:in:{to_port}", from.node.0, from.port),
            Step::AddBefore {
                type_id,
                from_port,
                to,
            } => format!("+{type_id}:out:{from_port}>{}:in:{}", to.node.0, to.port),
            Step::OpenBuild => "build".into(),
        }
    }

    /// The two ports of a [`Step::Connect`], for a ghost wire.
    pub fn wire(&self) -> Option<(&PortRef, &PortRef)> {
        match &self.step {
            Step::Connect { from, to } => Some((from, to)),
            _ => None,
        }
    }
}

/// True for a height that is not the ground: an output with a name of its own (Debris, Water
/// depth, Bedrock).
fn is_side_height(out: &OutputSpec) -> bool {
    out.kind == PortKind::Height && !same_label(out.label, "Height")
}

/// True for an input that takes only a pair of the chains table.
fn needs_entry(spec: &NodeSpec, input: &InputSpec) -> bool {
    input.id == FX_MASK || (is_control(spec, input) && !hands_on(spec))
}

/// True when a pair with this rank is a good suggestion (see the module text).
fn is_advice(rank: Match, out: &OutputSpec, to: &NodeSpec, input: &InputSpec) -> bool {
    let depth_as_ground =
        rank > Match::Label && input.kind == PortKind::Height && is_side_height(out);
    rank == Match::Chain || (rank <= Match::Primary && !needs_entry(to, input) && !depth_as_ground)
}

/// One entry of each list in turn, then the second ones and so on, so that an input with many
/// sources does not hide the other inputs. An entry with a `key` that is `taken` is left out:
/// two chips with the same text would not say what the difference is.
fn in_turn(lists: Vec<Vec<Suggestion>>, taken: &mut BTreeSet<String>) -> Vec<Suggestion> {
    let mut lists: Vec<_> = lists.into_iter().map(Vec::into_iter).collect();
    let mut out = Vec::new();
    loop {
        let before = out.len();
        for list in &mut lists {
            out.extend(list.find(|s| taken.insert(source_key(s))));
        }
        if out.len() == before {
            return out;
        }
    }
}

/// The source end of a "Connect from:" suggestion: the output, or the type of a new node.
fn source_key(s: &Suggestion) -> String {
    match &s.step {
        Step::AddBefore { type_id, .. } => format!("+{type_id}"),
        _ => s.key().split('>').next().unwrap_or_default().to_string(),
    }
}

impl Wiring<'_> {
    /// The groups of suggestions for `node`, in the order on the screen; empty groups are left
    /// out.
    ///
    /// 1. "Connect from:" when a required input has no wire: outputs in the graph, or node types
    ///    of the chains table when the graph has none. The optional inputs come after them.
    /// 2. "Add next:" for the first free output that has a next step (with Output while the graph
    ///    has none), or "Open Build tab" for an
    ///    Output with a wire.
    /// 3. "Connect to:" for the free outputs.
    /// 4. "Connect from:" for the optional inputs, when group 1 is not there.
    ///
    /// While a `lesson` runs there is only "Add next:", for the first output and only from the
    /// table: the lesson says what to connect, and its text knows these chips.
    pub fn suggestions(&self, node: NodeId, lesson: bool) -> Vec<Group> {
        let Some(spec) = self.spec(node) else {
            return Vec::new();
        };
        let group = |kind, mut entries: Vec<Suggestion>| {
            entries.truncate(MAX_SUGGESTIONS);
            (!entries.is_empty()).then_some(Group { kind, entries })
        };
        if lesson {
            let next = self.next_nodes_in_lesson(node, spec);
            return group(GroupKind::AddNext, next).into_iter().collect();
        }
        let reach = self.reach(node, &[]);
        let next = if spec.type_id == OUTPUT_TYPE {
            group(GroupKind::OpenBuild, self.open_build(node))
        } else {
            let next = self.with_output(node, spec, self.next_nodes(node, spec));
            group(GroupKind::AddNext, next)
        };
        let to = group(GroupKind::ConnectTo, self.all_targets(node, spec, &reach));
        let (from, required) = self.all_sources(node, spec, &reach);
        let from = group(GroupKind::ConnectFrom, from);
        let groups = if required {
            [from, next, to]
        } else {
            [next, to, from]
        };
        groups.into_iter().flatten().collect()
    }

    /// The free inputs in the graph that output `from` can go to, best first, at most
    /// [`MAX_SUGGESTIONS`]. The output can have a wire already.
    pub fn connect_to(&self, from: &PortRef) -> Vec<Suggestion> {
        let Some(spec) = self.spec(from.node) else {
            return Vec::new();
        };
        let Some(out) = spec.output(&from.port) else {
            return Vec::new();
        };
        let mut found = self.targets(from.node, spec, out, &self.reach(from.node, &[]));
        found.truncate(MAX_SUGGESTIONS);
        found.into_iter().map(|t| t.suggestion).collect()
    }

    /// The outputs in the graph that can go to input `to`, best first, at most
    /// [`MAX_SUGGESTIONS`]. Empty for an input that has its one wire.
    pub fn connect_from(&self, to: &PortRef) -> Vec<Suggestion> {
        let input = self
            .spec(to.node)
            .and_then(|s| all_inputs(s).find(|i| i.id == to.port));
        let Some(input) = input else {
            return Vec::new();
        };
        let mut found = self.sources(to.node, input, &self.reach(to.node, &[]));
        found.truncate(MAX_SUGGESTIONS);
        found
    }

    /// "Connect from:" for these inputs of `node` only: the choice of the user when two nodes are
    /// equally good ([`MissingPlan::unclear`]).
    pub fn choices(&self, node: NodeId, inputs: &[&str]) -> Option<Group> {
        let of = |port: &&str| {
            let to = PortRef::new(node, port);
            let good = self.connect_from(&to);
            match good.is_empty() {
                // an optional input that the node needs anyway, such as Color of an Output
                true => self.same_kind(&to),
                false => good,
            }
        };
        let mut entries = in_turn(inputs.iter().map(of).collect(), &mut BTreeSet::new());
        entries.truncate(MAX_SUGGESTIONS);
        (!entries.is_empty()).then_some(Group {
            kind: GroupKind::ConnectFrom,
            entries,
        })
    }

    /// The outputs with exactly the kind of input `to`, one of each node.
    fn same_kind(&self, to: &PortRef) -> Vec<Suggestion> {
        let input = self.spec(to.node).and_then(|s| s.input(&to.port));
        let Some(input) = input else {
            return Vec::new();
        };
        let mut nodes = BTreeSet::new();
        let list = self.sources_for(to, &[]).into_iter();
        list.filter_map(|s| {
            let from = self.spec(s.from.node)?;
            let out = from.output(&s.from.port)?;
            let good = from.type_id != OUTPUT_TYPE && out.kind == input.kind;
            (good && nodes.insert(s.from.node)).then(|| Suggestion {
                text: format!("{}, {}", self.title(s.from.node), out.label),
                why: None,
                kind: GroupKind::ConnectFrom,
                step: Step::Connect {
                    from: s.from.clone(),
                    to: to.clone(),
                },
            })
        })
        .take(MAX_SUGGESTIONS)
        .collect()
    }

    /// The name on the card: the user's name for the node, else the one of its type.
    fn title(&self, id: NodeId) -> &str {
        let node = self.graph.nodes.get(&id);
        node.and_then(|n| n.label.as_deref())
            .or_else(|| self.spec(id).map(|s| s.label))
            .unwrap_or_default()
    }

    /// The sentence of the chains table for a pair of ports.
    fn why(&self, from: (&NodeSpec, &str), to: (&NodeSpec, &str)) -> Option<String> {
        let mut links = self.chains.from(from.0.type_id, from.1);
        links
            .find(|c| c.to.type_id == to.0.type_id && c.to.port == to.1)
            .map(|c| c.why.clone())
    }

    fn is_free(&self, node: NodeId, input: &InputSpec) -> bool {
        input.variadic || !has_wire(self.graph, node, input.id)
    }

    /// The nodes with an input of `kind` that output `from` feeds. The same data for a second
    /// input of the same kind does nothing (A and B of Mask Blend).
    fn fed_by(&self, from: &PortRef, kind: PortKind) -> BTreeSet<NodeId> {
        let edges = self.graph.edges.iter().filter(|e| &e.from == from);
        edges
            .filter(|e| {
                self.spec(e.to.node).is_some_and(|s| {
                    all_inputs(s).any(|i| i.id == e.to.port.as_str() && i.kind == kind)
                })
            })
            .map(|e| e.to.node)
            .collect()
    }

    /// The good sources in the graph for one input, best first, one output of each node.
    fn sources(&self, node: NodeId, input: &InputSpec, reach: &Reach) -> Vec<Suggestion> {
        let Some(spec) = self.spec(node).filter(|_| self.is_free(node, input)) else {
            return Vec::new();
        };
        // most inputs of an erosion node are controls that nothing in the table goes to
        if needs_entry(spec, input) && self.chains.to(spec.type_id, input.id).next().is_none() {
            return Vec::new();
        }
        let to = PortRef::new(node, input.id);
        let mut nodes = BTreeSet::new();
        let mut found = Vec::new();
        for s in self.sources_within(&to, reach, Match::Primary) {
            let Some(from) = self.spec(s.from.node) else {
                continue;
            };
            let Some(out) = from.output(&s.from.port) else {
                continue;
            };
            if from.type_id == OUTPUT_TYPE
                || !is_advice(s.rank, out, spec, input)
                || self.fed_by(&s.from, input.kind).contains(&node)
                || !nodes.insert(s.from.node)
            {
                continue;
            }
            found.push(Suggestion {
                text: format!("{}, {}", self.title(s.from.node), out.label),
                why: self.why((from, out.id), (spec, input.id)),
                kind: GroupKind::ConnectFrom,
                step: Step::Connect {
                    from: s.from,
                    to: to.clone(),
                },
            });
        }
        found
    }

    /// The installed node types of the chains table that can go to `input` of `node`.
    fn source_types(&self, node: NodeId, spec: &NodeSpec, input: &InputSpec) -> Vec<Suggestion> {
        let links = self.chains.to(spec.type_id, input.id);
        links
            .filter_map(|c| {
                let from = self.registry.spec(&c.from.type_id)?;
                let out = from.output(&c.from.port)?;
                fits(out.kind, input.kind).then(|| Suggestion {
                    text: from.label.to_string(),
                    why: Some(c.why.clone()),
                    kind: GroupKind::ConnectFrom,
                    step: Step::AddBefore {
                        type_id: from.type_id,
                        from_port: out.id,
                        to: PortRef::new(node, input.id),
                    },
                })
            })
            .collect()
    }

    /// "Connect from:" for all free inputs of `node`, the required ones first, and whether there
    /// is one for a required input.
    fn all_sources(&self, node: NodeId, spec: &NodeSpec, reach: &Reach) -> (Vec<Suggestion>, bool) {
        let (mut required, mut other) = (Vec::new(), Vec::new());
        for input in all_inputs(spec).filter(|i| self.is_free(node, i)) {
            let mut list = self.sources(node, input, reach);
            if !input.required {
                other.push(list);
                continue;
            }
            if list.is_empty() {
                list = self.source_types(node, spec, input);
            }
            required.push(list);
        }
        let mut taken = BTreeSet::new();
        let mut from = in_turn(required, &mut taken);
        from.truncate(MAX_SUGGESTIONS);
        // what is in the graph goes before a node that the click adds
        from.sort_by_key(|s| s.wire().is_none());
        let any = !from.is_empty();
        from.extend(in_turn(other, &mut taken));
        (from, any)
    }

    /// The good targets of one output, best first, one input of each node.
    fn targets(
        &self,
        node: NodeId,
        spec: &NodeSpec,
        out: &OutputSpec,
        reach: &Reach,
    ) -> Vec<Target> {
        if spec.type_id == OUTPUT_TYPE || hands_on_nothing(self.graph, spec, node, out.id) {
            return Vec::new();
        }
        let from = PortRef::new(node, out.id);
        let at = self.graph.nodes[&node].pos;
        // the good inputs of each type once: a large graph has many nodes of few types
        let mut inputs: BTreeMap<&str, Vec<(Match, &'static InputSpec)>> = BTreeMap::new();
        let mut fed: BTreeMap<PortKind, BTreeSet<NodeId>> = BTreeMap::new();
        let mut found = Vec::new();
        for (&id, n) in &self.graph.nodes {
            // `up` has the node itself too
            let Some(to) = self.spec(id).filter(|_| !reach.up.contains_key(&id)) else {
                continue;
            };
            let good = inputs.entry(to.type_id).or_insert_with(|| {
                let mut v: Vec<_> = all_inputs(to)
                    .filter_map(|i| Some((rank(self.chains, spec, out, to, i)?, i)))
                    .filter(|(r, i)| is_advice(*r, out, to, i))
                    .collect();
                v.sort_by_key(|(r, _)| *r);
                v
            });
            let best = good.iter().find(|(_, i)| {
                let fed = fed
                    .entry(i.kind)
                    .or_insert_with(|| self.fed_by(&from, i.kind));
                !fed.contains(&id) && self.is_free(id, i)
            });
            let Some((rank, input)) = best else {
                continue;
            };
            found.push(Target {
                rank: *rank,
                wires: *reach.any.get(&id).unwrap_or(&usize::MAX),
                distance: (n.pos[0] - at[0]).hypot(n.pos[1] - at[1]),
                node: id,
                suggestion: Suggestion {
                    text: format!("{}, {}", self.title(id), input.label),
                    why: self.why((spec, out.id), (to, input.id)),
                    kind: GroupKind::ConnectTo,
                    step: Step::Connect {
                        from: from.clone(),
                        to: PortRef::new(id, input.id),
                    },
                },
            });
        }
        found.sort_by(|a, b| {
            (a.rank, a.wires)
                .cmp(&(b.rank, b.wires))
                .then(a.distance.total_cmp(&b.distance))
                .then(a.node.cmp(&b.node))
        });
        found
    }

    /// "Connect to:" for all outputs of `node` without a wire: by rank, then the main output
    /// first. Each input is there once, for the best output.
    fn all_targets(&self, node: NodeId, spec: &NodeSpec, reach: &Reach) -> Vec<Suggestion> {
        let main = main_output(spec).map(|o| o.id);
        let mut outs: Vec<&OutputSpec> = self.free_outputs(node, spec).collect();
        outs.sort_by_key(|o| main != Some(o.id));
        let mut found: Vec<Target> = outs
            .into_iter()
            .flat_map(|o| self.targets(node, spec, o, reach))
            .collect();
        // stable: equal ranks stay in the order of the outputs
        found.sort_by_key(|t| t.rank);
        let mut seen = BTreeSet::new();
        found
            .into_iter()
            .map(|t| t.suggestion)
            .filter(|s| s.wire().is_some_and(|(_, to)| seen.insert(to.clone())))
            .collect()
    }

    fn free_outputs(
        &self,
        node: NodeId,
        spec: &NodeSpec,
    ) -> impl Iterator<Item = &'static OutputSpec> {
        let edges = self.graph.edges.iter().filter(|e| e.from.node == node);
        let wired: Vec<&str> = edges.map(|e| e.from.port.as_str()).collect();
        spec.outputs.iter().filter(move |o| !wired.contains(&o.id))
    }

    /// The next nodes for the first free output that has some.
    fn next_nodes(&self, node: NodeId, spec: &NodeSpec) -> Vec<Suggestion> {
        // a node that hands its inputs on has data only behind a wired input; before the first
        // wire its first output stands for all
        let has_input = spec.inputs.iter().any(|i| has_wire(self.graph, node, i.id));
        let first = spec.outputs.first().map(|o| o.id);
        self.free_outputs(node, spec)
            .filter(|o| match hands_on(spec) {
                true if has_input => has_wire(self.graph, node, o.id),
                true => Some(o.id) == first,
                false => true,
            })
            .map(|out| {
                let next = self.chains.next(spec.type_id, out.id, out.kind);
                next.into_iter()
                    .filter_map(|n| self.next_node(node, out, n))
                    .collect()
            })
            .map(once_for_each_type)
            .find(|v| !v.is_empty())
            .unwrap_or_default()
    }

    /// `next` with Output as the last of the entries that show, while the graph has no Output: a
    /// terrain without one gives no file. It is not there for a node with nothing to write.
    fn with_output(
        &self,
        node: NodeId,
        spec: &NodeSpec,
        mut next: Vec<Suggestion>,
    ) -> Vec<Suggestion> {
        let is_output = |s: &Suggestion| matches!(&s.step, Step::AddAfter { type_id, .. } if *type_id == OUTPUT_TYPE);
        let mut nodes = self.graph.nodes.values();
        if nodes.any(|n| n.type_id == OUTPUT_TYPE)
            || next.iter().take(MAX_SUGGESTIONS).any(is_output)
        {
            return next;
        }
        let Some(output) = self.registry.spec(OUTPUT_TYPE) else {
            return next;
        };
        // after the same output as the other entries
        let from = next.first().and_then(|s| match &s.step {
            Step::AddAfter { from, .. } => Some(from.port.clone()),
            _ => None,
        });
        let mut outs = self.free_outputs(node, spec);
        let write = outs.find_map(|out| {
            let same = from.as_ref().is_none_or(|p| p == out.id) && !is_side_height(out);
            let mut inputs = output.inputs.iter().filter(|i| !i.variadic);
            let input = inputs.find(|i| same && i.kind == out.kind)?;
            Some((out, input))
        });
        let Some((out, input)) = write else {
            return next;
        };
        next.retain(|s| !is_output(s));
        next.truncate(MAX_SUGGESTIONS - 1);
        next.push(Suggestion {
            text: output.label.to_string(),
            why: self.why((spec, out.id), (output, input.id)),
            kind: GroupKind::AddNext,
            step: Step::AddAfter {
                from: PortRef::new(node, out.id),
                type_id: output.type_id,
                to_port: input.id,
            },
        });
        next
    }

    /// The next nodes as the lessons know them: the first output, and only from the table.
    fn next_nodes_in_lesson(&self, node: NodeId, spec: &NodeSpec) -> Vec<Suggestion> {
        let first = spec.outputs.first().map(|o| o.id);
        let Some(out) = self.free_outputs(node, spec).find(|o| Some(o.id) == first) else {
            return Vec::new();
        };
        let next = self.chains.next(spec.type_id, out.id, out.kind);
        once_for_each_type(
            next.into_iter()
                .filter(|n| n.why.is_some())
                .filter_map(|n| self.next_node(node, out, n))
                .collect(),
        )
    }

    fn next_node(&self, node: NodeId, out: &OutputSpec, next: Next<'_>) -> Option<Suggestion> {
        let to = self.registry.spec(&next.to.type_id)?;
        let input = all_inputs(to).find(|i| i.id == next.to.port)?;
        // a default is for the kind only: the depth of the debris is no ground to erode
        let depth_as_ground =
            next.why.is_none() && input.kind == PortKind::Height && is_side_height(out);
        (fits(out.kind, input.kind) && !depth_as_ground).then(|| Suggestion {
            text: to.label.to_string(),
            why: next.why.map(str::to_string),
            kind: GroupKind::AddNext,
            step: Step::AddAfter {
                from: PortRef::new(node, out.id),
                type_id: to.type_id,
                to_port: input.id,
            },
        })
    }

    /// The next step of an Output that has something to write.
    fn open_build(&self, node: NodeId) -> Vec<Suggestion> {
        if !self.graph.edges.iter().any(|e| e.to.node == node) {
            return Vec::new();
        }
        vec![Suggestion {
            text: "Open Build tab".into(),
            why: None,
            kind: GroupKind::OpenBuild,
            step: Step::OpenBuild,
        }]
    }
}

/// A target of an output, with what orders it.
struct Target {
    rank: Match,
    wires: usize,
    distance: f32,
    node: NodeId,
    suggestion: Suggestion,
}

/// The first entry of each node type.
fn once_for_each_type(list: Vec<Suggestion>) -> Vec<Suggestion> {
    let mut seen = BTreeSet::new();
    list.into_iter()
        .filter(|s| match &s.step {
            Step::AddAfter { type_id, .. } => seen.insert(*type_id),
            _ => true,
        })
        .collect()
}

#[cfg(test)]
mod tests;
