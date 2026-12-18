//! Mesh writers (plan 5: "OBJ, binary PLY mesh: terrain and water surface; 4096 x 4096
//! vertices; regular grid, UVs, optional skirt; water masked to depth > 0").
//!
//! Owner: E5.
//!
//! A [`GridMesh`] is a view of a height field as a regular grid of vertices at pixel centres
//! (every `step`-th pixel, the last row and column always included). Positions are world metres
//! minus `origin` (so f32 keeps precision far from the world origin), z up, triangles
//! counter-clockwise seen from above. UVs: u east, v north, 0..1 over the grid (v = 0 is the
//! southern edge, the bottom of an image written north first). A skirt adds a band of vertices
//! `skirt` metres below every edge vertex, facing outward. With a mask (water depth), only quads
//! with a corner whose mask is above 0 are written, and unused vertices are left out. Both
//! writers stream: memory is one index map at most, never the whole mesh as text.

use crate::field::Field;
use crate::io::common::{IoError, IoResult, MAX_MESH_VERTS};
use glam::DVec2;
use std::io::Write;

/// Options of [`GridMesh`].
#[derive(Clone, Copy, Debug)]
pub struct GridMeshOptions<'a> {
    /// Take every `step`-th pixel (1 = every pixel).
    pub step: u32,
    /// Depth of the skirt in metres below each edge vertex; `None` for no skirt. Ignored with a
    /// mask.
    pub skirt: Option<f32>,
    /// Write texture coordinates.
    pub uvs: bool,
    /// Keep only quads with a corner where this field (same region) is above 0, for a water
    /// surface masked to depth > 0.
    pub mask: Option<&'a Field>,
    /// Subtracted from world x and y before writing.
    pub origin: DVec2,
}

impl Default for GridMeshOptions<'_> {
    fn default() -> Self {
        Self {
            step: 1,
            skirt: None,
            uvs: true,
            mask: None,
            origin: DVec2::ZERO,
        }
    }
}

/// A height field seen as a grid mesh, ready to be written.
pub struct GridMesh<'a> {
    height: &'a Field,
    opts: GridMeshOptions<'a>,
    xs: Vec<u32>,
    ys: Vec<u32>,
    /// With a mask: new index + 1 of each grid vertex (0 = unused), and the kept quads.
    remap: Option<(Vec<u32>, Vec<bool>)>,
    verts: u64,
    tris: u64,
}

fn samples(n: u32, step: u32) -> Vec<u32> {
    let mut v: Vec<u32> = (0..n).step_by(step as usize).collect();
    if v.last() != Some(&(n - 1)) {
        v.push(n - 1);
    }
    v
}

