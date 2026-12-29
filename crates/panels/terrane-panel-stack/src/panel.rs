//! The stack panel (plan 4 "Stack view"; Paint tool mockup screen): one card per stack, rows
//! with the last step on top, side-input chips, a status tag and a Bypass box per row, "Add
//! layer" under each card, drag a row to reorder, a context menu per row, and keys.
//!
//! The panel never edits the document itself: every change is an `Action::Apply` of the same
//! graph edits the graph panel makes (one undo step each). Refusals become a warning toast.
//!
//! Keys (pane focused or hovered, not while typing): Up/Down select the step above/below,
//! Alt+Up/Alt+Down move the selected step, Delete deletes with auto-bridge.

use std::collections::BTreeSet;

use egui::{
    Align2, Color32, CornerRadius, Id, Key, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2, pos2, vec2,
};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::ScriptProbes;
use terrane_app_core::engine_bridge::NodeState;
use terrane_app_core::guide::find::{Finder, Scene};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_app_core::wiring::AddRules;
use terrane_core::error::NodeError;
use terrane_core::graph::{GraphDoc, NodeId};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_panel_graph::model;
use terrane_panel_graph::quick_add;
use terrane_ui_kit::fonts::{TextRole, Weight, inter};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button, ButtonKind};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, Tokens, metrics};
use terrane_ui_kit::widgets::context_menu::context_menu;
use terrane_ui_kit::widgets::empty_state::EmptyState;
use terrane_ui_kit::widgets::tooltip::tooltip;

use crate::chain::{self, Stack};
use crate::ops::{self, Place};

/// The id of the stack panel.
pub const PANEL_ID: PanelId = PanelId("stack");
/// The HitRegistry pane of the editor slot.
const PANE: &str = "editor";
/// The hint above the cards (Paint tool mockup).
pub const HINT: &str = "Top layer is the last step. Drag a row to change the order.";

/// Layout of the cards.
pub mod layout {
    /// Narrowest card; the editor fits as many columns as it can.
    pub const CARD_MIN_W: f32 = 300.0;
    /// Space between cards.
    pub const GAP: f32 = 12.0;
    /// Inner padding of a card.
    pub const PAD: f32 = 8.0;
    /// Card header (stack name).
    pub const HEADER_H: f32 = 26.0;
    /// One row.
    pub const ROW_H: f32 = 34.0;
    /// Space between rows.
    pub const ROW_GAP: f32 = 4.0;
    /// The "Add layer" row.
    pub const ADD_H: f32 = 30.0;
    /// The hint line above the cards.
    pub const HINT_H: f32 = 28.0;
    /// Width of the add pop-up.
    pub const PICK_W: f32 = 280.0;
    /// Height of a pop-up row.
    pub const PICK_ROW: f32 = 26.0;
    /// Rows narrower than this show the Bypass box without its word.
    pub const WIDE_ROW: f32 = 420.0;
    /// The title keeps at least this width; side-input chips that do not fit become "+N".
    pub const MIN_TITLE: f32 = 80.0;
    /// Centre of the grip, from the left edge of a row.
    pub const ROW_GRIP_X: f32 = 12.0;
    /// Centre of the category square, from the left edge of a row.
    pub const ROW_CATEGORY_X: f32 = 28.0;
    /// Width of the Bypass box with its word, on wide rows.
    pub const BYPASS_WIDE_W: f32 = 76.0;
    /// Horizontal padding of a side-input chip around its text (both sides together).
    pub const CHIP_PAD: f32 = 10.0;
    /// Rows shown in the add pop-up.
    pub const PICK_ROWS: usize = 10;

    /// Height of the card of a stack with `rows` steps.
    pub fn card_h(rows: usize) -> f32 {
        PAD + HEADER_H + rows as f32 * (ROW_H + ROW_GAP) + ADD_H + PAD
    }

    /// Masonry layout: each card (by height) goes to the shortest column (ties: the leftmost).
    /// Returns the card rectangles relative to the content origin, and the content height.
    pub fn masonry(width: f32, heights: &[f32]) -> (Vec<[f32; 4]>, f32) {
        let cols = (((width + GAP) / (CARD_MIN_W + GAP)).floor() as usize).max(1);
        let col_w = ((width - GAP * (cols as f32 - 1.0)) / cols as f32).max(CARD_MIN_W.min(width));
        let mut bottoms = vec![0.0_f32; cols];
        let mut out = Vec::with_capacity(heights.len());
        for &h in heights {
            let mut c = 0;
            for (i, b) in bottoms.iter().enumerate() {
                if *b < bottoms[c] - 0.01 {
                    c = i;
                }
            }
            let x = c as f32 * (col_w + GAP);
            let y = bottoms[c];
            out.push([x, y, col_w, h]);
            bottoms[c] = y + h + GAP;
        }
        let height = bottoms.iter().copied().fold(0.0, f32::max);
        (out, (height - GAP).max(0.0))
    }
}

use layout::*;

/// Where a new step goes, relative to an existing one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddAt {
    Above,
    Below,
}

/// The open add pop-up.
#[derive(Clone, Debug, PartialEq)]
pub struct AddPicker {
    /// The step the new one goes next to.
    pub anchor: NodeId,
    pub at: AddAt,
    /// Screen position of the pop-up.
    pub pos: Pos2,
    pub query: String,
    /// Highlighted row.
    pub index: usize,
    focused: bool,
    /// Shown for the first time this frame (the click that opened it is not a click elsewhere).
    fresh: bool,
}

impl AddPicker {
    pub fn new(anchor: NodeId, at: AddAt, pos: Pos2) -> Self {
        Self {
            anchor,
            at,
            pos,
            query: String::new(),
            index: 0,
            focused: false,
            fresh: true,
        }
    }
}

