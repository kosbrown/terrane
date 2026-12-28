//! The canvas camera: pan and zoom (25-200 %), canvas <-> screen mapping, framing, and the level
//! of detail rules of plan 4 (text hidden below 50 % zoom, fewer wire segments at low zoom), and
//! "frame all" that never zooms below the title zoom (HA2).

use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// Smallest zoom (25 %).
pub const ZOOM_MIN: f32 = 0.25;
/// Largest zoom (200 %).
pub const ZOOM_MAX: f32 = 2.0;
/// Below this zoom card text is not drawn.
pub const TEXT_MIN_ZOOM: f32 = 0.5;
/// Smallest zoom of "frame all" (HA2): the zoom where card titles are drawn. Manual zoom can still
/// go down to [`ZOOM_MIN`].
pub const FRAME_MIN_ZOOM: f32 = TEXT_MIN_ZOOM;
/// Margin around framed cards, screen pixels.
pub const FRAME_MARGIN: f32 = 32.0;
/// Zoom factor of one keyboard zoom step over the graph (Ctrl + and Ctrl -).
pub const ZOOM_STEP: f32 = 1.25;

/// Width of the band along the edge of the graph where a dragged wire pans the view, points.
pub const EDGE_PAN_BAND: f32 = 24.0;
/// Pan speed of a wire held on (or past) the edge of the graph, points per second.
pub const EDGE_PAN_SPEED: f32 = 600.0;

/// The screen pan of one frame of `dt` seconds for a wire end held at `p` in the graph `rect`:
/// near or past an edge the view moves to show more on that side, faster closer to the edge.
/// Zero away from the edges. The result goes to [`View::pan_by`].
pub fn edge_pan(rect: Rect, p: Pos2, dt: f32) -> Vec2 {
    let axis = |p: f32, lo: f32, hi: f32| {
        let near = |d: f32| ((EDGE_PAN_BAND - d) / EDGE_PAN_BAND).clamp(0.0, 1.0);
        (near(p - lo) - near(hi - p)) * EDGE_PAN_SPEED * dt
    };
    vec2(
        axis(p.x, rect.left(), rect.right()),
        axis(p.y, rect.top(), rect.bottom()),
    )
}

