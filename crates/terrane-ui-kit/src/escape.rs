//! One press of Escape does one thing.
//!
//! Escape closes a window or a pop-up, and it also clears the selection of the graph. Without a
//! rule one press does both. A surface that closes on Escape asks [`closes`]. The app then sees
//! with [`was_used`] that the press had a use, and keeps the selection. egui's own pop-ups
//! (menus, popovers) need no call: the app asks egui if one is open.
//!
//! Windows that stand beside each other ask [`closes_on_top`]: the press closes only the one on
//! top, and none of them when a sheet, a menu or a text field outside the window takes it. A
//! window that opened over a text field in use goes before the field.

use egui::{Context, Id, Key, LayerId, Modifiers};

fn id() -> Id {
    Id::unique("terrane-ui-kit::escape-used")
}

/// True when Escape was pressed in this pass. Call it only when the caller closes something with
/// it: the press then has its use.
pub fn closes(ctx: &Context) -> bool {
    let pressed = ctx.input(|i| i.key_pressed(Key::Escape));
    if pressed {
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| d.insert_temp(id(), pass));
    }
    pressed
}

/// Whether a surface closed on the Escape of this pass.
pub fn was_used(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<u64>(id())) == Some(ctx.cumulative_pass_nr())
}

/// A surface that asks [`closes_on_top`], with the passes of its first and its last question.
#[derive(Clone, Copy)]
struct Surface {
    layer: LayerId,
    opened: u64,
    last: u64,
}

/// The text field in use, the layer it is in and the pass that found it first.
#[derive(Clone, Copy)]
struct Typing {
    field: Id,
    layer: LayerId,
    since: u64,
}

fn surfaces_id() -> Id {
    Id::unique("terrane-ui-kit::escape-surfaces")
}

fn typing_id() -> Id {
    Id::unique("terrane-ui-kit::escape-typing")
}

/// The layer of the widget `id`. Not from its `Response`: to make one in the pass of a click takes
/// the focus from a field that just got it.
fn layer_of(ctx: &Context, id: Id) -> Option<LayerId> {
    ctx.viewport(|v| v.this_pass.widgets.get(id).map(|w| w.layer_id))
}

/// Keep where the user types, for the next pass: egui drops the focus on Escape before any
/// widget runs. The app calls it at the end of each pass.
pub fn end_pass(ctx: &Context) {
    let now = ctx
        .text_edit_focused()
        .then(|| ctx.memory(|m| m.focused()))
        .flatten()
        .and_then(|field| Some((field, layer_of(ctx, field)?)));
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let typing = d.get_temp_mut_or_default::<Option<Typing>>(typing_id());
        *typing = now.map(|(field, layer)| Typing {
            field,
            layer,
            since: typing
                .filter(|t| t.field == field)
                .map_or(pass, |t| t.since),
        });
    });
}

/// [`closes`] for a surface that does not block the rest: a window or a popover in `layer`. Call
/// it in every pass while the surface shows. True when this surface is the one that the press is
/// for; no other widget sees the press then.
pub fn closes_on_top(ctx: &Context, layer: LayerId) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let (surfaces, opened) = ctx.data_mut(|d| {
        let all = d.get_temp_mut_or_default::<Vec<Surface>>(surfaces_id());
        // the surfaces drawn later in this pass are here from the last pass
        all.retain(|s| s.last + 1 >= pass);
        let before = all.iter().find(|s| s.layer == layer);
        let opened = before.map_or(pass, |s| s.opened);
        all.retain(|s| s.layer != layer);
        all.push(Surface {
            layer,
            opened,
            last: pass,
        });
        (all.clone(), opened)
    });
    if !ctx.input(|i| i.key_pressed(Key::Escape)) || was_used(ctx) {
        return false;
    }
    let covered = ctx.memory(|m| m.top_modal_layer()).is_some() || egui::Popup::is_any_open(ctx);
    let typing: Option<Typing> = ctx.data(|d| d.get_temp(typing_id())).flatten();
    if covered || typing.is_some_and(|t| t.layer != layer && t.since >= opened) {
        return false;
    }
    let top = ctx.memory(|m| {
        m.layer_ids()
            .filter(|l| surfaces.iter().any(|s| s.layer == *l))
            .last()
    });
    if top.is_some_and(|l| l != layer) {
        return false;
    }
    let closes = closes(ctx);
    ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    closes
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, RawInput, Rect, pos2, vec2};

    /// A click elsewhere opens a field that asks for the focus (a menu item that opens the quick
    /// add): keeping where the user types leaves the focus there.
    #[test]
    fn the_end_of_the_pass_leaves_the_focus_alone() {
        let ctx = Context::default();
        let mut text = String::new();
        let mut pass = |events: Vec<Event>, focus: bool| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
                events,
                ..RawInput::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut text));
                if focus {
                    r.request_focus();
                }
                end_pass(ui.ctx());
            });
            out.textures_delta.clear();
        };
        let at = pos2(300.0, 200.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        pass(vec![Event::PointerMoved(at)], false);
        pass(vec![button(true)], false);
        pass(vec![button(false)], true);
        pass(Vec::new(), false);
        assert!(ctx.text_edit_focused());
    }
}
