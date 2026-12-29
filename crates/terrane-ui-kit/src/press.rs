//! A press that can still become a click keeps the widgets as they are.
//!
//! egui knows a pressed widget by its id, and most ids count the widgets before it. When a
//! result from the background adds or removes a widget between the press and the release, the
//! click is lost or goes to the widget beside it. So nothing from the background may reach the
//! widgets while [`click_pending`] is true: take it in the pass after the release. A drag does
//! not wait: a preview follows it.

use egui::Context;

/// True from the pass of a press to the pass of its release, as long as the release makes a
/// click (not a drag, and not a press longer than a click). It then also asks for another pass,
/// in which the caller takes the results that wait.
pub fn click_pending(ctx: &Context) -> bool {
    let pending = ctx.input(|i| i.pointer.could_any_button_be_click());
    if pending {
        ctx.request_repaint();
    }
    pending
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, pos2};

    fn pass(ctx: &Context, time: f64, events: Vec<Event>) -> bool {
        let raw = RawInput {
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut pending = false;
        let mut out = ctx.run_ui(raw, |ui| pending = click_pending(ui.ctx()));
        out.textures_delta.clear();
        pending
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        }
    }

    #[test]
    fn a_click_is_pending_from_the_press_to_the_release() {
        let ctx = Context::default();
        let at = pos2(20.0, 20.0);
        assert!(!pass(&ctx, 1.0, vec![Event::PointerMoved(at)]));
        assert!(pass(&ctx, 1.1, vec![button(at, true)]));
        assert!(pass(&ctx, 1.2, vec![]));
        assert!(pass(&ctx, 1.3, vec![button(at, false)]), "the release");
        assert!(!pass(&ctx, 1.4, vec![]));
    }

    #[test]
    fn a_drag_and_a_long_press_do_not_hold_the_results_back() {
        let ctx = Context::default();
        let at = pos2(20.0, 20.0);
        pass(&ctx, 1.0, vec![Event::PointerMoved(at)]);
        assert!(pass(&ctx, 1.1, vec![button(at, true)]));
        assert!(!pass(
            &ctx,
            1.2,
            vec![Event::PointerMoved(pos2(90.0, 20.0))]
        ));
        assert!(!pass(&ctx, 1.3, vec![button(at, false)]));
        assert!(pass(&ctx, 2.0, vec![button(at, true)]));
        assert!(!pass(&ctx, 9.0, vec![]), "longer than a click");
    }
}
