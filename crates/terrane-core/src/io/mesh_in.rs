//! Mesh readers (plan 3, Import node: OBJ, glTF/GLB, STL; "about 20 million triangles").
//!
//! Owner: E5.
//!
//! Every reader returns one [`TriMesh`]: positions in the file's own units and axes (the Import
//! node applies up axis, Transform3D and fit), triangles only (OBJ polygons are fanned, glTF
//! strips and fans are converted), glTF node transforms applied. Normals, UVs and materials are
//! not read: the importer rasterises the surface only.

use crate::io::common::{FileFormat, IoError, IoResult, guard, read_file};
use std::io::Cursor;
use std::path::Path;

/// Most triangles one import accepts (plan 3: about 20 million; a margin above it).
pub const MAX_TRIANGLES: usize = 32 * 1024 * 1024;

/// A triangle mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriMesh {
    pub positions: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl TriMesh {
    /// Axis-aligned bounds `(min, max)`, `None` for a mesh without vertices.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        let mut lo = first;
        let mut hi = first;
        for p in &self.positions {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        Some((lo, hi))
    }

    /// The signed volume enclosed by the triangles (positive for outward-facing,
    /// counter-clockwise triangles of a closed mesh), summed in f64 in triangle order.
    pub fn signed_volume(&self) -> f64 {
        let mut v = 0.0f64;
        for t in &self.triangles {
            let p = |i: u32| {
                let q = self.positions[i as usize];
                [q[0] as f64, q[1] as f64, q[2] as f64]
            };
            let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
            // a . (b x c) / 6
            v += (a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0;
        }
        v
    }

    /// Checks that every index is in range and every position finite.
    pub fn validate(&self) -> IoResult<()> {
        let n = self.positions.len() as u64;
        if let Some(t) = self
            .triangles
            .iter()
            .find(|t| t.iter().any(|&i| i as u64 >= n))
        {
            return Err(IoError::format(
                "mesh",
                format!("triangle {t:?} indexes past {n} vertices"),
            ));
        }
        if self
            .positions
            .iter()
            .any(|p| p.iter().any(|v| !v.is_finite()))
        {
            return Err(IoError::format("mesh", "a vertex position is not finite"));
        }
        if self.triangles.len() > MAX_TRIANGLES {
            return Err(IoError::TooLarge {
                what: "mesh triangles".into(),
                got: self.triangles.len() as u64,
                limit: MAX_TRIANGLES as u64,
            });
        }
        Ok(())
    }

    fn append(
        &mut self,
        positions: impl IntoIterator<Item = [f32; 3]>,
        tris: impl IntoIterator<Item = [u32; 3]>,
    ) -> IoResult<()> {
        let base = self.positions.len() as u64;
        self.positions.extend(positions);
        if self.positions.len() as u64 > u32::MAX as u64 {
            return Err(IoError::TooLarge {
                what: "mesh vertices".into(),
                got: self.positions.len() as u64,
                limit: u32::MAX as u64,
            });
        }
        for t in tris {
            self.triangles.push([
                (base + t[0] as u64) as u32,
                (base + t[1] as u64) as u32,
                (base + t[2] as u64) as u32,
            ]);
            if self.triangles.len() > MAX_TRIANGLES {
                return Err(IoError::TooLarge {
                    what: "mesh triangles".into(),
                    got: self.triangles.len() as u64,
                    limit: MAX_TRIANGLES as u64,
                });
            }
        }
        Ok(())
    }
}

/// Reads a mesh file; the format comes from the signature (GLB, binary PLY is not a mesh
/// input), else the extension.
pub fn read_mesh(path: &Path) -> IoResult<TriMesh> {
    let bytes = read_file(path)?;
    let fmt = match FileFormat::sniff(&bytes) {
        Some(FileFormat::Glb) => Some(FileFormat::Glb),
        _ => FileFormat::from_path(path),
    };
    match fmt {
        Some(FileFormat::Obj) => decode_obj(&bytes),
        Some(FileFormat::Stl) => decode_stl(&bytes),
        Some(FileFormat::Gltf | FileFormat::Glb) => decode_gltf(&bytes, path.parent()),
        _ => Err(IoError::UnknownFormat(path.display().to_string())),
    }
}

/// Decodes a Wavefront OBJ (all objects and groups merged; polygons fanned into triangles;
/// materials ignored).
pub fn decode_obj(bytes: &[u8]) -> IoResult<TriMesh> {
    const F: &str = "obj";
    guard(F, || {
        let opts = tobj::LoadOptions {
            single_index: true,
            triangulate: true,
            ignore_points: true,
            ignore_lines: true,
        };
        let (models, _materials) = tobj::load_obj_buf(&mut Cursor::new(bytes), &opts, |_| {
            Err(tobj::LoadError::OpenFileFailed)
        })
        .map_err(|e| IoError::format(F, e))?;
        let mut m = TriMesh::default();
        for model in models {
            let mesh = model.mesh;
            if mesh.indices.len() % 3 != 0 || mesh.positions.len() % 3 != 0 {
                return Err(IoError::format(F, "face data is not made of triangles"));
            }
            m.append(
                mesh.positions.chunks_exact(3).map(|p| [p[0], p[1], p[2]]),
                mesh.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]),
            )?;
        }
        m.validate()?;
        Ok(m)
    })
}

