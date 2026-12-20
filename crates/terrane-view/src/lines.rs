//! Lines for gizmos and paths (plan 2.7). Owner: V2.
//!
//! `ViewRenderer::draw_lines` hands over a line list (pairs of [`LineVertex`]) that is drawn by
//! every following render until the next call (an empty list clears it). Lines are one pixel
//! wide (wide lines need an optional feature). The part in front of the terrain is drawn at full
//! strength, the part behind it faint, so a gizmo stays visible. A vertex with
//! [`LineVertex::draped`] sits on the terrain (its z is an offset); [`drape_polyline`] splits a
//! polyline into short draped segments so it follows the relief.

use glam::{DVec2, DVec3};

/// One end of a line segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineVertex {
    /// World position (metres). With `draped`, z is the height above the terrain.
    pub pos: DVec3,
    /// Linear RGB colour and opacity.
    pub color: [f32; 4],
    pub draped: bool,
}

impl LineVertex {
    /// A vertex at a world position.
    pub fn at(pos: DVec3, color: [f32; 4]) -> LineVertex {
        LineVertex {
            pos,
            color,
            draped: false,
        }
    }

    /// A vertex on the terrain at `xy`, `offset` metres above it.
    pub fn on_terrain(xy: DVec2, offset: f64, color: [f32; 4]) -> LineVertex {
        LineVertex {
            pos: xy.extend(offset),
            color,
            draped: true,
        }
    }
}

/// The segments of a polyline on the terrain, each at most `max_len` metres long (closed: back
/// to the first point).
pub fn drape_polyline(
    pts: &[DVec2],
    closed: bool,
    max_len: f64,
    color: [f32; 4],
) -> Vec<LineVertex> {
    let max_len = if max_len.is_finite() && max_len > 0.0 {
        max_len
    } else {
        f64::INFINITY
    };
    let mut out = Vec::new();
    let n = pts.len();
    if n < 2 {
        return out;
    }
    let segs = if closed { n } else { n - 1 };
    for i in 0..segs {
        let (a, b) = (pts[i], pts[(i + 1) % n]);
        if !(a.is_finite() && b.is_finite()) {
            continue;
        }
        let len = a.distance(b);
        let k = if len.is_finite() && max_len.is_finite() {
            ((len / max_len).ceil() as usize).clamp(1, 4096)
        } else {
            1
        };
        for j in 0..k {
            let p = a.lerp(b, j as f64 / k as f64);
            let q = a.lerp(b, (j + 1) as f64 / k as f64);
            out.push(LineVertex::on_terrain(p, 0.0, color));
            out.push(LineVertex::on_terrain(q, 0.0, color));
        }
    }
    out
}

