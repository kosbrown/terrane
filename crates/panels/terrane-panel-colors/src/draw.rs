//! Drawing of palette cells: the swatch strip (Palettes view), the smooth ramp (Gradients view)
//! and single swatches (Swatches view).

use egui::{Color32, CornerRadius, Painter, Rect, Stroke, StrokeKind, pos2};
use terrane_color::Palette;
use terrane_ui_kit::widgets::color_well::{paint_checker, to_color32};
use terrane_ui_kit::widgets::gradient_editor::paint_gradient;

use crate::hex::palette_colors;

/// The x ranges of `n` equal cells across `rect`, snapped to whole points so neighbours touch.
pub fn cell_edges(rect: Rect, n: usize) -> Vec<(f32, f32)> {
    if n == 0 {
        return Vec::new();
    }
    let w = rect.width() / n as f32;
    (0..n)
        .map(|i| {
            let a = (rect.left() + w * i as f32).round();
            let b = if i + 1 == n {
                rect.right()
            } else {
                (rect.left() + w * (i + 1) as f32).round()
            };
            (a, b)
        })
        .collect()
}

/// The palette's swatches (or gradient stops) as equal cells, with a 1 px outline.
pub fn paint_strip(p: &Painter, rect: Rect, palette: &Palette, border: Color32) {
    let colors = palette_colors(palette);
    let clip = p.with_clip_rect(rect.intersect(p.clip_rect()));
    if colors.iter().any(|c| c.a < 1.0) {
        paint_checker(&clip, rect, 6.0);
    }
    for ((a, b), c) in cell_edges(rect, colors.len()).into_iter().zip(&colors) {
        clip.rect_filled(
            Rect::from_min_max(pos2(a, rect.top()), pos2(b, rect.bottom())),
            CornerRadius::ZERO,
            to_color32(*c),
        );
    }
    p.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
}

/// The palette's gradient as a smooth ramp, with a 1 px outline.
pub fn paint_ramp(p: &Painter, rect: Rect, palette: &Palette, border: Color32) {
    paint_gradient(p, rect, &palette.gradient);
    p.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn cells_cover_the_strip_without_gaps() {
        let r = Rect::from_min_size(pos2(10.3, 0.0), vec2(200.0, 14.0));
        let e = cell_edges(r, 7);
        assert_eq!(e.len(), 7);
        assert_eq!(e[0].0, 10.0);
        assert_eq!(e[6].1, r.right());
        for w in e.windows(2) {
            assert_eq!(w[0].1, w[1].0);
        }
        assert!(cell_edges(r, 0).is_empty());
    }

    #[test]
    fn strips_and_ramps_paint() {
        let ctx = egui::Context::default();
        let lib = terrane_color::Library::builtin().unwrap();
        let p = &lib.palettes()[0];
        let mut n = 0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 14.0));
            paint_strip(ui.painter(), r, p, Color32::WHITE);
            paint_ramp(
                ui.painter(),
                r.translate(vec2(0.0, 20.0)),
                p,
                Color32::WHITE,
            );
            n = 1;
        });
        out.textures_delta.clear();
        assert_eq!(n, 1);
        assert!(out.shapes.len() >= palette_colors(p).len() + 2);
    }
}
