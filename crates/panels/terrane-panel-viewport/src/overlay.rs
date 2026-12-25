//! Overlays drawn by the panel over the viewport image (plan 2.7, 4; the Main mockup screen):
//! the header chips at the top left (pinned node, display mode, projection, the computing
//! badge), the view compass at the top right, and the caption lines at the bottom. Owner: A7.
//!
//! Every interactive overlay item registers in the `HitRegistry` under its visible label, so
//! scripts can click "Top", "NW" or the "Pinned: ..." chip.

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, vec2};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use crate::camera_ctrl::{CameraState, Preset, Projection};

/// Size of one compass button.
pub const COMPASS_CELL: f32 = 26.0;
/// Margin of overlays from the viewport edge.
pub const MARGIN: f32 = 10.0;

/// A chip of the header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub text: String,
    /// Accent style (the pinned node).
    pub accent: bool,
    /// Warning style (the computing badge).
    pub warn: bool,
    /// Clickable.
    pub button: bool,
    /// The value scripts and AccessKit read (the Layers chip: the layers that are on).
    pub value: Option<String>,
}

impl Chip {
    /// A plain clickable chip.
    pub fn button(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            accent: false,
            warn: false,
            button: true,
            value: None,
        }
    }
}

/// The fill of a chip at rest: the card colour, with the accent tint on it for an accent chip.
/// Always opaque, so the text keeps its contrast over any image (a translucent tint over the
/// dark viewport made the accent text of the light theme unreadable).
fn chip_fill(t: &terrane_ui_kit::tokens::Tokens, accent: bool) -> Color32 {
    if accent { t.tint_over(t.card) } else { t.card }
}

/// Draw one chip at `pos` (top left); returns its response (click sense if a button).
pub fn chip(ui: &mut Ui, pos: Pos2, c: &Chip) -> Response {
    let t = tokens(ui.ctx());
    let font = TextRole::Caption.font();
    let color = if c.accent {
        t.accent_text
    } else if c.warn {
        t.warn
    } else {
        t.text_secondary
    };
    let galley = ui.painter().layout_no_wrap(c.text.clone(), font, color);
    let size = vec2(
        (galley.size().x + 16.0).max(metrics::MIN_TARGET),
        metrics::MIN_TARGET,
    );
    let rect = Rect::from_min_size(pos, size);
    let sense = if c.button {
        Sense::click()
    } else {
        Sense::hover()
    };
    let id = egui::Id::unique(("viewport-chip", &c.text));
    let r = ui.interact(rect, id, sense);
    let fill = if r.hovered() && c.button && !c.accent {
        t.row_hover
    } else {
        chip_fill(&t, c.accent)
    };
    let border = if c.accent { t.accent } else { t.separator };
    ui.painter().rect(
        rect,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        fill,
        Stroke::new(metrics::BORDER, border),
        StrokeKind::Inside,
    );
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, color);
    let role = if c.button {
        HitRole::Button
    } else {
        HitRole::Label
    };
    r.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(
            if c.button {
                egui::Role::Button
            } else {
                egui::Role::Label
            },
            true,
            &c.text,
        );
        info.current_text_value = c.value.clone();
        info
    });
    let mut entry = HitEntry::new(c.text.clone(), role, rect)
        .with_id(id)
        .with_pane("viewport");
    if let Some(v) = &c.value {
        entry = entry.with_value(v.clone());
    }
    HitRegistry::register(ui.ctx(), entry);
    r
}

/// Lay chips out left to right from `origin`; returns their responses.
pub fn chips(ui: &mut Ui, origin: Pos2, list: &[Chip]) -> Vec<Response> {
    let mut x = origin.x;
    list.iter()
        .map(|c| {
            let r = chip(ui, Pos2::new(x, origin.y), c);
            x = r.rect.max.x + 6.0;
            r
        })
        .collect()
}

/// The compass layout: (label, preset) in rows of three.
pub const COMPASS: [(&str, Preset); 9] = [
    ("NW", Preset::IsoNorthWest),
    ("N", Preset::North),
    ("NE", Preset::IsoNorthEast),
    ("W", Preset::West),
    ("Top", Preset::Top),
    ("E", Preset::East),
    ("SW", Preset::IsoSouthWest),
    ("S", Preset::South),
    ("SE", Preset::IsoSouthEast),
];

/// What the compass asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompassAction {
    Preset(Preset),
    Projection(Projection),
}

