//! The suggestions on the canvas: the area under the selected card, the ghost wires, the card
//! menu entries, and the pan that makes room for the area after an add.
//!
//! What is suggested comes from [`terrane_app_core::wiring`]. That walks the whole graph, so
//! [`Suggest`] keeps the result until the graph changes: a frame without a change asks nothing.

use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use egui::{CornerRadius, Rect, Shape, Stroke, StrokeKind, Ui, vec2};
use terrane_app_core::action::Action;
use terrane_app_core::state::AppState;
use terrane_app_core::wiring::{self, Group, GroupKind, Step, Suggestion, Wiring};
use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef, links};
use terrane_core::registry::Registry;
use terrane_ui_kit::tokens::{Tokens, metrics};

use super::combine::{self, CombineInput};
use super::missing::{Missing, MissingKey};
use super::{Gesture, GraphPanel, MIN_CHROME_ZOOM, PORT_HIT};
use crate::card_preview::PreviewModes;
use crate::hints::{self, StartPick};
use crate::model::{self, Geometry, Side};
use crate::ops::{self, Pending};
use crate::route::{self, Route};
use crate::suggest_area::{self, GroupSize, Place};
use crate::{minimap, view};

/// How strong a ghost wire is, against 1 for a wire, and how much wider: its dots must be easy
/// to see beside the dots of the grid.
const GHOST_ALPHA: f32 = 0.7;
const DOTS_W: f32 = metrics::WIRE + 1.5;
/// The width of the ring around a suggested port, and its space around the port.
const RING_W: f32 = 2.0;
const RING_GAP: f32 = 2.0;

/// The width of the solid ghost, where a wire is `wire` wide: at each zoom wider than the dots.
fn solid_width(wire: f32) -> f32 {
    (wire * 2.0).max(DOTS_W) + 1.0
}

/// The radius of a port on the screen at zoom `z`.
fn port_radius(z: f32) -> f32 {
    (metrics::PORT * 0.5 * z.max(MIN_CHROME_ZOOM)).max(3.0)
}

/// How far the ports of a card reach out of its sides on the screen: the target of a port, or
/// the ring around it at a high zoom.
fn port_reach(z: f32) -> f32 {
    PORT_HIT.max(port_radius(z) + RING_GAP + RING_W)
}

/// The ring around a port at `at` that can take a wire.
pub(super) fn paint_ring(painter: &egui::Painter, t: &Tokens, at: egui::Pos2, z: f32) {
    let ring = Stroke::new(RING_W, t.accent);
    painter.circle_stroke(at, port_radius(z) + RING_GAP, ring);
}

/// A wire that is suggested, with the path that it would have.
pub(super) struct Ghost {
    key: String,
    from: PortRef,
    to: PortRef,
    kind: PortKind,
    route: Route,
}

/// The suggestions of one node or port.
#[derive(Default)]
pub(super) struct Shown {
    pub(super) groups: Vec<Group>,
    ghosts: OnceCell<Vec<Ghost>>,
}

/// Ghosts for `wires` (each with its key), with their paths. They come from the function of the
/// real wires, so they go around the cards too; that function also keeps them apart.
pub(super) fn ghosts_of(
    wires: Vec<(String, Edge)>,
    geo: &Geometry<'_>,
    reg: &Registry,
) -> Vec<Ghost> {
    let edges: Vec<Edge> = wires.iter().map(|(_, e)| e.clone()).collect();
    let routes = route::routes(geo, &edges);
    wires
        .into_iter()
        .zip(routes)
        .filter_map(|((key, e), route)| {
            Some(Ghost {
                key,
                kind: ops::port_kind(geo.graph(), reg, &e.from, Side::Out)?,
                from: e.from,
                to: e.to,
                route: route?,
            })
        })
        .collect()
}

impl Shown {
    pub(super) fn of(groups: Vec<Group>) -> Rc<Self> {
        Rc::new(Self {
            groups,
            ghosts: OnceCell::new(),
        })
    }

    fn entries(&self) -> impl Iterator<Item = &Suggestion> {
        self.groups.iter().flat_map(|g| &g.entries)
    }

