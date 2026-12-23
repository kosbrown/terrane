//! Binary glTF 2.0 (`.glb`) writer for terrain meshes (plan 5 "Formats", package HL10).
//!
//! Owner: HL10.
//!
//! Follows the glTF 2.0 specification (Khronos, 2021), sections 3.7 (meshes), 3.9 (materials),
//! 4.4 (GLB file format). The JSON is built with the `gltf-json` types of the `gltf` crate and
//! the container with `gltf::binary::Glb`, so the reader of the same crate accepts it.
//!
//! Axes: glTF is y up, right-handed, metres. A [`TerrainMesh`] is z up (x east, y north), so a
//! point `(x, y, z)` is written as `(x, z, -y)`: north is -z, a proper rotation, so the
//! counter-clockwise winding (seen from above) stays front-facing. Texture coordinates: glTF puts
//! `v = 0` at the top (north) row of the image, so `v` becomes `1 - v`.
//!
//! Layout: one buffer (the BIN chunk), one mesh with one primitive per [`MeshPart`] (POSITION,
//! NORMAL, TEXCOORD_0, u32 indices), one material (rough, not metallic; with a base colour
//! texture when a PNG is given), one node, one scene.

use crate::io::common::{IoError, IoResult};
use crate::io::mesh_adaptive::{MeshPart, TerrainMesh};
use gltf::json;
use json::validation::Checked::Valid;
use json::validation::USize64;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Write;

/// The generator string of the `asset` object.
pub const GENERATOR: &str = "Terrane";
/// Base colour of an untextured terrain (linear RGB): a neutral grey, so lighting reads well.
const UNTEXTURED_BASE_COLOR: [f32; 4] = [0.6, 0.6, 0.6, 1.0];
/// Terrain is a dielectric, rough surface (glTF 2.0, 3.9.2: metallic 0, roughness 1).
const TERRAIN_METALLIC: f32 = 0.0;
const TERRAIN_ROUGHNESS: f32 = 1.0;
/// Size of the GLB header (12 bytes) and of two chunk headers (8 bytes each).
const GLB_OVERHEAD_BYTES: u64 = 12 + 8 + 8;

/// Writes `mesh` as a binary glTF file. `texture_png`, when given, is a PNG image (north row
/// first) that becomes the base colour of the material.
pub fn write_glb<W: Write>(w: W, mesh: &TerrainMesh, texture_png: Option<&[u8]>) -> IoResult<()> {
    let mut doc = Document::default();
    let material = doc.material(texture_png);
    let primitives = mesh
        .parts
        .iter()
        .map(|p| doc.primitive(p, material))
        .collect::<IoResult<Vec<_>>>()?;
    doc.finish(primitives);
    doc.write(w)
}

/// A glTF document under construction: the JSON root and the BIN chunk.
#[derive(Default)]
struct Document {
    root: json::Root,
    bin: Vec<u8>,
}

