//! The mesh branch: orient a triangle mesh, place it on the world and rasterise it top-down.
//!
//! Rasterisation uses edge functions at pixel centres (f64, from the pixel's integer world
//! index): a pixel is covered by a triangle when its centre lies inside or on the triangle's
//! top view, and takes the triangle's plane height there. `Top` keeps the highest height of all
//! triangles over a pixel (a max-z buffer), `Bottom` the lowest. Max and min do not depend on
//! the order the triangles come in, so the result has the same bits for every thread count and
//! every tile cut.

use crate::place::Placement;
use crate::raster::Cancel;
use glam::{DVec2, DVec3};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::io::mesh_in::TriMesh;
use terrane_core::ops::{fmath, par};
use terrane_core::params::Transform3D;
use terrane_core::region::Region;

/// Which mesh axis points up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Up {
    Z,
    Y,
}

/// Options of the `up_axis` parameter: `(id, label)`.
pub const UP_OPTIONS: &[(&str, &str)] = &[("z", "Z up"), ("y", "Y up")];

impl Up {
    /// The axis of an option id.
    pub fn parse(id: &str) -> Result<Up, NodeError> {
        Ok(match id {
            "z" => Up::Z,
            "y" => Up::Y,
            o => {
                return Err(NodeError::bad_param(
                    "up_axis",
                    format!("unknown axis `{o}`"),
                ));
            }
        })
    }
}

/// Which surface of the mesh becomes the height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Top,
    Bottom,
    Thickness,
}

/// Options of the `surface` parameter: `(id, label)`.
pub const SURFACE_OPTIONS: &[(&str, &str)] = &[
    ("top", "Top"),
    ("bottom", "Bottom"),
    ("thickness", "Thickness"),
];

impl Surface {
    /// The surface of an option id.
    pub fn parse(id: &str) -> Result<Surface, NodeError> {
        Ok(match id {
            "top" => Surface::Top,
            "bottom" => Surface::Bottom,
            "thickness" => Surface::Thickness,
            o => {
                return Err(NodeError::bad_param(
                    "surface",
                    format!("unknown surface `{o}`"),
                ));
            }
        })
    }
}

/// A mesh turned so z is up, with the 3D transform applied, in mesh units.
#[derive(Clone, Debug, PartialEq)]
pub struct Oriented {
    pub pos: Vec<DVec3>,
    pub tris: Vec<[u32; 3]>,
    pub lo: DVec3,
    pub hi: DVec3,
}

fn rotation(deg: [f64; 3]) -> [[f64; 3]; 3] {
    let f = |v: f64| if v.is_finite() { v } else { 0.0 };
    let (sx, cx) = fmath::sin_cos64(fmath::to_radians64(f(deg[0])));
    let (sy, cy) = fmath::sin_cos64(fmath::to_radians64(f(deg[1])));
    let (sz, cz) = fmath::sin_cos64(fmath::to_radians64(f(deg[2])));
    // Rz * Ry * Rx: turn about x first, then y, then z.
    [
        [cz * cy, cz * sy * sx - sz * cx, cz * sy * cx + sz * sx],
        [sz * cy, sz * sy * sx + cz * cx, sz * sy * cx - cz * sx],
        [-sy, cy * sx, cy * cx],
    ]
}

/// Orient `mesh`: swap axes for `up`, then scale, turn (about x, then y, then z, degrees) and
/// move by `xf`.
pub fn orient(mesh: &TriMesh, up: Up, xf: &Transform3D) -> Result<Oriented, NodeError> {
    if mesh.triangles.is_empty() {
        return Err(NodeError::Failed("the mesh has no triangles".into()));
    }
    let n = mesh.positions.len();
    if let Some(t) = mesh
        .triangles
        .iter()
        .find(|t| t.iter().any(|&i| i as usize >= n))
    {
        return Err(NodeError::Failed(format!(
            "a triangle names vertex {:?}, the mesh has {n}",
            t
        )));
    }
    let r = rotation(xf.rotate_deg);
    let fin = |v: f64, d: f64| if v.is_finite() { v } else { d };
    let s = DVec3::new(
        fin(xf.scale[0], 1.0),
        fin(xf.scale[1], 1.0),
        fin(xf.scale[2], 1.0),
    );
    let t = DVec3::new(
        fin(xf.translate[0], 0.0),
        fin(xf.translate[1], 0.0),
        fin(xf.translate[2], 0.0),
    );
    let mut pos = Vec::with_capacity(n);
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = DVec3::splat(f64::NEG_INFINITY);
    for p in &mesh.positions {
        let p = DVec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
        if !p.is_finite() {
            return Err(NodeError::Failed(
                "the mesh has a vertex that is not a number".into(),
            ));
        }
        let p = match up {
            Up::Z => p,
            Up::Y => DVec3::new(p.x, -p.z, p.y),
        } * s;
        let q = DVec3::new(
            r[0][0] * p.x + r[0][1] * p.y + r[0][2] * p.z,
            r[1][0] * p.x + r[1][1] * p.y + r[1][2] * p.z,
            r[2][0] * p.x + r[2][1] * p.y + r[2][2] * p.z,
        ) + t;
        lo = lo.min(q);
        hi = hi.max(q);
        pos.push(q);
    }
    Ok(Oriented {
        pos,
        tris: mesh.triangles.clone(),
        lo,
        hi,
    })
}

