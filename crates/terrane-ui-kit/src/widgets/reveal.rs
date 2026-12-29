//! Scroll a control into view because another part of the app points at it (a lesson step).

use crate::theme;
use egui::style::ScrollAnimation;
use egui::{Align, Rect, Ui};

/// Scroll the scroll area around `ui` so that `rect` (screen points of the last frame) comes to
/// the middle. Nothing moves when all of `rect` is in view already. With reduced motion the
/// content jumps.
pub fn scroll_into_view(ui: &Ui, rect: Rect) {
    if ui.clip_rect().contains_rect(rect) {
        return;
    }
    let animation = if theme::current(ui.ctx()).settings.reduce_motion {
        ScrollAnimation::none()
    } else {
        ui.style().scroll_animation
    };
    ui.scroll_to_rect_animation(rect, Some(Align::Center), animation);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;
    use egui::{Context, RawInput, ScrollArea, Sense, pos2, vec2};

    /// One frame of a list of 40 rows in a window of 200 points; returns the rectangle of row 30.
    fn frame(ctx: &Context, time: f64, reveal: Option<Rect>) -> Rect {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0))),
            time: Some(time),
            ..RawInput::default()
        };
        let mut row = Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                if let Some(rect) = reveal {
                    scroll_into_view(ui, rect);
                }
                for i in 0..40 {
                    let (rect, _) = ui.allocate_exact_size(vec2(100.0, 24.0), Sense::hover());
                    if i == 30 {
                        row = rect;
                    }
                }
            });
        });
        out.textures_delta.clear();
        row
    }

    fn run(reduce_motion: bool) -> Vec<Rect> {
        let ctx = Context::default();
        let mut theme = Theme::default();
        theme.settings.reduce_motion = reduce_motion;
        theme.apply(&ctx);
        let hidden = frame(&ctx, 0.0, None);
        let hidden = frame(&ctx, 0.02, None).union(hidden);
        assert!(hidden.min.y > 200.0, "{hidden:?}");
        frame(&ctx, 0.04, Some(hidden));
        (0..60)
            .map(|i| frame(&ctx, 0.06 + f64::from(i) * 0.02, None))
            .collect()
    }

    #[test]
    fn a_hidden_row_comes_to_the_middle() {
        for reduce_motion in [false, true] {
            let rows = run(reduce_motion);
            let last = rows.last().expect("frames").center().y;
            assert!((last - 100.0).abs() < 20.0, "{reduce_motion}: {last}");
        }
    }

    #[test]
    fn with_reduced_motion_the_content_jumps() {
        // the frame after the request still shows the old place
        let rows = run(true);
        assert_eq!(Some(&rows[1]), rows.last());
        let rows = run(false);
        assert_ne!(Some(&rows[1]), rows.last(), "without it the content moves");
    }

    #[test]
    fn a_row_in_view_does_not_move() {
        let ctx = Context::default();
        Theme::default().apply(&ctx);
        let before = frame(&ctx, 0.0, None);
        let seen = Rect::from_min_size(pos2(10.0, 50.0), vec2(100.0, 24.0));
        frame(&ctx, 0.02, Some(seen));
        assert_eq!(frame(&ctx, 1.0, None), before);
    }
}
