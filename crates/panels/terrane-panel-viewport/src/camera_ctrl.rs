//! Camera control and presets (plan 2.7 "Camera"). Owner: A7.
//!
//! The panel keeps its own [`CameraState`] (no wgpu, no terrane-view): the render bridge in
//! `terrane-app` turns it into the renderer's camera field by field. The conventions are the
//! renderer's (`terrane_view::camera`): x east, y north, z up, metres; **azimuth** is the compass
//! heading of the view direction (0 looks north, 90 looks east); **elevation** is the angle of
//! the view below the horizontal (0 horizon, 90 straight down). The default view is
//! **Isometric**: orthographic, azimuth 45, elevation 35.264, terrain framed.
//!
//! Gestures (the Navigate tool): orbit changes azimuth (any value, wrapped to 0 ... 360) and
//! elevation (clamped to 0 ... 90); pan moves the pivot in the screen plane by exactly the
//! pointer movement at the pivot's depth; zoom scales the ortho height (orthographic) or the
//! distance (perspective); a double-click puts the pivot on the picked terrain point.
//!
//! Presets (number keys in the viewport, the compass, the context menu and the action
//! `view.camera_preset`): 1-4 Isometric from the four corners, 5 Top, 6-9 views from the north,
//! east, south and west, 0 Perspective. Preset changes are animated over 200 ms unless motion is
//! reduced. The camera is saved in the project (`settings["viewport.camera"]`).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Elevation of the Isometric view in degrees: `atan(1 / sqrt 2)`.
pub const ISO_ELEVATION_DEG: f64 = 35.264_389_682_754_654;
/// Azimuth of the default Isometric view.
pub const ISO_AZIMUTH_DEG: f64 = 45.0;
/// Perspective field of view range (vertical, degrees).
pub const FOV_RANGE_DEG: (f64, f64) = (20.0, 90.0);
/// Default perspective field of view.
pub const DEFAULT_FOV_DEG: f64 = 45.0;
/// Elevation of the Perspective preset.
pub const PERSPECTIVE_ELEVATION_DEG: f64 = 25.0;
/// Degrees of orbit per point of pointer movement.
pub const ORBIT_DEG_PER_PT: f64 = 0.3;
/// Zoom factor per point of scroll (`exp(-delta * k)`).
pub const ZOOM_PER_PT: f64 = 0.002;
/// Length of a preset animation in seconds (0 with reduced motion).
pub const PRESET_ANIM_S: f64 = 0.2;
/// The project setting that holds the camera.
pub const SETTINGS_KEY: &str = "viewport.camera";

/// Projection of the viewport camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Projection {
    /// Parallel projection (the Isometric default).
    #[default]
    Orthographic,
    /// Perspective with a vertical field of view.
    Perspective,
}

impl Projection {
    /// Label for menus and the options bar.
    pub const fn label(self) -> &'static str {
        match self {
            Projection::Orthographic => "Orthographic",
            Projection::Perspective => "Perspective",
        }
    }
}

/// An axis-aligned box in world metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Bounds {
    /// The box spanned by two corners (any order).
    pub fn new(a: [f64; 3], b: [f64; 3]) -> Self {
        Bounds {
            min: [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])],
            max: [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])],
        }
    }

    /// The default world (16,384 m square, heights 0 ... 4,096 m).
    pub fn default_world() -> Self {
        Bounds::new([0.0; 3], [16_384.0, 16_384.0, 4_096.0])
    }

    /// The centre.
    pub fn center(&self) -> [f64; 3] {
        [
            (self.min[0] + self.max[0]) * 0.5,
            (self.min[1] + self.max[1]) * 0.5,
            (self.min[2] + self.max[2]) * 0.5,
        ]
    }

    /// Length of the diagonal.
    pub fn diagonal(&self) -> f64 {
        len(sub(self.max, self.min))
    }

    /// The eight corners.
    pub fn corners(&self) -> [[f64; 3]; 8] {
        let (a, b) = (self.min, self.max);
        [
            [a[0], a[1], a[2]],
            [b[0], a[1], a[2]],
            [a[0], b[1], a[2]],
            [b[0], b[1], a[2]],
            [a[0], a[1], b[2]],
            [b[0], a[1], b[2]],
            [a[0], b[1], b[2]],
            [b[0], b[1], b[2]],
        ]
    }

    /// Whether every value is finite.
    pub fn is_finite(&self) -> bool {
        self.min
            .iter()
            .chain(self.max.iter())
            .all(|v| v.is_finite())
    }
}