impl<'a> GridMesh<'a> {
    /// Prepares the mesh of channel 0 of `height`.
    pub fn new(height: &'a Field, opts: GridMeshOptions<'a>) -> IoResult<Self> {
        if height.w() < 2 || height.h() < 2 {
            return Err(IoError::Invalid(
                "a grid mesh needs at least 2 x 2 pixels".into(),
            ));
        }
        if opts.step == 0 {
            return Err(IoError::Invalid("mesh step must be at least 1".into()));
        }
        let xs = samples(height.w(), opts.step);
        let ys = samples(height.h(), opts.step);
        let side = xs.len().max(ys.len()) as u64;
        if side > MAX_MESH_VERTS as u64 {
            return Err(IoError::TooLarge {
                what: "mesh vertices per side".into(),
                got: side,
                limit: MAX_MESH_VERTS as u64,
            });
        }
        if let Some(s) = opts.skirt
            && !(s.is_finite() && s >= 0.0)
        {
            return Err(IoError::Invalid(format!(
                "skirt depth {s} must be finite and >= 0"
            )));
        }
        let (nx, ny) = (xs.len(), ys.len());
        let mut me = Self {
            height,
            opts,
            xs,
            ys,
            remap: None,
            verts: 0,
            tris: 0,
        };
        if let Some(m) = opts.mask {
            if m.region != height.region {
                return Err(IoError::Invalid(
                    "mask region differs from the height region".into(),
                ));
            }
            let wet = |i: usize, j: usize| m.get(me.xs[i], me.ys[j], 0).is_some_and(|v| v > 0.0);
            let mut keep = vec![false; (nx - 1) * (ny - 1)];
            let mut used = vec![0u32; nx * ny];
            for j in 0..ny - 1 {
                for i in 0..nx - 1 {
                    if wet(i, j) || wet(i + 1, j) || wet(i, j + 1) || wet(i + 1, j + 1) {
                        keep[j * (nx - 1) + i] = true;
                        for (a, b) in [(i, j), (i + 1, j), (i, j + 1), (i + 1, j + 1)] {
                            used[b * nx + a] = 1;
                        }
                    }
                }
            }
            let mut next = 0u32;
            for u in used.iter_mut() {
                if *u != 0 {
                    next += 1;
                    *u = next;
                }
            }
            me.verts = next as u64;
            me.tris = 2 * keep.iter().filter(|&&k| k).count() as u64;
            me.remap = Some((used, keep));
        } else {
            me.verts = (nx * ny) as u64;
            me.tris = 2 * ((nx - 1) * (ny - 1)) as u64;
            if opts.skirt.is_some() {
                let border = 2 * (nx + ny) as u64 - 4;
                me.verts += border;
                me.tris += 2 * border;
            }
        }
        Ok(me)
    }

    /// Number of vertices written.
    pub fn vertex_count(&self) -> u64 {
        self.verts
    }

    /// Number of triangles written.
    pub fn triangle_count(&self) -> u64 {
        self.tris
    }

    fn has_skirt(&self) -> bool {
        self.opts.skirt.is_some() && self.remap.is_none()
    }

    fn grid_vertex(&self, i: usize, j: usize) -> ([f32; 3], [f32; 2]) {
        let (x, y) = (self.xs[i], self.ys[j]);
        let c = self.height.region.pixel_center(x as i64, y as i64) - self.opts.origin;
        let z = self.height.get(x, y, 0).unwrap_or(0.0);
        let u = x as f32 / (self.height.w() - 1) as f32;
        let v = y as f32 / (self.height.h() - 1) as f32;
        ([c.x as f32, c.y as f32, z], [u, v])
    }

    /// The border of the grid counter-clockwise seen from above, starting at the south-west
    /// corner.
    fn border(&self) -> Vec<(usize, usize)> {
        let (nx, ny) = (self.xs.len(), self.ys.len());
        let mut b = Vec::with_capacity(2 * (nx + ny));
        b.extend((0..nx - 1).map(|i| (i, 0)));
        b.extend((0..ny - 1).map(|j| (nx - 1, j)));
        b.extend((1..nx).rev().map(|i| (i, ny - 1)));
        b.extend((1..ny).rev().map(|j| (0, j)));
        b
    }

    /// Calls `f(position, uv)` for every vertex in index order.
    pub fn for_each_vertex(
        &self,
        mut f: impl FnMut([f32; 3], [f32; 2]) -> IoResult<()>,
    ) -> IoResult<()> {
        let nx = self.xs.len();
        for j in 0..self.ys.len() {
            for i in 0..nx {
                if let Some((used, _)) = &self.remap
                    && used[j * nx + i] == 0
                {
                    continue;
                }
                let (p, uv) = self.grid_vertex(i, j);
                f(p, uv)?;
            }
        }
        if self.has_skirt() {
            let d = self.opts.skirt.unwrap_or(0.0);
            for (i, j) in self.border() {
                let (p, uv) = self.grid_vertex(i, j);
                f([p[0], p[1], p[2] - d], uv)?;
            }
        }
        Ok(())
    }

