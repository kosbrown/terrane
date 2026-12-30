//! Small drawing helpers shared by the sidebar, toolbar and status bar: tab buttons, list rows
//! and the category square. Every interactive item registers in the `HitRegistry`.

use egui::{
    Color32, CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::focus_ring;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

/// A tab of the sidebar's tab strip (plain text; the selected tab has an accent border and
/// tint, never an inverted block). `pad` is the horizontal padding (both sides together).
/// Registers as `Tab`.
pub fn tab_button(ui: &mut Ui, label: &str, selected: bool, pad: f32) -> Response {
    let t = tokens(ui.ctx());
    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), TextRole::Button.font(), t.text);
    let size = egui::vec2(
        (g.size().x + pad).max(metrics::MIN_TARGET),
        metrics::MIN_TARGET,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(egui::Role::Tab, true, selected, label));
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered() || response.has_focus();
        let (fill, border, color) = if selected {
            (t.tint_over(t.panel), t.accent, t.text)
        } else if hovered {
            (t.row_hover, Color32::TRANSPARENT, t.text)
        } else {
            (Color32::TRANSPARENT, Color32::TRANSPARENT, t.text_secondary)
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            fill,
            Stroke::new(metrics::BORDER, border),
            StrokeKind::Inside,
        );
        ui.painter()
            .galley(rect.center() - g.size() * 0.5, g, color);
        focus_ring(ui, rect, &response);
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::Tab, &response).with_selected(selected),
    );
    response
}

/// What a list row shows.
#[derive(Clone, Debug, Default)]
pub struct RowSpec<'a> {
    pub label: &'a str,
    /// Small text on the right (a status word, a key).
    pub trailing: Option<&'a str>,
    /// Colour of the trailing text.
    pub trailing_color: Option<Color32>,
    /// The 8 px category square.
    pub square: Option<Color32>,
    /// Highlighted (keyboard cursor or the current item).
    pub selected: bool,
    /// Extra left indent in points.
    pub indent: f32,
    /// The HitRegistry value.
    pub value: Option<String>,
    /// Space reserved on the right for a button the caller draws over the row.
    pub reserve_right: f32,
    /// Draw the trailing text as a small outlined tag ("In graph").
    pub trailing_tag: bool,
    /// Row height in points; 0 is the minimum target (24).
    pub height: f32,
}

/// A list row, 24 px high unless the spec says more (click, double-click, drag). Registers as
/// `Row` under its label.
pub fn row(ui: &mut Ui, id: egui::Id, spec: &RowSpec<'_>) -> Response {
    let t = tokens(ui.ctx());
    let w = ui.available_width();
    let h = spec.height.max(metrics::MIN_TARGET);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let response = ui.interact(rect, id, Sense::click_and_drag());
    response.widget_info(|| {
        WidgetInfo::selected(egui::Role::ListItem, true, spec.selected, spec.label)
    });
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered();
        let fill = if spec.selected {
            t.tint_over(t.panel)
        } else if hovered {
            t.row_hover
        } else {
            Color32::TRANSPARENT
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(metrics::RADIUS_CONTROL), fill);
        if spec.selected {
            p.rect_stroke(
                rect,
                CornerRadius::same(metrics::RADIUS_CONTROL),
                Stroke::new(metrics::BORDER, t.accent),
                StrokeKind::Inside,
            );
        }
        let mut x = rect.left() + 8.0 + spec.indent;
        if let Some(c) = spec.square {
            let sq = Rect::from_center_size(
                egui::pos2(x + metrics::CATEGORY_SQUARE * 0.5, rect.center().y),
                Vec2::splat(metrics::CATEGORY_SQUARE),
            );
            p.rect_filled(sq, CornerRadius::same(2), c);
            x += metrics::CATEGORY_SQUARE + 8.0;
        }
        let right = rect.right() - 8.0 - spec.reserve_right;
        let mut text_right = right;
        if let Some(tr) = spec.trailing {
            let g = p.layout_no_wrap(
                tr.to_owned(),
                TextRole::Caption.font(),
                spec.trailing_color.unwrap_or(t.text_secondary),
            );
            let pad = if spec.trailing_tag { 5.0 } else { 0.0 };
            let pos = egui::pos2(right - pad - g.size().x, rect.center().y - g.size().y * 0.5);
            if spec.trailing_tag {
                let tag = Rect::from_min_max(
                    egui::pos2(pos.x - pad, rect.center().y - 8.0),
                    egui::pos2(right, rect.center().y + 8.0),
                );
                p.rect(
                    tag,
                    CornerRadius::same(metrics::RADIUS_CONTROL),
                    t.card,
                    Stroke::new(metrics::BORDER, t.control_border),
                    StrokeKind::Inside,
                );
            }
            text_right = pos.x - pad - 6.0;
            p.galley(pos, g, t.text_secondary);
        }
        let g = p.layout(
            spec.label.to_owned(),
            TextRole::Body.font(),
            t.text,
            f32::INFINITY,
        );
        let clip = Rect::from_min_max(
            egui::pos2(x, rect.top()),
            egui::pos2(text_right.max(x), rect.bottom()),
        );
        p.with_clip_rect(clip)
            .galley(egui::pos2(x, rect.center().y - g.size().y * 0.5), g, t.text);
        focus_ring(ui, rect, &response);
    }
    // rows scrolled out of view are not targets
    if ui.is_rect_visible(rect) {
        let mut e = HitEntry::from_response(spec.label, HitRole::Row, &response)
            .with_selected(spec.selected);
        if let Some(v) = &spec.value {
            e = e.with_value(v.clone());
        }
        HitRegistry::register(ui.ctx(), e);
    }
    response
}

