//! Navigate tool (plan 4 "Viewport tools": Navigate). Owner: A7.
//!
//! Pointer gestures on the viewport, the same in every tool unless the tool claims the primary
//! button:
//!
//! | Gesture | Effect |
//! |---|---|
//! | primary drag | orbit (azimuth, elevation) |
//! | middle drag, or Shift + primary drag | pan |
//! | Ctrl + primary drag (vertical) | zoom |
//! | scroll wheel | zoom (scrolling up comes closer) |
//! | primary double-click | new pivot on the terrain under the pointer |
//!
//! [`navigate`] reads the pointer of one frame and changes the camera; it reports whether a
//! gesture is running (the viewport renders at half scale meanwhile) and where a double-click
//! asks for a pivot (the panel picks through the backend).

use egui::{Event, Modifiers, MouseWheelUnit, PointerButton, Pos2, Response, Ui, Vec2};

use crate::camera_ctrl::CameraState;
use crate::globe_ctrl::GlobeCameraState;

/// Zoom factor per point of vertical Ctrl-drag.
pub const DRAG_ZOOM_PER_PT: f64 = 0.005;
/// Points per scroll line.
pub const POINTS_PER_LINE: f32 = 50.0;

/// The gesture a drag performs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    Orbit,
    Pan,
    Zoom,
}

impl Gesture {
    /// The gesture of a drag with `button` and `mods`.
    pub fn of(button: PointerButton, mods: Modifiers) -> Option<Gesture> {
        match button {
            PointerButton::Middle => Some(Gesture::Pan),
            PointerButton::Primary if mods.shift => Some(Gesture::Pan),
            PointerButton::Primary if mods.command || mods.ctrl => Some(Gesture::Zoom),
            PointerButton::Primary => Some(Gesture::Orbit),
            _ => None,
        }
    }
}

/// What one frame of navigation did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct NavOutcome {
    /// The camera changed.
    pub changed: bool,
    /// A drag gesture is running.
    pub interacting: bool,
    /// A drag gesture ended this frame (save the camera).
    pub ended: bool,
    /// A double-click asks for a new pivot under this point (screen points).
    pub pivot_at: Option<Pos2>,
}

/// Apply a drag of `delta` points as `g`; `height_pt` is the viewport's height in points.
pub fn apply_drag(cam: &mut CameraState, g: Gesture, delta: Vec2, height_pt: f32) -> bool {
    if delta == Vec2::ZERO {
        return false;
    }
    match g {
        Gesture::Orbit => cam.orbit(f64::from(delta.x), f64::from(delta.y)),
        Gesture::Pan => cam.pan(f64::from(delta.x), f64::from(delta.y), f64::from(height_pt)),
        Gesture::Zoom => cam.zoom((f64::from(delta.y) * DRAG_ZOOM_PER_PT).exp()),
    }
    true
}

/// Total vertical wheel movement of this frame in points (lines and pages converted).
pub fn wheel_points(ui: &Ui, page_pt: f32) -> f32 {
    ui.input(|i| {
        i.events
            .iter()
            .map(|e| match e {
                Event::MouseWheel { unit, delta, .. } => match unit {
                    MouseWheelUnit::Point => delta.y,
                    MouseWheelUnit::Line => delta.y * POINTS_PER_LINE,
                    MouseWheelUnit::Page => delta.y * page_pt,
                },
                _ => 0.0,
            })
            .sum()
    })
}

/// Read one frame of pointer input on the viewport `response` (sensing click and drag) and
/// move `cam`.
pub fn navigate(ui: &Ui, response: &Response, cam: &mut CameraState) -> NavOutcome {
    let mut out = NavOutcome::default();
    let height = response.rect.height().max(1.0);
    let mods = ui.input(|i| i.modifiers);
    for button in [PointerButton::Primary, PointerButton::Middle] {
        if response.dragged_by(button)
            && let Some(g) = Gesture::of(button, mods)
        {
            out.interacting = true;
            out.changed |= apply_drag(cam, g, response.drag_delta(), height);
        }
        if response.drag_stopped_by(button) {
            out.ended = true;
        }
    }
    if response.hovered() {
        let wheel = wheel_points(ui, height);
        if wheel != 0.0 {
            cam.zoom_scroll(f64::from(wheel));
            out.changed = true;
            out.ended = true;
        }
    }
    if response.double_clicked_by(PointerButton::Primary) {
        out.pivot_at = response.interact_pointer_pos();
    }
    out
}

