//! Adaptive terrain mesh by greedy insertion (plan 5 "Formats", plan 11 idea L10, package HL10).
//!
//! Owner: HL10.
//!
//! Method: Garland and Heckbert, "Fast Polygonal Approximation of Terrains and Height Fields",
//! CMU-CS-95-181 (1995), algorithm III: a Delaunay triangulation of a few grid points, one
//! candidate per triangle (the grid point inside it with the largest vertical error against the
//! triangle's plane), and a priority queue of the candidates. The point with the largest error
//! is inserted, the triangulation is made Delaunay again by edge flips (Lawson), and only the
//! changed triangles are scanned again. Insertion stops when the largest error is at most
//! [`MeshLimits::max_error`] or the next insertion would pass [`MeshLimits::max_triangles`].
//!
//! Determinism: the grid points have integer coordinates, so the orientation and in-circle
//! tests are exact integer arithmetic (no epsilon, no robustness question). Ties of equal error
//! break by the lower cell index (`y * width + x`), then by the lower triangle slot, so the mesh
//! depends on the heights only.
//!
//! Tiles join: a [`TileBorder`] fixes the vertices of the four sides before the interior is
//! meshed. Each side is simplified on its own by one-dimensional greedy insertion
//! ([`simplify_side`]) of the same samples, so two tiles that share a side choose the same
//! vertices, and their meshes meet without cracks or T-junctions. Interior insertion never adds
//! a vertex on the border. A flat tile keeps only its four corners: 2 triangles.
//!
//! [`TerrainMesh`] is the assembled result (world metres, z up) that the GLB writer
//! ([`crate::io::glb`]) and [`TerrainMesh::write_obj`] write. fogleman/hmm (MIT) implements the
//! same paper; it was not followed (see docs/dev/handoff/HL10.md).

use crate::io::common::{IoError, IoResult};
use std::cmp::{Ordering, Reverse};
use std::collections::BinaryHeap;
use std::io::Write;

/// Limits of one meshing run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshLimits {
    /// Largest vertical distance (height units, metres) between a grid point and the mesh.
    pub max_error: f64,
    /// Largest number of triangles (at least 2, the two triangles of the corners).
    pub max_triangles: usize,
}

/// The heights of a rectangle of grid points, row-major, row 0 first (south in a build).
#[derive(Clone, Copy, Debug)]
pub struct HeightGrid<'a> {
    width: u32,
    height: u32,
    values: &'a [f32],
}

impl<'a> HeightGrid<'a> {
    /// A grid of `width x height` points; at least 2 x 2, `values.len() == width * height`.
    pub fn new(width: u32, height: u32, values: &'a [f32]) -> IoResult<Self> {
        if width < 2 || height < 2 {
            return Err(IoError::Invalid(format!(
                "an adaptive mesh needs at least 2 x 2 points, got {width} x {height}"
            )));
        }
        if values.len() as u64 != u64::from(width) * u64::from(height) {
            return Err(IoError::Invalid(format!(
                "{} heights for a {width} x {height} grid",
                values.len()
            )));
        }
        Ok(Self {
            width,
            height,
            values,
        })
    }

    /// Points per row.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Rows.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The height at `(x, y)`; a value that is not finite counts as 0.
    pub fn at(&self, x: u32, y: u32) -> f64 {
        let v = self.values[(y as usize) * (self.width as usize) + x as usize];
        if v.is_finite() { f64::from(v) } else { 0.0 }
    }
}

/// The fixed vertices of the four sides of a tile, as offsets along each side (both corners
/// included, increasing). South and north run west to east (x), west and east run south to
/// north (y).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileBorder {
    pub south: Vec<u32>,
    pub north: Vec<u32>,
    pub west: Vec<u32>,
    pub east: Vec<u32>,
}

impl TileBorder {
    /// Simplifies each side of `grid` with [`simplify_side`]; `max_inserted` caps the vertices
    /// each side adds between its corners.
    pub fn simplify(grid: &HeightGrid<'_>, max_error: f64, max_inserted: usize) -> Self {
        let (w, h) = (grid.width, grid.height);
        let side = |n: u32, at: &dyn Fn(u32) -> f64| simplify_side(n, at, max_error, max_inserted);
        Self {
            south: side(w, &|i| grid.at(i, 0)),
            north: side(w, &|i| grid.at(i, h - 1)),
            west: side(h, &|i| grid.at(0, i)),
            east: side(h, &|i| grid.at(w - 1, i)),
        }
    }

    /// Vertices the border adds between the corners.
    fn inserted(&self) -> usize {
        [&self.south, &self.north, &self.west, &self.east]
            .iter()
            .map(|s| s.len().saturating_sub(2))
            .sum()
    }
}

