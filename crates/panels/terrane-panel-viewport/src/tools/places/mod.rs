//! Places tool: villages, towns and cities by hand (the table My places of Settlements).
//!
//! | Gesture | Effect |
//! |---|---|
//! | click on free ground | add a place of the last kind |
//! | click on a place | select it: the card shows its kind and its people |
//! | drag a place | move it |
//! | drag a handle of the ring | turn the place, or change its size ([`handles`]) |
//! | arrow keys | select the next place in this direction |
//! | Delete | delete the selected place |
//! | Escape | deselect; with nothing selected the tool ends |
//!
//! The marks are the places of the present year. A place with a number of people from the user has
//! a ring; the others grow by themselves. Every edit first writes all places of the present year
//! to the table ([`rows::keep`]), then it changes one row, so the other places stay where they
//! are. Both together are one undo step.

mod card;
mod handles;
pub mod rows;

use egui::{Color32, CursorIcon, Key, PointerButton, Pos2, Rect, Stroke, Ui, Vec2, vec2};
use glam::DVec2;
use serde_json::{Value, json};
use terrane_app_core::action::{Action, Tool, is_places_table};
use terrane_app_core::engine_bridge::node_signature;
use terrane_app_core::state::AppState;
use terrane_core::data::Data;
use terrane_core::graph::{NodeId, PortRef};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls;
use terrane_ui_kit::theme::tokens;

use crate::options_bar::ToolOptions;
use crate::tools::transform::{
    SNAP_DEG, ToolCx, draw_tag, is_node_delete, set_param, snap, strip_queued, target_of,
};
use handles::{Part, Ring, Sides, draw_outline, people_for, turn_of, whole_turn};
use rows::{Kind, Live, Row, What};

/// The output of the node with the places of the present year.
const PLACES_PORT: &str = "places";
/// A mark takes the pointer within this distance (points): a target of 28 points.
const REACH_PT: f32 = 14.0;
/// A point of the output and a row at the same position are one place (m).
const SAME_M: f64 = 1.0;
/// The setting with the years of the history, and the years of one step.
const YEARS: &str = "years";
const STEP_YEARS: f64 = 10.0;
/// The setting that says where the places come from, and its value My places only.
const COME_FROM: &str = "come_from";
const ONLY_MINE: &str = "mine";
/// The setting with the kind of the picture, and its value without houses.
const DRAW_AS: &str = "draw_as";
const DOTS: &str = "dots";
/// The largest number of a look.
const MAX_LOOK: i64 = 1_000_000;
/// The frames from a choice in the menu to the start of the tool.
const START_FRAMES: u8 = 10;

/// One place on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    pos: DVec2,
    kind: Kind,
    /// Known when the node has run.
    people: Option<f64>,
    can_feed: Option<f64>,
    /// The row of the table.
    row: Option<usize>,
    /// The point of the output.
    point: Option<usize>,
    what: What,
    /// How far the drawing is turned to the left (degrees).
    turn: f64,
    /// The node has run with this row and gave no place for it.
    in_water: bool,
}

impl Mark {
    fn deleted(&self) -> bool {
        self.what == What::Deleted
    }
}

/// What the user edits: the setting of one node.
#[derive(Clone, Debug)]
struct Table {
    node: NodeId,
    label: String,
    param: &'static str,
    max_rows: usize,
    rows: Vec<Row>,
    /// The present year of the history.
    year: f64,
    /// The year that an edit writes in the rows ([`rows::kept_year`]).
    kept_year: f64,
    /// The picture has houses that can turn and can have another look.
    turns: bool,
    /// See [`node_signature`].
    signature: u64,
}

/// The output Places, and the settings that it was made from.
#[derive(Clone, Debug, Default)]
struct Result {
    points: Vec<Live>,
    signature: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Selected {
    Row(usize),
    /// A place without a row, at this position.
    Free(DVec2),
}

/// What a drag changes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum How {
    /// From the ground under the pointer to the place.
    Move { offset: DVec2 },
    /// From the direction of the pointer to the turn (degrees).
    Turn { offset: f64 },
    /// From the distance of the pointer to the ring (points).
    /// `people`: the number at the start.
    Size { offset: f32, people: f64 },
}

/// One change of a row, with its name in Undo.
type Edit = (&'static str, Box<dyn FnOnce(&mut Row)>);

/// What a person wants at a place on the ground, before the tool is ready for it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    Add(DVec2),
    Edit(DVec2),
}

#[derive(Clone, Debug)]
struct Pending {
    node: NodeId,
    /// The new places, in the order of the clicks.
    adds: Vec<DVec2>,
    /// The place to select, after the new ones are there.
    edit: Option<DVec2>,
    /// Frames in which the tool can still start; 0 = it has started.
    start: u8,
}

/// What a right click on the ground offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offer {
    pub node: NodeId,
    /// The ground under the pointer, in the world.
    pub ground: Option<DVec2>,
    /// The place under the pointer.
    pub place: Option<DVec2>,
}