/// A row being dragged.
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    node: NodeId,
    /// Index of its stack in the list.
    stack: usize,
    from: usize,
    target: usize,
    /// Pointer offset from the row's top-left corner.
    grab: Vec2,
}

/// A row as drawn this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RowGeom {
    node: NodeId,
    stack: usize,
    index: usize,
    rect: Rect,
}

/// What the user asked for this frame; applied after drawing.
#[derive(Clone, Debug, PartialEq)]
enum Intent {
    Select(NodeId, bool),
    View(NodeId),
    Pin(NodeId),
    Help(NodeId),
    Bypass(NodeId),
    Reorder {
        stack: usize,
        from: usize,
        to: usize,
    },
    Add(NodeId, AddAt, Pos2),
    Delete(NodeId),
}

/// The stack panel.
#[derive(Debug, Default)]
pub struct StackPanel {
    stacks: Vec<Stack>,
    issues: BTreeSet<NodeId>,
    drag: Option<Drag>,
    picker: Option<AddPicker>,
    rows: Vec<RowGeom>,
    message: Option<String>,
    hovered: bool,
}

impl StackPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// The stacks drawn last frame (base first in each).
    pub fn stacks(&self) -> &[Stack] {
        &self.stacks
    }

    /// The last refusal shown.
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// The open add pop-up.
    pub fn picker(&self) -> Option<&AddPicker> {
        self.picker.as_ref()
    }

    /// The node being dragged.
    pub fn dragging(&self) -> Option<NodeId> {
        self.drag.as_ref().map(|d| d.node)
    }

    /// Draw the panel into `ui` and turn gestures into actions on `app`.
    pub fn stack_ui(&mut self, ui: &mut Ui, app: &mut AppState) {
        let reg = app.registry().clone();
        let rect = ui.available_rect_before_wrap();
        self.hovered = ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| rect.contains(p));
        self.refresh(app, &reg);
        let active = self.hovered || app.ui.pane_name() == PANE;
        if active {
            self.intercept_queue(app, &reg);
        }
        let mut intents = Vec::new();
        if active && !ui.ctx().egui_wants_keyboard_input() && self.picker.is_none() {
            self.keys(ui, app, &mut intents);
        }
        let t = tokens(ui.ctx());
        ui.painter().rect_filled(rect, 0.0, t.canvas);
        self.rows.clear();
        let g = &app.doc.project.graph;
        if g.nodes.is_empty() {
            self.empty_ui(ui, rect);
        } else {
            self.cards_ui(ui, rect, app, &reg, &t, &mut intents);
        }
        for i in intents {
            self.apply(app, &reg, i);
        }
        self.picker_ui(ui, app, &reg);
    }

    fn refresh(&mut self, app: &AppState, reg: &Registry) {
        let g = &app.doc.project.graph;
        self.stacks = chain::detect(g, reg);
        self.issues = g
            .check(reg)
            .into_iter()
            .filter(|i| matches!(i.cause, Some(NodeError::MissingInput(_))))
            .map(|i| i.node)
            .collect();
        if let Some(p) = &self.picker
            && !g.nodes.contains_key(&p.anchor)
        {
            self.picker = None;
        }
        if let Some(d) = &self.drag
            && self.stacks.get(d.stack).and_then(|s| s.index_of(d.node)) != Some(d.from)
        {
            self.drag = None;
        }
    }

    /// Delete becomes the graph's delete with auto-bridge while the stack is shown.
    fn intercept_queue(&mut self, app: &mut AppState, reg: &Registry) {
        if app.queued() == 0 {
            return;
        }
        for a in app.take_queue() {
            match a {
                Action::Delete if !app.selection.nodes().is_empty() => {
                    let ids = app.selection.nodes().clone();
                    if let Some(tx) = ops::delete_tx(&app.doc.project, reg, &ids) {
                        app.history.seal();
                        app.queue(Action::Apply(tx));
                    }
                }
                a => app.queue(a),
            }
        }
    }

    fn keys(&mut self, ui: &Ui, app: &AppState, intents: &mut Vec<Intent>) {
        let Some(sel) = app.selection.primary() else {
            return;
        };
        let Some((si, s)) = chain::find(&self.stacks, sel) else {
            return;
        };
        let Some(i) = s.index_of(sel) else {
            return;
        };
        // the modifiers of the key event itself (a script's key step carries them there)
        let (mut up, mut down, mut alt) = (false, false, false);
        ui.input(|inp| {
            for e in &inp.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = e
                    && !modifiers.ctrl
                    && !modifiers.command
                {
                    match key {
                        Key::ArrowUp => up = true,
                        Key::ArrowDown => down = true,
                        _ => continue,
                    }
                    alt = modifiers.alt;
                }
            }
        });
        // up the screen is up the stack (the last step is on top)
        match (up, down, alt) {
            (true, false, true) if i + 1 < s.len() => intents.push(Intent::Reorder {
                stack: si,
                from: i,
                to: i + 1,
            }),
            (false, true, true) if i > 0 => intents.push(Intent::Reorder {
                stack: si,
                from: i,
                to: i - 1,
            }),
            (true, false, false) if i + 1 < s.len() => {
                intents.push(Intent::Select(s.nodes[i + 1], false))
            }
            (false, true, false) if i > 0 => intents.push(Intent::Select(s.nodes[i - 1], false)),
            _ => {}
        }
    }

    fn empty_ui(&mut self, ui: &mut Ui, rect: Rect) {
        let inner = rect.shrink(24.0);
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
            ui.add_space((inner.height() / 2.0 - 60.0).max(0.0));
            EmptyState::new(
                Icon::Layers,
                "No stacks yet",
                "Add nodes from the Nodes tab, or with Tab in the Graph.",
            )
            .show(ui);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn cards_ui(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        app: &AppState,
        reg: &Registry,
        t: &Tokens,
        intents: &mut Vec<Intent>,
    ) {
        let g = &app.doc.project.graph;
        // hint line and counts
        let hint = Rect::from_min_size(rect.min, vec2(rect.width(), HINT_H));
        let p = ui.painter_at(rect);
        p.text(
            hint.left_center() + vec2(GAP, 0.0),
            Align2::LEFT_CENTER,
            HINT,
            TextRole::Caption.font(),
            t.text_secondary,
        );
        let n = g.nodes.len();
        let counts = format!(
            "{n} node{} · {} stack{}",
            if n == 1 { "" } else { "s" },
            self.stacks.len(),
            if self.stacks.len() == 1 { "" } else { "s" }
        );
        p.text(
            hint.right_center() - vec2(GAP, 0.0),
            Align2::RIGHT_CENTER,
            &counts,
            TextRole::Caption.font(),
            t.text_secondary,
        );
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(counts, HitRole::Label, hint).with_pane(PANE),
        );
        let body = Rect::from_min_max(pos2(rect.left(), hint.bottom()), rect.max);
        let stacks = self.stacks.clone();
        let heights: Vec<f32> = stacks.iter().map(|s| card_h(s.len())).collect();
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| {
            egui::ScrollArea::vertical()
                .id_salt("terrane-stack-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let w = (ui.available_width() - 2.0 * GAP).max(CARD_MIN_W.min(body.width()));
                    let (cards, h) = masonry(w, &heights);
                    let (area, _) =
                        ui.allocate_exact_size(vec2(w + 2.0 * GAP, h + GAP), Sense::hover());
                    let origin = area.min + vec2(GAP, 0.0);
                    for (si, (s, c)) in stacks.iter().zip(&cards).enumerate() {
                        let r = Rect::from_min_size(origin + vec2(c[0], c[1]), vec2(c[2], c[3]));
                        if ui.is_rect_visible(r) {
                            self.card_ui(ui, r, si, s, app, reg, t, intents);
                        }
                    }
                });
        });
        self.drag_feedback(ui, t, g, reg);
    }

    #[allow(clippy::too_many_arguments)]
    fn card_ui(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        si: usize,
        s: &Stack,
        app: &AppState,
        reg: &Registry,
        t: &Tokens,
        intents: &mut Vec<Intent>,
    ) {
        let g = &app.doc.project.graph;
        let p = ui.painter().clone();
        p.rect(
            r,
            CornerRadius::same(metrics::RADIUS_SURFACE),
            t.panel,
            Stroke::new(metrics::BORDER, t.separator),
            StrokeKind::Inside,
        );
        let tail = ops::title(g, reg, s.tail());
        let head = Rect::from_min_size(
            r.min + vec2(PAD, PAD),
            vec2(r.width() - 2.0 * PAD, HEADER_H),
        );
        p.text(
            head.left_center(),
            Align2::LEFT_CENTER,
            &tail,
            inter(metrics::TEXT_LABEL, Weight::SemiBold),
            t.text,
        );
        let steps = format!("{} step{}", s.len(), if s.len() == 1 { "" } else { "s" });
        p.text(
            head.right_center(),
            Align2::RIGHT_CENTER,
            &steps,
            TextRole::Caption.font(),
            t.text_secondary,
        );
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(format!("Stack {tail}"), HitRole::Label, head)
                .with_value(steps)
                .with_pane(PANE),
        );
        // rows, last step on top
        let mut y = head.bottom();
        for (k, &id) in s.nodes.iter().enumerate().rev() {
            let row =
                Rect::from_min_size(pos2(r.left() + PAD, y), vec2(r.width() - 2.0 * PAD, ROW_H));
            self.rows.push(RowGeom {
                node: id,
                stack: si,
                index: k,
                rect: row,
            });
            self.row_ui(ui, row, si, s, k, app, reg, t, intents);
            y += ROW_H + ROW_GAP;
        }
        // Add layer: a new last step
        let add = Rect::from_min_size(pos2(r.left() + PAD, y), vec2(r.width() - 2.0 * PAD, ADD_H));
        let resp = ui
            .scope_builder(
                UiBuilder::new()
                    .max_rect(add)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
                |ui| {
                    ui.add(
                        Button::new("Add layer")
                            .icon(Icon::Plus)
                            .dense(true)
                            .kind(ButtonKind::Plain),
                    )
                },
            )
            .inner;
        let resp = tooltip(resp, "Add a step on top of this stack", None);
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(format!("Add layer to {tail}"), HitRole::Button, &resp)
                .with_pane(PANE),
        );
        if resp.clicked() {
            let at = resp.rect.left_bottom() + vec2(0.0, 4.0);
            intents.push(Intent::Add(s.tail(), AddAt::Above, at));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn row_ui(
        &mut self,
        ui: &mut Ui,
        row: Rect,
        si: usize,
        s: &Stack,
        k: usize,
        app: &AppState,
        reg: &Registry,
        t: &Tokens,
        intents: &mut Vec<Intent>,
    ) {
        let g = &app.doc.project.graph;
        let id = s.nodes[k];
        let Some(n) = g.nodes.get(&id) else {
            return;
        };
        let spec = reg.spec(&n.type_id);
        let title = ops::title(g, reg, id);
        let selected = app.selection.contains(id);
        let dragged = self.drag.as_ref().is_some_and(|d| d.node == id);
        let resp = ui.interact(
            row,
            Id::unique(("terrane-stack-row", id.0)),
            Sense::click_and_drag(),
        );
        let (word, status) = status(app, id, n.bypass, spec.is_some(), self.issues.contains(&id));
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, &title)
        });
        let p = ui.painter().clone();
        paint_row_frame(ui, &p, t, row, &resp, selected, dragged);
        let title_x = paint_grip_and_category(&p, t, row, spec.map_or("", |s| s.category));
        // right side, right to left: Bypass box or "Base", status, side-input chips
        let has_primary = spec.is_some_and(|s| s.primary.is_some());
        // narrow rows show the Bypass box without its word (tooltip "Bypass")
        let compact = row.width() < WIDE_ROW;
        let (bypass_rect, right) = bypass_or_base(ui, &p, t, row, has_primary, k == 0, compact);
        let cx = RowPaint { p: &p, t, row };
        let node = RowNode { g, reg, id };
        let right = match &word {
            Some(w) if compact => status_dot(ui, cx, right, w, status, id),
            Some(w) => paint_status_tag(cx, right, w, status),
            None => right,
        };
        let min_title = title_x + MIN_TITLE;
        let (chips, hidden, right) = layout_side_chips(cx, node, spec, right, min_title);
        let right = paint_hidden_count(cx, right, hidden, min_title);
        let text_col = if n.bypass { t.text_secondary } else { t.text };
        paint_title(&p, row, title_x, right, &title, text_col);
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(title.clone(), HitRole::Node, &resp)
                .with_node(id.0)
                .with_selected(selected)
                .with_value(word.clone().unwrap_or_default())
                .with_pane(PANE),
        );
        // widgets on top of the row (registered after it, so they take the pointer first)
        side_chip_widgets(ui, cx, node, chips, intents);
        if let Some(br) = bypass_rect {
            bypass_widget(ui, br, compact, id, n.bypass, &title, intents);
        }
        let at = RowAt {
            id,
            stack: si,
            index: k,
        };
        self.row_gestures(ui, &resp, row, at, intents);
        row_context_menu(ui, &resp, at, s.len(), n.bypass, has_primary, intents);
    }

    /// Click selects (Ctrl toggles), double-click views, a drag starts and ends a reorder.
    fn row_gestures(
        &mut self,
        ui: &Ui,
        resp: &egui::Response,
        row: Rect,
        at: RowAt,
        intents: &mut Vec<Intent>,
    ) {
        let id = at.id;
        if resp.clicked() {
            let toggle = ui.input(|i| i.modifiers.command || i.modifiers.ctrl);
            intents.push(Intent::Select(id, toggle));
        }
        if resp.double_clicked() {
            intents.push(Intent::View(id));
        }
        if resp.drag_started() {
            let grab = ui
                .ctx()
                .pointer_interact_pos()
                .map_or(Vec2::ZERO, |q| q - row.min);
            self.drag = Some(Drag {
                node: id,
                stack: at.stack,
                from: at.index,
                target: at.index,
                grab,
            });
        }
        if resp.drag_stopped()
            && let Some(d) = self.drag.take()
            && d.node == id
            && d.target != d.from
        {
            intents.push(Intent::Reorder {
                stack: d.stack,
                from: d.from,
                to: d.target,
            });
        }
    }

    /// While a row is dragged: its drop position (the row under the pointer, within its stack),
    /// an accent line where it will land, and the row following the pointer.
    fn drag_feedback(&mut self, ui: &Ui, t: &Tokens, g: &GraphDoc, reg: &Registry) {
        let Some(d) = &mut self.drag else {
            return;
        };
        let Some(ptr) = ui.ctx().pointer_latest_pos() else {
            return;
        };
        let rows: Vec<&RowGeom> = self.rows.iter().filter(|r| r.stack == d.stack).collect();
        if rows.is_empty() {
            return;
        }
        // the row whose band holds the pointer; above the top / below the bottom clamp
        let mut target = d.target;
        let mut best = f32::INFINITY;
        for r in &rows {
            let dist = if ptr.y < r.rect.top() {
                r.rect.top() - ptr.y
            } else if ptr.y > r.rect.bottom() {
                ptr.y - r.rect.bottom()
            } else {
                0.0
            };
            if dist < best {
                best = dist;
                target = r.index;
            }
        }
        d.target = target;
        let p = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            Id::unique("terrane-stack-drag"),
        ));
        if let Some(r) = rows.iter().find(|r| r.index == target)
            && target != d.from
        {
            // rows are drawn last step first: a move up lands above the target row
            let y = if target > d.from {
                r.rect.top() - ROW_GAP / 2.0
            } else {
                r.rect.bottom() + ROW_GAP / 2.0
            };
            p.line_segment(
                [pos2(r.rect.left(), y), pos2(r.rect.right(), y)],
                Stroke::new(2.0, t.accent),
            );
        }
        if let Some(src) = rows.iter().find(|r| r.node == d.node) {
            let ghost = Rect::from_min_size(ptr - d.grab, src.rect.size());
            p.rect(
                ghost,
                CornerRadius::same(metrics::RADIUS_CONTROL),
                t.row_hover.gamma_multiply(0.9),
                Stroke::new(metrics::BORDER, t.accent),
                StrokeKind::Inside,
            );
            p.text(
                ghost.left_center() + vec2(36.0, 0.0),
                Align2::LEFT_CENTER,
                ops::title(g, reg, d.node),
                TextRole::Body.font(),
                t.text,
            );
        }
        ui.ctx().request_repaint();
    }

    fn refuse(&mut self, app: &mut AppState, msg: &str) {
        app.toast(Status::Warning, msg);
        self.message = Some(msg.to_string());
    }

    fn apply(&mut self, app: &mut AppState, reg: &Registry, i: Intent) {
        match i {
            Intent::Select(id, toggle) => {
                if toggle {
                    let mut v: Vec<NodeId> = app.selection.nodes().iter().copied().collect();
                    if let Some(p) = v.iter().position(|x| *x == id) {
                        v.remove(p);
                    } else {
                        v.push(id);
                    }
                    app.queue(Action::Select(v));
                } else {
                    app.queue(Action::Select(vec![id]));
                }
            }
            Intent::View(id) => app.queue(Action::ViewNode(id)),
            Intent::Pin(id) => {
                app.queue(Action::Select(vec![id]));
                app.queue(Action::PinPreview);
            }
            Intent::Help(id) => {
                app.queue(Action::Select(vec![id]));
                app.queue(Action::NodeHelp);
            }
            Intent::Bypass(id) => {
                if let Some(tx) = ops::bypass_tx(&app.doc.project.graph, id) {
                    app.history.seal();
                    app.queue(Action::Apply(tx));
                }
            }
            Intent::Reorder { stack, from, to } => {
                let Some(s) = self.stacks.get(stack).cloned() else {
                    return;
                };
                match ops::plan_reorder(&app.doc.project.graph, reg, &s, from, to) {
                    Ok(plan) if plan.is_empty() => {}
                    Ok(plan) => {
                        let sel = plan.select.clone();
                        self.message = None;
                        app.history.seal();
                        app.queue(Action::Apply(plan.into_tx()));
                        app.queue(Action::Select(sel));
                    }
                    Err(e) => self.refuse(app, &e),
                }
            }
            Intent::Add(anchor, at, pos) => {
                self.picker = Some(AddPicker::new(anchor, at, pos));
            }
            Intent::Delete(id) => {
                let ids: BTreeSet<NodeId> = [id].into_iter().collect();
                if let Some(tx) = ops::delete_tx(&app.doc.project, reg, &ids) {
                    app.history.seal();
                    app.queue(Action::Apply(tx));
                }
            }
        }
    }

    /// The add pop-up: a search field over the node types that fit, Up/Down, Enter, Escape.
    fn picker_ui(&mut self, ui: &Ui, app: &mut AppState, reg: &Registry) {
        let Some(mut pk) = self.picker.take() else {
            return;
        };
        let g = &app.doc.project.graph;
        let Some((_, s)) = chain::find(&self.stacks, pk.anchor) else {
            return;
        };
        let s = s.clone();
        let Some(k) = s.index_of(pk.anchor) else {
            return;
        };
        let place = match pk.at {
            AddAt::Above => Place::Above(k),
            AddAt::Below => Place::Below(k),
        };
        let finder = Finder::of_field(Scene::new(reg, g, Some(pk.anchor)), &pk.query);
        let mut list: Vec<_> = ops::addable(g, reg, &s, place)
            .into_iter()
            .filter_map(|sp| quick_add::rank(&finder, sp).map(|r| (r, sp)))
            .collect();
        list.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.label.cmp(b.1.label)));
        let list: Vec<_> = list.into_iter().map(|(_, sp)| sp).collect();
        let t = tokens(ui.ctx());
        let esc = terrane_ui_kit::escape::closes(ui.ctx());
        let (down, up, enter) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::Enter),
            )
        });
        if down && !list.is_empty() {
            pk.index = (pk.index + 1).min(list.len() - 1);
        }
        if up {
            pk.index = pk.index.saturating_sub(1);
        }
        pk.index = pk.index.min(list.len().saturating_sub(1));
        let title = format!(
            "Add {} {}",
            match pk.at {
                AddAt::Above => "above",
                AddAt::Below => "below",
            },
            ops::title(g, reg, pk.anchor)
        );
        let mut pick: Option<&'static str> = None;
        let first = pk.index.saturating_sub(PICK_ROWS - 1);
        let area = egui::Area::new(Id::unique("terrane-stack-add"))
            .order(egui::Order::Foreground)
            .fixed_pos(pk.pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(metrics::BORDER, t.control_border))
                    .corner_radius(metrics::RADIUS_SURFACE)
                    .shadow(egui::Shadow {
                        offset: [0, metrics::SHADOW_Y],
                        blur: metrics::SHADOW_BLUR,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(metrics::SHADOW_ALPHA),
                    })
                    .inner_margin(egui::Margin::same(6))
                    .show(ui, |ui| {
                        ui.set_width(PICK_W);
                        ui.label(TextRole::Section.rich(&title).color(t.text_secondary));
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut pk.query)
                                .hint_text("Search nodes")
                                .desired_width(PICK_W),
                        );
                        HitRegistry::register(
                            ui.ctx(),
                            HitEntry::from_response("Search nodes", HitRole::Search, &field)
                                .with_value(pk.query.clone()),
                        );
                        if !pk.focused {
                            field.request_focus();
                            pk.focused = true;
                        }
                        if field.changed() {
                            pk.index = 0;
                        }
                        if list.is_empty() {
                            ui.label(
                                TextRole::Label
                                    .rich("No node fits here.")
                                    .color(t.text_secondary),
                            );
                        }
                        for (i, sp) in list.iter().enumerate().skip(first).take(PICK_ROWS) {
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(PICK_W, PICK_ROW), Sense::click());
                            let sel = i == pk.index;
                            let p = ui.painter();
                            if sel {
                                p.rect_filled(rect, metrics::RADIUS_CONTROL, t.selection_tint());
                            } else if resp.hovered() {
                                p.rect_filled(rect, metrics::RADIUS_CONTROL, t.row_hover);
                            }
                            let sq = Rect::from_center_size(
                                rect.left_center() + vec2(12.0, 0.0),
                                Vec2::splat(metrics::CATEGORY_SQUARE),
                            );
                            p.rect_filled(
                                sq,
                                CornerRadius::same(2),
                                model::category_color(&t, sp.category),
                            );
                            p.text(
                                rect.left_center() + vec2(24.0, 0.0),
                                Align2::LEFT_CENTER,
                                sp.label,
                                TextRole::Body.font(),
                                t.text,
                            );
                            HitRegistry::register(
                                ui.ctx(),
                                HitEntry::from_response(sp.label, HitRole::MenuItem, &resp)
                                    .with_selected(sel)
                                    .with_value(sp.type_id),
                            );
                            if resp.clicked() {
                                pick = Some(sp.type_id);
                            }
                        }
                    });
            });
        if pick.is_none() && enter {
            pick = list.get(pk.index).map(|sp| sp.type_id);
        }
        if let Some(type_id) = pick {
            match ops::plan_add(&app.doc.project.graph, reg, &s, place, type_id) {
                Ok(mut plan) => {
                    // a lesson shows how to connect the other inputs
                    if !app.ui.lesson_running
                        && let Some(text) = ops::connect_inputs(
                            &app.doc.project.graph,
                            reg,
                            &mut plan,
                            &AddRules::of(app),
                        )
                    {
                        app.toast(Status::Info, text);
                    }
                    let sel = plan.select.clone();
                    app.history.seal();
                    app.queue(Action::Apply(plan.into_tx()));
                    app.queue(Action::Select(sel));
                    app.prefs.push_recent_node(type_id);
                }
                Err(e) => self.refuse(app, &e),
            }
            return;
        }
        if esc || (area.response.clicked_elsewhere() && !pk.fresh) {
            return;
        }
        pk.fresh = false;
        self.picker = Some(pk);
    }

    /// Publish the panel state for scripts (`/panels/stack/...`).
    fn publish(&self, cx: &mut AppCtx<'_>) {
        let stacks: Vec<Vec<u64>> = self
            .stacks
            .iter()
            .map(|s| s.nodes.iter().map(|n| n.0).collect())
            .collect();
        let bypassed: Vec<u64> = cx
            .app
            .doc
            .project
            .graph
            .nodes
            .iter()
            .filter(|(_, n)| n.bypass)
            .map(|(id, _)| id.0)
            .collect();
        let v = json!({
            "stacks": stacks,
            "count": self.stacks.len(),
            "bypassed": bypassed,
            "message": self.message,
            "dragging": self.drag.as_ref().map(|d| d.node.0),
            "drop_index": self.drag.as_ref().map(|d| d.target),
            "adding": self.picker.as_ref().map(|p| p.query.clone()),
        });
        cx.ext.get_or_default::<ScriptProbes>().set("stack", v);
    }
}