/// The mesh of one tile: vertices as grid points, triangles counter-clockwise seen from above
/// (x east, y north).
#[derive(Clone, Debug, PartialEq)]
pub struct TileMesh {
    pub vertices: Vec<[u32; 2]>,
    pub triangles: Vec<[u32; 3]>,
    /// The error of each interior point when it was inserted, in insertion order (each
    /// insertion added two triangles).
    pub insertion_errors: Vec<f64>,
}

impl TileMesh {
    /// What [`share_insertions`] needs of this mesh.
    pub fn record(self) -> InsertionRecord {
        InsertionRecord {
            border_triangles: self.triangles.len() - 2 * self.insertion_errors.len(),
            errors: self.insertion_errors,
        }
    }
}

/// The insertions of a tile meshed on its own: its triangles before the first interior
/// insertion (corners and border) and the error of each interior insertion, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct InsertionRecord {
    pub border_triangles: usize,
    pub errors: Vec<f64>,
}

impl InsertionRecord {
    /// The triangle limit that replays the first `insertions` interior insertions.
    pub fn triangles_after(&self, insertions: usize) -> usize {
        self.border_triangles + 2 * insertions
    }
}

/// Shares a triangle budget between tiles meshed on their own (Garland and Heckbert's greedy
/// order, applied across tiles): `tiles[i]` records tile `i` meshed with a budget at least as
/// large as its share. Returns how many interior insertions each tile keeps so that
/// all tiles together have at most `max_triangles` triangles and the kept insertions are those
/// with the largest errors. An insertion's error is taken as the smallest error of its tile's
/// insertions up to it, so each tile keeps a prefix of its own order. Ties at the cut are all
/// left out, so the result does not depend on the tile order.
pub fn share_insertions(tiles: &[InsertionRecord], max_triangles: usize) -> Vec<usize> {
    let border: usize = tiles.iter().map(|t| t.border_triangles).sum();
    let allowed = max_triangles.saturating_sub(border) / 2;
    let prefix: Vec<Vec<f64>> = tiles.iter().map(|t| running_min(&t.errors)).collect();
    let total: usize = prefix.iter().map(Vec::len).sum();
    if total <= allowed {
        return prefix.iter().map(Vec::len).collect();
    }
    let mut all: Vec<f64> = prefix.iter().flatten().copied().collect();
    all.sort_unstable_by(|a, b| b.total_cmp(a));
    let cut = all[allowed];
    prefix
        .iter()
        .map(|p| p.iter().take_while(|&&e| e > cut).count())
        .collect()
}

fn running_min(values: &[f64]) -> Vec<f64> {
    values
        .iter()
        .scan(f64::INFINITY, |low, &v| {
            *low = low.min(v);
            Some(*low)
        })
        .collect()
}

/// Keeps the samples of a polyline of `n` samples (`at(i)` the value of sample `i`) that greedy
/// insertion needs so that linear interpolation between kept samples is within `max_error` of
/// every sample, adding at most `max_inserted` samples between the two ends. Returns the kept
/// indices in increasing order, `0` and `n - 1` included. Ties break by the lower index.
pub fn simplify_side(
    n: u32,
    at: &dyn Fn(u32) -> f64,
    max_error: f64,
    max_inserted: usize,
) -> Vec<u32> {
    let mut kept = vec![0, n.saturating_sub(1)];
    let mut queue = BinaryHeap::new();
    queue.extend(worst_sample(at, 0, n.saturating_sub(1)));
    while let Some(c) = queue.pop() {
        if f64::from_bits(c.error_bits) <= max_error || kept.len() - 2 >= max_inserted {
            break;
        }
        let (lo, hi, mid) = (c.lo, c.hi, c.index.0);
        kept.push(mid);
        queue.extend(worst_sample(at, lo, mid));
        queue.extend(worst_sample(at, mid, hi));
    }
    kept.sort_unstable();
    kept.dedup();
    kept
}

/// Meshes `grid` with the sides fixed to `border`, within `limits`. The border's vertices count
/// against the triangle limit first (each adds one triangle).
pub fn mesh_tile(
    grid: &HeightGrid<'_>,
    border: &TileBorder,
    limits: MeshLimits,
) -> IoResult<TileMesh> {
    check_border(grid, border)?;
    let mut mesher = Mesher::new(grid);
    mesher.insert_border(border);
    mesher.scan_all();
    mesher.refine(limits);
    Ok(mesher.into_tile_mesh())
}

/// The largest vertical distance between a grid point and the mesh (every point, the border
/// and the vertices included).
pub fn mesh_max_error(grid: &HeightGrid<'_>, mesh: &TileMesh) -> f64 {
    let corner = |i: u32| {
        let [x, y] = mesh.vertices[i as usize];
        Point::new(x, y)
    };
    mesh.triangles
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(corner);
            let plane = Plane::through(grid, a, b, c);
            let mut worst = 0.0f64;
            for_each_point_in(a, b, c, |x, y| {
                worst = worst.max((grid.at(x, y) - plane.at(x, y)).abs());
            });
            worst
        })
        .fold(0.0, f64::max)
}