#[derive(Clone, Debug)]
struct Drag {
    /// The rows at the start, with all places kept.
    rows: Vec<Row>,
    row: usize,
    /// The mark that moves. The place is stored once, at the end of the drag.
    mark: usize,
    moved: bool,
    how: How,
    /// Where the card was: it stays there while the ring changes.
    card: Option<Rect>,
    /// The sides of the handles: they stay under the pointer, also at the edge of the view.
    sides: Option<Sides>,
}

#[derive(Debug, Default)]
pub struct PlacesTool {
    selected: Option<Selected>,
    /// The next new place.
    next: Next,
    drag: Option<Drag>,
    table: Option<Table>,
    result: Option<Result>,
    /// What `table` and `marks` were made from: the edits of the document, the selected node and
    /// the result of the engine.
    seen: Option<(u64, Option<NodeId>, u64)>,
    marks: Vec<Mark>,
    /// Where the selected mark is on the screen.
    anchor: Option<Pos2>,
    /// The text of the field People while the user types.
    typed: Option<String>,
    /// The text of the field Turn while the user types.
    typed_turn: Option<String>,
    /// The ring of the selected place, on the screen.
    ring: Option<Ring>,
    pending: Option<Pending>,
    /// An edit of this frame waits in the queue: `table` and `marks` are from before it.
    queued: bool,
    /// The menu is open for this node: it wants to know the places too.
    menu_node: Option<NodeId>,
    message: Option<String>,
}

/// What a click on free ground adds: the last choice in the card.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Next(What);

impl Default for Next {
    fn default() -> Self {
        Self(What::Kind(Kind::default()))
    }
}

fn has_places(app: &AppState, id: NodeId) -> bool {
    let node = app.doc.project.graph.nodes.get(&id);
    let spec = node.and_then(|n| app.registry().spec(&n.type_id));
    spec.is_some_and(|s| s.params.iter().any(|p| is_places_table(&p.kind)))
}

/// The node whose places a right click changes: the selected one, else the nearest one before the
/// shown output, else the first one.
pub fn node_for_menu(app: &AppState) -> Option<NodeId> {
    let selected = app.selection.primary().filter(|id| has_places(app, *id));
    if selected.is_some() {
        return selected;
    }
    let g = &app.doc.project.graph;
    let mut row: Vec<NodeId> = app.preview_target().map(|t| t.node).into_iter().collect();
    let mut seen: std::collections::BTreeSet<NodeId> = row.iter().copied().collect();
    while !row.is_empty() {
        if let Some(id) = row.iter().find(|id| has_places(app, **id)) {
            return Some(*id);
        }
        let before = (g.edges.iter())
            .filter(|e| row.contains(&e.to.node))
            .map(|e| e.from.node);
        let before: Vec<NodeId> = before.collect();
        row = before.into_iter().filter(|id| seen.insert(*id)).collect();
        row.sort();
    }
    g.nodes.keys().copied().find(|id| has_places(app, *id))
}

/// The marks of `rows` and of the last result. `fresh`: the result belongs to these rows. Else the
/// rows count, and the result only adds what is known about them.
fn marks_of(rows: &[Row], points: &[Live], fresh: bool, year: f64) -> Vec<Mark> {
    let same = |a: DVec2, b: DVec2| a.distance(b) <= SAME_M;
    let mut row_of: Vec<Option<usize>> = vec![None; points.len()];
    let mut point_of: Vec<Option<usize>> = vec![None; rows.len()];
    if fresh {
        for (i, p) in points.iter().enumerate() {
            if let Some(r) = p.row.filter(|r| *r < rows.len()) {
                (row_of[i], point_of[r]) = (Some(r), Some(i));
            }
        }
    } else {
        for (r, row) in rows.iter().enumerate() {
            // the edits since the result kept its points: number 1 is point 0
            let i = match row.number() {
                0 => points.iter().position(|p| same(p.pos, row.pos)),
                n => (n <= points.len()).then(|| n - 1),
            };
            if let Some(i) = i.filter(|i| row_of[*i].is_none()) {
                (row_of[i], point_of[r]) = (Some(r), Some(i));
            }
        }
    }
    let of_row = |(r, row): (usize, &Row)| {
        let point = point_of[r].map(|i| &points[i]);
        let ruin = match point {
            Some(p) if fresh => p.kind.is_none(),
            _ => row.is_ruin(),
        };
        if !row.is_deleted() && (ruin || row.begins_after(year)) {
            return None;
        }
        let fixed = row.what.fixed_people();
        let people = fixed.or(point.map(|p| p.people));
        Some(Mark {
            pos: row.pos,
            kind: people.map_or(Kind::Hamlet, Kind::of_people),
            people,
            can_feed: point.and_then(|p| p.can_feed),
            row: Some(r),
            point: point_of[r],
            what: row.what,
            turn: row.turn(),
            in_water: fresh && point.is_none() && !row.is_deleted(),
        })
    };
    let free = points.iter().enumerate().filter_map(|(i, p)| {
        let kind = p.kind.filter(|_| row_of[i].is_none() && p.row.is_none())?;
        Some(Mark {
            pos: p.pos,
            kind,
            people: Some(p.people),
            can_feed: p.can_feed,
            row: None,
            point: Some(i),
            what: What::ByItself,
            turn: 0.0,
            in_water: false,
        })
    });
    rows.iter()
        .enumerate()
        .filter_map(of_row)
        .chain(free)
        .collect()
}