/// The orbit camera of the viewport (the same fields as `terrane_view::camera::Camera`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraState {
    /// The point the camera orbits around and looks at.
    pub pivot: [f64; 3],
    /// Compass heading of the view direction, degrees, 0 ... 360.
    pub azimuth_deg: f64,
    /// Angle of the view below the horizontal, degrees, 0 ... 90.
    pub elevation_deg: f64,
    /// Distance from the pivot to the eye (virtual eye in orthographic projection).
    pub distance: f64,
    pub projection: Projection,
    /// Vertical field of view in degrees (perspective).
    pub fov_y_deg: f64,
    /// Metres visible from the bottom to the top of the image (orthographic).
    pub ortho_height: f64,
}

impl Default for CameraState {
    /// The Isometric view of the default world at 16:10.
    fn default() -> Self {
        CameraState::isometric(Bounds::default_world(), 1.6)
    }
}

impl CameraState {
    /// The Isometric view framing `bounds` for an image of `aspect` (width / height).
    pub fn isometric(bounds: Bounds, aspect: f64) -> Self {
        let mut c = CameraState {
            pivot: bounds.center(),
            azimuth_deg: ISO_AZIMUTH_DEG,
            elevation_deg: ISO_ELEVATION_DEG,
            distance: 1.0,
            projection: Projection::Orthographic,
            fov_y_deg: DEFAULT_FOV_DEG,
            ortho_height: 1.0,
        };
        c.frame(bounds, aspect);
        c
    }

    /// Unit view direction.
    pub fn forward(&self) -> [f64; 3] {
        let az = self.azimuth_deg.to_radians();
        let el = self.elevation_deg.clamp(0.0, 90.0).to_radians();
        [az.sin() * el.cos(), az.cos() * el.cos(), -el.sin()]
    }

    /// `(right, up, forward)` screen basis; `right` stays horizontal (the top view keeps the
    /// heading towards the top of the screen).
    pub fn basis(&self) -> ([f64; 3], [f64; 3], [f64; 3]) {
        let az = self.azimuth_deg.to_radians();
        let f = self.forward();
        let right = [az.cos(), -az.sin(), 0.0];
        (right, cross(right, f), f)
    }

    /// Vertical field of view in radians (clamped).
    pub fn fov_y_rad(&self) -> f64 {
        self.fov_y_deg
            .clamp(FOV_RANGE_DEG.0, FOV_RANGE_DEG.1)
            .to_radians()
    }

    /// The eye (virtual in orthographic projection).
    pub fn eye(&self) -> [f64; 3] {
        add(self.pivot, scale(self.forward(), -self.distance.max(1e-6)))
    }

    /// Height of the image in metres at the pivot's depth.
    pub fn view_height_m(&self) -> f64 {
        match self.projection {
            Projection::Orthographic => self.ortho_height,
            Projection::Perspective => 2.0 * self.distance * (self.fov_y_rad() * 0.5).tan(),
        }
    }