    /// Calls `f(triangle)` with 0-based vertex indices for every triangle in order.
    pub fn for_each_triangle(&self, mut f: impl FnMut([u32; 3]) -> IoResult<()>) -> IoResult<()> {
        let (nx, ny) = (self.xs.len(), self.ys.len());
        let idx = |i: usize, j: usize| -> u32 {
            match &self.remap {
                Some((used, _)) => used[j * nx + i] - 1,
                None => (j * nx + i) as u32,
            }
        };
        for j in 0..ny - 1 {
            for i in 0..nx - 1 {
                if let Some((_, keep)) = &self.remap
                    && !keep[j * (nx - 1) + i]
                {
                    continue;
                }
                let (a, b, c, d) = (idx(i, j), idx(i + 1, j), idx(i + 1, j + 1), idx(i, j + 1));
                f([a, b, c])?;
                f([a, c, d])?;
            }
        }
        if self.has_skirt() {
            let border = self.border();
            let base = (nx * ny) as u32;
            let n = border.len();
            for k in 0..n {
                let (pi, pj) = border[k];
                let (qi, qj) = border[(k + 1) % n];
                let (p, q) = (idx(pi, pj), idx(qi, qj));
                let (ps, qs) = (base + k as u32, base + ((k + 1) % n) as u32);
                f([p, ps, qs])?;
                f([p, qs, q])?;
            }
        }
        Ok(())
    }

    /// Writes the mesh as Wavefront OBJ text (`v`, optional `vt`, `f` with 1-based indices).
    pub fn write_obj<W: Write>(&self, mut w: W) -> IoResult<()> {
        writeln!(
            w,
            "# Terrane grid mesh: {} vertices, {} triangles",
            self.verts, self.tris
        )?;
        writeln!(
            w,
            "# origin {} {} (metres, subtracted from x and y); z up",
            self.opts.origin.x, self.opts.origin.y
        )?;
        self.for_each_vertex(|p, _| Ok(writeln!(w, "v {} {} {}", p[0], p[1], p[2])?))?;
        if self.opts.uvs {
            self.for_each_vertex(|_, uv| Ok(writeln!(w, "vt {} {}", uv[0], uv[1])?))?;
        }
        let uvs = self.opts.uvs;
        self.for_each_triangle(|t| {
            let [a, b, c] = t.map(|i| i as u64 + 1);
            if uvs {
                writeln!(w, "f {a}/{a} {b}/{b} {c}/{c}")?;
            } else {
                writeln!(w, "f {a} {b} {c}")?;
            }
            Ok(())
        })?;
        w.flush()?;
        Ok(())
    }

