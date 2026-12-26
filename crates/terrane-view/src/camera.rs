//! Camera maths, the projected-pixel-size LOD metric and picking rays (plan 2.7).
//!
//! Owner: V1. Camera control, presets and the compass are A7's (`terrane-panel-viewport`).
//!
//! Conventions (the same as terrane-light): x east, y north, z up, metres.
//!
//! - **Azimuth** is the compass heading of the view direction: 0 looks north, 90 looks east. The
//!   default Isometric view looks north-east (45 degrees), so the camera sits south-west of the
//!   pivot and north stays towards the top of the screen.
//! - **Elevation** is the angle of the view direction below the horizontal: 0 looks at the
//!   horizon, 90 looks straight down. Isometric is `atan(1 / sqrt 2)` = 35.264 degrees.
//! - The eye sits at `pivot - forward * distance`. In orthographic projection the eye is
//!   virtual: it places the clip planes and the origin of picking rays (all rays parallel to
//!   `forward`), while `ortho_height` (metres visible from the bottom to the top of the image)
//!   sets the zoom.
//! - Screen pixels: x to the right, y down, pixel `(i, j)` spans `[i, i + 1) x [j, j + 1)`; its
//!   centre is `(i + 0.5, j + 0.5)`.
//! - Depth is 0 at the near plane and 1 at the far plane (wgpu convention).
//!
//! **LOD metric.** [`ViewParams::pixel_size_at_depth`] is the world size of one screen pixel at a
//! view depth: `depth * 2 tan(fov / 2) / height` in perspective, `ortho_height / height` in
//! orthographic projection (the same everywhere, so CDLOD selects levels by projected pixel size
//! and not by distance). CDLOD ([`crate::cdlod`]) and the terrain shader use exactly this metric.

use glam::{DMat4, DVec2, DVec3, DVec4};
use terrane_light::pick::{PickHit, Picker};

/// Elevation of the Isometric view in degrees: `atan(1 / sqrt(2))`.
pub const ISO_ELEVATION_DEG: f64 = 35.264_389_682_754_654;
/// Azimuth of the default Isometric view in degrees.
pub const ISO_AZIMUTH_DEG: f64 = 45.0;
/// Smallest and largest perspective field of view (vertical, degrees).
pub const FOV_RANGE_DEG: (f64, f64) = (20.0, 90.0);
/// Default perspective field of view (vertical, degrees).
pub const DEFAULT_FOV_DEG: f64 = 45.0;

/// The projection of a camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Projection {
    /// Parallel projection; the default (Isometric view).
    #[default]
    Orthographic,
    /// Perspective projection with a vertical field of view.
    Perspective,
}

/// An axis-aligned box in world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: DVec3,
    pub max: DVec3,
}