impl Document {
    /// Appends `bytes` to the BIN chunk (aligned to 4 bytes) as a buffer view.
    fn view(
        &mut self,
        bytes: &[u8],
        target: Option<json::buffer::Target>,
    ) -> json::Index<json::buffer::View> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        self.root.push(json::buffer::View {
            buffer: json::Index::new(0),
            byte_length: USize64::from(bytes.len()),
            byte_offset: Some(USize64::from(offset)),
            byte_stride: None,
            extensions: Default::default(),
            extras: Default::default(),
            name: None,
            target: target.map(Valid),
        })
    }

    /// An accessor of `count` elements over a new buffer view of `bytes`.
    fn accessor(
        &mut self,
        bytes: &[u8],
        count: usize,
        layout: (json::accessor::ComponentType, json::accessor::Type),
        target: json::buffer::Target,
        bounds: Option<([f32; 3], [f32; 3])>,
    ) -> json::Index<json::Accessor> {
        let view = self.view(bytes, Some(target));
        self.root.push(json::Accessor {
            buffer_view: Some(view),
            byte_offset: None,
            count: USize64::from(count),
            component_type: Valid(json::accessor::GenericComponentType(layout.0)),
            extensions: Default::default(),
            extras: Default::default(),
            type_: Valid(layout.1),
            min: bounds.map(|b| json::Value::from(b.0.to_vec())),
            max: bounds.map(|b| json::Value::from(b.1.to_vec())),
            name: None,
            normalized: false,
            sparse: None,
        })
    }

    /// The terrain material, textured when `texture_png` is given.
    fn material(&mut self, texture_png: Option<&[u8]>) -> json::Index<json::Material> {
        let base_color_texture = texture_png.map(|png| self.texture(png));
        let base_color_factor = if base_color_texture.is_some() {
            [1.0; 4]
        } else {
            UNTEXTURED_BASE_COLOR
        };
        self.root.push(json::Material {
            name: Some("terrain".into()),
            pbr_metallic_roughness: json::material::PbrMetallicRoughness {
                base_color_factor: json::material::PbrBaseColorFactor(base_color_factor),
                base_color_texture,
                metallic_factor: json::material::StrengthFactor(TERRAIN_METALLIC),
                roughness_factor: json::material::StrengthFactor(TERRAIN_ROUGHNESS),
                ..Default::default()
            },
            ..Default::default()
        })
    }

    /// An embedded PNG with a linear, clamped sampler.
    fn texture(&mut self, png: &[u8]) -> json::texture::Info {
        let view = self.view(png, None);
        let source = self.root.push(json::Image {
            buffer_view: Some(view),
            mime_type: Some(json::image::MimeType("image/png".into())),
            name: None,
            uri: None,
            extensions: Default::default(),
            extras: Default::default(),
        });
        let sampler = self.root.push(json::texture::Sampler {
            mag_filter: Some(Valid(json::texture::MagFilter::Linear)),
            min_filter: Some(Valid(json::texture::MinFilter::LinearMipmapLinear)),
            wrap_s: Valid(json::texture::WrappingMode::ClampToEdge),
            wrap_t: Valid(json::texture::WrappingMode::ClampToEdge),
            ..Default::default()
        });
        let texture = self.root.push(json::Texture {
            sampler: Some(sampler),
            source,
            name: None,
            extensions: Default::default(),
            extras: Default::default(),
        });
        json::texture::Info {
            index: texture,
            tex_coord: 0,
            extensions: Default::default(),
            extras: Default::default(),
        }
    }

    /// The primitive of one mesh part, in glTF axes.
    fn primitive(
        &mut self,
        part: &MeshPart,
        material: json::Index<json::Material>,
    ) -> IoResult<json::mesh::Primitive> {
        use json::accessor::{ComponentType as C, Type as T};
        use json::buffer::Target::{ArrayBuffer, ElementArrayBuffer};
        check_part(part)?;
        let positions: Vec<[f32; 3]> = part.positions.iter().map(|&p| y_up(p)).collect();
        let normals: Vec<[f32; 3]> = part.normals.iter().map(|&n| y_up(n)).collect();
        let uvs: Vec<[f32; 2]> = part.uvs.iter().map(|t| [t[0], 1.0 - t[1]]).collect();
        let n = positions.len();
        let bounds = bounds(&positions);
        let pos = self.accessor(
            &f32_bytes(&positions),
            n,
            (C::F32, T::Vec3),
            ArrayBuffer,
            bounds,
        );
        let nor = self.accessor(
            &f32_bytes(&normals),
            n,
            (C::F32, T::Vec3),
            ArrayBuffer,
            None,
        );
        let tex = self.accessor(&f32_bytes(&uvs), n, (C::F32, T::Vec2), ArrayBuffer, None);
        let index_bytes: Vec<u8> = part.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let indices = self.accessor(
            &index_bytes,
            part.indices.len(),
            (C::U32, T::Scalar),
            ElementArrayBuffer,
            None,
        );
        let attributes = BTreeMap::from([
            (Valid(json::mesh::Semantic::Positions), pos),
            (Valid(json::mesh::Semantic::Normals), nor),
            (Valid(json::mesh::Semantic::TexCoords(0)), tex),
        ]);
        Ok(json::mesh::Primitive {
            attributes,
            extensions: Default::default(),
            extras: Default::default(),
            indices: Some(indices),
            material: Some(material),
            mode: Valid(json::mesh::Mode::Triangles),
            targets: None,
        })
    }

    /// Adds the buffer, the mesh, its node and the scene.
    fn finish(&mut self, primitives: Vec<json::mesh::Primitive>) {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        self.root.asset.generator = Some(GENERATOR.into());
        self.root.push(json::Buffer {
            byte_length: USize64::from(self.bin.len()),
            extensions: Default::default(),
            extras: Default::default(),
            name: None,
            uri: None,
        });
        let mesh = self.root.push(json::Mesh {
            extensions: Default::default(),
            extras: Default::default(),
            name: Some("terrain".into()),
            primitives,
            weights: None,
        });
        let node = self.root.push(json::Node {
            mesh: Some(mesh),
            name: Some("terrain".into()),
            ..Default::default()
        });
        let scene = self.root.push(json::Scene {
            extensions: Default::default(),
            extras: Default::default(),
            name: Some("terrain".into()),
            nodes: vec![node],
        });
        self.root.scene = Some(scene);
    }

    /// Writes the GLB container.
    fn write<W: Write>(self, w: W) -> IoResult<()> {
        let text = json::serialize::to_vec(&self.root).map_err(|e| IoError::format("glb", e))?;
        let total =
            GLB_OVERHEAD_BYTES + (text.len() as u64).next_multiple_of(4) + self.bin.len() as u64;
        let length = u32::try_from(total).map_err(|_| IoError::TooLarge {
            what: "GLB file bytes".into(),
            got: total,
            limit: u64::from(u32::MAX),
        })?;
        let glb = gltf::binary::Glb {
            header: gltf::binary::Header {
                magic: *b"glTF",
                version: 2,
                length,
            },
            json: Cow::Owned(text),
            bin: Some(Cow::Owned(self.bin)),
        };
        glb.to_writer(w).map_err(|e| IoError::format("glb", e))
    }
}

