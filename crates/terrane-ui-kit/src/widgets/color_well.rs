//! Colour well (K2; inspector `Color` params, gradient stops): a swatch with an editable hex
//! field. A click (or Enter / Space with focus) on the swatch opens a popover with an Oklch
//! picker: a lightness-by-chroma plane at the current hue, a hue strip, sliders for lightness,
//! chroma, hue and alpha, and a hex field.
//!
//! Colours are linear Rec.709 RGBA with straight alpha (`terrane_color::Rgba`, plan 2.2). The
//! picker edits Oklch and converts back with gamut clipping (lightness and hue kept), so every
//! colour the picker makes is inside sRGB. The well remembers the Oklch it set, so the hue of a
//! grey (chroma 0) is not lost while the user drags.
//!
//! HitRegistry labels (for a well labelled `Fill`): `Fill` (button, value `#RRGGBB[AA]`),
//! `Fill hex` (text field); inside the open popover `Fill picker` (popover), `Lightness and
//! chroma` (slider, keys: Left/Right chroma, Up/Down lightness, Shift x10), `Hue strip` (slider,
//! Left/Right), and the slider fields `Lightness`, `Chroma`, `Hue`, `Alpha`, plus `Hex`.

use egui::{
    Color32, CornerRadius, EventFilter, Id, Key, Mesh, Painter, Pos2, Rect, Response, Role, Sense,
    Stroke, StrokeKind, Ui, Vec2, Widget, WidgetInfo,
};
use terrane_color::oklab::{gamut_clip, oklab_to_rgba_clipped, wrap_hue};
use terrane_color::{Oklch, Rgba};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::controls::focus_ring;
use crate::theme::tokens;
use crate::tokens::metrics;
use crate::widgets::popover::popover;
use crate::widgets::slider_field::SliderField;

/// Largest chroma the picker offers (a little above the sRGB maximum of about 0.32).
pub const MAX_CHROMA: f32 = 0.37;
/// Size of the well's swatch.
pub const SWATCH: Vec2 = Vec2::new(40.0, metrics::CONTROL_HEIGHT_DENSE);
/// Width of the popover.
pub const POPOVER_WIDTH: f32 = 248.0;
/// Width of the inline hex field.
pub const HEX_WIDTH: f32 = 84.0;