    /// Moves the pivot to the centre of `bounds` and sets the distance and ortho height so the
    /// whole box is in view with a 5 % margin. Keeps the angles and the projection. The ortho
    /// height is the renderer's rule (`terrane_view::camera::Camera::frame`); the perspective
    /// distance is the smallest that keeps all eight corners inside the margin (the renderer's
    /// bounding-sphere rule left a terrain on about 55 % of the view width).
    pub fn frame(&mut self, bounds: Bounds, aspect: f64) {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        if !bounds.is_finite() {
            return;
        }
        self.pivot = bounds.center();
        let (right, up, _) = self.basis();
        let (mut hx, mut hy) = (0.0f64, 0.0f64);
        for c in bounds.corners() {
            let d = sub(c, self.pivot);
            hx = hx.max(dot(d, right).abs());
            hy = hy.max(dot(d, up).abs());
        }
        self.ortho_height = 2.0 * hy.max(hx / aspect).max(1e-3) * 1.05;
        let radius = (bounds.diagonal() * 0.5).max(1e-3);
        let t = (self.fov_y_rad() * 0.5).tan();
        self.distance = match self.projection {
            Projection::Perspective => {
                // corner d (relative to the pivot) at view depth D + d.f must satisfy
                // |d.r| <= (D + d.f) tan_h and |d.u| <= (D + d.f) tan_v, both with the margin
                let (right, up, fwd) = self.basis();
                let tv = t / 1.05;
                let th = tv * aspect;
                let mut need = 0.0f64;
                for c in bounds.corners() {
                    let d = sub(c, self.pivot);
                    let z = dot(d, fwd);
                    let fit = (dot(d, right).abs() / th).max(dot(d, up).abs() / tv) - z;
                    // and every corner in front of the eye
                    need = need.max(fit).max(-z + radius * 0.05);
                }
                need.max(1e-3)
            }
            Projection::Orthographic => {
                let half = t.min(t * aspect).atan();
                (radius / half.sin().max(1e-6) * 1.05).max(radius * 2.0)
            }
        };
    }

    /// Orbit by a pointer movement of `(dx, dy)` points: dragging right turns the terrain to
    /// the right (azimuth falls), dragging down looks more from above.
    pub fn orbit(&mut self, dx: f64, dy: f64) {
        self.azimuth_deg = wrap_deg(self.azimuth_deg - dx * ORBIT_DEG_PER_PT);
        self.elevation_deg = (self.elevation_deg + dy * ORBIT_DEG_PER_PT).clamp(0.0, 90.0);
    }

    /// Sets the angles (azimuth wrapped, elevation clamped).
    pub fn set_angles(&mut self, azimuth_deg: f64, elevation_deg: f64) {
        if azimuth_deg.is_finite() {
            self.azimuth_deg = wrap_deg(azimuth_deg);
        }
        if elevation_deg.is_finite() {
            self.elevation_deg = elevation_deg.clamp(0.0, 90.0);
        }
    }

    /// Pan by a pointer movement of `(dx, dy)` pixels in an image `height_px` pixels high: the
    /// point under the pointer at the pivot's depth follows the pointer.
    pub fn pan(&mut self, dx: f64, dy: f64, height_px: f64) {
        if !(height_px.is_finite() && height_px > 0.0) {
            return;
        }
        let k = self.view_height_m() / height_px;
        let (right, up, _) = self.basis();
        self.pivot = add(self.pivot, add(scale(right, -dx * k), scale(up, dy * k)));
    }

    /// Zoom by `factor` (> 1 shows more terrain, < 1 comes closer); limited to a sane range.
    pub fn zoom(&mut self, factor: f64) {
        if !(factor.is_finite() && factor > 0.0) {
            return;
        }
        match self.projection {
            Projection::Orthographic => {
                self.ortho_height = (self.ortho_height * factor).clamp(1e-2, 1e9);
            }
            Projection::Perspective => {
                self.distance = (self.distance * factor).clamp(1e-2, 1e9);
            }
        }
    }

    /// Zoom by a scroll of `delta` points (positive scrolls in).
    pub fn zoom_scroll(&mut self, delta: f64) {
        self.zoom((-delta * ZOOM_PER_PT).exp());
    }

    /// A new pivot (double-click on the terrain); the eye keeps its direction and the image
    /// keeps its scale.
    pub fn set_pivot(&mut self, p: [f64; 3]) {
        if p.iter().all(|v| v.is_finite()) {
            self.pivot = p;
        }
    }

    /// Switch the projection keeping what is seen at the pivot the same size.
    pub fn set_projection(&mut self, p: Projection) {
        if p == self.projection {
            return;
        }
        let t = (self.fov_y_rad() * 0.5).tan().max(1e-6);
        match p {
            Projection::Perspective => self.distance = (self.ortho_height * 0.5 / t).max(1e-2),
            Projection::Orthographic => self.ortho_height = 2.0 * self.distance * t,
        }
        self.projection = p;
    }