impl PlacesTool {
    pub fn reset(&mut self) {
        self.deselect();
        self.anchor = None;
        self.ring = None;
        self.marks.clear();
        self.table = None;
        self.result = None;
        self.seen = None;
    }

    fn deselect(&mut self) {
        self.selected = None;
        self.typed = None;
        self.typed_turn = None;
        if self.drag.take().is_some() {
            // the mark goes back
            self.seen = None;
        }
    }

    /// Escape: deselect. `true` when there was a selection.
    pub fn escape(&mut self) -> bool {
        self.pending = None;
        let had = self.selected.is_some();
        self.deselect();
        had
    }

    fn select(&mut self, s: Selected) {
        if self.selected != Some(s) {
            self.typed = None;
            self.typed_turn = None;
        }
        self.selected = Some(s);
    }

    fn selected_mark(&self) -> Option<Mark> {
        let is = |m: &&Mark| match self.selected {
            Some(Selected::Row(i)) => m.row == Some(i),
            Some(Selected::Free(p)) => m.row.is_none() && m.pos.distance(p) <= SAME_M,
            None => false,
        };
        self.marks.iter().find(is).copied()
    }

    /// The mark under `p`. A place goes before the cross of a deleted one.
    fn mark_at(&self, cx: &mut ToolCx<'_>, p: Pos2) -> Option<Mark> {
        let mut best: Option<((bool, f32), Mark)> = None;
        for m in &self.marks {
            let Some(s) = cx.screen_of(m.pos) else {
                continue;
            };
            let d = s.distance(p);
            let rank = (m.deleted(), d);
            if d <= REACH_PT && best.is_none_or(|b| rank < b.0) {
                best = Some((rank, *m));
            }
        }
        best.map(|b| b.1)
    }

    fn fresh(&self) -> bool {
        match (&self.table, &self.result) {
            (Some(t), Some(r)) => t.signature == r.signature,
            _ => false,
        }
    }

    /// Whether [`Self::kept`] can give all places now.
    fn can_keep(&self) -> bool {
        let all = self.result.is_some() && self.marks.iter().all(|m| m.row.is_some());
        !self.queued && (self.fresh() || all)
    }

    /// The rows with all places of the present year, and the row of the place `m`.
    fn kept(&self, app: &mut AppState, m: Option<&Mark>) -> Option<(Vec<Row>, Option<usize>)> {
        let t = self.table.as_ref()?;
        if !self.can_keep() {
            let text = "The settlements are not ready. Try again in a moment.";
            app.toast(terrane_ui_kit::tokens::Status::Info, text);
            return None;
        }
        if let Some(result) = self.result.as_ref().filter(|_| self.fresh()) {
            let (rows, new_index) = rows::keep(&t.rows, &result.points, t.kept_year);
            let row = m.and_then(|m| m.point.or_else(|| Some(new_index[m.row?])));
            return Some((rows, row));
        }
        // the edit before this one kept all places
        Some((t.rows.clone(), m.and_then(|m| m.row)))
    }

    /// Store the rows as one undo step. With more rows than the table can have, nothing changes
    /// and a message says so.
    fn commit(&mut self, app: &mut AppState, label: &str, rows: Vec<Row>) -> bool {
        let Some(t) = &self.table else {
            return false;
        };
        if rows.len() > t.max_rows {
            let text = format!("My places can have {} rows. Delete one first.", t.max_rows);
            app.toast(terrane_ui_kit::tokens::Status::Warning, text);
            return false;
        }
        let tx = set_param(label, t.node, t.param, rows::write(&rows));
        app.queue(Action::Apply(tx));
        self.queued = true;
        true
    }

    /// Change the row of the place `m`. Each edit is one undo step, and begins with the result of
    /// the edit before it.
    fn change(&mut self, app: &mut AppState, m: &Mark, edits: Vec<Edit>) {
        if edits.is_empty() {
            return;
        }
        let Some((mut rows, Some(i))) = self.kept(app, Some(m)) else {
            return;
        };
        for (label, edit) in edits {
            edit(&mut rows[i]);
            if !self.commit(app, label, rows.clone()) {
                return;
            }
            self.selected = Some(Selected::Row(i));
        }
    }

