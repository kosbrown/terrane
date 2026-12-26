//! The Globe view: the terrain wrapped onto the outside of a sphere (`docs/dev/globe/design.md`).
//!
//! **Mapping.** The terrain rectangle is an equirectangular planet map, the convention of
//! `form3d.sphere_noise`: local `x` in `[0, W]` runs over longitude -180 ... +180 degrees, local
//! `y` in `[0, H]` over latitude -90 ... +90 degrees, and the sphere radius is `R = W / 2 pi` (the
//! equator is as long as the map). A height `h` sits at `(R + h k) u(lon, lat)`, where `k` is the
//! globe relief ([`resolve_relief`]): heights are small next to `R` for a real planet, so the
//! globe has its own relief factor. The east edge is the west edge (`x / W` is wrapped), and the
//! two map rows `y = 0` and `y = H` are the poles, written as exact points.
//!
//! This module is the CPU side of `shaders/globe.wgsl`: the same mapping for node bounds,
//! horizon culling, picking and tests; the pole heights; and the [`GlobeCamera`], which orbits
//! the globe centre and always looks at it, north up.

use glam::{DVec2, DVec3};

use crate::camera::{Aabb, Camera, Projection, ViewParams};
use crate::pages::{GUTTER, PageId, TerrainLayout};

/// Auto relief: the shown height range takes this fraction of the radius, whatever the planet
/// size (an Earth-size map needs a large factor, a small test world a small one).
pub const AUTO_RELIEF_FRACTION: f64 = 0.03;
/// Smallest and largest manual relief factor (the "Relief" slider, logarithmic).
pub const RELIEF_RANGE: (f64, f64) = (0.01, 1000.0);
/// The lowest surface stays at or above this fraction of the radius: a deep trench never turns
/// the sphere inside out.
pub const MIN_SURFACE_FRACTION: f64 = 0.5;
/// A map is a planet map when its width is twice its height within this relative tolerance.
pub const PLANET_ASPECT_TOLERANCE: f64 = 0.01;
/// The east slope is divided by `cos(latitude)`, clamped to this value (about 0.6 degrees from
/// the pole): only a guard against a division by zero, since the slope of a smooth planet map
/// goes to zero at the pole as fast as the cosine.
pub const COS_LAT_MIN: f64 = 0.01;

/// The equirectangular map of a terrain onto a sphere, in local map metres (relative to the
/// terrain origin).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobeMap {
    /// Width of the map (metres): longitude -180 ... +180.
    pub width_m: f64,
    /// Height of the map (metres): latitude -90 ... +90.
    pub height_m: f64,
    /// Relief factor `k`: a height `h` sits at radius `R + h k`.
    pub relief: f64,
    /// Sea level (metres, the shown heights): the sea shell has radius `R + sea_m k`.
    pub sea_m: f64,
}

impl GlobeMap {
    /// The map of the terrain of `layout` with relief `relief` and sea level `sea_m`.
    pub fn of_layout(layout: &TerrainLayout, relief: f64, sea_m: f64) -> GlobeMap {
        GlobeMap {
            width_m: f64::from(layout.w) * layout.px,
            height_m: f64::from(layout.h) * layout.px,
            relief,
            sea_m,
        }
    }

    /// Sphere radius `R = W / 2 pi` (the radius of `form3d.sphere_noise`).
    pub fn radius(&self) -> f64 {
        self.width_m / std::f64::consts::TAU
    }

    /// Radius of a surface at height `h`.
    pub fn radius_at(&self, h: f64) -> f64 {
        self.radius() + h * self.relief
    }

    /// Radius of the sea shell.
    pub fn sea_radius(&self) -> f64 {
        self.radius_at(self.sea_m)
    }

    /// The map fractions `(t, s)`: `t = x / W` wrapped into `[0, 1)` (so `x = W` gives 0
    /// exactly), `s = y / H` clamped to `[0, 1]`.
    pub fn fractions(&self, xy: DVec2) -> (f64, f64) {
        let t = xy.x / self.width_m.max(1e-12);
        let t = t - t.floor();
        let s = (xy.y / self.height_m.max(1e-12)).clamp(0.0, 1.0);
        (t, s)
    }

    /// Longitude and latitude in radians of a map point.
    pub fn lon_lat(&self, xy: DVec2) -> (f64, f64) {
        let (t, s) = self.fractions(xy);
        (
            std::f64::consts::TAU * t - std::f64::consts::PI,
            std::f64::consts::PI * s - std::f64::consts::FRAC_PI_2,
        )
    }

