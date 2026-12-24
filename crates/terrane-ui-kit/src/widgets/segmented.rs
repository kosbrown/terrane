//! Segmented control (K1; `.tr-seg`): a field-coloured track with one button per option; the
//! selected option has the accent tint. 26 px high, each segment at least 24 x 24.
//!
//! Keyboard: Tab focuses the selected segment; Left and Right pick the previous or next option
//! (focus follows); Enter or Space picks the focused one.

use egui::{
    CornerRadius, EventFilter, Id, Key, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    Widget, WidgetInfo,
};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::tokens;
use crate::tokens::metrics;

/// Pick one of `options` into `selected`.
pub struct Segmented<'a> {
    label: String,
    selected: &'a mut usize,
    options: &'a [&'a str],
    prominent: bool,
}

impl<'a> Segmented<'a> {
    /// `label` names the group (accessible name, HitRegistry label of the group).
    pub fn new(label: impl Into<String>, selected: &'a mut usize, options: &'a [&'a str]) -> Self {
        Self {
            label: label.into(),
            selected,
            options,
            prominent: false,
        }
    }

    /// Fill the selected segment with the accent, for the main choice of a sheet: the default
    /// tint is quiet (about 1.1:1 against the field), the accent fill meets 3:1.
    pub fn prominent(mut self) -> Self {
        self.prominent = true;
        self
    }
}

/// The option index after a Left (`-1`) or Right (`+1`) key, clamped to the ends.
pub fn step_index(current: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let cur = current.min(len - 1) as i64;
    (cur + i64::from(delta)).clamp(0, len as i64 - 1) as usize
}

impl Widget for Segmented<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let pad = 8.0;
        let widths: Vec<f32> = self
            .options
            .iter()
            .map(|o| {
                (crate::theme::controls::text_width(ui, o, TextRole::Button) + 2.0 * pad)
                    .max(metrics::MIN_TARGET)
            })
            .collect();
        let inner_h = metrics::MIN_TARGET;
        let total_w = widths.iter().sum::<f32>() + (widths.len().saturating_sub(1)) as f32 + 2.0;
        let (rect, group) =
            ui.allocate_exact_size(egui::vec2(total_w, inner_h + 2.0), Sense::hover());
        group.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, ui.is_enabled(), &self.label));
        ui.painter().rect(
            rect,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            t.field,
            Stroke::new(metrics::BORDER, t.control_border),
            StrokeKind::Inside,
        );
        let mut changed = false;
        let mut x = rect.left() + 1.0;
        let mut seg_responses = Vec::with_capacity(self.options.len());
        let base_id = Id::unique(("terrane-ui-kit::segmented", group.id));
        for (i, opt) in self.options.iter().enumerate() {
            let r = Rect::from_min_size(
                egui::pos2(x, rect.top() + 1.0),
                egui::vec2(widths[i], inner_h),
            );
            x += widths[i] + 1.0;
            let id = base_id.with(i);
            let resp = ui.interact(r, id, Sense::click());
            let is_sel = i == *self.selected;
            resp.widget_info(|| {
                WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), is_sel, *opt)
            });
            if resp.clicked() && !is_sel {
                *self.selected = i;
                changed = true;
            }
            seg_responses.push(resp);
        }
        // Arrow keys on the focused segment.
        if let Some(fi) = seg_responses.iter().position(Response::has_focus) {
            let fid = seg_responses[fi].id;
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    fid,
                    EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let delta = ui.input(|i| {
                i32::from(i.key_pressed(Key::ArrowRight)) - i32::from(i.key_pressed(Key::ArrowLeft))
            });
            if delta != 0 {
                let ni = step_index(fi, self.options.len(), delta);
                if ni != *self.selected {
                    *self.selected = ni;
                    changed = true;
                }
                if let Some(r) = seg_responses.get(ni) {
                    r.request_focus();
                }
            }
        }
        for (i, resp) in seg_responses.iter().enumerate() {
            let is_sel = i == *self.selected;
            let r = resp.rect;
            let hot = resp.hovered();
            let (fill, color) = if is_sel && self.prominent {
                (t.accent_fill, t.on_accent)
            } else if is_sel {
                (t.tint_over(t.field), t.text)
            } else if hot {
                (t.row_hover, t.text)
            } else {
                (egui::Color32::TRANSPARENT, t.text_secondary)
            };
            ui.painter().rect_filled(r, CornerRadius::same(3), fill);
            let g = ui.painter().layout_no_wrap(
                self.options[i].to_owned(),
                TextRole::Button.font(),
                color,
            );
            ui.painter().galley(r.center() - g.size() * 0.5, g, color);
            if resp.has_focus() {
                // on the accent fill the focus colour would vanish: a ring in the text colour
                let ring = if is_sel && self.prominent {
                    t.on_accent
                } else {
                    t.focus
                };
                ui.painter().rect_stroke(
                    r,
                    CornerRadius::same(3),
                    Stroke::new(metrics::FOCUS_RING, ring),
                    StrokeKind::Inside,
                );
            }
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response(self.options[i], HitRole::Segment, resp)
                    .with_selected(is_sel),
            );
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(self.label.as_str(), HitRole::Label, rect).with_value(
                self.options
                    .get(*self.selected)
                    .copied()
                    .unwrap_or_default(),
            ),
        );
        let mut out = seg_responses.into_iter().fold(group, |acc, r| acc.union(r));
        if changed {
            out.mark_changed();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_index_clamps() {
        assert_eq!(step_index(0, 3, -1), 0);
        assert_eq!(step_index(0, 3, 1), 1);
        assert_eq!(step_index(2, 3, 1), 2);
        assert_eq!(step_index(9, 3, -1), 1);
        assert_eq!(step_index(0, 0, 1), 0);
    }
}
