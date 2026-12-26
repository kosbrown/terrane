//! The camera of the Globe view (`docs/dev/globe/design.md` 4). Owner: the Globe view.
//!
//! In the Globe view the terrain is wrapped onto a sphere and the camera orbits the globe
//! centre, always looking at it, north up. [`GlobeCameraState`] holds the longitude and latitude
//! of the point under the view centre and the eye distance in radii (so a saved camera stays
//! valid when the planet size changes); the render bridge turns it into the renderer's
//! `terrane_view::globe::GlobeCamera` field by field. It is saved in the project
//! (`settings["viewport.globe_camera"]`, like the flat camera: no undo step, no dirty mark). The
//! flat camera is kept while the globe is on, so switching back returns to the same flat view.
//!
//! Gestures: a drag turns the globe (the surface follows the pointer when the eye is close), the
//! pan gesture does the same (the globe has no pan: its centre is the pivot), the wheel changes
//! the altitude, a double-click turns the picked point to the view centre and halves the
//! altitude. Presets: 1-4 the four isometric corners, 5 the north pole, 6-9 the map centre and
//! the views from the east, south pole and west, 0 perspective.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::camera_ctrl::{
    DEFAULT_FOV_DEG, FOV_RANGE_DEG, ORBIT_DEG_PER_PT, Projection, ZOOM_PER_PT,
};

/// The project setting that holds the globe camera.
pub const SETTINGS_KEY: &str = "viewport.globe_camera";
/// Closest eye distance from the sea, in radii (the renderer's `MIN_ALTITUDE_R`).
pub const MIN_ALTITUDE_R: f64 = 2e-4;
/// Farthest eye distance from the centre, in radii (the renderer's `MAX_DISTANCE_R`).
pub const MAX_DISTANCE_R: f64 = 50.0;
/// The globe with its relief, in radii, that Frame fits: the Auto relief takes 3 % of the radius.
pub const FRAMED_RADIUS_R: f64 = 1.03;
/// The framed globe fills the view with a 5 % margin.
const FRAME_MARGIN: f64 = 1.05;
/// Latitude of the isometric presets: `atan(1 / sqrt 2)`, as the flat Isometric view.
const ISO_LATITUDE_DEG: f64 = 35.264_389_682_754_654;

/// The camera of the Globe view.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlobeCameraState {
    /// Longitude (degrees, -180 ... 180) of the point under the view centre.
    pub lon_deg: f64,
    /// Latitude (degrees, -90 ... 90) of that point.
    pub lat_deg: f64,
    /// Eye distance from the centre in radii (perspective).
    pub distance_r: f64,
    pub projection: Projection,
    /// Vertical field of view in degrees (perspective).
    pub fov_y_deg: f64,
    /// Visible height in radii (orthographic).
    pub ortho_height_r: f64,
}

impl Default for GlobeCameraState {
    /// The whole globe at 16:10, looking at longitude 0, latitude 20.
    fn default() -> Self {
        let mut c = GlobeCameraState {
            lon_deg: 0.0,
            lat_deg: 20.0,
            distance_r: 3.0,
            projection: Projection::Orthographic,
            fov_y_deg: DEFAULT_FOV_DEG,
            ortho_height_r: 2.0,
        };
        c.frame(1.6);
        c
    }
}

impl GlobeCameraState {
    /// Every number in range (non-finite values take the default's).
    pub fn clamped(mut self) -> Self {
        let fix = |v: f64, d: f64| if v.is_finite() { v } else { d };
        self.lon_deg = wrap_lon(fix(self.lon_deg, 0.0));
        self.lat_deg = fix(self.lat_deg, 0.0).clamp(-90.0, 90.0);
        self.distance_r = fix(self.distance_r, 3.0).clamp(1.0 + MIN_ALTITUDE_R, MAX_DISTANCE_R);
        self.ortho_height_r = fix(self.ortho_height_r, 2.0).clamp(MIN_ALTITUDE_R, MAX_DISTANCE_R);
        self.fov_y_deg =
            fix(self.fov_y_deg, DEFAULT_FOV_DEG).clamp(FOV_RANGE_DEG.0, FOV_RANGE_DEG.1);
        self
    }

    /// Every number finite and in range.
    pub fn is_valid(&self) -> bool {
        self.clamped() == *self
    }

