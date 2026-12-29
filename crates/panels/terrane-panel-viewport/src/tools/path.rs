//! Path tool (plan 4 "Viewport tools": Path; add, insert, move, delete knots, Bezier handles,
//! closed toggle, per-knot width/elevation/strength; road segments over the grade limit drawn in
//! a warning colour with a pattern). Owner: A8.
//!
//! The tool edits the first `Paths` parameter of the selected node. Gestures:
//!
//! | Gesture | Effect |
//! |---|---|
//! | click on the ground | add a knot at the end of the current curve (a new curve after Enter) |
//! | Shift + click | insert a knot into the nearest segment of the current curve |
//! | click on a knot | select it (and its curve) |
//! | drag a knot | move it |
//! | Ctrl + drag a knot | pull out both Bezier handles (mirrored) |
//! | drag a handle | move it; the other one mirrors unless the knot is a corner |
//! | Delete | delete the selected knot |
//! | Enter | finish the curve (the next click starts a new one) |
//! | Escape | deselect the knot; with nothing selected the tool ends |
//!
//! With Snap on (the default) knots land on the terrain under the pointer (a pick through the
//! backend); with Snap off they move in the horizontal plane of the knot. Every gesture is one
//! undo step. The grade of a segment is its rise (knot elevations, else the terrain heights at
//! the knots) over its length; above the `max_grade` of the node or of a node it feeds the
//! segment is drawn dashed in the warning colour.

use egui::{Color32, Key, Modifiers, PointerButton, Pos2, Rect, Stroke, Ui, vec2};
use glam::DVec2;
use serde_json::{Value, json};
use terrane_app_core::action::{Action, Tool};
use terrane_app_core::state::AppState;
use terrane_core::graph::NodeId;
use terrane_core::params::{ParamKind, ParamValue};
use terrane_core::paths::{Knot, PathCurve, PathSet, draw_tolerance};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls::{self, Button};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{DataKind, metrics};

use crate::options_bar::ToolOptions;
use crate::tools::transform::{
    GRAB_PT, ToolCx, draw_dashed, draw_polyline, draw_tag, find_target, fmt_m, is_node_delete,
    register_handle, set_param, strip_queued,
};

/// The parameter id the grade limit is read from (percent).
pub const GRADE_PARAM: &str = "max_grade";

/// The knot index after which a point is inserted: the segment nearest to `p` (by knot
/// positions; a closed curve includes its closing segment). `None` with fewer than two knots.
pub fn insert_index(c: &PathCurve, p: DVec2) -> Option<usize> {
    let n = c.knots.len();
    if n < 2 {
        return None;
    }
    let segs = if c.closed { n } else { n - 1 };
    let mut best = (f64::INFINITY, 0usize);
    for i in 0..segs {
        let (a, b) = (c.knots[i].pos, c.knots[(i + 1) % n].pos);
        let ab = b - a;
        let t = if ab.length_squared() > 0.0 {
            ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let d = (a + ab * t).distance(p);
        if d < best.0 {
            best = (d, i);
        }
    }
    Some(best.1 + 1)
}

/// A knot inserted at `p` between two neighbours: width and strength the mean of theirs.
pub fn knot_between(c: &PathCurve, at: usize, p: DVec2) -> Knot {
    let n = c.knots.len();
    let mut k = Knot::at(p);
    if n > 0 {
        let a = c.knots[(at + n - 1) % n];
        let b = c.knots[at % n];
        k.width = (a.width + b.width) * 0.5;
        k.strength = (a.strength + b.strength) * 0.5;
        k.attrs = a.attrs;
    }
    k
}

/// Length of the segment from knot `i` to the next one (Bezier, flattened at `tol` metres).
pub fn segment_length(c: &PathCurve, i: usize, tol: f64) -> Option<f64> {
    let n = c.knots.len();
    if n < 2 || i >= n || (i + 1 >= n && !c.closed) {
        return None;
    }
    let seg = PathCurve {
        knots: vec![c.knots[i % n], c.knots[(i + 1) % n]],
        closed: false,
        kind: c.kind,
    };
    Some(seg.length(tol))
}

/// The grade of a segment in percent: rise over length.
pub fn grade_pct(rise: f64, length: f64) -> f64 {
    if length > 1e-9 {
        rise.abs() / length * 100.0
    } else {
        0.0
    }
}

/// The grade limit in percent for paths of `node`: its own `max_grade`, else that of the first
/// node it feeds directly.
pub fn grade_limit(app: &AppState, node: NodeId) -> Option<f64> {
    let g = &app.doc.project.graph;
    let read = |id: NodeId| -> Option<f64> {
        let n = g.nodes.get(&id)?;
        let spec = app.registry().spec(&n.type_id)?;
        let ps = spec.params.iter().find(|p| p.id == GRADE_PARAM)?;
        match n.params.get(ps.id).cloned().unwrap_or(ps.default_value()) {
            ParamValue::Float(v) => Some(v),
            _ => None,
        }
    };
    read(node).or_else(|| {
        g.edges
            .iter()
            .filter(|e| e.from.node == node)
            .find_map(|e| read(e.to.node))
    })
}

/// What a drag of the path tool moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grab {
    Knot,
    HandleIn,
    HandleOut,
    /// Pull both handles out of a knot.
    Pull,
}