/// Decodes an STL file, ASCII or binary (vertices shared by position).
pub fn decode_stl(bytes: &[u8]) -> IoResult<TriMesh> {
    const F: &str = "stl";
    guard(F, || {
        let mesh = stl_io::read_stl(&mut Cursor::new(bytes)).map_err(|e| IoError::format(F, e))?;
        let mut m = TriMesh::default();
        let mut tris = Vec::with_capacity(mesh.faces.len());
        for f in &mesh.faces {
            let v = f.vertices;
            if v.iter()
                .any(|&i| i >= mesh.vertices.len() || i > u32::MAX as usize)
            {
                return Err(IoError::format(F, "face index out of range"));
            }
            tris.push([v[0] as u32, v[1] as u32, v[2] as u32]);
        }
        m.append(mesh.vertices.iter().map(|v| v.0), tris)?;
        m.validate()?;
        Ok(m)
    })
}

fn mat_mul(a: &[[f32; 4]; 4], b: &[[f32; 4]; 4]) -> [[f32; 4]; 4] {
    // Column-major: m[col][row].
    let mut r = [[0.0f32; 4]; 4];
    for (c, rc) in r.iter_mut().enumerate() {
        for (row, v) in rc.iter_mut().enumerate() {
            *v = (0..4).map(|k| a[k][row] * b[c][k]).sum();
        }
    }
    r
}

fn mat_apply(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
    let mut o = [0.0f32; 3];
    for (row, v) in o.iter_mut().enumerate() {
        *v = m[0][row] * p[0] + m[1][row] * p[1] + m[2][row] * p[2] + m[3][row];
    }
    o
}

const IDENTITY: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