    /// The wires that are suggested.
    pub(super) fn ghosts(&self, geo: &Geometry<'_>, reg: &Registry) -> &[Ghost] {
        self.ghosts.get_or_init(|| {
            let wires: Vec<(String, Edge)> = self
                .entries()
                .filter_map(|s| {
                    let (from, to) = s.wire()?;
                    let e = Edge {
                        from: from.clone(),
                        to: to.clone(),
                        slot: 0,
                    };
                    Some((s.key(), e))
                })
                .collect();
            ghosts_of(wires, geo, reg)
        })
    }
}

/// What the suggestions and the paths of the ghosts depend on. The values of the parameters are
/// not in it: a slider of the selected node that is dragged changes the document on each frame,
/// but no suggestion.
#[derive(PartialEq)]
struct Seen {
    document: u64,
    nodes: Vec<SeenNode>,
    edges: Vec<Edge>,
    open: BTreeSet<NodeId>,
    previews: PreviewModes,
    wanted: Vec<(NodeId, String)>,
    lesson: bool,
}

#[derive(PartialEq)]
struct SeenNode {
    id: NodeId,
    type_id: String,
    pos: [f32; 2],
    label: Option<String>,
    /// The channel of a Send or Receive node: a hidden link counts for loops.
    channel: Option<String>,
    /// A note takes room under the card.
    note: bool,
}

impl SeenNode {
    fn is(&self, id: NodeId, n: &NodeDoc) -> bool {
        self.id == id
            && self.pos == n.pos
            && self.type_id == n.type_id
            && self.label == n.label
            && self.note == n.note.is_some()
            && self.channel.as_deref() == links::channel(n)
    }
}

/// The suggestions that were asked for since the graph changed last, and what the pointer is on.
#[derive(Default)]
pub(super) struct Suggest {
    /// [`route::Routes::built`] at the last look: while it is the same, nothing changed.
    built: Option<u64>,
    seen: Option<Seen>,
    nodes: HashMap<NodeId, Rc<Shown>>,
    ports: HashMap<(Side, PortRef), Rc<Shown>>,
    /// The port under the pointer in the last frame.
    port: Option<(Side, PortRef)>,
    /// The key of the chip under the pointer (or with the focus) in the last frame, and the
    /// other card of its wire.
    chip: Option<(String, Option<NodeId>)>,
    /// What the selected node still needs.
    pub(super) missing: Option<(MissingKey, Rc<Missing>)>,
    /// The pointer (or the focus) was on the button that adds the missing nodes in the last
    /// frame.
    pub(super) on_button: bool,
    /// The inputs of a node that can combine, for the card menu.
    combine: HashMap<NodeId, Rc<Vec<CombineInput>>>,
    /// How many times suggestions were made (for the performance test).
    made: u64,
}

impl Suggest {
    fn update(&mut self, app: &AppState, built: u64, open: &BTreeSet<NodeId>, p: &PreviewModes) {
        let lesson = app.ui.lesson_running;
        if self.built == Some(built) && self.seen.as_ref().is_some_and(|s| s.lesson == lesson) {
            return;
        }
        self.built = Some(built);
        let g = &app.doc.project.graph;
        let document = app.document_generation();
        let same = self.seen.as_ref().is_some_and(|s| {
            s.document == document
                && s.lesson == lesson
                && s.edges == g.edges
                && s.open == *open
                && s.previews == *p
                && s.wanted == app.ui.graph_ports
                && s.nodes.len() == g.nodes.len()
                && s.nodes
                    .iter()
                    .zip(&g.nodes)
                    .all(|(s, (id, n))| s.is(*id, n))
        });
        if same {
            return;
        }
        self.nodes.clear();
        self.ports.clear();
        self.combine.clear();
        self.missing = None;
        self.seen = Some(Seen {
            document,
            nodes: g
                .nodes
                .iter()
                .map(|(id, n)| SeenNode {
                    id: *id,
                    type_id: n.type_id.clone(),
                    pos: n.pos,
                    label: n.label.clone(),
                    channel: links::channel(n).map(str::to_string),
                    note: n.note.is_some(),
                })
                .collect(),
            edges: g.edges.clone(),
            open: open.clone(),
            previews: p.clone(),
            wanted: app.ui.graph_ports.clone(),
            lesson,
        });
    }

