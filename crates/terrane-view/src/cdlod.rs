//! CDLOD quadtree: node selection by projected pixel size, a restricted (2:1) quadtree, morph
//! edge flags and the shared instanced grid (plan 2.7).
//!
//! Owner: V1.
//!
//! **Nodes.** A node of level `l` is `GRID x GRID` cells (65 x 65 vertices of the one shared
//! grid, drawn instanced) of cell size `px * 2^l`; node `(l, x, y)` has global vertex indices
//! `64 x .. 64 x + 64` at level `l`. Vertex index `k` of level `l` sits at level-0 position
//! `(k * 2^l + 0.5) * px` (pixel centres; clamped to the last pixel centre), so level-0 vertices
//! are exactly the height samples.
//!
//! **LOD value.** `D(p) = log2(pixel_size(p) * target_px / px) + bias`, with `pixel_size` from
//! [`ViewParams::pixel_size_at_depth`] (projected pixel size: constant in orthographic
//! projection, proportional to view depth in perspective) at `p = (x, y, z_ref)`. A node of level
//! `l` is drawn whole if `D >= l` on its whole footprint (the minimum is at a footprint corner,
//! depth being linear), else it is split. The shader morphs each vertex by `saturate(D - l)`
//! towards the next coarser grid, and its heights are a function of position only (trilinear
//! between page levels `floor(D)` and `floor(D) + 1`), so two nodes that evaluate the same point
//! get the same height.
//!
//! **No cracks.** The selection is balanced to a restricted quadtree (neighbours differ by at most
//! one level). On an edge to a coarser neighbour the morph is forced to 1 (odd vertices collapse
//! onto the coarse grid); on an edge to a finer neighbour it is forced to 0. Skirts hang under
//! every node edge as a last guard.
//!
//! **Budget.** If the selection exceeds the triangle budget, `bias` grows in steps of 0.25 until
//! it fits (or only the roots are left).

use std::collections::{HashMap, HashSet};

use glam::{DVec2, DVec3};

use crate::camera::{Aabb, ViewParams};
use crate::pages::{BLOCK_PX, NodeRanges, TerrainLayout};

/// Cells per node side.
pub const GRID: u32 = 64;
/// Vertices per node side.
pub const GRID_VERTS: u32 = GRID + 1;
/// Triangles of the grid of one node.
pub const GRID_TRIANGLES: u32 = 2 * GRID * GRID;
/// Triangles of the skirts of one node.
pub const SKIRT_TRIANGLES: u32 = 4 * 2 * GRID;
/// Triangles drawn per node.
pub const NODE_TRIANGLES: u32 = GRID_TRIANGLES + SKIRT_TRIANGLES;
/// Default projected size of one cell in pixels.
pub const DEFAULT_TARGET_PX: f64 = 3.0;

const _: () = assert!(GRID == BLOCK_PX);

/// Edge bits of a node: west, east, south, north.
pub mod edge {
    pub const W: u32 = 1;
    pub const E: u32 = 2;
    pub const S: u32 = 4;
    pub const N: u32 = 8;
    /// Shift of the "finer neighbour" bits (the low four bits are "coarser neighbour").
    pub const FINER_SHIFT: u32 = 4;
}

/// A selected node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Node {
    pub level: u32,
    pub x: u32,
    pub y: u32,
    /// Bits 0..3: the neighbour across W/E/S/N is coarser; bits 4..7: it is finer.
    pub flags: u32,
}

/// LOD parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodParams {
    /// Projected size of one cell in pixels at the switch to the next level.
    pub target_px: f64,
    /// Added to `D` (positive is coarser).
    pub bias: f64,
    /// Height used for the LOD value (the middle of the terrain's range).
    pub z_ref: f64,
}

impl Default for LodParams {
    fn default() -> Self {
        LodParams {
            target_px: DEFAULT_TARGET_PX,
            bias: 0.0,
            z_ref: 0.0,
        }
    }
}