    /// Delete the selected place: its row keeps the ground empty. A new place that the table has
    /// never kept, and a place that is deleted already, lose their row.
    fn delete(&mut self, app: &mut AppState) {
        let Some(m) = self.selected_mark() else {
            return;
        };
        let new = m
            .row
            .and_then(|r| self.table.as_ref()?.rows.get(r))
            .is_some_and(|r| r.number() == 0);
        let Some((mut rows, Some(i))) = self.kept(app, Some(&m)) else {
            return;
        };
        if new || m.deleted() {
            rows.remove(i);
        } else {
            rows[i].what = What::Deleted;
        }
        let label = if m.deleted() {
            "Allow settlements here"
        } else {
            "Delete settlement"
        };
        if self.commit(app, label, rows) {
            self.deselect();
        }
    }

    /// Read the setting and the result again when one of them is new.
    fn read(&mut self, app: &AppState, node: Option<NodeId>) -> std::result::Result<(), String> {
        let latest = app.bridge.latest();
        let seen = (app.doc.revision(), node, latest.map_or(0, |l| l.generation));
        // a mark that moves stays, also when a new result arrives
        let same = self.seen == Some(seen) || self.drag.is_some();
        if same && self.table.is_some() {
            return Ok(());
        }
        let t = target_of(app, Tool::Places, node)?;
        if self.table.as_ref().is_some_and(|old| old.node != t.node) {
            self.reset();
        }
        let years = t.params.float(YEARS).unwrap_or(0.0);
        let year = (years / STEP_YEARS).floor() * STEP_YEARS;
        let only_mine = t.params.choice(COME_FROM).is_ok_and(|v| v == ONLY_MINE);
        let dots = t.params.choice(DRAW_AS).is_ok_and(|v| v == DOTS);
        let rows = rows::read(&t.value);
        let table = Table {
            node: t.node,
            label: t.label,
            param: t.spec.id,
            max_rows: rows::max_rows(&t.spec.kind),
            kept_year: rows::kept_year(&rows, year, only_mine),
            rows,
            year,
            turns: rows::has_turn(&t.spec.kind) && !dots,
            signature: node_signature(&app.doc.project.graph, t.node),
        };
        let port = PortRef::new(t.node, PLACES_PORT);
        if let Some(l) = latest.filter(|l| l.revision == seen.0)
            && let Some(Data::Points(p)) = l.output(&port)
        {
            self.result = Some(Result {
                points: rows::live(p),
                signature: table.signature,
            });
        }
        let points = self.result.as_ref().map_or(&[][..], |r| &r.points);
        let fresh = (self.result.as_ref()).is_some_and(|r| r.signature == table.signature);
        self.marks = marks_of(&table.rows, points, fresh, table.year);
        self.table = Some(table);
        self.seen = Some(seen);
        Ok(())
    }

    /// The output that the tool needs from the engine, while the tool is on or the menu is open.
    pub fn wanted_output(&self, app: &AppState) -> Option<PortRef> {
        // in every frame: without a copy of the table
        let on = app.ui.tool == Tool::Places;
        let id = on.then(|| app.selection.primary()).flatten();
        let id = id.filter(|id| has_places(app, *id)).or(self.menu_node)?;
        Some(PortRef::new(id, PLACES_PORT))
    }

    /// What the menu offers at the point `p` of the screen; `None` without a node for places. With
    /// `p` = `None` the menu comes from the keyboard.
    pub fn offer(&mut self, cx: &mut ToolCx<'_>, p: Option<Pos2>) -> Option<Offer> {
        let node = node_for_menu(cx.app)?;
        let world = cx.app.doc.project.world.rect;
        let ground = p.and_then(|p| cx.hit(p)).map(|g| g.truncate());
        self.menu_node = Some(node);
        let mut offer = Offer {
            node,
            ground: ground.filter(|g| world.contains(*g)),
            place: None,
        };
        self.find_place(cx, p, &mut offer);
        Some(offer)
    }

    /// Looks for the place under the pointer. Without the tool its result comes a bit later. A
    /// deleted place is free ground.
    pub fn find_place(&mut self, cx: &mut ToolCx<'_>, p: Option<Pos2>, offer: &mut Offer) {
        if self.drag.is_none() && self.read(cx.app, Some(offer.node)).is_ok() {
            let place = p.and_then(|p| self.mark_at(cx, p));
            offer.place = place.filter(|m| !m.deleted()).map(|m| m.pos);
        }
    }

    /// The menu is closed.
    pub fn menu_closed(&mut self) {
        self.menu_node = None;
    }

    /// Starts the tool for `node`, and remembers the click until the tool is ready. Clicks that wait
    /// already stay.
    fn start(&mut self, app: &mut AppState, node: NodeId, want: Option<Want>) {
        if self.pending.as_ref().is_some_and(|p| p.node != node) {
            self.pending = None;
        }
        if let Some(want) = want {
            self.wait_for(node, want);
        }
        if let Some(p) = &mut self.pending {
            p.start = START_FRAMES;
        }
        if app.selection.primary() != Some(node) || app.selection.len() != 1 {
            app.queue(Action::Select(vec![node]));
        }
        if app.ui.tool != Tool::Places {
            app.queue(Action::Tool(Tool::Places));
        }
    }