/// A row of a stack: its node, the stack index and its step index (0 is the base).
#[derive(Clone, Copy)]
struct RowAt {
    id: NodeId,
    stack: usize,
    index: usize,
}

/// A side-input chip of a row: its rectangle, the source node, the text ("+ Source") and the
/// label of the input it feeds.
struct SideChip {
    rect: Rect,
    src: NodeId,
    text: String,
    input: String,
}

/// The card of a row (tinted when selected, hover colour when hovered or dragged) and its focus
/// ring.
fn paint_row_frame(
    ui: &Ui,
    p: &Painter,
    t: &Tokens,
    row: Rect,
    resp: &egui::Response,
    selected: bool,
    dragged: bool,
) {
    let fill = if selected {
        t.tint_over(t.card)
    } else if resp.hovered() || dragged {
        t.row_hover
    } else {
        t.card
    };
    let border = if selected {
        Stroke::new(metrics::BORDER, t.accent)
    } else {
        Stroke::new(metrics::BORDER, t.separator)
    };
    p.rect(
        row,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        fill,
        border,
        StrokeKind::Inside,
    );
    controls::focus_ring(ui, row, resp);
}

/// The grip and the category square at the left of a row; returns the x where the title starts.
fn paint_grip_and_category(p: &Painter, t: &Tokens, row: Rect, category: &str) -> f32 {
    let grip = pos2(row.left() + ROW_GRIP_X, row.center().y);
    controls::paint_grip(p, grip, 2.5, 1.1, t.text_secondary);
    let sq = Rect::from_center_size(
        pos2(row.left() + ROW_CATEGORY_X, row.center().y),
        Vec2::splat(metrics::CATEGORY_SQUARE),
    );
    p.rect_filled(
        sq,
        CornerRadius::same(2),
        model::category_color(t, category),
    );
    sq.right() + 8.0
}

