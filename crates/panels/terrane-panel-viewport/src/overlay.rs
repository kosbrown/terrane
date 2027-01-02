//! The viewport toolbar and the overlays over the viewport image (workspace layout, spec
//! sections 2.2 and 6). The toolbar is a fixed bar at the top of the pane (the viewed or pinned
//! node, the display mode, Layers, Sun, the computing badge; on the right Ortho / Persp, Frame
//! All and Render...); the image starts below it. Over the image: the round camera gizmo at the
//! top right, the build progress line at the bottom edge, and the caption lines at the bottom.
//! Owner: A7.
//!
//! Every interactive overlay item registers in the `HitRegistry` under its visible label, so
//! scripts can click "Top", "NW", "Layers" or the "Pinned: ..." item. Icon-only items keep their
//! label as the HitRegistry label, the AccessKit name and the hover text.

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align2, Color32, CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Tokens, metrics};
use terrane_ui_kit::widgets::tooltip::tooltip;

use crate::camera_ctrl::{CameraState, Preset, Projection};

/// Height of the viewport toolbar strip, with the separator line at its lower edge.
pub const STRIP_H: f32 = 48.0;
/// Space between the left or right end of the strip and its first item.
pub const STRIP_PADDING: f32 = 14.0;
/// Height of one item of the strip.
pub const ITEM_H: f32 = metrics::CONTROL_HEIGHT;
/// Gap between two items of the strip.
const GAP: f32 = 4.0;
/// Diameter of the camera gizmo.
pub const GIZMO_D: f32 = 96.0;
/// Size of a direction target of the gizmo.
pub const GIZMO_CELL: f32 = metrics::MIN_TARGET;
/// Size of the Top target in the middle of the gizmo.
pub const GIZMO_TOP: f32 = 28.0;
/// Distance of the gizmo from the right edge of the viewport.
const GIZMO_RIGHT: f32 = 16.0;
/// Gap between the top of the image and the gizmo.
const GIZMO_GAP: f32 = 12.0;
/// Height of the build progress line.
pub const PROGRESS_H: f32 = 2.0;
/// Width of the moving part of the progress line when the fraction is not known.
const PROGRESS_SPAN: f32 = 0.3;

/// An item of the viewport toolbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub text: String,
    /// Accent style (the pinned node).
    pub accent: bool,
    /// Warning style (the computing badge, "No color for this height").
    pub warn: bool,
    /// Clickable.
    pub button: bool,
    /// The value scripts and AccessKit read (the Layers item: the layers that are on).
    pub value: Option<String>,
    /// The icon before the text. With too little room, a menu with an icon shows the icon only.
    pub icon: Option<Icon>,
    /// The item opens a menu: a chevron after the text.
    pub menu: bool,
    /// Drawn in a box (the viewed node, the display mode); else flat until hovered.
    pub boxed: bool,
    /// A separator follows the item.
    pub group_end: bool,
    /// The hover text (the label when `None`).
    pub hover: Option<String>,
}

impl Chip {
    /// A plain clickable item.
    pub fn button(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            accent: false,
            warn: false,
            button: true,
            value: None,
            icon: None,
            menu: false,
            boxed: false,
            group_end: false,
            hover: None,
        }
    }

    /// An item that only shows text (not clickable).
    pub fn label(text: impl Into<String>) -> Self {
        Self {
            button: false,
            ..Self::button(text)
        }
    }

    /// With an icon before the text.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Opens a menu (chevron).
    pub fn menu(mut self) -> Self {
        self.menu = true;
        self
    }

    /// In a box.
    pub fn boxed(mut self) -> Self {
        self.boxed = true;
        self
    }

    /// With a hover text.
    pub fn hover(mut self, text: impl Into<String>) -> Self {
        self.hover = Some(text.into());
        self
    }
}

/// The rectangle of the strip in the viewport `pane`: the whole width, at the top.
pub fn strip_rect(pane: Rect) -> Rect {
    pane.with_max_y((pane.min.y + STRIP_H).min(pane.max.y))
}

/// The rectangle of the image in the viewport `pane`: all of it below the strip.
pub fn image_rect(pane: Rect) -> Rect {
    pane.with_min_y(strip_rect(pane).max.y)
}

/// The colour of the text of `c`.
fn chip_color(t: &Tokens, c: &Chip) -> Color32 {
    if c.accent { t.accent_text } else { t.text }
}

/// Whether `c` shows its icon only in a compact strip (the menus with an icon: Layers, Sun).
fn icon_only(c: &Chip) -> bool {
    c.icon.is_some() && c.menu
}

/// The width of `c`: icon only (`compact`), else icon, text and chevron.
pub fn chip_width(ui: &Ui, c: &Chip, compact: bool) -> f32 {
    if compact && icon_only(c) {
        return ITEM_H;
    }
    let text = ui
        .painter()
        .layout_no_wrap(c.text.clone(), TextRole::Button.font(), Color32::WHITE)
        .size()
        .x;
    let icon = if c.icon.is_some() {
        metrics::ICON + 6.0
    } else {
        0.0
    };
    let chevron = if c.menu {
        4.0 + metrics::ICON_SMALL
    } else {
        0.0
    };
    (10.0 + icon + text + chevron + 10.0).max(metrics::MIN_TARGET)
}