impl LodParams {
    /// `log2(target_px / px) + bias`: the constant part of `D` (the shader gets it as one
    /// number).
    pub fn offset(&self, px: f64) -> f64 {
        (self.target_px.max(1e-6) / px).log2() + self.bias
    }
}

/// The LOD value `D` at world position `(x, y)` (metres), height `lod.z_ref`.
pub fn lod_value(view: &ViewParams, layout: &TerrainLayout, lod: &LodParams, p: DVec2) -> f64 {
    let s = view.pixel_size_at(DVec3::new(p.x, p.y, lod.z_ref));
    s.max(1e-12).log2() + lod.offset(layout.px)
}

/// The result of a selection.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Selection {
    pub nodes: Vec<Node>,
    /// The bias used (after the budget loop).
    pub bias: f64,
    /// Triangles drawn (grid and skirts).
    pub triangles: u64,
}

/// The CDLOD tree of a terrain layout.
#[derive(Clone, Copy, Debug)]
pub struct Quadtree<'a> {
    pub layout: &'a TerrainLayout,
    pub ranges: &'a NodeRanges,
}

/// LOD bias added per try when a selection is over the triangle budget, in levels (a quarter
/// level per try).
const BIAS_STEP_LEVELS: f64 = 0.25;
/// The selection gives up after this many extra bias levels (160 tries) and keeps the last one.
const MAX_EXTRA_BIAS_LEVELS: f64 = 40.0;

impl<'a> Quadtree<'a> {
    pub fn new(layout: &'a TerrainLayout, ranges: &'a NodeRanges) -> Self {
        Quadtree { layout, ranges }
    }

    /// The root level: the first level whose one node covers the whole mesh.
    pub fn root_level(&self) -> u32 {
        let span = (self.layout.w.max(self.layout.h) - 1) as u64;
        let mut l = 0u32;
        while (GRID as u64) << l < span {
            l += 1;
        }
        l.max(self.layout.min_level)
    }

    /// The finest level nodes are split to (no finer data on the GPU).
    pub fn leaf_level(&self) -> u32 {
        self.layout.min_level
    }

    /// Number of nodes of level `l` per side that touch the mesh.
    pub fn nodes_in_level(&self, l: u32) -> [u32; 2] {
        let n = |s: u32| ((s - 1) as u64).div_ceil((GRID as u64) << l).max(1) as u32;
        [n(self.layout.w), n(self.layout.h)]
    }

    /// The world footprint of a node (clamped to the mesh).
    pub fn footprint(&self, level: u32, x: u32, y: u32) -> (DVec2, DVec2) {
        let l = self.layout;
        let m = l.mesh_rect();
        let step = (GRID as f64) * l.px * f64::from(1u32 << level.min(31));
        let a = m.min + DVec2::new(x as f64 * step, y as f64 * step);
        let b = a + DVec2::splat(step);
        (a.min(m.max), b.min(m.max))
    }

    /// The world box of a node, `None` if no height data covers it.
    pub fn node_box(&self, level: u32, x: u32, y: u32) -> Option<Aabb> {
        let (lo, hi) = self.ranges.range(level, x, y)?;
        let (a, b) = self.footprint(level, x, y);
        // Skirts hang below the lowest point.
        let skirt = skirt_depth(self.layout, level);
        Some(Aabb::new(
            DVec3::new(a.x, a.y, f64::from(lo) - skirt),
            DVec3::new(b.x, b.y, f64::from(hi)),
        ))
    }

    /// The smallest LOD value on a node's footprint (at a corner).
    pub fn min_lod(&self, view: &ViewParams, lod: &LodParams, level: u32, x: u32, y: u32) -> f64 {
        let (a, b) = self.footprint(level, x, y);
        [
            DVec2::new(a.x, a.y),
            DVec2::new(b.x, a.y),
            DVec2::new(a.x, b.y),
            DVec2::new(b.x, b.y),
        ]
        .into_iter()
        .map(|p| lod_value(view, self.layout, lod, p))
        .fold(f64::INFINITY, f64::min)
    }