    /// The altitude above the surface in radii (the visible half height in orthographic
    /// projection): the scale of the gestures.
    fn altitude_r(&self) -> f64 {
        match self.projection {
            Projection::Perspective => self.distance_r - 1.0,
            Projection::Orthographic => 0.5 * self.ortho_height_r,
        }
    }

    /// Turn the globe by a pointer movement of `(dx, dy)` points: dragging right turns the
    /// globe to the right (the view moves west), dragging down shows more of the north. Close
    /// to the ground the turn slows, so the surface follows the pointer.
    pub fn orbit(&mut self, dx: f64, dy: f64) {
        let rate = ORBIT_DEG_PER_PT * self.altitude_r().min(1.0);
        self.lon_deg -= dx * rate;
        self.lat_deg += dy * rate;
        *self = self.clamped();
    }

    /// Zoom by a scroll of `delta` points (positive comes closer): the altitude scales.
    pub fn zoom_scroll(&mut self, delta: f64) {
        let k = (-delta * ZOOM_PER_PT).exp();
        if !k.is_finite() {
            return;
        }
        self.distance_r = 1.0 + (self.distance_r - 1.0) * k;
        self.ortho_height_r *= k;
        *self = self.clamped();
    }

    /// Fit the whole globe with a 5 % margin for an image of `aspect`; keeps the point under the
    /// view centre and the projection.
    pub fn frame(&mut self, aspect: f64) {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        let r = FRAMED_RADIUS_R;
        self.ortho_height_r = 2.0 * r * FRAME_MARGIN / aspect.min(1.0);
        let t = (self.fov_y_deg.to_radians() * 0.5).tan();
        let half = t.min(t * aspect).atan();
        self.distance_r = r * FRAME_MARGIN / half.sin().max(1e-6);
        *self = self.clamped();
    }

    /// The other projection, keeping the scale at the globe centre.
    pub fn toggle_projection(&mut self) {
        let t = (self.fov_y_deg.to_radians() * 0.5).tan().max(1e-6);
        match self.projection {
            Projection::Orthographic => {
                self.distance_r = self.ortho_height_r * 0.5 / t;
                self.projection = Projection::Perspective;
            }
            Projection::Perspective => {
                self.ortho_height_r = 2.0 * self.distance_r * t;
                self.projection = Projection::Orthographic;
            }
        }
        *self = self.clamped();
    }

    /// Turn the point at `lon_deg`, `lat_deg` to the view centre and halve the altitude (the
    /// double-click focus).
    pub fn focus(&mut self, lon_deg: f64, lat_deg: f64) {
        if !(lon_deg.is_finite() && lat_deg.is_finite()) {
            return;
        }
        self.lon_deg = lon_deg;
        self.lat_deg = lat_deg;
        self.distance_r = 1.0 + 0.5 * (self.distance_r - 1.0);
        self.ortho_height_r *= 0.5;
        *self = self.clamped();
    }

    /// The camera of preset key `n` (0 ... 9), framed for `aspect`; `None` for another number.
    /// Keys 1-4 look at the four isometric corners, 5 at the north pole, 6 at the map centre,
    /// 7 from the east, 8 at the south pole, 9 from the west, 0 in perspective from here.
    pub fn preset(&self, n: u8, aspect: f64) -> Option<GlobeCameraState> {
        let iso = ISO_LATITUDE_DEG;
        let (lon, lat, projection) = match n {
            1 => (45.0, iso, Projection::Orthographic),
            2 => (135.0, iso, Projection::Orthographic),
            3 => (-135.0, iso, Projection::Orthographic),
            4 => (-45.0, iso, Projection::Orthographic),
            5 => (self.lon_deg, 90.0, Projection::Orthographic),
            6 => (0.0, 0.0, Projection::Orthographic),
            7 => (90.0, 0.0, Projection::Orthographic),
            8 => (self.lon_deg, -90.0, Projection::Orthographic),
            9 => (-90.0, 0.0, Projection::Orthographic),
            0 => (self.lon_deg, self.lat_deg, Projection::Perspective),
            _ => return None,
        };
        let mut c = GlobeCameraState {
            lon_deg: lon,
            lat_deg: lat,
            projection,
            ..*self
        };
        c.frame(aspect);
        Some(c.clamped())
    }