#[derive(Clone, Debug)]
struct PathDrag {
    grab: Grab,
    node: NodeId,
    param: &'static str,
    curve: usize,
    knot: usize,
    start: PathSet,
    /// Height of the plane the knot moves in without snap.
    z: f64,
    /// Offset of the pointer's ground point from the knot.
    offset: DVec2,
}

/// The segment card (bottom right) of the selected knot.
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentInfo {
    pub from: usize,
    pub to: usize,
    pub length: f64,
    pub rise: f64,
    pub grade: f64,
    pub limit: Option<f64>,
}

/// The Path tool.
#[derive(Debug)]
pub struct PathTool {
    /// Knots land on the terrain.
    pub snap: bool,
    curve: usize,
    knot: Option<usize>,
    /// Enter was pressed: the next click starts a new curve.
    finished: bool,
    drag: Option<PathDrag>,
    // bar state
    closed_pick: Option<bool>,
    attr_edit: Option<(&'static str, f64)>,
    new_curve: bool,
    shown: Option<(NodeId, PathSet, Option<bool>)>,
    segment: Option<SegmentInfo>,
    message: Option<String>,
    label: String,
}

impl Default for PathTool {
    fn default() -> Self {
        Self {
            snap: true,
            curve: 0,
            knot: None,
            finished: false,
            drag: None,
            closed_pick: None,
            attr_edit: None,
            new_curve: false,
            shown: None,
            segment: None,
            message: None,
            label: String::new(),
        }
    }
}

fn paths_of(v: &ParamValue) -> PathSet {
    match v {
        ParamValue::Paths(p) => p.clone(),
        _ => PathSet::default(),
    }
}

impl PathTool {
    /// Forget the selection (tool switched).
    pub fn reset(&mut self) {
        self.drag = None;
        self.knot = None;
        self.finished = false;
    }

    /// Escape: deselect a knot. `true` when it did.
    pub fn escape(&mut self) -> bool {
        if self.knot.is_some() || self.drag.is_some() {
            self.knot = None;
            self.drag = None;
            true
        } else {
            false
        }
    }

    fn knot_screen(cx: &mut ToolCx<'_>, k: &Knot) -> Option<Pos2> {
        cx.screen_of(k.pos)
    }

