//! Two number fields for an image size, width x height in pixels, with their names above them.
//! The inspector and the Build tab show the same fields, so they look and work the same.
//!
//! A typed number counts on Enter or when the focus leaves the field, not at each digit: "800" is
//! then one change and not the sizes 8, 80 and 800.

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::tokens;
use crate::tokens::metrics;
use egui::{Align2, DragValue, Rect, Sense, Ui, pos2, vec2};
use std::ops::RangeInclusive;

/// The names of the two fields (also for scripts and screen readers).
pub const WIDTH_LABEL: &str = "Width, px";
pub const HEIGHT_LABEL: &str = "Height, px";
/// The sign between the fields.
const TIMES: &str = "x";
const TIMES_WIDTH: f32 = 12.0;
const GAP: f32 = 6.0;
/// Between a name and its field.
const NAME_GAP: f32 = 2.0;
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
    // Fixed places: the names are one row and the fields another, at exactly the same height.
    let names = ui.text_style_height(&egui::TextStyle::Body);
    let fields = metrics::CONTROL_HEIGHT_DENSE;
    let total = vec2(
        2.0 * field_width + TIMES_WIDTH + 2.0 * GAP,
        names + NAME_GAP + fields,
    );
    let (rect, _) = ui.allocate_exact_size(total, Sense::hover());
    let second = rect.left() + field_width + TIMES_WIDTH + 2.0 * GAP;
    let color = tokens(ui.ctx()).text_secondary;
    let row = rect.top() + names + NAME_GAP;
    let texts = [
        (
            rect.left(),
            rect.top() + names / 2.0,
            Align2::LEFT_CENTER,
            WIDTH_LABEL,
        ),
        (
            second,
            rect.top() + names / 2.0,
            Align2::LEFT_CENTER,
            HEIGHT_LABEL,
        ),
        (
            second - GAP - TIMES_WIDTH / 2.0,
            row + fields / 2.0,
            Align2::CENTER_CENTER,
            TIMES,
        ),
    ];
    for (x, y, align, text) in texts {
        let font = TextRole::Caption.font();
        ui.painter().text(pos2(x, y), align, text, font, color);
    }
    let field = |x| Rect::from_min_size(pos2(x, row), vec2(field_width, fields));
    number(
        ui,
        WIDTH_LABEL,
        &mut new[0],
        range.clone(),
        field(rect.left()),
    );
    number(ui, HEIGHT_LABEL, &mut new[1], range, field(second));
    (new != size).then_some(new)
}

fn number(ui: &mut Ui, label: &str, value: &mut u32, range: RangeInclusive<u32>, rect: Rect) {
    // The range counts only for what the user types or drags: a size that comes from a world
    // outside it is shown as it is.
    let drag = DragValue::new(value)
        .range(range)
        .clamp_existing_to_range(false)
        .update_while_editing(false)
        .speed(DRAG_SPEED);
    let field = ui.put(rect, drag).accessible_name(label);
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::NumberField, &field).with_value(value.to_string()),
    );
}
