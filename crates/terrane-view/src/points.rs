//! Points (plan 2.7): instanced screen-space discs with stable decimation. Owner: V2.
//!
//! Every point gets a rank from a hash of its position ([`point_rank`]); [`PreparedPoints`]
//! sorts each layer by rank once (in a job for large sets). The renderer draws a prefix of each
//! sorted layer: at most [`point_limit`] points in all (2M on hardware, 200k in software mode,
//! plan 2.7), shared between the layers in proportion to their size ([`allocation`]). The drawn
//! subset depends only on the points and the limit, never on the camera, so it does not flicker
//! while the camera moves; a larger limit draws a superset of a smaller one. Since the rank is a
//! hash of the position, a kept point stays kept when other points are added or removed (it can
//! only drop out when its layer's share shrinks).

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::DVec2;
use terrane_core::points::PointSet;

use crate::renderer::Caps;

/// Points drawn at most on hardware adapters (plan 2.7).
pub const HARDWARE_POINT_LIMIT: usize = 2_000_000;
/// Points drawn at most in software mode (plan 2.7).
pub const SOFTWARE_POINT_LIMIT: usize = 200_000;

/// The point limit of the renderer's mode.
pub fn point_limit(caps: &Caps) -> usize {
    if caps.software {
        SOFTWARE_POINT_LIMIT
    } else {
        HARDWARE_POINT_LIMIT
    }
}

/// Where a point's disc sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointZ {
    /// On the terrain, raised by the point's `z` (metres).
    #[default]
    Draped,
    /// At the point's `z` (absolute metres).
    Absolute,
    /// On the terrain. The point's `z` is the height of the ground there, so it is not added.
    Ground,
}

/// One set of points drawn in one style.
#[derive(Clone, Debug, PartialEq)]
pub struct PointLayer {
    pub points: Arc<PointSet>,
    /// One colour for the layer (sRGB RGBA8); `None` uses each point's colour.
    pub color: Option<[u8; 4]>,
    /// Disc radius in pixels (clamped to 0.5 ... 32).
    pub radius_px: f32,
    pub z: PointZ,
    /// The mean distance between neighbours in metres; the discs get smaller where it is short on
    /// the screen. 0 keeps `radius_px`.
    pub spacing_m: f32,
    /// Seed of the ranking (layers with the same seed keep the same points at the same places).
    pub seed: u64,
}

/// Radius of a point disc in screen pixels by default (and for a radius that is not finite).
pub const DEFAULT_POINT_RADIUS_PX: f32 = 3.0;
/// Smallest and largest drawn point radius in screen pixels.
const POINT_RADIUS_RANGE_PX: (f32, f32) = (0.5, 32.0);

impl PointLayer {
    /// A draped layer of `points` in one colour, 3-pixel discs.
    pub fn new(points: Arc<PointSet>, color: [u8; 4]) -> PointLayer {
        PointLayer {
            points,
            color: Some(color),
            radius_px: DEFAULT_POINT_RADIUS_PX,
            z: PointZ::Draped,
            spacing_m: 0.0,
            seed: 0,
        }
    }
}

/// Points of these classes are places of the resources pack: they have their own colours, and a
/// size for what they are (docs/dev/v127/P4.md, part 3). Lower classes are plants and stones.
const FIRST_PLACE_CLASS: u16 = 101;
/// Ore and salt.
const ORE_CLASSES: std::ops::RangeInclusive<u16> = 104..=108;
/// Hamlet, village, town and city.
const SETTLEMENT_CLASSES: std::ops::RangeInclusive<u16> = 301..=304;
const RUIN_CLASS: u16 = 305;
/// The point column with the people of a place.
const PEOPLE_COLUMN: &str = "people";
/// Mineral Deposits gives small ore places the scale 0.3 and large ones 1.
const LARGE_ORE_ABOVE: f32 = 0.5;

