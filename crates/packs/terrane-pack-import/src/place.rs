//! Where an imported image or mesh lies in the world: the fit rectangle and the 2D transform.
//!
//! # The map
//!
//! The source (an image of `W x H` pixels, an SVG canvas or the top view of a mesh) is first
//! **fitted** to a rectangle `F` of the world: `Stretch` fills the world rectangle, `Contain`
//! keeps the aspect and fits inside it, `Size` keeps the aspect with a chosen width. All three
//! are centred on the world centre `c`. Then the **transform** scales, turns (counter-clockwise,
//! degrees) and moves (metres) about `c`, the convention of the compose pack's Placement and the
//! Move tool: a fitted point `q` lands at
//!
//! ```text
//! p = c + t + R(a) S (q - c)
//! ```
//!
//! An output pixel centre `p` therefore reads the source at `q = c + S^-1 R(-a) (p - c - t)`,
//! computed in f64 from the pixel's integer world index ([`pixel_centre`]), so every tile
//! computes the same `q` for the same pixel.

use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::ops::fmath;
use terrane_core::params::Transform2D;
use terrane_core::region::DRect;
use terrane_core::world::WorldInfo;

/// Smallest absolute scale; smaller scales (and 0) are raised to it, keeping their sign.
pub const MIN_SCALE: f64 = 1e-3;
/// A difference between the two axes up to this share is no stretch: an image size is a whole
/// number of pixels, so its shape is seldom exactly the shape of the world.
pub const STRETCH_TOLERANCE: f64 = 0.01;

/// How the source is fitted to the world before the transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Fill the world rectangle (the aspect can change).
    Stretch,
    /// Keep the aspect; as large as fits inside the world rectangle.
    Contain,
    /// Keep the aspect; a chosen width in metres.
    Size,
}

/// Options of the `fit` parameter: `(id, label)`.
pub const FIT_OPTIONS: &[(&str, &str)] = &[
    ("stretch", "Stretch to world"),
    ("contain", "Fit inside world"),
    ("size", "Set width"),
];

impl Fit {
    /// The fit of an option id.
    pub fn parse(id: &str) -> Result<Fit, NodeError> {
        Ok(match id {
            "stretch" => Fit::Stretch,
            "contain" => Fit::Contain,
            "size" => Fit::Size,
            o => return Err(NodeError::bad_param("fit", format!("unknown fit `{o}`"))),
        })
    }
}

/// The world position of the centre of world pixel `(ix, iy)` of pixel size `px`.
#[inline]
pub fn pixel_centre(ix: i64, iy: i64, px: f64) -> DVec2 {
    DVec2::new((ix as f64 + 0.5) * px, (iy as f64 + 0.5) * px)
}

fn guard_scale(s: f64) -> f64 {
    if !s.is_finite() {
        1.0
    } else if s.abs() < MIN_SCALE {
        if s < 0.0 { -MIN_SCALE } else { MIN_SCALE }
    } else {
        s
    }
}

/// The fit rectangle and the transform of one import.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The fitted rectangle (before the transform).
    pub rect: DRect,
    /// Size of the source in its own units (pixels, SVG units or mesh units).
    pub src: DVec2,
    centre: DVec2,
    t: DVec2,
    cos: f64,
    sin: f64,
    scale: DVec2,
}

impl Placement {
    /// The placement of a source of size `src` (its own units; both sides above 0).
    pub fn new(
        fit: Fit,
        width_m: f64,
        src: DVec2,
        world: &WorldInfo,
        tr: &Transform2D,
    ) -> Result<Placement, NodeError> {
        if !(src.x > 0.0 && src.y > 0.0 && src.is_finite()) {
            return Err(NodeError::Failed(format!(
                "the source has no area ({} x {})",
                src.x, src.y
            )));
        }
        let wr = world.rect;
        let c = wr.center();
        let ws = wr.size();
        let size = match fit {
            Fit::Stretch => ws,
            Fit::Contain => {
                let s = (ws.x / src.x).min(ws.y / src.y);
                src * s
            }
            Fit::Size => {
                if !(width_m.is_finite() && width_m > 0.0) {
                    return Err(NodeError::bad_param("width", "must be above 0"));
                }
                DVec2::new(width_m, width_m * src.y / src.x)
            }
        };
        let rect = DRect::new(c - size * 0.5, c + size * 0.5);
        let finite = |v: f64| if v.is_finite() { v } else { 0.0 };
        let (sin, cos) = fmath::sin_cos64(fmath::to_radians64(finite(tr.rotate_deg)));
        Ok(Placement {
            rect,
            src,
            centre: c,
            t: DVec2::new(finite(tr.translate[0]), finite(tr.translate[1])),
            cos,
            sin,
            scale: DVec2::new(guard_scale(tr.scale[0]), guard_scale(tr.scale[1])),
        })
    }