    fn of_node(&mut self, g: &GraphDoc, reg: &Registry, id: NodeId, lesson: bool) -> Rc<Shown> {
        let made = &mut self.made;
        self.nodes
            .entry(id)
            .or_insert_with(|| {
                *made += 1;
                Shown::of(Wiring::new(g, reg).suggestions(id, lesson))
            })
            .clone()
    }

    pub(super) fn combine_of(
        &mut self,
        g: &GraphDoc,
        reg: &Registry,
        id: NodeId,
    ) -> Rc<Vec<CombineInput>> {
        let made = &mut self.made;
        self.combine
            .entry(id)
            .or_insert_with(|| {
                *made += 1;
                Rc::new(wiring::combine_inputs(g, reg, id))
            })
            .clone()
    }

    fn of_port(&mut self, g: &GraphDoc, reg: &Registry, side: Side, port: &PortRef) -> Rc<Shown> {
        let made = &mut self.made;
        self.ports
            .entry((side, port.clone()))
            .or_insert_with(|| {
                *made += 1;
                let w = Wiring::new(g, reg);
                let (kind, entries) = match side {
                    Side::Out => (GroupKind::ConnectTo, w.connect_to(port)),
                    Side::In => (GroupKind::ConnectFrom, w.connect_from(port)),
                };
                Shown::of(vec![Group { kind, entries }])
            })
            .clone()
    }
}

/// The cards around the suggestions of node `id`, on the screen: its own card with its note, and
/// what the area must not cover.
struct Around {
    card: Rect,
    others: Vec<Rect>,
}

impl GraphPanel {
    /// How many times suggestions were made (the performance test checks that an idle frame
    /// makes none).
    pub fn suggestions_made(&self) -> u64 {
        self.suggest.made
    }

    /// The suggested wires drawn in the last frame, as the probe `/panels/graph/hints/ghosts`.
    pub fn ghosts(&self) -> &[String] {
        &self.hints.ghosts
    }

    /// Forget the suggestions if the graph changed.
    pub(super) fn update_suggestions(&mut self, app: &AppState) {
        let built = self.routes.built();
        self.suggest
            .update(app, built, &self.open, self.previews.modes());
    }

    /// The pointer, while it is over the suggestions and nothing is above them.
    pub(super) fn over_suggestions(&self, ui: &Ui, rect: Rect) -> Option<egui::Pos2> {
        let ctx = ui.ctx();
        let p = ctx.pointer_hover_pos().filter(|p| rect.contains(*p))?;
        (ctx.layer_id_at(p) == Some(suggest_area::layer())).then_some(p)
    }

    /// Whether something can show under the card: no gesture, pop-up or field is open.
    fn area_ready(&self) -> bool {
        matches!(self.gesture, Gesture::None)
            && self.quick_add.is_none()
            && self.note_editor.is_none()
            && self.renaming.is_none()
    }

    /// The one selected node.
    pub(super) fn sole_selected(app: &AppState) -> Option<NodeId> {
        let sel = app.selection.nodes();
        (sel.len() == 1).then(|| sel.first().copied()).flatten()
    }

    /// The suggestions of node `id`, for the area and the card menu. When two nodes are equally
    /// good for an input that it needs, the choice comes first, also with the hints off.
    pub(super) fn area_suggestions(
        &mut self,
        app: &AppState,
        reg: &Registry,
        id: NodeId,
    ) -> Rc<Shown> {
        let missing = self.missing_of(app, reg, id);
        match missing.and_then(|m| m.shown.clone()) {
            Some(shown) => shown,
            None => self.node_suggestions(app, reg, id),
        }
    }

    /// The suggestions of the graph hints for node `id`; none with the hints off.
    pub(super) fn node_suggestions(
        &mut self,
        app: &AppState,
        reg: &Registry,
        id: NodeId,
    ) -> Rc<Shown> {
        if !app.prefs.ui.graph_hints {
            return Rc::default();
        }
        let g = &app.doc.project.graph;
        self.suggest.of_node(g, reg, id, app.ui.lesson_running)
    }

    /// Remember the port under the pointer; its ghost wires show in the next frame.
    pub(super) fn hover_port(&mut self, ui: &Ui, port: Option<(Side, PortRef)>) {
        if self.suggest.port != port {
            self.suggest.port = port;
            ui.ctx().request_repaint();
        }
    }

