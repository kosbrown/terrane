//! How often the window is drawn while Terrane only waits for work.
//!
//! `Context::request_repaint` asks for a frame at once, and egui takes the smallest delay of a
//! pass, so one panel that asks at once makes the whole window run at the rate of the monitor.
//! Motion that the user looks at (a camera flight, a drag) needs that; a wait for a result does
//! not. Panels that wait call [`wait_frame`] in each frame of the wait and [`settle`] once when it
//! ends; a thread that has a result calls [`wake`].

use std::sync::Arc;
use std::time::Duration;

use egui::{Context, ViewportId};

/// The time between two frames while Terrane only waits (about 30 frames each second).
pub const WORK_FRAME: Duration = Duration::from_millis(33);

/// The delay of [`wake`]: not zero, because egui answers a delay of zero with two passes.
const WAKE: Duration = Duration::from_millis(1);

/// Work runs: draw again after [`WORK_FRAME`].
pub fn wait_frame(ctx: &Context) {
    ctx.request_repaint_after(WORK_FRAME);
}

/// A thread has a result: draw the window soon, one pass. Works from each thread.
pub fn wake(ctx: &Context) {
    ctx.request_repaint_after_for(WAKE, ViewportId::ROOT);
}

/// [`wake`] of `ctx` as a function for a thread that does not know egui.
pub fn waker(ctx: &Context) -> Arc<dyn Fn() + Send + Sync> {
    let ctx = ctx.clone();
    Arc::new(move || wake(&ctx))
}

/// The work ended in this pass: draw again at once (two passes), because a bar that was drawn
/// before the end was known still shows the old text. Call it once, not in each frame.
pub fn settle(ctx: &Context) {
    ctx.request_repaint();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The delay until the next pass that egui reports after a pass that runs `f`.
    fn delay(ctx: &Context, f: impl Fn(&Context)) -> Duration {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| f(ui.ctx()));
        out.textures_delta.clear();
        out.viewport_output[&ViewportId::ROOT].repaint_delay
    }

    /// A context at rest (the first passes of egui ask for more).
    fn at_rest() -> Context {
        let ctx = Context::default();
        for _ in 0..4 {
            delay(&ctx, |_| {});
        }
        assert_eq!(delay(&ctx, |_| {}), Duration::MAX);
        ctx
    }

    #[test]
    fn a_wait_is_one_pass_with_a_delay() {
        let ctx = at_rest();
        assert_eq!(delay(&ctx, wait_frame), WORK_FRAME);
        assert_eq!(delay(&ctx, |_| {}), Duration::MAX);
        // the smallest delay wins
        let both = |c: &Context| {
            wait_frame(c);
            settle(c);
        };
        assert_eq!(delay(&ctx, both), Duration::ZERO);
    }

    #[test]
    fn the_end_of_a_wait_is_two_passes() {
        let ctx = at_rest();
        assert_eq!(delay(&ctx, settle), Duration::ZERO);
        assert_eq!(delay(&ctx, |_| {}), Duration::ZERO);
        assert_eq!(delay(&ctx, |_| {}), Duration::MAX);
    }

    #[test]
    fn a_thread_wakes_the_window() {
        let ctx = at_rest();
        assert_eq!(delay(&ctx, wait_frame), WORK_FRAME);
        let (tx, rx) = std::sync::mpsc::channel();
        ctx.set_request_repaint_callback(move |r| {
            let _ = tx.send((r.viewport_id, r.delay));
        });
        let wake = waker(&ctx);
        std::thread::spawn(move || wake()).join().expect("thread");
        assert_eq!(rx.try_recv(), Ok((ViewportId::ROOT, WAKE)));
        // during a pass too: the pass after it comes soon
        assert_eq!(delay(&ctx, super::wake), WAKE);
        assert_eq!(delay(&ctx, |_| {}), Duration::MAX);
    }
}