    /// The fitted point that lands on world point `p` (the inverse transform).
    #[inline]
    pub fn to_fitted(&self, p: DVec2) -> DVec2 {
        let d = p - self.centre - self.t;
        // R(-a) d
        let r = DVec2::new(
            self.cos * d.x + self.sin * d.y,
            -self.sin * d.x + self.cos * d.y,
        );
        self.centre + r / self.scale
    }

    /// The world point a fitted point `q` lands on (the forward transform).
    #[inline]
    pub fn to_world(&self, q: DVec2) -> DVec2 {
        self.centre + self.t + self.linear(q - self.centre)
    }

    /// The linear part of the forward transform (for offsets such as Bezier handles).
    #[inline]
    pub fn linear(&self, v: DVec2) -> DVec2 {
        let s = v * self.scale;
        DVec2::new(
            self.cos * s.x - self.sin * s.y,
            self.sin * s.x + self.cos * s.y,
        )
    }

    /// Source coordinates `(u, v)` of world point `p`: `u` from the west edge, `v` from the
    /// **north** edge, in source units (pixel `i` covers `[i, i + 1)`).
    #[inline]
    pub fn source_uv(&self, p: DVec2) -> DVec2 {
        let q = self.to_fitted(p);
        let s = self.rect.size();
        DVec2::new(
            (q.x - self.rect.min.x) / s.x * self.src.x,
            (self.rect.max.y - q.y) / s.y * self.src.y,
        )
    }

    /// The fitted position of a source point `(u, v)` (`v` from the north edge).
    #[inline]
    pub fn fitted_of_source(&self, uv: DVec2) -> DVec2 {
        let s = self.rect.size();
        DVec2::new(
            self.rect.min.x + uv.x / self.src.x * s.x,
            self.rect.max.y - uv.y / self.src.y * s.y,
        )
    }

    /// Metres per source unit along x and y after the fit and the transform scale.
    pub fn metres_per_unit(&self) -> DVec2 {
        self.rect.size() / self.src * self.scale.abs()
    }

    /// The world gives the source another shape. Not when the scale of the transform makes up
    /// for it, and not when only that scale changes the shape: the user chose it.
    pub fn is_stretched(&self) -> bool {
        let uneven = |m: DVec2| (m.x / m.y).max(m.y / m.x) > 1.0 + STRETCH_TOLERANCE;
        uneven(self.fit_metres_per_unit()) && uneven(self.metres_per_unit())
    }

