//! Water pass (plan 2.7): the water surface as a second CDLOD pass. Owner: V2.
//!
//! The renderer draws the terrain's CDLOD nodes a second time, raised by the water depth
//! (`set_water(depth)`, metres, any world rectangle), and shades the surface with Beer-Lambert
//! transmittance through the column, a Schlick Fresnel reflection of the sky, procedural ripples
//! and a sun glint ([`WaterStyle`]); see `shaders/water.wgsl`. Pixels shallower than
//! [`WaterStyle::min_depth_m`] are not drawn. Nodes whose footprint holds no water are skipped
//! with a coarse occupancy grid built with the depth image ([`WaterMap`]).
//!
//! Approximation: the terrain behind the water is dimmed by the mean of the three channels'
//! transmittance (one blend factor; per-channel blending needs an optional feature); the colour
//! of the column comes from its in-scattered light.

use glam::DVec2;
use terrane_core::field::Field;
use terrane_core::region::DRect;

/// Largest side of the water depth image on the GPU (pixels).
pub const WATER_CAP: u32 = 4096;
/// Texels per side of one cell of the occupancy grid.
pub const OCCUPANCY_CELL: u32 = 16;

/// The look of the water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterStyle {
    /// Absorption per metre (red, green, blue): Beer-Lambert `exp(-a * path)`.
    pub absorption: [f32; 3],
    /// Colour of the light scattered back by the column (linear RGB).
    pub scatter: [f32; 3],
    /// Wavelength of the longest ripple (metres).
    pub ripple_wavelength_m: f32,
    /// Ripple slope (0 calm).
    pub ripple_strength: f32,
    /// Ripple phase time (seconds; 0 for still images).
    pub time_s: f32,
    /// Strength of the sun glint.
    pub glint: f32,
    /// Depth below which no water is drawn (metres).
    pub min_depth_m: f32,
}

impl Default for WaterStyle {
    fn default() -> Self {
        WaterStyle {
            absorption: [0.45, 0.12, 0.07],
            scatter: [0.05, 0.22, 0.30],
            ripple_wavelength_m: 24.0,
            ripple_strength: 0.12,
            time_s: 0.0,
            glint: 2.0,
            min_depth_m: 0.05,
        }
    }
}

/// A water depth image ready for upload, with its occupancy grid (build it in a job for a large
/// field).
#[derive(Clone, Debug, PartialEq)]
pub struct WaterMap {
    /// World rectangle of the image (pixel edges).
    pub rect: DRect,
    pub w: u32,
    pub h: u32,
    /// Depth in metres, row 0 south; negative and non-finite values are 0.
    pub depth: Vec<f32>,
    /// Occupancy grid: cells of [`OCCUPANCY_CELL`] texels (plus a one-texel border for the
    /// bilinear reads), `true` where any depth reaches `min_depth`.
    pub cells: Vec<bool>,
    pub cells_w: u32,
    pub cells_h: u32,
}

impl WaterMap {
    /// Channel 0 of `depth` at most `cap` pixels per side (box mean when larger). `None` for an
    /// empty field or one without any water deeper than `min_depth`.
    pub fn from_field(depth: &Field, cap: u32, min_depth: f32) -> Option<WaterMap> {
        let r = depth.region;
        if r.is_empty() {
            return None;
        }
        let cap = cap.max(1);
        let k = r.w.max(r.h).div_ceil(cap).max(1);
        let (w, h) = (r.w.div_ceil(k), r.h.div_ceil(k));
        let ch = depth.channels.max(1) as usize;
        let src = depth.data();
        let read = |x: u32, y: u32| -> f32 {
            let v = src[(y as usize * r.w as usize + x as usize) * ch];
            if v.is_finite() { v.max(0.0) } else { 0.0 }
        };
        let mut d = vec![0f32; w as usize * h as usize];
        for y in 0..h {
            for x in 0..w {
                let mut acc = 0f64;
                let mut n = 0u32;
                for sy in y * k..((y + 1) * k).min(r.h) {
                    for sx in x * k..((x + 1) * k).min(r.w) {
                        acc += f64::from(read(sx, sy));
                        n += 1;
                    }
                }
                d[(y * w + x) as usize] = (acc / f64::from(n.max(1))) as f32;
            }
        }
        let min_depth = if min_depth.is_finite() {
            min_depth.max(0.0)
        } else {
            0.0
        };
        let (cw, chh) = (w.div_ceil(OCCUPANCY_CELL), h.div_ceil(OCCUPANCY_CELL));
        let mut cells = vec![false; cw as usize * chh as usize];
        let mut any = false;
        for y in 0..h {
            for x in 0..w {
                if d[(y * w + x) as usize] >= min_depth && d[(y * w + x) as usize] > 0.0 {
                    any = true;
                    // The texel's bilinear footprint reaches one texel into its neighbours.
                    let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
                    let (y0, y1) = (y.saturating_sub(1), (y + 1).min(h - 1));
                    for cy in y0 / OCCUPANCY_CELL..=y1 / OCCUPANCY_CELL {
                        for cx in x0 / OCCUPANCY_CELL..=x1 / OCCUPANCY_CELL {
                            cells[(cy * cw + cx) as usize] = true;
                        }
                    }
                }
            }
        }
        if !any {
            return None;
        }
        let px = r.px * f64::from(k);
        Some(WaterMap {
            rect: DRect::new(
                r.origin,
                r.origin + DVec2::new(f64::from(w) * px, f64::from(h) * px),
            ),
            w,
            h,
            depth: d,
            cells,
            cells_w: cw,
            cells_h: chh,
        })
    }