/// The rectangle of the compass in a viewport `rect` (top right).
pub fn compass_rect(rect: Rect) -> Rect {
    let w = COMPASS_CELL * 3.0 + 4.0 * 3.0 + 8.0;
    let h = COMPASS_CELL * 4.0 + 4.0 * 4.0 + 8.0;
    Rect::from_min_size(
        Pos2::new(rect.max.x - MARGIN - w, rect.min.y + MARGIN),
        vec2(w, h),
    )
}

/// The view compass: a 3 x 3 grid (corners Isometric, edges the cardinal views, centre Top)
/// with a north needle in the Top cell's corner, and an Ortho / Persp row. The current preset is
/// selected.
pub fn compass(ui: &mut Ui, rect: Rect, cam: &CameraState) -> Option<CompassAction> {
    compass_with(
        ui,
        rect,
        Preset::matching(cam),
        north_on_screen(cam),
        cam.projection,
    )
}

/// The compass with the `current` preset selected, the north needle along `north` (unit,
/// screen) and the `projection` selected in the Ortho / Persp row.
pub fn compass_with(
    ui: &mut Ui,
    rect: Rect,
    current: Option<Preset>,
    north: egui::Vec2,
    projection: Projection,
) -> Option<CompassAction> {
    let t = tokens(ui.ctx());
    let area = compass_rect(rect);
    ui.painter().rect(
        area,
        CornerRadius::same(metrics::RADIUS_SURFACE),
        t.card,
        Stroke::new(metrics::BORDER, t.separator),
        StrokeKind::Inside,
    );
    let mut action = None;
    let cell = |i: usize, j: usize| {
        Rect::from_min_size(
            area.min
                + vec2(
                    4.0 + j as f32 * (COMPASS_CELL + 4.0),
                    4.0 + i as f32 * (COMPASS_CELL + 4.0),
                ),
            vec2(COMPASS_CELL, COMPASS_CELL),
        )
    };
    for (k, (label, preset)) in COMPASS.iter().enumerate() {
        let r = cell(k / 3, k % 3);
        if cell_button(ui, r, label, current == Some(*preset)) {
            action = Some(CompassAction::Preset(*preset));
        }
    }
    // North needle around the Top cell: points where north is on screen, outside the label.
    let top = cell(1, 1);
    let label = ui
        .painter()
        .layout_no_wrap("Top".into(), TextRole::Caption.font(), t.text)
        .size();
    ui.painter()
        .line_segment(needle(top, label, north), Stroke::new(2.0, t.error));
    // Projection row.
    let row = Rect::from_min_size(cell(3, 0).min, vec2(COMPASS_CELL * 3.0 + 8.0, COMPASS_CELL));
    let half = Rect::from_min_size(row.min, vec2(row.width() * 0.5 - 2.0, row.height()));
    let half2 = Rect::from_min_size(
        Pos2::new(half.max.x + 4.0, row.min.y),
        vec2(row.width() * 0.5 - 2.0, row.height()),
    );
    if cell_button(ui, half, "Ortho", projection == Projection::Orthographic) {
        action = Some(CompassAction::Projection(Projection::Orthographic));
    }
    if cell_button(ui, half2, "Persp", projection == Projection::Perspective) {
        action = Some(CompassAction::Projection(Projection::Perspective));
    }
    action
}

/// The north needle of the Top cell `top` whose centred label is `label` big: a segment along
/// `dir` (unit, screen) that starts just outside the label, so it never crosses the text, and
/// ends at most 2 px outside the cell.
pub fn needle(top: Rect, label: egui::Vec2, dir: egui::Vec2) -> [Pos2; 2] {
    let c = top.center();
    let half = label * 0.5 + vec2(1.5, 1.5);
    // distance along dir at which the ray leaves the label box
    let exit = |h: f32, d: f32| {
        if d.abs() < 1e-6 {
            f32::INFINITY
        } else {
            h / d.abs()
        }
    };
    let start = exit(half.x, dir.x).min(exit(half.y, dir.y));
    let tip = (start + 6.0)
        .min(exit(top.width() * 0.5 + 2.0, dir.x).min(exit(top.height() * 0.5 + 2.0, dir.y)));
    let start = start.min(tip - 3.0);
    [c + dir * start, c + dir * tip]
}

/// The screen direction (x right, y down, unit) in which world north points; straight up when
/// north is along the view direction.
pub fn north_on_screen(cam: &CameraState) -> egui::Vec2 {
    let (right, up, _) = cam.basis();
    let v = vec2(right[1] as f32, -(up[1] as f32));
    if v.length() < 1e-3 {
        vec2(0.0, -1.0)
    } else {
        v.normalized()
    }
}