    /// Writes the mesh as binary little-endian PLY (float x y z, optional float s t; faces as
    /// `list uchar uint vertex_indices`).
    pub fn write_ply<W: Write>(&self, mut w: W) -> IoResult<()> {
        let mut h =
            String::from("ply\nformat binary_little_endian 1.0\ncomment Terrane grid mesh, z up\n");
        h.push_str(&format!(
            "comment origin {} {}\nelement vertex {}\nproperty float x\nproperty float y\nproperty float z\n",
            self.opts.origin.x, self.opts.origin.y, self.verts
        ));
        if self.opts.uvs {
            h.push_str("property float s\nproperty float t\n");
        }
        h.push_str(&format!(
            "element face {}\nproperty list uchar uint vertex_indices\nend_header\n",
            self.tris
        ));
        w.write_all(h.as_bytes())?;
        let uvs = self.opts.uvs;
        let mut buf = [0u8; 20];
        self.for_each_vertex(|p, uv| {
            for (k, v) in p.iter().chain(uv.iter()).enumerate() {
                buf[k * 4..k * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
            w.write_all(&buf[..if uvs { 20 } else { 12 }])?;
            Ok(())
        })?;
        let mut fb = [0u8; 13];
        fb[0] = 3;
        self.for_each_triangle(|t| {
            for (k, i) in t.iter().enumerate() {
                fb[1 + k * 4..5 + k * 4].copy_from_slice(&i.to_le_bytes());
            }
            w.write_all(&fb)?;
            Ok(())
        })?;
        w.flush()?;
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::field::FieldKind;
    use crate::io::mesh_in::{TriMesh, decode_obj};
    use crate::region::Region;

    /// Reads a binary PLY written by this module (vertices with or without s t, triangle faces).
    pub(crate) fn parse_ply_mesh(b: &[u8]) -> (Vec<[f32; 5]>, Vec<[u32; 3]>, bool) {
        let end = b.windows(11).position(|w| w == b"end_header\n").unwrap() + 11;
        let head = std::str::from_utf8(&b[..end]).unwrap();
        let count = |name: &str| -> usize {
            head.lines()
                .find(|l| l.starts_with(&format!("element {name} ")))
                .unwrap()
                .rsplit(' ')
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        let (nv, nf) = (count("vertex"), count("face"));
        let uvs = head.contains("property float s");
        let vs = if uvs { 20 } else { 12 };
        let f = |o: usize| f32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let mut verts = Vec::new();
        for i in 0..nv {
            let o = end + i * vs;
            let mut v = [0.0; 5];
            for (k, x) in v.iter_mut().enumerate().take(vs / 4) {
                *x = f(o + 4 * k);
            }
            verts.push(v);
        }
        let fo = end + nv * vs;
        let mut faces = Vec::new();
        for i in 0..nf {
            let o = fo + i * 13;
            assert_eq!(b[o], 3);
            let u =
                |k: usize| u32::from_le_bytes(b[o + 1 + 4 * k..o + 5 + 4 * k].try_into().unwrap());
            faces.push([u(0), u(1), u(2)]);
        }
        assert_eq!(fo + nf * 13, b.len(), "no trailing bytes");
        (verts, faces, uvs)
    }

    fn ramp(w: u32, h: u32) -> Field {
        Field::from_fn(
            FieldKind::Height,
            Region::on_grid(10.0, 100, 200, w, h),
            |x, y, _| (x + 2 * y) as f32,
        )
    }

    fn up_area(m: &TriMesh) -> f64 {
        m.triangles
            .iter()
            .map(|t| {
                let p = t.map(|i| m.positions[i as usize]);
                let (ax, ay) = (p[1][0] - p[0][0], p[1][1] - p[0][1]);
                let (bx, by) = (p[2][0] - p[0][0], p[2][1] - p[0][1]);
                0.5 * (ax * by - ay * bx) as f64
            })
            .sum()
    }

    #[test]
    fn grid_counts_positions_and_winding() {
        let f = ramp(4, 3);
        let origin = DVec2::new(1000.0, 2000.0);
        let g = GridMesh::new(
            &f,
            GridMeshOptions {
                origin,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((g.vertex_count(), g.triangle_count()), (12, 12));
        let mut obj = Vec::new();
        g.write_obj(&mut obj).unwrap();
        let m = decode_obj(&obj).unwrap();
        assert_eq!(m.positions.len(), 12);
        assert_eq!(m.triangles.len(), 12);
        // First vertex: centre of world pixel (100, 200) at 10 m = (1005, 2005) minus origin.
        assert_eq!(m.positions[0], [5.0, 5.0, 0.0]);
        assert_eq!(m.positions[11], [35.0, 25.0, 7.0]);
        // Counter-clockwise from above: projected area equals the grid area 30 x 20.
        assert!((up_area(&m) - 600.0).abs() < 1e-6);
        let text = String::from_utf8(obj).unwrap();
        assert!(
            text.contains("vt 1 1\n") && text.contains("f 1/1 2/2 6/6\n"),
            "{text}"
        );
    }

    #[test]
    fn step_keeps_last_row_and_column() {
        let f = ramp(6, 5);
        let g = GridMesh::new(
            &f,
            GridMeshOptions {
                step: 2,
                uvs: false,
                ..Default::default()
            },
        )
        .unwrap();
        // xs = 0 2 4 5, ys = 0 2 4.
        assert_eq!(g.vertex_count(), 12);
        let mut ply = Vec::new();
        g.write_ply(&mut ply).unwrap();
        let (v, faces, uvs) = parse_ply_mesh(&ply);
        assert!(!uvs);
        assert_eq!(v.len(), 12);
        assert_eq!(faces.len(), 12);
        assert_eq!(&v[3][..3], &[55.0 + 1000.0, 2005.0, 5.0]);
        assert!(
            GridMesh::new(
                &f,
                GridMeshOptions {
                    step: 0,
                    ..Default::default()
                }
            )
            .is_err()
        );
        let tiny = ramp(1, 4);
        assert!(GridMesh::new(&tiny, GridMeshOptions::default()).is_err());
    }

    #[test]
    fn skirt_faces_outward_and_hangs_below() {
        let f = Field::filled(FieldKind::Height, Region::on_grid(1.0, 0, 0, 3, 3), 10.0);
        let g = GridMesh::new(
            &f,
            GridMeshOptions {
                skirt: Some(4.0),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((g.vertex_count(), g.triangle_count()), (9 + 8, 8 + 16));
        let mut obj = Vec::new();
        g.write_obj(&mut obj).unwrap();
        let m = decode_obj(&obj).unwrap();
        assert_eq!(m.positions.len(), 17);
        assert!(m.positions[9..].iter().all(|p| p[2] == 6.0));
        // Closed except the bottom: the divergence volume of top + skirt + an implied bottom at
        // z = 6 is 2 x 2 x 4 = 16; without the bottom face the sum is the top's contribution.
        // Check the skirt normals point away from the centre instead.
        let centre = [1.5f32, 1.5];
        for t in &m.triangles[8..] {
            let p = t.map(|i| m.positions[i as usize]);
            let u = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
            let v = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2]];
            let mid = [
                (p[0][0] + p[1][0] + p[2][0]) / 3.0 - centre[0],
                (p[0][1] + p[1][1] + p[2][1]) / 3.0 - centre[1],
            ];
            assert!(
                n[0] * mid[0] + n[1] * mid[1] > 0.0,
                "skirt triangle {t:?} faces inward"
            );
        }
        assert!(
            GridMesh::new(
                &f,
                GridMeshOptions {
                    skirt: Some(f32::NAN),
                    ..Default::default()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn water_mask_keeps_wet_quads_only() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let surf = Field::filled(FieldKind::Height, r, 5.0);
        // Depth > 0 only at pixel (0, 0).
        let depth = Field::from_fn(FieldKind::Scalar, r, |x, y, _| {
            if x == 0 && y == 0 { 0.5 } else { 0.0 }
        });
        let g = GridMesh::new(
            &surf,
            GridMeshOptions {
                mask: Some(&depth),
                skirt: Some(1.0),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((g.vertex_count(), g.triangle_count()), (4, 2));
        let mut ply = Vec::new();
        g.write_ply(&mut ply).unwrap();
        let (v, faces, uvs) = parse_ply_mesh(&ply);
        assert!(uvs);
        assert_eq!(faces, vec![[0, 1, 3], [0, 3, 2]]);
        assert_eq!(v[3], [1.5, 1.5, 5.0, 1.0 / 3.0, 1.0 / 3.0]);
        let other = Field::filled(FieldKind::Scalar, Region::on_grid(1.0, 1, 0, 4, 4), 1.0);
        assert!(
            GridMesh::new(
                &surf,
                GridMeshOptions {
                    mask: Some(&other),
                    ..Default::default()
                }
            )
            .is_err()
        );
        let dry = Field::filled(FieldKind::Scalar, r, 0.0);
        let g = GridMesh::new(
            &surf,
            GridMeshOptions {
                mask: Some(&dry),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((g.vertex_count(), g.triangle_count()), (0, 0));
    }

    #[test]
    fn mesh_side_limit() {
        let f = Field::new(
            FieldKind::Height,
            Region::on_grid(1.0, 0, 0, MAX_MESH_VERTS + 1, 2),
        );
        assert!(matches!(
            GridMesh::new(&f, GridMeshOptions::default()),
            Err(IoError::TooLarge { .. })
        ));
        assert!(
            GridMesh::new(
                &f,
                GridMeshOptions {
                    step: 2,
                    ..Default::default()
                }
            )
            .is_ok()
        );
    }
}
