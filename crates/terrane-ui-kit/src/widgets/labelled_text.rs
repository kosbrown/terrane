//! A row with a short label at the left and a text at the right: the answers of "Why it failed" in
//! the properties and beside a node card.

use egui::{Align, Label, Layout, Ui, vec2};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::tokens;

/// Draw one row. The label column is `label_width` points wide; the pointer can select the text.
pub fn labelled_text(ui: &mut Ui, label_width: f32, label: &str, text: &str) {
    let t = tokens(ui.ctx());
    ui.horizontal_top(|ui| {
        let column = vec2(label_width, 0.0);
        ui.allocate_ui_with_layout(column, Layout::left_to_right(Align::Min), |ui| {
            ui.set_min_width(label_width);
            let label = TextRole::Caption.rich(label).color(t.text_secondary);
            ui.add(Label::new(label).selectable(false));
        });
        let text_label = Label::new(TextRole::Label.rich(text).color(t.text));
        let r = ui.add(text_label.wrap().selectable(true));
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(label, HitRole::Label, &r).with_value(text),
        );
    });
}