/// Display colour (sRGB, straight alpha) of a linear colour; non-finite channels show black.
pub fn to_color32(c: Rgba) -> Color32 {
    let c = if c.is_finite() { c } else { Rgba::BLACK };
    let [r, g, b, a] = c.clamped().to_srgb8();
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// The same colour fully opaque.
pub fn to_color32_opaque(c: Rgba) -> Color32 {
    to_color32(Rgba { a: 1.0, ..c })
}

/// `#RRGGBB` (upper case), or `#RRGGBBAA` when the colour is not opaque.
pub fn hex_text(c: Rgba) -> String {
    let [r, g, b, a] = (if c.is_finite() { c } else { Rgba::BLACK })
        .clamped()
        .to_srgb8();
    if a == 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// Parse a typed hex colour: optional `#`, 3, 6 or 8 hex digits, surrounding spaces ignored.
pub fn parse_hex(s: &str) -> Option<Rgba> {
    let s = s.trim();
    let s = s.strip_prefix('#').unwrap_or(s);
    if !matches!(s.len(), 3 | 6 | 8) || !s.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    Rgba::from_hex(&format!("#{s}")).ok()
}

/// Oklch of a linear colour (non-finite colours give black).
pub fn oklch_of(c: Rgba) -> Oklch {
    let c = if c.is_finite() { c } else { Rgba::BLACK };
    c.to_oklab().to_oklch()
}

/// Linear colour of an Oklch value (lightness clamped to 0..1, chroma to 0..[`MAX_CHROMA`],
/// then clipped into sRGB keeping lightness and hue).
pub fn from_oklch(lch: Oklch, alpha: f32) -> Rgba {
    let l = if lch.l.is_finite() {
        lch.l.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let c = if lch.c.is_finite() {
        lch.c.clamp(0.0, MAX_CHROMA)
    } else {
        0.0
    };
    let h = if lch.h.is_finite() { lch.h } else { 0.0 };
    let a = if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        1.0
    };
    oklab_to_rgba_clipped(Oklch::new(l, c, h).to_oklab(), a)
}

/// Whether an Oklch value is inside sRGB without clipping.
pub fn in_gamut(lch: Oklch) -> bool {
    let lab = Oklch::new(lch.l, lch.c, lch.h).to_oklab();
    let clipped = gamut_clip(lab);
    (clipped.a - lab.a).abs() < 1e-4 && (clipped.b - lab.b).abs() < 1e-4
}

/// Paint a grey checkerboard (alpha backdrop) into `rect`.
pub fn paint_checker(painter: &Painter, rect: Rect, cell: f32) {
    let cell = cell.max(2.0);
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_gray(0x9A));
    let cols = (rect.width() / cell).ceil() as i32;
    let rows = (rect.height() / cell).ceil() as i32;
    for y in 0..rows {
        for x in 0..cols {
            if (x + y) % 2 == 0 {
                let r = Rect::from_min_size(
                    rect.min + Vec2::new(x as f32 * cell, y as f32 * cell),
                    Vec2::splat(cell),
                )
                .intersect(rect);
                painter.rect_filled(r, CornerRadius::ZERO, Color32::from_gray(0xD4));
            }
        }
    }
}

/// Paint a colour swatch: checkerboard under translucent colours, 1 px border.
pub fn paint_swatch(painter: &Painter, rect: Rect, color: Rgba, border: Color32) {
    let c = to_color32(color);
    if c.a() < 255 {
        paint_checker(&painter.with_clip_rect(rect), rect, 6.0);
    }
    painter.rect(
        rect,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        c,
        Stroke::new(metrics::BORDER, border),
        StrokeKind::Inside,
    );
}

/// The Oklch the picker shows for `color` (kept between frames so greys keep their hue).
#[derive(Clone, Copy, Debug, PartialEq)]
struct PickerState {
    lch: Oklch,
    alpha: f32,
    for_color: Rgba,
}

fn picker_state(ctx: &egui::Context, id: Id, color: Rgba) -> PickerState {
    let stored = ctx.data(|d| d.get_temp::<PickerState>(id));
    match stored {
        Some(s) if s.for_color == color => s,
        prev => {
            let mut lch = oklch_of(color);
            // Keep the previous hue for a colour without chroma.
            if lch.c < 1e-4
                && let Some(p) = prev
            {
                lch.h = p.lch.h;
            }
            PickerState {
                lch,
                alpha: if color.a.is_finite() {
                    color.a.clamp(0.0, 1.0)
                } else {
                    1.0
                },
                for_color: color,
            }
        }
    }
}

/// A colour well.
pub struct ColorWell<'a> {
    label: String,
    color: &'a mut Rgba,
    show_hex: bool,
    alpha: bool,
}

impl<'a> ColorWell<'a> {
    /// A well for `color`; `label` is its accessible name and HitRegistry label.
    pub fn new(label: impl Into<String>, color: &'a mut Rgba) -> Self {
        Self {
            label: label.into(),
            color,
            show_hex: true,
            alpha: true,
        }
    }

    /// Show the inline hex field next to the swatch (default on).
    pub fn show_hex(mut self, show: bool) -> Self {
        self.show_hex = show;
        self
    }

    /// Offer the alpha slider (default on); without it the picker keeps alpha as it is.
    pub fn alpha(mut self, alpha: bool) -> Self {
        self.alpha = alpha;
        self
    }
}