/// A triangle mesh of a terrain in parts (one per tile): positions in metres relative to an
/// origin, z up; unit normals; texture coordinates with `v = 0` at the southern edge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerrainMesh {
    pub parts: Vec<MeshPart>,
    /// Subtracted from world x and y (metres).
    pub origin: [f64; 2],
}

/// One part of a [`TerrainMesh`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshPart {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    /// Three vertex indices per triangle, counter-clockwise seen from above.
    pub indices: Vec<u32>,
}

impl TerrainMesh {
    /// Vertices of all parts.
    pub fn vertex_count(&self) -> u64 {
        self.parts.iter().map(|p| p.positions.len() as u64).sum()
    }

    /// Triangles of all parts.
    pub fn triangle_count(&self) -> u64 {
        self.parts.iter().map(|p| p.indices.len() as u64 / 3).sum()
    }

    /// Writes Wavefront OBJ text: one `o` group per part, `v`, `vt` and `vn` lines, faces with
    /// 1-based indices. `material` names a material of the `.mtl` file `mtllib` (both or
    /// neither).
    pub fn write_obj<W: Write>(&self, mut w: W, material: Option<(&str, &str)>) -> IoResult<()> {
        writeln!(
            w,
            "# Terrane adaptive mesh: {} vertices, {} triangles",
            self.vertex_count(),
            self.triangle_count()
        )?;
        writeln!(
            w,
            "# origin {} {} (metres, subtracted from x and y); z up",
            self.origin[0], self.origin[1]
        )?;
        if let Some((lib, _)) = material {
            writeln!(w, "mtllib {lib}")?;
        }
        let mut base = 1u64;
        for part in &self.parts {
            write_obj_part(&mut w, part, base, material.map(|m| m.1))?;
            base += part.positions.len() as u64;
        }
        w.flush()?;
        Ok(())
    }
}

fn write_obj_part<W: Write>(
    w: &mut W,
    part: &MeshPart,
    base: u64,
    material: Option<&str>,
) -> IoResult<()> {
    writeln!(w, "o {}", part.name)?;
    for p in &part.positions {
        writeln!(w, "v {} {} {}", p[0], p[1], p[2])?;
    }
    for t in &part.uvs {
        writeln!(w, "vt {} {}", t[0], t[1])?;
    }
    for n in &part.normals {
        writeln!(w, "vn {} {} {}", n[0], n[1], n[2])?;
    }
    if let Some(m) = material {
        writeln!(w, "usemtl {m}")?;
    }
    for t in part.indices.chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| base + u64::from(i));
        writeln!(w, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}")?;
    }
    Ok(())
}

// ---- one-dimensional greedy insertion ----

/// The worst sample strictly between `lo` and `hi`, as a queue entry (`None` when there is no
/// sample between them).
fn worst_sample(at: &dyn Fn(u32) -> f64, lo: u32, hi: u32) -> Option<SideCandidate> {
    if hi <= lo + 1 {
        return None;
    }
    let (z0, z1) = (at(lo), at(hi));
    let span = f64::from(hi - lo);
    let mut best: Option<(f64, u32)> = None;
    for i in lo + 1..hi {
        let t = f64::from(i - lo) / span;
        let err = (at(i) - (z0 + (z1 - z0) * t)).abs();
        if best.is_none_or(|(e, _)| err > e) {
            best = Some((err, i));
        }
    }
    best.map(|(err, i)| SideCandidate {
        error_bits: err.to_bits(),
        index: Reverse(i),
        lo,
        hi,
    })
}

/// A sample to insert on a side: ordered by error, then by the lower index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct SideCandidate {
    /// Bits of a non-negative f64: their order is the order of the values.
    error_bits: u64,
    index: Reverse<u32>,
    lo: u32,
    hi: u32,
}

fn check_border(grid: &HeightGrid<'_>, b: &TileBorder) -> IoResult<()> {
    let ok = |side: &[u32], n: u32| {
        side.first() == Some(&0)
            && side.last() == Some(&(n - 1))
            && side.windows(2).all(|p| p[0] < p[1])
    };
    if ok(&b.south, grid.width)
        && ok(&b.north, grid.width)
        && ok(&b.west, grid.height)
        && ok(&b.east, grid.height)
    {
        Ok(())
    } else {
        Err(IoError::Invalid(
            "tile border vertices must run from corner to corner, increasing".into(),
        ))
    }
}

// ---- exact geometry on grid points ----

/// A grid point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Point {
    x: i64,
    y: i64,
}

impl Point {
    fn new(x: u32, y: u32) -> Self {
        Self {
            x: i64::from(x),
            y: i64::from(y),
        }
    }
}

/// Twice the signed area of `a b c`: positive when counter-clockwise. Exact.
fn orient(a: Point, b: Point, c: Point) -> i64 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

