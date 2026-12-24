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
//! towards the next coarser grid, with `D` taken at the coarse vertex the vertex moves to: the
//! four vertices of a 2 x 2 block move by the same amount, so no triangle collapses onto three
//! distinct points (a T-junction), and its heights are a function of position only (trilinear
//! between page levels `floor(D)` and `floor(D) + 1`), so two nodes that evaluate the same point
//! get the same height.
//!
//! **No cracks, no skirts.** The selection is balanced to a restricted quadtree (neighbours
//! differ by at most one level). On an edge to a coarser neighbour the morph is forced to 1 (odd
//! vertices collapse onto the coarse grid); on an edge to a finer neighbour it is forced to 0, on
//! the edge and on the inner part of the row next to it (else that row could collapse onto the
//! edge and leave thin vertical triangles along it). Then the two sides of every shared edge
//! have the same vertex positions, and because the heights are a function of position only, the
//! same heights: the mesh is watertight. There are
//! no skirts: nothing hangs below the surface, not between nodes and not at the outer edge of the
//! terrain, so the terrain shows as one plane-like surface from every side.
//!
//! **Culling boxes.** The box of a node holds every height the node and the finer nodes under it
//! can draw: the range of its block and of every finer block under it, and the ranges of the
//! coarser blocks above it up to page level `floor(D) + 1` (`D` at its largest on the
//! footprint). A coarser texel near the node edge also takes in terrain outside the node, so the
//! blended surface can go below or above the range of the node's own block.
//!
//! **Globe.** With [`MeshDomain::Globe`] the same tree covers the planet map: the mesh reaches
//! the pixel edges (`[0, W] x [0, H]` in local metres, the date line and the poles), node boxes
//! and LOD values come from the node's patch on the sphere ([`GlobeMap::patch_bounds`]), nodes
//! behind the globe's horizon are culled, and the west and east edge nodes are neighbours across
//! the date line (when the node grid meets it), so balance and morph flags hold there too.
//!
//! **Budget.** If the selection exceeds the triangle budget, `bias` grows in steps of 0.25 until
//! it fits (or only the roots are left).

use std::collections::{HashMap, HashSet};

use glam::{DVec2, DVec3};

use crate::camera::{Aabb, ViewParams};
use crate::globe::{GlobeMap, PatchBounds, behind_horizon};
use crate::pages::{BLOCK_PX, NodeRanges, RangeSpan, TerrainLayout, union_range};

/// Cells per node side.
pub const GRID: u32 = 64;
/// Vertices per node side.
pub const GRID_VERTS: u32 = GRID + 1;
/// Triangles of the grid of one node.
pub const GRID_TRIANGLES: u32 = 2 * GRID * GRID;
/// Triangles drawn per node: the grid only (no skirts).
pub const NODE_TRIANGLES: u32 = GRID_TRIANGLES;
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
    /// Triangles drawn.
    pub triangles: u64,
}

/// Where the mesh is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum MeshDomain {
    /// The flat terrain in world metres, between the first and the last pixel centre.
    #[default]
    Flat,
    /// The Globe view: local metres from pixel edge to pixel edge, wrapped onto the sphere.
    Globe(GlobeMap),
}

/// The CDLOD tree of a terrain layout.
#[derive(Clone, Copy, Debug)]
pub struct Quadtree<'a> {
    pub layout: &'a TerrainLayout,
    pub ranges: &'a NodeRanges,
    pub domain: MeshDomain,
}

/// LOD bias added per try when a selection is over the triangle budget, in levels (a quarter
/// level per try).
const BIAS_STEP_LEVELS: f64 = 0.25;
/// The selection gives up after this many extra bias levels (160 tries) and keeps the last one.
const MAX_EXTRA_BIAS_LEVELS: f64 = 40.0;

impl<'a> Quadtree<'a> {
    pub fn new(layout: &'a TerrainLayout, ranges: &'a NodeRanges) -> Self {
        Quadtree {
            layout,
            ranges,
            domain: MeshDomain::Flat,
        }
    }

    /// The same tree on another mesh domain.
    pub fn with_domain(self, domain: MeshDomain) -> Self {
        Quadtree { domain, ..self }
    }

    /// Level-0 cells of the mesh per side: between pixel centres on the flat terrain, between
    /// pixel edges on the globe.
    fn mesh_cells(&self) -> [u32; 2] {
        let (w, h) = (self.layout.w, self.layout.h);
        match self.domain {
            MeshDomain::Flat => [w - 1, h - 1],
            MeshDomain::Globe(_) => [w, h],
        }
    }