    fn wait_for(&mut self, node: NodeId, want: Want) {
        let p = self.pending.get_or_insert(Pending {
            node,
            adds: Vec::new(),
            edit: None,
            start: 0,
        });
        match want {
            Want::Add(pos) => {
                p.adds.push(pos);
                p.edit = None;
            }
            Want::Edit(pos) => p.edit = Some(pos),
        }
    }

    pub fn start_edit(&mut self, app: &mut AppState, o: &Offer) {
        self.start(app, o.node, None);
    }

    pub fn start_add(&mut self, app: &mut AppState, o: &Offer) {
        self.start(app, o.node, o.ground.map(Want::Add));
    }

    pub fn start_edit_place(&mut self, app: &mut AppState, o: &Offer) {
        self.start(app, o.node, o.place.map(Want::Edit));
    }

    /// Forgets a click that waits when the user has left the tool or the node.
    pub fn check_pending(&mut self, app: &AppState) {
        let Some(p) = &mut self.pending else { return };
        let on = app.ui.tool == Tool::Places && app.selection.primary() == Some(p.node);
        if on {
            p.start = 0;
        } else if p.start == 0 {
            self.pending = None;
        } else {
            p.start -= 1;
        }
    }

    /// Does what waits, when the places are known.
    fn do_pending(&mut self, app: &mut AppState) {
        let Some(p) = &mut self.pending else { return };
        let edit = p.edit;
        if !p.adds.is_empty() {
            if self.can_keep() {
                let adds = self.pending.take().map(|p| p.adds).unwrap_or_default();
                let node = self.table.as_ref().map(|t| t.node);
                self.add_all(app, &adds);
                if let (Some(pos), Some(node)) = (edit, node) {
                    self.wait_for(node, Want::Edit(pos));
                }
            }
            return;
        }
        let m = edit.and_then(|pos| self.marks.iter().find(|m| m.pos.distance(pos) <= SAME_M));
        if let Some(m) = m.copied() {
            self.select(m.row.map_or(Selected::Free(m.pos), Selected::Row));
        } else if edit.is_some() && !self.fresh() {
            return;
        }
        self.pending = None;
    }