/// A hex text field that commits on Enter or focus loss; invalid text gets an error border and
/// is kept until fixed or Escape. Returns the response and the committed colour.
pub fn hex_field(
    ui: &mut Ui,
    id: Id,
    color: Rgba,
    label: &str,
    width: f32,
) -> (Response, Option<Rgba>) {
    let b = crate::widgets::table_editor::buffered_text(
        ui,
        id,
        &hex_text(color),
        Vec2::new(width, metrics::CONTROL_HEIGHT_DENSE),
        |s| parse_hex(s).is_some(),
        |te| {
            te.font(TextRole::Value.font())
                .margin(Vec2::new(6.0, 4.0))
                .char_limit(9)
        },
    );
    let out = b
        .committed
        .as_deref()
        .and_then(parse_hex)
        .filter(|c| *c != color);
    let resp = b.response.accessible_name(label);
    let resp = if b.bad.is_some() {
        resp.on_hover_text("Use #RGB, #RRGGBB or #RRGGBBAA")
    } else {
        resp
    };
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::TextField, &resp).with_value(b.text),
    );
    (resp, out)
}

impl Widget for ColorWell<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let ColorWell {
            label,
            color,
            show_hex,
            alpha,
        } = self;
        if !color.is_finite() {
            *color = Rgba::BLACK;
        }
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (rect, mut well) = ui.allocate_exact_size(SWATCH, Sense::click());
            let open = crate::widgets::popover::is_open(&well);
            well.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::ColorWell, ui.is_enabled(), &label);
                info.current_text_value = Some(hex_text(*color));
                info
            });
            if ui.is_rect_visible(rect) {
                let border = if open {
                    t.accent
                } else if well.hovered() {
                    t.control_border_hover
                } else {
                    t.control_border
                };
                paint_swatch(ui.painter(), rect, *color, border);
                focus_ring(ui, rect, &well);
            }
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response(label.as_str(), HitRole::Button, &well)
                    .with_value(hex_text(*color))
                    .with_selected(open),
            );
            let picker_id = well.id.with("oklch");
            let mut changed = false;
            let _ = popover(&well, &format!("{label} picker"), POPOVER_WIDTH, |ui| {
                changed |= picker_ui(ui, picker_id, color, alpha);
            });
            if show_hex {
                let (_, typed) = hex_field(
                    ui,
                    well.id.with("hex"),
                    *color,
                    &format!("{label} hex"),
                    HEX_WIDTH,
                );
                if let Some(c) = typed {
                    *color = if alpha { c } else { Rgba { a: color.a, ..c } };
                    changed = true;
                }
            }
            if changed {
                well.mark_changed();
            }
            well
        });
        row.inner
    }
}

/// The body of the Oklch popover; returns whether the colour changed.
fn picker_ui(ui: &mut Ui, id: Id, color: &mut Rgba, with_alpha: bool) -> bool {
    let mut st = picker_state(ui.ctx(), id, *color);
    let before = st;
    ui.spacing_mut().item_spacing.y = 6.0;
    let w = ui.available_width();
    lc_plane(ui, w, &mut st);
    hue_strip(ui, w, &mut st);
    numeric_sliders(ui, with_alpha, &mut st);
    let typed = hex_row(ui, id, *color);

    if let Some(c) = typed {
        let c = if with_alpha {
            c
        } else {
            Rgba { a: st.alpha, ..c }
        };
        *color = c;
        let lch = oklch_of(c);
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                id,
                PickerState {
                    lch,
                    alpha: c.a,
                    for_color: c,
                },
            )
        });
        return true;
    }
    if st != before {
        let new = from_oklch(st.lch, st.alpha);
        st.for_color = new;
        let changed = new != *color;
        *color = new;
        ui.ctx().data_mut(|d| d.insert_temp(id, st));
        return changed;
    }
    ui.ctx().data_mut(|d| d.insert_temp(id, st));
    false
}