    /// Interpolates towards `to` (`t` 0 ... 1): the longitude the short way round, sizes in log
    /// space.
    pub fn lerp(&self, to: &GlobeCameraState, t: f64) -> GlobeCameraState {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: f64, b: f64| a + (b - a) * t;
        let lmix = |a: f64, b: f64| (a.max(1e-9).ln() * (1.0 - t) + b.max(1e-9).ln() * t).exp();
        let dlon = wrap_lon(to.lon_deg - self.lon_deg);
        GlobeCameraState {
            lon_deg: wrap_lon(self.lon_deg + dlon * t),
            lat_deg: mix(self.lat_deg, to.lat_deg),
            distance_r: 1.0 + lmix(self.distance_r - 1.0, to.distance_r - 1.0),
            projection: if t >= 1.0 {
                to.projection
            } else {
                self.projection
            },
            fov_y_deg: mix(self.fov_y_deg, to.fov_y_deg),
            ortho_height_r: lmix(self.ortho_height_r, to.ortho_height_r),
        }
        .clamped()
    }

    /// The caption of the camera (bottom left of the viewport), e.g.
    /// "Camera: globe, longitude 30° E, latitude 20.0° N".
    pub fn caption(&self) -> String {
        let ew = if self.lon_deg < 0.0 { "W" } else { "E" };
        let ns = if self.lat_deg < 0.0 { "S" } else { "N" };
        format!(
            "Camera: globe, longitude {:.0}\u{b0} {ew}, latitude {:.1}\u{b0} {ns}",
            self.lon_deg.abs(),
            self.lat_deg.abs()
        )
    }

    /// The camera as JSON (project settings).
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// The camera from JSON; `None` when it is missing, malformed or out of range.
    pub fn from_json(v: &Value) -> Option<Self> {
        let c: GlobeCameraState = serde_json::from_value(v.clone()).ok()?;
        c.is_valid().then_some(c)
    }
}

/// A longitude wrapped to -180 ... 180.
pub fn wrap_lon(lon: f64) -> f64 {
    let r = (lon + 180.0).rem_euclid(360.0) - 180.0;
    if r < -180.0 { r + 360.0 } else { r }
}

/// The globe camera with a running animation and a "changed since saved" flag.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlobeCtrl {
    pub camera: GlobeCameraState,
    /// `(from, to, start, duration)` of a running preset or focus animation.
    pub anim: Option<(GlobeCameraState, GlobeCameraState, f64, f64)>,
    /// The camera moved since it was last written into the project.
    pub unsaved: bool,
}

impl GlobeCtrl {
    /// Go to `to`, animated over `duration` seconds from `now` (0: at once).
    pub fn go_to(&mut self, to: GlobeCameraState, now: f64, duration: f64) {
        if duration > 0.0 {
            self.anim = Some((self.camera, to, now, duration));
        } else {
            self.anim = None;
            self.camera = to;
        }
        self.unsaved = true;
    }

    /// Advance the animation; returns true while it runs.
    pub fn tick(&mut self, now: f64) -> bool {
        let Some((from, to, start, duration)) = self.anim else {
            return false;
        };
        if duration <= 0.0 || now >= start + duration {
            self.camera = to;
            self.anim = None;
            return false;
        }
        let t = ((now - start) / duration).clamp(0.0, 1.0);
        self.camera = from.lerp(&to, t * t * (3.0 - 2.0 * t));
        true
    }