fn cell_button(ui: &mut Ui, r: Rect, label: &str, selected: bool) -> bool {
    let t = tokens(ui.ctx());
    let id = egui::Id::unique(("viewport-compass", label));
    let resp = ui.interact(r, id, Sense::click());
    let fill = if selected {
        t.selection_tint()
    } else if resp.hovered() {
        t.row_hover
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if selected {
        Stroke::new(metrics::BORDER, t.accent)
    } else {
        Stroke::NONE
    };
    ui.painter().rect(
        r,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        fill,
        stroke,
        StrokeKind::Inside,
    );
    let color = if selected {
        t.accent_text
    } else {
        t.text_secondary
    };
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        label,
        TextRole::Caption.font(),
        color,
    );
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(label, HitRole::Button, r)
            .with_id(id)
            .with_selected(selected)
            .with_pane("viewport"),
    );
    resp.clicked()
}

/// The caption of the camera (bottom left), e.g. "Camera: isometric, azimuth 45°, elevation 35.3°".
pub fn camera_caption(cam: &CameraState) -> String {
    let kind = match (Preset::matching(cam), cam.projection) {
        (Some(p), _) if p.label().starts_with("Isometric") => "isometric".to_string(),
        (Some(Preset::Top), _) => "top-down".to_string(),
        (_, Projection::Perspective) => format!("perspective {:.0}\u{b0}", cam.fov_y_deg),
        (_, Projection::Orthographic) => "orthographic".to_string(),
    };
    format!(
        "Camera: {kind}, azimuth {:.0}\u{b0}, elevation {:.1}\u{b0}",
        cam.azimuth_deg, cam.elevation_deg
    )
}

/// Opacity of the plate behind a caption line: the 3D image under it can be any colour (a dark
/// sky in the light theme, bright snow in the dark theme), the plate keeps the caption readable.
pub const CAPTION_PLATE_ALPHA: f32 = 0.96;

/// The colour of a caption plate of `panel` over `under`, as seen on screen.
pub fn caption_plate_over(panel: Color32, under: Color32) -> Color32 {
    let mix = |a: u8, b: u8| {
        (f32::from(a) * CAPTION_PLATE_ALPHA + f32::from(b) * (1.0 - CAPTION_PLATE_ALPHA)).round()
            as u8
    };
    Color32::from_rgb(
        mix(panel.r(), under.r()),
        mix(panel.g(), under.g()),
        mix(panel.b(), under.b()),
    )
}

/// Draw a caption line at the bottom left or right of `rect`, on a plate of the panel colour.
pub fn caption(ui: &Ui, rect: Rect, text: &str, right: bool) {
    let t = tokens(ui.ctx());
    let (pos, align) = if right {
        (
            rect.right_bottom() + vec2(-12.0, -10.0),
            egui::Align2::RIGHT_BOTTOM,
        )
    } else {
        (
            rect.left_bottom() + vec2(12.0, -10.0),
            egui::Align2::LEFT_BOTTOM,
        )
    };
    let g =
        ui.painter()
            .layout_no_wrap(text.to_owned(), TextRole::Caption.font(), t.text_secondary);
    let r = align.anchor_size(pos, g.size());
    ui.painter().rect_filled(
        r.expand2(vec2(6.0, 2.0)),
        CornerRadius::same(metrics::RADIUS_CONTROL),
        t.panel.gamma_multiply(CAPTION_PLATE_ALPHA),
    );
    ui.painter().galley(r.min, g, t.text_secondary);
}