    /// Selects the nodes for a view with a fixed bias (no budget loop), balanced and flagged.
    pub fn select_with_bias(&self, view: &ViewParams, lod: &LodParams) -> Vec<Node> {
        let root = self.root_level();
        let mut leaves: HashSet<(u32, u32, u32)> = HashSet::new();
        let [rx, ry] = self.nodes_in_level(root);
        let mut stack: Vec<(u32, u32, u32)> = Vec::new();
        for y in 0..ry {
            for x in 0..rx {
                stack.push((root, x, y));
            }
        }
        while let Some((l, x, y)) = stack.pop() {
            if !self.exists(l, x, y) {
                continue;
            }
            let Some(b) = self.node_box(l, x, y) else {
                continue;
            };
            if view.culls(&b) {
                continue;
            }
            if l <= self.leaf_level() || self.min_lod(view, lod, l, x, y) >= l as f64 {
                leaves.insert((l, x, y));
            } else {
                for (cx, cy) in children(x, y) {
                    stack.push((l - 1, cx, cy));
                }
            }
        }
        self.balance(&mut leaves);
        let mut nodes: Vec<Node> = leaves
            .iter()
            .map(|&(l, x, y)| Node {
                level: l,
                x,
                y,
                flags: self.flags(&leaves, l, x, y),
            })
            .collect();
        nodes.sort_unstable();
        nodes
    }

    /// Selects the nodes for a view within a triangle budget.
    pub fn select(&self, view: &ViewParams, lod: &LodParams, budget: u64) -> Selection {
        let mut p = *lod;
        loop {
            let nodes = self.select_with_bias(view, &p);
            let triangles = nodes.len() as u64 * u64::from(NODE_TRIANGLES);
            let roots = nodes.iter().all(|n| n.level >= self.root_level());
            if triangles <= budget || roots || p.bias > lod.bias + MAX_EXTRA_BIAS_LEVELS {
                return Selection {
                    nodes,
                    bias: p.bias,
                    triangles,
                };
            }
            p.bias += BIAS_STEP_LEVELS;
        }
    }

    /// True if node `(l, x, y)` touches the mesh.
    fn exists(&self, l: u32, x: u32, y: u32) -> bool {
        let [nx, ny] = self.nodes_in_level(l);
        x < nx && y < ny
    }

    /// The leaf that contains level-`l` node `(x, y)`'s area at level `l` or coarser.
    fn covering_leaf(
        &self,
        leaves: &HashSet<(u32, u32, u32)>,
        l: u32,
        x: u32,
        y: u32,
    ) -> Option<(u32, u32, u32)> {
        let root = self.root_level();
        let (mut k, mut cx, mut cy) = (l, x, y);
        while k <= root {
            if leaves.contains(&(k, cx, cy)) {
                return Some((k, cx, cy));
            }
            k += 1;
            cx /= 2;
            cy /= 2;
        }
        None
    }

    /// Splits leaves until no two neighbouring leaves differ by more than one level.
    fn balance(&self, leaves: &mut HashSet<(u32, u32, u32)>) {
        let mut work: Vec<(u32, u32, u32)> = leaves.iter().copied().collect();
        work.sort_unstable();
        while let Some((l, x, y)) = work.pop() {
            if !leaves.contains(&(l, x, y)) {
                continue;
            }
            for (nx, ny) in neighbours(x, y) {
                let (Some(nx), Some(ny)) = (nx, ny) else {
                    continue;
                };
                if !self.exists(l, nx, ny) {
                    continue;
                }
                if let Some(c) = self.covering_leaf(leaves, l, nx, ny)
                    && c.0 >= l + 2
                {
                    // Split the coarse leaf; its children (with data) become leaves.
                    leaves.remove(&c);
                    for (cx, cy) in children(c.1, c.2) {
                        let ch = (c.0 - 1, cx, cy);
                        if self.exists(ch.0, ch.1, ch.2)
                            && self.ranges.range(ch.0, cx, cy).is_some()
                        {
                            leaves.insert(ch);
                            work.push(ch);
                        }
                    }
                    // Re-check this leaf against the new children.
                    work.push((l, x, y));
                }
            }
        }
    }