    /// The other projection.
    pub fn toggle_projection(&mut self) {
        self.set_projection(match self.projection {
            Projection::Orthographic => Projection::Perspective,
            Projection::Perspective => Projection::Orthographic,
        });
    }

    /// Every number is finite and in range.
    pub fn is_valid(&self) -> bool {
        self.pivot.iter().all(|v| v.is_finite())
            && self.azimuth_deg.is_finite()
            && (0.0..=90.0).contains(&self.elevation_deg)
            && self.distance.is_finite()
            && self.distance > 0.0
            && self.ortho_height.is_finite()
            && self.ortho_height > 0.0
            && self.fov_y_deg.is_finite()
    }

    /// The camera as JSON (project settings).
    pub fn to_json(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }

    /// The camera from JSON; `None` when it is missing, malformed or out of range.
    pub fn from_json(v: &Value) -> Option<Self> {
        let c: CameraState = serde_json::from_value(v.clone()).ok()?;
        c.is_valid().then_some(c)
    }

    /// Interpolates towards `to` (`t` 0 ... 1): angles the short way round, sizes in log space.
    pub fn lerp(&self, to: &CameraState, t: f64) -> CameraState {
        let t = t.clamp(0.0, 1.0);
        let mix = |a: f64, b: f64| a + (b - a) * t;
        let lmix =
            |a: f64, b: f64| (a.max(1e-9).ln() + (b.max(1e-9).ln() - a.max(1e-9).ln()) * t).exp();
        let mut daz = wrap_deg(to.azimuth_deg - self.azimuth_deg);
        if daz > 180.0 {
            daz -= 360.0;
        }
        CameraState {
            pivot: [
                mix(self.pivot[0], to.pivot[0]),
                mix(self.pivot[1], to.pivot[1]),
                mix(self.pivot[2], to.pivot[2]),
            ],
            azimuth_deg: wrap_deg(self.azimuth_deg + daz * t),
            elevation_deg: mix(self.elevation_deg, to.elevation_deg).clamp(0.0, 90.0),
            distance: lmix(self.distance, to.distance),
            projection: if t >= 1.0 {
                to.projection
            } else {
                self.projection
            },
            fov_y_deg: mix(self.fov_y_deg, to.fov_y_deg),
            ortho_height: lmix(self.ortho_height, to.ortho_height),
        }
    }
}

/// A camera preset (plan 2.7: Isometric x4, Top, N, E, S, W, Perspective).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    /// Isometric from the south-west (the default view).
    IsoSouthWest,
    /// Isometric from the north-west.
    IsoNorthWest,
    /// Isometric from the north-east.
    IsoNorthEast,
    /// Isometric from the south-east.
    IsoSouthEast,
    /// Straight down, north up.
    Top,
    /// From the north, looking south.
    North,
    /// From the east, looking west.
    East,
    /// From the south, looking north.
    South,
    /// From the west, looking east.
    West,
    /// Perspective from the south-west.
    Perspective,
}

impl Preset {
    /// Every preset in key order (1 ... 9, then 0).
    pub const ALL: [Preset; 10] = [
        Preset::IsoSouthWest,
        Preset::IsoNorthWest,
        Preset::IsoNorthEast,
        Preset::IsoSouthEast,
        Preset::Top,
        Preset::North,
        Preset::East,
        Preset::South,
        Preset::West,
        Preset::Perspective,
    ];

    /// The preset of a number key (`0` ... `9`).
    pub fn from_number(n: u8) -> Option<Preset> {
        match n {
            0 => Some(Preset::Perspective),
            1..=9 => Preset::ALL.get(usize::from(n) - 1).copied(),
            _ => None,
        }
    }

    /// The number key of the preset.
    pub fn number(self) -> u8 {
        match self {
            Preset::Perspective => 0,
            p => Preset::ALL
                .iter()
                .position(|q| *q == p)
                .map_or(0, |i| i as u8 + 1),
        }
    }