/// The rightmost item of a row: room for the Bypass box of a node with a primary input, or the
/// "Base" word of the base step. Returns the Bypass rectangle (its widget comes later, on top)
/// and the right edge left for the next item.
fn bypass_or_base(
    ui: &Ui,
    p: &Painter,
    t: &Tokens,
    row: Rect,
    has_primary: bool,
    is_base: bool,
    compact: bool,
) -> (Option<Rect>, f32) {
    let right = row.right() - 8.0;
    if has_primary {
        let w = if compact {
            metrics::MIN_TARGET
        } else {
            BYPASS_WIDE_W
        };
        let rect = Rect::from_min_max(
            pos2(right - w, row.top() + 2.0),
            pos2(right, row.bottom() - 2.0),
        );
        return (Some(rect), right - (w + 6.0));
    }
    if !is_base {
        return (None, right);
    }
    let g2 = p.layout_no_wrap("Base".into(), TextRole::Caption.font(), t.text_secondary);
    p.galley(
        pos2(right - g2.size().x, row.center().y - g2.size().y / 2.0),
        g2.clone(),
        t.text_secondary,
    );
    let base = Rect::from_min_size(
        pos2(right - g2.size().x, row.center().y - g2.size().y / 2.0),
        g2.size(),
    );
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new("Base", HitRole::Label, base).with_pane(PANE),
    );
    (None, right - (g2.size().x + 10.0))
}

