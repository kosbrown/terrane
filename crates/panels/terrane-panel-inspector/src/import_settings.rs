//! "Import settings" and "Refine" at the top of the Node tab of an Import node (M4 guide design,
//! A.5 and B). Import settings show the file (size, bits) and the few values a first import
//! needs: Pixel size, Width and Depth (the document world) and Low and High (the node; in a
//! starter document also the world height range, in the same undo step). Right after an import
//! the section has an accent outline and a line that says what to check. Refine shows one chip
//! per node that adjusts the surface; a click inserts the node ready wired (one undo step), and a
//! chip of a node the chain has already shows a check mark and "Added" and selects that node.
//!
//! The file's facts are read on an IO thread ([`FactsCache`]), never on the UI thread.

use std::path::{Path, PathBuf};

use egui::{CornerRadius, Stroke, Ui};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::engine_bridge::NodeState;
use terrane_app_core::import::{
    EIGHT_BIT_NOTICE, FactsCache, FileFacts, ImportHighlight, pixel_size_of, set_heights,
    set_pixel_size, world_follows,
};
use terrane_app_core::panel::AppCtx;
use terrane_app_core::refine::{self, RefineCtx, RefineKind, RefinePlan, frames_of};
use terrane_core::graph::{NodeDoc, NodeId};
use terrane_core::params::{ParamValue, Params};
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::pace;
use terrane_ui_kit::theme::controls::{self, Button};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, metrics};

use crate::doc_props::{number, with_size};
use crate::model::effective_value;
use crate::node_tab::labelled;
use crate::panel::InspectorPanel;

/// Type id of the node these sections belong to.
pub const IMPORT_TYPE: &str = terrane_app_core::import::IMPORT_TYPE;
/// Section titles (their HitRegistry labels).
pub const SETTINGS_TITLE: &str = "Import settings";
pub const REFINE_TITLE: &str = "Refine";
/// The line shown right after an import.
pub const CHECK_LINE: &str = "Check the size and height of the terrain.";
/// The caption under Low and High in a starter document.
pub const FOLLOWS_CAPTION: &str = "The world height range follows Low and High.";
/// The caption under Low and High when the world is shared.
pub const SHARED_CAPTION: &str = "The world is shared with the other nodes.";
/// The value of a chip whose node is there already.
pub const ADDED: &str = "Added";
/// Width of the outline right after an import.
const HIGHLIGHT_STROKE: f32 = 2.0;