    /// Whether any cell overlapping the world rectangle `min ... max` holds water.
    pub fn has_water_in(&self, min: DVec2, max: DVec2) -> bool {
        let s = self.rect.size();
        let cell = DVec2::new(
            s.x / f64::from(self.w) * f64::from(OCCUPANCY_CELL),
            s.y / f64::from(self.h) * f64::from(OCCUPANCY_CELL),
        );
        let a = ((min - self.rect.min) / cell).floor();
        let b = ((max - self.rect.min) / cell).floor();
        if b.x < 0.0
            || b.y < 0.0
            || a.x >= f64::from(self.cells_w)
            || a.y >= f64::from(self.cells_h)
        {
            return false;
        }
        let x0 = a.x.max(0.0) as u32;
        let y0 = a.y.max(0.0) as u32;
        let x1 = (b.x as u32).min(self.cells_w - 1);
        let y1 = (b.y as u32).min(self.cells_h - 1);
        (y0..=y1).any(|y| (x0..=x1).any(|x| self.cells[(y * self.cells_w + x) as usize]))
    }
}

/// The water depth on the GPU and the water pipeline.
pub(crate) struct WaterPass {
    pipeline: wgpu::RenderPipeline,
    view: wgpu::TextureView,
    map: Option<WaterMap>,
    instances: wgpu::Buffer,
    cap: u64,
    count: u32,
}