    /// The knot or handle under `p`: (curve, knot, grab).
    fn hit(&self, cx: &mut ToolCx<'_>, set: &PathSet, p: Pos2) -> Option<(usize, usize, Grab)> {
        // handles of the selected knot first
        if let Some(k) = self.knot
            && let Some(kn) = set.paths.get(self.curve).and_then(|c| c.knots.get(k))
        {
            for (h, g) in [
                (kn.handle_in, Grab::HandleIn),
                (kn.handle_out, Grab::HandleOut),
            ] {
                if h != DVec2::ZERO
                    && let Some(s) = cx.screen_of(kn.pos + h)
                    && s.distance(p) <= GRAB_PT
                {
                    return Some((self.curve, k, g));
                }
            }
        }
        let mut best: Option<(f32, usize, usize)> = None;
        for (ci, c) in set.paths.iter().enumerate() {
            for (ki, k) in c.knots.iter().enumerate() {
                if let Some(s) = Self::knot_screen(cx, k) {
                    let d = s.distance(p);
                    if d <= GRAB_PT && best.is_none_or(|b| d < b.0) {
                        best = Some((d, ci, ki));
                    }
                }
            }
        }
        best.map(|(_, c, k)| (c, k, Grab::Knot))
    }

    fn place(&self, cx: &ToolCx<'_>, p: Pos2, z: f64) -> Option<DVec2> {
        if self.snap {
            cx.ground(p).map(|g| g.truncate())
        } else {
            cx.map.on_plane(p, z)
        }
    }

    /// One frame: keys, pointer, then the overlay.
    pub fn frame(&mut self, cx: &mut ToolCx<'_>) {
        let t = match find_target(cx.app, Tool::Path) {
            Ok(t) => t,
            Err(e) => {
                self.message = Some(e);
                self.shown = None;
                self.drag = None;
                return;
            }
        };
        self.message = None;
        self.label = t.label.clone();
        let forced = match t.spec.kind {
            ParamKind::Paths { closed, .. } => closed,
            _ => None,
        };
        let set = paths_of(&t.value);
        if self.shown.as_ref().is_some_and(|s| s.0 != t.node) {
            self.reset();
            self.curve = 0;
        }
        self.curve = self.curve.min(set.paths.len().saturating_sub(1));
        if let Some(k) = self.knot
            && set.paths.get(self.curve).is_none_or(|c| k >= c.knots.len())
        {
            self.knot = None;
        }
        let node = t.node;
        let param = t.spec.id;
        let commit = |cx: &mut ToolCx<'_>, label: &str, s: PathSet, key: Option<String>| {
            cx.commit(set_param(label, node, param, ParamValue::Paths(s)), key);
        };

        // keys
        if cx.keys {
            let (del, enter) = cx.ui.input(|i| {
                (
                    i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
                    i.key_pressed(Key::Enter),
                )
            });
            if del && let Some(k) = self.knot {
                let mut s = set.clone();
                if let Some(c) = s.paths.get_mut(self.curve) {
                    c.knots.remove(k);
                    if c.knots.is_empty() {
                        s.paths.remove(self.curve);
                        self.curve = self.curve.saturating_sub(1);
                        self.knot = None;
                    } else {
                        self.knot = Some(k.saturating_sub(1).min(c.knots.len() - 1));
                    }
                }
                commit(cx, "Delete knot", s, None);
                strip_queued(cx.app, is_node_delete);
            }
            if enter {
                self.finished = true;
                self.knot = None;
            }
        }