/// A z-up point or direction in glTF's y-up axes.
fn y_up(p: [f32; 3]) -> [f32; 3] {
    [p[0], p[2], -p[1]]
}

fn bounds(points: &[[f32; 3]]) -> Option<([f32; 3], [f32; 3])> {
    let first = *points.first()?;
    Some(points.iter().fold((first, first), |(lo, hi), p| {
        (
            [lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])],
            [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])],
        )
    }))
}

fn f32_bytes<const N: usize>(values: &[[f32; N]]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| v.iter().flat_map(|c| c.to_le_bytes()))
        .collect()
}

fn check_part(part: &MeshPart) -> IoResult<()> {
    let n = part.positions.len();
    let indices_ok =
        part.indices.len().is_multiple_of(3) && part.indices.iter().all(|&i| (i as usize) < n);
    if part.normals.len() != n || part.uvs.len() != n || !indices_ok || n == 0 {
        return Err(IoError::Invalid(format!(
            "mesh part `{}`: {} positions, {} normals, {} uvs, {} indices",
            part.name,
            n,
            part.normals.len(),
            part.uvs.len(),
            part.indices.len()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> TerrainMesh {
        TerrainMesh {
            parts: vec![MeshPart {
                name: "tile_0_0".into(),
                positions: vec![
                    [0.0, 0.0, 1.0],
                    [2.0, 0.0, 1.0],
                    [2.0, 3.0, 4.0],
                    [0.0, 3.0, 1.0],
                ],
                normals: vec![[0.0, 0.0, 1.0]; 4],
                uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                indices: vec![0, 1, 2, 0, 2, 3],
            }],
            origin: [0.0, 0.0],
        }
    }

    fn read(bytes: &[u8]) -> (gltf::Document, Vec<gltf::buffer::Data>) {
        let g = gltf::Gltf::from_slice(bytes).unwrap();
        let buffers = gltf::import_buffers(&g.document, None, g.blob.clone()).unwrap();
        (g.document, buffers)
    }

    #[test]
    fn the_gltf_reader_reads_positions_in_y_up_axes_and_flipped_v() {
        let mut out = Vec::new();
        write_glb(&mut out, &square(), None).unwrap();
        assert_eq!(&out[..4], b"glTF");
        assert_eq!(
            u32::from_le_bytes(out[8..12].try_into().unwrap()) as usize,
            out.len()
        );
        let (doc, buffers) = read(&out);
        let prim = doc.meshes().next().unwrap().primitives().next().unwrap();
        let r = prim.reader(|b| Some(&buffers[b.index()]));
        let p: Vec<[f32; 3]> = r.read_positions().unwrap().collect();
        assert_eq!(p[2], [2.0, 4.0, -3.0]);
        let n: Vec<[f32; 3]> = r.read_normals().unwrap().collect();
        assert_eq!(n[0], [0.0, 1.0, 0.0]);
        let t: Vec<[f32; 2]> = r.read_tex_coords(0).unwrap().into_f32().collect();
        assert_eq!(t[0], [0.0, 1.0]);
        let i: Vec<u32> = r.read_indices().unwrap().into_u32().collect();
        assert_eq!(i, vec![0, 1, 2, 0, 2, 3]);
        let m = prim.material().pbr_metallic_roughness();
        assert_eq!((m.metallic_factor(), m.roughness_factor()), (0.0, 1.0));
        assert!(m.base_color_texture().is_none());
    }

    #[test]
    fn a_texture_is_embedded_as_png() {
        let png = [0x89, b'P', b'N', b'G', 1, 2, 3];
        let mut out = Vec::new();
        write_glb(&mut out, &square(), Some(&png)).unwrap();
        let (doc, buffers) = read(&out);
        let info = doc.materials().next().unwrap().pbr_metallic_roughness();
        let tex = info.base_color_texture().unwrap().texture();
        match tex.source().source() {
            gltf::image::Source::View { view, mime_type } => {
                assert_eq!(mime_type, "image/png");
                let b = &buffers[view.buffer().index()];
                assert_eq!(&b[view.offset()..view.offset() + view.length()], &png);
            }
            other => panic!("not embedded: {other:?}"),
        }
    }

    #[test]
    fn the_same_mesh_gives_the_same_bytes() {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        write_glb(&mut a, &square(), None).unwrap();
        write_glb(&mut b, &square(), None).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn inconsistent_parts_are_refused() {
        let mut m = square();
        m.parts[0].indices.push(9);
        assert!(write_glb(Vec::new(), &m, None).is_err());
        let mut m = square();
        m.parts[0].normals.pop();
        assert!(write_glb(Vec::new(), &m, None).is_err());
    }
}