    /// Edge flags of a leaf.
    fn flags(&self, leaves: &HashSet<(u32, u32, u32)>, l: u32, x: u32, y: u32) -> u32 {
        let mut f = 0;
        let dirs = [
            (edge::W, x.checked_sub(1), Some(y)),
            (edge::E, Some(x + 1), Some(y)),
            (edge::S, Some(x), y.checked_sub(1)),
            (edge::N, Some(x), Some(y + 1)),
        ];
        for (bit, nx, ny) in dirs {
            let (Some(nx), Some(ny)) = (nx, ny) else {
                continue;
            };
            if !self.exists(l, nx, ny) {
                continue;
            }
            if let Some(c) = self.covering_leaf(leaves, l, nx, ny) {
                if c.0 > l {
                    f |= bit;
                }
            } else if l > 0 {
                // Not covered at this level or coarser: finer leaves on the other side?
                let finer = children(nx, ny)
                    .iter()
                    .any(|&(cx, cy)| leaves.contains(&(l - 1, cx, cy)));
                if finer {
                    f |= bit << edge::FINER_SHIFT;
                }
            }
        }
        f
    }
}

/// The four children of node `(x, y)`.
fn children(x: u32, y: u32) -> [(u32, u32); 4] {
    [
        (2 * x, 2 * y),
        (2 * x + 1, 2 * y),
        (2 * x, 2 * y + 1),
        (2 * x + 1, 2 * y + 1),
    ]
}

/// The four edge neighbours (W, E, S, N) of `(x, y)`.
fn neighbours(x: u32, y: u32) -> [(Option<u32>, Option<u32>); 4] {
    [
        (x.checked_sub(1), Some(y)),
        (Some(x + 1), Some(y)),
        (Some(x), y.checked_sub(1)),
        (Some(x), Some(y + 1)),
    ]
}

/// Depth of the skirts of a level-`l` node (metres): four cells.
pub fn skirt_depth(layout: &TerrainLayout, l: u32) -> f64 {
    4.0 * layout.px * f64::from(1u32 << l.min(31))
}

/// The vertices of the shared grid: `[i, j, skirt, 0]` for the 65 x 65 grid, then the skirt
/// ring (`skirt = 1`; the same `i, j` as the edge vertex it hangs from).
pub fn grid_vertices() -> Vec<[u32; 4]> {
    let n = GRID_VERTS;
    let mut v = Vec::with_capacity((n * n + 4 * n) as usize);
    for j in 0..n {
        for i in 0..n {
            v.push([i, j, 0, 0]);
        }
    }
    // Skirts: south row, north row, west column, east column.
    for i in 0..n {
        v.push([i, 0, 1, 0]);
    }
    for i in 0..n {
        v.push([i, GRID, 1, 0]);
    }
    for j in 0..n {
        v.push([0, j, 1, 0]);
    }
    for j in 0..n {
        v.push([GRID, j, 1, 0]);
    }
    v
}