/// The disc radius of point `i`, a place, in half pixels: few sizes, so few layers.
fn place_half_px(points: &PointSet, i: usize, class: u16) -> u32 {
    let people = points.extra.column(PEOPLE_COLUMN).and_then(|c| c.get(i));
    let radius = match (class, people) {
        (RUIN_CLASS, _) => 2.0,
        (c, Some(&people)) if SETTLEMENT_CLASSES.contains(&c) && people >= 0.0 => {
            (3.0 + (people / 100.0).log2()).clamp(2.0, 9.0)
        }
        (c, _) if ORE_CLASSES.contains(&c) => match points.scale.get(i) {
            Some(&s) if s > LARGE_ORE_ABOVE => 4.0,
            _ => 3.0,
        },
        _ => DEFAULT_POINT_RADIUS_PX,
    };
    (radius * 2.0).round() as u32
}

/// The mean distance from a point to the nearest other one; 0 for fewer than two points.
fn mean_distance<'a>(points: impl Iterator<Item = &'a [f64; 2]>) -> f32 {
    let mut p: Vec<DVec2> = points
        .map(|p| DVec2::from_array(*p))
        .filter(|p| p.is_finite())
        .collect();
    if p.len() < 2 {
        return 0.0;
    }
    p.sort_by(|a, b| a.x.total_cmp(&b.x));
    // to both sides only as far as a nearer point can be
    let nearest = |i: usize| {
        let mut best = f64::INFINITY;
        let mut look = |q: &DVec2| {
            let near = (q.x - p[i].x).abs() < best;
            if near {
                best = best.min(q.distance(p[i]));
            }
            near
        };
        p[i + 1..].iter().all(&mut look);
        p[..i].iter().rev().all(&mut look);
        best
    };
    ((0..p.len()).map(nearest).sum::<f64>() / p.len() as f64) as f32
}

/// The layers of the points of a node on the terrain. `z` of these points is the height of the
/// ground. Plants and stones get one `color`; places get their own colours and one layer for
/// each size, the smallest first, so a large town covers the hamlets.
pub fn ground_layers(points: Arc<PointSet>, color: [u8; 4]) -> Vec<PointLayer> {
    let on_ground = |points| PointLayer {
        z: PointZ::Ground,
        ..PointLayer::new(points, color)
    };
    let is_place = |class: &u16| *class >= FIRST_PLACE_CLASS;
    if !points.class.iter().any(is_place) {
        return vec![on_ground(points)];
    }
    let mut plain = PointSet::default();
    let mut places: BTreeMap<u32, PointSet> = BTreeMap::new();
    for (i, p) in (0..points.len()).filter_map(|i| Some((i, points.get(i)?))) {
        if is_place(&p.class) {
            let size = place_half_px(&points, i, p.class);
            places.entry(size).or_default().push(p);
        } else {
            plain.push(p);
        }
    }
    let spacing_m = mean_distance(places.values().flat_map(|p| &p.pos));
    let plain = Some(plain).filter(|p| !p.is_empty());
    let places = places.into_iter().map(|(size, set)| PointLayer {
        color: None,
        radius_px: size as f32 / 2.0,
        spacing_m,
        ..on_ground(Arc::new(set))
    });
    plain
        .map(|p| on_ground(Arc::new(p)))
        .into_iter()
        .chain(places)
        .collect()
}

fn splitmix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The stable decimation rank of a point at `pos` (lower is kept first).
pub fn point_rank(pos: [f64; 2], seed: u64) -> u64 {
    // +0.0 and -0.0 rank alike.
    let x = (pos[0] + 0.0).to_bits();
    let y = (pos[1] + 0.0).to_bits();
    splitmix(splitmix(x ^ seed).wrapping_add(y.rotate_left(17)))
}

/// One layer sorted by rank.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreparedLayer {
    /// Index of each sorted point in the layer's [`PointSet`].
    pub index: Vec<u32>,
    pub pos: Vec<[f64; 2]>,
    pub z: Vec<f32>,
    /// Packed sRGB RGBA8 (`r | g << 8 | b << 16 | a << 24`).
    pub color: Vec<u32>,
    pub radius_px: f32,
    pub absolute: bool,
    pub spacing_m: f32,
}

impl PreparedLayer {
    pub fn len(&self) -> usize {
        self.pos.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pos.is_empty()
    }
}

/// Points sorted for stable decimation (see the module docs).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreparedPoints {
    pub layers: Vec<PreparedLayer>,
}