impl Aabb {
    /// The box spanned by two corners (any order).
    pub fn new(a: DVec3, b: DVec3) -> Self {
        Aabb {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// The eight corners.
    pub fn corners(&self) -> [DVec3; 8] {
        let (a, b) = (self.min, self.max);
        [
            DVec3::new(a.x, a.y, a.z),
            DVec3::new(b.x, a.y, a.z),
            DVec3::new(a.x, b.y, a.z),
            DVec3::new(b.x, b.y, a.z),
            DVec3::new(a.x, a.y, b.z),
            DVec3::new(b.x, a.y, b.z),
            DVec3::new(a.x, b.y, b.z),
            DVec3::new(b.x, b.y, b.z),
        ]
    }

    /// The centre.
    pub fn center(&self) -> DVec3 {
        (self.min + self.max) * 0.5
    }

    /// Length of the diagonal.
    pub fn diagonal(&self) -> f64 {
        (self.max - self.min).length()
    }
}

/// An orbit camera around a pivot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// The point the camera orbits around and looks at (world metres).
    pub pivot: DVec3,
    /// Compass heading of the view direction in degrees (0 north, 90 east), any value (wrapped).
    pub azimuth_deg: f64,
    /// Angle of the view below the horizontal in degrees, clamped to 0 ... 90.
    pub elevation_deg: f64,
    /// Distance from the pivot to the eye (metres; virtual eye in orthographic projection).
    pub distance: f64,
    pub projection: Projection,
    /// Vertical field of view in degrees (perspective; clamped to [`FOV_RANGE_DEG`]).
    pub fov_y_deg: f64,
    /// Metres visible from the bottom to the top of the image (orthographic).
    pub ortho_height: f64,
}

/// Aspect ratio (width / height) of the default camera.
const DEFAULT_ASPECT: f64 = 16.0 / 10.0;
/// Size of the framed box relative to the view: a 5 % border around it.
const FRAME_MARGIN: f64 = 1.05;
/// Orthographic depth range: this fraction of the depth span (plus 1 m) is added before the
/// near and after the far plane, so the box never touches a clip plane.
const DEPTH_SLACK: f64 = 0.01;
/// Perspective far plane: 1 % beyond the farthest corner (plus 1 m).
const FAR_SLACK: f64 = 1.01;
/// Perspective near plane: 1 % in front of the nearest corner.
const NEAR_SLACK: f64 = 0.99;
/// Smallest near / far ratio: keeps the depth precision usable (1 : 100,000).
const MIN_NEAR_FAR_RATIO: f64 = 1e-5;
/// Smallest near plane distance in metres.
const MIN_NEAR_M: f64 = 0.01;

impl Default for Camera {
    /// The Isometric view of the default world (16,384 m square, heights 0 to 4,096 m).
    fn default() -> Self {
        Camera::isometric(
            Aabb::new(DVec3::ZERO, DVec3::new(16_384.0, 16_384.0, 4_096.0)),
            DEFAULT_ASPECT,
        )
    }
}

impl Camera {
    /// The Isometric view (orthographic, azimuth 45, elevation 35.264) framing `bounds` for an
    /// image of the given aspect ratio (width / height).
    pub fn isometric(bounds: Aabb, aspect: f64) -> Self {
        let mut c = Camera {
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

    /// Moves the pivot to the centre of `bounds` and sets the distance (perspective) and the
    /// ortho height so the whole box is in view with a 5 % margin. Keeps the angles and the
    /// projection.
    pub fn frame(&mut self, bounds: Aabb, aspect: f64) {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        self.pivot = bounds.center();
        let (right, up, _) = self.basis();
        let (mut hx, mut hy) = (0.0f64, 0.0f64);
        for c in bounds.corners() {
            let d = c - self.pivot;
            hx = hx.max(d.dot(right).abs());
            hy = hy.max(d.dot(up).abs());
        }
        self.ortho_height = 2.0 * hy.max(hx / aspect).max(1e-3) * FRAME_MARGIN;
        let radius = (bounds.diagonal() * 0.5).max(1e-3);
        // The bounding sphere fits the narrower of the two fields of view.
        let t = (self.fov_y_rad() * 0.5).tan();
        let half = t.min(t * aspect).atan();
        let persp = radius / half.sin().max(1e-6) * FRAME_MARGIN;
        // In orthographic projection the eye only has to clear the box.
        self.distance = match self.projection {
            Projection::Perspective => persp,
            Projection::Orthographic => persp.max(radius * 2.0),
        };
    }

    /// Vertical field of view in radians (clamped to [`FOV_RANGE_DEG`]).
    pub fn fov_y_rad(&self) -> f64 {
        self.fov_y_deg
            .clamp(FOV_RANGE_DEG.0, FOV_RANGE_DEG.1)
            .to_radians()
    }

    /// Unit view direction.
    pub fn forward(&self) -> DVec3 {
        let az = self.azimuth_deg.to_radians();
        let el = self.elevation_deg.clamp(0.0, 90.0).to_radians();
        DVec3::new(az.sin() * el.cos(), az.cos() * el.cos(), -el.sin())
    }

    /// `(right, up, forward)`: an orthonormal right-handed screen basis. `right` is horizontal
    /// (to the right of the heading) for every elevation, so the straight-down view keeps the
    /// heading towards the top of the screen.
    pub fn basis(&self) -> (DVec3, DVec3, DVec3) {
        let az = self.azimuth_deg.to_radians();
        let f = self.forward();
        let right = DVec3::new(az.cos(), -az.sin(), 0.0);
        let up = right.cross(f);
        (right, up, f)
    }

    /// The eye position (virtual in orthographic projection).
    pub fn eye(&self) -> DVec3 {
        self.pivot - self.forward() * self.distance.max(1e-6)
    }

    /// The derived view of this camera for an image of `size` pixels whose scene lies in
    /// `bounds` (used for the clip planes).
    pub fn view_params(&self, size: [u32; 2], bounds: Aabb) -> ViewParams {
        ViewParams::new(self, size, bounds)
    }
}

/// Right-handed view matrix looking along `f` (unit) with up `u` (unit, orthogonal to `f`).
fn look_to_rh(eye: DVec3, f: DVec3, u: DVec3) -> DMat4 {
    let s = f.cross(u);
    DMat4::from_cols(
        DVec4::new(s.x, u.x, -f.x, 0.0),
        DVec4::new(s.y, u.y, -f.y, 0.0),
        DVec4::new(s.z, u.z, -f.z, 0.0),
        DVec4::new(-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    )
}

/// Right-handed perspective projection, depth 0 at `near` and 1 at `far`.
fn perspective_rh(fov_y: f64, aspect: f64, near: f64, far: f64) -> DMat4 {
    let h = 1.0 / (0.5 * fov_y).tan();
    let r = far / (near - far);
    DMat4::from_cols(
        DVec4::new(h / aspect, 0.0, 0.0, 0.0),
        DVec4::new(0.0, h, 0.0, 0.0),
        DVec4::new(0.0, 0.0, r, -1.0),
        DVec4::new(0.0, 0.0, r * near, 0.0),
    )
}

/// Right-handed orthographic projection, depth 0 at `near` and 1 at `far`.
fn orthographic_rh(l: f64, r: f64, b: f64, t: f64, near: f64, far: f64) -> DMat4 {
    let w = 1.0 / (r - l);
    let h = 1.0 / (t - b);
    let d = 1.0 / (near - far);
    DMat4::from_cols(
        DVec4::new(2.0 * w, 0.0, 0.0, 0.0),
        DVec4::new(0.0, 2.0 * h, 0.0, 0.0),
        DVec4::new(0.0, 0.0, d, 0.0),
        DVec4::new(-(l + r) * w, -(t + b) * h, d * near, 1.0),
    )
}

/// A matrix as f32 columns (for uniforms).
pub fn to_f32_cols(m: &DMat4) -> [[f32; 4]; 4] {
    m.to_cols_array_2d().map(|c| c.map(|v| v as f32))
}

/// A ray in world metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: DVec3,
    /// Unit direction.
    pub dir: DVec3,
}

impl Ray {
    /// The point at parameter `t`.
    pub fn at(&self, t: f64) -> DVec3 {
        self.origin + self.dir * t
    }
}

/// A camera fixed to an image size and clip planes: matrices, rays and the LOD metric.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewParams {
    pub camera: Camera,
    /// Image size in pixels (each at least 1).
    pub size: [u32; 2],
    pub eye: DVec3,
    pub right: DVec3,
    pub up: DVec3,
    pub forward: DVec3,
    /// Near and far plane as view depths (along `forward` from the eye).
    pub near: f64,
    pub far: f64,
}

impl ViewParams {
    /// Derives the view; the clip planes enclose `bounds` (near is at least 1/100,000 of far in
    /// perspective).
    pub fn new(camera: &Camera, size: [u32; 2], bounds: Aabb) -> Self {
        let (right, up, forward) = camera.basis();
        let eye = camera.eye();
        let (mut dmin, mut dmax) = (f64::INFINITY, f64::NEG_INFINITY);
        for c in bounds.corners() {
            let d = (c - eye).dot(forward);
            dmin = dmin.min(d);
            dmax = dmax.max(d);
        }
        ViewParams::from_basis(camera, size, eye, [right, up, forward], (dmin, dmax))
    }