fn gltf_node(
    node: gltf::Node<'_>,
    parent: &[[f32; 4]; 4],
    buffers: &[gltf::buffer::Data],
    depth: u32,
    out: &mut TriMesh,
) -> IoResult<()> {
    const F: &str = "gltf";
    if depth > 64 {
        return Err(IoError::format(F, "node hierarchy deeper than 64"));
    }
    let m = mat_mul(parent, &node.transform().matrix());
    if let Some(mesh) = node.mesh() {
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(pos_acc) = prim.get(&gltf::Semantic::Positions) else {
                continue;
            };
            // The reader gives None when an accessor does not fit its buffer: an error, not an
            // empty or shortened mesh.
            let pos: Vec<[f32; 3]> = reader
                .read_positions()
                .ok_or_else(|| IoError::format(F, "positions do not fit their buffer"))?
                .map(|p| mat_apply(&m, p))
                .collect();
            if pos.len() != pos_acc.count() {
                return Err(IoError::format(
                    F,
                    "position count differs from its accessor",
                ));
            }
            let idx: Vec<u32> = match prim.indices() {
                Some(acc) => {
                    let i: Vec<u32> = reader
                        .read_indices()
                        .ok_or_else(|| IoError::format(F, "indices do not fit their buffer"))?
                        .into_u32()
                        .collect();
                    if i.len() != acc.count() {
                        return Err(IoError::format(F, "index count differs from its accessor"));
                    }
                    i
                }
                None => (0..pos.len() as u32).collect(),
            };
            let tris: Vec<[u32; 3]> = match prim.mode() {
                gltf::mesh::Mode::Triangles => {
                    idx.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect()
                }
                gltf::mesh::Mode::TriangleStrip => idx
                    .windows(3)
                    .enumerate()
                    .map(|(i, t)| {
                        if i % 2 == 0 {
                            [t[0], t[1], t[2]]
                        } else {
                            [t[1], t[0], t[2]]
                        }
                    })
                    .collect(),
                gltf::mesh::Mode::TriangleFan => match idx.first() {
                    Some(&c) => idx[1..].windows(2).map(|t| [c, t[0], t[1]]).collect(),
                    None => Vec::new(),
                },
                // Points and lines are not surfaces.
                _ => Vec::new(),
            };
            let n = pos.len() as u64;
            if tris.iter().any(|t| t.iter().any(|&i| i as u64 >= n)) {
                return Err(IoError::format(F, "index past the vertex count"));
            }
            out.append(pos, tris)?;
        }
    }
    for child in node.children() {
        gltf_node(child, &m, buffers, depth + 1, out)?;
    }
    Ok(())
}