/// What the painters of one row share: the painter, the theme tokens and the row rectangle.
#[derive(Clone, Copy)]
struct RowPaint<'a> {
    p: &'a Painter,
    t: &'a Tokens,
    row: Rect,
}

/// The node of one row and the graph and registry to look up its side inputs.
#[derive(Clone, Copy)]
struct RowNode<'a> {
    g: &'a GraphDoc,
    reg: &'a Registry,
    id: NodeId,
}

/// The status of a narrow row: a dot, with the word in its tooltip. Returns the new right edge.
fn status_dot(
    ui: &Ui,
    cx: RowPaint<'_>,
    right: f32,
    word: &str,
    status: Option<Status>,
    id: NodeId,
) -> f32 {
    let RowPaint { p, t, row } = cx;
    let col = status.map_or(t.text_secondary, |s| t.status_color(s));
    let dot = Rect::from_center_size(
        pos2(right - metrics::MIN_TARGET / 2.0, row.center().y),
        Vec2::splat(metrics::MIN_TARGET),
    );
    p.circle_filled(dot.center(), 4.0, col);
    let dr = ui.interact(
        dot,
        Id::unique(("terrane-stack-status", id.0)),
        Sense::hover(),
    );
    let _ = tooltip(dr, word, None);
    dot.left() - 4.0
}