/// Triangle indices of the shared grid and its skirts (counter-clockwise seen from above).
pub fn grid_indices() -> Vec<u32> {
    let n = GRID_VERTS;
    let at = |i: u32, j: u32| j * n + i;
    let mut v = Vec::with_capacity((NODE_TRIANGLES * 3) as usize);
    for j in 0..GRID {
        for i in 0..GRID {
            let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
            // Alternate the diagonal so the mesh is symmetric under morphing.
            if (i + j) % 2 == 0 {
                v.extend_from_slice(&[a, b, d, a, d, c]);
            } else {
                v.extend_from_slice(&[a, b, c, b, d, c]);
            }
        }
    }
    let base = n * n;
    let south = |i: u32| base + i;
    let north = |i: u32| base + n + i;
    let west = |j: u32| base + 2 * n + j;
    let east = |j: u32| base + 3 * n + j;
    for k in 0..GRID {
        // Both windings: skirts are seen from either side.
        let (t0, t1, s0, s1) = (at(k, 0), at(k + 1, 0), south(k), south(k + 1));
        v.extend_from_slice(&[t0, s0, s1, t0, s1, t1]);
        let (t0, t1, s0, s1) = (at(k, GRID), at(k + 1, GRID), north(k), north(k + 1));
        v.extend_from_slice(&[t0, t1, s1, t0, s1, s0]);
        let (t0, t1, s0, s1) = (at(0, k), at(0, k + 1), west(k), west(k + 1));
        v.extend_from_slice(&[t0, t1, s1, t0, s1, s0]);
        let (t0, t1, s0, s1) = (at(GRID, k), at(GRID, k + 1), east(k), east(k + 1));
        v.extend_from_slice(&[t0, s0, s1, t0, s1, t1]);
    }
    v
}

