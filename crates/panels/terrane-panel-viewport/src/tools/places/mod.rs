//! Places tool: villages, towns and cities by hand (the table My places of Settlements).
//!
//! | Gesture | Effect |
//! |---|---|
//! | click on free ground | add a place of the last kind |
//! | click on a place | select it: the card shows its kind and its people |
//! | drag a place | move it |
//! | arrow keys | select the next place in this direction |
//! | Delete | delete the selected place |
//! | Escape | deselect; with nothing selected the tool ends |
//!
//! The marks are the places of the present year. A place with a number of people from the user has
//! a ring; the others grow by themselves. Every edit first writes all places of the present year
//! to the table ([`rows::keep`]), then it changes one row, so the other places stay where they
//! are. Both together are one undo step.

mod card;
pub mod rows;

use egui::{Color32, Key, PointerButton, Pos2, Rect, Stroke, Ui, Vec2, vec2};
use glam::DVec2;
use serde_json::{Value, json};
use terrane_app_core::action::{Action, Tool, is_places_table};
use terrane_app_core::engine_bridge::node_signature;
use terrane_app_core::state::AppState;
use terrane_core::data::Data;
use terrane_core::graph::{NodeId, PortRef};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls;
use terrane_ui_kit::theme::tokens;

use crate::options_bar::ToolOptions;
use crate::tools::transform::{
    ToolCx, draw_tag, find_target, is_node_delete, register_handle, set_param, strip_queued,
};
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

#[derive(Clone, Debug)]
struct Drag {
    /// The rows at the start, with all places kept.
    rows: Vec<Row>,
    row: usize,
    /// The mark that moves. The place is stored once, at the end of the drag.
    mark: usize,
    moved: bool,
    /// From the ground under the pointer to the place.
    offset: DVec2,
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

/// The output that the tool needs from the engine, while the tool is on.
pub fn wanted_output(app: &AppState) -> Option<PortRef> {
    let on = app.ui.tool == Tool::Places;
    // in every frame: without a copy of the table
    let id = on.then(|| app.selection.primary()).flatten()?;
    let spec = app
        .registry()
        .spec(&app.doc.project.graph.nodes.get(&id)?.type_id)?;
    let has_table = spec.params.iter().any(|p| is_places_table(&p.kind));
    has_table.then(|| PortRef::new(id, PLACES_PORT))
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
        self.marks.clear();
        self.table = None;
        self.result = None;
        self.seen = None;
    }

    fn deselect(&mut self) {
        self.selected = None;
        self.typed = None;
        if self.drag.take().is_some() {
            // the mark goes back
            self.seen = None;
        }
    }

    /// Escape: deselect. `true` when there was a selection.
    pub fn escape(&mut self) -> bool {
        let had = self.selected.is_some();
        self.deselect();
        had
    }