/// The result of [`View::frame_readable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Framed {
    /// The whole graph is in the view.
    Fits,
    /// The graph is larger than the view at [`FRAME_MIN_ZOOM`]; the view shows the focus.
    Larger,
}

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

    /// The zoom that shows the canvas rectangle `b` in `rect` with [`FRAME_MARGIN`] (not clamped).
    pub fn fit_zoom(rect: Rect, b: [f32; 4]) -> f32 {
        let w = (b[2] - b[0]).max(1.0);
        let h = (b[3] - b[1]).max(1.0);
        let zx = (rect.width() - 2.0 * FRAME_MARGIN).max(1.0) / w;
        let zy = (rect.height() - 2.0 * FRAME_MARGIN).max(1.0) / h;
        zx.min(zy)
    }

    /// Show the canvas rectangle `b` in `rect` with a margin, at most at 100 %.
    pub fn frame(&mut self, rect: Rect, b: [f32; 4]) {
        self.zoom = Self::fit_zoom(rect, b).clamp(ZOOM_MIN, 1.0);
        let centre = pos2((b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0);
        self.pan = centre.to_vec2() - rect.size() / (2.0 * self.zoom);
    }

    /// "Frame all" that keeps card titles readable (HA2): fit the graph bounds `b` at most at
    /// 100 % and never below [`FRAME_MIN_ZOOM`]. When the graph does not fit at that zoom the view
    /// centres on `focus` (the viewed node, else the selection; `None` means the graph centre)
    /// and, per axis, stays inside the graph bounds plus the margin so no empty canvas shows
    /// beside a graph that is larger than the view.
    pub fn frame_readable(&mut self, rect: Rect, b: [f32; 4], focus: Option<[f32; 4]>) -> Framed {
        let fit = Self::fit_zoom(rect, b);
        if fit >= FRAME_MIN_ZOOM {
            self.frame(rect, b);
            return Framed::Fits;
        }
        self.zoom = FRAME_MIN_ZOOM;
        let f = focus.unwrap_or(b);
        let centre = [(f[0] + f[2]) / 2.0, (f[1] + f[3]) / 2.0];
        let m = FRAME_MARGIN / self.zoom;
        let mut pan = [0.0f32; 2];
        for (i, extent) in [rect.width(), rect.height()].into_iter().enumerate() {
            let e = extent / self.zoom;
            let (lo, hi) = (b[i] - m, b[i + 2] + m);
            pan[i] = if hi - lo <= e {
                // this axis fits: centre the graph on it
                (lo + hi - e) / 2.0
            } else {
                (centre[i] - e / 2.0).clamp(lo, hi - e)
            };
        }
        self.pan = vec2(pan[0], pan[1]);
        Framed::Larger
    }

    /// Pan as little as possible so the canvas rectangle `r` is in the view of `rect` with
    /// [`FRAME_MARGIN`]; on an axis where `r` is larger than the view, its start is shown. The
    /// zoom does not change.
    pub fn reveal(&mut self, rect: Rect, r: [f32; 4]) {
        let m = FRAME_MARGIN / self.zoom;
        let v = self.visible(rect);
        let mut shift = [0.0f32; 2];
        for (i, s) in shift.iter_mut().enumerate() {
            let (lo, hi) = (r[i] - m, r[i + 2] + m);
            let (vlo, vhi) = (v[i], v[i + 2]);
            *s = if lo < vlo || hi - lo > vhi - vlo {
                lo - vlo
            } else if hi > vhi {
                hi - vhi
            } else {
                0.0
            };
        }
        self.pan += vec2(shift[0], shift[1]);
    }

    /// As [`Self::reveal`], for a card with something under it: the margin gives way first, and
    /// when `r` is taller than the view its bottom is shown, not its top.
    pub fn reveal_low(&mut self, rect: Rect, r: [f32; 4]) {
        let v = self.visible(rect);
        let mut shift = [0.0f32; 2];
        for (i, s) in shift.iter_mut().enumerate() {
            let room = (v[i + 2] - v[i]) - (r[i + 2] - r[i]);
            let m = (room / 2.0).clamp(0.0, FRAME_MARGIN / self.zoom);
            let (to_start, to_end) = (r[i] - m - v[i], r[i + 2] + m - v[i + 2]);
            *s = if room < 0.0 {
                if i == 0 { to_start } else { to_end }
            } else {
                // already in view: no change
                to_start.min(0.0) + to_end.max(0.0)
            };
        }
        self.pan += vec2(shift[0], shift[1]);
    }

    /// True if the canvas rectangle `r` is entirely inside the view of `rect`.
    pub fn contains(&self, rect: Rect, r: [f32; 4]) -> bool {
        let v = self.visible(rect);
        let eps = 1e-3;
        r[0] >= v[0] - eps && r[1] >= v[1] - eps && r[2] <= v[2] + eps && r[3] <= v[3] + eps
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
    fn a_wire_near_an_edge_pans_toward_that_edge() {
        let dt = 0.1;
        let full = EDGE_PAN_SPEED * dt;
        assert_eq!(edge_pan(rect(), rect().center(), dt), Vec2::ZERO);
        let left = edge_pan(rect(), pos2(100.0, 250.0), dt);
        assert_eq!(
            left,
            vec2(full, 0.0),
            "on the left edge: shows more on the left"
        );
        let right = edge_pan(rect(), pos2(900.0 - EDGE_PAN_BAND / 2.0, 250.0), dt);
        assert_eq!(
            right,
            vec2(-full / 2.0, 0.0),
            "half way into the band: half speed"
        );
        let past = edge_pan(rect(), pos2(500.0, 600.0), dt);
        assert_eq!(past, vec2(0.0, -full), "past the bottom edge: full speed");
        let mut v = View::default();
        v.pan_by(left);
        assert!(v.pan.x < 0.0, "the view moves to the left of the canvas");
    }

    #[test]
    fn reveal_pans_as_little_as_possible() {
        // the view shows canvas [0, 0] .. [800, 400] at 100 %
        let mut v = View {
            pan: vec2(0.0, 0.0),
            zoom: 1.0,
        };
        v.reveal(rect(), [100.0, 100.0, 300.0, 200.0]);
        assert_eq!(v.pan, vec2(0.0, 0.0), "already in view");
        v.reveal(rect(), [700.0, 300.0, 900.0, 420.0]);
        assert_eq!(
            v.pan,
            vec2(900.0 + FRAME_MARGIN - 800.0, 420.0 + FRAME_MARGIN - 400.0)
        );
        assert!(v.contains(rect(), [700.0, 300.0, 900.0, 420.0]));
        v.reveal(rect(), [-100.0, 0.0, 0.0, 900.0]);
        assert_eq!(
            v.pan,
            vec2(-100.0 - FRAME_MARGIN, -FRAME_MARGIN),
            "taller than the view: its top is shown"
        );
        assert_eq!(v.zoom, 1.0);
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
    fn frame_readable_fits_small_graphs_like_frame() {
        let mut a = View::default();
        let mut b = View::default();
        let g = [0.0, 0.0, 600.0, 300.0];
        assert_eq!(a.frame_readable(rect(), g, None), Framed::Fits);
        b.frame(rect(), g);
        assert_eq!(a, b);
        assert!(a.zoom >= FRAME_MIN_ZOOM && a.show_text());
        assert!(a.contains(rect(), g));
    }

    #[test]
    fn frame_readable_never_goes_below_the_title_zoom() {
        // 800 x 400 view: 6000 x 3000 canvas px would fit only at about 12 %
        let g = [0.0, 0.0, 6000.0, 3000.0];
        let focus = [5800.0, 2900.0, 5950.0, 2990.0];
        let mut v = View::default();
        assert_eq!(v.frame_readable(rect(), g, Some(focus)), Framed::Larger);
        assert_eq!(v.zoom, FRAME_MIN_ZOOM);
        assert!(v.show_text());
        assert!(v.contains(rect(), focus));
        // the view stays inside the graph plus the margin (bottom-right corner here)
        let vis = v.visible(rect());
        assert!(
            (vis[2] - (6000.0 + FRAME_MARGIN / FRAME_MIN_ZOOM)).abs() < 1e-2,
            "{vis:?}"
        );
        assert!(
            (vis[3] - (3000.0 + FRAME_MARGIN / FRAME_MIN_ZOOM)).abs() < 1e-2,
            "{vis:?}"
        );
        // without a focus: the graph centre
        assert_eq!(v.frame_readable(rect(), g, None), Framed::Larger);
        let c = v.to_canvas(rect(), rect().center());
        assert!((c[0] - 3000.0).abs() < 1e-2 && (c[1] - 1500.0).abs() < 1e-2);
        // a focus at the top-left corner
        let corner = [0.0, 0.0, 200.0, 100.0];
        v.frame_readable(rect(), g, Some(corner));
        assert!(v.contains(rect(), corner));
        assert_eq!(v.visible(rect())[0], -FRAME_MARGIN / FRAME_MIN_ZOOM);
    }

    #[test]
    fn frame_readable_centres_an_axis_that_fits() {
        // wide and flat: x does not fit at 50 %, y does and is centred
        let g = [0.0, 0.0, 5000.0, 200.0];
        let focus = [4000.0, 50.0, 4200.0, 150.0];
        let mut v = View::default();
        assert_eq!(v.frame_readable(rect(), g, Some(focus)), Framed::Larger);
        assert!(v.contains(rect(), focus));
        let c = v.to_canvas(rect(), rect().center());
        assert!((c[1] - 100.0).abs() < 1e-2, "{c:?}");
        assert!((c[0] - 4100.0).abs() < 1e-2, "{c:?}");
        // the boundary: exactly fitting at the title zoom is "Fits"
        let w = (800.0 - 2.0 * FRAME_MARGIN) / FRAME_MIN_ZOOM;
        assert_eq!(
            v.frame_readable(rect(), [0.0, 0.0, w, 100.0], None),
            Framed::Fits
        );
        assert!((v.zoom - FRAME_MIN_ZOOM).abs() < 1e-6);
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

    #[test]
    fn reveal_low_shows_the_bottom_of_a_tall_rectangle() {
        let mut v = View {
            pan: vec2(0.0, 0.0),
            zoom: 1.0,
        };
        let h = rect().height();
        let inside = [100.0, 100.0, 300.0, 200.0];
        v.reveal_low(rect(), inside);
        assert_eq!(v.pan, vec2(0.0, 0.0), "in view: no change");
        // taller than the view: its bottom is at the bottom of the view
        v.reveal_low(rect(), [100.0, 50.0, 300.0, h + 150.0]);
        assert!((v.visible(rect())[3] - (h + 150.0)).abs() < 1e-3);
        // as tall as the view: all of it, without a margin
        let same = [100.0, 40.0, 300.0, h + 40.0];
        v.reveal_low(rect(), same);
        assert!(v.contains(rect(), same));
        // with room, the margin of the other reveals
        let mut a = View {
            pan: vec2(0.0, 0.0),
            zoom: 1.0,
        };
        let mut b = a;
        let low = [700.0, 300.0, 900.0, 420.0];
        a.reveal(rect(), low);
        b.reveal_low(rect(), low);
        assert_eq!(a.pan, b.pan);
    }
}