    /// The suggestions whose ghost wires show in this frame: those of the port under the pointer,
    /// else those of the selected node. A lesson shows none: it has marks of its own.
    pub(super) fn ghost_source(&mut self, app: &AppState, reg: &Registry) -> Option<Rc<Shown>> {
        if !self.area_ready() || !self.view.show_text() || app.ui.lesson_running {
            return None;
        }
        let g = &app.doc.project.graph;
        if let Some((side, port)) = self
            .suggest
            .port
            .clone()
            .filter(|_| app.prefs.ui.graph_hints)
        {
            return Some(self.suggest.of_port(g, reg, side, &port));
        }
        let id = Self::sole_selected(app)?;
        Some(self.area_suggestions(app, reg, id))
    }

    /// The ghost wires, under the cards: dotted, so that they look different from the dashes of a
    /// hidden link. The one of the chip under the pointer is solid and thicker.
    pub(super) fn paint_ghosts(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        ghosts: &[Ghost],
        width: f32,
    ) {
        for g in ghosts {
            let kind = model::kind_color(t, g.kind);
            let pts = self.route_screen(rect, &g.route);
            if self.is_hovered(g) {
                let color = suggest_area::ghost_color(t, kind, 1.0);
                let stroke = Stroke::new(solid_width(width), color);
                painter.add(Shape::line(pts, stroke));
                continue;
            }
            let color = suggest_area::ghost_color(t, kind, GHOST_ALPHA);
            let stroke = Stroke::new(DOTS_W, color);
            let dots = suggest_area::dots(&pts, rect);
            painter.extend(dots.into_iter().map(|d| Shape::line_segment(d, stroke)));
        }
    }

    /// The rings around both ports of each ghost wire, on the cards, and the outline of the other
    /// card of the chip under the pointer. A port that is folded away has its ring on the folded
    /// row, where its wire would end; a port under another card has none.
    pub(super) fn paint_ghost_marks(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        geo: &Geometry<'_>,
        ghosts: &[Ghost],
    ) {
        for g in ghosts {
            for (p, side) in [(&g.from, Side::Out), (&g.to, Side::In)] {
                if let Some(at) = self.port_screen(rect, geo, p, side)
                    && !self.is_covered(rect, geo, p.node, at)
                {
                    paint_ring(painter, t, at, self.view.zoom);
                }
            }
        }
        let other = self.suggest.chip.as_ref().and_then(|(_, n)| *n);
        let hovered = ghosts.iter().any(|g| self.is_hovered(g));
        if let Some(card) = other.filter(|_| hovered).and_then(|n| geo.rect_of(n)) {
            let r = self.view.rect_to_screen(rect, card).expand(3.0);
            let radius = CornerRadius::same(metrics::RADIUS_SURFACE + 3);
            let ring = Stroke::new(RING_W, t.accent);
            painter.rect_stroke(r, radius, ring, StrokeKind::Outside);
        }
    }

    /// Whether a card that is drawn after card `id` is over the screen point `at`.
    fn is_covered(&self, rect: Rect, geo: &Geometry<'_>, id: NodeId, at: egui::Pos2) -> bool {
        let [x, y] = self.view.to_canvas(rect, at);
        let above = geo.graph().nodes.range(id..).skip(1);
        // the place of the card first: its height needs its layout
        let mut near = above.filter(|(_, n)| x > n.pos[0] && x < n.pos[0] + model::CARD_W);
        near.any(|(id, n)| y > n.pos[1] && y < geo.card_rect(*id, n)[3])
    }

    fn is_hovered(&self, g: &Ghost) -> bool {
        self.suggest.chip.as_ref().is_some_and(|(k, _)| *k == g.key)
    }

    /// The keys of `ghosts`, for the probe.
    pub(super) fn ghost_keys(ghosts: &[Ghost]) -> Vec<String> {
        ghosts.iter().map(|g| g.key.clone()).collect()
    }

