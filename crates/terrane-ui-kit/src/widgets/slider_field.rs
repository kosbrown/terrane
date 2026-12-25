//! Slider field (K1; inspector rows of the mockup: label, accent slider, 64 px numeric field).
//!
//! Keyboard: the slider takes focus with Tab; Left/Down and Right/Up step by `step`, with Shift
//! by ten steps, Home and End go to the ends. The value field is a JetBrains Mono drag value
//! that also accepts typed numbers (Enter commits). A field can name the start of its range
//! ([`SliderField::start_text`], e.g. "Auto (7.5 GiB)" for a budget where 0 means Auto).

use std::ops::RangeInclusive;

use egui::{
    CornerRadius, DragValue, EventFilter, Key, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2,
    Widget, WidgetInfo,
};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::tokens;
use crate::tokens::metrics;

/// Width of the numeric field.
pub const VALUE_WIDTH: f32 = 64.0;

/// A labelled slider with a numeric field.
pub struct SliderField<'a> {
    label: String,
    value: &'a mut f64,
    range: RangeInclusive<f64>,
    step: f64,
    decimals: usize,
    suffix: String,
    show_label: bool,
    start_text: Option<String>,
}

impl<'a> SliderField<'a> {
    /// A slider over `range` (step: 1/100 of the range until [`Self::step`] is set).
    pub fn new(label: impl Into<String>, value: &'a mut f64, range: RangeInclusive<f64>) -> Self {
        let span = (range.end() - range.start()).abs();
        Self {
            label: label.into(),
            value,
            range,
            step: if span > 0.0 { span / 100.0 } else { 1.0 },
            decimals: 2,
            suffix: String::new(),
            show_label: true,
            start_text: None,
        }
    }

    /// Keyboard and drag step.
    pub fn step(mut self, step: f64) -> Self {
        if step.is_finite() && step > 0.0 {
            self.step = step;
        }
        self
    }

    /// Decimals shown in the field.
    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals.min(8);
        self
    }

    /// Unit suffix in the field (e.g. `" m"`, `"°"`).
    pub fn suffix(mut self, suffix: impl Into<String>) -> Self {
        self.suffix = suffix.into();
        self
    }

    /// Hide the label line (the label is still the accessible name).
    pub fn show_label(mut self, show: bool) -> Self {
        self.show_label = show;
        self
    }

    /// Text the field shows, in place of the number and its unit, while the value is at the
    /// start of the range: a start value with a meaning of its own ("Auto (7.5 GiB)"). Screen
    /// readers and scripts read the same text.
    pub fn start_text(mut self, text: impl Into<String>) -> Self {
        self.start_text = Some(text.into());
        self
    }
}

/// `value` after a keyboard step: `steps` steps of `step`, clamped to `range`.
pub fn step_value(value: f64, range: &RangeInclusive<f64>, step: f64, steps: f64) -> f64 {
    let (lo, hi) = ordered(range);
    let v = if value.is_finite() { value } else { lo };
    (v + step * steps).clamp(lo, hi)
}

/// The value at fraction `t` (0..1) of `range`, snapped to `step` from the start.
pub fn value_at(range: &RangeInclusive<f64>, t: f64, step: f64) -> f64 {
    let (lo, hi) = ordered(range);
    let raw = lo + (hi - lo) * t.clamp(0.0, 1.0);
    let snapped = if step > 0.0 {
        lo + ((raw - lo) / step).round() * step
    } else {
        raw
    };
    snapped.clamp(lo, hi)
}