fn pack(c: [u8; 4]) -> u32 {
    u32::from_le_bytes(c)
}

impl PreparedPoints {
    /// Sorts every layer by rank; points with a non-finite position are left out.
    pub fn build(layers: &[PointLayer]) -> PreparedPoints {
        let layers = layers
            .iter()
            .map(|l| {
                let ps = &l.points;
                let mut order: Vec<(u64, u32)> = ps
                    .pos
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p[0].is_finite() && p[1].is_finite())
                    .map(|(i, p)| (point_rank(*p, l.seed), i as u32))
                    .collect();
                order.sort_unstable();
                let mut out = PreparedLayer {
                    radius_px: if l.radius_px.is_finite() {
                        l.radius_px
                            .clamp(POINT_RADIUS_RANGE_PX.0, POINT_RADIUS_RANGE_PX.1)
                    } else {
                        DEFAULT_POINT_RADIUS_PX
                    },
                    absolute: l.z == PointZ::Absolute,
                    spacing_m: l.spacing_m,
                    ..PreparedLayer::default()
                };
                for (_, i) in order {
                    let iu = i as usize;
                    out.index.push(i);
                    out.pos.push(ps.pos[iu]);
                    let z = ps.z.get(iu).copied().unwrap_or(0.0);
                    let added = z.is_finite() && l.z != PointZ::Ground;
                    out.z.push(if added { z } else { 0.0 });
                    let c = l
                        .color
                        .or_else(|| ps.color.get(iu).copied())
                        .unwrap_or([255; 4]);
                    out.color.push(pack(c));
                }
                out
            })
            .collect();
        PreparedPoints { layers }
    }

    /// Points in all layers.
    pub fn total(&self) -> usize {
        self.layers.iter().map(|l| l.len()).sum()
    }

    /// The indices (into each layer's [`PointSet`]) drawn under `limit`.
    pub fn drawn(&self, limit: usize) -> Vec<Vec<u32>> {
        let sizes: Vec<usize> = self.layers.iter().map(|l| l.len()).collect();
        allocation(&sizes, limit)
            .iter()
            .zip(&self.layers)
            .map(|(n, l)| l.index[..*n].to_vec())
            .collect()
    }
}

/// How many points of each layer are drawn under `limit`: all when they fit, else each layer's
/// share `floor(limit * n / total)` (the sum never exceeds `limit`).
pub fn allocation(sizes: &[usize], limit: usize) -> Vec<usize> {
    let total: usize = sizes.iter().sum();
    if total <= limit {
        return sizes.to_vec();
    }
    sizes
        .iter()
        .map(|n| ((*n as u128 * limit as u128) / total as u128) as usize)
        .collect()
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    p: [f32; 4],
    mode: [u32; 4],
}

/// The points on the GPU.
pub(crate) struct PointPass {
    pipeline: wgpu::RenderPipeline,
    prepared: PreparedPoints,
    buffer: wgpu::Buffer,
    cap: u64,
    count: u32,
    /// Origin and limit of the uploaded instances.
    uploaded: Option<(DVec2, usize)>,
}