impl Oriented {
    /// Size of the top view in mesh units (the source size for the fit).
    pub fn top_size(&self) -> DVec2 {
        DVec2::new(self.hi.x - self.lo.x, self.hi.y - self.lo.y)
    }

    /// The vertices placed on the world: x, y in world metres, z in metres above the mesh's
    /// lowest point times `z_scale`.
    pub fn place(&self, pl: &Placement, z_scale: f64) -> Vec<DVec3> {
        self.pos
            .iter()
            .map(|p| {
                let uv = DVec2::new(p.x - self.lo.x, self.hi.y - p.y);
                let w = pl.to_world(pl.fitted_of_source(uv));
                DVec3::new(w.x, w.y, (p.z - self.lo.z) * z_scale)
            })
            .collect()
    }
}

/// Top and bottom of the placed mesh `verts` / `tris` on `region`: two fields, `-inf` (top)
/// and `+inf` (bottom) where no triangle covers a pixel centre.
pub fn rasterize(
    verts: &[DVec3],
    tris: &[[u32; 3]],
    region: Region,
    cancel: &Cancel,
) -> Result<(Field, Field), NodeError> {
    let px = region.px;
    let [ox, oy] = region.world_px();
    let (w, h) = (i64::from(region.w), i64::from(region.h));
    let nb = par::band_count(region.h) as usize;
    let band = par::BAND_ROWS as i64;
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nb];
    for (ti, t) in tris.iter().enumerate() {
        if ti % 65_536 == 0 {
            cancel.check()?;
        }
        let [a, b, c] = t.map(|i| verts[i as usize]);
        let lo = a.min(b).min(c);
        let hi = a.max(b).max(c);
        // Rows and columns whose centres can lie inside (one pixel of margin for float noise).
        let j0 = ((lo.y / px - 0.5).ceil() as i64 - oy - 1).max(0);
        let j1 = ((hi.y / px - 0.5).floor() as i64 - oy + 1).min(h - 1);
        let i0 = (lo.x / px - 0.5).ceil() as i64 - ox - 1;
        let i1 = (hi.x / px - 0.5).floor() as i64 - ox + 1;
        if j0 > j1 || i1 < 0 || i0 >= w {
            continue;
        }
        for bin in bins
            .iter_mut()
            .take((j1 / band) as usize + 1)
            .skip((j0 / band) as usize)
        {
            bin.push(ti as u32);
        }
    }
    let mut top = Field::filled(FieldKind::Scalar, region, f32::NEG_INFINITY);
    let mut bot = Field::filled(FieldKind::Scalar, region, f32::INFINITY);
    par::for_rows_mut_n(&mut [&mut top, &mut bot], |rows, out| {
        if cancel.is_set() {
            return;
        }
        let bi = rows.start as usize / par::BAND_ROWS as usize;
        let (r0, r1) = (i64::from(rows.start), i64::from(rows.end) - 1);
        for &ti in &bins[bi] {
            let [a, b, c] = tris[ti as usize].map(|i| verts[i as usize]);
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if area.abs() <= f64::MIN_POSITIVE || !area.is_finite() {
                continue;
            }
            let lo = a.min(b).min(c);
            let hi = a.max(b).max(c);
            let j0 = ((lo.y / px - 0.5).ceil() as i64 - oy - 1).max(r0);
            let j1 = ((hi.y / px - 0.5).floor() as i64 - oy + 1).min(r1);
            let i0 = ((lo.x / px - 0.5).ceil() as i64 - ox - 1).max(0);
            let i1 = ((hi.x / px - 0.5).floor() as i64 - ox + 1).min(w - 1);
            for j in j0..=j1 {
                let py = (oy + j) as f64 * px + 0.5 * px;
                let row = (j - r0) as usize * w as usize;
                for i in i0..=i1 {
                    let pxc = (ox + i) as f64 * px + 0.5 * px;
                    let e0 = (c.x - b.x) * (py - b.y) - (c.y - b.y) * (pxc - b.x);
                    let e1 = (a.x - c.x) * (py - c.y) - (a.y - c.y) * (pxc - c.x);
                    let e2 = (b.x - a.x) * (py - a.y) - (b.y - a.y) * (pxc - a.x);
                    let inside = if area > 0.0 {
                        e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0
                    } else {
                        e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0
                    };
                    if !inside {
                        continue;
                    }
                    let z = ((e0 * a.z + e1 * b.z + e2 * c.z) / area) as f32;
                    let k = row + i as usize;
                    if z > out[0][k] {
                        out[0][k] = z;
                    }
                    if z < out[1][k] {
                        out[1][k] = z;
                    }
                }
            }
        }
    });
    cancel.check()?;
    Ok((top, bot))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::place::Fit;
    use terrane_core::params::Transform2D;
    use terrane_core::region::DRect;
    use terrane_core::world::WorldInfo;

    fn tri_mesh(p: &[[f32; 3]], t: &[[u32; 3]]) -> TriMesh {
        TriMesh {
            positions: p.to_vec(),
            triangles: t.to_vec(),
        }
    }

    #[test]
    fn options_parse() {
        assert_eq!(Up::parse("y").unwrap(), Up::Y);
        assert!(Up::parse("x").is_err());
        assert_eq!(Surface::parse("thickness").unwrap(), Surface::Thickness);
        assert!(Surface::parse("x").is_err());
    }

    #[test]
    fn orient_swaps_y_up_and_transforms() {
        let m = tri_mesh(
            &[[0.0, 0.0, 0.0], [1.0, 2.0, 3.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        );
        let o = orient(&m, Up::Y, &Transform3D::default()).unwrap();
        // Y up: (x, y, z) -> (x, -z, y).
        assert_eq!(o.pos[1], DVec3::new(1.0, -3.0, 2.0));
        let xf = Transform3D {
            translate: [10.0, 0.0, 0.0],
            rotate_deg: [0.0, 0.0, 90.0],
            scale: [2.0, 2.0, 2.0],
        };
        let o = orient(&m, Up::Z, &xf).unwrap();
        // (1, 2, 3) * 2 = (2, 4, 6); a quarter turn about z: (-4, 2, 6); moved by 10 in x.
        assert!((o.pos[1] - DVec3::new(6.0, 2.0, 6.0)).length() < 1e-9);
        assert_eq!(o.lo.z, 0.0);
        assert_eq!(o.hi.z, 6.0);
        // Bad meshes are errors, not panics.
        assert!(orient(&tri_mesh(&[[0.0; 3]], &[]), Up::Z, &xf).is_err());
        assert!(orient(&tri_mesh(&[[0.0; 3]], &[[0, 1, 2]]), Up::Z, &xf).is_err());
        assert!(orient(&tri_mesh(&[[f32::NAN; 3]; 3], &[[0, 1, 2]]), Up::Z, &xf).is_err());
    }

    #[test]
    fn rotations_about_x_and_y() {
        let r = rotation([90.0, 0.0, 0.0]);
        // y goes to z about x.
        assert!((r[2][1] - 1.0).abs() < 1e-12);
        let r = rotation([0.0, 90.0, 0.0]);
        // z goes to x about y.
        assert!((r[0][2] - 1.0).abs() < 1e-12);
    }

    /// Two triangles of a square at two heights: max and min keep the right surfaces, and
    /// uncovered pixels stay infinite.
    #[test]
    fn rasterize_keeps_max_and_min() {
        let v = vec![
            DVec3::new(2.0, 2.0, 5.0),
            DVec3::new(6.0, 2.0, 5.0),
            DVec3::new(2.0, 6.0, 5.0),
            DVec3::new(2.0, 2.0, 1.0),
            DVec3::new(6.0, 2.0, 1.0),
            DVec3::new(2.0, 6.0, 1.0),
        ];
        // The second triangle is clockwise: both orientations count.
        let t = vec![[0, 1, 2], [3, 5, 4]];
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let (top, bot) = rasterize(&v, &t, r, &Cancel::default()).unwrap();
        assert_eq!(top.get(2, 2, 0), Some(5.0));
        assert_eq!(bot.get(2, 2, 0), Some(1.0));
        assert_eq!(top.get(7, 7, 0), Some(f32::NEG_INFINITY));
        assert_eq!(bot.get(0, 0, 0), Some(f32::INFINITY));
        // Tiles give the same bits as the whole.
        let sub = Region::on_grid(1.0, 3, 1, 3, 4);
        let (ts, _) = rasterize(&v, &t, sub, &Cancel::default()).unwrap();
        assert!(ts.bits_eq(&top.crop(&sub).unwrap()));
    }

    #[test]
    fn place_maps_the_top_view_onto_the_fit() {
        let m = tri_mesh(
            &[[-1.0, -1.0, 2.0], [1.0, -1.0, 2.0], [0.0, 1.0, 4.0]],
            &[[0, 1, 2]],
        );
        let o = orient(&m, Up::Z, &Transform3D::default()).unwrap();
        let world = WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::splat(100.0)),
            ..WorldInfo::default()
        };
        let pl = Placement::new(
            Fit::Contain,
            1.0,
            o.top_size(),
            &world,
            &Transform2D::default(),
        )
        .unwrap();
        let v = o.place(&pl, 50.0);
        assert!((v[0] - DVec3::new(0.0, 0.0, 0.0)).length() < 1e-9);
        assert!((v[2] - DVec3::new(50.0, 100.0, 100.0)).length() < 1e-9);
    }
}
