//! Stepper field (K1): a numeric field with minus and plus buttons (seed, tile size, counts).
//!
//! Keyboard: Tab reaches the minus button, the field and the plus button; the field also steps
//! with Up and Down and accepts typed numbers.

use std::ops::RangeInclusive;

use egui::{DragValue, Response, Ui, Vec2, Widget};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::Icon;
use crate::theme::controls::IconButton;
use crate::theme::tokens;
use crate::tokens::metrics;

/// A numeric field with minus and plus buttons.
pub struct StepperField<'a> {
    label: String,
    value: &'a mut f64,
    range: RangeInclusive<f64>,
    step: f64,
    decimals: usize,
    width: f32,
    show_label: bool,
    suffix: String,
}

impl<'a> StepperField<'a> {
    /// A stepper over `range`, step 1, no decimals.
    pub fn new(label: impl Into<String>, value: &'a mut f64, range: RangeInclusive<f64>) -> Self {
        Self {
            label: label.into(),
            value,
            range,
            step: 1.0,
            decimals: 0,
            width: 72.0,
            show_label: false,
            suffix: String::new(),
        }
    }

    /// Step of the buttons and arrow keys.
    pub fn step(mut self, step: f64) -> Self {
        if step.is_finite() && step > 0.0 {
            self.step = step;
        }
        self
    }

    /// Decimals shown.
    pub fn decimals(mut self, d: usize) -> Self {
        self.decimals = d.min(8);
        self
    }

    /// Field width.
    pub fn width(mut self, w: f32) -> Self {
        self.width = w.max(metrics::MIN_TARGET);
        self
    }

    /// A unit after the number, inside the field (`" m"`): it is part of the value that
    /// assistive technology reads.
    pub fn suffix(mut self, suffix: impl Into<String>) -> Self {
        self.suffix = suffix.into();
        self
    }

    /// Show the label to the left.
    pub fn show_label(mut self, show: bool) -> Self {
        self.show_label = show;
        self
    }
}

/// `value + delta`, clamped to `range` (NaN becomes the start).
pub fn stepped(value: f64, delta: f64, range: &RangeInclusive<f64>) -> f64 {
    let (lo, hi) = if range.start() <= range.end() {
        (*range.start(), *range.end())
    } else {
        (*range.end(), *range.start())
    };
    let v = if value.is_finite() { value } else { lo };
    (v + delta).clamp(lo, hi)
}

impl Widget for StepperField<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let StepperField {
            label,
            value,
            range,
            step,
            decimals,
            width,
            show_label,
            suffix,
        } = self;
        let label_w = if show_label {
            crate::theme::controls::text_width(ui, &label, TextRole::Label) + 8.0
        } else {
            0.0
        };
        let total = label_w + 2.0 * metrics::CONTROL_HEIGHT_DENSE + width + 4.0;
        crate::theme::controls::ltr_row(ui, Vec2::new(total, metrics::CONTROL_HEIGHT_DENSE), |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if show_label {
                ui.add(
                    egui::Label::new(TextRole::Label.rich(&label).color(t.text_secondary))
                        .selectable(false),
                );
                ui.add_space(6.0 - 2.0);
            }
            let minus_label = format!("Decrease {label}");
            let plus_label = format!("Increase {label}");
            let minus = ui.add(IconButton::new(Icon::Minus, minus_label.as_str()).tooltip(false));
            let field = ui.add_sized(
                Vec2::new(width, metrics::CONTROL_HEIGHT_DENSE),
                DragValue::new(value)
                    .range(range.clone())
                    .speed(step)
                    .fixed_decimals(decimals)
                    .suffix(suffix),
            );
            let field = field.accessible_name(label.as_str());
            let plus = ui.add(IconButton::new(Icon::Plus, plus_label.as_str()).tooltip(false));
            let mut changed = false;
            if minus.clicked() {
                *value = stepped(*value, -step, &range);
                changed = true;
            }
            if plus.clicked() {
                *value = stepped(*value, step, &range);
                changed = true;
            }
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response(label.as_str(), HitRole::NumberField, &field)
                    .with_value(format!("{:.decimals$}", *value)),
            );
            let mut r = field.union(minus).union(plus);
            if changed {
                r.mark_changed();
            }
            r
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stepping_clamps() {
        assert_eq!(stepped(5.0, 1.0, &(0.0..=5.0)), 5.0);
        assert_eq!(stepped(5.0, -1.0, &(0.0..=5.0)), 4.0);
        assert_eq!(stepped(f64::NAN, 1.0, &(2.0..=5.0)), 3.0);
        assert_eq!(stepped(0.0, -1.0, &(5.0..=2.0)), 2.0);
    }
}