    /// The unit vector of a map point; exactly `(0, 0, -1)` on the south row and `(0, 0, 1)` on
    /// the north row.
    pub fn unit(&self, xy: DVec2) -> DVec3 {
        let (_, s) = self.fractions(xy);
        if s <= 0.0 {
            return DVec3::NEG_Z;
        }
        if s >= 1.0 {
            return DVec3::Z;
        }
        let (lon, lat) = self.lon_lat(xy);
        unit_of(lon, lat)
    }

    /// The outward frame `[east, north, up]` at a map point (right-handed: east x north = up).
    /// At the poles east is taken from the longitude as written, so the frame never degenerates.
    pub fn frame(&self, xy: DVec2) -> [DVec3; 3] {
        let (lon, lat) = self.lon_lat(xy);
        frame_of(lon, lat)
    }

    /// The globe position of height `h` at a map point (relative to the globe centre).
    pub fn point(&self, xy: DVec2, h: f64) -> DVec3 {
        self.unit(xy) * self.radius_at(h)
    }

    /// The map point of a direction from the globe centre (the inverse of [`GlobeMap::unit`]).
    pub fn map_of(&self, p: DVec3) -> DVec2 {
        let d = p.normalize_or(DVec3::Z);
        let lon = d.y.atan2(d.x);
        let lat = d.z.clamp(-1.0, 1.0).asin();
        let t = (lon + std::f64::consts::PI) / std::f64::consts::TAU;
        let s = (lat + std::f64::consts::FRAC_PI_2) / std::f64::consts::PI;
        DVec2::new(t.clamp(0.0, 1.0) * self.width_m, s * self.height_m)
    }

    /// True for a 2:1 map (within [`PLANET_ASPECT_TOLERANCE`]); other maps wrap stretched in
    /// latitude and the view shows a hint.
    pub fn is_planet_map(&self) -> bool {
        let aspect = self.width_m / self.height_m.max(1e-12);
        (aspect - 2.0).abs() <= PLANET_ASPECT_TOLERANCE * 2.0
    }

    /// The local surface normal (world frame) of a map slope `(dh/dx, dh/dy)` (map metres per
    /// map metre, before relief) at a map point: one map metre east is `cos(lat)` metres on the
    /// sphere, one map metre north is one metre.
    pub fn normal(&self, xy: DVec2, slope: DVec2) -> DVec3 {
        let (_, lat) = self.lon_lat(xy);
        let local = DVec3::new(
            -self.relief * slope.x / lat.cos().max(COS_LAT_MIN),
            -self.relief * slope.y,
            1.0,
        )
        .normalize();
        let [e, n, u] = self.frame(xy);
        e * local.x + n * local.y + u * local.z
    }
}

/// The unit vector of a longitude and latitude (radians).
pub fn unit_of(lon: f64, lat: f64) -> DVec3 {
    DVec3::new(lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin())
}

/// The outward frame `[east, north, up]` at a longitude and latitude (radians).
pub fn frame_of(lon: f64, lat: f64) -> [DVec3; 3] {
    let east = DVec3::new(-lon.sin(), lon.cos(), 0.0);
    let north = DVec3::new(-lat.sin() * lon.cos(), -lat.sin() * lon.sin(), lat.cos());
    [east, north, unit_of(lon, lat)]
}

/// The Auto relief: the height range `span` (metres) takes [`AUTO_RELIEF_FRACTION`] of the
/// radius.
pub fn auto_relief(radius: f64, span: f64) -> f64 {
    AUTO_RELIEF_FRACTION * radius / span.max(1.0)
}

/// The relief factor of a view: `manual` (clamped to [`RELIEF_RANGE`]) or Auto, then clamped so
/// that the lowest height `range.0` stays at or above [`MIN_SURFACE_FRACTION`] of the radius.
pub fn resolve_relief(radius: f64, manual: Option<f64>, range: (f64, f64)) -> f64 {
    let k = match manual {
        Some(k) if k.is_finite() => k.clamp(RELIEF_RANGE.0, RELIEF_RANGE.1),
        _ => auto_relief(radius, range.1 - range.0),
    };
    if range.0 < 0.0 {
        k.min((1.0 - MIN_SURFACE_FRACTION) * radius / -range.0)
    } else {
        k
    }
}

