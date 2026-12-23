//! The camera of Camera View: an orbit around a target point on the terrain (or the 3D view's
//! camera), turned into terrane-light's [`Camera`], and the inverse of its rays for drawing
//! points into the picture.
//!
//! Conventions as in terrane-light: x east, y north, z up, metres; compass bearings clockwise
//! from north. The orbit camera stands `distance x terrain width` away from the target, in the
//! compass direction `view_azimuth` from the target and `view_elevation` degrees above it.
//! Orthographic cameras show a picture `distance x terrain width` wide.

use glam::DVec3;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::ops::fmath;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_light::camera_render::{Camera, Projection};

use crate::common::number;

/// Group of the camera params in the inspector.
pub const CAMERA_GROUP: &str = "Camera";

/// Options of "Camera From".
pub const CAMERA_FROM: &[(&str, &str)] = &[("orbit", "Orbit"), ("view", "3D View")];
/// Options of "Projection".
pub const PROJECTIONS: &[(&str, &str)] = &[
    ("perspective", "Perspective"),
    ("orthographic", "Orthographic"),
];

const BY_ORBIT: Cond = Cond::Is {
    param: "camera_from",
    value: CondValue::Enum("orbit"),
};
const PERSPECTIVE: Cond = Cond::Is {
    param: "projection",
    value: CondValue::Enum("perspective"),
};

/// The camera params, in order.
pub const CAMERA_PARAMS: [ParamSpec; 8] = [
    ParamSpec::new(
        "camera_from",
        "Camera From",
        ParamKind::Enum {
            options: CAMERA_FROM,
            default: "orbit",
        },
    )
    .ui(UiHint::Segmented)
    .group(CAMERA_GROUP)
    .help("Orbit places the camera with the settings below. 3D View uses the camera of the 3D view when you render from the app (the command line uses the orbit)."),
    ParamSpec::new(
        "projection",
        "Projection",
        ParamKind::Enum {
            options: PROJECTIONS,
            default: "perspective",
        },
    )
    .ui(UiHint::Segmented)
    .group(CAMERA_GROUP)
    .help("Perspective looks like a photograph. Orthographic has parallel rays: sizes do not shrink with distance."),
    ParamSpec::new("view_azimuth", "View From", ParamKind::Angle { default: 200.0 })
        .visible_when(BY_ORBIT)
        .group(CAMERA_GROUP)
        .help("Compass direction from the target to the camera in degrees: 0 the camera stands north of the target, 180 south."),
    number(
        "view_elevation",
        "View Elevation",
        (1.0, 90.0),
        (10.0, 60.0),
        30.0,
        Unit::Degrees,
    )
    .visible_when(BY_ORBIT)
    .group(CAMERA_GROUP)
    .help("How far above the target the camera stands, in degrees. 90 looks straight down."),
    number(
        "distance",
        "Distance",
        (0.02, 20.0),
        (0.3, 3.0),
        1.2,
        Unit::None,
    )
    .visible_when(BY_ORBIT)
    .group(CAMERA_GROUP)
    .help("Distance from the camera to the target in terrain widths. With Orthographic it is the width of the picture in terrain widths."),
    number("target_x", "Target East", (0.0, 1.0), (0.2, 0.8), 0.5, Unit::Ratio)
        .visible_when(BY_ORBIT)
        .group(CAMERA_GROUP)
        .help("Where the camera looks, from the west edge (0) to the east edge (1) of the terrain."),
    number("target_y", "Target North", (0.0, 1.0), (0.2, 0.8), 0.5, Unit::Ratio)
        .visible_when(BY_ORBIT)
        .group(CAMERA_GROUP)
        .help("Where the camera looks, from the south edge (0) to the north edge (1) of the terrain."),
    number("fov", "Field of View", (5.0, 120.0), (20.0, 70.0), 40.0, Unit::Degrees)
        .visible_when(PERSPECTIVE)
        .group(CAMERA_GROUP)
        .help("Vertical angle the picture covers, in degrees. Small values zoom in."),
];

/// The orbit settings of the camera params.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub view_azimuth_deg: f64,
    pub view_elevation_deg: f64,
    pub distance: f64,
    pub target: [f64; 2],
    pub perspective: bool,
    pub fov_deg: f64,
    pub from_view: bool,
}