/// The 12 edges of a box (world corners `min`, `max`).
pub fn box_lines(min: DVec3, max: DVec3, color: [f32; 4]) -> Vec<LineVertex> {
    let c = |i: u32| {
        DVec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        )
    };
    let mut out = Vec::with_capacity(24);
    for i in 0..8u32 {
        for bit in [1u32, 2, 4] {
            if i & bit == 0 {
                out.push(LineVertex::at(c(i), color));
                out.push(LineVertex::at(c(i | bit), color));
            }
        }
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuVertex {
    p: [f32; 4],
    color: [f32; 4],
}

/// The line list on the GPU.
pub(crate) struct LinePass {
    visible: wgpu::RenderPipeline,
    hidden: wgpu::RenderPipeline,
    lines: Vec<LineVertex>,
    /// Lines the renderer adds (the box of a mesh proxy over the budget).
    extra: Vec<LineVertex>,
    buffer: wgpu::Buffer,
    cap: u64,
    count: u32,
    uploaded: Option<DVec2>,
}

impl LinePass {
    pub fn new(device: &wgpu::Device, env: &crate::modes::PipelineEnv<'_>) -> LinePass {
        let attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 16,
                shader_location: 1,
            },
        ];
        let layout = [Some(wgpu::VertexBufferLayout {
            array_stride: 32,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &attrs,
        })];
        let blend = Some(wgpu::BlendState::ALPHA_BLENDING);
        let hidden = env.pipeline(
            "terrane-lines-hidden",
            "vs_line",
            "fs_line_hidden",
            &layout,
            wgpu::PrimitiveTopology::LineList,
            false,
            wgpu::CompareFunction::Greater,
            blend,
        );
        let visible = env.pipeline(
            "terrane-lines",
            "vs_line",
            "fs_line",
            &layout,
            wgpu::PrimitiveTopology::LineList,
            false,
            wgpu::CompareFunction::LessEqual,
            blend,
        );
        let cap = 64;
        LinePass {
            visible,
            hidden,
            lines: Vec::new(),
            extra: Vec::new(),
            buffer: Self::buffer(device, cap),
            cap,
            count: 0,
            uploaded: None,
        }
    }

    fn buffer(device: &wgpu::Device, cap: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-lines"),
            size: cap * 32,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Keeps whole segments whose ends are finite.
    pub fn set(&mut self, lines: &[LineVertex]) {
        self.lines = lines
            .chunks_exact(2)
            .filter(|s| s.iter().all(|v| v.pos.is_finite()))
            .flatten()
            .copied()
            .collect();
        self.uploaded = None;
    }

    /// Sets the renderer's own lines (uploaded with the caller's).
    pub fn set_extra(&mut self, extra: Vec<LineVertex>) {
        if extra != self.extra {
            self.extra = extra;
            self.uploaded = None;
        }
    }

    /// Segments drawn (the caller's and the renderer's).
    pub fn segments(&self) -> usize {
        (self.lines.len() + self.extra.len()) / 2
    }

    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, origin: DVec2) {
        if self.uploaded == Some(origin) {
            return;
        }
        let v: Vec<GpuVertex> = self
            .lines
            .iter()
            .chain(&self.extra)
            .map(|l| GpuVertex {
                p: [
                    (l.pos.x - origin.x) as f32,
                    (l.pos.y - origin.y) as f32,
                    l.pos.z as f32,
                    if l.draped { 1.0 } else { 0.0 },
                ],
                color: crate::overlay::sanitize_color(l.color),
            })
            .collect();
        if v.len() as u64 > self.cap {
            self.cap = (v.len() as u64).next_power_of_two();
            self.buffer = Self::buffer(device, self.cap);
        }
        if !v.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&v));
        }
        self.count = v.len() as u32;
        self.uploaded = Some(origin);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.set_pipeline(&self.hidden);
        pass.draw(0..self.count, 0..1);
        pass.set_pipeline(&self.visible);
        pass.draw(0..self.count, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: [f32; 4] = [1.0, 0.5, 0.0, 1.0];

    #[test]
    fn polylines_are_split_into_short_draped_segments() {
        let pts = [DVec2::ZERO, DVec2::new(10.0, 0.0), DVec2::new(10.0, 3.0)];
        let v = drape_polyline(&pts, false, 2.5, C);
        // 10 m in 4 pieces, 3 m in 2 pieces.
        assert_eq!(v.len(), 2 * 6);
        assert!(v.iter().all(|x| x.draped && x.pos.z == 0.0));
        for s in v.chunks(2) {
            assert!(s[0].pos.distance(s[1].pos) <= 2.5 + 1e-9);
        }
        assert_eq!(v[0].pos, DVec3::ZERO);
        assert_eq!(v[11].pos, DVec3::new(10.0, 3.0, 0.0));
        let closed = drape_polyline(&pts, true, 100.0, C);
        assert_eq!(closed.len(), 6);
        assert_eq!(closed[5].pos, DVec3::ZERO);
        assert!(drape_polyline(&pts[..1], false, 1.0, C).is_empty());
        let bad = [DVec2::ZERO, DVec2::new(f64::NAN, 0.0), DVec2::ONE];
        assert!(drape_polyline(&bad, false, 0.0, C).is_empty());
        assert_eq!(drape_polyline(&pts, false, f64::NAN, C).len(), 4);
    }

    #[test]
    fn box_has_twelve_edges() {
        let v = box_lines(DVec3::ZERO, DVec3::ONE, C);
        assert_eq!(v.len(), 24);
        for s in v.chunks(2) {
            assert!((s[0].pos.distance(s[1].pos) - 1.0).abs() < 1e-12);
            assert!(!s[0].draped);
        }
        let v = LineVertex::on_terrain(DVec2::new(1.0, 2.0), 3.0, C);
        assert_eq!(v.pos, DVec3::new(1.0, 2.0, 3.0));
        assert!(v.draped);
    }
}
