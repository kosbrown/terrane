//! The "No Output" mark: a hint on each node that the build does not use, because no wire path
//! leads from it to an Output node.
//!
//! [`unused`] finds the nodes, [`NoOutput`] keeps the result while the graph stays the same and
//! waits a moment before it shows a new mark, so a graph that the user is working on stays quiet.
//! It is a hint: it is not in the Issues list and nothing stops for it.

use std::collections::{BTreeMap, BTreeSet};

use egui::{Align2, FontId, Painter, Pos2, Rect, Shape, Stroke, pos2};
use terrane_core::graph::{Edge, GraphDoc, NodeId, links};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::{self, Weight};
use terrane_ui_kit::tokens::{Tokens, metrics};

/// The small label on the dashed line.
pub const LABEL: &str = "No Output";
/// Its help text, in the tooltip of the card.
pub const HELP: &str = "This node does not reach an Output. The build does not use it.";
/// A new mark waits this long, seconds.
pub const WAIT: f64 = 5.0;
/// Space between the card and the dashed line: the ring of a selected card is inside it.
const GAP: f32 = 4.0;

/// Whether the build writes files from this node.
fn is_output(spec: Option<&NodeSpec>) -> bool {
    spec.is_some_and(|s| s.has_tag("output"))
}

/// Whether the node is an end by itself: an action of it writes files (Map Sheet, Camera View),
/// it has no output port, or its type is not known here.
fn is_end(spec: Option<&NodeSpec>) -> bool {
    spec.is_none_or(|s| s.outputs.is_empty() || s.actions.iter().any(|a| a.needs.out_dir))
}

/// The nodes from which no data gets to an Output or to another end. Empty when the graph has no
/// Output that the build uses. Hidden links count as wires. A muted node gives its main input on
/// as its main output and nothing else, so only that way leads through it; it has no mark itself.
pub fn unused(g: &GraphDoc, reg: &Registry) -> BTreeSet<NodeId> {
    let spec = |id: NodeId| g.nodes.get(&id).and_then(|n| reg.spec(&n.type_id));
    let muted = |id: NodeId| g.nodes.get(&id).is_some_and(|n| n.bypass);
    if !g.nodes.keys().any(|id| is_output(spec(*id)) && !muted(*id)) {
        return BTreeSet::new();
    }
    let hidden = links::hidden_edges(g);
    let linked: BTreeSet<NodeId> = hidden.iter().map(|e| e.to.node).collect();
    // a hidden link replaces a drawn wire into its Receive node
    let replaced = |e: &&Edge| linked.contains(&e.to.node) && links::is_wire_into_receive(g, e);
    let mut into: BTreeMap<NodeId, Vec<&Edge>> = BTreeMap::new();
    for e in g.edges.iter().filter(|e| !replaced(e)).chain(&hidden) {
        into.entry(e.to.node).or_default().push(e);
    }
    let end = |id: &NodeId| !muted(*id) && (is_output(spec(*id)) || is_end(spec(*id)));
    let mut used: BTreeSet<NodeId> = g.nodes.keys().copied().filter(end).collect();
    let mut open: Vec<NodeId> = used.iter().copied().collect();
    while let Some(id) = open.pop() {
        // evaluation goes past a Send, a Receive and a Wire Point, muted or not
        let passes = g.nodes.get(&id).is_some_and(links::is_skipped);
        let only = match spec(id).and_then(|s| s.primary) {
            Some((input, _)) if muted(id) && !passes => Some(input),
            _ => None,
        };
        for e in into.get(&id).into_iter().flatten() {
            let from = e.from.node;
            if only.is_some_and(|i| i != e.to.port) || !g.nodes.contains_key(&from) {
                continue;
            }
            let from_passes = g.nodes.get(&from).is_some_and(links::is_skipped);
            let main = spec(from).and_then(|s| s.primary).map(|p| p.1);
            // the other outputs of a muted node are empty
            if muted(from) && !from_passes && main != Some(e.from.port.as_str()) {
                continue;
            }
            if used.insert(from) {
                open.push(from);
            }
        }
    }
    let no_mark = |id: &NodeId| used.contains(id) || muted(*id) || is_end(spec(*id));
    g.nodes.keys().copied().filter(|id| !no_mark(id)).collect()
}