    /// Derives a view from an explicit eye and basis `[right, up, forward]` (orthonormal,
    /// right-handed: `right x up = -forward`); the clip planes enclose the view depths
    /// `depth = (nearest, farthest)` of the scene with the slack rules of [`ViewParams::new`].
    /// `camera` gives the projection, field of view and ortho height (the Globe view uses this;
    /// its pivot and angles are not read).
    pub fn from_basis(
        camera: &Camera,
        size: [u32; 2],
        eye: DVec3,
        basis: [DVec3; 3],
        depth: (f64, f64),
    ) -> Self {
        let size = [size[0].max(1), size[1].max(1)];
        let [right, up, forward] = basis;
        let (mut dmin, mut dmax) = depth;
        if !(dmin.is_finite() && dmax.is_finite()) {
            dmin = 0.0;
            dmax = 1.0;
        }
        let span = (dmax - dmin).max(1.0);
        let (near, far) = match camera.projection {
            Projection::Orthographic => (
                dmin - DEPTH_SLACK * span - 1.0,
                dmax + DEPTH_SLACK * span + 1.0,
            ),
            Projection::Perspective => {
                let far = (dmax * FAR_SLACK + 1.0).max(1.0);
                let near = (dmin * NEAR_SLACK)
                    .max(far * MIN_NEAR_FAR_RATIO)
                    .max(MIN_NEAR_M);
                (near, far.max(near * 2.0))
            }
        };
        ViewParams {
            camera: *camera,
            size,
            eye,
            right,
            up,
            forward,
            near,
            far,
        }
    }