/// The lightness x chroma plane at the current hue: click or drag picks, the arrows step.
fn lc_plane(ui: &mut Ui, w: f32, st: &mut PickerState) {
    let t = tokens(ui.ctx());
    let plane_h = 120.0;
    let (prect, plane) = ui.allocate_exact_size(Vec2::new(w, plane_h), Sense::click_and_drag());
    if let Some(p) = plane.interact_pointer_pos()
        && (plane.dragged() || plane.clicked())
    {
        st.lch.c = ((p.x - prect.left()) / prect.width()).clamp(0.0, 1.0) * MAX_CHROMA;
        st.lch.l = (1.0 - (p.y - prect.top()) / prect.height()).clamp(0.0, 1.0);
        plane.request_focus();
    }
    if plane.has_focus() {
        lock_arrows(ui, plane.id);
        let (dx, dy) = arrow_steps(ui);
        st.lch.c = (st.lch.c + dx * 0.005).clamp(0.0, MAX_CHROMA);
        st.lch.l = (st.lch.l + dy * 0.01).clamp(0.0, 1.0);
    }
    plane.widget_info(|| WidgetInfo::labeled(Role::Slider, true, "Lightness and chroma"));
    if ui.is_rect_visible(prect) {
        paint_plane(ui.painter(), prect, st.lch.h);
        let m = Pos2::new(
            prect.left() + prect.width() * (st.lch.c / MAX_CHROMA).clamp(0.0, 1.0),
            prect.top() + prect.height() * (1.0 - st.lch.l.clamp(0.0, 1.0)),
        );
        ui.painter()
            .circle_stroke(m, 6.0, Stroke::new(2.0, Color32::WHITE));
        ui.painter()
            .circle_stroke(m, 7.5, Stroke::new(1.0, Color32::from_black_alpha(160)));
        ui.painter().rect_stroke(
            prect,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            Stroke::new(metrics::BORDER, t.control_border),
            StrokeKind::Inside,
        );
        focus_ring(ui, prect, &plane);
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response("Lightness and chroma", HitRole::Slider, &plane)
            .with_value(format!("L {:.3} C {:.3}", st.lch.l, st.lch.c)),
    );
}

/// The hue strip: click or drag picks, the arrows step (wrapping at 360°).
fn hue_strip(ui: &mut Ui, w: f32, st: &mut PickerState) {
    let (hrect, strip) =
        ui.allocate_exact_size(Vec2::new(w, metrics::MIN_TARGET), Sense::click_and_drag());
    if let Some(p) = strip.interact_pointer_pos()
        && (strip.dragged() || strip.clicked())
    {
        st.lch.h = ((p.x - hrect.left()) / hrect.width()).clamp(0.0, 1.0) * 360.0;
        if st.lch.h >= 360.0 {
            st.lch.h = 359.9;
        }
        strip.request_focus();
    }
    if strip.has_focus() {
        lock_arrows(ui, strip.id);
        let (dx, _) = arrow_steps(ui);
        st.lch.h = wrap_hue(st.lch.h + dx);
    }
    strip.widget_info(|| WidgetInfo::slider(true, f64::from(st.lch.h), "Hue strip"));
    if ui.is_rect_visible(hrect) {
        let bar = hrect.shrink2(Vec2::new(0.0, 4.0));
        paint_hue_strip(ui.painter(), bar);
        let x = bar.left() + bar.width() * (st.lch.h / 360.0);
        let knob =
            Rect::from_center_size(Pos2::new(x, bar.center().y), Vec2::new(6.0, hrect.height()));
        ui.painter().rect(
            knob,
            CornerRadius::same(2),
            Color32::WHITE,
            Stroke::new(1.0, Color32::from_black_alpha(160)),
            StrokeKind::Outside,
        );
        focus_ring(ui, hrect, &strip);
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response("Hue strip", HitRole::Slider, &strip)
            .with_value(format!("{:.1}", st.lch.h)),
    );
}