/// What the result depends on: the type, mute and channel of each node (the wires are beside it).
type NodeKey = (NodeId, String, bool, Option<String>);

/// The marks of the graph.
#[derive(Default)]
pub struct NoOutput {
    /// The document generation and the revision that the marks are for.
    seen: Option<(u64, u64)>,
    nodes: Vec<NodeKey>,
    edges: Vec<Edge>,
    /// The nodes with a mark and the time when it can show.
    from: BTreeMap<NodeId, f64>,
}

impl NoOutput {
    /// Find the marks again if the graph changed. `document` is its generation: the marks of a
    /// document that was just opened show at once.
    pub fn update(&mut self, g: &GraphDoc, reg: &Registry, document: u64, revision: u64, now: f64) {
        let opened = self.seen.is_none_or(|s| s.0 != document);
        if self.seen.replace((document, revision)) == Some((document, revision)) {
            return;
        }
        // a card that moves and a setting that changes do not matter
        let key = |(id, n): (&NodeId, &terrane_core::graph::NodeDoc)| {
            let channel = links::channel(n).map(str::to_string);
            (*id, n.type_id.clone(), n.bypass, channel)
        };
        let nodes: Vec<NodeKey> = g.nodes.iter().map(key).collect();
        if !opened && self.nodes == nodes && self.edges == g.edges {
            return;
        }
        let changed: BTreeSet<NodeId> = if opened {
            BTreeSet::new()
        } else {
            let (a, b) = (&self.edges, &g.edges);
            let gone = a.iter().filter(|e| !b.contains(e));
            let new = b.iter().filter(|e| !a.contains(e));
            gone.chain(new)
                .flat_map(|e| [e.from.node, e.to.node])
                .collect()
        };
        let mut from = BTreeMap::new();
        for id in unused(g, reg) {
            let at = match self.from.get(&id) {
                _ if opened => now,
                Some(at) if !changed.contains(&id) => *at,
                _ => now + WAIT,
            };
            from.insert(id, at);
        }
        self.from = from;
        self.nodes = nodes;
        self.edges.clone_from(&g.edges);
    }

    /// Whether node `id` shows the mark.
    pub fn shows(&self, id: NodeId, now: f64) -> bool {
        self.from.get(&id).is_some_and(|at| *at <= now)
    }

    /// The nodes that show the mark.
    pub fn shown(&self, now: f64) -> impl Iterator<Item = NodeId> + '_ {
        self.from
            .iter()
            .filter(move |(_, at)| **at <= now)
            .map(|(id, _)| *id)
    }

    /// Seconds until the next mark shows.
    pub fn next(&self, now: f64) -> Option<f64> {
        let left = self.from.values().map(|at| at - now).filter(|d| *d > 0.0);
        left.reduce(f64::min)
    }
}

/// [`GAP`] at zoom `z`: smaller with the card, but still outside the ring of a selected card.
fn gap(z: f32) -> f32 {
    GAP * z.clamp(0.6, 1.0)
}

/// The dashed line around the card `r`. With a text line under the card (`note`) the lower side
/// is on the edge of the card, so that it does not go through the text.
fn outline(r: Rect, z: f32, note: bool) -> Rect {
    let mut line = r.expand(gap(z));
    if note {
        line.max.y = r.bottom();
    }
    line
}

/// The middle of the right end of the label: on the dashed line, clear of the note line of a card
/// that is [`crate::tidy::ROW_GAP`] above.
fn label_at(r: Rect, z: f32) -> Pos2 {
    pos2(r.right() - gap(z), r.top() - gap(z))
}