/// Draw one item in `rect`; returns its response (click sense if a button). The text is cut
/// with an ellipsis when it does not fit, and left out when `compact` and the item is a menu
/// with an icon.
pub fn chip(ui: &mut Ui, rect: Rect, c: &Chip, compact: bool) -> Response {
    let t = tokens(ui.ctx());
    let color = chip_color(&t, c);
    let sense = if c.button {
        Sense::click()
    } else {
        Sense::hover()
    };
    let id = egui::Id::unique(("viewport-chip", &c.text));
    let r = ui.interact(rect, id, sense);
    let hot = c.button && (r.hovered() || r.has_focus());
    let (fill, border) = if c.accent {
        (t.selection_tint(), Some(t.accent))
    } else if c.boxed {
        (
            if hot { t.row_hover } else { t.window },
            Some(t.control_border),
        )
    } else if hot {
        (t.row_hover, None)
    } else {
        (Color32::TRANSPARENT, None)
    };
    ui.painter().rect(
        rect,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        fill,
        border.map_or(Stroke::NONE, |b| Stroke::new(metrics::BORDER, b)),
        StrokeKind::Inside,
    );
    let icon_only = compact && icon_only(c);
    // the text was cut with an ellipsis: the hover text shows all of it
    let mut cut = false;
    let mut x = rect.min.x + if icon_only { 6.0 } else { 10.0 };
    if let Some(icon) = c.icon {
        let icolor = if c.warn { t.warn } else { color };
        let ir = Rect::from_min_size(
            pos2(x, rect.center().y - metrics::ICON * 0.5),
            Vec2::splat(metrics::ICON),
        );
        icons::paint(ui, ir, icon, metrics::ICON, icolor);
        x += metrics::ICON + 6.0;
    }
    if !icon_only {
        let chevron = if c.menu {
            4.0 + metrics::ICON_SMALL
        } else {
            0.0
        };
        let room = (rect.max.x - 10.0 - chevron - x).max(1.0);
        let mut job = LayoutJob::simple_singleline(c.text.clone(), TextRole::Button.font(), color);
        job.wrap = TextWrapping {
            max_width: room,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('\u{2026}'),
        };
        let g = ui.painter().layout_job(job);
        cut = g.elided;
        let w = g.size().x;
        ui.painter()
            .galley(pos2(x, rect.center().y - g.size().y * 0.5), g, color);
        if c.menu {
            let cr = Rect::from_min_size(
                pos2(x + w + 4.0, rect.center().y - metrics::ICON_SMALL * 0.5),
                Vec2::splat(metrics::ICON_SMALL),
            );
            icons::paint(
                ui,
                cr,
                Icon::ChevronDown,
                metrics::ICON_SMALL,
                t.text_secondary,
            );
        }
    }
    if r.has_focus() {
        focus_ring(ui, rect, &t);
    }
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
    match chip_hover(c, icon_only, cut) {
        Some(text) => tooltip(r, &text, None),
        None => r,
    }
}

/// The hover text of an item: its own hover text, else its label when only the icon shows or
/// the text is cut with an ellipsis (so the whole label can be read).
pub fn chip_hover(c: &Chip, icon_only: bool, cut: bool) -> Option<String> {
    c.hover
        .clone()
        .or_else(|| (icon_only || cut).then(|| c.text.clone()))
}

fn focus_ring(ui: &Ui, rect: Rect, t: &Tokens) {
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        Stroke::new(metrics::FOCUS_RING, t.focus),
        StrokeKind::Outside,
    );
}

fn separator(ui: &Ui, x: f32, bar: Rect, t: &Tokens) {
    ui.painter().vline(
        x,
        (bar.center().y - 10.0)..=(bar.center().y + 10.0),
        Stroke::new(metrics::BORDER, t.separator),
    );
}

/// What the strip asks for.
#[derive(Debug, Default)]
pub struct StripOut {
    /// The responses of the left items, in order (`None`: no room for the item).
    pub chips: Vec<Option<Response>>,
    /// A projection segment was clicked.
    pub projection: Option<Projection>,
    /// Frame All was clicked.
    pub frame_all: bool,
    /// Render... was clicked.
    pub render: bool,
}

/// The labels of the strip's fixed items.
pub const FRAME_ALL: &str = "Frame All";
pub const RENDER: &str = "Render...";
pub const ORTHO: &str = "Ortho";
pub const PERSP: &str = "Persp";

/// The rectangles of the right group of the strip `bar`: Ortho, Persp, Frame All, Render...
pub fn right_items(ui: &Ui, bar: Rect) -> [Rect; 4] {
    let y = bar.center().y - ITEM_H * 0.5;
    let render = Rect::from_min_size(
        pos2(bar.max.x - STRIP_PADDING - ITEM_H, y),
        Vec2::splat(ITEM_H),
    );
    let frame = render.translate(vec2(-(ITEM_H + GAP), 0.0));
    let seg = |s: &str| {
        ui.painter()
            .layout_no_wrap(s.to_owned(), TextRole::Button.font(), Color32::WHITE)
            .size()
            .x
            + 20.0
    };
    let persp_w = seg(PERSP);
    let persp = Rect::from_min_size(
        pos2(frame.min.x - 2.0 * GAP - 1.0 - GAP - persp_w, y),
        vec2(persp_w, ITEM_H),
    );
    let ortho_w = seg(ORTHO);
    let ortho = Rect::from_min_size(pos2(persp.min.x - 2.0 - ortho_w, y), vec2(ortho_w, ITEM_H));
    [ortho, persp, frame, render]
}