/// Positive when `d` lies inside the circumcircle of the counter-clockwise triangle `a b c`.
/// Exact (i128; grid coordinates are below 2^31).
fn in_circle(a: Point, b: Point, c: Point, d: Point) -> i128 {
    let row = |p: Point| {
        let (x, y) = (i128::from(p.x - d.x), i128::from(p.y - d.y));
        (x, y, x * x + y * y)
    };
    let (ax, ay, aw) = row(a);
    let (bx, by, bw) = row(b);
    let (cx, cy, cw) = row(c);
    ax * (by * cw - bw * cy) - ay * (bx * cw - bw * cx) + aw * (bx * cy - by * cx)
}

/// The plane through three grid points and their heights, as `z = z0 + gx (x - x0) + gy (y - y0)`.
#[derive(Clone, Copy, Debug)]
struct Plane {
    origin: Point,
    z0: f64,
    gradient_x: f64,
    gradient_y: f64,
}

impl Plane {
    fn through(grid: &HeightGrid<'_>, a: Point, b: Point, c: Point) -> Self {
        let z = |p: Point| grid.at(p.x as u32, p.y as u32);
        let (za, zb, zc) = (z(a), z(b), z(c));
        let (bx, by) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let (cx, cy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
        let det = orient(a, b, c) as f64;
        Self {
            origin: a,
            z0: za,
            gradient_x: ((zb - za) * cy - (zc - za) * by) / det,
            gradient_y: (bx * (zc - za) - cx * (zb - za)) / det,
        }
    }

    fn at(&self, x: u32, y: u32) -> f64 {
        let dx = (i64::from(x) - self.origin.x) as f64;
        let dy = (i64::from(y) - self.origin.y) as f64;
        self.z0 + self.gradient_x * dx + self.gradient_y * dy
    }
}

/// Calls `f(x, y)` for every grid point inside or on the counter-clockwise triangle `a b c`,
/// row by row from the south, west to east.
fn for_each_point_in(a: Point, b: Point, c: Point, mut f: impl FnMut(u32, u32)) {
    let x0 = a.x.min(b.x).min(c.x);
    let x1 = a.x.max(b.x).max(c.x);
    let y0 = a.y.min(b.y).min(c.y);
    let y1 = a.y.max(b.y).max(c.y);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let p = Point { x, y };
            if orient(a, b, p) >= 0 && orient(b, c, p) >= 0 && orient(c, a, p) >= 0 {
                f(x as u32, y as u32);
            }
        }
    }
}

// ---- Delaunay greedy insertion ----

/// No neighbour (the tile border).
const NONE: u32 = u32::MAX;
/// Steps of a point-location walk before it falls back to a scan of every triangle; a walk on a
/// Delaunay triangulation never needs more than the number of triangles.
const WALK_STEPS_PER_TRIANGLE: usize = 1;

/// A triangle: vertices counter-clockwise; `next[i]` is the neighbour across the edge opposite
/// vertex `i`, that is the edge `(v[i+1], v[i+2])`.
#[derive(Clone, Copy, Debug)]
struct Triangle {
    v: [u32; 3],
    next: [u32; 3],
}

/// A grid point to insert: ordered by error, then by the lower cell index, then by the lower
/// triangle slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Candidate {
    error_bits: u64,
    cell: u32,
    triangle: u32,
    stamp: u32,
}

impl Ord for Candidate {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.error_bits, Reverse(self.cell), Reverse(self.triangle)).cmp(&(
            o.error_bits,
            Reverse(o.cell),
            Reverse(o.triangle),
        ))
    }
}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

struct Mesher<'g, 'a> {
    grid: &'g HeightGrid<'a>,
    points: Vec<Point>,
    triangles: Vec<Triangle>,
    /// Changes of each triangle slot; a queue entry with an older stamp is stale.
    stamps: Vec<u32>,
    /// Grid points that are vertices already.
    is_vertex: Vec<bool>,
    queue: BinaryHeap<Candidate>,
    /// Triangles changed by the current insertion (scanned again after it).
    changed: Vec<u32>,
    /// Errors of the interior insertions, in order.
    insertion_errors: Vec<f64>,
}

impl<'g, 'a> Mesher<'g, 'a> {
    /// The two triangles of the corners, split along the south-west to north-east diagonal.
    fn new(grid: &'g HeightGrid<'a>) -> Self {
        let (w, h) = (grid.width - 1, grid.height - 1);
        let mut m = Self {
            grid,
            points: Vec::new(),
            triangles: vec![
                Triangle {
                    v: [0, 1, 2],
                    next: [NONE, 1, NONE],
                },
                Triangle {
                    v: [0, 2, 3],
                    next: [NONE, NONE, 0],
                },
            ],
            stamps: vec![0, 0],
            is_vertex: vec![false; grid.width as usize * grid.height as usize],
            queue: BinaryHeap::new(),
            changed: Vec::new(),
            insertion_errors: Vec::new(),
        };
        for (x, y) in [(0, 0), (w, 0), (w, h), (0, h)] {
            m.add_vertex(Point::new(x, y));
        }
        m
    }