        // pointer
        let r = cx.response;
        let alt = cx.mods().alt;
        if r.drag_started_by(PointerButton::Primary) && !alt {
            let start = cx.press_origin().unwrap_or_default();
            let mods = cx.mods();
            if let Some((ci, ki, grab)) = self.hit(cx, &set, start)
                && let Some(kn) = set.paths.get(ci).and_then(|c| c.knots.get(ki)).copied()
            {
                let grab = if grab == Grab::Knot && (mods.ctrl || mods.command) {
                    Grab::Pull
                } else {
                    grab
                };
                let z = cx.drape(kn.pos).z;
                let offset = match grab {
                    Grab::Knot => self.place(cx, start, z).map_or(DVec2::ZERO, |g| kn.pos - g),
                    _ => DVec2::ZERO,
                };
                self.curve = ci;
                self.knot = Some(ki);
                self.drag = Some(PathDrag {
                    grab,
                    node,
                    param,
                    curve: ci,
                    knot: ki,
                    start: set.clone(),
                    z,
                    offset,
                });
            }
        }
        if let Some(d) = self.drag.clone() {
            if r.dragged_by(PointerButton::Primary)
                && let Some(now) = r.interact_pointer_pos()
                && let Some(g) = self.place(cx, now, d.z)
            {
                let mut s = d.start.clone();
                if let Some(k) = s
                    .paths
                    .get_mut(d.curve)
                    .and_then(|c| c.knots.get_mut(d.knot))
                {
                    match d.grab {
                        Grab::Knot => k.pos = g + d.offset,
                        Grab::HandleIn => {
                            k.handle_in = g - k.pos;
                            if !k.corner {
                                k.handle_out = -k.handle_in;
                            }
                        }
                        Grab::HandleOut | Grab::Pull => {
                            k.handle_out = g - k.pos;
                            if !k.corner || d.grab == Grab::Pull {
                                k.handle_in = -k.handle_out;
                            }
                        }
                    }
                }
                if s != set {
                    let label = match d.grab {
                        Grab::Knot => "Move knot",
                        _ => "Move handle",
                    };
                    commit(cx, label, s, Some(format!("path/{}/{}", d.node.0, d.param)));
                }
            }
            if r.drag_stopped_by(PointerButton::Primary) || !cx.ui.input(|i| i.pointer.any_down()) {
                self.drag = None;
                cx.app.queue(Action::EndGesture);
            }
        } else if r.clicked_by(PointerButton::Primary) && !alt {
            let p = r.interact_pointer_pos().unwrap_or_default();
            let shift = cx.mods().shift;
            if let Some((ci, ki, _)) = self.hit(cx, &set, p) {
                self.curve = ci;
                self.knot = Some(ki);
                self.finished = false;
            } else if let Some(g) = self.place(cx, p, cx.fallback_z) {
                let mut s = set.clone();
                let closed = forced.unwrap_or(false);
                let label;
                let cur = (!self.finished).then_some(self.curve);
                match cur.and_then(|c| s.paths.get_mut(c)) {
                    Some(c) if shift && c.knots.len() >= 2 => {
                        let at = insert_index(c, g).unwrap_or(c.knots.len());
                        let k = knot_between(c, at, g);
                        c.knots.insert(at.min(c.knots.len()), k);
                        self.knot = Some(at.min(c.knots.len() - 1));
                        label = "Insert knot";
                    }
                    Some(c) => {
                        let mut k = Knot::at(g);
                        if let Some(last) = c.knots.last() {
                            k.width = last.width;
                            k.strength = last.strength;
                            k.attrs = last.attrs;
                        }
                        c.knots.push(k);
                        self.knot = Some(c.knots.len() - 1);
                        label = "Add knot";
                    }
                    None => {
                        s.paths.push(PathCurve {
                            knots: vec![Knot::at(g)],
                            closed,
                            kind: Default::default(),
                        });
                        self.curve = s.paths.len() - 1;
                        self.knot = Some(0);
                        self.finished = false;
                        label = "Add knot";
                    }
                }
                commit(cx, label, s, None);
            }
        }

