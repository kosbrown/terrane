//! Mesh proxy (plan 2.7): a triangle mesh shown in the viewport, for example an imported model
//! before it becomes a heightfield. Owner: V2.
//!
//! The mesh is lit with the scene's sun and sky (flat normals from screen derivatives, both
//! windings face the viewer) in one colour. A mesh with more triangles than the renderer's
//! triangle budget is drawn as its bounding box outline instead (the caller should decimate).

use glam::{DMat4, DVec2, DVec3};
use thiserror::Error;

use crate::lines::{LineVertex, box_lines};

/// Errors of [`MeshProxy::new`].
#[derive(Debug, Error, PartialEq)]
pub enum MeshError {
    #[error("triangle {tri} uses vertex {index}, the mesh has {len}")]
    Index { tri: usize, index: u32, len: usize },
    #[error("vertex {0} is not finite")]
    Vertex(usize),
    #[error("the transform is not finite")]
    Transform,
}

/// A triangle mesh with its placement.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshProxy {
    positions: Vec<[f32; 3]>,
    triangles: Vec<[u32; 3]>,
    /// Model-to-world transform (metres).
    pub transform: DMat4,
    /// Linear RGB albedo and opacity.
    pub color: [f32; 4],
}

impl MeshProxy {
    /// A mesh of `positions` (model units) and `triangles`, placed by `transform`. Fails on an
    /// index out of range or a non-finite value.
    pub fn new(
        positions: Vec<[f32; 3]>,
        triangles: Vec<[u32; 3]>,
        transform: DMat4,
        color: [f32; 4],
    ) -> Result<MeshProxy, MeshError> {
        if let Some(i) = positions
            .iter()
            .position(|p| !p.iter().all(|v| v.is_finite()))
        {
            return Err(MeshError::Vertex(i));
        }
        if !transform.is_finite() {
            return Err(MeshError::Transform);
        }
        for (t, tri) in triangles.iter().enumerate() {
            if let Some(&i) = tri.iter().find(|i| **i as usize >= positions.len()) {
                return Err(MeshError::Index {
                    tri: t,
                    index: i,
                    len: positions.len(),
                });
            }
        }
        Ok(MeshProxy {
            positions,
            triangles,
            transform,
            color: crate::overlay::sanitize_color(color),
        })
    }

    pub fn positions(&self) -> &[[f32; 3]] {
        &self.positions
    }

    pub fn triangles(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// World position of vertex `i`.
    pub fn world(&self, i: usize) -> Option<DVec3> {
        let p = self.positions.get(i)?;
        Some(self.transform.transform_point3(DVec3::new(
            f64::from(p[0]),
            f64::from(p[1]),
            f64::from(p[2]),
        )))
    }

    /// World bounding box (`None` without vertices).
    pub fn bounds(&self) -> Option<(DVec3, DVec3)> {
        let mut it = (0..self.positions.len()).filter_map(|i| self.world(i));
        let first = it.next()?;
        Some(it.fold((first, first), |(a, b), p| (a.min(p), b.max(p))))
    }
}

/// The mesh on the GPU.
pub(crate) struct MeshPass {
    pipeline: wgpu::RenderPipeline,
    mesh: Option<MeshProxy>,
    vb: Option<wgpu::Buffer>,
    ib: Option<wgpu::Buffer>,
    index_count: u32,
    uploaded: Option<DVec2>,
    /// The mesh is over the budget: its box is drawn by the line pass instead.
    as_box: bool,
}

impl MeshPass {
    pub fn new(_device: &wgpu::Device, env: &crate::modes::PipelineEnv<'_>) -> MeshPass {
        let attrs = [wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 0,
            shader_location: 0,
        }];
        let pipeline = env.pipeline(
            "terrane-mesh",
            "vs_mesh",
            "fs_mesh",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: 16,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attrs,
            })],
            wgpu::PrimitiveTopology::TriangleList,
            true,
            wgpu::CompareFunction::Less,
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );
        MeshPass {
            pipeline,
            mesh: None,
            vb: None,
            ib: None,
            index_count: 0,
            uploaded: None,
            as_box: false,
        }
    }

    pub fn set(&mut self, m: Option<MeshProxy>) {
        self.mesh = m;
        self.uploaded = None;
        self.vb = None;
        self.ib = None;
        self.index_count = 0;
    }

    pub fn color(&self) -> [f32; 4] {
        self.mesh.as_ref().map_or([0.0; 4], |m| m.color)
    }

    /// The outline drawn instead of a mesh over the budget (empty otherwise).
    pub fn box_outline(&self) -> Vec<LineVertex> {
        match (&self.mesh, self.as_box) {
            (Some(m), true) => m
                .bounds()
                .map(|(a, b)| box_lines(a, b, [m.color[0], m.color[1], m.color[2], 1.0]))
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    /// Whether the mesh is drawn as its box (more triangles than the budget).
    pub fn drawn_as_box(&self) -> bool {
        self.as_box
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        origin: DVec2,
        show: bool,
        budget: u64,
    ) {
        let Some(m) = &self.mesh else {
            self.index_count = 0;
            self.as_box = false;
            return;
        };
        self.as_box = m.triangles.len() as u64 > budget;
        if !show || self.as_box {
            self.index_count = 0;
            return;
        }
        if self.uploaded == Some(origin) && self.vb.is_some() {
            self.index_count = (m.triangles.len() * 3) as u32;
            return;
        }
        let o = origin.extend(0.0);
        let verts: Vec<[f32; 4]> = (0..m.positions.len())
            .filter_map(|i| m.world(i))
            .map(|p| {
                let r = p - o;
                [r.x as f32, r.y as f32, r.z as f32, 1.0]
            })
            .collect();
        let idx: Vec<u32> = m.triangles.iter().flatten().copied().collect();
        if verts.is_empty() || idx.is_empty() {
            self.index_count = 0;
            return;
        }
        use wgpu::util::DeviceExt;
        self.vb = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("terrane-mesh"),
                contents: bytemuck::cast_slice(&verts),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );
        self.ib = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("terrane-mesh-idx"),
                contents: bytemuck::cast_slice(&idx),
                usage: wgpu::BufferUsages::INDEX,
            }),
        );
        self.index_count = idx.len() as u32;
        self.uploaded = Some(origin);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let (Some(vb), Some(ib), true) = (&self.vb, &self.ib, self.index_count > 0) {
            pass.set_pipeline(&self.pipeline);
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
    }
}