    fn add_vertex(&mut self, p: Point) -> u32 {
        let cell = self.cell(p);
        self.is_vertex[cell as usize] = true;
        self.points.push(p);
        (self.points.len() - 1) as u32
    }

    fn cell(&self, p: Point) -> u32 {
        (p.y as u32) * self.grid.width + p.x as u32
    }

    fn point_of_cell(&self, cell: u32) -> Point {
        Point::new(cell % self.grid.width, cell / self.grid.width)
    }

    fn corner(&self, t: u32, i: usize) -> Point {
        self.points[self.triangles[t as usize].v[i] as usize]
    }

    fn on_border(&self, x: u32, y: u32) -> bool {
        x == 0 || y == 0 || x == self.grid.width - 1 || y == self.grid.height - 1
    }

    /// Inserts the side vertices of `border` (corners are there already).
    fn insert_border(&mut self, border: &TileBorder) {
        let (w, h) = (self.grid.width - 1, self.grid.height - 1);
        let inner = |s: &[u32]| s[1..s.len() - 1].to_vec();
        let mut points = Vec::with_capacity(border.inserted());
        points.extend(inner(&border.south).into_iter().map(|x| Point::new(x, 0)));
        points.extend(inner(&border.east).into_iter().map(|y| Point::new(w, y)));
        points.extend(inner(&border.north).into_iter().map(|x| Point::new(x, h)));
        points.extend(inner(&border.west).into_iter().map(|y| Point::new(0, y)));
        for p in points {
            let t = self.locate(p);
            self.insert(p, t);
        }
        self.changed.clear();
    }