    /// Label for menus (plain words; "SW" = seen from the south-west).
    pub const fn label(self) -> &'static str {
        match self {
            Preset::IsoSouthWest => "Isometric SW",
            Preset::IsoNorthWest => "Isometric NW",
            Preset::IsoNorthEast => "Isometric NE",
            Preset::IsoSouthEast => "Isometric SE",
            Preset::Top => "Top",
            Preset::North => "North",
            Preset::East => "East",
            Preset::South => "South",
            Preset::West => "West",
            Preset::Perspective => "Perspective",
        }
    }

    /// Azimuth, elevation and projection of the preset.
    pub fn angles(self) -> (f64, f64, Projection) {
        use Projection::*;
        let iso = ISO_ELEVATION_DEG;
        match self {
            Preset::IsoSouthWest => (45.0, iso, Orthographic),
            Preset::IsoNorthWest => (135.0, iso, Orthographic),
            Preset::IsoNorthEast => (225.0, iso, Orthographic),
            Preset::IsoSouthEast => (315.0, iso, Orthographic),
            Preset::Top => (0.0, 90.0, Orthographic),
            Preset::North => (180.0, iso, Orthographic),
            Preset::East => (270.0, iso, Orthographic),
            Preset::South => (0.0, iso, Orthographic),
            Preset::West => (90.0, iso, Orthographic),
            Preset::Perspective => (45.0, PERSPECTIVE_ELEVATION_DEG, Perspective),
        }
    }

    /// The camera of this preset framing `bounds` at `aspect`.
    pub fn camera(self, bounds: Bounds, aspect: f64, fov_y_deg: f64) -> CameraState {
        let (az, el, projection) = self.angles();
        let mut c = CameraState {
            pivot: bounds.center(),
            azimuth_deg: az,
            elevation_deg: el,
            distance: 1.0,
            projection,
            fov_y_deg: fov_y_deg.clamp(FOV_RANGE_DEG.0, FOV_RANGE_DEG.1),
            ortho_height: 1.0,
        };
        c.frame(bounds, aspect);
        c
    }

    /// The preset this camera is at (angles within 0.01 degree and the same projection).
    pub fn matching(c: &CameraState) -> Option<Preset> {
        Preset::ALL.into_iter().find(|p| {
            let (az, el, pr) = p.angles();
            let daz = wrap_deg(c.azimuth_deg - az);
            !(0.01..=359.99).contains(&daz)
                && (c.elevation_deg - el).abs() < 0.01
                && pr == c.projection
        })
    }
}

/// A running camera animation (preset changes).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraAnim {
    pub from: CameraState,
    pub to: CameraState,
    pub start: f64,
    pub duration: f64,
}

impl CameraAnim {
    /// The camera at time `now` and whether the animation has ended.
    pub fn at(&self, now: f64) -> (CameraState, bool) {
        if self.duration <= 0.0 || now >= self.start + self.duration {
            return (self.to, true);
        }
        let t = ((now - self.start) / self.duration).clamp(0.0, 1.0);
        let e = t * t * (3.0 - 2.0 * t); // smoothstep
        (self.from.lerp(&self.to, e), false)
    }
}

/// The camera controller of the panel: the camera, a running animation and a "changed since
/// saved" flag.
#[derive(Clone, Debug, Default)]
pub struct CameraCtrl {
    pub camera: CameraState,
    pub anim: Option<CameraAnim>,
    /// The camera moved since it was last written into the project.
    pub unsaved: bool,
    /// The camera was set from the project or framed for the current terrain.
    pub framed: bool,
}

impl CameraCtrl {
    /// Go to `to`, animated over `duration` seconds from `now` (0: at once).
    pub fn go_to(&mut self, to: CameraState, now: f64, duration: f64) {
        if duration > 0.0 {
            self.anim = Some(CameraAnim {
                from: self.camera,
                to,
                start: now,
                duration,
            });
        } else {
            self.anim = None;
            self.camera = to;
        }
        self.unsaved = true;
    }

    /// Apply preset `p` framing `bounds`.
    pub fn preset(&mut self, p: Preset, bounds: Bounds, aspect: f64, now: f64, duration: f64) {
        let to = p.camera(bounds, aspect, self.camera.fov_y_deg);
        self.go_to(to, now, duration);
    }

