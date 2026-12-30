//! Progress bar (K1; `.tr-progress`, "Building 37 % - tile 118 of 320"): a 4 px track with an
//! accent fill, an optional label and the percentage in JetBrains Mono. Indeterminate when the
//! fraction is unknown (a moving segment; a still one with Reduce motion). Not interactive.

use egui::{CornerRadius, Rect, Response, Role, Sense, Ui, Vec2, Widget, WidgetInfo};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::{self, tokens};

/// A progress bar.
pub struct Progress {
    fraction: Option<f32>,
    label: Option<String>,
    width: Option<f32>,
    percent: bool,
}

impl Progress {
    /// `fraction` in 0..1, or `None` for indeterminate.
    pub fn new(fraction: Option<f32>) -> Self {
        Self {
            fraction: fraction.map(|f| {
                if f.is_finite() {
                    f.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }),
            label: None,
            width: None,
            percent: true,
        }
    }

    /// Text before the bar.
    pub fn label(mut self, text: impl Into<String>) -> Self {
        self.label = Some(text.into());
        self
    }

    /// Bar width (default: all available).
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w.max(16.0));
        self
    }

    /// Show the percentage (default on; never for indeterminate bars).
    pub fn percent(mut self, on: bool) -> Self {
        self.percent = on;
        self
    }
}

/// `"37 %"` for 0.37 (rounded down, so 100 % appears only when done).
pub fn percent_text(fraction: f32) -> String {
    format!("{} %", (fraction.clamp(0.0, 1.0) * 100.0).floor() as u32)
}

impl Widget for Progress {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let reduce = theme::current(ui.ctx()).settings.reduce_motion;
        let label_w = self.label.as_ref().map_or(0.0, |l| {
            crate::theme::controls::text_width(ui, l, TextRole::Caption) + 8.0
        });
        let pct_w0 = match (self.fraction, self.percent) {
            (Some(f), true) => {
                crate::theme::controls::text_width(ui, &percent_text(f), TextRole::Value) + 8.0
            }
            _ => 0.0,
        };
        let row_w = match self.width {
            Some(w) => label_w + w + pct_w0,
            None => ui.available_width(),
        };
        crate::theme::controls::ltr_row(ui, Vec2::new(row_w, 16.0), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if let Some(l) = &self.label {
                ui.label(TextRole::Caption.rich(l).color(t.text_secondary));
            }
            let pct = match (self.fraction, self.percent) {
                (Some(f), true) => Some(percent_text(f)),
                _ => None,
            };
            let pct_w = pct.as_ref().map_or(0.0, |p| {
                crate::theme::controls::text_width(ui, p, TextRole::Value) + 8.0
            });
            let w = self
                .width
                .unwrap_or((ui.available_width() - pct_w).max(16.0));
            let (rect, response) = ui.allocate_exact_size(Vec2::new(w, 16.0), Sense::hover());
            let track = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 4.0));
            ui.painter()
                .rect_filled(track, CornerRadius::same(2), t.field);
            let fill = match self.fraction {
                Some(f) => Rect::from_min_size(track.min, Vec2::new(track.width() * f, 4.0)),
                None => {
                    let seg = track.width() * 0.3;
                    let phase = if reduce {
                        0.35
                    } else {
                        // it says that work runs: the rate of a wait is smooth enough
                        crate::pace::wait_frame(ui.ctx());
                        (ui.input(|i| i.time) * 0.8 + 0.45).fract() as f32
                    };
                    let x = track.left() + (track.width() + seg) * phase - seg;
                    Rect::from_min_max(
                        egui::pos2(x.max(track.left()), track.top()),
                        egui::pos2((x + seg).min(track.right()), track.bottom()),
                    )
                }
            };
            if fill.width() > 0.0 {
                ui.painter()
                    .rect_filled(fill, CornerRadius::same(2), t.accent);
            }
            if let Some(p) = &pct {
                ui.label(TextRole::Value.rich(p).color(t.text_secondary));
            }
            let label = self.label.clone().unwrap_or_else(|| "Progress".to_owned());
            response.widget_info(|| {
                let mut i = WidgetInfo::labeled(Role::ProgressIndicator, true, &label);
                i.value = self.fraction.map(|f| f64::from(f) * 100.0);
                i
            });
            let mut e = HitEntry::new(label.as_str(), HitRole::Progress, rect);
            if let Some(p) = pct {
                e = e.with_value(p);
            }
            HitRegistry::register(ui.ctx(), e);
            response
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_rounds_down() {
        assert_eq!(percent_text(0.37), "37 %");
        assert_eq!(percent_text(0.999), "99 %");
        assert_eq!(percent_text(1.0), "100 %");
        assert_eq!(percent_text(-1.0), "0 %");
        assert_eq!(Progress::new(Some(f32::NAN)).fraction, Some(0.0));
        assert_eq!(Progress::new(Some(3.0)).fraction, Some(1.0));
    }
    /// A bar without an end says that work runs: it moves at the rate of a wait. A bar with a
    /// value does not ask for frames.
    #[test]
    fn an_endless_bar_moves_at_the_rate_of_a_wait() {
        let delay = |fraction: Option<f32>| {
            let ctx = egui::Context::default();
            let mut last = std::time::Duration::ZERO;
            for _ in 0..5 {
                let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                    ui.add(Progress::new(fraction));
                });
                out.textures_delta.clear();
                last = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            }
            last
        };
        assert_eq!(delay(None), crate::pace::WORK_FRAME);
        assert_eq!(delay(Some(0.5)), std::time::Duration::MAX);
    }
}