/// Height of a filter pill in points (the minimum target).
pub const PILL_H: f32 = metrics::MIN_TARGET;

/// A filter pill ("All", "Favourites", "Recent"): a rounded 24 px button; the chosen pill has
/// the accent border and tint and its text in the text colour, so the state is not shown by
/// colour alone. Registers as `Segment` with its selected state.
pub fn pill(ui: &mut Ui, label: &str, selected: bool) -> Response {
    let t = tokens(ui.ctx());
    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), TextRole::Button.font(), t.text);
    let size = egui::vec2((g.size().x + 20.0).max(metrics::MIN_TARGET), PILL_H);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered() || response.has_focus();
        let (fill, border, color) = if selected {
            (t.tint_over(t.panel), t.accent, t.text)
        } else if hovered {
            (t.row_hover, t.control_border, t.text)
        } else {
            (Color32::TRANSPARENT, t.separator, t.text_secondary)
        };
        let radius = CornerRadius::same((PILL_H * 0.5) as u8);
        ui.painter().rect(
            rect,
            radius,
            fill,
            Stroke::new(metrics::BORDER, border),
            StrokeKind::Inside,
        );
        ui.painter()
            .galley(rect.center() - g.size() * 0.5, g, color);
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                radius,
                Stroke::new(metrics::FOCUS_RING, t.focus),
                StrokeKind::Outside,
            );
        }
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::Segment, &response).with_selected(selected),
    );
    response
}

/// The padding that lets tabs with `labels` fill at most `width` (8 to 16 px).
pub fn tab_padding(ui: &Ui, labels: &[&str], width: f32, spacing: f32) -> f32 {
    if labels.is_empty() {
        return 16.0;
    }
    let text: f32 = labels
        .iter()
        .map(|l| {
            ui.painter()
                .layout_no_wrap((*l).to_owned(), TextRole::Button.font(), Color32::WHITE)
                .size()
                .x
        })
        .sum();
    let n = labels.len() as f32;
    ((width - text - spacing * (n - 1.0)) / n).clamp(8.0, 16.0)
}

/// A section caption ("SEARCH", "FAVOURITES"): 11/600 upper case, secondary colour.
pub fn caption(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.label(TextRole::Section.rich(text).color(t.text_secondary));
}

/// A wrapped body text in the secondary colour.
pub fn note(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Caption.rich(text).color(t.text_secondary)).wrap());
}

/// The pieces of a hint in reading order: key caps (`Some`) with "+" between them, then the
/// meaning (`None` = plain text), e.g. `Ctrl+L` / tidy reads "Ctrl + L tidy".
pub fn key_hint_parts<'a>(keys: &'a str, what: &'a str) -> Vec<(bool, &'a str)> {
    let mut parts = Vec::new();
    for (i, k) in keys.split('+').enumerate() {
        if i > 0 {
            parts.push((false, "+"));
        }
        parts.push((true, k));
    }
    parts.push((false, what));
    parts
}

/// A key cap followed by its meaning, for hint lines. Reads left to right in a right-to-left
/// layout too (the status bar's right side), where the pieces are added in reverse.
pub fn key_hint(ui: &mut Ui, keys: &str, what: &str) {
    let t = tokens(ui.ctx());
    let mut parts = key_hint_parts(keys, what);
    if ui.layout().prefer_right_to_left() {
        parts.reverse();
    }
    for (cap, s) in parts {
        if cap {
            terrane_ui_kit::theme::controls::key_cap(ui, s);
        } else {
            ui.label(TextRole::Caption.rich(s).color(t.text_secondary));
        }
    }
}