impl PointPass {
    pub fn new(device: &wgpu::Device, env: &crate::modes::PipelineEnv<'_>) -> PointPass {
        let attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Uint32x4,
                offset: 16,
                shader_location: 1,
            },
        ];
        let pipeline = env.pipeline(
            "terrane-points",
            "vs_point",
            "fs_point",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: 32,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &attrs,
            })],
            wgpu::PrimitiveTopology::TriangleStrip,
            true,
            wgpu::CompareFunction::LessEqual,
            None,
        );
        let cap = 64;
        PointPass {
            pipeline,
            prepared: PreparedPoints::default(),
            buffer: Self::buffer(device, cap),
            cap,
            count: 0,
            uploaded: None,
        }
    }

    fn buffer(device: &wgpu::Device, cap: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-points"),
            size: cap * 32,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn set(&mut self, p: PreparedPoints) {
        self.prepared = p;
        self.uploaded = None;
    }

    pub fn prepared(&self) -> &PreparedPoints {
        &self.prepared
    }

    /// Uploads the kept prefix when the points, the origin or the limit changed.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        origin: DVec2,
        limit: usize,
    ) {
        if self.uploaded == Some((origin, limit)) {
            return;
        }
        let sizes: Vec<usize> = self.prepared.layers.iter().map(|l| l.len()).collect();
        let alloc = allocation(&sizes, limit);
        let n: usize = alloc.iter().sum();
        let mut inst = Vec::with_capacity(n);
        for (l, k) in self.prepared.layers.iter().zip(&alloc) {
            for i in 0..*k {
                let p = l.pos[i];
                inst.push(Instance {
                    p: [
                        (p[0] - origin.x) as f32,
                        (p[1] - origin.y) as f32,
                        l.z[i],
                        l.radius_px,
                    ],
                    mode: [l.color[i], u32::from(l.absolute), l.spacing_m.to_bits(), 0],
                });
            }
        }
        if inst.len() as u64 > self.cap {
            self.cap = (inst.len() as u64).next_power_of_two();
            self.buffer = Self::buffer(device, self.cap);
        }
        if !inst.is_empty() {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&inst));
        }
        self.count = inst.len() as u32;
        self.uploaded = Some((origin, limit));
    }

    /// Discs drawn by the last frame.
    pub fn count(&self) -> u32 {
        self.count
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if self.count == 0 {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..4, 0..self.count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::points::Point;

    fn grid(n: usize, step: f64) -> PointSet {
        let mut s = PointSet::default();
        for i in 0..n {
            let mut p = Point::at([(i % 100) as f64 * step, (i / 100) as f64 * step]);
            p.color = [i as u8, 0, 0, 255];
            s.push(p);
        }
        s
    }

    #[test]
    fn limits_follow_the_mode() {
        assert_eq!(point_limit(&Caps::software(None)), 200_000);
        assert_eq!(point_limit(&Caps::hardware()), 2_000_000);
    }

    #[test]
    fn rank_is_a_function_of_the_position() {
        assert_eq!(point_rank([1.5, 2.5], 0), point_rank([1.5, 2.5], 0));
        assert_ne!(point_rank([1.5, 2.5], 0), point_rank([2.5, 1.5], 0));
        assert_ne!(point_rank([1.5, 2.5], 0), point_rank([1.5, 2.5], 1));
        assert_eq!(point_rank([0.0, -0.0], 3), point_rank([-0.0, 0.0], 3));
    }

    #[test]
    fn allocation_respects_the_limit_and_is_proportional() {
        assert_eq!(allocation(&[10, 20], 100), vec![10, 20]);
        assert_eq!(allocation(&[100, 300], 100), vec![25, 75]);
        assert_eq!(allocation(&[], 100), Vec::<usize>::new());
        assert_eq!(allocation(&[5, 5], 0), vec![0, 0]);
        for limit in [1usize, 7, 99, 1000, 200_000] {
            let a = allocation(&[123_457, 1, 99_999, 333], limit);
            assert!(a.iter().sum::<usize>() <= limit);
        }
    }

    #[test]
    fn decimation_keeps_nested_stable_subsets() {
        let set = Arc::new(grid(5000, 1.0));
        let layer = PointLayer::new(set.clone(), [255, 0, 0, 255]);
        let p = PreparedPoints::build(std::slice::from_ref(&layer));
        assert_eq!(p.total(), 5000);
        // The same points every time.
        assert_eq!(p, PreparedPoints::build(std::slice::from_ref(&layer)));
        let small = p.drawn(500);
        let big = p.drawn(2000);
        assert_eq!(small[0].len(), 500);
        assert_eq!(big[0].len(), 2000);
        assert_eq!(
            &big[0][..500],
            &small[0][..],
            "a larger limit keeps a superset"
        );
        // The kept points spread over the whole set (not the first indices).
        let max = *small[0].iter().max().expect("points");
        assert!(max > 4000, "{max}");
        // Removing points does not change which of the others are kept first.
        let mut fewer = PointSet::default();
        for i in (0..5000).filter(|i| i % 2 == 0) {
            fewer.push(set.get(i).expect("point"));
        }
        let q = PreparedPoints::build(&[PointLayer::new(Arc::new(fewer), [0; 4])]);
        let a: Vec<[f64; 2]> = p.layers[0]
            .pos
            .iter()
            .copied()
            .filter(|v| (v[0] as usize + 100 * v[1] as usize).is_multiple_of(2))
            .collect();
        assert_eq!(a, q.layers[0].pos, "the relative order is the rank order");
    }

    #[test]
    fn points_of_a_node_stand_on_the_ground() {
        let mut s = grid(3, 1.0);
        s.z = vec![1200.0; 3];
        let layers = ground_layers(Arc::new(s), [1, 2, 3, 255]);
        let p = PreparedPoints::build(&layers);
        assert_eq!(p.layers.len(), 1);
        assert_eq!(p.layers[0].z, [0.0; 3]);
        assert!(!p.layers[0].absolute);
        assert_eq!(p.layers[0].color, [pack([1, 2, 3, 255]); 3]);
        assert_eq!(p.layers[0].radius_px, DEFAULT_POINT_RADIUS_PX);
    }

    #[test]
    fn places_have_their_own_colours_and_sizes() {
        let mut s = grid(9, 1.0);
        s.class = vec![0, 305, 301, 302, 304, 304, 107, 107, 201];
        s.scale[6] = 1.0;
        s.scale[7] = 0.3;
        let people = vec![-1.0, 0.0, 10.0, 400.0, 6400.0, 1e6, -1.0, -1.0, -1.0];
        s.extra.set(PEOPLE_COLUMN, people);
        let layers = ground_layers(Arc::new(s), [1, 2, 3, 255]);
        let sizes: Vec<(f32, usize)> = layers
            .iter()
            .map(|l| (l.radius_px, l.points.len()))
            .collect();
        // first the point that is no place
        assert_eq!(
            sizes,
            [(3.0, 1), (2.0, 2), (3.0, 2), (4.0, 1), (5.0, 1), (9.0, 2)]
        );
        assert_eq!(layers[0].color, Some([1, 2, 3, 255]));
        assert!(layers[1..].iter().all(|l| l.color.is_none()));
        assert!(layers.iter().all(|l| l.z == PointZ::Ground));
        assert_eq!(ground_layers(Arc::default(), [0; 4]).len(), 1);
    }

    #[test]
    fn places_know_the_distance_to_their_neighbours() {
        let mut s = grid(9, 700.0);
        s.pos = (0..9)
            .map(|i| [f64::from(i % 3) * 700.0, f64::from(i / 3) * 700.0])
            .collect();
        s.class = vec![302; 9];
        let of = |s: &PointSet| ground_layers(Arc::new(s.clone()), [0; 4]);
        assert!(of(&s).iter().all(|l| l.spacing_m == 700.0));
        // plants keep their size, and one place alone has no neighbour
        s.class = vec![0; 9];
        assert_eq!(of(&s)[0].spacing_m, 0.0);
        s.class[4] = 302;
        assert!(of(&s).iter().all(|l| l.spacing_m == 0.0));
    }

    #[test]
    fn build_cleans_and_colours() {
        let mut s = grid(10, 1.0);
        s.pos[3] = [f64::NAN, 0.0];
        s.z[4] = f32::INFINITY;
        s.color.truncate(5);
        let layer = PointLayer {
            points: Arc::new(s),
            color: None,
            radius_px: f32::NAN,
            z: PointZ::Absolute,
            spacing_m: 0.0,
            seed: 9,
        };
        let p = PreparedPoints::build(&[layer]);
        let l = &p.layers[0];
        assert_eq!(l.len(), 9);
        assert!(!l.index.contains(&3));
        assert_eq!(l.radius_px, 3.0);
        assert!(l.absolute);
        assert!(l.z.iter().all(|z| z.is_finite()));
        for (k, i) in l.index.iter().enumerate() {
            let want = if *i < 5 {
                pack([*i as u8, 0, 0, 255])
            } else {
                pack([255; 4])
            };
            assert_eq!(l.color[k], want);
        }
        let mut r = PointLayer::new(Arc::new(grid(1, 1.0)), [1, 2, 3, 4]);
        r.radius_px = 100.0;
        assert_eq!(PreparedPoints::build(&[r]).layers[0].radius_px, 32.0);
    }
}
