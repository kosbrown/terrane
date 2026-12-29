//! Why a node has no result, on its card: the reason in a few words in the info line, and beside
//! the card the pop-up "Why it failed" with what, where, when, why and how to fix.
//!
//! The words come from [`terrane_app_core::failure`], the same as in the properties. The pop-up
//! opens from the reason, from the word in the card's header, from the card menu and with the
//! action `graph.failure`. It stands beside the card, because the suggestions are below it. It
//! closes on Escape, on a click outside it, and by itself when the node is repaired.

use std::time::Duration;

use egui::{CornerRadius, FontId, Order, Rect, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};
use terrane_app_core::failure::{self, Explanation, FixAction};
use terrane_app_core::state::AppState;
use terrane_core::graph::NodeId;
use terrane_ui_kit::fonts::{self, TextRole, Weight};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::controls::Button;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, Tokens, metrics};
use terrane_ui_kit::widgets::labelled_text::labelled_text;

use super::{Card, Gesture, GraphPanel, Hit, PANE};
use crate::model;

/// Width of the text in the pop-up, points.
const WIDTH: f32 = 300.0;
const PAD: f32 = 12.0;
/// Between the card and the pop-up.
const GAP: f32 = 10.0;
/// Width of the column with the row labels, points ("How to fix" fits).
const LABEL_WIDTH: f32 = 66.0;

/// The open pop-up.
pub(super) struct Why {
    node: NodeId,
    /// It opens in this frame: the press that opened it is not a press outside it.
    fresh: bool,
}

/// The parts of the drawn cards that open the pop-up.
pub(super) type Targets = Vec<(NodeId, Rect)>;

impl GraphPanel {
    pub(super) fn open_why(&mut self, node: NodeId) {
        self.why = Some(Why { node, fresh: true });
    }

    /// The failed node whose reason or header word is at `p`; `hit` is what else is there.
    pub(super) fn why_at(&self, p: egui::Pos2, hit: &Hit) -> Option<NodeId> {
        let targets = self.why_targets.borrow();
        let at = targets.iter().rev().find(|(_, r)| r.contains(p))?.0;
        match hit {
            // a card that lies over the target takes the click
            Hit::Node(n) => (*n == at).then_some(at),
            // the target is a little higher than the info line at the end of the card
            Hit::Canvas => Some(at),
            _ => None,
        }
    }

    /// A click on the reason of `node`: open the pop-up, or close it when it is open.
    pub(super) fn toggle_why(&mut self, app: &mut AppState, node: NodeId) {
        app.selection.select(node);
        match &self.why {
            Some(w) if w.node == node => self.why = None,
            _ => self.open_why(node),
        }
    }

    /// The reason in the info line of a failed card, in place of the category and the time. It is
    /// a button for scripts and AccessKit. `color` is that of the word in the header, whose place
    /// `word` opens the pop-up too.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_reason(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        c: &Card,
        e: &Explanation,
        status: Status,
        word: Option<Rect>,
    ) {
        let z = self.view.zoom;
        let r = self.view.rect_to_screen(rect, c.rect);
        let line = Rect::from_min_max(
            pos2(r.left(), r.bottom() - model::INFO_H * z),
            r.right_bottom(),
        );
        let grown = |r: Rect| {
            let min = Vec2::splat(metrics::MIN_TARGET);
            Rect::from_center_size(r.center(), r.size().max(min))
        };
        let target = grown(line);
        let word = word.map(grown);
        let pointer = ui.ctx().pointer_hover_pos();
        let hovered = matches!(self.gesture, Gesture::None)
            && pointer.is_some_and(|p| target.contains(p) || word.is_some_and(|w| w.contains(p)));
        if hovered {
            painter.rect_filled(
                line.shrink2(vec2(4.0 * z, 2.0 * z)),
                CornerRadius::same(metrics::RADIUS_CONTROL),
                t.row_hover,
            );
        }
        let color = t.status_text(status);
        let size = 11.0 * z;
        let icon = Rect::from_center_size(
            line.left_center() + vec2(8.0 * z + size / 2.0, 0.0),
            Vec2::splat(size),
        );
        icons::paint(ui, icon, Icon::Warning, size, color);
        let left = icon.right() + 4.0 * z;
        let font = FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Medium));
        let mut job = egui::text::LayoutJob::simple_singleline(e.short.clone(), font, color);
        job.wrap =
            egui::text::TextWrapping::truncate_at_width((line.right() - 8.0 * z - left).max(1.0));
        let g = painter.layout_job(job);
        painter.galley(pos2(left, line.center().y - g.size().y / 2.0), g, color);

        let visible = target.intersect(rect);
        if !visible.is_positive() {
            return;
        }
        let mut targets = self.why_targets.borrow_mut();
        targets.push((c.id, target));
        targets.extend(word.map(|w| (c.id, w)));
        let open = self.why.as_ref().is_some_and(|w| w.node == c.id);
        ui.ctx()
            .accesskit_node_builder(egui::Id::unique(("terrane-graph-why", c.id.0)), |b| {
                b.set_role(egui::accesskit::Role::Button);
                b.set_label(failure::TITLE);
                b.set_value(e.short.clone());
                b.set_expanded(open);
                b.set_bounds(egui::accesskit::Rect {
                    x0: f64::from(visible.min.x),
                    y0: f64::from(visible.min.y),
                    x1: f64::from(visible.max.x),
                    y1: f64::from(visible.max.y),
                });
            });
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(failure::TITLE, HitRole::Button, target)
                .with_node(c.id.0)
                .with_selected(open)
                .with_value(e.short.clone())
                .with_pane(PANE),
        );
    }

    /// The pop-up beside the card.
    pub(super) fn why_ui(&mut self, ui: &Ui, rect: Rect, app: &mut AppState) {
        if app.ui.palette_open || app.ui.confirm.is_some() {
            // Escape is for what is on top
            self.why = None;
        }
        let Some(why) = &mut self.why else { return };
        let (node, fresh) = (why.node, std::mem::take(&mut why.fresh));
        let Some(e) = app.failure_of(node) else {
            // repaired, or the node is gone
            self.why = None;
            return;
        };
        let Some(card) = self.geo(app).rect_of(node) else {
            self.why = None;
            return;
        };
        let ctx = ui.ctx().clone();
        let card = self.view.rect_to_screen(rect, card);
        let shown = popup(&ctx, rect, card, &e, fresh);
        if e.when.is_some() {
            // "12 s ago" goes on
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        let outside = ctx.input(|i| {
            let at = i.pointer.interact_pos();
            i.pointer.any_click() && at.is_some_and(|p| !shown.rect.contains(p))
        });
        // it is not a pop-up of egui, so it says that it used the key: the node stays selected
        let escape = terrane_ui_kit::escape::closes(&ctx);
        if escape || (outside && !fresh) {
            self.why = None;
        }
        match shown.pressed {
            Some(Pressed::Copy) => {
                if let Some(text) = app.failure_details(node) {
                    ctx.copy_text(text);
                    app.toast(Status::Ok, failure::COPIED);
                }
            }
            Some(Pressed::Fix(fix)) => {
                app.run_fix(node, fix);
                if let FixAction::Select(first) = fix {
                    self.why = None;
                    self.reveal_node(rect, app, first);
                }
            }
            None => {}
        }
    }

    /// The probe `/panels/graph/failure`: the open pop-up.
    pub(super) fn why_probe(&self, app: &AppState) -> Value {
        let open = self.why.as_ref();
        let Some((node, e)) = open.and_then(|w| Some((w.node, app.failure_of(w.node)?))) else {
            return Value::Null;
        };
        let rows = e.rows().into_iter();
        json!({
            "node": node.0,
            "rows": rows
                .map(|(label, text)| (label.to_string(), json!(text)))
                .collect::<serde_json::Map<_, _>>(),
            "fix": e.action.as_ref().map(|(label, _)| label),
        })
    }
}

