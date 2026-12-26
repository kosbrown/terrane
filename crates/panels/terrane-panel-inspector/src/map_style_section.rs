//! "Map style" in the inspector (owner's request of 2026-12-24; design part D): one chip per
//! [`MapStyleKind`] that gives the colour Output a finished map look in one undo step, and
//! "Export color image..." that saves that colour as one image file.
//!
//! The section shows under Refine (an Import node, a node of a generated chain), on a colour
//! Output and on every node of the applied style. The applied style's chip has a check mark and
//! the value "Applied"; a click on it applies the style again (its nodes go back to the
//! style's values). Without a height Output the chips are unavailable and say why.
//!
//! The probe gets `map_style` (`applied`, `available`, `chips`: `kind`, `label`, `applied`).

use egui::Ui;
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::map_style::{
    MapStyleKind, NO_HEIGHT_OUTPUT, SECTION_TITLE, applied, can_apply,
};
use terrane_app_core::panel::AppCtx;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button};
use terrane_ui_kit::theme::tokens;

/// The value of the chip of the applied style.
pub const APPLIED: &str = "Applied";
/// The button that opens the Export color image sheet.
pub const EXPORT_BUTTON: &str = "Export color image...";
/// The line under the title.
pub const INTRO: &str = "Color the whole map in one step. Undo brings back your colors.";

/// The Map style section; fills the probe's `map_style`.
pub(crate) fn map_style_ui(ui: &mut Ui, cx: &mut AppCtx<'_>, probe: &mut Value) {
    let t = tokens(ui.ctx());
    controls::section_header(ui, SECTION_TITLE).hit(ui, SECTION_TITLE, HitRole::Label);
    ui.add(egui::Label::new(TextRole::Caption.rich(INTRO).color(t.text_secondary)).wrap());
    let project = &cx.app.doc.project;
    let current = applied(project).map(|r| r.kind);
    let available = can_apply(project);
    let has_colour =
        terrane_app_core::map_style::export::colour_source(&project.graph, None).is_some();
    let mut clicked = None;
    let mut export = false;
    let mut chips = Vec::new();
    ui.horizontal_wrapped(|ui| {
        for kind in MapStyleKind::ALL {
            let is_applied = current == Some(kind);
            if chip(ui, kind, is_applied, available) {
                clicked = Some(kind);
            }
            chips.push(json!({
                "kind": kind.id(),
                "label": kind.label(),
                "applied": is_applied,
            }));
        }
    });
    if !available {
        ui.add(
            egui::Label::new(
                TextRole::Caption
                    .rich(NO_HEIGHT_OUTPUT)
                    .color(t.text_secondary),
            )
            .wrap(),
        )
        .hit(ui, NO_HEIGHT_OUTPUT, HitRole::Label);
    }
    ui.add_enabled_ui(has_colour, |ui| {
        export = ui
            .add(Button::new(EXPORT_BUTTON).dense(true))
            .on_hover_text("Save the color output as one image file, seen from the top.")
            .on_disabled_hover_text("There is no color output yet. Apply a map style first.")
            .hit(ui, EXPORT_BUTTON, HitRole::Button)
            .clicked();
    });
    probe["map_style"] = json!({
        "applied": current.map(MapStyleKind::id),
        "available": available,
        "chips": chips,
    });
    if let Some(kind) = clicked {
        cx.app.queue(Action::ApplyMapStyle(kind));
    }
    if export {
        cx.app.queue(Action::ExportColorImage);
    }
    ui.add_space(6.0);
}

/// One style chip; true when clicked. The applied style has a check mark and the value
/// [`APPLIED`] (icon and text, never colour alone).
fn chip(ui: &mut Ui, kind: MapStyleKind, is_applied: bool, available: bool) -> bool {
    let mut b = Button::new(kind.label()).dense(true);
    if is_applied {
        b = b.icon(Icon::Check);
    }
    let r = ui
        .add_enabled(available, b)
        .on_hover_text(kind.hover())
        .on_disabled_hover_text(NO_HEIGHT_OUTPUT);
    let name = if is_applied {
        format!("{}, {APPLIED}", kind.label())
    } else {
        kind.label().to_string()
    };
    r.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Button, available, &name);
        info.selected = Some(is_applied);
        info
    });
    let mut entry =
        HitEntry::from_response(kind.label(), HitRole::Button, &r).with_selected(is_applied);
    if is_applied {
        entry = entry.with_value(APPLIED);
    }
    HitRegistry::register(ui.ctx(), entry);
    r.clicked()
}