    fn select(&mut self, s: Selected) {
        if self.selected != Some(s) {
            self.typed = None;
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

    fn mark_at(&self, cx: &mut ToolCx<'_>, p: Pos2) -> Option<Mark> {
        let mut best: Option<(f32, Mark)> = None;
        for m in &self.marks {
            let Some(s) = cx.screen_of(m.pos) else {
                continue;
            };
            let d = s.distance(p);
            if d <= REACH_PT && best.is_none_or(|b| d < b.0) {
                best = Some((d, *m));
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

    /// The rows with all places of the present year, and the row of the place `m`.
    fn kept(&self, app: &mut AppState, m: Option<&Mark>) -> Option<(Vec<Row>, Option<usize>)> {
        let t = self.table.as_ref()?;
        if let Some(result) = self.result.as_ref().filter(|_| self.fresh()) {
            let (rows, new_index) = rows::keep(&t.rows, &result.points, t.kept_year);
            let row = m.and_then(|m| m.point.or_else(|| Some(new_index[m.row?])));
            return Some((rows, row));
        }
        // the edit before this one kept all places; else their positions are not known yet
        if self.result.is_none() || self.marks.iter().any(|m| m.row.is_none()) {
            let text = "The places are not ready. Try again in a moment.";
            app.toast(terrane_ui_kit::tokens::Status::Info, text);
            return None;
        }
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
        true
    }

    /// Change what the selected place is.
    fn change(&mut self, app: &mut AppState, label: &str, what: What) {
        let Some(m) = self.selected_mark().filter(|m| m.what != what) else {
            return;
        };
        let Some((mut rows, Some(i))) = self.kept(app, Some(&m)) else {
            return;
        };
        rows[i].what = what;
        if self.commit(app, label, rows) {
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
            "Allow places here"
        } else {
            "Delete place"
        };
        if self.commit(app, label, rows) {
            self.deselect();
        }
    }

    /// Read the setting and the result again when one of them is new.
    fn read(&mut self, app: &AppState) -> std::result::Result<(), String> {
        let latest = app.bridge.latest();
        let seen = (
            app.doc.revision(),
            app.selection.primary(),
            latest.map_or(0, |l| l.generation),
        );
        // a mark that moves stays, also when a new result arrives
        let same = self.seen == Some(seen) || self.drag.is_some();
        if same && self.table.is_some() {
            return Ok(());
        }
        let t = find_target(app, Tool::Places)?;
        if self.table.as_ref().is_some_and(|old| old.node != t.node) {
            self.reset();
        }
        let years = t.params.float(YEARS).unwrap_or(0.0);
        let year = (years / STEP_YEARS).floor() * STEP_YEARS;
        let only_mine = t.params.choice(COME_FROM).is_ok_and(|v| v == ONLY_MINE);
        let rows = rows::read(&t.value);
        let table = Table {
            node: t.node,
            label: t.label,
            param: t.spec.id,
            max_rows: rows::max_rows(&t.spec.kind),
            kept_year: rows::kept_year(&rows, year, only_mine),
            rows,
            year,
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

    /// One frame: keys, pointer, then the marks.
    pub fn frame(&mut self, cx: &mut ToolCx<'_>) {
        if let Err(e) = self.read(cx.app) {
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
        if r.drag_started_by(PointerButton::Primary)
            && !alt
            && let Some(start) = cx.press_origin()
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
                offset: m.pos - ground.truncate(),
            });
        }
        if let Some(mut d) = self.drag.take() {
            if r.dragged_by(PointerButton::Primary)
                && let Some(now) = r.interact_pointer_pos()
                && let Some(ground) = cx.ground(now)
            {
                let pos = ground.truncate() + d.offset;
                if cx.app.doc.project.world.rect.contains(pos)
                    && let Some(m) = self.marks.get_mut(d.mark)
                {
                    d.moved |= m.pos != pos;
                    m.pos = pos;
                    if m.row.is_none() {
                        self.selected = Some(Selected::Free(pos));
                    }
                }
            }
            let ends =
                r.drag_stopped_by(PointerButton::Primary) || !cx.ui.input(|i| i.pointer.any_down());
            if !ends {
                self.drag = Some(d);
            } else if let Some(m) = self.marks.get(d.mark).filter(|_| d.moved) {
                d.rows[d.row].pos = m.pos;
                if self.commit(cx.app, "Move place", d.rows) {
                    self.select(Selected::Row(d.row));
                } else {
                    self.seen = None;
                }
            }
        } else if r.clicked_by(PointerButton::Primary) && !alt {
            let p = r.interact_pointer_pos().unwrap_or_default();
            if let Some(m) = self.mark_at(cx, p) {
                self.select(m.row.map_or(Selected::Free(m.pos), Selected::Row));
            } else if let Some(ground) = cx.ground(p) {
                self.add(cx.app, ground.truncate());
            }
        }
    }

    fn add(&mut self, app: &mut AppState, pos: DVec2) {
        if !app.doc.project.world.rect.contains(pos) {
            return;
        }
        let Some((mut rows, _)) = self.kept(app, None) else {
            return;
        };
        rows.push(Row::new(pos, self.next.0));
        let last = rows.len() - 1;
        if self.commit(app, "Add place", rows) {
            self.select(Selected::Row(last));
        }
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
        for (i, m, s) in seen {
            let chosen = chosen == Some(*m);
            if m.deleted() {
                draw_cross(&painter, s, if chosen { t.accent } else { t.error });
            } else {
                draw_place(&painter, s, m, size, chosen.then_some(t.accent));
            }
            register_handle(cx.ui, format!("Place {}", i + 1), s);
        }
    }

    /// The place of the card in the viewport `rect`, while a place is selected.
    pub fn card_rect(&self, rect: Rect) -> Option<Rect> {
        let deleted = self.selected_mark()?.deleted();
        let quiet = self.drag.is_none();
        let anchor = self.anchor.filter(|a| quiet && rect.contains(*a))?;
        Some(card::rect_beside(anchor, rect, deleted))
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
            "selected": self.selected_mark().map(|m| json!({
                "x": m.pos.x, "y": m.pos.y, "kind": m.kind.id(), "people": m.people,
                "can_feed": m.can_feed, "own": m.what.fixed_people().is_some(),
                "deleted": m.deleted(), "in_water": m.in_water,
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
            None => format!("Click the map to add a {kind}. Drag a place to move it."),
        };
        let color = tokens(ui.ctx()).text_secondary;
        controls::label(ui, TextRole::Caption.rich(&text).color(color));
    }
}

#[cfg(test)]
mod tests;