    /// A drag changes a place: the camera stays.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    fn turns(&self) -> bool {
        self.table.as_ref().is_some_and(|t| t.turns)
    }

    /// One frame: keys, pointer, then the marks.
    pub fn frame(&mut self, cx: &mut ToolCx<'_>) {
        self.queued = false;
        if let Err(e) = self.read(cx.app, cx.app.selection.primary()) {
            self.reset();
            self.message = Some(e);
            return;
        }
        self.message = None;
        if self.drag.is_none() && self.selected_mark().is_none() {
            self.deselect();
        }

        let delete =
            |i: &egui::InputState| i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace);
        if cx.keys && self.selected.is_some() && cx.ui.input(delete) {
            self.delete(cx.app);
            strip_queued(cx.app, is_node_delete);
        }
        self.arrows(cx);
        self.do_pending(cx.app);
        let chosen = self.selected_mark().filter(|m| !m.deleted());
        let turns = self.turns();
        let card = self.card_rect(cx.map.rect);
        self.ring = chosen.and_then(|m| Ring::of(cx, &m, turns, card, None));
        self.pointer(cx);
        self.draw(cx);
    }

    /// An arrow key selects the next mark in its direction, first the one nearest to the middle.
    fn arrows(&mut self, cx: &mut ToolCx<'_>) {
        const KEYS: [(Key, Vec2); 4] = [
            (Key::ArrowLeft, vec2(-1.0, 0.0)),
            (Key::ArrowRight, vec2(1.0, 0.0)),
            (Key::ArrowUp, vec2(0.0, -1.0)),
            (Key::ArrowDown, vec2(0.0, 1.0)),
        ];
        let pressed = |i: &mut egui::InputState| {
            let find = |k: &&(Key, Vec2)| i.consume_key(egui::Modifiers::NONE, k.0);
            KEYS.iter().find(find).map(|k| k.1)
        };
        if !cx.keys || self.drag.is_some() || cx.ui.ctx().memory(|m| m.focused().is_some()) {
            return;
        }
        let Some(way) = cx.ui.input_mut(pressed) else {
            return;
        };
        let view = cx.map.rect;
        let from = self.selected_mark().and_then(|m| cx.screen_of(m.pos));
        let mut points = Vec::with_capacity(self.marks.len());
        for m in &self.marks {
            let s = cx.screen_of(m.pos).filter(|s| view.contains(*s));
            points.push(s.map_or(Vec2::splat(f32::NAN), |s| s.to_vec2()));
        }
        let next = match from {
            Some(p) => next_in(&points, p.to_vec2(), way),
            None => nearest(&points, view.center().to_vec2()),
        };
        if let Some(m) = next.map(|i| self.marks[i]) {
            self.select(m.row.map_or(Selected::Free(m.pos), Selected::Row));
        }
    }

    fn pointer(&mut self, cx: &mut ToolCx<'_>) {
        let r = cx.response;
        let alt = cx.mods().alt;
        let start = cx.press_origin();
        let starts = r.drag_started_by(PointerButton::Primary) && !alt;
        let part = start.and_then(|p| self.ring.as_ref()?.part_at(p));
        if starts
            && let (Some(part), Some(start), Some(ring)) = (part, start, self.ring)
            && let Some(m) = self.selected_mark()
            && let Some((rows, Some(row))) = self.kept(cx.app, Some(&m))
        {
            let how = match part {
                Part::Turn => turn_under(cx, &m, start).map(|deg| How::Turn {
                    offset: m.turn - deg,
                }),
                Part::Size => Some(How::Size {
                    offset: ring.radius - start.distance(ring.middle),
                    people: m.people.unwrap_or(Kind::default().people()),
                }),
            };
            let mark = self.marks.iter().position(|o| *o == m);
            self.drag = mark.zip(how).map(|(mark, how)| Drag {
                rows,
                row,
                mark,
                moved: false,
                how,
                card: self.card_rect(cx.map.rect),
                sides: Some(ring.sides),
            });
        } else if starts
            && part.is_none()
            && let Some(start) = start
            && let Some(m) = self.mark_at(cx, start).filter(|m| !m.deleted())
            && let Some(ground) = cx.ground(start)
            && let Some((rows, Some(row))) = self.kept(cx.app, Some(&m))
        {
            self.select(m.row.map_or(Selected::Free(m.pos), Selected::Row));
            self.drag = self.marks.iter().position(|o| *o == m).map(|mark| Drag {
                rows,
                row,
                mark,
                moved: false,
                how: How::Move {
                    offset: m.pos - ground.truncate(),
                },
                card: None,
                sides: None,
            });
        }
        if let Some(mut d) = self.drag.take() {
            if r.dragged_by(PointerButton::Primary)
                && let Some(now) = r.interact_pointer_pos()
                && let Some(mut m) = self.marks.get(d.mark).copied()
            {
                let before = m;
                self.drag_to(cx, &mut m, d.how, now);
                d.moved |= m != before;
                self.marks[d.mark] = m;
                if m.row.is_none() {
                    self.selected = Some(Selected::Free(m.pos));
                }
                // the ring follows in this frame
                let turns = self.turns();
                self.ring = Ring::of(cx, &m, turns, d.card, d.sides);
            }
            let ends =
                r.drag_stopped_by(PointerButton::Primary) || !cx.ui.input(|i| i.pointer.any_down());
            if !ends {
                self.drag = Some(d);
            } else if let Some(m) = self.marks.get(d.mark).filter(|_| d.moved) {
                let row = &mut d.rows[d.row];
                let label = match d.how {
                    How::Move { .. } => {
                        row.pos = m.pos;
                        "Move settlement"
                    }
                    How::Turn { .. } => {
                        row.set_turn(m.turn);
                        "Turn settlement"
                    }
                    How::Size { .. } => {
                        row.what = m.what;
                        "Change size"
                    }
                };
                if self.commit(cx.app, label, d.rows) {
                    self.select(Selected::Row(d.row));
                } else {
                    self.seen = None;
                }
            }
        } else if r.clicked_by(PointerButton::Primary) && !alt {
            let p = r.interact_pointer_pos().unwrap_or_default();
            if self.ring.is_some_and(|ring| ring.part_at(p).is_some()) {
                // a click on a handle is no click on the ground
            } else if let Some(m) = self.mark_at(cx, p) {
                self.select(m.row.map_or(Selected::Free(m.pos), Selected::Row));
            } else if self.waits_at(cx, p) {
                // this place comes already
            } else if let Some(ground) = cx.ground(p) {
                self.add(cx.app, ground.truncate());
            }
        }
    }

    /// The mark `m` with the pointer at `now`.
    fn drag_to(&self, cx: &ToolCx<'_>, m: &mut Mark, how: How, now: Pos2) {
        match how {
            How::Move { offset } => {
                let pos = cx.ground(now).map(|g| g.truncate() + offset);
                let world = cx.app.doc.project.world.rect;
                m.pos = pos.filter(|p| world.contains(*p)).unwrap_or(m.pos);
            }
            How::Turn { offset } => {
                let deg = turn_under(cx, m, now).map(|deg| deg + offset);
                let step = if cx.mods().command { SNAP_DEG } else { 1.0 };
                m.turn = deg.map_or(m.turn, |d| whole_turn(snap(d, step)));
            }
            How::Size {
                offset,
                people: before,
            } => {
                if let Some(ring) = &self.ring {
                    let people = people_for(now.distance(ring.middle) + offset, before);
                    m.people = Some(people);
                    m.kind = Kind::of_people(people);
                    m.what = What::People(people);
                }
            }
        }
    }

    fn add(&mut self, app: &mut AppState, pos: DVec2) {
        if !app.doc.project.world.rect.contains(pos) {
            return;
        }
        match self.table.as_ref().map(|t| t.node) {
            // the click waits for the places
            Some(node) if !self.can_keep() => self.wait_for(node, Want::Add(pos)),
            _ => self.add_all(app, &[pos]),
        }
    }

    /// New places, each with its own undo step.
    fn add_all(&mut self, app: &mut AppState, places: &[DVec2]) {
        let Some((mut rows, _)) = self.kept(app, None) else {
            return;
        };
        for pos in places {
            rows.push(Row::new(*pos, self.next.0));
            if !self.commit(app, "Add settlement", rows.clone()) {
                return;
            }
            self.select(Selected::Row(rows.len() - 1));
        }
    }

    /// A new place waits under `p`.
    fn waits_at(&self, cx: &mut ToolCx<'_>, p: Pos2) -> bool {
        let adds = self.pending.iter().flat_map(|w| &w.adds);
        let mut points = adds.filter_map(|pos| cx.screen_of(*pos));
        points.any(|s| s.distance(p) <= REACH_PT)
    }

    fn draw(&mut self, cx: &mut ToolCx<'_>) {
        let label = self.table.as_ref().map_or("", |t| &t.label);
        let t = tokens(cx.ui.ctx());
        let painter = cx.painter();
        let at = cx.map.rect.min + vec2(12.0, 12.0);
        draw_tag(cx.ui, &painter, at, &format!("Editing: {label}"), t.text);
        let chosen = self.selected_mark();
        self.anchor = chosen.and_then(|m| cx.screen_of(m.pos));
        let mut seen = Vec::new();
        for (i, m) in self.marks.iter().enumerate() {
            if let Some(s) = cx.screen_of(m.pos).filter(|s| cx.map.rect.contains(*s)) {
                seen.push((i, m, s));
            }
        }
        let size = size_for(cx.map.rect.area(), seen.len());
        if let Some(d) = &self.drag
            && let Some(m) = self.marks.get(d.mark)
        {
            draw_outline(cx, m, self.turns());
        }
        let over = cx.hover();
        let hot = match (&self.drag, over) {
            (Some(d), _) => match d.how {
                How::Turn { .. } => Some(Part::Turn),
                How::Size { .. } => Some(Part::Size),
                How::Move { .. } => None,
            },
            (None, Some(p)) => self.ring.and_then(|r| r.part_at(p)),
            _ => None,
        };
        if self.drag.is_some() {
            cx.ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if hot.is_some()
            || (over.and_then(|p| self.mark_at(cx, p))).is_some_and(|m| !m.deleted())
        {
            cx.ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        for pos in self.pending.iter().flat_map(|p| &p.adds) {
            if let Some(s) = cx.screen_of(*pos) {
                draw_waiting(&painter, s);
            }
        }
        for (i, m, s) in seen {
            let chosen = chosen == Some(*m);
            if m.deleted() {
                draw_cross(&painter, s, if chosen { t.accent } else { t.error });
            } else {
                draw_place(&painter, s, m, size, chosen.then_some(t.accent));
            }
            let target = Rect::from_center_size(s, Vec2::splat(2.0 * REACH_PT));
            let name = format!("Place {}", i + 1);
            let entry = HitEntry::new(name, HitRole::Button, target).with_pane("viewport");
            HitRegistry::register(cx.ui.ctx(), entry);
        }
        // over the marks of other places: the handles are always in view
        if let Some(ring) = &self.ring {
            ring.draw(cx, hot);
        }
    }

    /// The place of the card in the viewport `rect`, while a place is selected.
    pub fn card_rect(&self, rect: Rect) -> Option<Rect> {
        let m = self.selected_mark()?;
        if let Some(d) = &self.drag {
            return d.card;
        }
        let anchor = self.anchor.filter(|a| rect.contains(*a))?;
        let reach = match m.deleted() {
            true => REACH_PT,
            false => Ring::reach(m.people.unwrap_or_default()),
        };
        Some(card::rect_beside(anchor, rect, reach, m.deleted()))
    }

    pub fn probe(&self) -> Value {
        let Some(t) = &self.table else {
            return json!({"message": self.message});
        };
        let count = |f: &dyn Fn(&Mark) -> bool| self.marks.iter().filter(|m| f(m)).count();
        json!({
            "node": t.node.0,
            "ready": self.fresh(),
            "places": count(&|m| !m.deleted()),
            "own": count(&|m| m.what.fixed_people().is_some()),
            "kept": count(&|m| m.row.is_some() && !m.deleted()),
            "deleted": count(&|m| m.deleted()),
            "in_water": count(&|m| m.in_water),
            "dragging": self.drag.is_some(),
            "waiting": self.pending.is_some(),
            "turns": t.turns,
            "selected": self.selected_mark().map(|m| json!({
                "row": m.row, "x": m.pos.x, "y": m.pos.y, "kind": m.kind.id(), "people": m.people,
                "can_feed": m.can_feed, "own": m.what.fixed_people().is_some(),
                "deleted": m.deleted(), "in_water": m.in_water, "turn": m.turn,
                "look": m.row.and_then(|r| t.rows.get(r)).map_or(0, Row::look),
            })),
        })
    }
}

/// The point that is nearest to `from`.
fn nearest(points: &[Vec2], from: Vec2) -> Option<usize> {
    best(points, |p| Some((p - from).length()))
}

/// The next point from `from` in the direction `way`: near, and not far to the side.
fn next_in(points: &[Vec2], from: Vec2, way: Vec2) -> Option<usize> {
    best(points, |p| {
        let d = p - from;
        let ahead = d.dot(way);
        let side = (d - way * ahead).length();
        (ahead > 1.0 && side <= 2.0 * ahead).then_some(ahead + 2.0 * side)
    })
}

/// The point with the lowest value. A point outside the view is not a number.
fn best(points: &[Vec2], value: impl Fn(Vec2) -> Option<f32>) -> Option<usize> {
    let valued = points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((i, value(*p)?)))
        .filter(|(_, v)| v.is_finite());
    valued.min_by(|a, b| a.1.total_cmp(&b.1)).map(|b| b.0)
}