/// The layout of the left items: their rectangles (`None`: no room) and whether the items with
/// an icon show the icon only. The first item (the viewed node) is cut to fit before an item is
/// left out; buttons are never left out.
pub fn left_layout(ui: &Ui, bar: Rect, max_x: f32, list: &[Chip]) -> (Vec<Option<Rect>>, bool) {
    let y = bar.center().y - ITEM_H * 0.5;
    let start = bar.min.x + STRIP_PADDING;
    let total = |compact: bool| -> f32 {
        list.iter()
            .map(|c| chip_width(ui, c, compact) + if c.group_end { 4.0 * GAP } else { GAP })
            .sum::<f32>()
    };
    let compact = start + total(false) > max_x;
    let mut widths: Vec<f32> = list.iter().map(|c| chip_width(ui, c, compact)).collect();
    let over = start + total(compact) - max_x;
    if over > 0.0
        && let Some(w) = widths.first_mut()
        && list.first().is_some_and(|c| c.group_end)
    {
        *w = (*w - over).max(96.0);
    }
    let mut x = start;
    let rects = list
        .iter()
        .zip(widths)
        .map(|(c, w)| {
            let r = Rect::from_min_size(pos2(x, y), vec2(w, ITEM_H));
            if r.max.x > max_x && !c.button {
                return None;
            }
            x = r.max.x + if c.group_end { 4.0 * GAP } else { GAP };
            Some(r)
        })
        .collect();
    (rects, compact)
}

/// The viewport toolbar: a fixed bar at the top of the viewport `pane` with `left` (the viewed
/// node, the display mode, Layers, Sun, badges) and, on the right, the Ortho / Persp segments,
/// Frame All and Render... The projection segments also register the old label of the
/// projection item ("Orthographic" or "Perspective": the projection now; a click switches to
/// the other one) for scripts written before the strip.
pub fn strip(ui: &mut Ui, pane: Rect, left: &[Chip], projection: Projection) -> StripOut {
    let t = tokens(ui.ctx());
    let bar = strip_rect(pane);
    // the colour of the other fixed bars (the toolbar of the window, the graph header)
    ui.painter().rect_filled(bar, 0.0, t.panel);
    ui.painter().hline(
        bar.x_range(),
        bar.max.y - metrics::BORDER * 0.5,
        Stroke::new(metrics::BORDER, t.separator),
    );
    let mut out = StripOut::default();
    let [ortho, persp, frame, render] = right_items(ui, bar);

    // left group
    let (rects, compact) = left_layout(ui, bar, ortho.min.x - 4.0 * GAP, left);
    let clip = ui.clip_rect();
    ui.set_clip_rect(clip.intersect(bar));
    for (c, r) in left.iter().zip(rects) {
        out.chips.push(r.map(|r| {
            let resp = chip(ui, r, c, compact);
            if c.group_end {
                separator(ui, r.max.x + 2.0 * GAP, bar, &t);
            }
            resp
        }));
    }

    // right group
    for (label, rr, p, other) in [
        (ORTHO, ortho, Projection::Orthographic, persp),
        (PERSP, persp, Projection::Perspective, ortho),
    ] {
        let selected = projection == p;
        if segment(ui, rr, label, selected, p) {
            out.projection = Some(p);
        }
        if selected {
            // the old projection item: its label is the projection now, a click switches
            HitRegistry::register(
                ui.ctx(),
                HitEntry::new(p.label(), HitRole::Button, other).with_pane("viewport"),
            );
        }
    }
    separator(ui, frame.min.x - 2.0 * GAP + 0.5, bar, &t);
    out.frame_all = icon_button(ui, frame, None, FRAME_ALL, Some("F"));
    out.render = icon_button(ui, render, Some(Icon::Image), RENDER, None);
    ui.set_clip_rect(clip);
    out
}

/// One segment of the projection control.
fn segment(ui: &mut Ui, r: Rect, label: &str, selected: bool, p: Projection) -> bool {
    let t = tokens(ui.ctx());
    let id = egui::Id::unique(("viewport-segment", label));
    let resp = ui.interact(r, id, Sense::click());
    let hot = resp.hovered() || resp.has_focus();
    let (fill, border) = if selected {
        (t.card, Stroke::new(metrics::BORDER, t.control_border))
    } else if hot {
        (t.row_hover, Stroke::NONE)
    } else {
        (Color32::TRANSPARENT, Stroke::NONE)
    };
    ui.painter().rect(
        r,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        fill,
        border,
        StrokeKind::Inside,
    );
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        label,
        TextRole::Button.font(),
        if selected { t.text } else { t.text_secondary },
    );
    if resp.has_focus() {
        focus_ring(ui, r, &t);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, label));
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(label, HitRole::Segment, r)
            .with_id(id)
            .with_selected(selected)
            .with_pane("viewport"),
    );
    let resp = tooltip(resp, p.label(), Some("O"));
    resp.clicked() && !selected
}

/// An icon-only button of the strip with its label as hover text and AccessKit name. Without
/// an icon it draws the four corners of a frame (Frame All).
fn icon_button(ui: &mut Ui, r: Rect, icon: Option<Icon>, label: &str, key: Option<&str>) -> bool {
    let t = tokens(ui.ctx());
    let id = egui::Id::unique(("viewport-icon", label));
    let resp = ui.interact(r, id, Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter()
            .rect_filled(r, CornerRadius::same(metrics::RADIUS_CONTROL), t.row_hover);
    }
    match icon {
        Some(icon) => icons::paint(ui, r, icon, metrics::ICON, t.text),
        None => frame_corners(ui, r, t.text),
    }
    if resp.has_focus() {
        focus_ring(ui, r, &t);
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(label, HitRole::Button, r)
            .with_id(id)
            .with_pane("viewport"),
    );
    tooltip(resp, label, key).clicked()
}