impl InspectorPanel {
    /// Import settings and Refine for an Import node; fills the probe's `import_settings` and
    /// `refine`.
    pub(crate) fn import_sections_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        spec: &'static NodeSpec,
        id: NodeId,
        nd: &NodeDoc,
        probe: &mut Value,
    ) {
        let highlighted = cx
            .ext
            .get::<ImportHighlight>()
            .and_then(ImportHighlight::node)
            == Some(id);
        let file = file_of(spec, &nd.params);
        let waited = cx.ext.get::<FactsCache>().is_some_and(FactsCache::busy);
        let facts = file.as_deref().and_then(|p| {
            cx.ext
                .get_or_default::<FactsCache>()
                .get_or_request(cx.app, p)
                .cloned()
        });
        if cx.ext.get::<FactsCache>().is_some_and(FactsCache::busy) {
            pace::wait_frame(ui.ctx());
        } else if waited {
            pace::settle(ui.ctx());
        }
        // no usable file: offer to choose one or to generate a heightmap in its place
        let unreadable = matches!(facts, Some(Err(_))) && node_failed(cx, id);
        if file.is_none() || unreadable {
            self.import_empty_state(ui, cx, spec, id, file.is_some(), probe);
            return;
        }
        let changed = self.settings_ui(
            ui,
            cx,
            spec,
            id,
            nd,
            file.as_deref(),
            facts.as_ref(),
            highlighted,
            probe,
        );
        if changed && highlighted {
            cx.ext.insert(ImportHighlight::default());
        }
        let pixel_m = facts
            .as_ref()
            .and_then(|f| f.as_ref().ok())
            .and_then(|f| pixel_size_of(&cx.app.doc.project.world, f.size_px));
        refine_ui(ui, cx, id, RefineCtx { pixel_m }, probe);
        crate::map_style_section::map_style_ui(ui, cx, probe);
        ui.add_space(6.0);
    }

    /// The Import settings section; returns true when the user changed a field.
    #[allow(clippy::too_many_arguments)]
    fn settings_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        spec: &'static NodeSpec,
        id: NodeId,
        nd: &NodeDoc,
        file: Option<&Path>,
        facts: Option<&Result<FileFacts, String>>,
        highlighted: bool,
        probe: &mut Value,
    ) -> bool {
        controls::section_header(ui, SETTINGS_TITLE).hit(ui, SETTINGS_TITLE, HitRole::Label);
        let t = tokens(ui.ctx());
        let world = cx.app.doc.project.world.clone();
        let follows = world_follows(&cx.app.doc.project) == Some(id);
        let low = float_of(spec, &nd.params, "low");
        let high = float_of(spec, &nd.params, "high");
        let ok_facts = facts.and_then(|f| f.as_ref().ok());
        let drag = ui.input(|i| i.pointer.any_down());
        let mut edit: Option<(Transaction, &'static str)> = None;
        let frame = egui::Frame::new()
            .inner_margin(8.0)
            .corner_radius(CornerRadius::same(metrics::RADIUS_CONTROL))
            .stroke(if highlighted {
                Stroke::new(HIGHLIGHT_STROKE, t.accent)
            } else {
                Stroke::new(metrics::BORDER, t.separator)
            });
        frame.show(ui, |ui| {
            if highlighted {
                ui.add(egui::Label::new(TextRole::Label.rich(CHECK_LINE).color(t.text)).wrap())
                    .hit(ui, CHECK_LINE, HitRole::Label);
            }
            file_line(ui, file, facts);
            if let Some(f) = ok_facts
                && let Some(px) = pixel_size_of(&world, f.size_px)
            {
                let mut v = px;
                labelled(ui, "Pixel size", |ui| {
                    if number(ui, "Pixel size", &mut v, 0.1, " m").changed()
                        && let Some(w) = set_pixel_size(&world, f.size_px, v)
                    {
                        edit = Some((Transaction::single(Edit::SetWorld(w)), "world"));
                    }
                });
            }
            let size = world.rect.size();
            let mut sz = [size.x, size.y];
            labelled(ui, "Width", |ui| {
                if number(ui, "World width", &mut sz[0], 16.0, " m").changed() {
                    let w = with_size(&world, sz);
                    edit = Some((Transaction::single(Edit::SetWorld(w)), "world"));
                }
            });
            labelled(ui, "Depth", |ui| {
                if number(ui, "World depth", &mut sz[1], 16.0, " m").changed() {
                    let w = with_size(&world, sz);
                    edit = Some((Transaction::single(Edit::SetWorld(w)), "world"));
                }
            });
            let (mut lo, mut hi) = (low, high);
            labelled(ui, "Low", |ui| {
                if number(ui, "Import low height", &mut lo, 1.0, " m").changed() {
                    edit = Some((set_heights(&cx.app.doc.project, id, lo, hi), "heights"));
                }
            });
            labelled(ui, "High", |ui| {
                if number(ui, "Import high height", &mut hi, 1.0, " m").changed() {
                    edit = Some((set_heights(&cx.app.doc.project, id, lo, hi), "heights"));
                }
            });
            let caption = if follows {
                FOLLOWS_CAPTION
            } else {
                SHARED_CAPTION
            };
            ui.add(
                egui::Label::new(TextRole::Caption.rich(caption).color(t.text_secondary)).wrap(),
            );
            if ok_facts.is_some_and(FileFacts::is_eight_bit) {
                eight_bit_note(ui, &deband_of(spec, &nd.params));
            }
        });
        probe["import_settings"] = json!({
            "file": file.map(|p| p.display().to_string()),
            "facts": ok_facts.map(|f| json!({"size_px": f.size_px, "bits": f.bits})),
            "pixel_m": ok_facts.and_then(|f| pixel_size_of(&world, f.size_px)),
            "world": [world.rect.size().x, world.rect.size().y],
            "low": low,
            "high": high,
            "follows": follows,
            "eight_bit": ok_facts.is_some_and(FileFacts::is_eight_bit),
            "highlight": highlighted,
        });
        let Some((mut tx, key)) = edit else {
            return false;
        };
        if drag {
            tx = tx.coalescing(format!("inspector/import/{}/{key}", id.0));
            self.gesture = true;
        }
        cx.app.queue(Action::Apply(tx));
        true
    }
}