/// The radius of a mark (points) and its color: a large place has a large, dark mark.
fn look(k: Kind) -> (f32, Color32) {
    match k {
        Kind::Hamlet => (4.5, Color32::from_rgb(232, 178, 92)),
        Kind::Village => (6.0, Color32::from_rgb(224, 132, 62)),
        Kind::Town => (8.0, Color32::from_rgb(196, 72, 48)),
        Kind::City => (10.5, Color32::from_rgb(140, 32, 44)),
    }
}

/// The size of the marks, as a share of the full size: many marks in the view are smaller, so that
/// they do not cover the map.
fn size_for(area: f32, marks: usize) -> f32 {
    // points from mark to mark at which the marks still have their full size
    const ROOM: f32 = 32.0;
    let room = (area / marks.max(1) as f32).sqrt();
    (room / ROOM).clamp(0.4, 1.0)
}

/// A disc with a white rim; a place with people from the user has a ring around it.
fn draw_place(painter: &egui::Painter, s: Pos2, m: &Mark, size: f32, chosen: Option<Color32>) {
    let (radius, color) = look(m.kind);
    let radius = radius * size;
    painter.circle(
        s,
        radius + size,
        color,
        Stroke::new(1.5 * size, Color32::WHITE),
    );
    painter.circle_stroke(
        s,
        radius + 2.2 * size,
        Stroke::new(1.0, Color32::from_black_alpha(150)),
    );
    if m.what.fixed_people().is_some() {
        painter.circle_stroke(
            s,
            radius + 5.0,
            Stroke::new(3.5, Color32::from_black_alpha(150)),
        );
        painter.circle_stroke(s, radius + 5.0, Stroke::new(2.0, Color32::WHITE));
    }
    if let Some(accent) = chosen {
        painter.circle_stroke(s, radius + 8.5, Stroke::new(2.5, accent));
    }
}

