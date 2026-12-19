//! Picking (plan 2.7: orthographic views pick with parallel rays, perspective views with rays
//! from the eye; the ray maths and the terrain intersection are V1's and L1's, reached through
//! the [`ViewportBackend`]). Owner: A7.
//!
//! The panel works in egui points; the backend works in physical pixels of the full-size
//! viewport image (pixel `(i, j)` has its centre at `(i + 0.5, j + 0.5)`, y down). The render
//! scale (software mode, interaction) does not matter here: picking uses the full size.

use egui::{Pos2, Rect};

use crate::backend::ViewportBackend;
use crate::camera_ctrl::CameraState;

/// The physical pixel position of screen point `p` inside the viewport `rect`, or `None` when
/// `p` lies outside it.
pub fn to_pixel(rect: Rect, p: Pos2, pixels_per_point: f32) -> Option<[f32; 2]> {
    if !rect.contains(p) || !(pixels_per_point.is_finite() && pixels_per_point > 0.0) {
        return None;
    }
    Some([
        (p.x - rect.min.x) * pixels_per_point,
        (p.y - rect.min.y) * pixels_per_point,
    ])
}

/// The size in physical pixels of the viewport `rect`.
pub fn pixel_size(rect: Rect, pixels_per_point: f32) -> [u32; 2] {
    let s = |v: f32| (v * pixels_per_point).round().max(1.0) as u32;
    [s(rect.width()), s(rect.height())]
}

/// The terrain point under screen point `p`, if any.
pub fn pick_at(
    backend: &dyn ViewportBackend,
    camera: &CameraState,
    rect: Rect,
    p: Pos2,
    pixels_per_point: f32,
) -> Option<[f64; 3]> {
    let px = to_pixel(rect, p, pixels_per_point)?;
    backend.pick(camera, pixel_size(rect, pixels_per_point), px)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{BackendStatus, FrameRequest, ViewportImage};
    use crate::camera_ctrl::Bounds;
    use crate::view_tab::ViewOptions;
    use egui::pos2;
    use terrane_app_core::state::AppState;

    struct Flat;
    impl ViewportBackend for Flat {
        fn update(&mut self, _a: &mut AppState, _v: &ViewOptions) {}
        fn render(&mut self, _r: &FrameRequest) -> Option<ViewportImage> {
            None
        }
        fn scene_bounds(&self) -> Option<Bounds> {
            None
        }
        fn pick(&self, _c: &CameraState, size: [u32; 2], px: [f32; 2]) -> Option<[f64; 3]> {
            Some([f64::from(px[0]), f64::from(px[1]), f64::from(size[0])])
        }
        fn status(&self) -> BackendStatus {
            BackendStatus::default()
        }
    }

    #[test]
    fn points_become_physical_pixels() {
        let r = Rect::from_min_size(pos2(10.0, 20.0), egui::vec2(100.0, 50.0));
        assert_eq!(to_pixel(r, pos2(10.0, 20.0), 2.0), Some([0.0, 0.0]));
        assert_eq!(to_pixel(r, pos2(60.0, 45.0), 2.0), Some([100.0, 50.0]));
        assert_eq!(to_pixel(r, pos2(5.0, 45.0), 2.0), None);
        assert_eq!(to_pixel(r, pos2(60.0, 45.0), 0.0), None);
        assert_eq!(pixel_size(r, 1.5), [150, 75]);
        assert_eq!(pixel_size(Rect::NOTHING, 1.0), [1, 1]);
        let hit = pick_at(&Flat, &CameraState::default(), r, pos2(20.0, 30.0), 1.0);
        assert_eq!(hit, Some([10.0, 10.0, 100.0]));
        assert_eq!(
            pick_at(&Flat, &CameraState::default(), r, pos2(0.0, 0.0), 1.0),
            None
        );
    }
}