/// The width of a [`key_hint`] with `gap` between its pieces, without drawing it.
pub fn key_hint_width(ui: &Ui, keys: &str, what: &str, gap: f32) -> f32 {
    let parts = key_hint_parts(keys, what);
    let gaps = gap * (parts.len() - 1) as f32;
    let width = |(cap, s): &(bool, &str)| {
        let role = if *cap {
            TextRole::Key
        } else {
            TextRole::Caption
        };
        let text = (*s).to_owned();
        let mut job = egui::text::LayoutJob::simple_singleline(text, role.font(), Color32::WHITE);
        if !*cap {
            // The status bar draws the hints right to left, so egui aligns their texts to the right.
            job.halign = egui::Align::RIGHT;
        }
        let g = ui.painter().layout_job(job);
        if *cap {
            (g.size().x + 8.0).max(16.0)
        } else {
            g.size().x
        }
    };
    parts.iter().map(width).sum::<f32>() + gaps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(f: impl FnMut(&mut Ui)) -> egui::Context {
        let ctx = egui::Context::default();
        let mut f = f;
        for _ in 0..2 {
            HitRegistry::begin_pass(&ctx);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| f(ui));
            out.textures_delta.clear();
        }
        ctx
    }

    #[test]
    fn tabs_and_rows_register_targets_of_at_least_24_points() {
        let ctx = run(|ui| {
            tab_button(ui, "Nodes", true, 16.0);
            tab_button(ui, "Outline", false, 16.0);
            row(
                ui,
                egui::Id::unique("r"),
                &RowSpec {
                    label: "Trial Blur",
                    trailing: Some("cached"),
                    square: Some(Color32::RED),
                    selected: true,
                    value: Some("trial.blur".into()),
                    ..Default::default()
                },
            );
            caption(ui, "Search");
            note(ui, "Drag a node to the graph, or press Enter");
            ui.horizontal(|ui| key_hint(ui, "Ctrl+B", "build"));
        });
        let reg = HitRegistry::frame(&ctx);
        let nodes = reg.by_label("Nodes").unwrap();
        assert_eq!(nodes.role, HitRole::Tab);
        assert_eq!(nodes.selected, Some(true));
        assert_eq!(reg.by_label("Outline").unwrap().selected, Some(false));
        let r = reg.by_label("Trial Blur").unwrap();
        assert_eq!(r.role, HitRole::Row);
        assert_eq!(r.value.as_deref(), Some("trial.blur"));
        assert!(reg.undersized_targets().is_empty());
    }

    #[test]
    fn pills_and_tall_rows_with_a_tag_are_targets_with_their_state() {
        let ctx = run(|ui| {
            ui.horizontal(|ui| {
                pill(ui, "All", true);
                pill(ui, "Favourites", false);
                pill(ui, "Recent", false);
            });
            row(
                ui,
                egui::Id::unique("tall"),
                &RowSpec {
                    label: "Landform",
                    trailing: Some("In graph"),
                    trailing_tag: true,
                    height: 28.0,
                    ..Default::default()
                },
            );
        });
        let reg = HitRegistry::frame(&ctx);
        let all = reg.by_label("All").unwrap();
        assert_eq!(all.role, HitRole::Segment);
        assert_eq!(all.selected, Some(true));
        assert_eq!(reg.by_label("Recent").unwrap().selected, Some(false));
        assert_eq!(all.rect.height(), PILL_H);
        assert_eq!(reg.by_label("Landform").unwrap().rect.height(), 28.0);
        assert!(reg.undersized_targets().is_empty());
    }

    #[test]
    fn key_hints_read_keys_first_in_both_layout_directions() {
        assert_eq!(
            key_hint_parts("Ctrl+L", "tidy"),
            vec![(true, "Ctrl"), (false, "+"), (true, "L"), (false, "tidy")]
        );
        // draw in both directions and read the pieces back by their x position
        for rtl in [false, true] {
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let layout = if rtl {
                    egui::Layout::right_to_left(egui::Align::Center)
                } else {
                    egui::Layout::left_to_right(egui::Align::Center)
                };
                ui.with_layout(layout, |ui| {
                    ui.horizontal(|ui| key_hint(ui, "Ctrl+L", "tidy"));
                });
            });
            out.textures_delta.clear();
            let mut xs: Vec<(f32, String)> = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.pos.x, t.galley.text().to_owned())),
                    _ => None,
                })
                .collect();
            xs.sort_by(|a, b| a.0.total_cmp(&b.0));
            let words: Vec<&str> = xs.iter().map(|(_, s)| s.as_str()).collect();
            assert_eq!(words, ["Ctrl", "+", "L", "tidy"], "rtl {rtl}");
        }
    }

    #[test]
    fn tab_padding_shrinks_to_fit_and_stays_between_8_and_16() {
        let mut pads = Vec::new();
        run(|ui| {
            let l = ["Nodes", "Templates", "Colors", "Outline"];
            pads = vec![
                tab_padding(ui, &l, 1000.0, 2.0),
                tab_padding(ui, &l, 250.0, 2.0),
                tab_padding(ui, &l, 50.0, 2.0),
                tab_padding(ui, &[], 50.0, 2.0),
            ];
        });
        assert_eq!(pads[0], 16.0);
        assert!(pads[1] < 16.0 && pads[1] >= 8.0, "{}", pads[1]);
        assert_eq!(pads[2], 8.0);
        assert_eq!(pads[3], 16.0);
    }
}