/// The Refine chips after the height chain that starts at `import` (an Import node or the
/// last node of a generated chain); fills the probe's `refine`.
pub(crate) fn refine_ui(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    import: NodeId,
    ctx: RefineCtx,
    probe: &mut Value,
) {
    controls::section_header(ui, REFINE_TITLE).hit(ui, REFINE_TITLE, HitRole::Label);
    let reg = cx.app.registry().clone();
    let graph = cx.app.doc.project.graph.clone();
    let mut chips = Vec::new();
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        for kind in RefineKind::ALL {
            let Some(spec) = reg.spec(kind.type_id()) else {
                continue; // the pack is not installed: no chip
            };
            let added = refine::existing(&graph, &reg, import, kind);
            let mut b = Button::new(spec.label).dense(true);
            if added.is_some() {
                b = b.icon(Icon::Check);
            }
            let name = match added {
                Some(_) => format!("{}, {ADDED}", spec.label),
                None => spec.label.to_string(),
            };
            let r = ui.add(b).on_hover_text(kind.hover());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &name));
            let mut entry = HitEntry::from_response(spec.label, HitRole::Button, &r);
            if added.is_some() {
                entry = entry.with_value(ADDED);
            }
            HitRegistry::register(ui.ctx(), entry);
            if r.clicked() {
                clicked = Some((kind, added));
            }
            chips.push(json!({
                "kind": kind.id(),
                "label": spec.label,
                "added": added.is_some(),
                "node": added.map(|n| n.0),
            }));
        }
    });
    probe["refine"] = json!(chips);
    match clicked {
        Some((_, Some(existing))) => cx.app.queue(Action::Select(vec![existing])),
        Some((kind, None)) => {
            let frames = frames_of(&cx.app.doc.project.settings);
            match refine::plan(&graph, &reg, import, kind, ctx, &frames) {
                // the Import node stays selected, so several chips can be clicked in a row
                Ok(RefinePlan::Insert { tx, .. }) => cx.app.queue(Action::Apply(tx)),
                Ok(RefinePlan::Existing(n)) => cx.app.queue(Action::Select(vec![n])),
                Err(e) => cx.app.toast(Status::Warning, e),
            }
        }
        None => {}
    }
}

/// True when the node's last evaluation failed (a file that cannot be read; a relative path the
/// node resolves itself is not counted while the node works).
fn node_failed(cx: &AppCtx<'_>, id: NodeId) -> bool {
    cx.app
        .bridge
        .node_status(id)
        .is_some_and(|s| matches!(s.state, NodeState::Error(_)))
}

/// "alps.png - 2048 x 2048 px, 16-bit PNG", or what is going on with the file.
fn file_line(ui: &mut Ui, file: Option<&Path>, facts: Option<&Result<FileFacts, String>>) {
    let t = tokens(ui.ctx());
    let text = match (file, facts) {
        (None, _) => "No file yet. Choose one in File below.".to_string(),
        (Some(p), None) => format!("{}: reading the file.", file_name(p)),
        (Some(p), Some(Ok(f))) => format!("{} - {}", file_name(p), f.describe(p)),
        (Some(p), Some(Err(e))) => format!("{}: {e}", file_name(p)),
    };
    ui.add(egui::Label::new(TextRole::Caption.rich(&text).color(t.text_secondary)).wrap());
}

/// The 8-bit notice: an info icon and the node's own warning, with the Deband value (icon and
/// text, never colour alone).
fn eight_bit_note(ui: &mut Ui, deband: &str) {
    let t = tokens(ui.ctx());
    let deband_line = match deband {
        "off" => "Deband is off.",
        "on" => "Deband is on.",
        _ => "Deband is on (Auto).",
    };
    let text = format!("{EIGHT_BIT_NOTICE} {deband_line}");
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(metrics::ICON, metrics::ICON),
            egui::Sense::hover(),
        );
        icons::paint(ui, rect, Icon::Info, metrics::ICON, t.text_secondary);
        ui.add(egui::Label::new(TextRole::Caption.rich(&text).color(t.text_secondary)).wrap())
            .hit(ui, "8-bit notice", HitRole::Label);
    });
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

/// The node's file, when one is chosen.
fn file_of(spec: &NodeSpec, params: &Params) -> Option<PathBuf> {
    let p = spec.params.iter().find(|p| p.id == "file")?;
    match effective_value(p, params) {
        ParamValue::FilePath(f) if !f.trim().is_empty() => Some(PathBuf::from(f.trim())),
        _ => None,
    }
}

fn float_of(spec: &NodeSpec, params: &Params, id: &str) -> f64 {
    spec.params
        .iter()
        .find(|p| p.id == id)
        .and_then(|p| match effective_value(p, params) {
            ParamValue::Float(v) => Some(v),
            _ => None,
        })
        .unwrap_or(0.0)
}

fn deband_of(spec: &NodeSpec, params: &Params) -> String {
    spec.params
        .iter()
        .find(|p| p.id == "deband")
        .and_then(|p| match effective_value(p, params) {
            ParamValue::Enum(v) => Some(v),
            _ => None,
        })
        .unwrap_or_else(|| "auto".into())
}