/// The fraction (0..1) of `value` in `range`.
pub fn fraction(range: &RangeInclusive<f64>, value: f64) -> f64 {
    let (lo, hi) = ordered(range);
    if hi > lo && value.is_finite() {
        ((value - lo) / (hi - lo)).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

fn ordered(range: &RangeInclusive<f64>) -> (f64, f64) {
    let (a, b) = (*range.start(), *range.end());
    if a <= b { (a, b) } else { (b, a) }
}

/// Width of the value field: [`VALUE_WIDTH`], wider when the value with its unit does not fit
/// (columns of fields stay aligned unless a value is too long for them).
pub fn value_field_width(ui: &Ui, v: f64, decimals: usize, suffix: &str) -> f32 {
    if !v.is_finite() {
        return VALUE_WIDTH;
    }
    field_width(ui, &format!("{v:.decimals$}"), suffix)
}

/// Width of a value field showing `text` (a start text: the whole text is the value).
fn text_field_width(ui: &Ui, text: &str) -> f32 {
    field_width(ui, text, "")
}

/// Width of a value field whose number reads `number` and whose unit reads `suffix`: at least
/// [`VALUE_WIDTH`]. The drag value draws the number in its monospace style and the unit in the
/// button font (" mm" is wider there than in the monospace font, " %" narrower) and adds about
/// 1.3 points to the text and its padding; the wider of the two estimates (all monospace, or each
/// part in its own font) plus [`FIELD_SLACK`] holds for every unit.
fn field_width(ui: &Ui, number: &str, suffix: &str) -> f32 {
    let width = |text: &str, style: egui::TextStyle| {
        egui::WidgetText::from(text)
            .into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, style)
            .size()
            .x
    };
    let mono = ui.style().drag_value_text_style.clone();
    let all_mono = width(&format!("{number}{suffix}"), mono.clone());
    let split = width(number, mono)
        + if suffix.is_empty() {
            0.0
        } else {
            width(suffix, egui::TextStyle::Button)
        };
    (all_mono.max(split) + 2.0 * ui.spacing().button_padding.x + FIELD_SLACK)
        .ceil()
        .max(VALUE_WIDTH)
}

/// Points added to the measured text of a value field: the drag value is about 1.3 points wider
/// than its text and padding, and a field that is even a fraction too narrow makes a side panel
/// grow every frame.
const FIELD_SLACK: f32 = 2.0;

/// Gap in points between the track and the value field.
const TRACK_GAP: f32 = 8.0;
/// The narrowest a track gets, in points.
const MIN_TRACK: f32 = 48.0;

/// Width of the track of a slider row `row_width` wide whose value field is `field_width` wide
/// (see [`value_field_width`]). The range histogram (HL12) uses it to end where the track ends.
pub fn track_width(row_width: f32, field_width: f32) -> f32 {
    (row_width - field_width - TRACK_GAP).max(MIN_TRACK)
}

impl Widget for SliderField<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let SliderField {
            label,
            value,
            range,
            step,
            decimals,
            suffix,
            show_label,
            start_text,
        } = self;
        let (lo, hi) = ordered(&range);
        if !value.is_finite() {
            *value = lo;
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if show_label {
                ui.add(
                    egui::Label::new(TextRole::Label.rich(&label).color(t.text_secondary))
                        .selectable(false),
                );
            }
            let row = Vec2::new(ui.available_width(), metrics::CONTROL_HEIGHT_DENSE);
            crate::theme::controls::ltr_row(ui, row, |ui| {
                ui.spacing_mut().item_spacing.x = TRACK_GAP;
                // The field grows past VALUE_WIDTH for long values or units ("200.0 m"); the
                // track gives way so the row never overflows its column (a side panel would
                // otherwise widen every frame and spill past the window).
                // Sized for the value before this frame's input (the field is laid out first).
                let field_w = match start_text.as_ref().filter(|_| *value == lo) {
                    Some(text) => text_field_width(ui, text),
                    None => value_field_width(ui, *value, decimals, &suffix),
                };
                let track_w = track_width(ui.available_width(), field_w);
                let (rect, mut slider) = ui.allocate_exact_size(
                    egui::vec2(track_w, metrics::CONTROL_HEIGHT_DENSE),
                    Sense::click_and_drag(),
                );
                let mut changed = false;
                // Pointer.
                if let Some(p) = slider.interact_pointer_pos()
                    && (slider.dragged() || slider.clicked())
                {
                    let tt = f64::from((p.x - rect.left() - 6.0) / (rect.width() - 12.0).max(1.0));
                    let nv = value_at(&range, tt, step);
                    if nv != *value {
                        *value = nv;
                        changed = true;
                    }
                    slider.request_focus();
                }
                // Keyboard.
                if slider.has_focus() {
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            slider.id,
                            EventFilter {
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                ..Default::default()
                            },
                        )
                    });
                    let (steps, home, end) = ui.input(|i| {
                        let mul = if i.modifiers.shift { 10.0 } else { 1.0 };
                        let up = i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::ArrowUp);
                        let down = i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::ArrowDown);
                        let pg = f64::from(i.key_pressed(Key::PageUp))
                            - f64::from(i.key_pressed(Key::PageDown));
                        (
                            (f64::from(up) - f64::from(down)) * mul + pg * 10.0,
                            i.key_pressed(Key::Home),
                            i.key_pressed(Key::End),
                        )
                    });
                    let nv = if home {
                        lo
                    } else if end {
                        hi
                    } else if steps != 0.0 {
                        step_value(*value, &range, step, steps)
                    } else {
                        *value
                    };
                    if nv != *value {
                        *value = nv;
                        changed = true;
                    }
                }
                if changed {
                    slider.mark_changed();
                }
                let v = *value;
                let start_at = |v: f64| start_text.as_ref().filter(|_| v == lo).cloned();
                let value_text = |v: f64| start_at(v).unwrap_or_else(|| format!("{v:.decimals$}"));
                let shown_start = start_at(v);
                slider.widget_info(|| {
                    let mut info = WidgetInfo::slider(ui.is_enabled(), v, &label);
                    info.current_text_value = shown_start.clone();
                    info
                });
                // Paint: 4 px rail, accent fill, 12 px thumb.
                if ui.is_rect_visible(rect) {
                    let cy = rect.center().y;
                    let rail = Rect::from_min_max(
                        egui::pos2(rect.left() + 6.0, cy - 2.0),
                        egui::pos2(rect.right() - 6.0, cy + 2.0),
                    );
                    let f = fraction(&range, v) as f32;
                    let x = rail.left() + rail.width() * f;
                    let p = ui.painter();
                    p.rect_filled(rail, CornerRadius::same(2), t.control_border);
                    p.rect_filled(
                        Rect::from_min_max(rail.min, egui::pos2(x, rail.max.y)),
                        CornerRadius::same(2),
                        t.accent,
                    );
                    let hot = slider.hovered() || slider.dragged();
                    let radius = if hot { 7.0 } else { 6.0 };
                    let thumb = if t.dark { t.text } else { t.field };
                    p.circle(egui::pos2(x, cy), radius, thumb, Stroke::new(2.0, t.accent));
                    if slider.has_focus() {
                        p.rect_stroke(
                            rect,
                            CornerRadius::same(metrics::RADIUS_CONTROL),
                            Stroke::new(metrics::FOCUS_RING, t.focus),
                            StrokeKind::Inside,
                        );
                    }
                }
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response(label.as_str(), HitRole::Slider, &slider)
                        .with_value(value_text(v)),
                );
                // Value field.
                let drag = DragValue::new(value)
                    .range(lo..=hi)
                    .speed(step)
                    .fixed_decimals(decimals);
                let drag = match shown_start {
                    Some(text) => drag.custom_formatter(move |_, _| text.clone()),
                    None => drag.suffix(suffix.as_str()),
                };
                let field = ui.add_sized(Vec2::new(field_w, metrics::CONTROL_HEIGHT_DENSE), drag);
                let field_label = format!("{label} value");
                let field = field.accessible_name(field_label.as_str());
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response(field_label.as_str(), HitRole::NumberField, &field)
                        .with_value(value_text(*value)),
                );
                slider.union(field)
            })
            .inner
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_maths() {
        let r = 0.0..=1.0;
        assert_eq!(step_value(0.5, &r, 0.1, 1.0), 0.6);
        assert_eq!(step_value(0.95, &r, 0.1, 1.0), 1.0);
        assert_eq!(step_value(f64::NAN, &r, 0.1, 1.0), 0.1);
        assert_eq!(value_at(&r, 0.333, 0.1), 0.30000000000000004);
        assert_eq!(value_at(&r, 2.0, 0.1), 1.0);
        assert_eq!(value_at(&(1.0..=0.0), 0.5, 0.0), 0.5);
        assert_eq!(fraction(&r, 0.25), 0.25);
        assert_eq!(fraction(&(0.0..=0.0), 0.25), 0.0);
        assert_eq!(fraction(&(10.0..=20.0), 30.0), 1.0);
    }

    #[test]
    fn a_long_value_with_a_unit_stays_inside_its_column() {
        let ctx = egui::Context::default();
        // the app's fonts: the unit is drawn in the button font, the number in JetBrains Mono
        crate::fonts::install(&ctx);
        crate::theme::Theme::dark().apply(&ctx);
        let column = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(300.0, 200.0));
        for (v, hi, suffix, dec) in [
            (200.0, 1000.0, " m", 2),
            (0.5, 1.0, "", 2),
            (16384.0, 16384.0, " m", 2),
            (2000.0, 10000.0, " mm", 0),
            (100.0, 100.0, " %", 1),
            (50.0, 100.0, " %", 1),
            (12.5, 50.0, " %", 1),
        ] {
            let mut right = f32::NAN;
            let mut field_w = 0.0;
            for _ in 0..3 {
                let mut out = ctx.run_ui(egui::RawInput::default(), |root| {
                    let mut ui = root.new_child(egui::UiBuilder::new().max_rect(column));
                    let mut x = v;
                    let r = ui.add(
                        SliderField::new("Radius", &mut x, 0.0..=hi)
                            .suffix(suffix)
                            .decimals(dec),
                    );
                    right = r.rect.right().max(ui.min_rect().right());
                    field_w = value_field_width(&ui, v, dec, suffix);
                });
                out.textures_delta.clear();
            }
            assert!(field_w >= VALUE_WIDTH);
            assert!(
                // even a fraction of a point too wide makes a side panel grow every frame
                right <= column.right() + 0.01,
                "{v}{suffix}: row ends at {right}, column at {}",
                column.right()
            );
        }
    }
}