    /// The root level: the first level whose one node covers the whole mesh.
    pub fn root_level(&self) -> u32 {
        let [cw, ch] = self.mesh_cells();
        let span = u64::from(cw.max(ch));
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
        let n = |cells: u32| u64::from(cells).div_ceil((GRID as u64) << l).max(1) as u32;
        let [cw, ch] = self.mesh_cells();
        [n(cw), n(ch)]
    }

    /// The footprint of a node, clamped to the mesh: world metres on the flat terrain, local
    /// metres on the globe.
    pub fn footprint(&self, level: u32, x: u32, y: u32) -> (DVec2, DVec2) {
        let l = self.layout;
        let m = match self.domain {
            MeshDomain::Flat => l.mesh_rect(),
            MeshDomain::Globe(g) => {
                terrane_core::region::DRect::new(DVec2::ZERO, DVec2::new(g.width_m, g.height_m))
            }
        };
        let step = (GRID as f64) * l.px * f64::from(1u32 << level.min(31));
        let a = m.min + DVec2::new(x as f64 * step, y as f64 * step);
        let b = a + DVec2::splat(step);
        (a.min(m.max), b.min(m.max))
    }

    /// The world box of a node for culling, `None` if no height data covers it. It holds every
    /// height that the node, or a finer node under it, can draw for this view (see "Culling
    /// boxes" in the module documentation).
    pub fn node_box(
        &self,
        view: &ViewParams,
        lod: &LodParams,
        level: u32,
        x: u32,
        y: u32,
    ) -> Option<Aabb> {
        if let MeshDomain::Globe(map) = self.domain {
            return self.globe_patch(&map, level, x, y).map(|p| p.aabb);
        }
        let mut range = Some(self.ranges.span_range(RangeSpan::Subtree, level, x, y)?);
        // The shader blends page levels floor(D) and floor(D) + 1 (clamped to the last level).
        let (_, max_lod) = self.lod_range(view, lod, level, x, y);
        let last = self.layout.max_level().max(level);
        let top = (max_lod.floor() + 1.0).clamp(f64::from(level), f64::from(last)) as u32;
        for coarser in level + 1..=top {
            let up = (coarser - level).min(31);
            range = union_range(range, self.ranges.range(coarser, x >> up, y >> up));
        }
        let (lo, hi) = range?;
        let (a, b) = self.footprint(level, x, y);
        Some(Aabb::new(
            DVec3::new(a.x, a.y, f64::from(lo)),
            DVec3::new(b.x, b.y, f64::from(hi)),
        ))
    }

    /// The bounds of a node's patch on the globe. Its heights are those of its subtree and of
    /// every coarser block above it: the shader may blend any coarser page level in, and near
    /// the date line and the poles it reads heights from the other side of the node.
    fn globe_patch(&self, map: &GlobeMap, level: u32, x: u32, y: u32) -> Option<PatchBounds> {
        let mut range = Some(self.ranges.span_range(RangeSpan::Subtree, level, x, y)?);
        for coarser in level + 1..=self.layout.max_level().max(level) {
            let up = (coarser - level).min(31);
            range = union_range(range, self.ranges.range(coarser, x >> up, y >> up));
        }
        let (lo, hi) = range?;
        let (a, b) = self.footprint(level, x, y);
        Some(map.patch_bounds(a, b, f64::from(lo), f64::from(hi)))
    }

    /// True if a node cannot be seen: outside the view, or behind the globe's horizon.
    fn hidden(&self, view: &ViewParams, b: &Aabb, level: u32, x: u32, y: u32) -> bool {
        if view.culls(b) {
            return true;
        }
        let MeshDomain::Globe(map) = self.domain else {
            return false;
        };
        let lowest = self.ranges.total().map_or(0.0, |(lo, _)| f64::from(lo));
        self.globe_patch(&map, level, x, y)
            .is_some_and(|p| behind_horizon(view, map.radius_at(lowest), p.center, p.radius))
    }