/// Draw the mark around the card `r` at zoom `z`: a dashed line, and the label on its upper side
/// when the graph shows texts. `note` is for a card with a text line under it. Returns the place
/// of the label.
pub fn paint(
    painter: &Painter,
    t: &Tokens,
    r: Rect,
    z: f32,
    text: bool,
    note: bool,
) -> Option<Rect> {
    let line = outline(r, z, note);
    let corners = [
        line.left_top(),
        line.right_top(),
        line.right_bottom(),
        line.left_bottom(),
        line.left_top(),
    ];
    painter.extend(Shape::dashed_line(
        &corners,
        Stroke::new(1.5, t.warn),
        6.0,
        4.0,
    ));
    text.then(|| {
        let font = FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Medium));
        let g = painter.layout_no_wrap(LABEL.into(), font, t.warn);
        let at = Align2::RIGHT_CENTER.anchor_size(label_at(r, z), g.size());
        // the line stops at the label
        let space = Rect::from_x_y_ranges(
            at.expand(3.0 * z).x_range(),
            (line.top() - 1.0)..=(line.top() + 1.0),
        );
        painter.rect_filled(space, 0.0, t.canvas);
        painter.galley(at.min, g, t.warn);
        at
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::{NodeDoc, PortRef};
    use terrane_core::params::ParamValue;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    fn graph(types: &[&str], wires: &[(u64, &str, u64, &str)]) -> GraphDoc {
        let mut g = GraphDoc::new();
        for t in types {
            g.add_node(NodeDoc::new(t));
        }
        g.edges = wires
            .iter()
            .map(|(a, out, b, input)| Edge {
                from: PortRef::new(NodeId(*a), out),
                to: PortRef::new(NodeId(*b), input),
                slot: 0,
            })
            .collect();
        g
    }

    fn ids(g: &GraphDoc) -> Vec<u64> {
        unused(g, &registry()).into_iter().map(|n| n.0).collect()
    }

    const NOISE: &str = "basic.noise";
    const EROSION: &str = "erosion.hydraulic_erosion";
    const OUTPUT: &str = "basic.output";

    #[test]
    fn a_branch_that_ends_before_an_output_has_marks() {
        let wires = [
            (0, "height", 1, "height"),
            (1, "height", 2, "height"),
            (0, "height", 3, "height"),
            (3, "height", 4, "height"),
        ];
        let mut g = graph(&[NOISE, EROSION, OUTPUT, EROSION, EROSION], &wires);
        assert_eq!(ids(&g), [3, 4]);
        // quiet without an Output, and with a muted one only
        g.nodes.get_mut(&NodeId(2)).unwrap().bypass = true;
        assert_eq!(ids(&g), [0u64; 0]);
        g.remove_node(NodeId(2));
        assert_eq!(ids(&g), [0u64; 0]);
        assert_eq!(ids(&GraphDoc::new()), [0u64; 0]);
    }

    #[test]
    fn the_mark_is_clear_of_note_lines() {
        use crate::{note::LINE_H, tidy::ROW_GAP};
        let upper = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(168.0, 100.0));
        let lower = upper.translate(egui::vec2(0.0, 100.0 + ROW_GAP));
        // the text is in the middle of its line
        let half = metrics::TEXT_CAPTION / 2.0;
        let note = upper.bottom() + LINE_H / 2.0;
        assert!(outline(upper, 1.0, true).bottom() < note - half);
        assert!(label_at(lower, 1.0).y - half >= note + half - 1.0);
        assert_eq!(outline(upper, 1.0, false), upper.expand(GAP));
    }

    #[test]
    fn a_loop_does_not_stop_the_search() {
        let wires = [
            (1, "height", 2, "height"),
            (2, "height", 1, "height"),
            (3, "height", 4, "height"),
            (4, "height", 3, "height"),
            (4, "height", 0, "height"),
        ];
        let g = graph(&[OUTPUT, EROSION, EROSION, EROSION, EROSION], &wires);
        assert_eq!(ids(&g), [1, 2]);
    }

    #[test]
    fn a_hidden_link_is_a_wire() {
        let wires = [(0, "height", 1, "height"), (2, "height", 3, "height")];
        let mut g = graph(
            &[NOISE, links::SEND_TYPE, links::RECEIVE_TYPE, OUTPUT],
            &wires,
        );
        assert_eq!(ids(&g), [0, 1], "no channel yet");
        for n in [1, 2] {
            let p = &mut g.nodes.get_mut(&NodeId(n)).unwrap().params;
            p.set(links::CHANNEL_PARAM, ParamValue::Text("a".into()));
        }
        assert_eq!(ids(&g), [0u64; 0]);
    }

    #[test]
    fn only_the_main_input_goes_through_a_muted_node() {
        let reg = registry();
        // the main input and another height or mask input of a node
        let spec = reg.spec("basic.mask_blend").expect("blend");
        let (main, out) = spec.primary.expect("primary");
        let other = spec.inputs.iter().find(|i| i.id != main).expect("input").id;
        let wires = [
            (0, "height", 2, main),
            (1, "height", 2, other),
            (2, out, 3, "height"),
        ];
        let mut g = graph(&[NOISE, NOISE, "basic.mask_blend", OUTPUT], &wires);
        assert_eq!(ids(&g), [0u64; 0]);
        g.nodes.get_mut(&NodeId(2)).unwrap().bypass = true;
        assert_eq!(ids(&g), [1]);
        // a second output of a muted node is empty
        let wires = [(0, "height", 1, "height"), (1, "flow", 2, "mask")];
        let mut g = graph(&[NOISE, EROSION, OUTPUT], &wires);
        g.nodes.get_mut(&NodeId(1)).unwrap().bypass = true;
        assert_eq!(ids(&g), [0], "the muted node itself has no mark");
    }

    #[test]
    fn nodes_that_write_files_are_ends() {
        let wires = [(0, "height", 1, "height"), (2, "height", 3, "height")];
        let types = [
            NOISE,
            "carto.map_sheet",
            NOISE,
            "render.camera_view",
            OUTPUT,
        ];
        let g = graph(&types, &wires);
        assert_eq!(ids(&g), [0u64; 0]);
        // and a node of an unknown type
        assert_eq!(ids(&graph(&["x.y", OUTPUT, NOISE], &[])), [2]);
    }

    #[test]
    fn a_new_mark_waits_and_an_opened_document_shows_it_at_once() {
        let reg = registry();
        let mut g = graph(&[NOISE, EROSION, OUTPUT], &[(0, "height", 2, "height")]);
        let mut m = NoOutput::default();
        m.update(&g, &reg, 1, 1, 10.0);
        assert!(m.shows(NodeId(1), 10.0));
        // a new node waits; the old mark stays
        let new = g.add_node(NodeDoc::new(NOISE));
        m.update(&g, &reg, 1, 2, 20.0);
        assert!(m.shows(NodeId(1), 20.0) && !m.shows(new, 20.0));
        assert_eq!(m.next(21.0), Some(4.0));
        assert!(m.shows(new, 25.0));
        assert_eq!(m.next(25.0), None);
        // a card that moves does not start the time again
        g.nodes.get_mut(&new).unwrap().pos = [50.0, 0.0];
        m.update(&g, &reg, 1, 3, 26.0);
        assert!(m.shows(new, 26.0));
        // a wire does
        g.edges.push(Edge {
            from: PortRef::new(new, "height"),
            to: PortRef::new(NodeId(1), "height"),
            slot: 0,
        });
        m.update(&g, &reg, 1, 4, 30.0);
        assert_eq!(m.shown(30.0).count(), 0);
        assert_eq!(m.shown(35.0).count(), 2);
        m.update(&g, &reg, 2, 4, 40.0);
        assert_eq!(m.shown(40.0).count(), 2);
    }
}
