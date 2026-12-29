//! The banner of a node with a problem, and under it the section "Why it failed": what, where,
//! when, why and how to fix, with "Copy details". The texts come from
//! [`terrane_app_core::failure`].
//!
//! Scripts read `banner`, `fix` and `failure` (`open`, `rows`).

use std::sync::Arc;
use std::time::Duration;

use egui::Ui;
use serde_json::{Value, json};
use terrane_app_core::engine_bridge::Issue;
use terrane_app_core::failure::{self, COPIED, COPY, Explanation, TITLE};
use terrane_app_core::panel::AppCtx;
use terrane_core::graph::NodeId;
use terrane_core::registry::Registry;
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{Button, ButtonKind};
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::banner::Banner;
use terrane_ui_kit::widgets::disclosure::Disclosure;
use terrane_ui_kit::widgets::labelled_text::labelled_text;

use crate::model::banner_for;

/// Width of the column with the row labels, points ("How to fix" fits).
const LABEL_WIDTH: f32 = 66.0;

/// Draw the banner of node `id` and, when it has no result, the section with all answers.
/// Returns true when something was drawn.
pub(crate) fn banner_ui(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    issues: &[Issue],
    id: NodeId,
    probe: &mut Value,
) -> bool {
    let reg: Arc<Registry> = cx.app.registry().clone();
    let Some(b) = banner_for(
        &cx.app.doc.project.graph,
        &reg,
        cx.app.bridge.statuses(),
        issues,
        id,
    ) else {
        return false;
    };
    probe["banner"] = json!(b.text);
    probe["fix"] = json!(b.fix.as_ref().map(|(label, _)| label));
    let mut banner = Banner::new(b.status, &b.text);
    if let Some((label, _)) = &b.fix {
        banner = banner.action(label, ButtonKind::Secondary);
    }
    if banner.show(ui).action
        && let Some((_, fix)) = b.fix
    {
        cx.app.run_fix(id, fix);
    }
    if let Some(e) = &b.failure {
        section_ui(ui, cx, &reg, id, e, probe);
    }
    true
}

/// The section "Why it failed" (closed at first).
fn section_ui(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    reg: &Registry,
    id: NodeId,
    e: &Explanation,
    probe: &mut Value,
) {
    let rows = e.rows();
    let shown = Disclosure::new(TITLE).default_open(false).show(ui, |ui| {
        for (label, text) in &rows {
            labelled_text(ui, LABEL_WIDTH, label, text);
        }
        ui.add_space(4.0);
        ui.add(Button::new(COPY).icon(Icon::Copy).dense(true))
            .clicked()
    });
    let copied = shown.body == Some(true);
    probe["failure"] = json!({
        "open": shown.open,
        "rows": rows
            .iter()
            .map(|(label, text)| ((*label).to_string(), json!(text)))
            .collect::<serde_json::Map<_, _>>(),
    });
    if shown.open && e.when.is_some() {
        // "12 s ago" goes on.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    }
    if copied
        && let Some(text) =
            failure::details(&cx.app.doc.project.graph, reg, cx.app.bridge.statuses(), id)
    {
        ui.ctx().copy_text(text);
        cx.app.toast(Status::Ok, COPIED);
    }
}
