//! The `points` pass of a camera render (plan 3.20): where the points of a point set (plants,
//! fragments, habitats) stand in the picture, as a 0 ... 1 coverage mask.
//!
//! Each point is a disc facing the camera at `(x, y, z)` (z is the point's height in metres)
//! with a radius of `scale` metres, at least [`MIN_RADIUS_PX`] and at most [`MAX_RADIUS_PX`]
//! pixels. A pixel is covered when its centre lies in the disc and the terrain does not hide the
//! point: the depth pass at that pixel is not nearer than the point minus a tolerance of
//! [`DEPTH_TOLERANCE`] of its distance (and at least its radius), so points on the visible
//! ground show and points behind a ridge do not. Points are drawn one after the other in their
//! order, so the result does not depend on threads.

use glam::DVec3;
use terrane_core::field::{Field, FieldKind};
use terrane_core::points::PointSet;

use crate::camera::{OnScreen, Projector};

/// Smallest disc radius in pixels (a point is always visible as a dot).
pub const MIN_RADIUS_PX: f64 = 0.75;
/// Largest disc radius in pixels (points next to the camera do not fill the picture).
pub const MAX_RADIUS_PX: f64 = 64.0;
/// Depth tolerance as a fraction of the point's distance.
pub const DEPTH_TOLERANCE: f64 = 0.003;

/// The coverage of `points` in a picture of `depth`'s size (row 0 at the top); `depth` is the
/// render's depth pass.
pub fn points_pass(points: &PointSet, projector: &Projector, depth: &Field) -> Field {
    let mut out = Field::with_channels(FieldKind::Scalar, depth.region, 1);
    for i in 0..points.len() {
        let (Some(pos), Some(z)) = (points.pos.get(i), points.z.get(i)) else {
            continue;
        };
        let scale = points.scale.get(i).copied().unwrap_or(1.0).abs() as f64;
        let p = DVec3::new(pos[0], pos[1], *z as f64);
        if !p.is_finite() {
            continue;
        }
        if let Some(s) = projector.project(p) {
            draw_disc(&mut out, depth, &s, scale);
        }
    }
    out
}

/// Marks the pixels of one point's disc that the terrain does not hide.
fn draw_disc(out: &mut Field, depth: &Field, s: &OnScreen, radius_m: f64) {
    if !(s.x.is_finite() && s.y.is_finite() && s.depth.is_finite() && s.px_m > 0.0) {
        return;
    }
    let r = (radius_m / s.px_m).clamp(MIN_RADIUS_PX, MAX_RADIUS_PX);
    let (w, h) = (out.w() as f64, out.h() as f64);
    let tol = (DEPTH_TOLERANCE * s.depth).max(radius_m);
    let x0 = (s.x - r).floor().max(0.0);
    let x1 = (s.x + r).ceil().min(w);
    let y0 = (s.y - r).floor().max(0.0);
    let y1 = (s.y + r).ceil().min(h);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    for y in y0 as u32..y1 as u32 {
        for x in x0 as u32..x1 as u32 {
            let (dx, dy) = (x as f64 + 0.5 - s.x, y as f64 + 0.5 - s.y);
            if dx * dx + dy * dy > r * r {
                continue;
            }
            let ground = depth.get(x, y, 0).unwrap_or(f32::INFINITY) as f64;
            if ground + tol >= s.depth {
                out.set(x, y, 0, 1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::points::Point;
    use terrane_core::region::Region;
    use terrane_light::camera_render::{Camera, Projection};

    fn top_down() -> Camera {
        Camera {
            eye: DVec3::new(50.0, 50.0, 1000.0),
            target: DVec3::new(50.0, 50.0, 0.0),
            projection: Projection::Orthographic { width_m: 100.0 },
        }
    }

    #[test]
    fn visible_points_are_drawn_hidden_ones_not() {
        let (w, h) = (100, 100);
        let pr = Projector::new(&top_down(), w, h);
        let region = Region::on_grid(1.0, 0, 0, w, h);
        // Ground at z 0 everywhere (depth 1000), a "roof" at z 500 over the left half.
        let depth = Field::from_fn(FieldKind::Scalar, region, |x, _, _| {
            if x < 50 { 500.0 } else { 1000.0 }
        });
        let mut ps = PointSet::default();
        let mut a = Point::at([75.0, 50.0]);
        a.scale = 2.0;
        ps.push(a);
        ps.push(Point::at([25.0, 50.0]));
        let m = points_pass(&ps, &pr, &depth);
        // Image x = world x (top-down, north up), image y = 100 - world y.
        assert_eq!(m.get(75, 50, 0), Some(1.0));
        assert_eq!(m.get(76, 49, 0), Some(1.0));
        assert_eq!(m.get(80, 50, 0), Some(0.0));
        assert_eq!(m.get(25, 50, 0), Some(0.0));
        let total: f32 = m.data().iter().sum();
        assert!((8.0..=20.0).contains(&total), "{total}");
    }

    #[test]
    fn points_outside_or_broken_are_skipped() {
        let pr = Projector::new(&top_down(), 10, 10);
        let depth = Field::with_channels(FieldKind::Scalar, Region::on_grid(1.0, 0, 0, 10, 10), 1);
        let mut ps = PointSet::default();
        ps.push(Point::at([-500.0, 50.0]));
        ps.push(Point::at([f64::NAN, 50.0]));
        let m = points_pass(&ps, &pr, &depth);
        assert!(m.data().iter().all(|v| *v == 0.0));
    }
}
