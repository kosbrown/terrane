//! "Generate heightmap" in the inspector (M4 guide, user request "if heightmap not imported,
//! have a button to generate one"):
//!
//! - [`InspectorPanel::import_empty_state`]: an Import node without a file, or whose file
//!   cannot be read, shows "Choose file..." (the node's own file browser) and "Generate
//!   heightmap" (the sheet, which puts a generated chain in the node's place).
//! - [`InspectorPanel::generated_section_ui`]: a node of a generated chain shows the section
//!   "Generated heightmap": the kind and seed, "New seed" (one undo step), "Save as
//!   heightmap..." and the Refine chips, which insert after the chain as they do after an
//!   Import node, then the Map style chips ([`crate::map_style_section`]).
//!
//! The probe gets `import_empty` (bool) and `generated` (`kind`, `seed`, `nodes`).

use egui::{CornerRadius, Stroke, Ui};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::generate::{
    GENERATE_PANEL, GenTarget, GenerateRequest, Generated, RESEED_LABEL, SAVE_AS_LABEL, TITLE,
    next_seed, reseed,
};
use terrane_app_core::panel::AppCtx;
use terrane_app_core::refine::RefineCtx;
use terrane_core::graph::NodeId;
use terrane_core::params::ParamKind;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitExt, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::controls::{self, Button, ButtonKind};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use crate::import_settings::refine_ui;
use crate::panel::InspectorPanel;
use crate::param_ui::Request;

/// Title of the section of a generated chain.
pub const GENERATED_TITLE: &str = "Generated heightmap";
/// The button of the empty state that opens the node's file browser.
pub const CHOOSE_FILE: &str = "Choose file...";
/// The empty state's first line: no file yet, or the file cannot be read.
pub const NO_FILE_LINE: &str = "No height image yet.";
pub const BAD_FILE_LINE: &str = "The height image cannot be read.";
/// The empty state's second line.
pub const EMPTY_HINT: &str = "Choose a file, or generate a heightmap in its place.";

impl InspectorPanel {
    /// The empty state of an Import node without a usable file (`bad_file`: a file is set but
    /// the node cannot read it); fills the probe's `import_empty`.
    pub(crate) fn import_empty_state(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        spec: &'static NodeSpec,
        id: NodeId,
        bad_file: bool,
        probe: &mut Value,
    ) {
        let t = tokens(ui.ctx());
        let mut choose = false;
        let mut generate = false;
        egui::Frame::new()
            .inner_margin(8.0)
            .corner_radius(CornerRadius::same(metrics::RADIUS_CONTROL))
            .stroke(Stroke::new(metrics::BORDER, t.separator))
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let size = egui::vec2(metrics::ICON, metrics::ICON);
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    icons::paint(ui, rect, Icon::Info, metrics::ICON, t.text_secondary);
                    ui.vertical(|ui| {
                        let line = if bad_file { BAD_FILE_LINE } else { NO_FILE_LINE };
                        ui.add(egui::Label::new(TextRole::Body.rich(line).color(t.text)).wrap())
                            .hit(ui, line, HitRole::Label);
                        ui.add(
                            egui::Label::new(TextRole::Caption.rich(EMPTY_HINT).color(t.text_secondary))
                                .wrap(),
                        );
                    });
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    choose = ui
                        .add(Button::new(CHOOSE_FILE).dense(true))
                        .on_hover_text("Choose a height image for this Import node.")
                        .hit(ui, CHOOSE_FILE, HitRole::Button)
                        .clicked();
                    generate = ui
                        .add(Button::new(TITLE).kind(ButtonKind::Primary).dense(true))
                        .on_hover_text("Put generated hills, mountains, dunes or an island in place of this node.")
                        .hit(ui, TITLE, HitRole::Button)
                        .clicked();
                });
            });
        probe["import_empty"] = json!(true);
        if choose {
            let filters = match spec.params.iter().find(|p| p.id == "file").map(|p| &p.kind) {
                Some(ParamKind::FilePath { filters }) => {
                    filters.iter().map(|f| (*f).to_string()).collect()
                }
                _ => Vec::new(),
            };
            let req = Request::ChooseFile {
                param: "file".into(),
                filters,
                current: String::new(),
            };
            self.handle_requests(ui, cx, Some(id), vec![req]);
        }
        if generate {
            let req = GenerateRequest {
                target: GenTarget::ReplaceImport(id),
            };
            cx.app.queue(Action::Panel(GENERATE_PANEL, Box::new(req)));
        }
        ui.add_space(6.0);
    }

    /// The "Generated heightmap" section of a node of the generated chain `record`; fills the
    /// probe's `generated` and `refine`.
    pub(crate) fn generated_section_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        record: &Generated,
        probe: &mut Value,
    ) {
        let t = tokens(ui.ctx());
        controls::section_header(ui, GENERATED_TITLE).hit(ui, GENERATED_TITLE, HitRole::Label);
        let summary = format!("{}, seed {}.", record.kind.label(), record.seed);
        ui.add(egui::Label::new(TextRole::Body.rich(&summary).color(t.text)).wrap())
            .hit(ui, &summary, HitRole::Label);
        let mut new_seed = false;
        let mut save = false;
        ui.horizontal_wrapped(|ui| {
            new_seed = ui
                .add(Button::new(RESEED_LABEL).dense(true))
                .on_hover_text("Make another terrain of the same kind.")
                .hit(ui, RESEED_LABEL, HitRole::Button)
                .clicked();
            save = ui
                .add(Button::new(SAVE_AS_LABEL).dense(true))
                .on_hover_text("Save the height as a 16-bit PNG that you can import again.")
                .hit(ui, SAVE_AS_LABEL, HitRole::Button)
                .clicked();
        });
        probe["generated"] = json!({
            "kind": record.kind.id(),
            "seed": record.seed,
            "nodes": record.nodes.iter().map(|n| n.0).collect::<Vec<_>>(),
        });
        if new_seed {
            let tx = reseed(&cx.app.doc.project, record, next_seed(record.seed));
            cx.app.queue(Action::Apply(tx));
        }
        if save {
            cx.app.queue(Action::SaveHeightmap);
        }
        if let Some(end) = record.end() {
            refine_ui(ui, cx, end, RefineCtx::default(), probe);
        }
        crate::map_style_section::map_style_ui(ui, cx, probe);
        ui.add_space(6.0);
    }
}