/// The status of a wide row: a tag with the word. Returns the new right edge.
fn paint_status_tag(cx: RowPaint<'_>, right: f32, word: &str, status: Option<Status>) -> f32 {
    let RowPaint { p, t, row } = cx;
    let (fg, bg, bd) = match status {
        None => (t.text_secondary, t.card, t.control_border),
        Some(s) => (
            t.status_text(s),
            t.status_tint_over(s, t.card),
            t.status_color(s).gamma_multiply(0.45),
        ),
    };
    let gal = p.layout_no_wrap(word.to_owned(), TextRole::Caption.font(), fg);
    let tag = Rect::from_min_size(
        pos2(
            right - gal.size().x - 12.0,
            row.center().y - metrics::ROW_STATIC / 2.0,
        ),
        vec2(gal.size().x + 12.0, metrics::ROW_STATIC),
    );
    p.rect(
        tag,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        bg,
        Stroke::new(1.0, bd),
        StrokeKind::Inside,
    );
    p.galley(tag.center() - gal.size() / 2.0, gal, fg);
    tag.left() - 8.0
}

/// The side-input chips that fit (right to left) and still leave `min_title` for the title.
/// Returns the chips, the number that did not fit and the new right edge.
fn layout_side_chips(
    cx: RowPaint<'_>,
    node: RowNode<'_>,
    spec: Option<&NodeSpec>,
    mut right: f32,
    min_title: f32,
) -> (Vec<SideChip>, usize, f32) {
    let RowPaint { p, t, row } = cx;
    let RowNode { g, reg, id } = node;
    let mut chips = Vec::new();
    let mut hidden = 0usize;
    for e in &chain::side_inputs(g, reg, id) {
        let src = ops::title(g, reg, e.from.node);
        let text = format!("+ {src}");
        let gal = p.layout_no_wrap(text.clone(), TextRole::Caption.font(), t.text_secondary);
        let w = gal.size().x + CHIP_PAD;
        if right - w < min_title || hidden > 0 {
            hidden += 1;
            continue;
        }
        let rect = Rect::from_min_size(
            pos2(right - w, row.center().y - metrics::MIN_TARGET / 2.0),
            vec2(w, metrics::MIN_TARGET),
        );
        let input = spec
            .and_then(|s| s.input(&e.to.port))
            .map_or(e.to.port.clone(), |i| i.label.to_string());
        chips.push(SideChip {
            rect,
            src: e.from.node,
            text,
            input,
        });
        right = rect.left() - 4.0;
    }
    (chips, hidden, right)
}

