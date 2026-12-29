//! Two number fields for an image size, width x height in pixels, with their names above them.
//! The inspector and the Build tab show the same fields, so they look and work the same.
//!
//! A typed number counts on Enter or when the focus leaves the field, not at each digit: "800" is
//! then one change and not the sizes 8, 80 and 800.

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::tokens;
use crate::tokens::metrics;
use egui::{Align2, DragValue, Sense, Ui, vec2};
use std::ops::RangeInclusive;

/// The names of the two fields (also for scripts and screen readers).
pub const WIDTH_LABEL: &str = "Width, px";
pub const HEIGHT_LABEL: &str = "Height, px";
/// The sign between the fields.
const TIMES: &str = "x";
const TIMES_WIDTH: f32 = 12.0;
const GAP: f32 = 6.0;
/// Pixels for each point of a drag on a field.
const DRAG_SPEED: f64 = 4.0;

/// Draws the fields; returns the new size when one of them changed.
pub fn image_size_field(
    ui: &mut Ui,
    size: [u32; 2],
    range: RangeInclusive<u32>,
) -> Option<[u32; 2]> {
    let mut new = size;
    let field_width =
        ((ui.available_width() - TIMES_WIDTH - 2.0 * GAP) / 2.0).max(metrics::MIN_TARGET);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        // The names are one row and the fields another: both fields stand at the same height.
        name(ui, WIDTH_LABEL, field_width);
        ui.add_space(TIMES_WIDTH + GAP);
        name(ui, HEIGHT_LABEL, field_width);
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        number(ui, WIDTH_LABEL, &mut new[0], range.clone(), field_width);
        let color = tokens(ui.ctx()).text_secondary;
        let times = egui::Label::new(TextRole::Label.rich(TIMES).color(color));
        ui.add_sized(vec2(TIMES_WIDTH, metrics::CONTROL_HEIGHT_DENSE), times);
        number(ui, HEIGHT_LABEL, &mut new[1], range, field_width);
    });
    (new != size).then_some(new)
}

/// The name of a field, as wide as the field.
fn name(ui: &mut Ui, text: &str, width: f32) {
    let color = tokens(ui.ctx()).text_secondary;
    let height = ui.text_style_height(&egui::TextStyle::Body);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    ui.painter().text(
        rect.left_center(),
        Align2::LEFT_CENTER,
        text,
        TextRole::Caption.font(),
        color,
    );
}

fn number(ui: &mut Ui, label: &str, value: &mut u32, range: RangeInclusive<u32>, width: f32) {
    // The range counts only for what the user types or drags: a size that comes from a world
    // outside it is shown as it is.
    let drag = DragValue::new(value)
        .range(range)
        .clamp_existing_to_range(false)
        .update_while_editing(false)
        .speed(DRAG_SPEED);
    let field = ui
        .add_sized(vec2(width, metrics::CONTROL_HEIGHT_DENSE), drag)
        .accessible_name(label);
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::NumberField, &field).with_value(value.to_string()),
    );
}