    /// Metres per source unit of the fit alone (the uniform factor of `Contain` and `Size`).
    pub fn fit_metres_per_unit(&self) -> DVec2 {
        self.rect.size() / self.src
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn world() -> WorldInfo {
        WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::new(1000.0, 500.0)),
            ..WorldInfo::default()
        }
    }

    fn close(a: DVec2, b: DVec2) -> bool {
        (a - b).length() < 1e-9
    }

    #[test]
    fn fits() {
        let w = world();
        let src = DVec2::new(100.0, 100.0);
        let t = Transform2D::default();
        let s = Placement::new(Fit::Stretch, 1.0, src, &w, &t).unwrap();
        assert_eq!(s.rect, w.rect);
        let c = Placement::new(Fit::Contain, 1.0, src, &w, &t).unwrap();
        assert!(close(c.rect.min, DVec2::new(250.0, 0.0)));
        assert!(close(c.rect.max, DVec2::new(750.0, 500.0)));
        let z = Placement::new(Fit::Size, 200.0, DVec2::new(100.0, 50.0), &w, &t).unwrap();
        assert!(close(z.rect.size(), DVec2::new(200.0, 100.0)));
        assert!(close(z.rect.center(), w.rect.center()));
        assert!(Placement::new(Fit::Size, 0.0, src, &w, &t).is_err());
        assert!(Placement::new(Fit::Stretch, 1.0, DVec2::ZERO, &w, &t).is_err());
        assert!(Fit::parse("nope").is_err());
        assert_eq!(Fit::parse("contain").unwrap(), Fit::Contain);
    }

    #[test]
    fn a_world_of_another_shape_stretches_the_source() {
        let stretched = |fit, src: [f64; 2], scale| {
            let t = Transform2D {
                scale,
                ..Transform2D::default()
            };
            let p = Placement::new(fit, 300.0, DVec2::from(src), &world(), &t);
            p.unwrap().is_stretched()
        };
        let one = [1.0, 1.0];
        // the world is 2 : 1
        assert!(stretched(Fit::Stretch, [100.0, 100.0], one));
        assert!(stretched(Fit::Stretch, [100.0, 400.0], one));
        assert!(!stretched(Fit::Stretch, [100.0, 50.0], one));
        assert!(!stretched(Fit::Stretch, [301.0, 150.0], one), "one pixel");
        assert!(!stretched(Fit::Contain, [100.0, 100.0], one));
        assert!(!stretched(Fit::Size, [100.0, 100.0], one));
        // the scale makes up for it, or is the only reason
        assert!(!stretched(Fit::Stretch, [100.0, 100.0], [0.5, 1.0]));
        assert!(!stretched(Fit::Stretch, [100.0, 50.0], [0.5, 1.0]));
    }

    #[test]
    fn forward_and_inverse_agree() {
        let w = world();
        let t = Transform2D {
            translate: [30.0, -12.0],
            rotate_deg: 33.0,
            scale: [0.7, 1.9],
        };
        let p = Placement::new(Fit::Contain, 1.0, DVec2::new(64.0, 32.0), &w, &t).unwrap();
        for q in [
            DVec2::new(1.0, 2.0),
            DVec2::new(600.0, 100.0),
            DVec2::new(-50.0, 900.0),
        ] {
            assert!(close(p.to_fitted(p.to_world(q)), q));
        }
        // A quarter turn maps east to north.
        let t = Transform2D {
            rotate_deg: 90.0,
            ..Transform2D::default()
        };
        let p = Placement::new(Fit::Stretch, 1.0, DVec2::ONE, &w, &t).unwrap();
        assert!(close(p.linear(DVec2::X), DVec2::Y));
    }

    #[test]
    fn source_uv_is_north_first() {
        let w = world();
        let p = Placement::new(
            Fit::Stretch,
            1.0,
            DVec2::new(10.0, 5.0),
            &w,
            &Transform2D::default(),
        )
        .unwrap();
        // The north-west corner is (0, 0); the south-east corner is (10, 5).
        assert!(close(p.source_uv(DVec2::new(0.0, 500.0)), DVec2::ZERO));
        assert!(close(
            p.source_uv(DVec2::new(1000.0, 0.0)),
            DVec2::new(10.0, 5.0)
        ));
        let uv = DVec2::new(3.5, 1.25);
        assert!(close(p.source_uv(p.fitted_of_source(uv)), uv));
        assert!(close(p.metres_per_unit(), DVec2::new(100.0, 100.0)));
    }

    #[test]
    fn tiny_and_bad_scales_are_guarded() {
        assert_eq!(guard_scale(0.0), MIN_SCALE);
        assert_eq!(guard_scale(-1e-9), -MIN_SCALE);
        assert_eq!(guard_scale(f64::NAN), 1.0);
        assert_eq!(guard_scale(2.0), 2.0);
        let pc = pixel_centre(-3, 4, 2.0);
        assert_eq!(pc, DVec2::new(-5.0, 9.0));
    }
}
