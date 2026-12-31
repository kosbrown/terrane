//! The list "Colors" of the Node tab: what each color in the picture of the node means. The
//! names come from [`terrane_app_core::guide::colors`]; a node without an entry has no list.

use egui::{CornerRadius, Rect, Sense, Stroke, Ui, vec2};
use serde_json::{Value, json};
use terrane_app_core::guide::colors::{self, ColorName};
use terrane_core::params::Params;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::disclosure::Disclosure;

/// Heading of the list.
// PROPOSED word: docs/dev/v127/words.md
pub const TITLE: &str = "Colors";
/// Side of a color square, and its distance to the name.
const SQUARE: f32 = 12.0;
const GAP: f32 = 6.0;
const ROW_H: f32 = 20.0;

/// Shows the colors of the picture that `spec` makes with the settings `params` (all values).
pub(crate) fn color_names_ui(ui: &mut Ui, spec: &NodeSpec, params: &Params, probe: &mut Value) {
    let names = colors::of_node(spec.type_id, params);
    if names.is_empty() {
        return;
    }
    probe["colors"] = json!(names.iter().map(|c| c.name.as_str()).collect::<Vec<_>>());
    Disclosure::new(TITLE)
        .id_salt(("inspector-colors", spec.type_id))
        .default_open(true)
        .trailing(names.len().to_string())
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(14.0, 2.0);
                for c in names {
                    color_ui(ui, c);
                }
            });
            ui.add_space(6.0);
        });
}

/// One color square with its name. Both stay on one line.
fn color_ui(ui: &mut Ui, c: &ColorName) {
    let t = tokens(ui.ctx());
    let text = ui
        .painter()
        .layout_no_wrap(c.name.clone(), TextRole::Label.font(), t.text);
    let size = vec2(SQUARE + GAP + text.size().x, ROW_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let square = Rect::from_center_size(
        rect.left_center() + vec2(SQUARE / 2.0, 0.0),
        vec2(SQUARE, SQUARE),
    );
    let [r, g, b] = c.rgb;
    let p = ui.painter();
    // the edge keeps a dark color visible on the dark panel and a light one on the light panel
    p.rect(
        square,
        CornerRadius::same(2),
        egui::Color32::from_rgb(r, g, b),
        Stroke::new(metrics::BORDER, t.control_border),
        egui::StrokeKind::Outside,
    );
    let at = egui::pos2(square.right() + GAP, rect.center().y - text.size().y / 2.0);
    p.galley(at, text, t.text);
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(c.name.as_str(), HitRole::Label, &resp)
            .with_value(format!("#{r:02x}{g:02x}{b:02x}")),
    );
}