    /// The smallest LOD value on a node's footprint: at a corner on the flat terrain, at the
    /// nearest point of the patch's bounding sphere on the globe.
    pub fn min_lod(&self, view: &ViewParams, lod: &LodParams, level: u32, x: u32, y: u32) -> f64 {
        if let MeshDomain::Globe(map) = self.domain {
            let Some(p) = self.globe_patch(&map, level, x, y) else {
                return f64::INFINITY;
            };
            let depth = (view.depth_of(p.center) - p.radius).max(view.near);
            return view.pixel_size_at_depth(depth).max(1e-12).log2() + lod.offset(self.layout.px);
        }
        self.lod_range(view, lod, level, x, y).0
    }

    /// The smallest and the largest LOD value on a node's footprint. Both are at corners: the
    /// view depth is linear on the footprint and `D` grows with it.
    fn lod_range(
        &self,
        view: &ViewParams,
        lod: &LodParams,
        level: u32,
        x: u32,
        y: u32,
    ) -> (f64, f64) {
        let (a, b) = self.footprint(level, x, y);
        [
            DVec2::new(a.x, a.y),
            DVec2::new(b.x, a.y),
            DVec2::new(a.x, b.y),
            DVec2::new(b.x, b.y),
        ]
        .into_iter()
        .map(|p| lod_value(view, self.layout, lod, p))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), d| {
            (lo.min(d), hi.max(d))
        })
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
            let Some(b) = self.node_box(view, lod, l, x, y) else {
                continue;
            };
            if self.hidden(view, &b, l, x, y) {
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
            for (nx, ny) in self.neighbours(l, x, y) {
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
        let bits = [edge::W, edge::E, edge::S, edge::N];
        for (bit, (nx, ny)) in bits.into_iter().zip(self.neighbours(l, x, y)) {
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

impl Quadtree<'_> {
    /// The four edge neighbours (W, E, S, N) of node `(l, x, y)`. On the globe the first and
    /// the last column are neighbours across the date line when the level's node grid ends
    /// exactly on it.
    fn neighbours(&self, l: u32, x: u32, y: u32) -> [(Option<u32>, Option<u32>); 4] {
        let mut n = neighbours(x, y);
        let wraps = matches!(self.domain, MeshDomain::Globe(_))
            && u64::from(self.layout.w).is_multiple_of(u64::from(GRID) << l);
        if wraps {
            let columns = self.nodes_in_level(l)[0];
            if x == 0 {
                n[0].0 = Some(columns - 1);
            }
            if x + 1 == columns {
                n[1].0 = Some(0);
            }
        }
        n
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

/// The vertices of the shared grid: `[i, j, 0, 0]` for the 65 x 65 grid, row by row from the
/// south. The last two components are not used (the vertex layout of the shaders is 4 x u32).
pub fn grid_vertices() -> Vec<[u32; 4]> {
    let n = GRID_VERTS;
    let mut v = Vec::with_capacity((n * n) as usize);
    for j in 0..n {
        for i in 0..n {
            v.push([i, j, 0, 0]);
        }
    }
    v
}

/// Triangle indices of the shared grid (counter-clockwise seen from above).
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
    use crate::pages::{GUTTER, PageId, TerrainLevels};
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::region::Region;

    struct Fx {
        layout: TerrainLayout,
        ranges: NodeRanges,
        /// The texels of every page (with gutters), as uploaded.
        pages: HashMap<PageId, Vec<f32>>,
    }

    /// A smooth `n x n` terrain of rolling hills.
    fn fixture(n: u32) -> Fx {
        fixture_with(n, |x, y| {
            ((x as f32 * 0.05).sin() + (y as f32 * 0.03).cos()) * 50.0 + 100.0
        })
    }

    /// An `n x n` terrain of square plateaus (200 m) on a plain (0 m). Every plateau ends 5
    /// level-0 pixels past a level-1 node edge: the node blocks (with their gutters) inside a
    /// plateau are flat, but the coarser texels at their edges also take in the plain.
    fn cliff_fixture(n: u32) -> Fx {
        let on_plateau = |i: u32| (3..261).contains(&(i % 512));
        fixture_with(n, move |x, y| {
            if on_plateau(x) && on_plateau(y) {
                200.0
            } else {
                0.0
            }
        })
    }

    fn fixture_with(n: u32, height: impl Fn(u32, u32) -> f32) -> Fx {
        let layout =
            TerrainLayout::new(Region::on_grid(4.0, 0, 0, n, n), 256, 16384).expect("layout");
        let f = Field::from_fn(FieldKind::Height, layout.region(), |x, y, _| height(x, y));
        let lv = TerrainLevels::build(&layout, &f).expect("levels");
        let mut ranges = NodeRanges::new(&layout);
        let mut pages = HashMap::new();
        for id in layout.page_ids() {
            let texels = lv.page(id).expect("page");
            ranges.update(id, &texels);
            pages.insert(id, texels);
        }
        Fx {
            layout,
            ranges,
            pages,
        }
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

    /// A 2,048 x 1,024 planet map (pixel 4 m) of rolling hills and its globe (relief 1).
    fn planet() -> (Fx, GlobeMap) {
        let layout =
            TerrainLayout::new(Region::on_grid(4.0, 0, 0, 2048, 1024), 256, 16384).expect("layout");
        let f = Field::from_fn(FieldKind::Height, layout.region(), |x, y, _| {
            ((x as f32 * 0.05).sin() + (y as f32 * 0.03).cos()) * 50.0 + 100.0
        });
        let lv = TerrainLevels::build(&layout, &f).expect("levels");
        let mut ranges = NodeRanges::new(&layout);
        for id in layout.page_ids() {
            ranges.update(id, &lv.page(id).expect("page"));
        }
        let map = GlobeMap::of_layout(&layout, 1.0, 0.0);
        let fx = Fx {
            layout,
            ranges,
            pages: HashMap::new(),
        };
        (fx, map)
    }

    fn globe_view(map: &GlobeMap, lon_deg: f64, distance_r: f64) -> ViewParams {
        let cam = crate::globe::GlobeCamera {
            lon_deg,
            lat_deg: 10.0,
            distance_r,
            projection: Projection::Perspective,
            ..crate::globe::GlobeCamera::default()
        };
        cam.view_params([640, 400], map, map.radius_at(200.0))
    }

    #[test]
    fn the_globe_mesh_reaches_the_date_line_and_the_poles() {
        let (fx, map) = planet();
        let q = Quadtree::new(&fx.layout, &fx.ranges).with_domain(MeshDomain::Globe(map));
        let root = q.root_level();
        assert_eq!(q.nodes_in_level(root), [1, 1]);
        assert_eq!(
            q.footprint(root, 0, 0),
            (DVec2::ZERO, DVec2::new(8192.0, 4096.0))
        );
        // The flat tree of the same layout ends at the last pixel centre.
        let flat = Quadtree::new(&fx.layout, &fx.ranges);
        assert_eq!(flat.footprint(root, 0, 0).1, DVec2::new(8190.0, 4094.0));
    }

    #[test]
    fn the_far_side_of_the_globe_is_not_selected() {
        let (fx, map) = planet();
        let q = Quadtree::new(&fx.layout, &fx.ranges).with_domain(MeshDomain::Globe(map));
        let v = globe_view(&map, 0.0, 3.0);
        let sel = q.select_with_bias(&v, &lod());
        assert!(!sel.is_empty());
        assert_balanced(&sel, &q);
        for n in &sel {
            let (a, b) = q.footprint(n.level, n.x, n.y);
            let (lon_a, lat_a) = map.lon_lat(DVec2::new(a.x, a.y));
            let (lon_b, lat_b) = map.lon_lat(DVec2::new(b.x.min(map.width_m - 1e-6), b.y));
            // The view looks at longitude 0: nodes wholly beyond +-100 degrees (away from the
            // poles, where the patch bounds are loose) are behind the horizon.
            let far = lon_a.to_degrees() > 100.0 || lon_b.to_degrees() < -100.0;
            let tropic = lat_a.to_degrees() > -40.0 && lat_b.to_degrees() < 40.0;
            assert!(!(far && tropic), "{n:?} on the far side");
        }
        // Finer nodes are nearer the view centre (longitude 0, latitude 10).
        let centre = crate::globe::unit_of(0.0, 10f64.to_radians());
        let hist = level_histogram(&sel);
        assert!(hist.len() >= 2, "several levels: {hist:?}");
        let mean_angle = |l: u32| {
            let a: Vec<f64> = sel
                .iter()
                .filter(|n| n.level == l)
                .map(|n| {
                    let (a, b) = q.footprint(n.level, n.x, n.y);
                    map.unit((a + b) * 0.5).angle_between(centre)
                })
                .collect();
            a.iter().sum::<f64>() / a.len() as f64
        };
        let (lo, hi) = (hist.keys().min().copied(), hist.keys().max().copied());
        assert!(mean_angle(lo.expect("levels")) < mean_angle(hi.expect("levels")));
    }

    #[test]
    fn nodes_across_the_date_line_are_balanced_and_flagged() {
        let (fx, map) = planet();
        let q = Quadtree::new(&fx.layout, &fx.ranges).with_domain(MeshDomain::Globe(map));
        let mut transitions = 0;
        // Views 60 to 80 degrees off the date line, where the levels change along it; coarse
        // cells (24 px) so that the views have several levels.
        let coarse = LodParams {
            target_px: 24.0,
            ..lod()
        };
        for (lon, dist) in [(100.0, 1.3), (110.0, 1.6), (-115.0, 1.3)] {
            let sel = q.select_with_bias(&globe_view(&map, lon, dist), &coarse);
            let columns = |n: &Node| q.nodes_in_level(n.level)[0];
            let west: Vec<&Node> = sel.iter().filter(|n| n.x == 0).collect();
            let east: Vec<&Node> = sel.iter().filter(|n| n.x + 1 == columns(n)).collect();
            assert!(
                !west.is_empty() && !east.is_empty(),
                "lon {lon}: both sides drawn"
            );
            for w in &west {
                for e in &east {
                    let (w0, w1) = q.footprint(w.level, w.x, w.y);
                    let (e0, e1) = q.footprint(e.level, e.x, e.y);
                    if w0.y.max(e0.y) >= w1.y.min(e1.y) {
                        continue;
                    }
                    assert!(w.level.abs_diff(e.level) <= 1, "{w:?} across from {e:?}");
                    if e.level == w.level + 1 {
                        assert!(w.flags & edge::W != 0, "{w:?} {e:?}");
                        assert!(e.flags & (edge::E << edge::FINER_SHIFT) != 0, "{w:?} {e:?}");
                        transitions += 1;
                    }
                    if w.level == e.level + 1 {
                        assert!(e.flags & edge::E != 0, "{w:?} {e:?}");
                        assert!(w.flags & (edge::W << edge::FINER_SHIFT) != 0, "{w:?} {e:?}");
                        transitions += 1;
                    }
                }
            }
        }
        assert!(
            transitions > 0,
            "the views have level changes on the date line"
        );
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
        assert_eq!(v.len() as u32, GRID_VERTS * GRID_VERTS);
        assert!(v.iter().all(|p| p[0] <= GRID && p[1] <= GRID && p[2] == 0));
        let i = grid_indices();
        assert_eq!(i.len() as u32, NODE_TRIANGLES * 3);
        assert_eq!(NODE_TRIANGLES, GRID_TRIANGLES);
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
    }

    /// The grid of a node is one sheet with no skirts: every triangle has a positive area seen
    /// from above (counter-clockwise, so the underside is the back face), every edge on the
    /// border of the node belongs to exactly one triangle and every inner edge to exactly two.
    /// Skirts (walls under the node edges, also on the outer edge of the terrain) fail this.
    #[test]
    fn grid_is_one_sheet_without_skirts() {
        let v = grid_vertices();
        let i = grid_indices();
        let mut uses: HashMap<(u32, u32), u32> = HashMap::new();
        for t in i.chunks(3) {
            let p = |k: u32| {
                let q = v[k as usize];
                DVec2::new(f64::from(q[0]), f64::from(q[1]))
            };
            let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
            assert!(
                (b - a).perp_dot(c - a) > 0.0,
                "triangle {t:?} is not counter-clockwise"
            );
            for (x, y) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *uses.entry((x.min(y), x.max(y))).or_insert(0) += 1;
            }
        }
        // An edge along the border: both ends on the same border line.
        let along_border = |a: u32, b: u32| {
            let (p, q) = (v[a as usize], v[b as usize]);
            (p[0] == q[0] && p[0] % GRID == 0) || (p[1] == q[1] && p[1] % GRID == 0)
        };
        let mut border = 0;
        for (&(a, b), &n) in &uses {
            if along_border(a, b) {
                assert_eq!(n, 1, "border edge {a}-{b}");
                border += 1;
            } else {
                assert_eq!(n, 2, "inner edge {a}-{b}");
            }
        }
        assert_eq!(border, 4 * GRID);
    }

    /// The bilinear height of page level `l` at local position `pos`, as the shader's
    /// `height_at_level` reads it (all pages are resident).
    fn level_height(fx: &Fx, l: u32, pos: DVec2) -> f64 {
        let layout = &fx.layout;
        let c = pos / (layout.px * f64::from(1u32 << l));
        let page = f64::from(layout.page_px);
        let n = layout.pages_in_level(l);
        let pg = [
            (c.x / page).floor().clamp(0.0, f64::from(n[0] - 1)),
            (c.y / page).floor().clamp(0.0, f64::from(n[1] - 1)),
        ];
        let texels = &fx.pages[&PageId::new(l, pg[0] as u32, pg[1] as u32)];
        let side = layout.texels() as usize;
        let t = c - DVec2::splat(0.5) - DVec2::from(pg) * page + DVec2::splat(f64::from(GUTTER));
        let (i0, f) = (t.floor(), t - t.floor());
        let at = |dx: f64, dy: f64| {
            let ix = (i0.x + dx).clamp(0.0, (side - 1) as f64) as usize;
            let iy = (i0.y + dy).clamp(0.0, (side - 1) as f64) as usize;
            f64::from(texels[iy * side + ix])
        };
        let south = at(0.0, 0.0) + (at(1.0, 0.0) - at(0.0, 0.0)) * f.x;
        let north = at(0.0, 1.0) + (at(1.0, 1.0) - at(0.0, 1.0)) * f.x;
        south + (north - south) * f.y
    }

    /// The height the shader draws at world position `p` (`height_lod`: trilinear between page
    /// levels `floor(D)` and `floor(D) + 1`).
    fn drawn_height(fx: &Fx, view: &ViewParams, p: DVec2) -> f64 {
        let layout = &fx.layout;
        let (first, last) = (layout.min_level, layout.max_level());
        let d = lod_value(view, layout, &lod(), p).clamp(f64::from(first), f64::from(last));
        let l0 = d.floor() as u32;
        let l1 = (l0 + 1).min(last);
        let pos = p - layout.origin;
        let h0 = level_height(fx, l0, pos);
        let f = d - d.floor();
        if f <= 0.0 || l1 == l0 {
            return h0;
        }
        h0 + (level_height(fx, l1, pos) - h0) * f
    }

    /// The box of every selected node holds the height of every vertex the node draws, also
    /// where the shader blends in a coarser page level whose texels at the node edge take in
    /// terrain outside the node. The boxes have no skirt margin: none goes below the lowest
    /// point of the terrain.
    #[test]
    fn node_boxes_hold_every_drawn_height() {
        let fx = cliff_fixture(2048);
        let q = Quadtree::new(&fx.layout, &fx.ranges);
        let (lowest, _) = fx.ranges.total().expect("range");
        let mut outside_own_block = 0;
        for v in many_views(&fx) {
            for n in q.select_with_bias(&v, &lod()) {
                let b = q.node_box(&v, &lod(), n.level, n.x, n.y).expect("box");
                assert!(
                    b.min.z >= f64::from(lowest),
                    "{n:?} hangs below the terrain"
                );
                let (own_lo, own_hi) = fx.ranges.range(n.level, n.x, n.y).expect("range");
                for k in 0..GRID_VERTS * GRID_VERTS {
                    let p = surface_xy(&q, &v, &lod(), &n, k % GRID_VERTS, k / GRID_VERTS);
                    let h = drawn_height(&fx, &v, p);
                    let tolerance = 1e-3;
                    assert!(
                        h >= b.min.z - tolerance && h <= b.max.z + tolerance,
                        "{n:?}: height {h} at {p} is outside {:?}",
                        (b.min.z, b.max.z)
                    );
                    if h < f64::from(own_lo) - tolerance || h > f64::from(own_hi) + tolerance {
                        outside_own_block += 1;
                    }
                }
            }
        }
        // The fixture makes the case that the range of the node's own block does not cover.
        assert!(
            outside_own_block > 0,
            "no vertex outside its own block range"
        );
    }

    /// The box of a node holds the boxes of the finer nodes under it, so culling a node never
    /// removes a part of a finer node that is in view.
    #[test]
    fn node_boxes_hold_the_boxes_of_the_nodes_under_them() {
        let fx = cliff_fixture(2048);
        let q = Quadtree::new(&fx.layout, &fx.ranges);
        for v in many_views(&fx) {
            for n in q.select_with_bias(&v, &lod()) {
                let b = q.node_box(&v, &lod(), n.level, n.x, n.y).expect("box");
                for up in 1..=q.root_level().saturating_sub(n.level) {
                    let a = q
                        .node_box(&v, &lod(), n.level + up, n.x >> up, n.y >> up)
                        .expect("ancestor box");
                    assert!(
                        a.min.z <= b.min.z && a.max.z >= b.max.z,
                        "{n:?}: ancestor {up} up"
                    );
                }
            }
        }
    }

    /// The local position of level-`l` vertex `k` (the shader's `mesh_pos`).
    fn mesh_pos(layout: &TerrainLayout, k: [u32; 2], l: u32) -> DVec2 {
        let px = layout.px;
        let hi = DVec2::new(f64::from(layout.w) - 0.5, f64::from(layout.h) - 0.5) * px;
        let fine = DVec2::new(f64::from(k[0] << l), f64::from(k[1] << l));
        ((fine + DVec2::splat(0.5)) * px).clamp(DVec2::splat(0.5 * px), hi)
    }

    /// The morphed world position of grid vertex `(i, j)` of `node`, as the shader's
    /// `cdlod_surface` computes it. The height is a function of this position only, so two
    /// vertices at the same position have the same height.
    fn surface_xy(
        q: &Quadtree,
        view: &ViewParams,
        lod: &LodParams,
        n: &Node,
        i: u32,
        j: u32,
    ) -> DVec2 {
        let layout = q.layout;
        let l = n.level;
        let k = [n.x * GRID + i, n.y * GRID + j];
        let p_l = mesh_pos(layout, k, l);
        let p_c = mesh_pos(layout, [k[0] & !1, k[1] & !1], l);
        let mut m =
            (lod_value(view, layout, lod, layout.origin + p_c) - f64::from(l)).clamp(0.0, 1.0);
        let on = [i == 0, i == GRID, j == 0, j == GRID];
        let (inner_col, inner_row) = (i > 0 && i < GRID, j > 0 && j < GRID);
        let near = [
            on[0] || (i == 1 && inner_row),
            on[1] || (i == GRID - 1 && inner_row),
            on[2] || (j == 1 && inner_col),
            on[3] || (j == GRID - 1 && inner_col),
        ];
        let bits = [edge::W, edge::E, edge::S, edge::N];
        if (0..4).any(|e| near[e] && n.flags & (bits[e] << edge::FINER_SHIFT) != 0) {
            m = 0.0;
        }
        if (0..4).any(|e| on[e] && n.flags & bits[e] != 0) {
            m = 1.0;
        }
        let xy = if m >= 1.0 { p_c } else { p_l + (p_c - p_l) * m };
        layout.origin + xy
    }

    /// The distinct morphed positions of the vertices on one edge of a node (`axis` 0: the west
    /// or east edge, a line of constant x; 1: the south or north edge), sorted along the edge
    /// and limited to `[from, to]` along it.
    #[allow(clippy::too_many_arguments)]
    fn edge_points(
        q: &Quadtree,
        view: &ViewParams,
        lod: &LodParams,
        n: &Node,
        axis: usize,
        far: bool,
        from: f64,
        to: f64,
    ) -> Vec<DVec2> {
        let fixed = if far { GRID } else { 0 };
        let mut p: Vec<DVec2> = (0..GRID_VERTS)
            .map(|t| {
                let (i, j) = if axis == 0 { (fixed, t) } else { (t, fixed) };
                surface_xy(q, view, lod, n, i, j)
            })
            .filter(|p| {
                let s = if axis == 0 { p.y } else { p.x };
                s >= from && s <= to
            })
            .collect();
        p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        p.dedup();
        p
    }

    /// Checks that the two sides of every edge between two selected nodes have the same
    /// morphed vertex positions (bit-equal), so the mesh has no crack and needs no skirt.
    /// Returns the number of shared edges between nodes of different levels.
    fn assert_watertight(
        q: &Quadtree,
        view: &ViewParams,
        lod: &LodParams,
        nodes: &[Node],
    ) -> usize {
        let mut transitions = 0;
        for a in nodes {
            for b in nodes {
                let (a0, a1) = q.footprint(a.level, a.x, a.y);
                let (b0, b1) = q.footprint(b.level, b.x, b.y);
                // b east of a (axis 0) or b north of a (axis 1).
                for axis in 0..2 {
                    let (along, across) = (1 - axis, axis);
                    if a1[across] != b0[across] {
                        continue;
                    }
                    let from = a0[along].max(b0[along]);
                    let to = a1[along].min(b1[along]);
                    if from >= to {
                        continue;
                    }
                    let pa = edge_points(q, view, lod, a, axis, true, from, to);
                    let pb = edge_points(q, view, lod, b, axis, false, from, to);
                    assert!(pa.len() >= 2, "{a:?} {b:?}");
                    assert_eq!(pa, pb, "crack between {a:?} and {b:?}");
                    if a.level != b.level {
                        transitions += 1;
                    }
                }
            }
        }
        transitions
    }

    /// 64 perspective views (four pivots, four azimuths, four elevations and distances, low
    /// over the terrain to high above it) and the isometric orthographic view.
    fn many_views(fx: &Fx) -> Vec<ViewParams> {
        let mut views = Vec::new();
        let pivots = [
            (1500.0, 1500.0),
            (4096.0, 4096.0),
            (300.0, 7800.0),
            (8000.0, 200.0),
        ];
        for (i, &(px, py)) in pivots.iter().enumerate() {
            for az in [0.0, 30.0, 135.0, 250.0] {
                for (el, dist) in [(10.0, 600.0), (25.0, 1500.0), (60.0, 3000.0), (1.0, 400.0)] {
                    let mut cam = Camera::isometric(bounds(fx), 1.6);
                    cam.projection = Projection::Perspective;
                    cam.pivot = DVec3::new(px, py, 100.0 + 40.0 * i as f64);
                    cam.azimuth_deg = az;
                    cam.elevation_deg = el;
                    cam.distance = dist;
                    views.push(cam.view_params([320, 200], bounds(fx)));
                }
            }
        }
        views.push(q_view(fx));
        views
    }

    #[test]
    fn neighbouring_nodes_meet_without_cracks_at_every_level_transition() {
        let fx = fixture(2048);
        let q = Quadtree::new(&fx.layout, &fx.ranges);
        let mut transitions = 0;
        for v in many_views(&fx) {
            let sel = q.select_with_bias(&v, &lod());
            assert_balanced(&sel, &q);
            transitions += assert_watertight(&q, &v, &lod(), &sel);
        }
        assert!(
            transitions > 100,
            "only {transitions} level transitions checked"
        );
    }

    /// After the morph, every triangle of every node faces up (positive area seen from above)
    /// or has collapsed to a line between at most two distinct points. A collapsed triangle with
    /// three distinct points is a thin vertical wall (its middle point is at its own height, not
    /// on the line between the others), and its middle point is a T-junction where the
    /// rasterizer can leave a pinhole. Both show from below. This found walls one cell wide
    /// along edges with a finer neighbour (the row next to the edge collapsed onto it), and
    /// small walls where two vertices of one 2 x 2 block morphed by different amounts.
    #[test]
    fn morphed_triangles_make_no_vertical_walls() {
        let fx = fixture(2048);
        let q = Quadtree::new(&fx.layout, &fx.ranges);
        let idx = grid_indices();
        let mut triangles = 0u64;
        for v in many_views(&fx) {
            for n in q.select_with_bias(&v, &lod()) {
                let p: Vec<DVec2> = (0..GRID_VERTS * GRID_VERTS)
                    .map(|k| surface_xy(&q, &v, &lod(), &n, k % GRID_VERTS, k / GRID_VERTS))
                    .collect();
                for t in idx.chunks(3) {
                    let (a, b, c) = (p[t[0] as usize], p[t[1] as usize], p[t[2] as usize]);
                    let area = (b - a).perp_dot(c - a);
                    assert!(
                        area >= 0.0,
                        "{n:?}: triangle {t:?} turned over ({a} {b} {c})"
                    );
                    let distinct = b != a && c != a && c != b;
                    assert!(
                        area > 0.0 || !distinct,
                        "{n:?}: triangle {t:?} is a vertical wall ({a} {b} {c})"
                    );
                    triangles += 1;
                }
            }
        }
        assert!(triangles > 1_000_000, "{triangles} triangles checked");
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
        assert!(lod_value(&q_view(&fx), &fx.layout, &lod(), DVec2::new(10.0, 10.0)).is_finite());
        assert!((lod().offset(4.0) - (DEFAULT_TARGET_PX / 4.0).log2()).abs() < 1e-12);
    }

    fn q_view(fx: &Fx) -> ViewParams {
        Camera::isometric(bounds(fx), 1.0).view_params([64, 64], bounds(fx))
    }
}