/// The lines of the card's tooltip: all answers but how to fix, which the pop-up has with its
/// button.
pub(super) fn tooltip(e: &Explanation) -> String {
    let rows = e
        .rows()
        .into_iter()
        .filter(|(label, _)| *label != failure::FIX_ROW);
    let lines: Vec<String> = rows.map(|(l, text)| format!("{l}: {text}")).collect();
    lines.join("\n")
}

#[derive(Clone, Copy)]
enum Pressed {
    Copy,
    Fix(FixAction),
}

struct ShownPopup {
    rect: Rect,
    pressed: Option<Pressed>,
}

/// Draw the pop-up at the right of `card`, or at the left when there is no room in `canvas`.
fn popup(
    ctx: &egui::Context,
    canvas: Rect,
    card: Rect,
    e: &Explanation,
    fresh: bool,
) -> ShownPopup {
    let t = tokens(ctx);
    let width = WIDTH + 2.0 * (PAD + metrics::BORDER);
    let right = card.right() + GAP;
    let left = card.left() - GAP - width;
    let x = if right + width <= canvas.right() || left < canvas.left() {
        right
    } else {
        left
    };
    let area = egui::Area::new(egui::Id::unique("terrane-graph-why-popup"))
        .order(Order::Foreground)
        .fixed_pos(pos2(x, card.top().max(canvas.top() + GAP)))
        .constrain_to(ctx.content_rect().shrink(GAP))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(t.card)
                .stroke(Stroke::new(metrics::BORDER, t.control_border))
                .corner_radius(metrics::RADIUS_SURFACE)
                .inner_margin(egui::Margin::same(PAD as i8))
                .shadow(ui.visuals().popup_shadow)
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    ui.label(TextRole::Title.rich(failure::TITLE).color(t.text));
                    ui.add_space(2.0);
                    for (label, text) in e.rows() {
                        labelled_text(ui, LABEL_WIDTH, label, text);
                    }
                    ui.add_space(6.0);
                    buttons(ui, e, fresh)
                })
                .inner
        });
    let rect = area.response.rect;
    HitRegistry::register(
        ctx,
        HitEntry::new(failure::TITLE, HitRole::Popover, rect).with_pane(PANE),
    );
    ShownPopup {
        rect,
        pressed: area.inner,
    }
}

/// The fix, when there is one, and "Copy details". The first one gets the focus when the pop-up
/// opens, so Enter does the fix and Tab goes to the other.
fn buttons(ui: &mut Ui, e: &Explanation, fresh: bool) -> Option<Pressed> {
    let mut pressed = None;
    ui.horizontal_wrapped(|ui| {
        let fix = e.action.as_ref().map(|(label, fix)| {
            let r = ui.add(Button::new(label));
            if r.clicked() {
                pressed = Some(Pressed::Fix(*fix));
            }
            r
        });
        let copy = ui.add(Button::new(failure::COPY).icon(Icon::Copy));
        if copy.clicked() {
            pressed = Some(Pressed::Copy);
        }
        if fresh {
            fix.unwrap_or(copy).request_focus();
        }
    });
    pressed
}
