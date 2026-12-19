//! The canvas camera: pan and zoom (25-200 %), canvas <-> screen mapping, framing, and the level
//! of detail rules of plan 4 (text hidden below 50 % zoom, fewer wire segments at low zoom).

use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// Smallest zoom (25 %).
pub const ZOOM_MIN: f32 = 0.25;
/// Largest zoom (200 %).
pub const ZOOM_MAX: f32 = 2.0;
/// Below this zoom card text is not drawn.
pub const TEXT_MIN_ZOOM: f32 = 0.5;

/// Pan and zoom of the canvas. `pan` is the canvas point shown at the top-left corner of the
/// canvas rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub pan: Vec2,
    pub zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            pan: vec2(-40.0, -40.0),
            zoom: 1.0,
        }
    }
}

impl View {
    /// Screen position of a canvas point inside `rect`.
    pub fn to_screen(&self, rect: Rect, p: [f32; 2]) -> Pos2 {
        rect.min + (vec2(p[0], p[1]) - self.pan) * self.zoom
    }

    /// Canvas point of a screen position inside `rect`.
    pub fn to_canvas(&self, rect: Rect, s: Pos2) -> [f32; 2] {
        let c = (s - rect.min) / self.zoom + self.pan;
        [c.x, c.y]
    }

    /// Screen rectangle of a canvas rectangle `[x0, y0, x1, y1]`.
    pub fn rect_to_screen(&self, rect: Rect, r: [f32; 4]) -> Rect {
        Rect::from_min_max(
            self.to_screen(rect, [r[0], r[1]]),
            self.to_screen(rect, [r[2], r[3]]),
        )
    }

    /// The canvas rectangle visible in `rect`.
    pub fn visible(&self, rect: Rect) -> [f32; 4] {
        let a = self.to_canvas(rect, rect.min);
        let b = self.to_canvas(rect, rect.max);
        [a[0], a[1], b[0], b[1]]
    }

    /// Zoom by `factor` keeping the canvas point under `anchor` (a screen position) in place.
    pub fn zoom_about(&mut self, rect: Rect, anchor: Pos2, factor: f32) {
        let before = self.to_canvas(rect, anchor);
        self.zoom = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        let after = self.to_canvas(rect, anchor);
        self.pan += vec2(before[0] - after[0], before[1] - after[1]);
    }

    /// Pan by a screen delta (dragging the canvas).
    pub fn pan_by(&mut self, screen_delta: Vec2) {
        self.pan -= screen_delta / self.zoom;
    }

    /// Show the canvas rectangle `b` in `rect` with a margin, at most at 100 %.
    pub fn frame(&mut self, rect: Rect, b: [f32; 4]) {
        let margin = 32.0;
        let w = (b[2] - b[0]).max(1.0);
        let h = (b[3] - b[1]).max(1.0);
        let zx = (rect.width() - 2.0 * margin).max(1.0) / w;
        let zy = (rect.height() - 2.0 * margin).max(1.0) / h;
        self.zoom = zx.min(zy).clamp(ZOOM_MIN, 1.0);
        let centre = pos2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        self.pan = centre.to_vec2() - rect.size() / (2.0 * self.zoom);
    }

    /// True if card text is drawn at this zoom.
    pub fn show_text(&self) -> bool {
        self.zoom >= TEXT_MIN_ZOOM
    }

    /// Line segments of one wire at this zoom (fewer at low zoom).
    pub fn wire_segments(&self) -> usize {
        if self.zoom < 0.4 {
            4
        } else if self.zoom < 0.75 {
            8
        } else {
            16
        }
    }

    /// The zoom in percent, rounded.
    pub fn percent(&self) -> u32 {
        (self.zoom * 100.0).round() as u32
    }
}