/// The Frame All mark: the four corners of a 14 pt square in the middle of `r`.
fn frame_corners(ui: &Ui, r: Rect, color: Color32) {
    let b = Rect::from_center_size(r.center(), Vec2::splat(13.0));
    let arm = 4.0;
    let stroke = Stroke::new(metrics::ICON_STROKE, color);
    for (corner, dx, dy) in [
        (b.left_top(), 1.0, 1.0),
        (b.right_top(), -1.0, 1.0),
        (b.left_bottom(), 1.0, -1.0),
        (b.right_bottom(), -1.0, -1.0),
    ] {
        ui.painter().line(
            vec![
                corner + vec2(dx * arm, 0.0),
                corner,
                corner + vec2(0.0, dy * arm),
            ],
            stroke,
        );
    }
}

/// The camera gizmo in Tab order: (label, preset, compass bearing in degrees, `None` for Top).
pub const GIZMO: [(&str, Preset, Option<f32>); 9] = [
    ("Top", Preset::Top, None),
    ("N", Preset::North, Some(0.0)),
    ("NE", Preset::IsoNorthEast, Some(45.0)),
    ("E", Preset::East, Some(90.0)),
    ("SE", Preset::IsoSouthEast, Some(135.0)),
    ("S", Preset::South, Some(180.0)),
    ("SW", Preset::IsoSouthWest, Some(225.0)),
    ("W", Preset::West, Some(270.0)),
    ("NW", Preset::IsoNorthWest, Some(315.0)),
];

/// The rectangle of the gizmo in the image `rect` (top right).
pub fn gizmo_rect(rect: Rect) -> Rect {
    Rect::from_min_size(
        pos2(rect.max.x - GIZMO_RIGHT - GIZMO_D, rect.min.y + GIZMO_GAP),
        Vec2::splat(GIZMO_D),
    )
}

/// Where the compass direction `bearing` (degrees clockwise from north) is on the gizmo ring of
/// a camera at `azimuth_deg`: a unit vector on screen (x right, y down). The side the camera
/// looks from is at the bottom.
pub fn ring_dir(azimuth_deg: f64, bearing: f32) -> Vec2 {
    let b = f64::from(bearing).to_radians();
    let a = azimuth_deg.to_radians();
    let (dx, dy) = (b.sin(), b.cos()); // world: x east, y north
    vec2(
        (dx * a.cos() - dy * a.sin()) as f32,
        (-(dx * a.sin() + dy * a.cos())) as f32,
    )
}

/// The target rectangle of each gizmo item, in the order of [`GIZMO`].
pub fn gizmo_targets(rect: Rect, cam: &CameraState) -> [Rect; 9] {
    gizmo_targets_at(rect, cam.azimuth_deg)
}

/// The target rectangle of each gizmo item for a ring turned to `azimuth_deg`.
fn gizmo_targets_at(rect: Rect, azimuth_deg: f64) -> [Rect; 9] {
    let area = gizmo_rect(rect);
    let c = area.center();
    let radius = GIZMO_D * 0.5 - GIZMO_CELL * 0.5;
    GIZMO.map(|(_, _, bearing)| match bearing {
        None => Rect::from_center_size(c, Vec2::splat(GIZMO_TOP)),
        Some(b) => Rect::from_center_size(
            c + ring_dir(azimuth_deg, b) * radius,
            Vec2::splat(GIZMO_CELL),
        ),
    })
}

/// The gizmo item nearest to `pos` among `targets` (the round marks do not overlap, but their
/// square targets can meet at a corner while the ring turns, so the pointer goes to the nearest
/// mark).
pub fn nearest_target(targets: &[Rect], pos: egui::Pos2) -> Option<usize> {
    targets
        .iter()
        .enumerate()
        .filter(|(_, r)| r.contains(pos))
        .min_by(|(_, a), (_, b)| {
            a.center()
                .distance_sq(pos)
                .total_cmp(&b.center().distance_sq(pos))
        })
        .map(|(i, _)| i)
}

/// The colour of the direction letters of the gizmo (spec section 3: 9.45:1 or more on the
/// dark gizmo over any sky).
pub const GIZMO_LETTER: Color32 = Color32::from_rgb(0xC9, 0xCC, 0xD3);

/// The tokens of the camera gizmo: the gizmo is always dark (spec section 3), in the light
/// theme too. It keeps the accent preset and Increase contrast of `ctx`.
pub fn gizmo_tokens(ctx: &egui::Context) -> Tokens {
    let settings = terrane_ui_kit::theme::current(ctx).settings;
    terrane_ui_kit::theme::Theme::resolve_with(
        terrane_ui_kit::theme::ThemeSettings {
            mode: terrane_ui_kit::theme::ThemeMode::Dark,
            ..settings
        },
        terrane_ui_kit::system_theme::SystemTheme::Dark,
    )
    .tokens
}

/// The camera gizmo: a round dial with Top in the middle and the eight compass directions on a
/// ring that turns with the camera. A click asks for that view. The current view has the
/// accent fill and the selected state. The gizmo is dark in both themes.
pub fn gizmo(ui: &mut Ui, rect: Rect, cam: &CameraState) -> Option<Preset> {
    gizmo_with(ui, rect, Preset::matching(cam), cam.azimuth_deg)
}

