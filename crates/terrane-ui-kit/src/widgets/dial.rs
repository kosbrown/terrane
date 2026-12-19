//! Angle dial (K2; `Angle` params and `UiHint::Dial`): a 32 px dial with a pointer and a
//! numeric field in degrees.
//!
//! Convention: 0 degrees points right (east) and angles grow counter-clockwise on screen, as in
//! `Transform2D::rotate_deg`. By default the value wraps into `[0, 360)`; [`AngleDial::range`]
//! gives a clamped range instead (e.g. -90..90).
//!
//! Pointer: press or drag on the dial points it at the pointer; with Shift it snaps to 15
//! degrees. Keyboard (dial focused): Left/Down -1, Right/Up +1 (Shift: 15), PageUp/PageDown
//! +-45, Home 0. The field takes typed numbers.

use std::ops::RangeInclusive;

use egui::{
    DragValue, EventFilter, Key, Pos2, Response, Sense, Stroke, Ui, Vec2, Widget, WidgetInfo,
};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::controls::focus_ring;
use crate::theme::tokens;
use crate::tokens::metrics;

/// Diameter of the dial.
pub const DIAL_SIZE: f32 = 32.0;
/// Snap step with Shift.
pub const SNAP: f64 = 15.0;
/// Width of the numeric field.
pub const VALUE_WIDTH: f32 = 64.0;

/// Wrap degrees into `[0, 360)` (non-finite gives 0).
pub fn wrap_degrees(deg: f64) -> f64 {
    if !deg.is_finite() {
        return 0.0;
    }
    let w = deg.rem_euclid(360.0);
    if w >= 360.0 { 0.0 } else { w }
}

/// Angle in degrees (0 right, counter-clockwise on screen) of the screen offset `(dx, dy)`
/// (`dy` grows downwards), wrapped into `[0, 360)`; 0 for a zero offset.
pub fn angle_of(dx: f32, dy: f32) -> f64 {
    if dx == 0.0 && dy == 0.0 || !dx.is_finite() || !dy.is_finite() {
        return 0.0;
    }
    wrap_degrees(f64::from(-dy).atan2(f64::from(dx)).to_degrees())
}

/// The point at `deg` on a circle of `radius` around `center` (screen coordinates).
pub fn point_at(center: Pos2, radius: f32, deg: f64) -> Pos2 {
    let r = deg.to_radians();
    Pos2::new(
        center.x + radius * r.cos() as f32,
        center.y - radius * r.sin() as f32,
    )
}

/// `deg` rounded to a multiple of `step` (no change for a step that is not positive).
pub fn snap(deg: f64, step: f64) -> f64 {
    if step > 0.0 && step.is_finite() && deg.is_finite() {
        (deg / step).round() * step
    } else {
        deg
    }
}

/// The value kept in bounds: wrapped when `range` is `None`, else clamped.
pub fn fit(deg: f64, range: Option<&RangeInclusive<f64>>) -> f64 {
    match range {
        None => wrap_degrees(deg),
        Some(r) => {
            let (lo, hi) = if r.start() <= r.end() {
                (*r.start(), *r.end())
            } else {
                (*r.end(), *r.start())
            };
            if deg.is_finite() {
                deg.clamp(lo, hi)
            } else {
                lo.max(0.0_f64.min(hi))
            }
        }
    }
}

/// Map a pointer angle in `[0, 360)` into a clamped range (e.g. 270 becomes -90 for -180..180).
fn pointer_into(deg: f64, range: Option<&RangeInclusive<f64>>) -> f64 {
    match range {
        None => wrap_degrees(deg),
        Some(r) => {
            let alt = deg - 360.0;
            let lo = r.start().min(*r.end());
            let v = if deg > r.end().max(*r.start()) && alt >= lo {
                alt
            } else {
                deg
            };
            fit(v, Some(r))
        }
    }
}

/// An angle dial with a numeric field.
pub struct AngleDial<'a> {
    label: String,
    value: &'a mut f64,
    range: Option<RangeInclusive<f64>>,
    show_label: bool,
}

impl<'a> AngleDial<'a> {
    /// A dial for `value` in degrees.
    pub fn new(label: impl Into<String>, value: &'a mut f64) -> Self {
        Self {
            label: label.into(),
            value,
            range: None,
            show_label: true,
        }
    }

    /// Clamp to `range` (degrees) instead of wrapping into 0..360.
    pub fn range(mut self, range: RangeInclusive<f64>) -> Self {
        self.range = Some(range);
        self
    }

    /// Hide the label line (it stays the accessible name).
    pub fn show_label(mut self, show: bool) -> Self {
        self.show_label = show;
        self
    }
}