    /// Advance the animation; returns true while it runs.
    pub fn tick(&mut self, now: f64) -> bool {
        let Some(a) = self.anim else { return false };
        let (c, done) = a.at(now);
        self.camera = c;
        if done {
            self.anim = None;
        }
        !done
    }

    /// Stop an animation where it is (a gesture takes over).
    pub fn stop(&mut self) {
        self.anim = None;
    }

    /// The final camera (the animation's target while one runs).
    pub fn target(&self) -> CameraState {
        self.anim.map_or(self.camera, |a| a.to)
    }
}

/// `a` wrapped to `0 ... 360`.
pub fn wrap_deg(a: f64) -> f64 {
    let r = a.rem_euclid(360.0);
    if r >= 360.0 { 0.0 } else { r }
}

pub(crate) fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub(crate) fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn scale(a: [f64; 3], k: f64) -> [f64; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(crate) fn len(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, eps: f64) -> bool {
        (a - b).abs() <= eps
    }

    #[test]
    fn default_camera_is_isometric_orthographic() {
        let c = CameraState::default();
        assert_eq!(c.projection, Projection::Orthographic);
        assert_eq!(c.azimuth_deg, 45.0);
        assert!(near(c.elevation_deg, 35.264_389, 1e-5));
        assert_eq!(Preset::matching(&c), Some(Preset::IsoSouthWest));
        assert_eq!(c.pivot, [8192.0, 8192.0, 2048.0]);
        assert!(c.is_valid());
    }

    #[test]
    fn basis_is_orthonormal_at_every_angle() {
        for az in [0.0, 45.0, 133.0, 270.0] {
            for el in [0.0, 35.0, 90.0] {
                let mut c = CameraState::default();
                c.set_angles(az, el);
                let (r, u, f) = c.basis();
                for v in [r, u, f] {
                    assert!(near(len(v), 1.0, 1e-12));
                }
                assert!(near(dot(r, u), 0.0, 1e-12) && near(dot(r, f), 0.0, 1e-12));
                assert!(near(dot(u, f), 0.0, 1e-12));
                assert!(u[2] >= -1e-12, "up never points down");
            }
        }
    }

    #[test]
    fn frame_fits_the_box_with_a_margin() {
        let b = Bounds::new([0.0, 0.0, 0.0], [1000.0, 1000.0, 100.0]);
        let c = CameraState::isometric(b, 1.0);
        let (r, u, _) = c.basis();
        for p in b.corners() {
            let d = sub(p, c.pivot);
            assert!(dot(d, u).abs() * 2.0 <= c.ortho_height);
            assert!(dot(d, r).abs() * 2.0 <= c.ortho_height);
        }
        let mut p = Preset::Perspective.camera(b, 1.0, 45.0);
        assert_eq!(p.projection, Projection::Perspective);
        assert!(p.distance > b.diagonal() * 0.5);
        p.frame(b, f64::NAN);
        assert!(p.is_valid());
    }

    /// Largest |x| / half-width and |y| / half-height of the projected corners (perspective).
    fn perspective_extent(c: &CameraState, b: Bounds, aspect: f64) -> (f64, f64) {
        let (r, u, f) = c.basis();
        let t = (c.fov_y_rad() * 0.5).tan();
        let eye = c.eye();
        let (mut mx, mut my) = (0.0f64, 0.0f64);
        for p in b.corners() {
            let d = sub(p, eye);
            let z = dot(d, f);
            assert!(z > 0.0, "a corner behind the eye");
            mx = mx.max(dot(d, r).abs() / z / (t * aspect));
            my = my.max(dot(d, u).abs() / z / t);
        }
        (mx, my)
    }

    #[test]
    fn perspective_frame_fills_the_view() {
        // M1 verify viewport: the Perspective preset and Frame put the terrain on most of the
        // view (the bounding-sphere distance left it on about 55 % of the width).
        for (b, aspect) in [
            (Bounds::default_world(), 1.6),
            (Bounds::new([0.0; 3], [16_384.0, 16_384.0, 1_100.0]), 1.6),
            (
                Bounds::new([-500.0, 200.0, 10.0], [1500.0, 900.0, 400.0]),
                0.7,
            ),
        ] {
            for (az, el) in [(45.0, 25.0), (200.0, 55.0), (0.0, 90.0), (300.0, 2.0)] {
                for fov in [20.0, 45.0, 90.0] {
                    let mut c = Preset::Perspective.camera(b, aspect, fov);
                    c.set_angles(az, el);
                    c.frame(b, aspect);
                    let (mx, my) = perspective_extent(&c, b, aspect);
                    let m = mx.max(my);
                    assert!(
                        m <= 1.0 / 1.05 + 1e-9,
                        "{az} {el} {fov}: outside ({mx}, {my})"
                    );
                    assert!(m >= 0.9, "{az} {el} {fov}: only {m} of the view");
                }
            }
        }
    }

    #[test]
    fn orbit_wraps_azimuth_and_clamps_elevation() {
        let mut c = CameraState::default();
        c.orbit(200.0, 0.0);
        assert!(near(c.azimuth_deg, wrap_deg(45.0 - 60.0), 1e-9));
        c.orbit(0.0, 1000.0);
        assert_eq!(c.elevation_deg, 90.0);
        c.orbit(0.0, -1000.0);
        assert_eq!(c.elevation_deg, 0.0);
        c.set_angles(-30.0, 120.0);
        assert_eq!((c.azimuth_deg, c.elevation_deg), (330.0, 90.0));
        c.set_angles(f64::NAN, f64::INFINITY);
        assert_eq!((c.azimuth_deg, c.elevation_deg), (330.0, 90.0));
        assert_eq!(wrap_deg(720.0), 0.0);
        assert_eq!(wrap_deg(-0.0), 0.0);
    }

    #[test]
    fn pan_moves_the_pivot_by_the_pointer_distance() {
        let mut c = CameraState::default();
        c.set_angles(0.0, 90.0); // top, north up
        let before = c.pivot;
        let h = c.view_height_m();
        c.pan(100.0, 0.0, 1000.0);
        // dragging right moves the terrain right: the pivot moves west by 100 px of metres
        assert!(near(c.pivot[0], before[0] - 0.1 * h, 1e-6));
        c.pan(0.0, 100.0, 1000.0);
        // dragging down moves the terrain down: the pivot moves north
        assert!(near(c.pivot[1], before[1] + 0.1 * h, 1e-6));
        let p = c.pivot;
        c.pan(5.0, 5.0, 0.0);
        assert_eq!(c.pivot, p);
        // perspective uses the view height at the pivot
        let mut q = Preset::Perspective.camera(Bounds::default_world(), 1.6, 45.0);
        let h = q.view_height_m();
        let p0 = q.pivot;
        q.pan(-50.0, 0.0, 500.0);
        assert!(near(len(sub(q.pivot, p0)), 0.1 * h, 1e-6));
    }

    #[test]
    fn zoom_scales_the_right_quantity() {
        let mut c = CameraState::default();
        let h = c.ortho_height;
        c.zoom(0.5);
        assert!(near(c.ortho_height, h * 0.5, 1e-9));
        c.zoom_scroll(100.0);
        assert!(c.ortho_height < h * 0.5);
        c.zoom(-1.0);
        c.zoom(f64::NAN);
        assert!(c.is_valid());
        let mut p = Preset::Perspective.camera(Bounds::default_world(), 1.6, 45.0);
        let d = p.distance;
        p.zoom(2.0);
        assert!(near(p.distance, 2.0 * d, 1e-9));
    }

    #[test]
    fn projection_switch_keeps_the_scale_at_the_pivot() {
        let mut c = CameraState::default();
        let h = c.view_height_m();
        c.toggle_projection();
        assert_eq!(c.projection, Projection::Perspective);
        assert!(near(c.view_height_m(), h, 1e-6 * h));
        c.toggle_projection();
        assert_eq!(c.projection, Projection::Orthographic);
        assert!(near(c.view_height_m(), h, 1e-6 * h));
        c.set_projection(Projection::Orthographic);
        assert_eq!(c.projection, Projection::Orthographic);
    }

    #[test]
    fn presets_by_number_and_their_angles() {
        for (i, p) in Preset::ALL.iter().enumerate() {
            let n = if i == 9 { 0 } else { i as u8 + 1 };
            assert_eq!(Preset::from_number(n), Some(*p));
            assert_eq!(p.number(), n);
            let c = p.camera(Bounds::default_world(), 1.6, 45.0);
            assert_eq!(Preset::matching(&c), Some(*p), "{}", p.label());
            assert!(c.is_valid());
        }
        assert_eq!(Preset::from_number(10), None);
        assert_eq!(Preset::Top.angles().1, 90.0);
        // North looks south, so the view direction's y is negative.
        let n = Preset::North.camera(Bounds::default_world(), 1.0, 45.0);
        assert!(n.forward()[1] < 0.0);
        let mut free = CameraState::default();
        free.set_angles(77.0, 50.0);
        assert_eq!(Preset::matching(&free), None);
    }

    #[test]
    fn json_round_trip_and_bad_input() {
        let mut c = CameraState::default();
        c.set_angles(123.0, 12.0);
        c.toggle_projection();
        let v = c.to_json();
        assert_eq!(CameraState::from_json(&v), Some(c));
        assert_eq!(v["projection"], "perspective");
        assert_eq!(
            CameraState::from_json(&serde_json::json!({"pivot": 3})),
            None
        );
        let mut bad = v.clone();
        bad["elevation_deg"] = serde_json::json!(140.0);
        assert_eq!(CameraState::from_json(&bad), None);
        bad["elevation_deg"] = serde_json::json!(10.0);
        bad["distance"] = serde_json::json!(-1.0);
        assert_eq!(CameraState::from_json(&bad), None);
    }

    #[test]
    fn animation_goes_the_short_way_and_ends_on_the_target() {
        let a = CameraState::default();
        let mut b = a;
        b.set_angles(315.0, 60.0);
        let mid = a.lerp(&b, 0.5);
        // 45 -> 315 the short way passes 0, not 180
        assert!(near(mid.azimuth_deg, 0.0, 1e-9) || near(mid.azimuth_deg, 360.0, 1e-9));
        let mut ctrl = CameraCtrl::default();
        ctrl.go_to(b, 10.0, 0.2);
        assert!(ctrl.tick(10.1));
        assert_ne!(ctrl.camera, b);
        assert_eq!(ctrl.target(), b);
        assert!(!ctrl.tick(10.3));
        assert_eq!(ctrl.camera, b);
        assert!(ctrl.unsaved);
        ctrl.go_to(a, 11.0, 0.0);
        assert_eq!(ctrl.camera, a);
        assert!(ctrl.anim.is_none());
        ctrl.preset(Preset::Top, Bounds::default_world(), 1.0, 12.0, 0.2);
        ctrl.stop();
        assert!(!ctrl.tick(13.0));
        let anim = CameraAnim {
            from: a,
            to: b,
            start: 0.0,
            duration: 0.0,
        };
        assert_eq!(anim.at(0.0), (b, true));
    }

    #[test]
    fn pivot_and_bounds_helpers() {
        let mut c = CameraState::default();
        c.set_pivot([1.0, 2.0, 3.0]);
        assert_eq!(c.pivot, [1.0, 2.0, 3.0]);
        c.set_pivot([f64::NAN, 0.0, 0.0]);
        assert_eq!(c.pivot, [1.0, 2.0, 3.0]);
        let e = c.eye();
        assert!(near(len(sub(e, c.pivot)), c.distance, 1e-6));
        let b = Bounds::new([2.0, 0.0, 5.0], [0.0, 2.0, 1.0]);
        assert_eq!(b.min, [0.0, 0.0, 1.0]);
        assert_eq!(b.center(), [1.0, 1.0, 3.0]);
        assert!(near(b.diagonal(), 24f64.sqrt(), 1e-12));
        assert!(
            !Bounds {
                min: [f64::NAN; 3],
                max: [0.0; 3]
            }
            .is_finite()
        );
        assert_eq!(Projection::Perspective.label(), "Perspective");
        assert_eq!(Preset::IsoSouthWest.label(), "Isometric SW");
    }
}