/// The gizmo with the `current` preset selected and the ring turned to `azimuth_deg` (the
/// Globe view: no preset is current and north is up, azimuth 0).
pub fn gizmo_with(
    ui: &mut Ui,
    rect: Rect,
    current: Option<Preset>,
    azimuth_deg: f64,
) -> Option<Preset> {
    let t = gizmo_tokens(ui.ctx());
    let area = gizmo_rect(rect);
    ui.painter().circle(
        area.center(),
        GIZMO_D * 0.5,
        t.viewport_bar,
        Stroke::new(metrics::BORDER, t.separator),
    );
    let targets = gizmo_targets_at(rect, azimuth_deg);
    let resps: Vec<Response> = GIZMO
        .iter()
        .zip(targets)
        .map(|((label, _, _), r)| {
            ui.interact(
                r,
                egui::Id::unique(("viewport-gizmo", *label)),
                Sense::click(),
            )
        })
        .collect();
    let pointer = ui.input(|i| i.pointer.interact_pos().or(i.pointer.hover_pos()));
    let under = pointer
        .filter(|_| resps.iter().any(|r| r.hovered() || r.clicked()))
        .and_then(|p| nearest_target(&targets, p));
    let mut picked = None;
    for (k, (((label, preset, bearing), r), resp)) in
        GIZMO.iter().zip(targets).zip(resps).enumerate()
    {
        let selected = current == Some(*preset);
        let radius = r.width() * 0.5;
        let fill = if selected {
            t.accent_fill
        } else if under == Some(k) || resp.has_focus() {
            t.row_hover
        } else if bearing.is_none() {
            t.card
        } else {
            Color32::TRANSPARENT
        };
        let stroke = if bearing.is_none() && !selected {
            Stroke::new(metrics::BORDER, t.control_border)
        } else {
            Stroke::NONE
        };
        ui.painter().circle(r.center(), radius, fill, stroke);
        let strong = *label == "N" || bearing.is_none();
        let color = if selected {
            t.on_accent
        } else if strong {
            t.text
        } else {
            GIZMO_LETTER
        };
        let font = if strong {
            TextRole::Label.font()
        } else {
            TextRole::Caption.font()
        };
        ui.painter()
            .text(r.center(), Align2::CENTER_CENTER, *label, font, color);
        if resp.has_focus() {
            ui.painter().circle_stroke(
                r.center(),
                radius + 1.0,
                Stroke::new(metrics::FOCUS_RING, t.focus),
            );
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, *label));
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(*label, HitRole::Button, r)
                .with_id(resp.id)
                .with_selected(selected)
                .with_pane("viewport"),
        );
        let key = preset.number().to_string();
        let resp = tooltip(resp, preset.label(), Some(&key));
        if resp.clicked() {
            // a pointer click goes to the nearest mark, a key press to the focused item
            let by_pointer = resp.clicked_by(egui::PointerButton::Primary);
            let k = if by_pointer { under.unwrap_or(k) } else { k };
            picked = Some(GIZMO[k].1);
        }
    }
    picked
}

/// The screen direction (x right, y down, unit) in which world north points; straight up when
/// north is along the view direction.
pub fn north_on_screen(cam: &CameraState) -> Vec2 {
    let (right, up, _) = cam.basis();
    let v = vec2(right[1] as f32, -(up[1] as f32));
    if v.length() < 1e-3 {
        vec2(0.0, -1.0)
    } else {
        v.normalized()
    }
}

/// The part of the progress line at the bottom edge of the viewport `rect`: from the left to
/// `fraction` of the width when it is known; else a moving part at `phase` (0 to 1), or the
/// full width when `phase` is `None` (animations off).
pub fn progress_span(rect: Rect, fraction: Option<f32>, phase: Option<f32>) -> Rect {
    let line = Rect::from_min_max(pos2(rect.min.x, rect.max.y - PROGRESS_H), rect.max);
    let w = line.width();
    match (fraction, phase) {
        (Some(f), _) => Rect::from_min_size(line.min, vec2(w * f.clamp(0.0, 1.0), PROGRESS_H)),
        (None, Some(p)) => {
            let x0 =
                line.min.x + (w * (1.0 + PROGRESS_SPAN) * p.rem_euclid(1.0)) - w * PROGRESS_SPAN;
            Rect::from_min_max(
                pos2(x0.max(line.min.x), line.min.y),
                pos2((x0 + w * PROGRESS_SPAN).min(line.max.x), line.max.y),
            )
        }
        (None, None) => line,
    }
}