    /// The Start here card on an empty graph and the suggestions under the selected card.
    pub(super) fn hints_ui(&mut self, ui: &Ui, rect: Rect, app: &mut AppState, reg: &Registry) {
        let hovered_before = self.suggest.chip.take();
        let button_before = std::mem::take(&mut self.suggest.on_button);
        self.hints.start_card = false;
        self.hints.connect.clear();
        self.hints.chips.clear();
        self.hints.connect_chips.clear();
        self.hints.place = None;
        self.hints.missing = None;
        self.combine.bar = false;
        if self.area_ready() {
            if app.doc.project.graph.nodes.is_empty() {
                if app.prefs.ui.graph_hints {
                    self.start_card(ui, rect, app, reg);
                }
            } else if let Some(n) = Self::sole_selected(app)
                && self.view.show_text()
            {
                self.suggestions_ui(ui, rect, app, reg, n);
            }
        }
        // the ghost and the outline of the chip are drawn before the chips are
        if self.suggest.chip != hovered_before || self.suggest.on_button != button_before {
            ui.ctx().request_repaint();
        }
    }

    fn start_card(&mut self, ui: &Ui, rect: Rect, app: &mut AppState, reg: &Registry) {
        self.hints.start_card = true;
        match hints::start_card(ui, rect, reg) {
            Some(StartPick::Add(type_id)) => self.add_first(app, reg, rect, type_id),
            Some(StartPick::Lesson) => app.queue(Action::StartLesson {
                lesson: hints::START_LESSON.into(),
                from_start: false,
            }),
            None => {}
        }
    }

    fn suggestions_ui(
        &mut self,
        ui: &Ui,
        rect: Rect,
        app: &mut AppState,
        reg: &Registry,
        n: NodeId,
    ) {
        let lines = self.lines_of(app, reg, n);
        let shown = self.area_suggestions(app, reg, n);
        let wires = shown.entries().filter(|s| s.wire().is_some());
        self.hints.connect = wires.map(Suggestion::key).collect();
        if shown.groups.is_empty() && lines.is_empty() {
            return;
        }
        let sizes = suggest_area::measure(ui, &lines, &shown.groups);
        let Some(at) = self.around(rect, app, n, self.view) else {
            return;
        };
        let Some(place) = suggest_area::place(&sizes, rect, at.card, &at.others) else {
            return;
        };
        let drawn = place.form.chips.len().min(lines.len());
        self.hints.missing = lines[..drawn].iter().find(|l| !l.text.is_empty()).cloned();
        self.combine.bar = lines[..drawn].iter().any(|l| l.text.is_empty());
        let chips = &place.form.chips[drawn..];
        for (g, count) in shown.groups.iter().zip(chips) {
            for s in &g.entries[..*count] {
                match (&s.step, g.kind) {
                    (Step::AddAfter { type_id, .. }, _) => self.hints.chips.push(type_id),
                    (_, GroupKind::ConnectFrom | GroupKind::ConnectTo) => {
                        self.hints.connect_chips.push(s.key());
                    }
                    _ => {}
                }
            }
        }
        self.hints.place = Some(place.form.shape.word());
        let focus = self.combine.bar && std::mem::take(&mut self.combine.focus);
        let picked = suggest_area::show(ui, &place, &sizes, &lines, &shown.groups, focus);
        self.suggest.chip = picked.hovered.map(|s| {
            let ends = s.wire().map(|(from, to)| [from.node, to.node]);
            let other = ends.and_then(|e| e.into_iter().find(|id| *id != n));
            (s.key(), other)
        });
        self.suggest.on_button = picked.on_add;
        if let Some(s) = picked.clicked {
            self.take_suggestion(app, reg, rect, n, &s);
        } else if let Some(act) = picked.pressed {
            self.take_line(app, n, act);
        }
    }

    /// The lines above the suggestions of node `n`: the bar after a drop on a wired input, and
    /// what the node still needs.
    fn lines_of(&mut self, app: &AppState, reg: &Registry, n: NodeId) -> Vec<suggest_area::Line> {
        let bar = combine::open_choice(app).filter(|c| c.node == n);
        let bar = bar.map(|c| suggest_area::choice_bar(c.replaced));
        let missing = self.missing_of(app, reg, n).map(|m| m.line.clone());
        bar.into_iter().chain(missing).collect()
    }

