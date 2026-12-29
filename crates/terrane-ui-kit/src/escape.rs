//! One press of Escape does one thing.
//!
//! Escape closes a window or a pop-up, and it also clears the selection of the graph. Without a
//! rule one press does both. A surface that closes on Escape asks [`closes`]. The app then sees
//! with [`was_used`] that the press had a use, and keeps the selection. egui's own pop-ups
//! (menus, popovers) need no call: the app asks egui if one is open.

use egui::{Context, Id, Key};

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