/// What the Globe view needs besides the camera ([`crate::renderer::ViewSettings::globe`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlobeSettings {
    /// Relief factor; `None` is Auto ([`auto_relief`]).
    pub relief: Option<f64>,
}

/// The sun of the Globe view: the lighting's azimuth and elevation read in the camera frame
/// (azimuth 0 = screen up, 90 = screen right, elevation towards the viewer), so the lit side
/// always faces the viewer. Returns a unit vector in the globe frame.
pub fn sun_following_view(view: &ViewParams, azimuth_deg: f64, elevation_deg: f64) -> DVec3 {
    let (az, el) = (azimuth_deg.to_radians(), elevation_deg.to_radians());
    let s = (view.right * az.sin() + view.up * az.cos()) * el.cos() - view.forward * el.sin();
    s.normalize_or(-view.forward)
}

/// The mean heights of the first and the last map row, the heights the pole points take.
/// Kept from the pages of the coarsest level as they are uploaded.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PoleRows {
    /// Per page column: sum and count of the south row, then of the north row.
    south: Vec<(f64, u32)>,
    north: Vec<(f64, u32)>,
}

impl PoleRows {
    /// Records the pole rows of `page` (texels with gutters) if it is a page of the coarsest
    /// level that holds the first or the last row.
    pub fn update(&mut self, layout: &TerrainLayout, page: PageId, texels: &[f32]) {
        let level = layout.max_level();
        if page.level != level {
            return;
        }
        let [lw, lh] = layout.level_size(level);
        let p = layout.page_px;
        let t = layout.texels() as usize;
        let columns = layout.pages_in_level(level)[0] as usize;
        self.south.resize(columns, (0.0, 0));
        self.north.resize(columns, (0.0, 0));
        let first_col = page.x * p;
        let cols = lw.saturating_sub(first_col).min(p) as usize;
        let row_sum = |row: u32| -> (f64, u32) {
            let r = (row + GUTTER) as usize;
            let g = GUTTER as usize;
            let line = texels.get(r * t + g..r * t + g + cols).unwrap_or(&[]);
            let finite = line.iter().filter(|h| h.is_finite());
            (
                finite.clone().map(|h| f64::from(*h)).sum(),
                finite.count() as u32,
            )
        };
        let slot = page.x as usize;
        if page.y == 0 {
            self.south[slot] = row_sum(0);
        }
        let last = lh.saturating_sub(1);
        if page.y == last / p {
            self.north[slot] = row_sum(last % p);
        }
    }

    /// The south and the north pole height (0 before any page).
    pub fn heights(&self) -> [f32; 2] {
        let mean = |v: &[(f64, u32)]| {
            let (s, n) = v.iter().fold((0.0, 0u32), |(s, n), (a, b)| (s + a, n + b));
            if n == 0 {
                0.0
            } else {
                (s / f64::from(n)) as f32
            }
        };
        [mean(&self.south), mean(&self.north)]
    }
}

/// The bounds of a map patch on the globe: a box for frustum culling and a sphere for the
/// horizon test and the LOD value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PatchBounds {
    pub aabb: Aabb,
    pub center: DVec3,
    pub radius: f64,
}

/// Patches wider than this (radians, longitude or latitude) take the whole sphere box: a few
/// root-level nodes, where the grid points below would not bound the patch tightly.
const WHOLE_SPHERE_ANGLE: f64 = std::f64::consts::FRAC_PI_2;

impl GlobeMap {
    /// The bounds of the map rectangle `[a, b]` (local metres) with heights `lo ... hi`.
    pub fn patch_bounds(&self, a: DVec2, b: DVec2, lo: f64, hi: f64) -> PatchBounds {
        let (r_lo, r_hi) = (self.radius_at(lo), self.radius_at(hi));
        let lon_span = (b.x - a.x) / self.width_m.max(1e-12) * std::f64::consts::TAU;
        let lat_span = (b.y - a.y) / self.height_m.max(1e-12) * std::f64::consts::PI;
        let mid = (a + b) * 0.5;
        if lon_span > WHOLE_SPHERE_ANGLE || lat_span > WHOLE_SPHERE_ANGLE {
            return PatchBounds {
                aabb: Aabb::new(DVec3::splat(-r_hi), DVec3::splat(r_hi)),
                center: DVec3::ZERO,
                radius: r_hi,
            };
        }
        // The arc between two of the 3 x 3 grid points bulges out of their chord by at most
        // r (1 - cos(angle / 4)); half the angle is a safe bound for both directions.
        let bulge = r_hi * (1.0 - (0.5 * lon_span.max(lat_span)).cos());
        let mut points = Vec::with_capacity(18);
        for j in 0..3 {
            for i in 0..3 {
                let xy = a + (b - a) * DVec2::new(f64::from(i) * 0.5, f64::from(j) * 0.5);
                let u = self.unit(xy);
                points.push(u * r_lo);
                points.push(u * r_hi);
            }
        }
        let (mut min, mut max) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
        for p in &points {
            min = min.min(*p);
            max = max.max(*p);
        }
        let center = self.unit(mid) * (0.5 * (r_lo + r_hi));
        let radius = points
            .iter()
            .map(|p| p.distance(center))
            .fold(0.0, f64::max)
            + bulge;
        PatchBounds {
            aabb: Aabb::new(min - DVec3::splat(bulge), max + DVec3::splat(bulge)),
            center,
            radius,
        }
    }
}