    /// The card of node `n` and what is around it, as `view` shows them.
    fn around(&self, rect: Rect, app: &AppState, n: NodeId, view: view::View) -> Option<Around> {
        let geo = self.geo(app);
        let card = view.rect_to_screen(rect, geo.block_of(n)?);
        let vis = view.visible(rect);
        let nodes = &app.doc.project.graph.nodes;
        // a cheap look at the place first: most cards of a large graph are out of view
        let reach = port_reach(view.zoom);
        let side = reach / view.zoom;
        let near = nodes.iter().filter(|(id, o)| {
            **id != n
                && o.pos[0] - side < vis[2]
                && o.pos[1] < vis[3]
                && o.pos[0] + model::CARD_W + side > vis[0]
        });
        let blocks = near.filter_map(|(id, _)| geo.block_of(*id));
        // the area takes the clicks, so the ports at the sides of a card must be free too
        let with_ports = |b| view.rect_to_screen(rect, b).expand2(vec2(reach, 0.0));
        let mut others: Vec<Rect> = blocks.map(with_ports).collect();
        // the mini map is drawn on the canvas, and the area would cover it
        if app.ui.layout.minimap {
            others.extend(minimap::rect(rect));
        }
        Some(Around { card, others })
    }

    /// Do what a chip or a menu entry of node `n` says: one undo step.
    pub(super) fn take_suggestion(
        &mut self,
        app: &mut AppState,
        reg: &Registry,
        rect: Rect,
        n: NodeId,
        s: &Suggestion,
    ) {
        let g = &app.doc.project.graph;
        match &s.step {
            Step::Connect { from, to } => match combine::suggested_wire(g, reg, from, to) {
                Ok(plan) => {
                    // the plan selects nothing, so the node stays selected
                    app.history.seal();
                    app.queue(Action::Apply(plan.into_tx()));
                }
                Err(e) => self.refuse(app, &e),
            },
            Step::AddAfter {
                from,
                type_id,
                to_port,
            } => {
                let pos = hints::next_pos(g, reg, self.previews.modes(), n);
                let plan = ops::plan_add_to(g, reg, type_id, pos, from, to_port);
                if self.apply_add(app, reg, plan, type_id, Some(vec![n])) {
                    self.reveal_added(app, rect, type_id, pos, false);
                }
            }
            Step::AddBefore {
                type_id,
                from_port,
                to,
            } => {
                let pos = hints::prev_pos(g, reg, self.previews.modes(), n);
                let plan = ops::plan_add_before(g, reg, type_id, pos, from_port, to);
                let start = wiring::feeders(g, to.node);
                if self.apply_add(app, reg, plan, type_id, Some(start)) {
                    self.reveal_added(app, rect, type_id, pos, false);
                }
            }
            Step::OpenBuild => app.queue(Action::InspectorTab("build")),
        }
    }

    /// Add the first node of an empty graph in the middle of the view (one undo step).
    fn add_first(&mut self, app: &mut AppState, reg: &Registry, rect: Rect, type_id: &str) {
        let size = super::new_card_size(app, reg, type_id);
        let c = self.view.to_canvas(rect, rect.center());
        let pos = [c[0] - size[0] / 2.0, c[1] - size[1] / 2.0];
        let plan = ops::plan_add(&app.doc.project.graph, reg, type_id, pos, &Pending::None);
        if self.apply_add(app, reg, plan, type_id, None) && app.ui.graph_ports.is_empty() {
            app.ui.graph_reveal = Some(NodeId(app.doc.project.graph.next_id));
        }
    }

    /// Pan the view to a node that was just added at `pos`.
    ///
    /// The node is in the document only in the next frame, and its card and its suggestions are
    /// known then, so the pan waits for it. A step of a lesson that shows ports needs the card
    /// before the new one in view for the next wire: it gets the smaller pan at once, to the card
    /// and one line of chips, or only to the `head` of the card.
    pub(super) fn reveal_added(
        &mut self,
        app: &mut AppState,
        rect: Rect,
        type_id: &str,
        pos: [f32; 2],
        head: bool,
    ) {
        if app.ui.graph_ports.is_empty() {
            app.ui.graph_reveal = Some(NodeId(app.doc.project.graph.next_id));
            return;
        }
        let size = super::new_card_size(app, &app.registry().clone(), type_id);
        let pos = model::snap(pos);
        if head {
            self.reveal_head(rect, size, pos);
        } else {
            let chips = hints::TARGET_H / self.view.zoom;
            let card = [pos[0], pos[1], pos[0] + size[0], pos[1] + size[1] + chips];
            self.view.reveal(rect, card);
        }
    }