/// "1,234" with thousands separators.
pub fn thousands(v: f64) -> String {
    let n = v.round() as i64;
    let s = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captions_stay_readable_over_any_image_in_both_themes() {
        use terrane_ui_kit::tokens::{Tokens, contrast_ratio};
        for t in [Tokens::dark(), Tokens::light()] {
            for under in [
                Color32::BLACK,
                Color32::WHITE,
                Color32::from_rgb(40, 60, 90),
            ] {
                let plate = caption_plate_over(t.panel, under);
                let c = contrast_ratio(t.text_secondary, plate);
                assert!(c >= 4.5, "dark {} over {under:?}: {c:.2}", t.dark);
            }
        }
    }

    #[test]
    fn chip_text_is_readable_in_both_themes() {
        use terrane_ui_kit::tokens::{Tokens, contrast_ratio};
        for t in [Tokens::dark(), Tokens::light()] {
            let fill = chip_fill(&t, true);
            assert_eq!(fill.a(), 255, "dark {}: the accent chip is opaque", t.dark);
            let c = contrast_ratio(t.accent_text, fill);
            assert!(c >= 4.5, "dark {}: accent chip {c:.2}", t.dark);
            let c = contrast_ratio(t.text_secondary, chip_fill(&t, false));
            assert!(c >= 4.5, "dark {}: chip {c:.2}", t.dark);
        }
    }

    #[test]
    fn the_north_needle_never_crosses_the_top_label() {
        let top = Rect::from_min_size(Pos2::new(100.0, 100.0), vec2(COMPASS_CELL, COMPASS_CELL));
        // "Top" in the 11 px caption font is about 20 x 13 px
        for label in [vec2(20.0, 13.0), vec2(22.0, 14.0)] {
            let text = Rect::from_center_size(top.center(), label);
            for deg in 0..360 {
                let a = (deg as f32).to_radians();
                let dir = vec2(a.cos(), a.sin());
                let [p0, p1] = needle(top, label, dir);
                assert!((p1 - p0).length() >= 2.9, "{deg}: needle too short");
                assert!(top.expand(2.5).contains(p1), "{deg}: tip outside the cell");
                for k in 0..=20 {
                    let p = p0 + (p1 - p0) * (k as f32 / 20.0);
                    assert!(
                        !text.contains(p),
                        "{deg}: needle crosses the label at {p:?}"
                    );
                }
            }
        }
    }
    use egui::{Context, RawInput, pos2};

    #[test]
    fn captions_name_the_view() {
        let c = CameraState::default();
        assert_eq!(
            camera_caption(&c),
            "Camera: isometric, azimuth 45\u{b0}, elevation 35.3\u{b0}"
        );
        let mut p = c;
        p.toggle_projection();
        assert!(camera_caption(&p).starts_with("Camera: perspective 45"));
        let mut top = c;
        top.set_angles(0.0, 90.0);
        assert!(camera_caption(&top).starts_with("Camera: top-down"));
        let mut free = c;
        free.set_angles(10.0, 10.0);
        assert!(camera_caption(&free).starts_with("Camera: orthographic"));
        assert_eq!(thousands(16384.0), "16,384");
        assert_eq!(thousands(-1234567.0), "-1,234,567");
        assert_eq!(thousands(12.0), "12");
    }

    #[test]
    fn compass_and_chips_register_their_targets() {
        let ctx = Context::default();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 500.0));
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            let a = compass(ui, rect, &CameraState::default());
            assert_eq!(a, None);
            let rs = chips(
                ui,
                pos2(10.0, 10.0),
                &[
                    Chip::button("Lit"),
                    Chip {
                        text: "Computing".into(),
                        accent: false,
                        warn: true,
                        button: false,
                        value: None,
                    },
                ],
            );
            assert_eq!(rs.len(), 2);
            assert!(rs[1].rect.min.x > rs[0].rect.max.x);
            caption(ui, rect, "x", true);
        });
        let reg = HitRegistry::frame(&ctx);
        for l in [
            "NW", "N", "NE", "W", "Top", "E", "SW", "S", "SE", "Ortho", "Persp", "Lit",
        ] {
            let e = reg.by_label(l).unwrap_or_else(|| panic!("{l}"));
            assert!(rect.contains_rect(e.rect));
        }
        assert!(reg.by_label("SW").is_some_and(|e| e.selected == Some(true)));
        assert!(
            reg.by_label("Ortho")
                .is_some_and(|e| e.selected == Some(true))
        );
        assert!(reg.undersized_targets().is_empty());
        assert!(compass_rect(rect).max.x <= rect.max.x);
        // Top view, north up; looking south from the north, north is down.
        let mut c = CameraState::default();
        c.set_angles(0.0, 90.0);
        assert!((north_on_screen(&c) - vec2(0.0, -1.0)).length() < 1e-5);
        c.set_angles(180.0, 90.0);
        assert!((north_on_screen(&c) - vec2(0.0, 1.0)).length() < 1e-5);
        c.set_angles(90.0, 90.0); // looking east: north is to the left
        assert!((north_on_screen(&c) - vec2(-1.0, 0.0)).length() < 1e-5);
        c.set_angles(0.0, 0.0);
        assert_eq!(north_on_screen(&c), vec2(0.0, -1.0));
    }
}