/// "+N" for the side inputs that got no chip, when it fits. Returns the new right edge.
fn paint_hidden_count(cx: RowPaint<'_>, right: f32, hidden: usize, min_title: f32) -> f32 {
    let RowPaint { p, t, row } = cx;
    if hidden == 0 {
        return right;
    }
    let gal = p.layout_no_wrap(
        format!("+{hidden}"),
        TextRole::Caption.font(),
        t.text_secondary,
    );
    if right - gal.size().x <= min_title {
        return right;
    }
    p.galley(
        pos2(right - gal.size().x, row.center().y - gal.size().y / 2.0),
        gal.clone(),
        t.text_secondary,
    );
    right - (gal.size().x + 6.0)
}

/// The title, clipped to the room between `title_x` and `right` (at least 20 points).
fn paint_title(p: &Painter, row: Rect, title_x: f32, right: f32, title: &str, color: Color32) {
    let title_w = (right - title_x).max(20.0);
    let gal = p.layout(title.to_owned(), TextRole::Body.font(), color, title_w);
    let clip = Rect::from_min_max(
        pos2(title_x, row.top()),
        pos2(title_x + title_w, row.bottom()),
    );
    p.with_clip_rect(clip).galley(
        pos2(
            title_x,
            row.center().y - gal.rows.first().map_or(gal.size().y, |r| r.height()) / 2.0,
        ),
        gal,
        color,
    );
}

/// The side-input chips as buttons: a click selects the source node.
fn side_chip_widgets(
    ui: &Ui,
    cx: RowPaint<'_>,
    node: RowNode<'_>,
    chips: Vec<SideChip>,
    intents: &mut Vec<Intent>,
) {
    let RowPaint { p, t, .. } = cx;
    let RowNode { g, reg, id } = node;
    for chip in chips {
        let cr = ui.interact(
            chip.rect,
            Id::unique(("terrane-stack-chip", id.0, chip.src.0, &chip.input)),
            Sense::click(),
        );
        if cr.hovered() {
            p.rect_filled(
                chip.rect,
                CornerRadius::same(metrics::RADIUS_CONTROL),
                t.row_hover,
            );
        }
        p.text(
            chip.rect.center(),
            Align2::CENTER_CENTER,
            &chip.text,
            TextRole::Caption.font(),
            t.text_secondary,
        );
        let label = format!("{} from {}", chip.input, ops::title(g, reg, chip.src));
        let cr = tooltip(cr, &label, None);
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(label, HitRole::Button, &cr).with_pane(PANE),
        );
        if cr.clicked() {
            intents.push(Intent::Select(chip.src, false));
        }
    }
}