        // segment info and probe
        let limit = grade_limit(cx.app, node);
        self.segment = self.knot.and_then(|k| {
            let c = set.paths.get(self.curve)?;
            let n = c.knots.len();
            let at = cx.drape(c.knots.get(k)?.pos);
            let tol = draw_tolerance(cx.map.metres_per_point(at));
            let length = segment_length(c, k, tol)?;
            let z = |cx: &mut ToolCx<'_>, kn: &Knot| {
                kn.elevation
                    .map(f64::from)
                    .or_else(|| cx.real_height(kn.pos))
                    .unwrap_or(0.0)
            };
            let rise = z(cx, &c.knots[(k + 1) % n]) - z(cx, &c.knots[k]);
            Some(SegmentInfo {
                from: k + 1,
                to: (k + 1) % n + 1,
                length,
                rise,
                grade: grade_pct(rise, length),
                limit,
            })
        });
        self.shown = Some((node, set.clone(), forced));
        self.draw(cx, &set, limit);
    }

    fn draw(&mut self, cx: &mut ToolCx<'_>, set: &PathSet, limit: Option<f64>) {
        let t = tokens(cx.ui.ctx());
        let painter = cx.painter();
        let path_col = t.kind_color(DataKind::Path);
        draw_tag(
            cx.ui,
            &painter,
            cx.map.rect.min + vec2(12.0, 12.0),
            &format!("Editing: {}", self.label),
            path_col,
        );
        let mpp = cx
            .map
            .metres_per_point(glam::DVec3::from_array(cx.map.camera.pivot));
        let tol = draw_tolerance(mpp * 2.0);
        for (ci, c) in set.paths.iter().enumerate() {
            let sel = ci == self.curve;
            let col = if sel {
                path_col
            } else {
                path_col.gamma_multiply(0.55)
            };
            let n = c.knots.len();
            let segs = if c.closed { n } else { n.saturating_sub(1) };
            for i in 0..segs {
                let seg = PathCurve {
                    knots: vec![c.knots[i], c.knots[(i + 1) % n]],
                    closed: false,
                    kind: c.kind,
                };
                let pts: Vec<Option<Pos2>> = seg
                    .flatten(tol)
                    .into_iter()
                    .map(|p| cx.screen_of(p))
                    .collect();
                let over = limit.is_some_and(|lim| {
                    let z = |cx: &mut ToolCx<'_>, kn: &Knot| {
                        kn.elevation
                            .map(f64::from)
                            .or_else(|| cx.real_height(kn.pos))
                            .unwrap_or(0.0)
                    };
                    let rise = z(cx, &c.knots[(i + 1) % n]) - z(cx, &c.knots[i]);
                    let len = segment_length(c, i, tol.max(0.5)).unwrap_or(0.0);
                    grade_pct(rise, len) > lim
                });
                if over {
                    let flat: Vec<Pos2> = pts.iter().flatten().copied().collect();
                    draw_polyline(
                        &painter,
                        &pts,
                        Stroke::new(4.0, t.warn.gamma_multiply(0.35)),
                    );
                    draw_dashed(&painter, &flat, Stroke::new(2.5, t.warn), 8.0, 5.0);
                } else {
                    draw_polyline(&painter, &pts, Stroke::new(1.0, Color32::BLACK));
                    draw_polyline(
                        &painter,
                        &pts,
                        Stroke::new(if sel { 2.0 } else { 1.5 }, col),
                    );
                }
            }
            for (ki, k) in c.knots.iter().enumerate() {
                let Some(s) = cx.screen_of(k.pos) else {
                    continue;
                };
                let selected = sel && self.knot == Some(ki);
                if selected {
                    for h in [k.handle_in, k.handle_out] {
                        if h != DVec2::ZERO
                            && let Some(hs) = cx.screen_of(k.pos + h)
                        {
                            painter.line_segment([s, hs], Stroke::new(1.0, t.text_secondary));
                            painter.rect_filled(
                                Rect::from_center_size(hs, vec2(7.0, 7.0)),
                                1.0,
                                t.text,
                            );
                        }
                    }
                    painter.circle(s, 6.0, t.accent, Stroke::new(1.5, Color32::WHITE));
                } else {
                    painter.circle(s, 4.5, t.card, Stroke::new(1.5, col));
                }
                if sel {
                    if cx.map.rect.contains(s) {
                        register_handle(cx.ui, format!("Knot {}", ki + 1), s);
                    }
                    painter.text(
                        s + vec2(8.0, -8.0),
                        egui::Align2::LEFT_BOTTOM,
                        (ki + 1).to_string(),
                        TextRole::Caption.font(),
                        t.text,
                    );
                }
            }
        }
    }

    /// The place of the segment card in the viewport `rect`, while it is shown.
    pub fn card_rect(&self, rect: Rect) -> Option<Rect> {
        let s = self.segment.as_ref()?;
        let over = s.limit.is_some_and(|l| s.grade > l);
        Some(Rect::from_min_size(
            rect.max - vec2(212.0, 150.0),
            vec2(200.0, if over { 96.0 } else { 84.0 }),
        ))
    }

    /// The segment card at the bottom right of the viewport.
    pub fn card(&self, ui: &mut Ui, rect: Rect) {
        let (Some(s), Some(r)) = (&self.segment, self.card_rect(rect)) else {
            return;
        };
        let t = tokens(ui.ctx());
        let over = s.limit.is_some_and(|l| s.grade > l);
        let painter = ui.painter_at(rect);
        painter.rect(
            r,
            metrics::RADIUS_SURFACE as f32,
            t.card,
            Stroke::new(metrics::BORDER, t.control_border),
            egui::StrokeKind::Inside,
        );
        let mut y = r.min.y + 8.0;
        let mut row = |left: &str, right: &str, color: Color32| {
            painter.text(
                Pos2::new(r.min.x + 10.0, y),
                egui::Align2::LEFT_TOP,
                left,
                TextRole::Caption.font(),
                t.text_secondary,
            );
            painter.text(
                Pos2::new(r.max.x - 10.0, y),
                egui::Align2::RIGHT_TOP,
                right,
                TextRole::Caption.font(),
                color,
            );
            y += 18.0;
        };
        row(&format!("Segment {} to {}", s.from, s.to), "", t.text);
        row("Length", &format!("{} m", fmt_m(s.length)), t.text);
        row("Rise", &format!("{} m", fmt_m(s.rise)), t.text);
        let g = match s.limit {
            Some(l) => format!("{:.0} % \u{b7} limit {:.0} %", s.grade, l),
            None => format!("{:.0} %", s.grade),
        };
        row("Grade", &g, if over { t.warn } else { t.text });
        if over {
            row("Over the grade limit", "", t.warn);
        }
        terrane_ui_kit::hit::HitRegistry::register(
            ui.ctx(),
            terrane_ui_kit::hit::HitEntry::new(
                "Segment card",
                terrane_ui_kit::hit::HitRole::Label,
                r,
            )
            .with_value(format!("{} to {}", s.from, s.to))
            .with_pane("viewport"),
        );
    }

    /// Apply the bar's choices (closed toggle, knot attributes, new curve).
    pub fn after_bar(&mut self, app: &mut AppState) {
        if std::mem::take(&mut self.new_curve) {
            self.finished = true;
            self.knot = None;
        }
        let closed = self.closed_pick.take();
        let attr = self.attr_edit.take();
        if closed.is_none() && attr.is_none() {
            return;
        }
        let Ok(t) = find_target(app, Tool::Path) else {
            return;
        };
        let mut s = paths_of(&t.value);
        let Some(c) = s.paths.get_mut(self.curve) else {
            return;
        };
        let mut label = "Close path";
        if let Some(b) = closed {
            c.closed = b;
            if !b {
                label = "Open path";
            }
        }
        let mut key = None;
        if let Some((name, v)) = attr
            && let Some(k) = self.knot.and_then(|k| c.knots.get_mut(k))
        {
            match name {
                "width" => k.width = v.max(0.0) as f32,
                "strength" => k.strength = v.max(0.0) as f32,
                _ => {
                    k.elevation = v.is_finite().then_some(v as f32);
                }
            }
            label = "Set knot";
            key = Some(format!("pathattr/{}/{name}", t.node.0));
        }
        let mut tx = set_param(label, t.node, t.spec.id, ParamValue::Paths(s));
        if let Some(k) = key {
            tx = tx.coalescing(k);
        }
        app.queue(Action::Apply(tx));
    }

    pub fn probe(&self) -> Value {
        let Some((node, set, forced)) = &self.shown else {
            return json!({"message": self.message});
        };
        json!({
            "node": node.0,
            "curves": set.paths.len(),
            "knots": set.paths.iter().map(|c| c.knots.len()).collect::<Vec<_>>(),
            "closed": set.paths.iter().map(|c| c.closed).collect::<Vec<_>>(),
            "forced_closed": forced,
            "curve": self.curve,
            "knot": self.knot,
            "finished": self.finished,
            "snap": self.snap,
            "dragging": self.drag.is_some(),
            "selected": self.knot.and_then(|k| set.paths.get(self.curve)?.knots.get(k).map(|k| {
                json!({"x": k.pos.x, "y": k.pos.y, "width": k.width, "strength": k.strength,
                       "elevation": k.elevation, "handle_out": [k.handle_out.x, k.handle_out.y]})
            })),
            "segment": self.segment.as_ref().map(|s| json!({
                "from": s.from, "to": s.to, "length": s.length, "rise": s.rise,
                "grade": s.grade, "limit": s.limit,
                "over": s.limit.is_some_and(|l| s.grade > l)})),
        })
    }
}