    /// Width / height.
    pub fn aspect(&self) -> f64 {
        self.size[0] as f64 / self.size[1] as f64
    }

    /// World-to-view matrix (right-handed, looking down -z).
    pub fn view_matrix(&self) -> DMat4 {
        look_to_rh(self.eye, self.forward, self.up)
    }

    /// View-to-clip matrix (depth 0 at near, 1 at far).
    pub fn proj_matrix(&self) -> DMat4 {
        match self.camera.projection {
            Projection::Perspective => {
                perspective_rh(self.camera.fov_y_rad(), self.aspect(), self.near, self.far)
            }
            Projection::Orthographic => {
                let hh = self.camera.ortho_height.max(1e-9) * 0.5;
                let hw = hh * self.aspect();
                orthographic_rh(-hw, hw, -hh, hh, self.near, self.far)
            }
        }
    }

    /// World-to-clip matrix.
    pub fn view_proj(&self) -> DMat4 {
        self.proj_matrix() * self.view_matrix()
    }

    /// World-to-clip matrix for positions given relative to `origin` (the renderer draws in
    /// coordinates relative to the terrain origin to keep f32 precision).
    pub fn view_proj_relative(&self, origin: DVec3) -> DMat4 {
        self.view_proj() * DMat4::from_translation(origin)
    }

    /// View depth of a world point (distance along `forward` from the eye plane).
    pub fn depth_of(&self, p: DVec3) -> f64 {
        (p - self.eye).dot(self.forward)
    }

    /// `(a, b)` with `pixel size = max(depth, near) * a + b` (see the module doc).
    pub fn pixel_size_coeffs(&self) -> (f64, f64) {
        let h = self.size[1] as f64;
        match self.camera.projection {
            Projection::Perspective => (2.0 * (self.camera.fov_y_rad() * 0.5).tan() / h, 0.0),
            Projection::Orthographic => (0.0, self.camera.ortho_height / h),
        }
    }

    /// World size of one screen pixel at view depth `depth` (metres).
    pub fn pixel_size_at_depth(&self, depth: f64) -> f64 {
        let (a, b) = self.pixel_size_coeffs();
        depth.max(self.near.max(1e-6)) * a + b
    }

    /// World size of one screen pixel at a world point.
    pub fn pixel_size_at(&self, p: DVec3) -> f64 {
        self.pixel_size_at_depth(self.depth_of(p))
    }

    /// Normalised device coordinates (x right, y up, -1 ... 1) of a screen position in pixels.
    pub fn ndc_of_pixel(&self, px: DVec2) -> DVec2 {
        DVec2::new(
            2.0 * px.x / self.size[0] as f64 - 1.0,
            1.0 - 2.0 * px.y / self.size[1] as f64,
        )
    }

    /// The picking ray through a screen position in pixels (`(i + 0.5, j + 0.5)` is the centre
    /// of pixel `(i, j)`). Perspective: from the eye. Orthographic: parallel rays (direction
    /// `forward`) starting on the near plane.
    pub fn ray(&self, px: DVec2) -> Ray {
        let n = self.ndc_of_pixel(px);
        match self.camera.projection {
            Projection::Perspective => {
                let t = (self.camera.fov_y_rad() * 0.5).tan();
                let d = self.forward + self.right * (n.x * t * self.aspect()) + self.up * (n.y * t);
                Ray {
                    origin: self.eye,
                    dir: d.normalize(),
                }
            }
            Projection::Orthographic => {
                let hh = self.camera.ortho_height * 0.5;
                let o = self.eye
                    + self.right * (n.x * hh * self.aspect())
                    + self.up * (n.y * hh)
                    + self.forward * self.near;
                Ray {
                    origin: o,
                    dir: self.forward,
                }
            }
        }
    }

    /// Screen position in pixels of a world point, `None` behind the eye (perspective) or for a
    /// non-finite result.
    pub fn project(&self, p: DVec3) -> Option<DVec2> {
        let c = self.view_proj() * DVec4::new(p.x, p.y, p.z, 1.0);
        if c.w <= 1e-12 || !c.is_finite() {
            return None;
        }
        let n = DVec2::new(c.x / c.w, c.y / c.w);
        Some(DVec2::new(
            (n.x + 1.0) * 0.5 * self.size[0] as f64,
            (1.0 - n.y) * 0.5 * self.size[1] as f64,
        ))
    }