/// The Bypass box in `area` (with its word on wide rows).
fn bypass_widget(
    ui: &mut Ui,
    area: Rect,
    compact: bool,
    id: NodeId,
    bypass: bool,
    title: &str,
    intents: &mut Vec<Intent>,
) {
    let mut b = bypass;
    let cb = if compact {
        bypass_box(ui, area, id, bypass)
    } else {
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(area)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| controls::checkbox(ui, &mut b, "Bypass"),
        )
        .inner
    };
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(format!("Bypass {title}"), HitRole::Toggle, &cb)
            .with_selected(bypass)
            .with_pane(PANE),
    );
    if cb.clicked() {
        intents.push(Intent::Bypass(id));
    }
}

/// The context menu of a row.
fn row_context_menu(
    ui: &Ui,
    resp: &egui::Response,
    at: RowAt,
    n_steps: usize,
    bypass: bool,
    has_primary: bool,
    intents: &mut Vec<Intent>,
) {
    let RowAt {
        id,
        stack: si,
        index: k,
    } = at;
    let can_up = k + 1 < n_steps;
    let can_down = k > 0;
    let clicked = context_menu(ui, resp, |m| {
        m.item("View", Some("Double-click"));
        m.item("Pin", Some("Ctrl+P"));
        m.item(if bypass { "Enable" } else { "Bypass" }, Some("Ctrl+E"));
        m.separator();
        if can_up {
            m.item("Move Up", Some("Alt+Up"));
        } else {
            m.disabled("Move Up", Some("Alt+Up"));
        }
        if can_down {
            m.item("Move Down", Some("Alt+Down"));
        } else {
            m.disabled("Move Down", Some("Alt+Down"));
        }
        m.item("Add Above...", None);
        if has_primary {
            m.item("Add Below...", None);
        } else {
            m.disabled("Add Below...", None);
        }
        m.separator();
        m.destructive("Delete", Some("Delete"));
        m.item("Help", Some("F1"));
    });
    let at = resp.rect.left_bottom() + vec2(24.0, 2.0);
    match clicked.as_deref() {
        Some("View") => intents.push(Intent::View(id)),
        Some("Pin") => intents.push(Intent::Pin(id)),
        Some("Bypass" | "Enable") => intents.push(Intent::Bypass(id)),
        Some("Move Up") => intents.push(Intent::Reorder {
            stack: si,
            from: k,
            to: k + 1,
        }),
        Some("Move Down") => intents.push(Intent::Reorder {
            stack: si,
            from: k,
            to: k.saturating_sub(1),
        }),
        Some("Add Above...") => intents.push(Intent::Add(id, AddAt::Above, at)),
        Some("Add Below...") => intents.push(Intent::Add(id, AddAt::Below, at)),
        Some("Delete") => intents.push(Intent::Delete(id)),
        Some("Help") => intents.push(Intent::Help(id)),
        _ => {}
    }
}

/// The Bypass box of a narrow row: a 24 x 24 target with a 14 px box, tooltip "Bypass".
fn bypass_box(ui: &mut Ui, area: Rect, id: NodeId, checked: bool) -> egui::Response {
    let t = tokens(ui.ctx());
    let rect = Rect::from_center_size(
        pos2(area.right() - metrics::MIN_TARGET / 2.0, area.center().y),
        Vec2::splat(metrics::MIN_TARGET),
    );
    let resp = ui.interact(
        rect,
        Id::unique(("terrane-stack-bypass", id.0)),
        Sense::click(),
    );
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, checked, "Bypass"));
    let b = Rect::from_center_size(rect.center(), Vec2::splat(14.0));
    let (fill, border) = if checked {
        (t.accent, t.accent)
    } else if resp.hovered() {
        (t.field, t.control_border_hover)
    } else {
        (t.field, t.control_border)
    };
    ui.painter().rect(
        b,
        CornerRadius::same(3),
        fill,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    if checked {
        terrane_ui_kit::icons::paint(ui, b, Icon::Check, 12.0, egui::Color32::WHITE);
    }
    controls::focus_ring(ui, b, &resp);
    tooltip(resp, "Bypass", Some("Ctrl+E"))
}

/// The status word and tone of a row (the graph card's words).
fn status(
    app: &AppState,
    id: NodeId,
    bypass: bool,
    installed: bool,
    needs_input: bool,
) -> (Option<String>, Option<Status>) {
    if !installed {
        return (Some("Unknown".into()), Some(Status::Error));
    }
    let st = app.bridge.node_status(id).map(|s| &s.state);
    if let Some(NodeState::Error(_)) = st {
        return (Some("Error".into()), Some(Status::Error));
    }
    if let Some(NodeState::Blocked(_)) = st {
        return (Some("Blocked".into()), Some(Status::Warning));
    }
    if bypass {
        return (Some("Bypassed".into()), None);
    }
    if needs_input {
        return (Some("Needs input".into()), Some(Status::Warning));
    }
    if app.pinned.as_ref().is_some_and(|p| p.node == id) {
        return (Some("Pinned".into()), Some(Status::Info));
    }
    match st {
        Some(NodeState::Computing) => (Some("Computing".into()), Some(Status::Info)),
        Some(NodeState::Stale) => (Some("Stale".into()), Some(Status::Warning)),
        Some(NodeState::Cancelled) => (Some("Cancelled".into()), Some(Status::Warning)),
        Some(NodeState::Done) if app.viewed.as_ref().is_some_and(|p| p.node == id) => {
            (Some("Viewed".into()), Some(Status::Ok))
        }
        _ => (None, None),
    }
}

impl Panel for StackPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }

    fn title(&self) -> &str {
        "Stack"
    }

    fn slot(&self) -> Slot {
        Slot::Editor
    }

    fn shortcut(&self) -> Option<&str> {
        Some("Ctrl 2")
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        self.stack_ui(ui, cx.app);
        self.publish(cx);
        if self.drag.is_some() || self.picker.is_some() {
            cx.requests.repaint = true;
        }
    }
}

#[cfg(test)]
mod tests;