/// True if the sphere `(center, radius)` lies wholly behind the occluder sphere of radius
/// `occluder` around the globe centre, seen from the view (perspective: the shadow cone from
/// the eye, behind the plane of the horizon circle; orthographic: the shadow cylinder along
/// `forward`, behind the centre plane).
pub fn behind_horizon(view: &ViewParams, occluder: f64, center: DVec3, radius: f64) -> bool {
    match view.camera.projection {
        Projection::Perspective => {
            let d = view.eye.length();
            if d <= occluder {
                return false;
            }
            let towards_eye = view.eye / d;
            // Behind the plane of the horizon circle (seen from the eye).
            if center.dot(towards_eye) + radius >= occluder * occluder / d {
                return false;
            }
            // Inside the cone of the occluder's outline.
            let to_node = center - view.eye;
            let dist = to_node.length();
            if dist <= radius {
                return false;
            }
            let cone = (occluder / d).asin();
            let angle = to_node.angle_between(-view.eye);
            angle + (radius / dist).min(1.0).asin() <= cone
        }
        Projection::Orthographic => {
            let f = view.forward;
            let along = center.dot(f);
            let off_axis = (center - f * along).length();
            along - radius > 0.0 && off_axis + radius <= occluder
        }
    }
}

/// Closest eye distance from the sea shell, in radii (about 1.3 km above an Earth-size sea; f32
/// positions lose about `R * 6e-8`, so closer views would wobble).
pub const MIN_ALTITUDE_R: f64 = 2e-4;
/// Farthest eye distance from the globe centre, in radii.
pub const MAX_DISTANCE_R: f64 = 50.0;
/// The framed globe fills the view with a 5 % margin.
const FRAME_MARGIN: f64 = 1.05;

/// The camera of the Globe view: it orbits the globe centre and looks at it, north up.
/// Distances are in radii, so a saved camera stays valid when the planet size changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobeCamera {
    /// Longitude (degrees) of the point under the view centre, any value (wrapped).
    pub lon_deg: f64,
    /// Latitude (degrees) of that point, clamped to -90 ... 90.
    pub lat_deg: f64,
    /// Eye distance from the centre in radii (perspective), clamped to
    /// `[1 + MIN_ALTITUDE_R, MAX_DISTANCE_R]`.
    pub distance_r: f64,
    pub projection: Projection,
    /// Vertical field of view in degrees (perspective).
    pub fov_y_deg: f64,
    /// Visible height in radii (orthographic).
    pub ortho_height_r: f64,
}

impl Default for GlobeCamera {
    fn default() -> Self {
        let mut c = GlobeCamera {
            lon_deg: 0.0,
            lat_deg: 20.0,
            distance_r: 3.0,
            projection: Projection::Orthographic,
            fov_y_deg: crate::camera::DEFAULT_FOV_DEG,
            ortho_height_r: 2.0,
        };
        c.frame(1.0, 16.0 / 10.0);
        c
    }
}

impl GlobeCamera {
    /// The camera clamped to its limits (latitude, distance, a finite height).
    pub fn clamped(mut self) -> GlobeCamera {
        let finite = |v: f64, d: f64| if v.is_finite() { v } else { d };
        self.lon_deg = finite(self.lon_deg, 0.0).rem_euclid(360.0);
        if self.lon_deg > 180.0 {
            self.lon_deg -= 360.0;
        }
        self.lat_deg = finite(self.lat_deg, 0.0).clamp(-90.0, 90.0);
        self.distance_r = finite(self.distance_r, 3.0).clamp(1.0 + MIN_ALTITUDE_R, MAX_DISTANCE_R);
        self.ortho_height_r =
            finite(self.ortho_height_r, 2.0).clamp(MIN_ALTITUDE_R, MAX_DISTANCE_R);
        self.fov_y_deg = finite(self.fov_y_deg, crate::camera::DEFAULT_FOV_DEG).clamp(
            crate::camera::FOV_RANGE_DEG.0,
            crate::camera::FOV_RANGE_DEG.1,
        );
        self
    }