    /// Picks the terrain under a screen position with a CPU ray against the height field (the
    /// same bilinear surface the viewport draws). Orthographic projection uses parallel rays.
    pub fn pick(&self, picker: &Picker, px: DVec2) -> Option<PickHit> {
        let r = self.ray(px);
        picker.pick(r.origin, r.dir)
    }

    /// The six clip planes as `(normal, d)` with `normal . p + d >= 0` inside (world space).
    pub fn frustum_planes(&self) -> [DVec4; 6] {
        let m = self.view_proj();
        let r0 = m.row(0);
        let r1 = m.row(1);
        let r2 = m.row(2);
        let r3 = m.row(3);
        let mut p = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2];
        for q in &mut p {
            let l = q.truncate().length();
            if l > 0.0 {
                *q /= l;
            }
        }
        p
    }

    /// True if `b` is entirely outside one of the clip planes.
    pub fn culls(&self, b: &Aabb) -> bool {
        self.frustum_planes().iter().any(|pl| {
            let n = pl.truncate();
            // The corner farthest along the plane normal.
            let c = DVec3::new(
                if n.x >= 0.0 { b.max.x } else { b.min.x },
                if n.y >= 0.0 { b.max.y } else { b.min.y },
                if n.z >= 0.0 { b.max.z } else { b.min.z },
            );
            n.dot(c) + pl.w < 0.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Aabb {
        Aabb::new(DVec3::ZERO, DVec3::new(1000.0, 1000.0, 200.0))
    }

    #[test]
    fn default_is_isometric_orthographic() {
        let c = Camera::default();
        assert_eq!(c.projection, Projection::Orthographic);
        assert_eq!(c.azimuth_deg, 45.0);
        assert!((c.elevation_deg - 35.264).abs() < 1e-3);
        let f = c.forward();
        // Isometric: the view direction makes equal angles with the three axes.
        assert!((f.x.abs() - f.y.abs()).abs() < 1e-12);
        assert!((f.x.abs() - f.z.abs()).abs() < 1e-9, "{f:?}");
        assert!(f.x > 0.0 && f.y > 0.0 && f.z < 0.0);
    }

    #[test]
    fn basis_is_orthonormal_for_all_angles() {
        for az in [0.0, 45.0, 90.0, 200.0, 359.0] {
            for el in [0.0, 10.0, 35.264, 89.0, 90.0] {
                let c = Camera {
                    azimuth_deg: az,
                    elevation_deg: el,
                    ..Camera::default()
                };
                let (r, u, f) = c.basis();
                for v in [r, u, f] {
                    assert!((v.length() - 1.0).abs() < 1e-12);
                }
                assert!(r.dot(u).abs() < 1e-12 && r.dot(f).abs() < 1e-12 && u.dot(f).abs() < 1e-12);
                assert!(u.z >= -1e-12, "up points up or sideways");
                // Right-handed: right x up = -forward (view looks down -z).
                assert!((r.cross(u) + f).length() < 1e-12);
            }
        }
    }

    #[test]
    fn top_view_keeps_north_up() {
        let c = Camera {
            azimuth_deg: 0.0,
            elevation_deg: 90.0,
            ..Camera::default()
        };
        let (_, up, f) = c.basis();
        assert!((f - DVec3::new(0.0, 0.0, -1.0)).length() < 1e-12);
        assert!((up - DVec3::Y).length() < 1e-12);
    }

    #[test]
    fn framing_keeps_the_box_in_view() {
        for proj in [Projection::Orthographic, Projection::Perspective] {
            let mut c = Camera::isometric(bounds(), 1.6);
            c.projection = proj;
            c.frame(bounds(), 1.6);
            let v = c.view_params([320, 200], bounds());
            for p in bounds().corners() {
                let s = v.project(p).expect("in front");
                assert!(
                    s.x >= 0.0 && s.x <= 320.0 && s.y >= 0.0 && s.y <= 200.0,
                    "{proj:?} {s:?}"
                );
                let d = v.depth_of(p);
                assert!(d > v.near && d < v.far);
            }
            assert!(!v.culls(&bounds()));
        }
    }

    #[test]
    fn rays_hit_projected_points_in_both_projections() {
        for proj in [Projection::Orthographic, Projection::Perspective] {
            let mut c = Camera::isometric(bounds(), 1.6);
            c.projection = proj;
            c.azimuth_deg = 120.0;
            c.elevation_deg = 50.0;
            c.frame(bounds(), 1.6);
            let v = c.view_params([320, 200], bounds());
            for p in [
                DVec3::new(100.0, 200.0, 30.0),
                DVec3::new(900.0, 50.0, 150.0),
                DVec3::new(500.0, 500.0, 0.0),
            ] {
                let s = v.project(p).expect("visible");
                let r = v.ray(s);
                // Distance of p from the ray.
                let t = (p - r.origin).dot(r.dir);
                assert!(t > 0.0);
                assert!((r.at(t) - p).length() < 1e-6, "{proj:?}");
            }
        }
    }

    #[test]
    fn orthographic_rays_are_parallel_and_perspective_rays_share_the_eye() {
        let mut c = Camera::isometric(bounds(), 1.0);
        let v = c.view_params([100, 100], bounds());
        let a = v.ray(DVec2::new(0.5, 0.5));
        let b = v.ray(DVec2::new(99.5, 70.5));
        assert_eq!(a.dir, b.dir);
        assert_ne!(a.origin, b.origin);
        c.projection = Projection::Perspective;
        let v = c.view_params([100, 100], bounds());
        let a = v.ray(DVec2::new(0.5, 0.5));
        let b = v.ray(DVec2::new(99.5, 70.5));
        assert_eq!(a.origin, b.origin);
        assert!(a.dir.dot(b.dir) < 1.0 - 1e-6);
    }

    #[test]
    fn pixel_size_metric() {
        let mut c = Camera::isometric(bounds(), 1.0);
        c.ortho_height = 500.0;
        let v = c.view_params([200, 250], bounds());
        assert_eq!(v.pixel_size_at_depth(10.0), 2.0);
        assert_eq!(v.pixel_size_at_depth(10_000.0), 2.0);
        c.projection = Projection::Perspective;
        c.fov_y_deg = 90.0;
        let v = c.view_params([200, 250], bounds());
        let d = v.near * 2.0 + 1000.0;
        assert!((v.pixel_size_at_depth(d) - 2.0 * d / 250.0).abs() < 1e-9);
        // Depths before the near plane use the near plane.
        assert_eq!(v.pixel_size_at_depth(0.0), v.pixel_size_at_depth(v.near));
        assert!(v.pixel_size_at_depth(2.0 * d) > v.pixel_size_at_depth(d));
    }

    #[test]
    fn culling_rejects_boxes_behind_and_beside() {
        let mut c = Camera::isometric(bounds(), 1.0);
        c.projection = Projection::Perspective;
        c.frame(bounds(), 1.0);
        let v = c.view_params([100, 100], bounds());
        let behind = Aabb::new(
            v.eye - v.forward * 500.0 - DVec3::splat(1.0),
            v.eye - v.forward * 500.0 + DVec3::splat(1.0),
        );
        assert!(v.culls(&behind));
        let beside = Aabb::new(
            v.eye + v.forward * 100.0 + v.right * 10_000.0,
            v.eye + v.forward * 101.0 + v.right * 10_001.0,
        );
        assert!(v.culls(&beside));
        assert!(!v.culls(&Aabb::new(c.pivot, c.pivot + DVec3::ONE)));
    }

    #[test]
    fn relative_matrix_matches_absolute() {
        let c = Camera::isometric(bounds(), 1.0);
        let v = c.view_params([64, 64], bounds());
        let o = DVec3::new(100.0, 50.0, 0.0);
        let p = DVec3::new(300.0, 400.0, 20.0);
        let a = v.view_proj() * p.extend(1.0);
        let b = v.view_proj_relative(o) * (p - o).extend(1.0);
        assert!((a - b).length() < 1e-9);
    }

    #[test]
    fn aabb_helpers() {
        let b = Aabb::new(DVec3::new(2.0, 0.0, 1.0), DVec3::new(0.0, 4.0, -1.0));
        assert_eq!(b.min, DVec3::new(0.0, 0.0, -1.0));
        assert_eq!(b.center(), DVec3::new(1.0, 2.0, 0.0));
        assert!((b.diagonal() - (4.0f64 + 16.0 + 4.0).sqrt()).abs() < 1e-12);
        assert_eq!(b.corners().len(), 8);
    }
}
