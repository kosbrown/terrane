//! What Auto connect did: a card over the graph with one line for each change and its reason.
//! It closes with its button, with Escape, and by itself at the next edit.

use egui::{Order, Rect, ScrollArea, Stroke, Ui, vec2};
use terrane_app_core::state::AppState;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::Button;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use super::PANE;

/// Width of the text, points.
const WIDTH: f32 = 360.0;
const PAD: f32 = 12.0;
/// Between the edge of the graph and the card.
const GAP: f32 = 10.0;
/// The title, the button and the spaces around the list.
const FRAME_H: f32 = 96.0;
/// The button that closes the card.
pub(super) const CLOSE: &str = "Close";

/// Draw the card in the top left corner of `canvas` while there is a report.
pub(super) fn ui(ui: &Ui, canvas: Rect, app: &mut AppState) {
    let old = |revision| revision != app.doc.revision();
    if app.ui.wire_report.as_ref().is_some_and(|r| old(r.revision)) {
        app.ui.wire_report = None;
    }
    let Some(report) = &app.ui.wire_report else {
        return;
    };
    let ctx = ui.ctx().clone();
    let t = tokens(&ctx);
    let area = egui::Area::new(egui::Id::unique("terrane-graph-wire-report"))
        .order(Order::Foreground)
        .fixed_pos(canvas.left_top() + vec2(GAP, GAP))
        .constrain_to(ctx.content_rect().shrink(GAP))
        .show(&ctx, |ui| {
            let frame = egui::Frame::new()
                .fill(t.card)
                .stroke(Stroke::new(metrics::BORDER, t.control_border))
                .corner_radius(metrics::RADIUS_SURFACE)
                .inner_margin(egui::Margin::same(PAD as i8))
                .shadow(ui.visuals().popup_shadow);
            let body = |ui: &mut Ui| {
                ui.set_width(WIDTH);
                ui.label(TextRole::Title.rich(&report.title).color(t.text));
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .max_height((canvas.height() - FRAME_H - 2.0 * GAP).max(80.0))
                    .show(ui, |ui| {
                        for line in &report.lines {
                            let text = TextRole::Label.rich(line).color(t.text);
                            let r = ui.add(egui::Label::new(text).wrap().selectable(true));
                            HitRegistry::register(
                                ui.ctx(),
                                HitEntry::from_response(line, HitRole::Label, &r).with_pane(PANE),
                            );
                            ui.add_space(4.0);
                        }
                    });
                ui.add_space(4.0);
                ui.add(Button::new(CLOSE)).clicked()
            };
            frame.show(ui, body).inner
        });
    HitRegistry::register(
        &ctx,
        HitEntry::new(report.title.as_str(), HitRole::Popover, area.response.rect).with_pane(PANE),
    );
    // one Escape closes one thing: a menu or a window over the card goes first
    let layer = area.response.layer_id;
    if area.inner || terrane_ui_kit::escape::closes_on_top(&ctx, layer) {
        app.ui.wire_report = None;
    }
}