// a value outside `range` stays as it is until the user changes it: only an edit gives `Some`
fn num_field(
    ui: &mut Ui,
    label: &str,
    v: f64,
    range: std::ops::RangeInclusive<f64>,
) -> Option<f64> {
    let t = tokens(ui.ctx());
    controls::label(ui, TextRole::Caption.rich(label).color(t.text_secondary));
    let mut x = v;
    let r = ui.add(
        egui::DragValue::new(&mut x)
            .range(range)
            .clamp_existing_to_range(false)
            .speed(0.5)
            .max_decimals(2),
    );
    terrane_ui_kit::hit::HitRegistry::register(
        ui.ctx(),
        terrane_ui_kit::hit::HitEntry::from_response(
            format!("Knot {label}"),
            terrane_ui_kit::hit::HitRole::NumberField,
            &r,
        )
        .with_value(format!("{x}")),
    );
    (r.changed() && x != v).then_some(x)
}

impl ToolOptions for PathTool {
    fn title(&self) -> &str {
        "Path"
    }
    fn ui(&mut self, ui: &mut Ui) {
        if let Some(m) = &self.message {
            controls::label(ui, TextRole::Body.rich(m));
            return;
        }
        let t = tokens(ui.ctx());
        let Some((_, set, forced)) = self.shown.clone() else {
            return;
        };
        let cur = set.paths.get(self.curve);
        let text = match cur {
            Some(c) => format!(
                "Curve {} of {} \u{b7} {} knots",
                self.curve + 1,
                set.paths.len(),
                c.knots.len()
            ),
            None => "Click to add the first knot".to_string(),
        };
        controls::label(ui, TextRole::Caption.rich(&text).color(t.text_secondary));
        ui.add_space(6.0);
        if forced.is_none()
            && let Some(c) = cur
        {
            let mut closed = c.closed;
            if controls::checkbox(ui, &mut closed, "Closed").changed() {
                self.closed_pick = Some(closed);
            }
        }
        controls::checkbox(ui, &mut self.snap, "Snap");
        if let Some(k) = self.knot.and_then(|k| cur?.knots.get(k)) {
            ui.add_space(6.0);
            if let Some(v) = num_field(ui, "Width", f64::from(k.width), 0.0..=10_000.0) {
                self.attr_edit = Some(("width", v));
            }
            let elev = k.elevation.map_or(f64::NAN, f64::from);
            controls::label(ui, TextRole::Caption.rich("Elev.").color(t.text_secondary));
            let mut on = k.elevation.is_some();
            if ui.checkbox(&mut on, "").changed() {
                self.attr_edit = Some(("elevation", if on { 0.0 } else { f64::NAN }));
            }
            if on {
                let mut x = if elev.is_finite() { elev } else { 0.0 };
                let r = ui.add(egui::DragValue::new(&mut x).speed(1.0).suffix(" m"));
                if r.changed() {
                    self.attr_edit = Some(("elevation", x));
                }
            }
            if let Some(v) = num_field(ui, "Strength", f64::from(k.strength), 0.0..=100.0) {
                self.attr_edit = Some(("strength", v));
            }
        }
        ui.add_space(6.0);
        if ui
            .add(Button::new("New curve").dense(true).shortcut("Enter"))
            .clicked()
        {
            self.new_curve = true;
        }
    }
}

