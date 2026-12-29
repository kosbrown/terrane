//! The banner of a node with a problem, and under it the section "Why it failed": what, where,
//! when, why and how to fix, with "Copy details". The texts come from
//! [`terrane_app_core::failure`].
//!
//! Scripts read `banner`, `fix` and `failure` (`open`, `rows`).

use std::sync::Arc;
use std::time::Duration;

use egui::{Align, Layout, Ui, vec2};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::engine_bridge::Issue;
use terrane_app_core::failure::{self, Explanation, FixAction};
use terrane_app_core::panel::AppCtx;
use terrane_core::graph::NodeId;
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{Button, ButtonKind};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::banner::Banner;
use terrane_ui_kit::widgets::disclosure::Disclosure;

use crate::model::banner_for;

/// Name of the section.
pub const TITLE: &str = "Why it failed";
/// Label of the copy button.
pub const COPY: &str = "Copy details";
/// Toast after a copy.
pub const COPIED: &str = "Details copied.";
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
        run_fix(cx, id, fix);
    }
    if let Some(e) = &b.failure {
        section_ui(ui, cx, &reg, id, e, probe);
    }
    true
}

fn run_fix(cx: &mut AppCtx<'_>, id: NodeId, fix: FixAction) {
    match fix {
        FixAction::ResetParams => {
            cx.app.queue(Action::Select(vec![id]));
            cx.app.queue(Action::ResetParams);
        }
        FixAction::Select(n) => cx.app.queue(Action::Select(vec![n])),
        FixAction::Retry => cx.app.schedule_preview(false),
        FixAction::FitInside => {
            let fit = Edit::SetParam {
                node: id,
                param: "fit".into(),
                value: Some(ParamValue::Enum("contain".into())),
            };
            cx.app.history.seal();
            cx.app.queue(Action::Apply(Transaction::single(fit)));
        }
    }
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
            row_ui(ui, label, text);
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

/// One answer: its label at the left, the text (which the pointer can select) at the right.
fn row_ui(ui: &mut Ui, label: &str, text: &str) {
    let t = tokens(ui.ctx());
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            vec2(LABEL_WIDTH, 0.0),
            Layout::left_to_right(Align::Min),
            |ui| {
                ui.set_min_width(LABEL_WIDTH);
                ui.add(
                    egui::Label::new(TextRole::Caption.rich(label).color(t.text_secondary))
                        .selectable(false),
                );
            },
        );
        let r = ui.add(
            egui::Label::new(TextRole::Label.rich(text).color(t.text))
                .wrap()
                .selectable(true),
        );
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(label, HitRole::Label, &r).with_value(text),
        );
    });
}