    /// The final camera (the animation's target while one runs).
    pub fn target(&self) -> GlobeCameraState {
        self.anim.map_or(self.camera, |a| a.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_globe_camera_is_valid_and_framed() {
        let c = GlobeCameraState::default();
        assert!(c.is_valid());
        assert_eq!(c.projection, Projection::Orthographic);
        assert!(c.ortho_height_r > 2.0 * FRAMED_RADIUS_R);
    }

    #[test]
    fn a_drag_turns_the_globe_and_the_latitude_stops_at_the_poles() {
        let mut c = GlobeCameraState::default();
        let lon = c.lon_deg;
        c.orbit(10.0, 0.0);
        assert!(c.lon_deg < lon, "dragging right moves the view west");
        c.orbit(0.0, 1e6);
        assert_eq!(c.lat_deg, 90.0);
        c.orbit(1e6, 0.0);
        assert!((-180.0..=180.0).contains(&c.lon_deg));
    }

    #[test]
    fn zoom_stays_above_the_minimum_altitude() {
        let mut c = GlobeCameraState {
            projection: Projection::Perspective,
            ..GlobeCameraState::default()
        };
        for _ in 0..100 {
            c.zoom_scroll(500.0);
        }
        assert!(c.distance_r >= 1.0 + MIN_ALTITUDE_R);
        assert!(c.is_valid());
        // Close to the ground a drag turns the globe less.
        let mut near = c;
        near.orbit(10.0, 0.0);
        let mut far = GlobeCameraState {
            projection: Projection::Perspective,
            ..GlobeCameraState::default()
        };
        let far_lon = far.lon_deg;
        far.orbit(10.0, 0.0);
        assert!((near.lon_deg - c.lon_deg).abs() < (far.lon_deg - far_lon).abs());
    }

    #[test]
    fn presets_look_at_the_poles_and_the_sides() {
        let c = GlobeCameraState::default();
        assert_eq!(c.preset(5, 1.6).map(|p| p.lat_deg), Some(90.0));
        assert_eq!(c.preset(8, 1.6).map(|p| p.lat_deg), Some(-90.0));
        let east = c.preset(7, 1.6).expect("east");
        assert_eq!((east.lon_deg, east.lat_deg), (90.0, 0.0));
        assert_eq!(
            c.preset(0, 1.6).map(|p| p.projection),
            Some(Projection::Perspective)
        );
        assert!(c.preset(11, 1.6).is_none());
    }

    #[test]
    fn projection_switch_keeps_the_scale() {
        let mut c = GlobeCameraState::default();
        let h = c.ortho_height_r;
        c.toggle_projection();
        assert_eq!(c.projection, Projection::Perspective);
        c.toggle_projection();
        assert!((c.ortho_height_r - h).abs() < 1e-9);
    }

    #[test]
    fn focus_turns_to_the_point_and_comes_closer() {
        let mut c = GlobeCameraState::default();
        let h = c.ortho_height_r;
        c.focus(100.0, -20.0);
        assert_eq!((c.lon_deg, c.lat_deg), (100.0, -20.0));
        assert!((c.ortho_height_r - 0.5 * h).abs() < 1e-12);
    }

    #[test]
    fn globe_camera_json_round_trip_and_bad_input() {
        let c = GlobeCameraState::default().preset(3, 1.0).expect("preset");
        assert_eq!(GlobeCameraState::from_json(&c.to_json()), Some(c));
        assert!(GlobeCameraState::from_json(&serde_json::json!({"lon_deg": 1})).is_none());
        let mut bad = c.to_json();
        bad["lat_deg"] = serde_json::json!(300.0);
        assert!(GlobeCameraState::from_json(&bad).is_none());
    }

    #[test]
    fn animation_takes_the_short_way_round_the_date_line() {
        let from = GlobeCameraState {
            lon_deg: 170.0,
            ..GlobeCameraState::default()
        };
        let to = GlobeCameraState {
            lon_deg: -170.0,
            ..from
        };
        let mid = from.lerp(&to, 0.5);
        assert!((mid.lon_deg.abs() - 180.0).abs() < 1e-9, "{}", mid.lon_deg);
        let mut ctrl = GlobeCtrl {
            camera: from,
            ..GlobeCtrl::default()
        };
        ctrl.go_to(to, 0.0, 0.2);
        assert!(ctrl.tick(0.1));
        assert!(!ctrl.tick(0.3));
        assert_eq!(ctrl.camera, to);
    }

    #[test]
    fn the_caption_names_the_point_under_the_view_centre() {
        let c = GlobeCameraState {
            lon_deg: -30.0,
            lat_deg: 20.0,
            ..GlobeCameraState::default()
        };
        assert_eq!(
            c.caption(),
            "Camera: globe, longitude 30\u{b0} W, latitude 20.0\u{b0} N"
        );
    }

    #[test]
    fn longitudes_wrap() {
        assert_eq!(wrap_lon(190.0), -170.0);
        assert_eq!(wrap_lon(-190.0), 170.0);
        assert_eq!(wrap_lon(180.0), -180.0);
        assert_eq!(wrap_lon(0.0), 0.0);
    }
}