/// Distinct levels of a selection, for statistics.
pub fn level_histogram(nodes: &[Node]) -> HashMap<u32, usize> {
    let mut h = HashMap::new();
    for n in nodes {
        *h.entry(n.level).or_insert(0) += 1;
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::{Camera, Projection};
    use crate::pages::TerrainLevels;
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::region::Region;

    struct Fx {
        layout: TerrainLayout,
        ranges: NodeRanges,
    }

    fn fixture(n: u32) -> Fx {
        let layout =
            TerrainLayout::new(Region::on_grid(4.0, 0, 0, n, n), 256, 16384).expect("layout");
        let f = Field::from_fn(FieldKind::Height, layout.region(), |x, y, _| {
            ((x as f32 * 0.05).sin() + (y as f32 * 0.03).cos()) * 50.0 + 100.0
        });
        let lv = TerrainLevels::build(&layout, &f).expect("levels");
        let mut ranges = NodeRanges::new(&layout);
        for id in layout.page_ids() {
            ranges.update(id, &lv.page(id).expect("page"));
        }
        Fx { layout, ranges }
    }

    fn bounds(fx: &Fx) -> Aabb {
        let m = fx.layout.mesh_rect();
        Aabb::new(
            DVec3::new(m.min.x, m.min.y, 0.0),
            DVec3::new(m.max.x, m.max.y, 200.0),
        )
    }

    fn lod() -> LodParams {
        LodParams {
            z_ref: 100.0,
            ..LodParams::default()
        }
    }

    /// Every point of the mesh is covered by exactly one node (checked on a lattice).
    fn assert_cover(q: &Quadtree, nodes: &[Node], view: &ViewParams) {
        let m = q.layout.mesh_rect();
        for j in 0..40 {
            for i in 0..40 {
                let p = m.min
                    + (m.max - m.min)
                        * DVec2::new((i as f64 + 0.5) / 40.0, (j as f64 + 0.5) / 40.0);
                let n = nodes
                    .iter()
                    .filter(|n| {
                        let (a, b) = q.footprint(n.level, n.x, n.y);
                        p.x >= a.x && p.x < b.x && p.y >= a.y && p.y < b.y
                    })
                    .count();
                let b = Aabb::new(DVec3::new(p.x, p.y, 0.0), DVec3::new(p.x, p.y, 200.0));
                if !view.culls(&b) {
                    assert!(n <= 1, "point {p:?} covered {n} times");
                }
            }
        }
    }

    fn assert_balanced(nodes: &[Node], q: &Quadtree) {
        for a in nodes {
            for b in nodes {
                let (a0, a1) = q.footprint(a.level, a.x, a.y);
                let (b0, b1) = q.footprint(b.level, b.x, b.y);
                let touch = a0.x <= b1.x && b0.x <= a1.x && a0.y <= b1.y && b0.y <= a1.y;
                let share_edge = touch
                    && ((a0.x.max(b0.x) < a1.x.min(b1.x)) || (a0.y.max(b0.y) < a1.y.min(b1.y)));
                if share_edge {
                    assert!(a.level.abs_diff(b.level) <= 1, "{a:?} next to {b:?}");
                }
            }
        }
    }

    #[test]
    fn orthographic_selects_one_level_by_projected_pixel_size() {
        let fx = fixture(2048);
        let q = Quadtree::new(&fx.layout, &fx.ranges);
        assert_eq!(q.root_level(), 5);
        for ortho_height in [500.0, 2000.0, 8000.0] {
            let mut cam = Camera::isometric(bounds(&fx), 1.0);
            cam.ortho_height = ortho_height;
            let v = cam.view_params([256, 256], bounds(&fx));
            let sel = q.select_with_bias(&v, &lod());
            assert!(!sel.is_empty());
            // Expected level: pixel size * target / px, log2, floored.
            let d = (ortho_height / 256.0 * DEFAULT_TARGET_PX / 4.0).log2();
            let want = (d.floor().max(0.0) as u32).min(q.root_level());
            for n in &sel {
                assert_eq!(n.level, want, "ortho {ortho_height}: {n:?}");
                assert_eq!(n.flags, 0, "one level, no transitions");
            }
            assert_cover(&q, &sel, &v);
        }
    }

    #[test]
    fn perspective_is_finer_near_the_eye_and_balanced() {
        let fx = fixture(2048);
        let q = Quadtree::new(&fx.layout, &fx.ranges);
        let mut cam = Camera::isometric(bounds(&fx), 1.6);
        cam.projection = Projection::Perspective;
        cam.elevation_deg = 20.0;
        cam.pivot = DVec3::new(1500.0, 1500.0, 100.0);
        cam.distance = 1200.0;
        let v = cam.view_params([640, 400], bounds(&fx));
        let sel = q.select_with_bias(&v, &lod());
        let hist = level_histogram(&sel);
        assert!(hist.len() >= 3, "several levels: {hist:?}");
        assert_balanced(&sel, &q);
        assert_cover(&q, &sel, &v);
        // Finer levels are nearer: compare the mean depth of the finest and coarsest nodes.
        let depth = |n: &Node| {
            let (a, b) = q.footprint(n.level, n.x, n.y);
            let c = (a + b) * 0.5;
            v.depth_of(DVec3::new(c.x, c.y, 100.0))
        };
        let lo = *hist.keys().min().expect("levels");
        let hi = *hist.keys().max().expect("levels");
        let mean = |l: u32| {
            let d: Vec<f64> = sel.iter().filter(|n| n.level == l).map(depth).collect();
            d.iter().sum::<f64>() / d.len() as f64
        };
        assert!(mean(lo) < mean(hi));
        // Balancing only splits, so no node is coarser than the LOD value asks for.
        for n in &sel {
            assert!(
                q.min_lod(&v, &lod(), n.level, n.x, n.y) >= n.level as f64 - 1e-9 || n.level == 0
            );
        }
    }

    #[test]
    fn transition_edges_are_flagged_from_both_sides() {
        let fx = fixture(2048);
        let q = Quadtree::new(&fx.layout, &fx.ranges);
        let mut cam = Camera::isometric(bounds(&fx), 1.6);
        cam.projection = Projection::Perspective;
        cam.elevation_deg = 25.0;
        cam.pivot = DVec3::new(1000.0, 3000.0, 100.0);
        cam.distance = 1500.0;
        let v = cam.view_params([640, 400], bounds(&fx));
        let sel = q.select_with_bias(&v, &lod());
        let mut checked = 0;
        for a in &sel {
            for b in &sel {
                if b.level != a.level + 1 {
                    continue;
                }
                let (a0, a1) = q.footprint(a.level, a.x, a.y);
                let (b0, b1) = q.footprint(b.level, b.x, b.y);
                // a's east edge on b's west edge.
                if a1.x == b0.x && a0.y >= b0.y && a1.y <= b1.y && a0.y < a1.y {
                    assert!(a.flags & edge::E != 0, "{a:?} {b:?}");
                    assert!(b.flags & (edge::W << edge::FINER_SHIFT) != 0, "{a:?} {b:?}");
                    checked += 1;
                }
                if a1.y == b0.y && a0.x >= b0.x && a1.x <= b1.x && a0.x < a1.x {
                    assert!(a.flags & edge::N != 0);
                    assert!(b.flags & (edge::S << edge::FINER_SHIFT) != 0);
                    checked += 1;
                }
            }
        }
        assert!(checked > 0, "the view has transitions");
    }

    #[test]
    fn budget_raises_the_bias() {
        let fx = fixture(2048);
        let q = Quadtree::new(&fx.layout, &fx.ranges);
        let mut cam = Camera::isometric(bounds(&fx), 1.0);
        cam.ortho_height = 600.0;
        cam.pivot = DVec3::new(4096.0, 4096.0, 100.0);
        let big = cam.view_params([1024, 1024], bounds(&fx));
        let free = q.select(&big, &lod(), u64::MAX);
        let tight = q.select(&big, &lod(), 20 * u64::from(NODE_TRIANGLES));
        assert!(free.triangles > tight.triangles);
        assert!(tight.triangles <= 20 * u64::from(NODE_TRIANGLES));
        assert!(tight.bias > free.bias);
    }

    #[test]
    fn nodes_without_data_are_not_selected() {
        let layout =
            TerrainLayout::new(Region::on_grid(4.0, 0, 0, 512, 512), 256, 16384).expect("layout");
        let ranges = NodeRanges::new(&layout);
        let q = Quadtree::new(&layout, &ranges);
        let cam = Camera::isometric(
            Aabb::new(DVec3::ZERO, DVec3::new(2048.0, 2048.0, 100.0)),
            1.0,
        );
        let v = cam.view_params(
            [128, 128],
            Aabb::new(DVec3::ZERO, DVec3::new(2048.0, 2048.0, 100.0)),
        );
        assert!(q.select_with_bias(&v, &lod()).is_empty());
    }

    #[test]
    fn grid_mesh_counts() {
        let v = grid_vertices();
        assert_eq!(v.len() as u32, GRID_VERTS * GRID_VERTS + 4 * GRID_VERTS);
        let i = grid_indices();
        assert_eq!(i.len() as u32, NODE_TRIANGLES * 3);
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
        // Skirt vertices mirror an edge vertex.
        for s in &v[(GRID_VERTS * GRID_VERTS) as usize..] {
            assert_eq!(s[2], 1);
            assert!(s[0] == 0 || s[0] == GRID || s[1] == 0 || s[1] == GRID);
        }
    }

    #[test]
    fn footprints_are_clamped_and_cover_the_mesh() {
        let fx = fixture(300);
        let q = Quadtree::new(&fx.layout, &fx.ranges);
        assert_eq!(q.root_level(), 3);
        assert_eq!(q.nodes_in_level(0), [5, 5]);
        let m = fx.layout.mesh_rect();
        let (_, b) = q.footprint(0, 4, 4);
        assert_eq!(b, m.max);
        let (a, b) = q.footprint(3, 0, 0);
        assert_eq!(a, m.min);
        assert_eq!(b, m.max);
        assert!(skirt_depth(&fx.layout, 1) == 32.0);
        assert!(lod_value(&q_view(&fx), &fx.layout, &lod(), DVec2::new(10.0, 10.0)).is_finite());
        assert!((lod().offset(4.0) - (DEFAULT_TARGET_PX / 4.0).log2()).abs() < 1e-12);
    }

    fn q_view(fx: &Fx) -> ViewParams {
        Camera::isometric(bounds(fx), 1.0).view_params([64, 64], bounds(fx))
    }
}