/// Points of the Bezier wire from `a` (an output) to `b` (an input), `n` segments.
pub fn wire_points(a: Pos2, b: Pos2, n: usize) -> Vec<Pos2> {
    let dx = ((b.x - a.x).abs() * 0.5).max(30.0);
    let c1 = a + vec2(dx, 0.0);
    let c2 = b - vec2(dx, 0.0);
    let n = n.max(1);
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let p = a.to_vec2() * (u * u * u)
                + c1.to_vec2() * (3.0 * u * u * t)
                + c2.to_vec2() * (3.0 * u * t * t)
                + b.to_vec2() * (t * t * t);
            p.to_pos2()
        })
        .collect()
}

/// Distance from `p` to a polyline.
pub fn distance_to_polyline(p: Pos2, pts: &[Pos2]) -> f32 {
    pts.windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = b - a;
            let len2 = ab.length_sq();
            let t = if len2 > 0.0 {
                ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            p.distance(a + ab * t)
        })
        .fold(f32::INFINITY, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> Rect {
        Rect::from_min_size(pos2(100.0, 50.0), vec2(800.0, 400.0))
    }

    #[test]
    fn mapping_round_trips() {
        let v = View {
            pan: vec2(10.0, -20.0),
            zoom: 0.5,
        };
        let s = v.to_screen(rect(), [30.0, 40.0]);
        assert_eq!(s, pos2(110.0, 80.0));
        assert_eq!(v.to_canvas(rect(), s), [30.0, 40.0]);
        let r = v.rect_to_screen(rect(), [10.0, -20.0, 30.0, 40.0]);
        assert_eq!(r.min, rect().min);
        let vis = v.visible(rect());
        assert_eq!(vis, [10.0, -20.0, 1610.0, 780.0]);
    }

    #[test]
    fn zoom_keeps_the_anchor_and_is_clamped() {
        let mut v = View::default();
        let a = pos2(400.0, 200.0);
        let c = v.to_canvas(rect(), a);
        v.zoom_about(rect(), a, 1.5);
        let c2 = v.to_canvas(rect(), a);
        assert!((c[0] - c2[0]).abs() < 1e-3 && (c[1] - c2[1]).abs() < 1e-3);
        v.zoom_about(rect(), a, 100.0);
        assert_eq!(v.zoom, ZOOM_MAX);
        v.zoom_about(rect(), a, 0.0001);
        assert_eq!(v.zoom, ZOOM_MIN);
        assert_eq!(v.percent(), 25);
        let before = v.pan;
        v.pan_by(vec2(10.0, 0.0));
        assert_eq!(v.pan.x, before.x - 40.0);
    }

    #[test]
    fn framing_fits_and_never_zooms_in_past_100() {
        let mut v = View::default();
        v.frame(rect(), [0.0, 0.0, 100.0, 50.0]);
        assert_eq!(v.zoom, 1.0);
        let c = v.to_screen(rect(), [50.0, 25.0]);
        assert!((c - rect().center()).length() < 1e-3);
        v.frame(rect(), [0.0, 0.0, 10_000.0, 100.0]);
        assert_eq!(v.zoom, ZOOM_MIN);
        v.frame(rect(), [0.0, 0.0, 1472.0, 100.0]);
        assert!((v.zoom - 0.5).abs() < 1e-6);
    }

    #[test]
    fn level_of_detail() {
        let mut v = View::default();
        assert!(v.show_text());
        assert_eq!(v.wire_segments(), 16);
        v.zoom = 0.49;
        assert!(!v.show_text());
        assert_eq!(v.wire_segments(), 8);
        v.zoom = 0.25;
        assert_eq!(v.wire_segments(), 4);
    }

    #[test]
    fn wires_start_and_end_at_the_ports() {
        let pts = wire_points(pos2(0.0, 0.0), pos2(100.0, 50.0), 8);
        assert_eq!(pts.len(), 9);
        assert_eq!(pts[0], pos2(0.0, 0.0));
        assert!((pts[8] - pos2(100.0, 50.0)).length() < 1e-3);
        assert!(distance_to_polyline(pos2(0.0, 0.0), &pts) < 1e-3);
        assert!(distance_to_polyline(pos2(50.0, 200.0), &pts) > 100.0);
        assert_eq!(wire_points(pos2(0.0, 0.0), pos2(1.0, 1.0), 0).len(), 2);
    }
}