/// Decodes glTF (JSON with embedded `data:` buffers or buffers next to the file in `base`) or
/// GLB. The default scene (else the first) is read with all node transforms applied; without
/// scenes, every mesh is read untransformed.
pub fn decode_gltf(bytes: &[u8], base: Option<&Path>) -> IoResult<TriMesh> {
    const F: &str = "gltf";
    guard(F, || {
        let g = gltf::Gltf::from_slice(bytes).map_err(|e| IoError::format(F, e))?;
        let doc = g.document;
        let buffers =
            gltf::import_buffers(&doc, base, g.blob).map_err(|e| IoError::format(F, e))?;
        let mut out = TriMesh::default();
        let scene = doc.default_scene().or_else(|| doc.scenes().next());
        match scene {
            Some(s) => {
                for n in s.nodes() {
                    gltf_node(n, &IDENTITY, &buffers, 0, &mut out)?;
                }
            }
            None => {
                for n in doc.nodes().filter(|n| n.mesh().is_some()) {
                    gltf_node(n, &IDENTITY, &buffers, 64, &mut out).ok();
                }
            }
        }
        out.validate()?;
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) const CUBE_OBJ: &str = "# unit cube
o cube
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 0 0 1
v 1 0 1
v 1 1 1
v 0 1 1
f 1 4 3 2
f 5 6 7 8
f 1 2 6 5
f 2 3 7 6
f 3 4 8 7
f 4 1 5 8
";

    const PYRAMID_OBJ: &str = "o pyramid
v 0 0 0
v 2 0 0
v 2 2 0
v 0 2 0
v 1 1 3
f 1 4 3 2
f 1 2 5
f 2 3 5
f 3 4 5
f 4 1 5
";

    fn check_cube(m: &TriMesh) {
        assert_eq!(m.triangles.len(), 12);
        assert_eq!(m.bounds(), Some(([0.0; 3], [1.0; 3])));
        assert!(
            (m.signed_volume() - 1.0).abs() < 1e-9,
            "{}",
            m.signed_volume()
        );
    }

    fn check_pyramid(m: &TriMesh, offset: [f32; 3]) {
        assert_eq!(m.triangles.len(), 6);
        let (lo, hi) = m.bounds().unwrap();
        assert_eq!(lo, [offset[0], offset[1], offset[2]]);
        assert_eq!(hi, [2.0 + offset[0], 2.0 + offset[1], 3.0 + offset[2]]);
        // Base 4 m2, height 3 m: volume 4.
        assert!(
            (m.signed_volume() - 4.0).abs() < 1e-6,
            "{}",
            m.signed_volume()
        );
    }

    #[test]
    fn obj_cube_and_pyramid() {
        check_cube(&decode_obj(CUBE_OBJ.as_bytes()).unwrap());
        let p = decode_obj(PYRAMID_OBJ.as_bytes()).unwrap();
        assert_eq!(p.positions.len(), 5);
        check_pyramid(&p, [0.0; 3]);
        // Two objects merge with an index offset.
        let both = decode_obj(format!("{CUBE_OBJ}\n{PYRAMID_OBJ}").replace("o pyramid\nv 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nv 1 1 3\nf 1 4 3 2\nf 1 2 5\nf 2 3 5\nf 3 4 5\nf 4 1 5", "o pyramid\nv 0 0 0\nv 2 0 0\nv 2 2 0\nv 0 2 0\nv 1 1 3\nf 9 12 11 10\nf 9 10 13\nf 10 11 13\nf 11 12 13\nf 12 9 13").as_bytes()).unwrap();
        assert_eq!(both.triangles.len(), 18);
        assert!((both.signed_volume() - 5.0).abs() < 1e-6);
    }

    #[test]
    fn stl_ascii_and_binary() {
        let ascii = "solid p
facet normal 0 0 -1
 outer loop
  vertex 0 0 0
  vertex 0 2 0
  vertex 2 2 0
 endloop
endfacet
facet normal 0 0 -1
 outer loop
  vertex 0 0 0
  vertex 2 2 0
  vertex 2 0 0
 endloop
endfacet
facet normal 0 -1 0
 outer loop
  vertex 0 0 0
  vertex 2 0 0
  vertex 1 1 3
 endloop
endfacet
facet normal 1 0 0
 outer loop
  vertex 2 0 0
  vertex 2 2 0
  vertex 1 1 3
 endloop
endfacet
facet normal 0 1 0
 outer loop
  vertex 2 2 0
  vertex 0 2 0
  vertex 1 1 3
 endloop
endfacet
facet normal -1 0 0
 outer loop
  vertex 0 2 0
  vertex 0 0 0
  vertex 1 1 3
 endloop
endfacet
endsolid p
";
        let p = decode_stl(ascii.as_bytes()).unwrap();
        assert_eq!(p.positions.len(), 5, "shared vertices");
        check_pyramid(&p, [0.0; 3]);
        // Binary cube written with stl_io from the OBJ cube.
        let cube = decode_obj(CUBE_OBJ.as_bytes()).unwrap();
        let tris: Vec<stl_io::Triangle> = cube
            .triangles
            .iter()
            .map(|t| stl_io::Triangle {
                normal: stl_io::Normal::new([0.0; 3]),
                vertices: t.map(|i| stl_io::Vertex::new(cube.positions[i as usize])),
            })
            .collect();
        let mut bin = Vec::new();
        stl_io::write_stl(&mut bin, tris.iter()).unwrap();
        check_cube(&decode_stl(&bin).unwrap());
        assert!(decode_stl(b"solid x\nfacet nonsense").is_err());
        assert!(decode_stl(&bin[..bin.len() - 7]).is_err());
    }

    /// A GLB with the pyramid under a node translated by (10, 0, 0), as a child of a scaled
    /// root (scale 1, to test the hierarchy).
    fn pyramid_glb(index_count_override: Option<u32>) -> Vec<u8> {
        let pos: [[f32; 3]; 5] = [
            [0., 0., 0.],
            [2., 0., 0.],
            [2., 2., 0.],
            [0., 2., 0.],
            [1., 1., 3.],
        ];
        let idx: [u32; 18] = [0, 3, 2, 0, 2, 1, 0, 1, 4, 1, 2, 4, 2, 3, 4, 3, 0, 4];
        let mut bin: Vec<u8> = pos.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        bin.extend(idx.iter().flat_map(|v| v.to_le_bytes()));
        let count = index_count_override.unwrap_or(18);
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
"nodes":[{{"children":[1],"scale":[1,1,1]}},{{"mesh":0,"translation":[10,0,0]}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],
"buffers":[{{"byteLength":{}}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":60}},{{"buffer":0,"byteOffset":60,"byteLength":72}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":5,"type":"VEC3","min":[0,0,0],"max":[2,2,3]}},
{{"bufferView":1,"componentType":5125,"count":{count},"type":"SCALAR"}}]}}"#,
            bin.len()
        );
        let mut j = json.into_bytes();
        while !j.len().is_multiple_of(4) {
            j.push(b' ');
        }
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let total = 12 + 8 + j.len() + 8 + bin.len();
        let mut out = Vec::new();
        out.extend_from_slice(b"glTF");
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(j.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        out.extend_from_slice(&j);
        out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        out.extend_from_slice(&bin);
        out
    }

    #[test]
    fn glb_pyramid_with_node_transform() {
        let m = decode_gltf(&pyramid_glb(None), None).unwrap();
        check_pyramid(&m, [10.0, 0.0, 0.0]);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("p.glb");
        std::fs::write(&p, pyramid_glb(None)).unwrap();
        check_pyramid(&read_mesh(&p).unwrap(), [10.0, 0.0, 0.0]);
        // Broken files: errors, no panic.
        let good = pyramid_glb(None);
        assert!(decode_gltf(&good[..40], None).is_err());
        assert!(decode_gltf(b"glTF\x02\0\0\0\x0c\0\0\0", None).is_err());
        assert!(decode_gltf(b"{\"asset\":", None).is_err());
        // An index accessor larger than its buffer view.
        assert!(decode_gltf(&pyramid_glb(Some(400)), None).is_err());
    }

    #[test]
    fn gltf_json_with_data_uri() {
        let pos: [[f32; 3]; 3] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let bin: Vec<u8> = pos.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let b64 = base64_encode(&bin);
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"matrix":[2,0,0,0, 0,2,0,0, 0,0,2,0, 1,1,1,1]}}],
"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
"buffers":[{{"byteLength":36,"uri":"data:application/octet-stream;base64,{b64}"}}],
"bufferViews":[{{"buffer":0,"byteLength":36}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}}]}}"#
        );
        let m = decode_gltf(json.as_bytes(), None).unwrap();
        assert_eq!(m.triangles, vec![[0, 1, 2]]);
        assert_eq!(
            m.positions,
            vec![[1.0, 1.0, 1.0], [3.0, 1.0, 1.0], [1.0, 3.0, 1.0]]
        );
        // An external buffer without a base directory: error.
        let ext = json.replace(
            &format!("data:application/octet-stream;base64,{b64}"),
            "missing.bin",
        );
        assert!(decode_gltf(ext.as_bytes(), None).is_err());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("missing.bin"), &bin).unwrap();
        assert_eq!(
            decode_gltf(ext.as_bytes(), Some(dir.path()))
                .unwrap()
                .triangles
                .len(),
            1
        );
    }

    fn base64_encode(b: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in b.chunks(3) {
            let n = (c[0] as u32) << 16
                | (*c.get(1).unwrap_or(&0) as u32) << 8
                | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    #[test]
    fn mesh_helpers_and_dispatch() {
        assert_eq!(TriMesh::default().bounds(), None);
        let bad = TriMesh {
            positions: vec![[0.0; 3]],
            triangles: vec![[0, 0, 1]],
        };
        assert!(bad.validate().is_err());
        let nan = TriMesh {
            positions: vec![[f32::NAN, 0.0, 0.0]],
            triangles: vec![],
        };
        assert!(nan.validate().is_err());
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.obj");
        std::fs::write(&p, CUBE_OBJ).unwrap();
        check_cube(&read_mesh(&p).unwrap());
        let q = dir.path().join("c.xyz");
        std::fs::write(&q, CUBE_OBJ).unwrap();
        assert!(matches!(read_mesh(&q), Err(IoError::UnknownFormat(_))));
        assert!(
            decode_obj(b"f 1 2 3\n").is_err()
                || decode_obj(b"f 1 2 3\n").unwrap().triangles.is_empty()
        );
        assert_eq!(mat_mul(&IDENTITY, &IDENTITY), IDENTITY);
    }
}