/// Draw the progress line (see [`progress_span`]).
pub fn progress_line(ui: &Ui, rect: Rect, fraction: Option<f32>, phase: Option<f32>) {
    let t = tokens(ui.ctx());
    let span = progress_span(rect, fraction, phase);
    if span.width() > 0.0 {
        ui.painter().rect_filled(span, 0.0, t.accent);
    }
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

/// Opacity of the plate behind a caption line.
pub const CAPTION_PLATE_ALPHA: f32 = terrane_app_core::squares::PLATE_ALPHA;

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

/// The widths of the plates and the gaps of two captions in one line (points).
const CAPTION_GAPS: f32 = 48.0;

/// The captions at the bottom: `left`, and the parts of `right` that have room beside it. The first
/// parts are the most important ones. When `right` starts with the place under the pointer
/// (`pointed`) and there is no room, `left` keeps only its first words.
pub fn captions(ui: &Ui, rect: Rect, left: &str, right: &[String], pointed: bool) {
    let width = |text: &str| {
        let font = TextRole::Caption.font();
        let color = egui::Color32::WHITE;
        let g = ui.painter().layout_no_wrap(text.to_owned(), font, color);
        g.size().x
    };
    let (left, right) = fitting(left, right, pointed, rect.width() - CAPTION_GAPS, &width);
    caption(ui, rect, &left, false);
    if !right.is_empty() {
        caption(ui, rect, &right, true);
    }
}

fn fitting(
    left: &str,
    right: &[String],
    pointed: bool,
    room: f32,
    width: &dyn Fn(&str) -> f32,
) -> (String, String) {
    let short = left.split(',').next().unwrap_or(left);
    // without the pointer the place for the camera stays
    let lefts = [Some(left), pointed.then_some(short)];
    for l in lefts.into_iter().flatten() {
        let free = room - width(l);
        for n in (1..=right.len()).rev() {
            let r = right[..n].join(" \u{b7} ");
            if width(&r) <= free {
                return (l.to_owned(), r);
            }
        }
    }
    (left.to_owned(), String::new())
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
    fn the_captions_never_cover_each_other() {
        // one point for each letter
        let width = |s: &str| s.chars().count() as f32;
        let left = "Camera: isometric, azimuth 45";
        let right = ["X 1 m Y 2 m", "Height 3 m", "World 9 m"].map(String::from);
        let at = |room, pointed| fitting(left, &right, pointed, room, &width);
        let all = "X 1 m Y 2 m \u{b7} Height 3 m \u{b7} World 9 m";
        assert_eq!(at(100.0, true), (left.into(), all.into()));
        assert_eq!(at(56.0, true).1, "X 1 m Y 2 m \u{b7} Height 3 m");
        assert_eq!(at(42.0, true), (left.into(), "X 1 m Y 2 m".into()));
        let short = ("Camera: isometric".into(), "X 1 m Y 2 m".into());
        assert_eq!(at(30.0, true), short);
        assert_eq!(at(30.0, false), (left.into(), String::new()));
    }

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

    use egui::{Context, RawInput};

    /// The default left items of the strip, as the panel makes them.
    fn left_items(viewing: &str) -> Vec<Chip> {
        vec![
            Chip {
                group_end: true,
                ..Chip::label(viewing).icon(Icon::Eye).boxed()
            },
            Chip::button("Lit").menu().boxed(),
            Chip {
                value: Some("Shape, Color".into()),
                ..Chip::button("Layers").icon(Icon::Layers).menu()
            },
            Chip::button("Sun").icon(Icon::Sun).menu(),
            Chip {
                warn: true,
                ..Chip::label("Computing").icon(Icon::Refresh)
            },
        ]
    }

    #[test]
    fn the_strip_and_the_gizmo_register_their_targets() {
        let ctx = Context::default();
        let pane = Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 544.0));
        let rect = image_rect(pane);
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            assert_eq!(gizmo(ui, rect, &CameraState::default()), None);
            let out = strip(
                ui,
                pane,
                &left_items("Viewing: Output \u{b7} Height"),
                Projection::Orthographic,
            );
            assert_eq!(out.chips.len(), 5);
            assert!(out.chips.iter().all(Option::is_some));
            let rs: Vec<Rect> = out.chips.iter().flatten().map(|r| r.rect).collect();
            for w in rs.windows(2) {
                assert!(w[1].min.x > w[0].max.x, "items in order without overlap");
            }
            assert!(out.projection.is_none() && !out.frame_all && !out.render);
            caption(ui, rect, "x", true);
        });
        let reg = HitRegistry::frame(&ctx);
        // a fixed bar at the left, top and right edges; the image has the rest of the pane
        let bar = strip_rect(pane);
        assert_eq!(bar.height(), STRIP_H);
        assert_eq!(bar.min, pane.min);
        assert_eq!(bar.max.x, pane.max.x);
        assert_eq!(rect.min, pos2(pane.min.x, bar.max.y));
        assert_eq!(rect.max, pane.max);
        // the strip covers v < 0.09 at 1024 x 544 (spec 10.2)
        assert!(bar.max.y / pane.height() < 0.09);
        for l in [
            "Viewing: Output \u{b7} Height",
            "Lit",
            "Layers",
            "Sun",
            "Computing",
            "Ortho",
            "Persp",
            "Frame All",
            "Render...",
        ] {
            let e = reg.by_label(l).unwrap_or_else(|| panic!("{l}"));
            assert!(bar.contains_rect(e.rect), "{l} in the strip");
            assert_eq!(e.pane.as_deref(), Some("viewport"));
        }
        for (l, role) in [
            ("Lit", HitRole::Button),
            ("Layers", HitRole::Button),
            ("Sun", HitRole::Button),
            ("Ortho", HitRole::Segment),
            ("Persp", HitRole::Segment),
            ("Frame All", HitRole::Button),
            ("Render...", HitRole::Button),
            ("Computing", HitRole::Label),
        ] {
            assert_eq!(reg.by_label(l).map(|e| e.role), Some(role), "{l}");
        }
        assert_eq!(
            reg.by_label("Layers")
                .and_then(|e| e.value.clone())
                .as_deref(),
            Some("Shape, Color")
        );
        // the gizmo: nine labels, the current view selected, all under the strip at the right
        let area = gizmo_rect(rect);
        assert!(area.min.y > bar.max.y);
        assert!(area.max.x <= rect.max.x);
        assert_eq!(area.width(), GIZMO_D);
        for (l, _, _) in GIZMO {
            let e = reg.by_label(l).unwrap_or_else(|| panic!("{l}"));
            assert!(area.contains_rect(e.rect), "{l} on the gizmo");
            assert_eq!(e.selected, Some(l == "SW"), "{l}");
        }
        assert_eq!(reg.by_label("Top").map(|e| e.rect.width()), Some(GIZMO_TOP));
        assert_eq!(reg.by_label("N").map(|e| e.rect.width()), Some(GIZMO_CELL));
        assert!(
            reg.by_label("Ortho")
                .is_some_and(|e| e.selected == Some(true))
        );
        assert!(
            reg.by_label("Persp")
                .is_some_and(|e| e.selected == Some(false))
        );
        // the old projection item stays as an alias on the other segment: a click switches
        let alias = reg.by_label("Orthographic").expect("alias");
        assert_eq!(alias.rect, reg.by_label("Persp").unwrap().rect);
        assert!(reg.by_label("Perspective").is_none());
        assert!(reg.undersized_targets().is_empty());
    }

    #[test]
    fn a_pane_lower_than_the_strip_has_an_empty_image() {
        let pane = Rect::from_min_size(pos2(10.0, 20.0), vec2(480.0, 30.0));
        assert_eq!(strip_rect(pane), pane);
        let image = image_rect(pane);
        assert_eq!(image.height(), 0.0);
        assert_eq!(image.width(), pane.width());
    }

    #[test]
    fn the_strip_text_is_readable_on_the_bar_in_both_themes() {
        use terrane_ui_kit::tokens::contrast_ratio;
        for t in [Tokens::dark(), Tokens::light()] {
            assert_eq!(t.panel.a(), 255, "the bar is opaque");
            for c in [t.text, t.text_secondary, t.accent_text] {
                let r = contrast_ratio(c, t.panel);
                assert!(r >= 4.5, "dark {}: {r:.2}", t.dark);
            }
        }
    }

    #[test]
    fn gizmo_marks_do_not_overlap_at_any_angle() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(480.0, 240.0));
        let mut c = CameraState::default();
        for az in (0..360).step_by(5) {
            c.set_angles(f64::from(az), 35.3);
            let rs = gizmo_targets(rect, &c);
            let area = gizmo_rect(rect);
            for (i, a) in rs.iter().enumerate() {
                assert!(area.contains_rect(*a), "{az}: {i} outside");
                // the round marks (as wide as the targets) do not overlap
                for b in &rs[i + 1..] {
                    let gap = a.center().distance(b.center()) - (a.width() + b.width()) * 0.5;
                    assert!(gap >= -1e-3, "{az}: marks overlap by {}", -gap);
                }
                // a click on the centre of a target goes to that item
                assert_eq!(nearest_target(&rs, a.center()), Some(i), "{az}: {i}");
            }
        }
        // the smallest viewport (480 x 240) holds the strip and the gizmo
        assert!(gizmo_rect(rect).max.y < rect.max.y - 24.0);
        assert!(gizmo_rect(rect).min.x > rect.min.x + 240.0);
    }

    #[test]
    fn the_gizmo_is_dark_in_both_themes_and_its_letters_stay_readable() {
        use terrane_ui_kit::theme::{Theme, ThemeMode, ThemeSettings};
        use terrane_ui_kit::tokens::{AccentPreset, contrast_ratio};
        // a premultiplied fill over an opaque colour
        let over = |top: Color32, base: Color32| -> Color32 {
            let k = 1.0 - f32::from(top.a()) / 255.0;
            let ch = |t: u8, b: u8| (f32::from(t) + f32::from(b) * k).round().min(255.0) as u8;
            Color32::from_rgb(
                ch(top.r(), base.r()),
                ch(top.g(), base.g()),
                ch(top.b(), base.b()),
            )
        };
        let ctx = Context::default();
        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            for accent in AccentPreset::ALL {
                for increase_contrast in [false, true] {
                    let settings = ThemeSettings {
                        mode,
                        accent,
                        increase_contrast,
                        ..ThemeSettings::default()
                    };
                    Theme::resolve_with(settings, terrane_ui_kit::system_theme::SystemTheme::Dark)
                        .apply(&ctx);
                    let g = gizmo_tokens(&ctx);
                    let want = Theme::resolve_with(
                        ThemeSettings {
                            mode: ThemeMode::Dark,
                            ..settings
                        },
                        terrane_ui_kit::system_theme::SystemTheme::Dark,
                    )
                    .tokens;
                    assert_eq!(g, want, "{mode:?} {accent:?} {increase_contrast}");
                    assert!(g.dark);
                    for sky in [
                        Color32::from_rgb(0x2A, 0x3D, 0x51),
                        Color32::from_rgb(0xC8, 0xD0, 0xD8),
                    ] {
                        let bg = over(g.viewport_bar, sky);
                        assert!(contrast_ratio(GIZMO_LETTER, bg) >= 9.45);
                        assert!(contrast_ratio(g.text, bg) >= 4.5);
                    }
                    assert!(contrast_ratio(g.text, g.card) >= 4.5, "Top");
                    assert!(
                        contrast_ratio(g.on_accent, g.accent_fill) >= 4.5,
                        "{accent:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_ring_turns_with_the_camera() {
        let near = |a: Vec2, b: Vec2| (a - b).length() < 1e-5;
        // looking north from the south: N at the top, E at the right, S at the bottom
        assert!(near(ring_dir(0.0, 0.0), vec2(0.0, -1.0)));
        assert!(near(ring_dir(0.0, 90.0), vec2(1.0, 0.0)));
        assert!(near(ring_dir(0.0, 180.0), vec2(0.0, 1.0)));
        // the default view looks from the south west: SW at the bottom, NE at the top
        assert!(near(ring_dir(45.0, 225.0), vec2(0.0, 1.0)));
        assert!(near(ring_dir(45.0, 45.0), vec2(0.0, -1.0)));
        // the side the camera looks from is at the bottom for every preset with a direction
        for (_, p, bearing) in GIZMO {
            if let Some(b) = bearing {
                let (az, _, _) = p.angles();
                assert!(near(ring_dir(az, b), vec2(0.0, 1.0)), "{p:?}");
            }
        }
        // the ring agrees with north on screen in the top view
        let mut c = CameraState::default();
        for az in [0.0, 30.0, 90.0, 200.0] {
            c.set_angles(az, 90.0);
            assert!(near(ring_dir(az, 0.0), north_on_screen(&c)), "{az}");
        }
    }

    #[test]
    fn a_narrow_strip_shows_icons_and_cuts_the_viewed_node() {
        let ctx = Context::default();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(480.0, 240.0));
        let long = "Viewing: Hydraulic Erosion with a long name \u{b7} Height";
        crate::test_frame(&ctx, RawInput::default(), |ui| {
            let bar = strip_rect(rect);
            let max_x = right_items(ui, bar)[0].min.x - 16.0;
            let list = left_items(long);
            let (rects, compact) = left_layout(ui, bar, max_x, &list);
            assert!(compact);
            // Layers and Sun show their icons only; the viewed node is cut; the badge goes
            assert_eq!(rects[2].map(|r| r.width()), Some(ITEM_H));
            assert_eq!(rects[3].map(|r| r.width()), Some(ITEM_H));
            assert!(rects[0].is_some_and(|r| r.width() < chip_width(ui, &list[0], false)));
            assert!(rects[..4].iter().flatten().all(|r| r.max.x <= max_x));
            assert!(rects[4].is_none());
            // the wide strip keeps the text
            let wide = Rect::from_min_size(pos2(0.0, 0.0), vec2(1024.0, 544.0));
            let bar = strip_rect(wide);
            let max_x = right_items(ui, bar)[0].min.x - 16.0;
            let (_, compact) = left_layout(ui, bar, max_x, &left_items("Viewing: Output"));
            assert!(!compact);
            let _ = strip(ui, rect, &list, Projection::Perspective);
        });
        let reg = HitRegistry::frame(&ctx);
        for l in [long, "Lit", "Layers", "Sun", "Ortho", "Persp", "Frame All"] {
            assert!(reg.by_label(l).is_some(), "{l}");
        }
        assert!(reg.by_label("Computing").is_none());
        assert!(reg.by_label("Perspective").is_some());
        assert!(reg.undersized_targets().is_empty());
    }

    #[test]
    fn a_cut_label_shows_its_whole_text_on_hover() {
        assert_eq!(chip_hover(&Chip::label("Viewing: A"), false, false), None);
        assert_eq!(
            chip_hover(&Chip::label("Viewing: A"), false, true).as_deref(),
            Some("Viewing: A")
        );
        let sun = Chip::button("Sun").icon(Icon::Sun).menu();
        assert_eq!(chip_hover(&sun, true, false).as_deref(), Some("Sun"));
        let lit = Chip::button("Lit").hover("Display mode");
        assert_eq!(
            chip_hover(&lit, false, true).as_deref(),
            Some("Display mode")
        );
        // in a narrow strip the viewed node is cut: hovering it shows the whole label
        let ctx = Context::default();
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(480.0, 240.0));
        let long = "Viewing: Hydraulic Erosion with a long name \u{b7} Height";
        let list = left_items(long);
        let mut at = None;
        for k in 0..8 {
            let raw = RawInput {
                time: Some(f64::from(k)),
                // move the pointer onto the item once, then keep it still
                events: at
                    .filter(|_| k == 1)
                    .map(|p| vec![egui::Event::PointerMoved(p)])
                    .unwrap_or_default(),
                ..RawInput::default()
            };
            crate::test_frame(&ctx, raw, |ui| {
                let out = strip(ui, rect, &list, Projection::Orthographic);
                at = out.chips[0].as_ref().map(|r| r.rect.center());
            });
        }
        let reg = HitRegistry::frame(&ctx);
        let shown: Vec<HitRole> = reg.all_by_label(long).iter().map(|e| e.role).collect();
        assert_eq!(shown.len(), 2, "the item and its hover text: {shown:?}");
    }

    #[test]
    fn the_progress_line_shows_the_fraction_or_moves() {
        let rect = Rect::from_min_size(pos2(10.0, 20.0), vec2(1000.0, 500.0));
        let s = progress_span(rect, Some(0.25), None);
        assert_eq!(s.min, pos2(10.0, 520.0 - PROGRESS_H));
        assert_eq!(s.width(), 250.0);
        assert_eq!(s.max.y, 520.0);
        assert_eq!(progress_span(rect, Some(7.0), Some(0.5)).width(), 1000.0);
        assert_eq!(progress_span(rect, None, None).width(), 1000.0);
        for k in 0..=20 {
            let s = progress_span(rect, None, Some(k as f32 / 20.0));
            assert!(s.min.x >= rect.min.x && s.max.x <= rect.max.x, "{k}");
            assert!(s.width() <= 300.0 + 1e-3, "{k}");
        }
        assert!(progress_span(rect, None, Some(0.5)).width() > 299.0);
    }
}