/// A new place that waits for the result: a ring without a disc.
fn draw_waiting(painter: &egui::Painter, s: Pos2) {
    let ring: Vec<Pos2> = (0..=24)
        .map(|k| s + Vec2::angled(std::f32::consts::TAU * k as f32 / 24.0) * 9.0)
        .collect();
    let dark = Color32::from_black_alpha(150);
    for (wide, color) in [(4.0, dark), (2.0, Color32::WHITE)] {
        painter.extend(egui::Shape::dashed_line(
            &ring,
            Stroke::new(wide, color),
            4.0,
            3.0,
        ));
    }
}

/// The turn (degrees) of the direction from the place to the ground at `p`, as the handle shows it.
fn turn_under(cx: &ToolCx<'_>, m: &Mark, p: Pos2) -> Option<f64> {
    let z = cx.ground_z(m.pos);
    let way = cx.map.on_plane(p, z)? - m.pos;
    (way.length() > 1e-9).then(|| turn_of(way))
}

fn draw_cross(painter: &egui::Painter, s: Pos2, color: Color32) {
    for (width, color) in [(4.0, Color32::from_black_alpha(150)), (2.0, color)] {
        for d in [vec2(5.0, 5.0), vec2(5.0, -5.0)] {
            painter.line_segment([s - d, s + d], Stroke::new(width, color));
        }
    }
}

impl ToolOptions for PlacesTool {
    fn title(&self) -> &str {
        "Places"
    }
    fn ui(&mut self, ui: &mut Ui) {
        let kind = match self.next.0 {
            What::Kind(k) => k.label().to_lowercase(),
            _ => "place".to_string(),
        };
        let text = match &self.message {
            Some(m) => m.clone(),
            None => format!("Click the map to add a {kind}. Drag a settlement to move it."),
        };
        let color = tokens(ui.ctx()).text_secondary;
        controls::label(ui, TextRole::Caption.rich(&text).color(color));
    }
}

#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod tests;