/// Modifiers of a knot gesture (for tests).
pub fn pull_modifier(m: Modifiers) -> bool {
    m.ctrl || m.command
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve(pts: &[(f64, f64)], closed: bool) -> PathCurve {
        PathCurve {
            knots: pts.iter().map(|p| Knot::at(DVec2::new(p.0, p.1))).collect(),
            closed,
            kind: Default::default(),
        }
    }

    #[test]
    fn the_squares_of_a_preview_go_aside_for_the_segment_card() {
        use terrane_ui_kit::widgets::node_squares::over_view;
        let info = |grade: f64| SegmentInfo {
            from: 0,
            to: 1,
            length: 100.0,
            rise: grade,
            grade,
            limit: Some(8.0),
        };
        let mut tool = PathTool::default();
        // 3D views of a small window
        for size in [vec2(720.0, 500.0), vec2(480.0, 300.0)] {
            let view = Rect::from_min_size(Pos2::new(230.0, 60.0), size);
            tool.segment = None;
            assert_eq!(tool.card_rect(view), None);
            for grade in [5.0, 20.0] {
                tool.segment = Some(info(grade));
                let card = tool.card_rect(view).unwrap();
                assert!(view.contains_rect(card));
                let bottom = crate::options_bar::bar_rect(view, 0.0).top() - 8.0;
                let place = |others: &[Rect]| {
                    over_view(view, bottom, others, 131, vec2(96.0, 14.0), 1.0).unwrap()
                };
                assert!(place(&[]).rect().intersects(card), "the plate is wide");
                assert!(!place(&[card]).rect().intersects(card));
            }
        }
    }

    #[test]
    fn inserts_go_into_the_nearest_segment() {
        let c = curve(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], false);
        assert_eq!(insert_index(&c, DVec2::new(50.0, 5.0)), Some(1));
        assert_eq!(insert_index(&c, DVec2::new(95.0, 60.0)), Some(2));
        let closed = curve(&[(0.0, 0.0), (100.0, 0.0), (100.0, 100.0)], true);
        assert_eq!(insert_index(&closed, DVec2::new(40.0, 45.0)), Some(3));
        assert_eq!(
            insert_index(&curve(&[(0.0, 0.0)], false), DVec2::ZERO),
            None
        );
        let mut w = c.clone();
        w.knots[0].width = 2.0;
        w.knots[1].width = 4.0;
        assert_eq!(knot_between(&w, 1, DVec2::new(50.0, 0.0)).width, 3.0);
    }

    #[test]
    fn segment_lengths_and_grades() {
        let c = curve(&[(0.0, 0.0), (300.0, 400.0)], false);
        let l = segment_length(&c, 0, 0.1).expect("segment");
        assert!((l - 500.0).abs() < 1e-6, "{l}");
        assert_eq!(segment_length(&c, 1, 0.1), None);
        let closed = curve(&[(0.0, 0.0), (300.0, 400.0)], true);
        assert!(segment_length(&closed, 1, 0.1).is_some());
        assert_eq!(grade_pct(50.0, 500.0), 10.0);
        assert_eq!(grade_pct(-50.0, 500.0), 10.0);
        assert_eq!(grade_pct(5.0, 0.0), 0.0);
        assert!(pull_modifier(Modifiers::CTRL));
        assert!(!pull_modifier(Modifiers::SHIFT));
    }

    #[test]
    fn grade_limit_comes_from_the_node_or_its_consumer() {
        let app = AppState::default();
        assert_eq!(grade_limit(&app, NodeId(1)), None);
    }

    #[test]
    fn a_knot_field_changes_nothing_by_itself() {
        // the River Valley template has knots with a strength above 1
        let ctx = egui::Context::default();
        let mut edits = Vec::new();
        for _ in 0..3 {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                for v in [0.5, 1.7, 100.0, 250.0, -2.0] {
                    ui.push_id(v.to_string(), |ui| {
                        edits.extend(num_field(ui, "Strength", v, 0.0..=100.0));
                    });
                }
            });
            out.textures_delta.clear();
        }
        assert_eq!(edits, Vec::<f64>::new());
    }

    #[test]
    fn escape_deselects_first() {
        let mut p = PathTool::default();
        assert!(!p.escape());
        p.knot = Some(2);
        assert!(p.escape());
        assert_eq!(p.knot, None);
        p.knot = Some(1);
        p.reset();
        assert_eq!(p.knot, None);
    }
}