impl Orbit {
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        Ok(Orbit {
            view_azimuth_deg: p.angle_deg("view_azimuth")?,
            view_elevation_deg: p.float("view_elevation")?,
            distance: p.float("distance")?,
            target: [p.float("target_x")?, p.float("target_y")?],
            perspective: p.choice("projection")? == "perspective",
            fov_deg: p.float("fov")?,
            from_view: p.choice("camera_from")? == "view",
        })
    }

    /// The projection for a terrain `size_m` wide.
    fn projection(&self, size_m: f64) -> Projection {
        if self.perspective {
            Projection::Perspective {
                fov_y_deg: self.fov_deg,
            }
        } else {
            Projection::Orthographic {
                width_m: self.distance * size_m,
            }
        }
    }

    /// The camera over `height` (its region is the terrain). With `view = Some((eye, target))`
    /// and "3D View" chosen, the 3D view's camera is used.
    pub fn camera(&self, height: &Field, view: Option<([f64; 3], [f64; 3])>) -> Camera {
        let rect = height.region.rect();
        let size_m = (rect.max.x - rect.min.x).max(rect.max.y - rect.min.y);
        let projection = self.projection(size_m);
        if let (true, Some((eye, target))) = (self.from_view, view) {
            return Camera {
                eye: DVec3::from_array(eye),
                target: DVec3::from_array(target),
                projection,
            };
        }
        let tx = rect.min.x + self.target[0] * (rect.max.x - rect.min.x);
        let ty = rect.min.y + self.target[1] * (rect.max.y - rect.min.y);
        let target = DVec3::new(tx, ty, ground_at(height, tx, ty));
        let az = fmath::to_radians64(self.view_azimuth_deg);
        let el = fmath::to_radians64(self.view_elevation_deg);
        let dir = DVec3::new(
            fmath::sin64(az) * fmath::cos64(el),
            fmath::cos64(az) * fmath::cos64(el),
            fmath::sin64(el),
        );
        // An orthographic camera stands far enough out to see the whole terrain block.
        let reach = if self.perspective {
            self.distance * size_m
        } else {
            (self.distance + 2.0) * size_m
        };
        Camera {
            eye: target + dir * reach,
            target,
            projection,
        }
    }
}

/// The terrain height at world point `(x, y)` (the nearest pixel, clamped to the field).
pub fn ground_at(height: &Field, x: f64, y: f64) -> f64 {
    let r = height.region;
    let rect = r.rect();
    let ix = ((x - rect.min.x) / r.px).floor() as i64;
    let iy = ((y - rect.min.y) / r.px).floor() as i64;
    let h = height.get_clamped(ix, iy, 0) as f64;
    if h.is_finite() { h } else { 0.0 }
}

/// The inverse of [`Camera::ray`]: where a world point lands in a `width x height` picture.
#[derive(Clone, Copy, Debug)]
pub struct Projector {
    eye: DVec3,
    forward: DVec3,
    right: DVec3,
    up: DVec3,
    projection: Projection,
    width: f64,
    height: f64,
}

/// A world point in the picture: pixel position (x right, y down) and the distance along the
/// view ray (the depth pass's measure), metres; plus metres per pixel at that distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnScreen {
    pub x: f64,
    pub y: f64,
    pub depth: f64,
    pub px_m: f64,
}

impl Projector {
    pub fn new(c: &Camera, width: u32, height: u32) -> Projector {
        // The same basis as terrane-light's camera (a camera looking straight down has north up).
        let forward = (c.target - c.eye).normalize();
        let side = forward.cross(DVec3::Z);
        let right = if side.length() > 1e-9 {
            side.normalize()
        } else {
            DVec3::X
        };
        Projector {
            eye: c.eye,
            forward,
            right,
            up: right.cross(forward),
            projection: c.projection,
            width: width as f64,
            height: height as f64,
        }
    }