    /// Sets the distance (perspective) and the visible height (orthographic) so a globe of
    /// `r_max_r` radii fits the view with a 5 % margin; keeps the longitude and latitude.
    pub fn frame(&mut self, r_max_r: f64, aspect: f64) {
        let aspect = if aspect.is_finite() && aspect > 0.0 {
            aspect
        } else {
            1.0
        };
        let r = r_max_r.max(1.0);
        self.ortho_height_r = 2.0 * r * FRAME_MARGIN / aspect.min(1.0);
        let t = (self.fov_y_deg.to_radians() * 0.5).tan();
        let half = t.min(t * aspect).atan();
        self.distance_r = r * FRAME_MARGIN / half.sin().max(1e-6);
        *self = self.clamped();
    }

    /// `(right, up, forward)` and the unit vector of the view centre: the camera looks at the
    /// centre along `-u`, east to the right and north up.
    pub fn basis(&self) -> (DVec3, DVec3, DVec3) {
        let lon = self.lon_deg.to_radians();
        let lat = self.lat_deg.clamp(-90.0, 90.0).to_radians();
        let [east, north, up] = frame_of(lon, lat);
        (east, north, -up)
    }

    /// The view of this camera for an image of `size` pixels on `map`, whose surface reaches at
    /// most radius `r_max` (metres; the clip planes enclose that sphere).
    pub fn view_params(&self, size: [u32; 2], map: &GlobeMap, r_max: f64) -> ViewParams {
        let c = self.clamped();
        let radius = map.radius().max(1e-9);
        let (right, up, forward) = c.basis();
        let distance = match c.projection {
            Projection::Perspective => c.distance_r * radius,
            // The eye is virtual: it only has to clear the globe.
            Projection::Orthographic => 2.0 * r_max.max(radius),
        };
        let eye = -forward * distance;
        let camera = Camera {
            pivot: DVec3::ZERO,
            azimuth_deg: 0.0,
            elevation_deg: 90.0,
            distance,
            projection: c.projection,
            fov_y_deg: c.fov_y_deg,
            ortho_height: c.ortho_height_r * radius,
        };
        let depth = (distance - r_max, distance + r_max);
        ViewParams::from_basis(&camera, size, eye, [right, up, forward], depth)
    }

    /// The camera that looks at a map point: its longitude and latitude, the same distance.
    pub fn looking_at(&self, map: &GlobeMap, xy: DVec2) -> GlobeCamera {
        let (lon, lat) = map.lon_lat(xy);
        GlobeCamera {
            lon_deg: lon.to_degrees(),
            lat_deg: lat.to_degrees(),
            ..*self
        }
        .clamped()
    }
}

/// Picks the globe under a screen position: the ray against the sphere of the mean height, then
/// three fixed-point steps on the height `height_at(map xy)` (local metres). Returns the map point
/// and its height, `None` if the ray misses the globe.
pub fn pick(
    view: &ViewParams,
    map: &GlobeMap,
    px: DVec2,
    mean_h: f64,
    height_at: impl Fn(DVec2) -> f64,
) -> Option<(DVec2, f64)> {
    let ray = view.ray(px);
    let mut h = mean_h;
    let mut xy = map.map_of(ray_sphere(ray.origin, ray.dir, map.radius_at(h))?);
    for _ in 0..3 {
        h = height_at(xy);
        let Some(p) = ray_sphere(ray.origin, ray.dir, map.radius_at(h)) else {
            break;
        };
        xy = map.map_of(p);
    }
    Some((xy, height_at(xy)))
}

