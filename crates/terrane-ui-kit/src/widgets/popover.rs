//! Popover (K1): a floating panel anchored under a button (resolution pop-ups, the brush
//! options, the accent picker). Opens on click, Enter or Space on its anchor; closes on a click
//! outside or Escape, and gives focus back to the anchor.

use egui::{CornerRadius, Frame, Key, Margin, Popup, PopupCloseBehavior, Response, Stroke};

use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::tokens;
use crate::tokens::metrics;

/// Show a popover for `anchor` (toggled by clicking it). `label` names the surface in the
/// HitRegistry. Returns the body's value while open.
pub fn popover<R>(
    anchor: &Response,
    label: &str,
    width: f32,
    body: impl FnOnce(&mut egui::Ui) -> R,
) -> Option<R> {
    let ctx = anchor.ctx.clone();
    let t = tokens(&ctx);
    let frame = Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(metrics::BORDER, t.control_border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
        .inner_margin(Margin::same(12))
        .shadow(ctx.style_of(ctx.theme()).visuals.popup_shadow);
    let popup = Popup::from_toggle_button_response(anchor)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .frame(frame)
        .gap(4.0)
        .width(width);
    let id = popup.get_id();
    let shown = popup.show(|ui| {
        ui.set_width(width);
        body(ui)
    });
    let shown = shown.map(|ir| {
        HitRegistry::register(
            &ctx,
            HitEntry::new(label, HitRole::Popover, ir.response.rect),
        );
        ir.inner
    });
    if shown.is_some() && ctx.input(|i| i.key_pressed(Key::Escape)) {
        Popup::close_id(&ctx, id);
        anchor.request_focus();
    }
    shown
}

/// Whether the popover of `anchor` is open.
pub fn is_open(anchor: &Response) -> bool {
    Popup::is_id_open(&anchor.ctx, Popup::default_response_id(anchor))
}
