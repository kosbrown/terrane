//! The Issues popover (plan 4 "Empty states and errors": node badge, inspector banner and the
//! Issues popover). A click on "Issues N" in the status bar opens it above the bar: one row per
//! issue of the preview (and of the GPU runtime) with its status word, the name of its node and
//! the reason (the same Why sentence as in the inspector); a row that names a node has a
//! "Select" button that selects the node. A blocked node has no row: the node that failed has
//! one. With no issues it shows an empty state.

use egui::{Context, CornerRadius, Frame, Margin, Stroke};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::engine_bridge::Issue;
use terrane_app_core::failure;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_core::graph::NodeId;
use terrane_panel_sidebar::statusbar::IssuesRequested;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{Button, tag};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, metrics};
use terrane_ui_kit::widgets::empty_state::EmptyState;

/// Title and HitRegistry label of the popover.
pub const TITLE: &str = "Issues";
/// Width of the popover in points.
const WIDTH: f32 = 420.0;
/// Distance from the bottom left of the window, in points: above the 26 px status bar.
const OFFSET_FROM_BOTTOM_LEFT: egui::Vec2 = egui::vec2(8.0, -34.0);

/// The popover's state.
#[derive(Default)]
pub struct IssuesPopover {
    open: bool,
    /// The pass in which a click outside closed it: the same click on "Issues N" must not open
    /// it again in the next pass.
    closed_in_pass: Option<u64>,
}

/// One row: an issue with the text to show.
struct Row {
    node: Option<NodeId>,
    status: Status,
    /// "<node>: <why>", or the text alone when no node is named.
    text: String,
}

impl Row {
    fn of(app: &AppState, i: &Issue) -> Self {
        let g = &app.doc.project.graph;
        let text = failure::issue_text(g, app.registry(), i);
        Self {
            node: i.node,
            status: i.status,
            text: match i.node {
                Some(n) => format!("{}: {text}", failure::node_name(g, app.registry(), n)),
                None => text,
            },
        }
    }
}

/// Panel id of the popover (it receives no actions; the id only names it).
pub const PANEL_ID: PanelId = PanelId("issues");

impl Panel for IssuesPopover {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        TITLE
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    /// Drawn from [`Panel::tick`]: the popover floats over the status bar.
    fn ui(&mut self, _ui: &mut egui::Ui, _cx: &mut AppCtx<'_>) {}

    /// Open or close on a status bar click, draw while open.
    fn tick(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        if cx.ext.remove::<IssuesRequested>().is_some() {
            let just_closed = self
                .closed_in_pass
                .is_some_and(|p| p + 1 >= ctx.cumulative_pass_nr());
            self.open = !self.open && !just_closed;
        }
        let issues: Vec<Row> = cx
            .app
            .bridge
            .issues()
            .iter()
            .map(|i| Row::of(cx.app, i))
            .collect();
        if self.open {
            self.show(ctx, cx, &issues);
        }
        cx.ext.get_or_default::<ScriptProbes>().set(
            "issues",
            json!({
                "open": self.open,
                "count": issues.len(),
                "rows": issues.iter().map(|i| &i.text).collect::<Vec<_>>(),
            }),
        );
    }
}

impl IssuesPopover {
    fn show(&mut self, ctx: &Context, cx: &mut AppCtx<'_>, issues: &[Row]) {
        let t = tokens(ctx);
        let frame = Frame::new()
            .fill(t.card)
            .stroke(Stroke::new(metrics::BORDER, t.control_border))
            .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
            .inner_margin(Margin::same(12))
            .shadow(ctx.style_of(ctx.theme()).visuals.popup_shadow);
        let mut select = None;
        let r = egui::Area::new(egui::Id::unique("terrane-issues-popover"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(ctx.content_rect().left_bottom() + OFFSET_FROM_BOTTOM_LEFT)
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.set_width(WIDTH);
                    ui.label(TextRole::Title.rich(TITLE).color(t.text));
                    if issues.is_empty() {
                        EmptyState::new(
                            Icon::Success,
                            "No issues",
                            "Every node of the preview computed without a warning.",
                        )
                        .show(ui);
                    }
                    for (i, issue) in issues.iter().enumerate() {
                        if issue_row(ui, i, issue) {
                            select = issue.node;
                        }
                    }
                });
            });
        HitRegistry::register(ctx, HitEntry::new(TITLE, HitRole::Popover, r.response.rect));
        if let Some(node) = select {
            cx.app.queue(Action::Select(vec![node]));
        }
        let outside = r.response.clicked_elsewhere();
        if terrane_ui_kit::escape::closes_on_top(ctx, r.response.layer_id) || outside {
            self.open = false;
            self.closed_in_pass = Some(ctx.cumulative_pass_nr());
        }
    }
}

/// One issue; true when its Select button was pressed.
fn issue_row(ui: &mut egui::Ui, index: usize, issue: &Row) -> bool {
    let t = tokens(ui.ctx());
    let mut pressed = false;
    ui.push_id(index, |ui| {
        ui.horizontal(|ui| {
            tag(ui, status_word(issue.status), Some(issue.status));
            ui.add(
                egui::Label::new(TextRole::Body.rich(&issue.text).color(t.text))
                    .wrap()
                    .halign(egui::Align::Min),
            );
            if issue.node.is_some() {
                pressed = ui.add(Button::new("Select")).clicked();
            }
        });
    });
    pressed
}

/// The word that goes with a status colour (colour is never the only signal).
pub const fn status_word(s: Status) -> &'static str {
    match s {
        Status::Info => "Note",
        Status::Ok => "Done",
        Status::Warning => "Warning",
        Status::Error => "Error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_status_has_a_word() {
        assert_eq!(status_word(Status::Warning), "Warning");
        assert_eq!(status_word(Status::Error), "Error");
        assert_ne!(status_word(Status::Info), status_word(Status::Ok));
    }
}