/// The first point where a ray meets the sphere of radius `r` around the origin.
fn ray_sphere(origin: DVec3, dir: DVec3, r: f64) -> Option<DVec3> {
    let b = origin.dot(dir);
    let c = origin.length_squared() - r * r;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    let t = if -b - s > 0.0 { -b - s } else { -b + s };
    (t > 0.0).then(|| origin + dir * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::region::Region;

    /// A 2:1 map of 4,096 x 2,048 m (R = 652 m) with relief 1.
    fn map() -> GlobeMap {
        GlobeMap {
            width_m: 4096.0,
            height_m: 2048.0,
            relief: 1.0,
            sea_m: 0.0,
        }
    }

    fn deg(v: (f64, f64)) -> (f64, f64) {
        (v.0.to_degrees(), v.1.to_degrees())
    }

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn map_corners_are_the_poles_and_the_date_line() {
        let m = map();
        let (lon, lat) = deg(m.lon_lat(DVec2::new(0.0, 0.0)));
        assert!(close(lon, -180.0, 1e-9) && close(lat, -90.0, 1e-9));
        let (lon, lat) = deg(m.lon_lat(DVec2::new(2048.0, 1024.0)));
        assert!(close(lon, 0.0, 1e-9) && close(lat, 0.0, 1e-9));
        let (lon, lat) = deg(m.lon_lat(DVec2::new(4096.0, 2048.0)));
        assert!(close(lon, -180.0, 1e-9), "x = W wraps to the west edge");
        assert!(close(lat, 90.0, 1e-9));
        assert_eq!(m.unit(DVec2::new(1234.0, 0.0)), DVec3::NEG_Z);
        assert_eq!(m.unit(DVec2::new(1234.0, 2048.0)), DVec3::Z);
        assert!(close(m.radius(), 4096.0 / std::f64::consts::TAU, 1e-12));
    }

    #[test]
    fn the_east_edge_is_the_west_edge_bit_for_bit() {
        let m = map();
        for i in 0..100 {
            let y = f64::from(i) / 99.0 * m.height_m;
            assert_eq!(m.unit(DVec2::new(m.width_m, y)), m.unit(DVec2::new(0.0, y)));
        }
    }

    #[test]
    fn pole_rows_collapse_to_one_point() {
        let m = map();
        let south = m.point(DVec2::new(0.0, 0.0), 12.0);
        let north = m.point(DVec2::new(0.0, m.height_m), 12.0);
        for i in 0..100 {
            let x = f64::from(i) / 99.0 * m.width_m;
            assert_eq!(m.point(DVec2::new(x, 0.0), 12.0), south);
            assert_eq!(m.point(DVec2::new(x, m.height_m), 12.0), north);
        }
    }

    #[test]
    fn frame_is_orthonormal_and_right_handed() {
        let m = map();
        for (x, y) in [
            (0.0, 0.0),
            (100.0, 500.0),
            (2048.0, 1024.0),
            (3000.0, 2048.0),
        ] {
            let [e, n, u] = m.frame(DVec2::new(x, y));
            for v in [e, n, u] {
                assert!(close(v.length(), 1.0, 1e-12));
            }
            assert!(e.dot(n).abs() < 1e-12 && e.dot(u).abs() < 1e-12 && n.dot(u).abs() < 1e-12);
            assert!((e.cross(n) - u).length() < 1e-12, "east x north = up");
        }
    }

    #[test]
    fn map_of_inverts_unit() {
        let m = map();
        for (x, y) in [
            (10.0, 30.0),
            (2048.0, 1024.0),
            (4000.0, 2000.0),
            (1.0, 1000.0),
        ] {
            let p = DVec2::new(x, y);
            let q = m.map_of(m.point(p, 50.0));
            assert!((p - q).length() < 1e-6, "{p:?} -> {q:?}");
        }
    }

    #[test]
    fn flat_ground_has_radial_normals() {
        let m = map();
        for (x, y) in [(10.0, 300.0), (2048.0, 1024.0), (3500.0, 1900.0)] {
            let p = DVec2::new(x, y);
            let n = m.normal(p, DVec2::ZERO);
            assert!((n - m.unit(p)).length() < 1e-12);
        }
    }

    #[test]
    fn an_east_slope_tilts_the_normal_east() {
        let m = map();
        let p = DVec2::new(2048.0, 1024.0);
        let [e, _, u] = m.frame(p);
        // Rising to the east: the normal leans west.
        let n = m.normal(p, DVec2::new(0.5, 0.0));
        assert!(n.dot(e) < -0.1 && n.dot(u) > 0.5);
    }

    #[test]
    fn the_cos_lat_correction_keeps_a_sphere_noise_slope() {
        // The same 3D slope on the sphere (rise per surface metre east) is a smaller map slope
        // at latitude 60 (a map metre east is half a surface metre there): the normals agree.
        let m = map();
        let at_equator = DVec2::new(2048.0, 1024.0);
        let at_60 = DVec2::new(2048.0, 1024.0 + 2048.0 * 60.0 / 180.0);
        let rise = 0.4;
        let n0 = m.normal(at_equator, DVec2::new(rise, 0.0));
        let n60 = m.normal(at_60, DVec2::new(rise * 0.5, 0.0));
        let [e0, _, u0] = m.frame(at_equator);
        let [e60, _, u60] = m.frame(at_60);
        assert!(close(n0.dot(e0), n60.dot(e60), 1e-9));
        assert!(close(n0.dot(u0), n60.dot(u60), 1e-9));
    }

    #[test]
    fn auto_relief_takes_three_percent_of_the_radius() {
        let k = auto_relief(1000.0, 200.0);
        assert!(close(k * 200.0, 30.0, 1e-9));
        assert!(close(resolve_relief(1000.0, None, (0.0, 200.0)), k, 1e-12));
        assert_eq!(resolve_relief(1000.0, Some(5.0), (0.0, 1.0)), 5.0);
        assert_eq!(
            resolve_relief(1000.0, Some(1e9), (0.0, 1.0)),
            RELIEF_RANGE.1
        );
        assert_eq!(
            resolve_relief(1000.0, Some(0.0), (0.0, 1.0)),
            RELIEF_RANGE.0
        );
    }

    #[test]
    fn relief_never_turns_the_sphere_inside_out() {
        let r = 1000.0;
        let k = resolve_relief(r, Some(100.0), (-2000.0, 10.0));
        assert!(r + -2000.0 * k >= MIN_SURFACE_FRACTION * r - 1e-9);
    }

    #[test]
    fn a_two_to_one_map_is_a_planet_map() {
        assert!(map().is_planet_map());
        let square = GlobeMap {
            height_m: 4096.0,
            ..map()
        };
        assert!(!square.is_planet_map());
    }

    #[test]
    fn pole_heights_are_the_means_of_the_first_and_last_rows() {
        let layout =
            TerrainLayout::new(Region::on_grid(1.0, 0, 0, 512, 256), 256, 16384).expect("layout");
        let level = layout.max_level();
        let t = layout.texels() as usize;
        let mut rows = PoleRows::default();
        for id in layout.pages_of_level(level) {
            // Every texel holds its level row number + 10 * the page column.
            let texels: Vec<f32> = (0..t * t)
                .map(|i| (i / t) as f32 - GUTTER as f32 + 10.0 * id.x as f32)
                .collect();
            rows.update(&layout, id, &texels);
        }
        let [lw, lh] = layout.level_size(level);
        let pages = layout.pages_in_level(level)[0];
        let col_mean = 10.0 * f64::from(pages - 1) / 2.0;
        assert_eq!(lw, 256);
        let [s, n] = rows.heights();
        assert!(close(f64::from(s), col_mean, 1e-4), "{s}");
        assert!(
            close(f64::from(n), f64::from(lh - 1) + col_mean, 1e-4),
            "{n}"
        );
    }

    #[test]
    fn patch_bounds_hold_the_patch() {
        let m = map();
        let (a, b) = (DVec2::new(1000.0, 600.0), DVec2::new(1400.0, 900.0));
        let pb = m.patch_bounds(a, b, -20.0, 80.0);
        for j in 0..=10 {
            for i in 0..=10 {
                let xy = a + (b - a) * DVec2::new(f64::from(i) / 10.0, f64::from(j) / 10.0);
                for h in [-20.0, 30.0, 80.0] {
                    let p = m.point(xy, h);
                    assert!(p.cmpge(pb.aabb.min).all() && p.cmple(pb.aabb.max).all());
                    assert!(p.distance(pb.center) <= pb.radius + 1e-9);
                }
            }
        }
    }

    fn view(cam: GlobeCamera) -> ViewParams {
        let m = map();
        cam.view_params([400, 300], &m, m.radius_at(100.0))
    }

    #[test]
    fn globe_camera_looks_at_the_centre_north_up() {
        let cam = GlobeCamera {
            projection: Projection::Perspective,
            lon_deg: 30.0,
            lat_deg: 10.0,
            ..GlobeCamera::default()
        };
        let v = view(cam);
        assert!(v.eye.normalize().dot(-v.forward) > 1.0 - 1e-12);
        assert!(v.up.z > 0.0, "north is up");
        assert!((v.right.cross(v.up) + v.forward).length() < 1e-12);
        let c = v.project(DVec3::ZERO).expect("centre");
        assert!((c - DVec2::new(200.0, 150.0)).length() < 1e-6);
    }

    #[test]
    fn poles_do_not_flip_the_view() {
        for lat in [89.999, 90.0, -90.0] {
            let cam = GlobeCamera {
                lat_deg: lat,
                lon_deg: 40.0,
                ..GlobeCamera::default()
            };
            let (r, u, f) = cam.basis();
            for w in [r, u, f] {
                assert!(close(w.length(), 1.0, 1e-9));
            }
            assert!((r.cross(u) + f).length() < 1e-9);
        }
    }

    #[test]
    fn framed_globe_fits_with_a_margin() {
        let mut cam = GlobeCamera {
            projection: Projection::Perspective,
            ..GlobeCamera::default()
        };
        cam.frame(1.0, 1.6);
        let v = view(cam);
        // The limb (tangent points) is inside the image.
        let r = map().radius();
        let d = v.eye.length();
        let tangent = (r / d).asin();
        let half_fov = (cam.fov_y_deg.to_radians() * 0.5).min(1.0);
        assert!(tangent < half_fov, "{tangent} < {half_fov}");
        assert!(tangent > half_fov * 0.8);
    }

    #[test]
    fn zoom_stays_above_the_minimum_altitude() {
        let cam = GlobeCamera {
            distance_r: 0.5,
            ..GlobeCamera::default()
        }
        .clamped();
        assert!(cam.distance_r >= 1.0 + MIN_ALTITUDE_R);
        let cam = GlobeCamera {
            distance_r: f64::NAN,
            lat_deg: 300.0,
            lon_deg: 190.0,
            ..GlobeCamera::default()
        }
        .clamped();
        assert!(cam.distance_r.is_finite());
        assert_eq!(cam.lat_deg, 90.0);
        assert!(close(cam.lon_deg, -170.0, 1e-9));
    }

    #[test]
    fn the_far_side_is_behind_the_horizon() {
        for projection in [Projection::Perspective, Projection::Orthographic] {
            let cam = GlobeCamera {
                projection,
                lon_deg: 0.0,
                lat_deg: 0.0,
                ..GlobeCamera::default()
            };
            let v = view(cam);
            let r = map().radius();
            // The antipode is hidden, the point under the view centre is not.
            assert!(behind_horizon(&v, r, DVec3::new(-r, 0.0, 0.0), 0.05 * r));
            assert!(!behind_horizon(&v, r, DVec3::new(r, 0.0, 0.0), 0.05 * r));
            // A patch halfway to the limb is seen; one just past the perspective horizon is not.
            let half = std::f64::consts::FRAC_PI_4;
            let near_limb = DVec3::new(half.cos(), half.sin(), 0.0) * r;
            assert!(!behind_horizon(&v, r, near_limb, 0.05 * r));
            let side = DVec3::new(0.0, r, 0.0);
            let seen_side = projection == Projection::Orthographic;
            assert_eq!(!behind_horizon(&v, r, side, 0.05 * r), seen_side);
        }
    }

    #[test]
    fn picking_hits_the_point_under_the_view_centre() {
        let m = map();
        let cam = GlobeCamera {
            projection: Projection::Perspective,
            lon_deg: 45.0,
            lat_deg: -30.0,
            ..GlobeCamera::default()
        };
        let v = cam.view_params([400, 300], &m, m.radius_at(10.0));
        let (xy, h) = pick(&v, &m, DVec2::new(200.0, 150.0), 0.0, |_| 10.0).expect("hit");
        let (lon, lat) = deg(m.lon_lat(xy));
        assert!(close(lon, 45.0, 1e-6) && close(lat, -30.0, 1e-6));
        assert_eq!(h, 10.0);
        assert!(pick(&v, &m, DVec2::new(0.0, 0.0), 0.0, |_| 10.0).is_none());
    }

    #[test]
    fn the_sun_follows_the_view() {
        let v = view(GlobeCamera::default());
        // Azimuth 0, elevation 90: towards the viewer.
        let s = sun_following_view(&v, 0.0, 90.0);
        assert!((s + v.forward).length() < 1e-9);
        // Azimuth 315: from the upper left.
        let s = sun_following_view(&v, 315.0, 35.0);
        assert!(s.dot(v.right) < 0.0 && s.dot(v.up) > 0.0 && s.dot(-v.forward) > 0.0);
    }
}