/// The Lightness, Chroma, Hue and (with alpha) Alpha slider fields.
fn numeric_sliders(ui: &mut Ui, with_alpha: bool, st: &mut PickerState) {
    let mut l = f64::from(st.lch.l);
    let mut c = f64::from(st.lch.c);
    let mut h = f64::from(st.lch.h);
    let mut a = f64::from(st.alpha);
    if ui
        .add(
            SliderField::new("Lightness", &mut l, 0.0..=1.0)
                .step(0.01)
                .decimals(3),
        )
        .changed()
    {
        st.lch.l = l as f32;
    }
    if ui
        .add(
            SliderField::new("Chroma", &mut c, 0.0..=f64::from(MAX_CHROMA))
                .step(0.005)
                .decimals(3),
        )
        .changed()
    {
        st.lch.c = c as f32;
    }
    if ui
        .add(
            SliderField::new("Hue", &mut h, 0.0..=360.0)
                .step(1.0)
                .decimals(1)
                .suffix("°"),
        )
        .changed()
    {
        st.lch.h = wrap_hue(h as f32);
    }
    if with_alpha
        && ui
            .add(
                SliderField::new("Alpha", &mut a, 0.0..=1.0)
                    .step(0.01)
                    .decimals(2),
            )
            .changed()
    {
        st.alpha = a as f32;
    }
}

/// The Hex field with a swatch of the current colour; returns a colour typed into it.
fn hex_row(ui: &mut Ui, id: Id, color: Rgba) -> Option<Rgba> {
    let t = tokens(ui.ctx());
    let mut typed = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(
            egui::Label::new(TextRole::Label.rich("Hex").color(t.text_secondary)).selectable(false),
        );
        let (_, tc) = hex_field(ui, id.with("hex"), color, "Hex", HEX_WIDTH);
        typed = tc;
        let (r, _) = ui.allocate_exact_size(Vec2::new(40.0, 20.0), Sense::hover());
        paint_swatch(ui.painter(), r, color, t.control_border);
    });
    typed
}

fn lock_arrows(ui: &Ui, id: Id) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        )
    });
}

/// Arrow-key steps this pass: (Right - Left, Up - Down), times ten with Shift.
pub(crate) fn arrow_steps(ui: &Ui) -> (f32, f32) {
    ui.input(|i| {
        let mul = if i.modifiers.shift { 10.0 } else { 1.0 };
        let dx =
            f32::from(i.key_pressed(Key::ArrowRight)) - f32::from(i.key_pressed(Key::ArrowLeft));
        let dy = f32::from(i.key_pressed(Key::ArrowUp)) - f32::from(i.key_pressed(Key::ArrowDown));
        (dx * mul, dy * mul)
    })
}

fn paint_plane(painter: &Painter, rect: Rect, hue: f32) {
    const NX: usize = 24;
    const NY: usize = 12;
    let mut mesh = Mesh::default();
    for j in 0..=NY {
        for i in 0..=NX {
            let u = i as f32 / NX as f32;
            let v = j as f32 / NY as f32;
            let c = from_oklch(Oklch::new(1.0 - v, u * MAX_CHROMA, hue), 1.0);
            mesh.colored_vertex(
                Pos2::new(
                    rect.left() + u * rect.width(),
                    rect.top() + v * rect.height(),
                ),
                to_color32_opaque(c),
            );
        }
    }
    let row = (NX + 1) as u32;
    for j in 0..NY as u32 {
        for i in 0..NX as u32 {
            let a = j * row + i;
            mesh.add_triangle(a, a + 1, a + row);
            mesh.add_triangle(a + 1, a + row + 1, a + row);
        }
    }
    painter.add(mesh);
}