impl WaterPass {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        env: &crate::modes::PipelineEnv<'_>,
    ) -> WaterPass {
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
            "terrane-water",
            "vs_water",
            "fs_water",
            &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs_v,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs_i,
                }),
            ],
            wgpu::PrimitiveTopology::TriangleList,
            false,
            wgpu::CompareFunction::Less,
            Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        );
        let cap = 64u64;
        WaterPass {
            pipeline,
            view: Self::empty(device, queue),
            map: None,
            instances: Self::buffer(device, cap),
            cap,
            count: 0,
        }
    }

    fn empty(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        crate::modes::texture_2d(
            device,
            queue,
            "terrane-water",
            wgpu::TextureFormat::R32Float,
            [1, 1],
            4,
            &[0; 4],
        )
        .create_view(&wgpu::TextureViewDescriptor::default())
    }

    fn buffer(device: &wgpu::Device, cap: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-water-nodes"),
            size: cap * 16,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn set(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, m: Option<WaterMap>) {
        match &m {
            Some(m) => {
                self.view = crate::modes::texture_2d(
                    device,
                    queue,
                    "terrane-water",
                    wgpu::TextureFormat::R32Float,
                    [m.w, m.h],
                    4,
                    bytemuck::cast_slice(&m.depth),
                )
                .create_view(&wgpu::TextureViewDescriptor::default());
            }
            None => self.view = Self::empty(device, queue),
        }
        self.map = m;
        self.count = 0;
    }

    pub fn present(&self) -> bool {
        self.map.is_some()
    }

    pub fn rect(&self) -> Option<DRect> {
        self.map.as_ref().map(|m| m.rect)
    }

    pub fn size(&self) -> [u32; 2] {
        self.map.as_ref().map_or([1, 1], |m| [m.w, m.h])
    }

    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Keeps the terrain nodes whose footprint holds water.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        nodes: &[([u32; 4], (DVec2, DVec2))],
    ) {
        let Some(m) = &self.map else {
            self.count = 0;
            return;
        };
        let keep: Vec<[u32; 4]> = nodes
            .iter()
            .filter(|(_, (a, b))| m.has_water_in(*a, *b))
            .map(|(n, _)| *n)
            .collect();
        if keep.len() as u64 > self.cap {
            self.cap = (keep.len() as u64).next_power_of_two();
            self.instances = Self::buffer(device, self.cap);
        }
        if !keep.is_empty() {
            queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&keep));
        }
        self.count = keep.len() as u32;
    }

    /// No water this frame.
    pub fn skip(&mut self) {
        self.count = 0;
    }

    /// Nodes drawn by the last frame.
    pub fn node_count(&self) -> u32 {
        self.count
    }

    /// Draws the water (the caller has set bind groups 0 and 1, the grid vertex and index
    /// buffers are passed in).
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

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::region::Region;

    fn lake() -> Field {
        // 128 x 64 px of 2 m: water 3 m deep in x 70 ... 89, y 10 ... 19.
        Field::from_fn(
            FieldKind::Scalar,
            Region::on_grid(2.0, 0, 0, 128, 64),
            |x, y, _| {
                if (70..90).contains(&x) && (10..20).contains(&y) {
                    3.0
                } else {
                    0.0
                }
            },
        )
    }

    #[test]
    fn water_map_keeps_depths_and_finds_the_water() {
        let m = WaterMap::from_field(&lake(), WATER_CAP, 0.05).expect("water");
        assert_eq!((m.w, m.h), (128, 64));
        assert_eq!(m.rect, DRect::new(DVec2::ZERO, DVec2::new(256.0, 128.0)));
        assert_eq!(m.depth[(15 * 128 + 75) as usize], 3.0);
        assert_eq!((m.cells_w, m.cells_h), (8, 4));
        // Water at x 140 ... 180 m, y 20 ... 40 m.
        assert!(m.has_water_in(DVec2::new(150.0, 25.0), DVec2::new(160.0, 30.0)));
        assert!(m.has_water_in(DVec2::new(0.0, 0.0), DVec2::new(1000.0, 1000.0)));
        assert!(!m.has_water_in(DVec2::new(0.0, 80.0), DVec2::new(60.0, 120.0)));
        assert!(!m.has_water_in(DVec2::new(300.0, 0.0), DVec2::new(400.0, 50.0)));
        assert!(!m.has_water_in(DVec2::new(-50.0, -50.0), DVec2::new(-1.0, -1.0)));
    }

    #[test]
    fn water_map_is_capped_and_cleaned() {
        let mut f = lake();
        f.data_mut()[0] = f32::NAN;
        f.data_mut()[1] = -4.0;
        let m = WaterMap::from_field(&f, 32, 0.05).expect("water");
        assert_eq!((m.w, m.h), (32, 16));
        assert_eq!(m.rect.max, DVec2::new(256.0, 128.0));
        assert_eq!(m.depth[0], 0.0);
        // Box mean of 4 x 4 texels: a block fully inside the lake keeps 3 m.
        assert_eq!(m.depth[(3 * 32 + 18) as usize], 3.0);
        let total: f32 = m.depth.iter().sum::<f32>() * 16.0;
        assert!((total - 3.0 * 200.0).abs() < 1e-3, "{total}");
    }

    #[test]
    fn dry_or_empty_fields_have_no_water() {
        let dry = Field::new(FieldKind::Scalar, Region::on_grid(1.0, 0, 0, 16, 16));
        assert!(WaterMap::from_field(&dry, WATER_CAP, 0.05).is_none());
        let shallow = Field::filled(FieldKind::Scalar, Region::on_grid(1.0, 0, 0, 16, 16), 0.01);
        assert!(WaterMap::from_field(&shallow, WATER_CAP, 0.05).is_none());
        assert!(WaterMap::from_field(&shallow, WATER_CAP, 0.0).is_some());
        let defaults = WaterStyle::default();
        assert!(
            defaults.absorption[0] > defaults.absorption[2],
            "red is absorbed first"
        );
    }
}