    /// Where `p` lands, or `None` behind a perspective camera.
    pub fn project(&self, p: DVec3) -> Option<OnScreen> {
        let d = p - self.eye;
        let (z, rx, ry) = (d.dot(self.forward), d.dot(self.right), d.dot(self.up));
        let aspect = self.width / self.height;
        let (nx, ny, depth, half_h_m) = match self.projection {
            Projection::Orthographic { width_m } => {
                let half_w = 0.5 * width_m;
                (rx / half_w, ry / (half_w / aspect), z, half_w / aspect)
            }
            Projection::Perspective { fov_y_deg } => {
                if z <= 1e-9 {
                    return None;
                }
                let t = fmath::tan64(fmath::to_radians64(0.5 * fov_y_deg));
                (rx / (z * t * aspect), ry / (z * t), d.length(), z * t)
            }
        };
        Some(OnScreen {
            x: 0.5 * (nx + 1.0) * self.width,
            y: 0.5 * (1.0 - ny) * self.height,
            depth,
            px_m: 2.0 * half_h_m / self.height,
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    fn params() -> Params {
        let specs: &'static [ParamSpec] = &CAMERA_PARAMS;
        Params::normalize(specs, &Params::new()).unwrap()
    }

    fn terrain() -> Field {
        Field::filled(
            FieldKind::Height,
            Region::on_grid(10.0, 0, 0, 100, 100),
            50.0,
        )
    }

    #[test]
    fn orbit_places_the_camera() {
        let p = params()
            .with("view_azimuth", ParamValue::Angle(180.0))
            .with("view_elevation", ParamValue::Float(45.0));
        let o = Orbit::read(&p).unwrap();
        let c = o.camera(&terrain(), None);
        assert!((c.target - DVec3::new(500.0, 500.0, 50.0)).length() < 1e-9);
        // South of the target, 45 degrees up, 1.2 terrain widths away.
        let d = c.eye - c.target;
        assert!(d.x.abs() < 1e-6 && d.y < 0.0, "{d}");
        assert!((d.length() - 1200.0).abs() < 1e-6);
        assert!((d.z + d.y).abs() < 1e-6);
        c.validate().unwrap();
        let ortho = Orbit::read(&p.with("projection", ParamValue::Enum("orthographic".into())))
            .unwrap()
            .camera(&terrain(), None);
        assert_eq!(
            ortho.projection,
            Projection::Orthographic { width_m: 1200.0 }
        );
    }

    #[test]
    fn view_camera_is_used_when_chosen() {
        let view = Some(([1.0, 2.0, 300.0], [10.0, 20.0, 0.0]));
        let o = Orbit::read(&params()).unwrap();
        assert_ne!(o.camera(&terrain(), view).eye, DVec3::new(1.0, 2.0, 300.0));
        let o =
            Orbit::read(&params().with("camera_from", ParamValue::Enum("view".into()))).unwrap();
        let c = o.camera(&terrain(), view);
        assert_eq!(c.eye, DVec3::new(1.0, 2.0, 300.0));
        // Without a 3D view (command line) the orbit is used.
        assert_ne!(o.camera(&terrain(), None).eye, c.eye);
    }

    #[test]
    fn projection_inverts_the_rays() {
        for p in [
            params(),
            params().with("projection", ParamValue::Enum("orthographic".into())),
        ] {
            let c = Orbit::read(&p).unwrap().camera(&terrain(), None);
            let (w, h) = (64, 48);
            let pr = Projector::new(&c, w, h);
            for (sx, sy) in [(10.5, 7.25), (32.0, 24.0), (60.0, 2.0)] {
                let (o, d) = c.ray(sx, sy, w, h);
                let point = o + d * 777.0;
                let s = pr.project(point).unwrap();
                assert!((s.x - sx).abs() < 1e-6 && (s.y - sy).abs() < 1e-6, "{s:?}");
                let want = (point - c.eye).length();
                if matches!(c.projection, Projection::Perspective { .. }) {
                    assert!((s.depth - want).abs() < 1e-6);
                }
                assert!(s.px_m > 0.0);
            }
            assert!(
                pr.project(c.eye - (c.target - c.eye)).is_none()
                    || matches!(c.projection, Projection::Orthographic { .. })
            );
        }
    }

    #[test]
    fn ground_is_clamped_and_finite() {
        let mut f = terrain();
        f.set(0, 0, 0, f32::NAN);
        assert_eq!(ground_at(&f, -100.0, -100.0), 0.0);
        assert_eq!(ground_at(&f, 5000.0, 5000.0), 50.0);
    }
}