/// The gestures of the Globe view: every drag (primary, middle, with or without Shift) turns
/// the globe, Ctrl + drag and the wheel change the altitude, a double-click asks to focus the
/// point under the pointer (`pivot_at`).
pub fn navigate_globe(ui: &Ui, response: &Response, cam: &mut GlobeCameraState) -> NavOutcome {
    let mut out = NavOutcome::default();
    let mods = ui.input(|i| i.modifiers);
    for button in [PointerButton::Primary, PointerButton::Middle] {
        if response.dragged_by(button) {
            out.interacting = true;
            let d = response.drag_delta();
            if d != Vec2::ZERO {
                if Gesture::of(button, mods) == Some(Gesture::Zoom) {
                    cam.zoom_scroll(
                        -f64::from(d.y) * DRAG_ZOOM_PER_PT / crate::camera_ctrl::ZOOM_PER_PT,
                    );
                } else {
                    cam.orbit(f64::from(d.x), f64::from(d.y));
                }
                out.changed = true;
            }
        }
        if response.drag_stopped_by(button) {
            out.ended = true;
        }
    }
    if response.hovered() {
        let wheel = wheel_points(ui, response.rect.height().max(1.0));
        if wheel != 0.0 {
            cam.zoom_scroll(f64::from(wheel));
            out.changed = true;
            out.ended = true;
        }
    }
    if response.double_clicked_by(PointerButton::Primary) {
        out.pivot_at = response.interact_pointer_pos();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, RawInput, Rect, Sense, pos2, vec2};

    #[test]
    fn gestures_by_button_and_modifier() {
        let none = Modifiers::NONE;
        assert_eq!(
            Gesture::of(PointerButton::Primary, none),
            Some(Gesture::Orbit)
        );
        assert_eq!(Gesture::of(PointerButton::Middle, none), Some(Gesture::Pan));
        assert_eq!(
            Gesture::of(PointerButton::Primary, Modifiers::SHIFT),
            Some(Gesture::Pan)
        );
        assert_eq!(
            Gesture::of(PointerButton::Primary, Modifiers::CTRL),
            Some(Gesture::Zoom)
        );
        assert_eq!(Gesture::of(PointerButton::Secondary, none), None);
    }

    #[test]
    fn drags_orbit_pan_and_zoom() {
        let mut c = CameraState::default();
        assert!(!apply_drag(&mut c, Gesture::Orbit, Vec2::ZERO, 100.0));
        assert!(apply_drag(&mut c, Gesture::Orbit, vec2(10.0, 10.0), 100.0));
        assert!((c.azimuth_deg - 42.0).abs() < 1e-9);
        let p = c.pivot;
        apply_drag(&mut c, Gesture::Pan, vec2(10.0, 0.0), 100.0);
        assert_ne!(c.pivot, p);
        let h = c.ortho_height;
        apply_drag(&mut c, Gesture::Zoom, vec2(0.0, 100.0), 100.0);
        assert!(c.ortho_height > h);
    }

    fn frame(ctx: &Context, events: Vec<Event>, cam: &mut CameraState) -> NavOutcome {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
            events,
            ..RawInput::default()
        };
        let mut out = NavOutcome::default();
        crate::test_frame(ctx, raw, |ui| {
            let r = ui.allocate_rect(ui.max_rect(), Sense::click_and_drag());
            out = navigate(ui, &r, cam);
        });
        out
    }

    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn a_pointer_drag_orbits_and_the_wheel_zooms() {
        let ctx = Context::default();
        let mut c = CameraState::default();
        let a = pos2(200.0, 150.0);
        frame(&ctx, vec![Event::PointerMoved(a)], &mut c);
        frame(&ctx, vec![button(a, true)], &mut c);
        let mut moved = false;
        for i in 1..=5 {
            let o = frame(
                &ctx,
                vec![Event::PointerMoved(a + vec2(10.0 * i as f32, 0.0))],
                &mut c,
            );
            moved |= o.changed && o.interacting;
        }
        assert!(moved);
        let o = frame(&ctx, vec![button(a + vec2(50.0, 0.0), false)], &mut c);
        assert!(o.ended);
        assert!(c.azimuth_deg < 45.0, "dragged right turns the azimuth down");
        let h = c.ortho_height;
        let o = frame(
            &ctx,
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Line,
                delta: vec2(0.0, 1.0),
                modifiers: Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
            }],
            &mut c,
        );
        assert!(o.changed);
        assert!(c.ortho_height < h, "scrolling up comes closer");
    }

    #[test]
    fn a_double_click_asks_for_a_pivot() {
        let ctx = Context::default();
        let mut c = CameraState::default();
        let a = pos2(100.0, 100.0);
        frame(&ctx, vec![Event::PointerMoved(a)], &mut c);
        let mut asked = None;
        for _ in 0..2 {
            frame(&ctx, vec![button(a, true)], &mut c);
            let o = frame(&ctx, vec![button(a, false)], &mut c);
            asked = asked.or(o.pivot_at);
        }
        assert_eq!(asked, Some(a));
    }
}