    /// Pan the view as little as possible so that the card of node `id` and the area under it are
    /// in view: the best area that fits together with the card, else the best one at the bottom
    /// of the view. Other cards and the edge of the view decide the form of the area, so each
    /// form is tried where the pan would put it. The nodes `with` that came with it are in view
    /// too when there is room for them.
    pub(super) fn reveal_new(
        &mut self,
        ui: &Ui,
        rect: Rect,
        app: &AppState,
        reg: &Registry,
        id: NodeId,
        with: &[NodeId],
    ) {
        let all = with.iter().chain([&id]);
        let cards = all.filter_map(|n| self.geo(app).rect_of(*n));
        let around = cards.reduce(|a, b| {
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                a[2].max(b[2]),
                a[3].max(b[3]),
            ]
        });
        if let Some(r) = around.filter(|_| !with.is_empty()) {
            // the new node itself comes last, so it is in view also when there is no room for all
            self.view.reveal(rect, r);
        }
        let selected = Self::sole_selected(app) == Some(id) && app.ui.graph_ports.is_empty();
        if !selected {
            return self.reveal_node(rect, app, id);
        }
        let lines = self.lines_of(app, reg, id);
        let shown = self.area_suggestions(app, reg, id);
        let sizes = suggest_area::measure(ui, &lines, &shown.groups);
        let view = self.view_with_area(rect, app, id, &sizes);
        match view.filter(|v| v.show_text()) {
            Some(v) => self.view = v,
            None => {
                self.reveal_node(rect, app, id);
                // a message has the text and the button of the line
                let missing = lines.iter().any(|l| !l.text.is_empty());
                self.no_place = missing.then_some(id);
            }
        }
    }

    fn view_with_area(
        &self,
        rect: Rect,
        app: &AppState,
        id: NodeId,
        sizes: &[GroupSize],
    ) -> Option<view::View> {
        let card = self.geo(app).block_of(id)?;
        let z = self.view.zoom;
        let forms = suggest_area::forms(sizes);
        for whole in [true, false] {
            for form in &forms {
                let size = suggest_area::size(form, sizes, (card[2] - card[0]) * z) / z;
                let bottom = card[3] + size.y;
                if ((bottom - card[1]) * z <= rect.height()) != whole {
                    continue;
                }
                // first with the area moved left, then with the view moved to all of it
                for right in [card[2], card[2].max(card[0] + size.x)] {
                    let mut v = self.view;
                    v.reveal_low(rect, [card[0], card[1], right, bottom]);
                    let at = self.around(rect, app, id, v)?;
                    let place: Option<Place> =
                        suggest_area::place_form(form, sizes, rect, at.card, &at.others);
                    if place.is_some() {
                        return Some(v);
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use egui::pos2;
    use terrane_app_core::state::document::Document;
    use terrane_core::project::format::Project;

    use super::*;

    #[test]
    fn the_solid_ghost_is_wider_than_the_dots() {
        for zoom in [0.5f32, 0.75, 1.0, 2.0] {
            let wire = (metrics::WIRE * zoom.max(0.75)).max(1.0);
            assert!(solid_width(wire) > DOTS_W, "zoom {zoom}");
        }
    }

    #[test]
    fn the_area_keeps_clear_of_the_ports_of_the_other_cards() {
        let mut p = Project::new("Test");
        let a = p.graph.add_node(NodeDoc::new("t.source"));
        let mut other = NodeDoc::new("t.chain");
        other.pos = [300.0, 60.0];
        p.graph.add_node(other);
        let mut app = AppState::new(Arc::new(crate::test_nodes::registry()));
        app.replace_document(Document::from_project(p, None));
        let panel = GraphPanel::new();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(1600.0, 900.0));
        for zoom in [0.5, 1.0, 2.0] {
            let v = view::View {
                pan: egui::Vec2::ZERO,
                zoom,
            };
            let around = panel.around(rect, &app, a, v).expect("the card");
            let side = around.others[0].left();
            let ring = port_radius(zoom) + RING_GAP + RING_W;
            assert!(side <= 300.0 * zoom - PORT_HIT, "{side} at zoom {zoom}");
            assert!(side <= 300.0 * zoom - ring, "{side} at zoom {zoom}");
        }
    }
}