impl Widget for AngleDial<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let AngleDial {
            label,
            value,
            range,
            show_label,
        } = self;
        let range = range.as_ref();
        let start = fit(*value, range);
        if start != *value {
            *value = start;
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if show_label {
                ui.add(
                    egui::Label::new(TextRole::Label.rich(&label).color(t.text_secondary))
                        .selectable(false),
                );
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (rect, mut dial) =
                    ui.allocate_exact_size(Vec2::splat(DIAL_SIZE), Sense::click_and_drag());
                let mut changed = false;
                let c = rect.center();
                if let Some(p) = dial.interact_pointer_pos()
                    && (dial.dragged() || dial.clicked() || dial.is_pointer_button_down_on())
                {
                    let shift = ui.input(|i| i.modifiers.shift);
                    let mut deg = angle_of(p.x - c.x, p.y - c.y);
                    if shift {
                        deg = wrap_degrees(snap(deg, SNAP));
                    }
                    let nv = pointer_into(deg, range);
                    if (p - c).length() > 2.0 && nv != *value {
                        *value = nv;
                        changed = true;
                    }
                    dial.request_focus();
                }
                if dial.has_focus() {
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            dial.id,
                            EventFilter {
                                horizontal_arrows: true,
                                vertical_arrows: true,
                                ..Default::default()
                            },
                        )
                    });
                    let (delta, home) = ui.input(|i| {
                        let step = if i.modifiers.shift { SNAP } else { 1.0 };
                        let up = i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::ArrowUp);
                        let down = i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::ArrowDown);
                        let pg = f64::from(i.key_pressed(Key::PageUp))
                            - f64::from(i.key_pressed(Key::PageDown));
                        (
                            (f64::from(up) - f64::from(down)) * step + pg * 45.0,
                            i.key_pressed(Key::Home),
                        )
                    });
                    let nv = if home {
                        fit(0.0, range)
                    } else if delta != 0.0 {
                        fit(*value + delta, range)
                    } else {
                        *value
                    };
                    if nv != *value {
                        *value = nv;
                        changed = true;
                    }
                }
                if changed {
                    dial.mark_changed();
                }
                let v = *value;
                dial.widget_info(|| WidgetInfo::slider(ui.is_enabled(), v, &label));
                if ui.is_rect_visible(rect) {
                    let p = ui.painter();
                    let r = DIAL_SIZE * 0.5 - 1.0;
                    let border = if dial.hovered() || dial.dragged() {
                        t.control_border_hover
                    } else {
                        t.control_border
                    };
                    p.circle(c, r, t.field, Stroke::new(metrics::BORDER, border));
                    // Ticks every 90 degrees.
                    for k in 0..4 {
                        let d = f64::from(k) * 90.0;
                        p.line_segment(
                            [point_at(c, r - 4.0, d), point_at(c, r - 1.0, d)],
                            Stroke::new(1.0, t.text_secondary),
                        );
                    }
                    let tip = point_at(c, r - 3.0, v);
                    p.line_segment([c, tip], Stroke::new(2.0, t.accent));
                    p.circle_filled(c, 2.5, t.accent);
                    p.circle_filled(tip, 3.0, t.accent);
                    if dial.has_focus() {
                        p.circle_stroke(c, r + 2.0, Stroke::new(metrics::FOCUS_RING, t.focus));
                    }
                }
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response(label.as_str(), HitRole::Slider, &dial)
                        .with_value(format!("{v:.1}")),
                );
                let field_label = format!("{label} value");
                let (lo, hi) = match range {
                    Some(r) => (r.start().min(*r.end()), r.start().max(*r.end())),
                    None => (-720.0, 720.0),
                };
                let mut fv = *value;
                let field = ui.add_sized(
                    Vec2::new(VALUE_WIDTH, metrics::CONTROL_HEIGHT_DENSE),
                    DragValue::new(&mut fv)
                        .range(lo..=hi)
                        .speed(1.0)
                        .fixed_decimals(1)
                        .suffix("°"),
                );
                let field = field.accessible_name(field_label.as_str());
                if field.changed() {
                    let nv = fit(fv, range);
                    if nv != *value {
                        *value = nv;
                        dial.mark_changed();
                    }
                }
                focus_ring(ui, field.rect, &field);
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response(field_label.as_str(), HitRole::NumberField, &field)
                        .with_value(format!("{:.1}", *value)),
                );
                dial.union(field)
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
    fn wrap_and_snap() {
        assert_eq!(wrap_degrees(-90.0), 270.0);
        assert_eq!(wrap_degrees(720.0), 0.0);
        assert_eq!(wrap_degrees(f64::NAN), 0.0);
        assert_eq!(wrap_degrees(-1e-20), 0.0);
        assert_eq!(snap(22.0, 15.0), 15.0);
        assert_eq!(snap(23.0, 15.0), 30.0);
        assert_eq!(snap(23.0, 0.0), 23.0);
    }

    #[test]
    fn screen_angles() {
        assert_eq!(angle_of(1.0, 0.0), 0.0);
        assert!((angle_of(0.0, -1.0) - 90.0).abs() < 1e-9);
        assert!((angle_of(-1.0, 0.0) - 180.0).abs() < 1e-9);
        assert!((angle_of(0.0, 1.0) - 270.0).abs() < 1e-9);
        assert_eq!(angle_of(0.0, 0.0), 0.0);
        assert_eq!(angle_of(f32::NAN, 0.0), 0.0);
        let p = point_at(Pos2::new(10.0, 10.0), 5.0, 90.0);
        assert!((p.x - 10.0).abs() < 1e-5 && (p.y - 5.0).abs() < 1e-5);
    }

    #[test]
    fn ranges() {
        let r = -180.0..=180.0;
        assert_eq!(fit(200.0, Some(&r)), 180.0);
        assert_eq!(fit(200.0, None), 200.0);
        assert_eq!(fit(400.0, None), 40.0);
        assert_eq!(fit(f64::NAN, Some(&(10.0..=20.0))), 10.0);
        assert_eq!(fit(f64::NAN, Some(&r)), 0.0);
        assert_eq!(pointer_into(270.0, Some(&r)), -90.0);
        assert_eq!(pointer_into(90.0, Some(&r)), 90.0);
        assert_eq!(pointer_into(270.0, Some(&(0.0..=90.0))), 90.0);
        assert_eq!(pointer_into(270.0, None), 270.0);
    }
}