/// An axis-aligned box mesh from `min` to `max` (model units; 12 triangles). Handy for tests
/// and placeholders.
pub fn box_mesh(min: [f32; 3], max: [f32; 3]) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    let p = (0..8u32)
        .map(|i| {
            [
                if i & 1 == 0 { min[0] } else { max[0] },
                if i & 2 == 0 { min[1] } else { max[1] },
                if i & 4 == 0 { min[2] } else { max[2] },
            ]
        })
        .collect();
    let t = vec![
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    (p, t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meshes_are_checked_and_placed() {
        let (p, t) = box_mesh([0.0; 3], [1.0, 2.0, 3.0]);
        let m = MeshProxy::new(
            p.clone(),
            t.clone(),
            DMat4::from_translation(DVec3::new(10.0, 20.0, 30.0)),
            [0.5, 0.5, 0.5, 2.0],
        )
        .expect("mesh");
        assert_eq!(m.color, [0.5, 0.5, 0.5, 1.0]);
        assert_eq!(m.triangles().len(), 12);
        assert_eq!(m.positions().len(), 8);
        assert_eq!(m.world(7), Some(DVec3::new(11.0, 22.0, 33.0)));
        assert_eq!(m.world(8), None);
        assert_eq!(
            m.bounds(),
            Some((DVec3::new(10.0, 20.0, 30.0), DVec3::new(11.0, 22.0, 33.0)))
        );
        let mut bad = t.clone();
        bad[3][1] = 8;
        assert_eq!(
            MeshProxy::new(p.clone(), bad, DMat4::IDENTITY, [1.0; 4]),
            Err(MeshError::Index {
                tri: 3,
                index: 8,
                len: 8
            })
        );
        let mut nan = p.clone();
        nan[2][0] = f32::NAN;
        assert_eq!(
            MeshProxy::new(nan, t.clone(), DMat4::IDENTITY, [1.0; 4]),
            Err(MeshError::Vertex(2))
        );
        let mut tr = DMat4::IDENTITY;
        tr.x_axis.x = f64::INFINITY;
        assert_eq!(
            MeshProxy::new(p, t, tr, [1.0; 4]),
            Err(MeshError::Transform)
        );
        let empty = MeshProxy::new(vec![], vec![], DMat4::IDENTITY, [1.0; 4]).expect("empty");
        assert_eq!(empty.bounds(), None);
    }

    #[test]
    fn box_mesh_is_closed() {
        let (_, t) = box_mesh([0.0; 3], [1.0; 3]);
        // Every edge of a closed mesh is shared by two triangles.
        let mut edges = std::collections::HashMap::new();
        for tri in &t {
            for k in 0..3 {
                let (a, b) = (tri[k], tri[(k + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        assert!(edges.values().all(|n| *n == 2));
    }
}
