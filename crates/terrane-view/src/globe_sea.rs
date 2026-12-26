//! The sea of the Globe view: a sphere shell at the sea radius `R + sea k`
//! (`docs/dev/globe/design.md` 5), drawn over the terrain nodes whose heights reach below the
//! sea. The shader (`vs_globe_sea`, `fs_globe_sea` in `shaders/globe.wgsl`) discards the pixels
//! where the ground is above the sea, so the coastline follows the height pages per pixel.
//! Blending is premultiplied alpha over the terrain, depth tested and not written, as the flat
//! water pass.

use crate::pages::{NodeRanges, RangeSpan, union_range};

/// The sea shell pipeline and its node instances.
pub(crate) struct GlobeSeaPass {
    pipeline: wgpu::RenderPipeline,
    instances: wgpu::Buffer,
    cap: u64,
    count: u32,
}

/// Bytes of one node instance (`[u32; 4]`).
const INSTANCE_BYTES: u64 = 16;

impl GlobeSeaPass {
    pub fn new(device: &wgpu::Device, env: &crate::modes::PipelineEnv<'_>) -> GlobeSeaPass {
        let attrs_v = [wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32x4,
            offset: 0,
            shader_location: 0,
        }];
        let attrs_i = [wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint32x4,
            offset: 0,
            shader_location: 1,
        }];
        let pipeline = env.pipeline(
            "terrane-globe-sea",
            "vs_globe_sea",
            "fs_globe_sea",
            &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: INSTANCE_BYTES,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs_v,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: INSTANCE_BYTES,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs_i,
                }),
            ],
            wgpu::PrimitiveTopology::TriangleList,
            false,
            wgpu::CompareFunction::Less,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let cap = 64;
        GlobeSeaPass {
            pipeline,
            instances: Self::buffer(device, cap),
            cap,
            count: 0,
        }
    }

    fn buffer(device: &wgpu::Device, cap: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-globe-sea-nodes"),
            size: cap * INSTANCE_BYTES,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Keeps the node instances `nodes` (the terrain's, filtered by the caller to those below
    /// the sea); an empty slice draws no sea.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, nodes: &[[u32; 4]]) {
        if nodes.len() as u64 > self.cap {
            self.cap = (nodes.len() as u64).next_power_of_two();
            self.instances = Self::buffer(device, self.cap);
        }
        if !nodes.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(nodes));
        }
        self.count = nodes.len() as u32;
    }

    /// Draws the sea (bind groups 0 and 1 set by the caller).
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        grid_vb: &wgpu::Buffer,
        grid_ib: &wgpu::Buffer,
        index_count: u32,
    ) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, grid_vb.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        pass.set_index_buffer(grid_ib.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..index_count, 0, 0..self.count);
    }
}

/// The drawn nodes (`[level, x, y, flags]`) whose surface can reach below the sea height
/// `sea_m`: the lowest height of the node's blocks and of every coarser block above it (the
/// shader blends coarser page levels in) is under the sea.
pub(crate) fn below_sea(
    ranges: &NodeRanges,
    max_level: u32,
    nodes: &[[u32; 4]],
    sea_m: f64,
) -> Vec<[u32; 4]> {
    nodes
        .iter()
        .filter(|n| lowest_height(ranges, max_level, n[0], n[1], n[2]).is_some_and(|lo| lo < sea_m))
        .copied()
        .collect()
}

/// The lowest height node `(level, x, y)` can draw, `None` without height data.
fn lowest_height(ranges: &NodeRanges, max_level: u32, level: u32, x: u32, y: u32) -> Option<f64> {
    let mut range = Some(ranges.span_range(RangeSpan::Subtree, level, x, y)?);
    for coarser in level + 1..=max_level.max(level) {
        let up = (coarser - level).min(31);
        range = union_range(range, ranges.range(coarser, x >> up, y >> up));
    }
    range.map(|(lo, _)| f64::from(lo))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::{TerrainLayout, TerrainLevels};
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::region::Region;

    /// A 256 x 128 planet map whose west half is ocean (-100 m) and east half land (+100 m).
    fn ranges() -> (NodeRanges, u32) {
        let region = Region::on_grid(1.0, 0, 0, 256, 128);
        let mut f = Field::new(FieldKind::Height, region);
        for y in 0..128 {
            for x in 0..256 {
                f.set(x, y, 0, if x < 128 { -100.0 } else { 100.0 });
            }
        }
        let layout = TerrainLayout::new(region, 64, 4096).expect("layout");
        let levels = TerrainLevels::build(&layout, &f).expect("levels");
        let mut r = NodeRanges::new(&layout);
        for id in layout.page_ids() {
            r.update(id, &levels.page(id).expect("page"));
        }
        (r, layout.max_level())
    }

    #[test]
    fn the_sea_is_drawn_only_over_nodes_below_it() {
        let (r, top) = ranges();
        // Level-0 nodes: x = 0, 1 are ocean, x = 3 is land, x = 2 starts on the coast.
        let nodes: Vec<[u32; 4]> = (0..4).map(|x| [0, x, 0, 0]).collect();
        let kept: Vec<u32> = below_sea(&r, top, &nodes, 0.0)
            .iter()
            .map(|n| n[1])
            .collect();
        assert!(kept.contains(&0) && kept.contains(&1), "{kept:?}");
        assert!(!kept.contains(&3), "{kept:?}");
        assert!(
            below_sea(&r, top, &nodes, -200.0).is_empty(),
            "no node is under -200 m"
        );
    }
}