    /// The triangle that contains `p` (inside or on an edge): a visibility walk from the last
    /// triangle, a scan of all triangles if the walk does not end.
    fn locate(&self, p: Point) -> u32 {
        let mut t = (self.triangles.len() - 1) as u32;
        let steps = self.triangles.len() * WALK_STEPS_PER_TRIANGLE + 8;
        'walk: for _ in 0..steps {
            for i in 0..3 {
                let (a, b) = (self.corner(t, (i + 1) % 3), self.corner(t, (i + 2) % 3));
                let across = self.triangles[t as usize].next[i];
                if orient(a, b, p) < 0 && across != NONE {
                    t = across;
                    continue 'walk;
                }
            }
            return t;
        }
        (0..self.triangles.len() as u32)
            .find(|&t| {
                (0..3).all(|i| {
                    orient(self.corner(t, (i + 1) % 3), self.corner(t, (i + 2) % 3), p) >= 0
                })
            })
            .unwrap_or(0)
    }

    /// Scans every triangle for its candidate.
    fn scan_all(&mut self) {
        for t in 0..self.triangles.len() as u32 {
            self.scan(t);
        }
    }

    /// Greedy insertion until the error or triangle limit is reached.
    fn refine(&mut self, limits: MeshLimits) {
        while let Some(c) = self.queue.pop() {
            if self.stamps[c.triangle as usize] != c.stamp {
                continue;
            }
            let interior_split_adds = 2;
            if f64::from_bits(c.error_bits) <= limits.max_error
                || self.triangles.len() + interior_split_adds > limits.max_triangles
            {
                break;
            }
            let p = self.point_of_cell(c.cell);
            self.insertion_errors.push(f64::from_bits(c.error_bits));
            self.insert(p, c.triangle);
            let mut changed = std::mem::take(&mut self.changed);
            changed.sort_unstable();
            changed.dedup();
            for &t in &changed {
                self.scan(t);
            }
            changed.clear();
            self.changed = changed;
        }
    }

    /// Finds the candidate of triangle `t` and queues it (a new stamp makes older entries
    /// stale).
    fn scan(&mut self, t: u32) {
        self.stamps[t as usize] += 1;
        let [a, b, c] = [0, 1, 2].map(|i| self.corner(t, i));
        let plane = Plane::through(self.grid, a, b, c);
        let mut best: Option<(f64, u32)> = None;
        for_each_point_in(a, b, c, |x, y| {
            let cell = y * self.grid.width + x;
            if self.is_vertex[cell as usize] || self.on_border(x, y) {
                return;
            }
            let err = (self.grid.at(x, y) - plane.at(x, y)).abs();
            if best.is_none_or(|(e, bc)| err > e || (err == e && cell < bc)) {
                best = Some((err, cell));
            }
        });
        if let Some((err, cell)) = best {
            self.queue.push(Candidate {
                error_bits: err.to_bits(),
                cell,
                triangle: t,
                stamp: self.stamps[t as usize],
            });
        }
    }

    /// Inserts grid point `p`, which lies in triangle `t` (inside or on one edge), and restores
    /// the Delaunay property.
    fn insert(&mut self, p: Point, t: u32) {
        let on_edge = (0..3)
            .find(|&i| orient(self.corner(t, (i + 1) % 3), self.corner(t, (i + 2) % 3), p) == 0);
        let pi = self.add_vertex(p);
        let fresh = match on_edge {
            None => self.split_inside(t, pi),
            Some(i) => self.split_edge(t, i, pi),
        };
        for t in fresh {
            self.legalize(t);
        }
    }

    fn new_triangle(&mut self, v: [u32; 3], next: [u32; 3]) -> u32 {
        self.triangles.push(Triangle { v, next });
        self.stamps.push(0);
        (self.triangles.len() - 1) as u32
    }

    fn set(&mut self, t: u32, v: [u32; 3], next: [u32; 3]) {
        self.triangles[t as usize] = Triangle { v, next };
        self.changed.push(t);
    }

    /// Points neighbour `of`'s link that pointed to `old` at `new` (nothing for the border).
    fn relink(&mut self, of: u32, old: u32, new: u32) {
        if of == NONE {
            return;
        }
        for n in &mut self.triangles[of as usize].next {
            if *n == old {
                *n = new;
            }
        }
    }

    /// Splits `t = (a, b, c)` at an inner point into `(p, b, c)`, `(p, c, a)`, `(p, a, b)`.
    /// Every new triangle has `p` at index 0. Returns them.
    fn split_inside(&mut self, t: u32, p: u32) -> Vec<u32> {
        let Triangle {
            v: [a, b, c],
            next: [na, nb, nc],
        } = self.triangles[t as usize];
        let t1 = self.new_triangle([p, c, a], [nb, NONE, t]);
        let t2 = self.new_triangle([p, a, b], [nc, t, t1]);
        self.triangles[t1 as usize].next[1] = t2;
        self.set(t, [p, b, c], [na, t1, t2]);
        self.changed.extend([t1, t2]);
        self.relink(nb, t, t1);
        self.relink(nc, t, t2);
        vec![t, t1, t2]
    }

    /// Splits the edge opposite vertex `i` of `t` at `p`, and the neighbour across it.
    fn split_edge(&mut self, t: u32, i: usize, p: u32) -> Vec<u32> {
        let tri = self.triangles[t as usize];
        let (a, b, c) = (tri.v[i], tri.v[(i + 1) % 3], tri.v[(i + 2) % 3]);
        let (u, nb_t, nc_t) = (tri.next[i], tri.next[(i + 1) % 3], tri.next[(i + 2) % 3]);
        // t becomes (p, a, b); t1 = (p, c, a).
        let t1 = self.new_triangle([p, c, a], [nb_t, t, NONE]);
        self.set(t, [p, a, b], [nc_t, NONE, t1]);
        self.changed.push(t1);
        self.relink(nb_t, t, t1);
        if u == NONE {
            return vec![t, t1];
        }
        let ut = self.triangles[u as usize];
        let j = (0..3).find(|&k| ut.next[k] == t).unwrap_or(0);
        let d = ut.v[j];
        let (u_opp_c, u_opp_b) = (ut.next[(j + 1) % 3], ut.next[(j + 2) % 3]);
        // u = (d, c, b) becomes (p, d, c); ub = (p, b, d).
        let ub = self.new_triangle([p, b, d], [u_opp_c, u, t]);
        self.set(u, [p, d, c], [u_opp_b, t1, ub]);
        self.changed.push(ub);
        self.relink(u_opp_c, u, ub);
        self.triangles[t as usize].next[1] = ub;
        self.triangles[t1 as usize].next[2] = u;
        vec![t, t1, u, ub]
    }

    /// Lawson flips from triangle `t`, whose new vertex is at index 0: while the neighbour
    /// across the opposite edge has its far vertex inside the circumcircle, flip the edge.
    fn legalize(&mut self, t: u32) {
        let mut stack = vec![t];
        while let Some(t) = stack.pop() {
            let Triangle {
                v: [p, b, c],
                next: [u, t_cp, t_pb],
            } = self.triangles[t as usize];
            if u == NONE {
                continue;
            }
            let ut = self.triangles[u as usize];
            let j = (0..3).find(|&k| ut.next[k] == t).unwrap_or(0);
            let d = ut.v[j];
            let pt = |i: u32| self.points[i as usize];
            if in_circle(pt(p), pt(b), pt(c), pt(d)) <= 0 {
                continue;
            }
            let (u_opp_c, u_opp_b) = (ut.next[(j + 1) % 3], ut.next[(j + 2) % 3]);
            self.set(t, [p, b, d], [u_opp_c, u, t_pb]);
            self.set(u, [p, d, c], [u_opp_b, t_cp, t]);
            self.relink(u_opp_c, u, t);
            self.relink(t_cp, t, u);
            stack.extend([t, u]);
        }
    }

    fn into_tile_mesh(self) -> TileMesh {
        TileMesh {
            vertices: self
                .points
                .iter()
                .map(|p| [p.x as u32, p.y as u32])
                .collect(),
            triangles: self.triangles.iter().map(|t| t.v).collect(),
            insertion_errors: self.insertion_errors,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_of(w: u32, h: u32, f: impl Fn(u32, u32) -> f32) -> Vec<f32> {
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| f(x, y))
            .collect()
    }

    fn mesh(values: &[f32], w: u32, h: u32, max_error: f64, max_triangles: usize) -> TileMesh {
        let grid = HeightGrid::new(w, h, values).unwrap();
        let border = TileBorder::simplify(&grid, max_error, usize::MAX);
        mesh_tile(
            &grid,
            &border,
            MeshLimits {
                max_error,
                max_triangles,
            },
        )
        .unwrap()
    }

    /// Area of a mesh seen from above; equals the tile area when it covers it once.
    fn covered_area(m: &TileMesh) -> i64 {
        m.triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| {
                    let [x, y] = m.vertices[i as usize];
                    Point::new(x, y)
                });
                let o = orient(a, b, c);
                assert!(o > 0, "triangle {t:?} is not counter-clockwise");
                o
            })
            .sum()
    }

    fn bumpy(x: u32, y: u32) -> f32 {
        use crate::ops::fmath::{cos, sin};
        let (x, y) = (x as f32, y as f32);
        (sin(x * 0.37) * 3.0 + cos(y * 0.21) * 2.0 + sin(x * y * 0.01)) * 1.5
    }

    #[test]
    fn a_flat_tile_keeps_its_two_corner_triangles() {
        let v = vec![5.0; 40 * 30];
        let m = mesh(&v, 40, 30, 0.01, 1000);
        assert_eq!(m.vertices.len(), 4);
        assert_eq!(m.triangles.len(), 2);
        assert_eq!(covered_area(&m), 2 * 39 * 29);
    }

    #[test]
    fn a_tilted_plane_is_exact_with_two_triangles() {
        let v = grid_of(33, 17, |x, y| 0.5 * x as f32 - 0.25 * y as f32 + 3.0);
        let m = mesh(&v, 33, 17, 1e-6, 1000);
        assert_eq!(m.triangles.len(), 2);
    }

    #[test]
    fn every_point_is_within_the_error_and_the_tile_is_covered_once() {
        let (w, h) = (65, 49);
        let v = grid_of(w, h, bumpy);
        let grid = HeightGrid::new(w, h, &v).unwrap();
        for max_error in [2.0, 0.5, 0.05] {
            let m = mesh(&v, w, h, max_error, usize::MAX);
            assert!(
                mesh_max_error(&grid, &m) <= max_error + 1e-9,
                "error {max_error}"
            );
            assert_eq!(covered_area(&m), 2 * i64::from((w - 1) * (h - 1)));
            assert_eq!(
                m.triangles.len(),
                2 * m.vertices.len() - 2 - border_count(&m, w, h)
            );
        }
    }

    /// Euler on a triangulated rectangle: triangles = 2 V - 2 - B for B boundary vertices.
    fn border_count(m: &TileMesh, w: u32, h: u32) -> usize {
        m.vertices
            .iter()
            .filter(|[x, y]| *x == 0 || *y == 0 || *x == w - 1 || *y == h - 1)
            .count()
    }

    #[test]
    fn a_smaller_error_needs_more_triangles() {
        let v = grid_of(65, 65, bumpy);
        let counts: Vec<usize> = [4.0, 1.0, 0.25]
            .iter()
            .map(|&e| mesh(&v, 65, 65, e, usize::MAX).triangles.len())
            .collect();
        assert!(counts[0] < counts[1] && counts[1] < counts[2], "{counts:?}");
    }

    #[test]
    fn the_triangle_limit_is_kept() {
        let v = grid_of(65, 65, bumpy);
        let grid = HeightGrid::new(65, 65, &v).unwrap();
        let border = TileBorder::simplify(&grid, 0.0, 100 / 8);
        let m = mesh_tile(
            &grid,
            &border,
            MeshLimits {
                max_error: 0.0,
                max_triangles: 100,
            },
        )
        .unwrap();
        assert!(
            m.triangles.len() <= 100 && m.triangles.len() >= 98,
            "{}",
            m.triangles.len()
        );
    }

    #[test]
    fn equal_errors_break_by_the_lower_cell() {
        // Two equal spikes: the first insertion takes the one with the lower cell index.
        let mut v = vec![0.0; 9 * 9];
        v[3 * 9 + 3] = 1.0;
        v[5 * 9 + 5] = 1.0;
        let grid = HeightGrid::new(9, 9, &v).unwrap();
        let border = TileBorder::simplify(&grid, 0.1, usize::MAX);
        let m = mesh_tile(
            &grid,
            &border,
            MeshLimits {
                max_error: 0.1,
                max_triangles: 4,
            },
        )
        .unwrap();
        assert_eq!(m.vertices[4], [3, 3]);
        assert_eq!(
            m,
            mesh_tile(
                &grid,
                &border,
                MeshLimits {
                    max_error: 0.1,
                    max_triangles: 4
                }
            )
            .unwrap()
        );
    }

    #[test]
    fn a_shared_budget_goes_to_the_largest_errors() {
        let tile = |errors: &[f64]| InsertionRecord {
            border_triangles: 2,
            errors: errors.to_vec(),
        };
        // A rough tile and a flat one: the budget goes to the rough one.
        let tiles = [tile(&[9.0, 8.0, 7.0, 3.0]), tile(&[2.0, 1.0])];
        assert_eq!(share_insertions(&tiles, 4 + 2 * 4), vec![4, 0]);
        assert_eq!(share_insertions(&tiles, 4 + 2 * 5), vec![4, 1]);
        assert_eq!(share_insertions(&tiles, 1000), vec![4, 2]);
        assert_eq!(share_insertions(&tiles, 3), vec![0, 0]);
        // A later, larger error counts as the smaller one before it (prefixes only); ties at
        // the cut are all left out.
        let tiles = [tile(&[5.0, 1.0, 6.0]), tile(&[3.0, 3.0])];
        assert_eq!(share_insertions(&tiles, 4 + 2 * 2), vec![1, 0]);
        assert_eq!(share_insertions(&tiles, 4 + 2 * 3), vec![1, 2]);
    }

    #[test]
    fn a_tile_replayed_with_its_share_is_a_prefix_of_the_full_run() {
        let v = grid_of(65, 65, bumpy);
        let grid = HeightGrid::new(65, 65, &v).unwrap();
        let border = TileBorder::simplify(&grid, 0.5, usize::MAX);
        let limits = |max_triangles| MeshLimits {
            max_error: 0.5,
            max_triangles,
        };
        let full = mesh_tile(&grid, &border, limits(usize::MAX)).unwrap();
        let record = full.clone().record();
        let keep = record.errors.len() / 2;
        let part = mesh_tile(&grid, &border, limits(record.triangles_after(keep))).unwrap();
        assert_eq!(part.insertion_errors, full.insertion_errors[..keep]);
        assert_eq!(part.vertices, full.vertices[..part.vertices.len()]);
    }

    #[test]
    fn side_simplification_keeps_ends_and_meets_the_error() {
        let values: Vec<f64> = (0..50).map(|i| f64::from(i % 7) * 0.5).collect();
        let at = |i: u32| values[i as usize];
        let kept = simplify_side(50, &at, 0.2, usize::MAX);
        assert_eq!((kept[0], *kept.last().unwrap()), (0, 49));
        for pair in kept.windows(2) {
            let (lo, hi) = (pair[0], pair[1]);
            for i in lo..=hi {
                let t = f64::from(i - lo) / f64::from(hi - lo);
                let line = at(lo) + (at(hi) - at(lo)) * t;
                assert!((at(i) - line).abs() <= 0.2 + 1e-12);
            }
        }
        assert_eq!(simplify_side(50, &at, 0.2, 3).len(), 5);
        assert_eq!(simplify_side(50, &|_| 1.0, 0.0, usize::MAX), vec![0, 49]);
    }

    #[test]
    fn bad_grids_and_borders_are_refused() {
        assert!(HeightGrid::new(1, 5, &[0.0; 5]).is_err());
        assert!(HeightGrid::new(3, 3, &[0.0; 8]).is_err());
        let v = vec![0.0; 9];
        let grid = HeightGrid::new(3, 3, &v).unwrap();
        let mut border = TileBorder::simplify(&grid, 0.1, usize::MAX);
        border.east = vec![0, 1];
        let limits = MeshLimits {
            max_error: 0.1,
            max_triangles: 10,
        };
        assert!(mesh_tile(&grid, &border, limits).is_err());
    }

    #[test]
    fn non_finite_heights_count_as_zero() {
        let mut v = vec![0.0; 16];
        v[5] = f32::NAN;
        let m = mesh(&v, 4, 4, 0.0, usize::MAX);
        assert_eq!(m.triangles.len(), 2);
    }

    #[test]
    fn the_obj_text_has_groups_normals_and_one_based_faces() {
        let part = MeshPart {
            name: "tile_0_0".into(),
            positions: vec![[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [0.0, 1.0, 1.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            indices: vec![0, 1, 2],
        };
        let mesh = TerrainMesh {
            parts: vec![
                part.clone(),
                MeshPart {
                    name: "tile_1_0".into(),
                    ..part
                },
            ],
            origin: [10.0, 20.0],
        };
        let mut out = Vec::new();
        mesh.write_obj(&mut out, Some(("t.mtl", "terrain")))
            .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("mtllib t.mtl\n"));
        assert!(text.contains("o tile_1_0\n"));
        assert!(text.contains("f 4/4/4 5/5/5 6/6/6\n"), "{text}");
        assert_eq!(text.matches("usemtl terrain").count(), 2);
        assert_eq!((mesh.vertex_count(), mesh.triangle_count()), (6, 2));
    }
}