fn paint_hue_strip(painter: &Painter, rect: Rect) {
    const N: usize = 36;
    let mut mesh = Mesh::default();
    for i in 0..=N {
        let u = i as f32 / N as f32;
        let c = to_color32_opaque(from_oklch(Oklch::new(0.75, 0.13, u * 360.0), 1.0));
        let x = rect.left() + u * rect.width();
        mesh.colored_vertex(Pos2::new(x, rect.top()), c);
        mesh.colored_vertex(Pos2::new(x, rect.bottom()), c);
    }
    for i in 0..N as u32 {
        let a = i * 2;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    painter.add(mesh);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip_and_parse() {
        let c = Rgba::from_srgb8([0x8A, 0x83, 0x78, 0xFF]);
        assert_eq!(hex_text(c), "#8A8378");
        assert_eq!(parse_hex("8a8378"), Some(c));
        assert_eq!(parse_hex("  #8A8378 "), Some(c));
        let t = Rgba::from_srgb8([1, 2, 3, 0x80]);
        assert_eq!(hex_text(t), "#01020380");
        assert_eq!(parse_hex("#01020380"), Some(t));
        assert_eq!(parse_hex("#fff"), Some(Rgba::WHITE));
        for bad in ["", "#", "#12345", "#ggg", "1234567890", "#ff ff ff"] {
            assert_eq!(parse_hex(bad), None, "{bad}");
        }
        assert_eq!(hex_text(Rgba::new(f32::NAN, 0.0, 0.0, 1.0)), "#000000");
    }

    #[test]
    fn color32_conversion() {
        assert_eq!(to_color32(Rgba::WHITE), Color32::WHITE);
        assert_eq!(
            to_color32(Rgba::new(2.0, -1.0, 0.0, 1.0)),
            Color32::from_rgb(255, 0, 0)
        );
        assert_eq!(to_color32_opaque(Rgba::TRANSPARENT), Color32::BLACK);
        assert_eq!(
            to_color32(Rgba::new(f32::NAN, 0.0, 0.0, 1.0)),
            Color32::BLACK
        );
    }

    #[test]
    fn oklch_round_trip_in_gamut() {
        let c = Rgba::from_srgb8([0x3D, 0x8B, 0xFD, 0xFF]);
        let lch = oklch_of(c);
        assert!(in_gamut(lch));
        let back = from_oklch(lch, 1.0);
        assert_eq!(back.to_srgb8(), c.to_srgb8());
        // Out of gamut: clipped, lightness kept.
        let wild = Oklch::new(0.6, 0.36, 150.0);
        assert!(!in_gamut(wild));
        let clipped = from_oklch(wild, 0.5);
        assert!((oklch_of(clipped).l - 0.6).abs() < 0.01);
        assert_eq!(clipped.a, 0.5);
        // Bad input never panics.
        let z = from_oklch(
            Oklch {
                l: f32::NAN,
                c: f32::INFINITY,
                h: f32::NAN,
            },
            f32::NAN,
        );
        assert!(z.is_finite());
        assert_eq!(oklch_of(Rgba::new(f32::NAN, 0.0, 0.0, 1.0)).l, 0.0);
    }

    #[test]
    fn checker_and_swatch_paint() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = Rect::from_min_size(Pos2::ZERO, Vec2::new(20.0, 10.0));
            paint_checker(ui.painter(), r, 5.0);
            paint_swatch(
                ui.painter(),
                r,
                Rgba::new(1.0, 0.0, 0.0, 0.5),
                Color32::GRAY,
            );
        });
        out.textures_delta.clear();
    }

    #[test]
    fn grey_keeps_hue() {
        let ctx = egui::Context::default();
        let id = Id::unique("w");
        let grey = Rgba::rgb(0.2, 0.2, 0.2);
        let st = PickerState {
            lch: Oklch::new(0.5, 0.0, 200.0),
            alpha: 1.0,
            for_color: Rgba::rgb(0.5, 0.5, 0.5),
        };
        ctx.data_mut(|d| d.insert_temp(id, st));
        let s = picker_state(&ctx, id, grey);
        assert_eq!(s.lch.h, 200.0);
        assert_eq!(s.for_color, grey);
    }
}
