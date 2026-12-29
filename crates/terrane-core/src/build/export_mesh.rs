//! Export of the Adaptive mesh layout of the Output node (plan 5 "Formats", package HL10).
//!
//! Owner: HL10.
//!
//! The build's height layer is meshed tile by tile with greedy insertion
//! ([`crate::io::mesh_adaptive`], Garland and Heckbert 1995, CMU-CS-95-181). The mesh tiles
//! follow the tiles of the scratch store: mesh tile `(tx, ty)` covers the store tile and the
//! first row and column of its east and north neighbours, so neighbouring mesh tiles share a
//! line of grid points. Each tile fixes its four sides first (one-dimensional greedy insertion of
//! the shared samples), so both tiles of a side choose the same vertices and the tiles join
//! exactly.
//!
//! The triangle budget (Max Triangles) is shared in two passes: first every tile is meshed on
//! its own (up to four times its even share) and records the error of each insertion; then
//! [`share_insertions`] keeps the insertions with the largest errors over all tiles, and every
//! tile is meshed again up to its share (greedy insertion is deterministic, so the second pass
//! replays a prefix of the first). Rough tiles so get more triangles than flat ones. The tiles
//! are meshed in parallel ([`par::map_chunks`], one tile per chunk) and joined in row-major
//! order, so the file bytes do not depend on the thread count.
//!
//! Vertices: world metres minus the world's south-west corner, z up; normals by central
//! differences of the height (one-sided at the build border; Burden and Faires, Numerical
//! Analysis, 4.1), so a vertex shared by two tiles gets the same normal; texture coordinates
//! over the build (or over the texture's area), `v = 0` in the south.
//!
//! Files: GLB ([`crate::io::glb`], one primitive per tile) or OBJ (one group per tile). When a
//! colour is wired into the Output node's Color input, it becomes the texture: embedded in the
//! GLB, or written next to the OBJ as `<name>_color.png` with a `<name>.mtl` material.

use crate::build::export::{
    DEFAULT_NAME, ExportError, ExportSource, OutFormat, OutPort, OutputSettings, PlannedOutput,
    WrittenFile, settings_error,
};
use crate::field::{Field, FieldKind};
use crate::io::common::{IoError, write_file_with};
use crate::io::glb::write_glb;
use crate::io::image_out::{FieldEncoding, encode_field};
use crate::io::mesh_adaptive::{
    HeightGrid, MeshLimits, MeshPart, TerrainMesh, TileBorder, TileMesh, mesh_max_error, mesh_tile,
    share_insertions,
};
use crate::ops::par;
use crate::ops::resample::Filter;
use crate::region::Region;
use std::io::Write;
use std::ops::RangeInclusive;

/// Largest side of the colour texture in pixels: 8192 is the texture limit that desktop and
/// console engines all accept (16384 is not universal).
pub const MAX_TEXTURE_PX: u32 = 8192;
/// The fewest triangles a mesh tile has: its two corner triangles.
pub const MIN_TRIANGLES_PER_TILE: usize = 2;
/// Share of a tile's even share of the budget that each of its four sides may use (1/8 each,
/// so the borders take at most half of the budget and the interiors keep the rest).
const SIDE_BUDGET_DIVISOR: usize = 8;
/// In the first pass a tile may take up to this many times its even share of the budget; it
/// bounds the first pass's time and memory (a rough tile next to flat ones gets up to four
/// times as many triangles, not all of them).
const FIRST_PASS_SHARE_FACTOR: usize = 4;
/// Upper bound of the file bytes per triangle: GLB (12 index bytes, half a vertex of 32 bytes)
/// and OBJ text (a face line and half a vertex's three lines, about 90 bytes); measured on the
/// test meshes.
const GLB_BYTES_PER_TRIANGLE: u64 = 32;
const OBJ_BYTES_PER_TRIANGLE: u64 = 96;
/// Name of the material of the mesh.
const MATERIAL_NAME: &str = "terrain";

/// The settings an Adaptive mesh layout can be written with.
pub(crate) fn check_adaptive_mesh(out: &PlannedOutput) -> Result<(), ExportError> {
    if !matches!(out.settings.format, OutFormat::Glb | OutFormat::Obj) {
        return Err(settings_error(
            out,
            "an adaptive mesh is written as GLB or OBJ",
        ));
    }
    check_mesh_settings(out)
}

/// Writes the Adaptive mesh layout of `out`.
pub fn export_adaptive_mesh(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
) -> Result<Vec<WrittenFile>, ExportError> {
    check_adaptive_mesh(out)?;
    let built = build_adaptive_mesh(src, out)?;
    let mut files = write_mesh_files(src, out, &built.mesh, built.texture.as_ref())?;
    files[0].meta.extend(mesh_meta(
        out,
        &built.mesh,
        built.tiles,
        built.measured_error,
    ));
    Ok(files)
}

/// An adaptive mesh of an Output's height, with its texture (also used by the USD scene
/// export, HL25).
pub(crate) struct AdaptiveMesh {
    pub mesh: TerrainMesh,
    /// The largest vertical error of the mesh against the grid, in metres.
    pub measured_error: f64,
    /// Mesh tiles (one mesh part each).
    pub tiles: usize,
    /// The colour texture, when a colour is wired into Color.
    pub texture: Option<Texture>,
}

/// Meshes the height layer of `out` (Max Error, Max Triangles) and reads its colour texture.
pub(crate) fn build_adaptive_mesh(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
) -> Result<AdaptiveMesh, ExportError> {
    check_mesh_settings(out)?;
    let height = out
        .layers
        .iter()
        .find(|l| l.port == OutPort::Height.id())
        .ok_or_else(|| settings_error(out, "no height layer"))?;
    let tiling = MeshTiling::new(src.region, src.store.manifest().tile_px)
        .ok_or_else(|| settings_error(out, "an adaptive mesh needs at least 2 x 2 pixels"))?;
    let texture = read_texture(src, out)?;
    let uv_area = texture.as_ref().map_or(src.region, |t| t.region);
    let budget = TileBudget::new(&tiling, &out.settings);
    let limits = share_budget(src, &height.layer, &tiling, &budget)?;
    let tiles = par::map_chunks(tiling.count(), 1, |r| {
        r.map(|i| {
            let tile = TileHeights::read(src, &height.layer, &tiling, i)?;
            tile.mesh_part(src, &budget, limits[i], &uv_area)
        })
        .collect::<Vec<_>>()
    });
    let mut mesh = TerrainMesh {
        parts: Vec::with_capacity(tiling.count()),
        origin: [src.world.rect.min.x, src.world.rect.min.y],
    };
    let mut measured_error = 0.0f64;
    for tile in tiles.into_iter().flatten() {
        let (part, error) = tile?;
        mesh.parts.push(part);
        measured_error = measured_error.max(error);
    }
    Ok(AdaptiveMesh {
        mesh,
        measured_error,
        tiles: tiling.count(),
        texture,
    })
}

/// First pass: every tile is meshed on its own up to its first-pass cap; the records share the
/// triangle budget ([`share_insertions`]). Returns the limits of the second pass, which replays
/// each tile's share.
fn share_budget(
    src: &ExportSource<'_>,
    layer: &str,
    tiling: &MeshTiling,
    budget: &TileBudget,
) -> Result<Vec<MeshLimits>, ExportError> {
    let records = par::map_chunks(tiling.count(), 1, |r| {
        r.map(|i| {
            let tile = TileHeights::read(src, layer, tiling, i)?;
            let limits = budget.first_pass(tile.grid_triangles());
            Ok::<_, ExportError>(tile.mesh(budget, limits)?.record())
        })
        .collect::<Vec<_>>()
    });
    let records = records
        .into_iter()
        .flatten()
        .collect::<Result<Vec<_>, _>>()?;
    let keep = share_insertions(&records, budget.total);
    Ok(records
        .iter()
        .zip(keep)
        .map(|(record, n)| MeshLimits {
            max_error: budget.max_error,
            max_triangles: record.triangles_after(n),
        })
        .collect())
}

/// How the triangle budget of a mesh is spent over its tiles.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TileBudget {
    max_error: f64,
    /// Triangles of the whole mesh.
    total: usize,
    /// An even share of `total` per tile.
    even_share: usize,
    /// Vertices each tile side may add (the same for every tile, so neighbours agree).
    side_cap: usize,
}

impl TileBudget {
    fn new(tiling: &MeshTiling, settings: &OutputSettings) -> Self {
        let total = usize::try_from(settings.mesh_max_triangles).unwrap_or(usize::MAX);
        let even_share = (total / tiling.count()).max(MIN_TRIANGLES_PER_TILE);
        Self {
            max_error: settings.mesh_max_error,
            total,
            even_share,
            side_cap: even_share / SIDE_BUDGET_DIVISOR,
        }
    }

    /// First-pass limits of a tile whose full grid has `grid_triangles`.
    fn first_pass(&self, grid_triangles: usize) -> MeshLimits {
        let cap = self
            .even_share
            .saturating_mul(FIRST_PASS_SHARE_FACTOR)
            .min(self.total)
            .min(grid_triangles);
        MeshLimits {
            max_error: self.max_error,
            max_triangles: cap.max(MIN_TRIANGLES_PER_TILE),
        }
    }
}

/// File bytes of an adaptive mesh of `region` (an upper bound for the preflight).
pub fn adaptive_mesh_file_bytes(settings: &OutputSettings, region: &Region, textured: bool) -> u64 {
    let per_triangle = match settings.format {
        OutFormat::Obj => OBJ_BYTES_PER_TRIANGLE,
        _ => GLB_BYTES_PER_TRIANGLE,
    };
    let triangles = settings.mesh_max_triangles.min(2 * region.pixel_count());
    let texture = if textured {
        texture_region(region).pixel_count() * 4
    } else {
        0
    };
    triangles * per_triangle + texture
}

/// The mesh tiles of a build region: tile `i` of a row spans grid columns `i T ..= (i + 1) T`
/// (the last column of the build at most), so neighbours share a column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeshTiling {
    columns: Vec<RangeInclusive<u32>>,
    rows: Vec<RangeInclusive<u32>>,
}

impl MeshTiling {
    /// The tiling of `region` with tiles of `tile_px` pixels; `None` below 2 x 2 pixels.
    pub fn new(region: Region, tile_px: u32) -> Option<Self> {
        if region.w < 2 || region.h < 2 {
            return None;
        }
        Some(Self {
            columns: spans(region.w, tile_px.max(1)),
            rows: spans(region.h, tile_px.max(1)),
        })
    }

    /// Number of mesh tiles.
    pub fn count(&self) -> usize {
        self.columns.len() * self.rows.len()
    }

    /// Tile position `(tx, ty)` and grid spans of tile `i` (row-major from the south-west).
    pub fn tile(&self, i: usize) -> ([usize; 2], RangeInclusive<u32>, RangeInclusive<u32>) {
        let (tx, ty) = (i % self.columns.len(), i / self.columns.len());
        ([tx, ty], self.columns[tx].clone(), self.rows[ty].clone())
    }
}

/// Spans `0..=T`, `T..=2T`, ... covering `0..n` (`n >= 2`); each spans at least 2 points.
fn spans(n: u32, tile_px: u32) -> Vec<RangeInclusive<u32>> {
    (0..n - 1)
        .step_by(tile_px as usize)
        .map(|start| start..=(start.saturating_add(tile_px)).min(n - 1))
        .collect()
}

/// The settings of the mesh itself, also for a USD scene.
pub(crate) fn check_mesh_settings(out: &PlannedOutput) -> Result<(), ExportError> {
    let s = &out.settings;
    if s.port != OutPort::Height {
        return Err(settings_error(out, "an adaptive mesh is made from Height"));
    }
    if !(s.mesh_max_error.is_finite() && s.mesh_max_error >= 0.0) {
        return Err(settings_error(out, "the maximum error must be 0 or more"));
    }
    Ok(())
}

/// The heights of one mesh tile, read from the store.
struct TileHeights {
    position: [usize; 2],
    columns: RangeInclusive<u32>,
    rows: RangeInclusive<u32>,
    heights: HaloHeights,
    values: Vec<f32>,
}

impl TileHeights {
    fn read(
        src: &ExportSource<'_>,
        layer: &str,
        tiling: &MeshTiling,
        i: usize,
    ) -> Result<Self, ExportError> {
        let (position, columns, rows) = tiling.tile(i);
        let heights = HaloHeights::read(src, layer, &columns, &rows)?;
        let values = heights.tile_values(&columns, &rows);
        Ok(Self {
            position,
            columns,
            rows,
            heights,
            values,
        })
    }

    fn grid(&self) -> Result<HeightGrid<'_>, ExportError> {
        Ok(HeightGrid::new(
            span_len(&self.columns),
            span_len(&self.rows),
            &self.values,
        )?)
    }

    /// Triangles of the tile's full grid.
    fn grid_triangles(&self) -> usize {
        2 * (span_len(&self.columns) as usize - 1) * (span_len(&self.rows) as usize - 1)
    }

    fn mesh(&self, budget: &TileBudget, limits: MeshLimits) -> Result<TileMesh, ExportError> {
        let grid = self.grid()?;
        let border = TileBorder::simplify(&grid, budget.max_error, budget.side_cap);
        Ok(mesh_tile(&grid, &border, limits)?)
    }

    /// The tile's mesh part and its largest error.
    fn mesh_part(
        &self,
        src: &ExportSource<'_>,
        budget: &TileBudget,
        limits: MeshLimits,
        uv_area: &Region,
    ) -> Result<(MeshPart, f64), ExportError> {
        let mesh = self.mesh(budget, limits)?;
        let error = mesh_max_error(&self.grid()?, &mesh);
        let [tx, ty] = self.position;
        let mut part = MeshPart {
            name: format!("tile_{tx}_{ty}"),
            indices: mesh.triangles.iter().flatten().copied().collect(),
            ..MeshPart::default()
        };
        for &[lx, ly] in &mesh.vertices {
            let (gx, gy) = (self.columns.start() + lx, self.rows.start() + ly);
            part.positions.push(position(src, &self.heights, gx, gy));
            part.normals.push(self.heights.normal(gx, gy));
            part.uvs.push(uv(src, uv_area, gx, gy));
        }
        Ok((part, error))
    }
}

fn span_len(span: &RangeInclusive<u32>) -> u32 {
    span.end() - span.start() + 1
}

/// Heights of a tile plus one pixel around it (inside the build), for the normals.
struct HaloHeights {
    field: Field,
    /// Build pixel of the field's pixel (0, 0).
    x0: u32,
    y0: u32,
}

impl HaloHeights {
    fn read(
        src: &ExportSource<'_>,
        layer: &str,
        columns: &RangeInclusive<u32>,
        rows: &RangeInclusive<u32>,
    ) -> Result<Self, ExportError> {
        let x0 = columns.start().saturating_sub(1);
        let y0 = rows.start().saturating_sub(1);
        let x1 = (columns.end() + 1).min(src.region.w - 1);
        let y1 = (rows.end() + 1).min(src.region.h - 1);
        let [ox, oy] = src.region.world_px();
        let r = Region::on_grid(
            src.region.px,
            ox + i64::from(x0),
            oy + i64::from(y0),
            x1 - x0 + 1,
            y1 - y0 + 1,
        );
        let field = src.store.read_region(layer, r, Filter::Nearest)?;
        Ok(Self { field, x0, y0 })
    }

    /// Height at field pixel `(x, y)`.
    fn local(&self, x: u32, y: u32) -> f32 {
        self.field.get(x, y, 0).unwrap_or(0.0)
    }

    /// Height at build pixel `(gx, gy)`.
    fn at(&self, gx: u32, gy: u32) -> f32 {
        self.local(gx - self.x0, gy - self.y0)
    }

    /// The heights of the tile's own grid points, row-major from the south.
    fn tile_values(&self, columns: &RangeInclusive<u32>, rows: &RangeInclusive<u32>) -> Vec<f32> {
        rows.clone()
            .flat_map(|gy| columns.clone().map(move |gx| (gx, gy)))
            .map(|(gx, gy)| self.at(gx, gy))
            .collect()
    }

    /// The unit normal (z up) at build pixel `(gx, gy)`: central differences inside the read
    /// field, one-sided at its edge (the build border).
    fn normal(&self, gx: u32, gy: u32) -> [f32; 3] {
        let (x, y) = (gx - self.x0, gy - self.y0);
        let at = |x: u32, y: u32| f64::from(self.local(x, y));
        let (xl, xr) = (x.saturating_sub(1), (x + 1).min(self.field.w() - 1));
        let (yl, yr) = (y.saturating_sub(1), (y + 1).min(self.field.h() - 1));
        let px = self.field.region.px;
        let dz_dx = (at(xr, y) - at(xl, y)) / (f64::from(xr - xl) * px);
        let dz_dy = (at(x, yr) - at(x, yl)) / (f64::from(yr - yl) * px);
        let len = (dz_dx * dz_dx + dz_dy * dz_dy + 1.0).sqrt();
        [
            (-dz_dx / len) as f32,
            (-dz_dy / len) as f32,
            (1.0 / len) as f32,
        ]
    }
}

fn position(src: &ExportSource<'_>, heights: &HaloHeights, gx: u32, gy: u32) -> [f32; 3] {
    let c = src.region.pixel_center(i64::from(gx), i64::from(gy)) - src.world.rect.min;
    [c.x as f32, c.y as f32, heights.at(gx, gy)]
}

/// Texture coordinates of build pixel `(gx, gy)` over `area` (`v = 0` in the south).
fn uv(src: &ExportSource<'_>, area: &Region, gx: u32, gy: u32) -> [f32; 2] {
    let c = src.region.pixel_center(i64::from(gx), i64::from(gy));
    let r = area.rect();
    let size = r.size();
    [
        ((c.x - r.min.x) / size.x) as f32,
        ((c.y - r.min.y) / size.y) as f32,
    ]
}

/// The colour texture: the Output's colour layer, coarsened to at most [`MAX_TEXTURE_PX`].
pub(crate) struct Texture {
    /// The area the texture covers (the build region, coarsened).
    pub region: Region,
    /// The texture as an 8-bit RGBA PNG.
    pub png: Vec<u8>,
}

/// The grid of the colour texture of `region`: at most [`MAX_TEXTURE_PX`] pixels a side.
pub(crate) fn texture_region(region: &Region) -> Region {
    let side = region.w.max(region.h);
    region.coarsen(side.div_ceil(MAX_TEXTURE_PX).max(1))
}

fn read_texture(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
) -> Result<Option<Texture>, ExportError> {
    let Some(layer) = out.layers.iter().find(|l| l.kind == FieldKind::Color) else {
        return Ok(None);
    };
    let region = texture_region(&src.region);
    let color = src.store.read_region(&layer.layer, region, Filter::Area)?;
    let png = encode_field(&color, FieldEncoding::PngRgba8 { dither: false })?;
    Ok(Some(Texture { region, png }))
}

/// The material and the texture beside the OBJ file `rel`.
pub(crate) fn texture_file_names(rel: &str) -> [String; 2] {
    let stem = rel.strip_suffix(".obj").unwrap_or(DEFAULT_NAME);
    [format!("{stem}.mtl"), format!("{stem}_color.png")]
}

fn write_mesh_files(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    mesh: &TerrainMesh,
    texture: Option<&Texture>,
) -> Result<Vec<WrittenFile>, ExportError> {
    let rel = out.settings.file_name();
    let path = src.out_dir.join(&rel);
    let main = |format: &str| WrittenFile {
        rel: rel.clone(),
        format: format.into(),
        meta: vec![("node".to_string(), serde_json::json!(out.node.0))],
    };
    if out.settings.format == OutFormat::Glb {
        write_file_with(&path, |w| {
            write_glb(w, mesh, texture.map(|t| t.png.as_slice()))
        })?;
        return Ok(vec![main("glb")]);
    }
    let Some(texture) = texture else {
        write_file_with(&path, |w| mesh.write_obj(w, None))?;
        return Ok(vec![main("obj")]);
    };
    let [mtl, png] = texture_file_names(&rel);
    std::fs::write(src.out_dir.join(&png), &texture.png)
        .map_err(|e| IoError::os(&src.out_dir.join(&png), &e))?;
    write_file_with(&src.out_dir.join(&mtl), |w| write_mtl(w, &png))?;
    write_file_with(&path, |w| mesh.write_obj(w, Some((&mtl, MATERIAL_NAME))))?;
    let side = |rel: String, format: &str| WrittenFile {
        rel,
        format: format.into(),
        meta: Vec::new(),
    };
    Ok(vec![main("obj"), side(mtl, "mtl"), side(png, "png")])
}

/// A Wavefront material with the colour texture as diffuse map (Kd 1 keeps the texture as is).
fn write_mtl<W: Write>(mut w: W, png: &str) -> crate::io::common::IoResult<()> {
    writeln!(
        w,
        "newmtl {MATERIAL_NAME}\nKd 1 1 1\nKs 0 0 0\nmap_Kd {png}"
    )?;
    w.flush()?;
    Ok(())
}

fn mesh_meta(
    out: &PlannedOutput,
    mesh: &TerrainMesh,
    tiles: usize,
    measured_error: f64,
) -> Vec<(String, serde_json::Value)> {
    vec![
        ("vertices".into(), serde_json::json!(mesh.vertex_count())),
        ("triangles".into(), serde_json::json!(mesh.triangle_count())),
        ("tiles".into(), serde_json::json!(tiles)),
        (
            "max_error".into(),
            serde_json::json!(out.settings.mesh_max_error),
        ),
        ("measured_error".into(), serde_json::json!(measured_error)),
        (
            "max_triangles".into(),
            serde_json::json!(out.settings.mesh_max_triangles),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texture_is_counted_with_its_real_pixels() {
        let long = Region::on_grid(1.0, 0, 0, 1000, 16_000);
        let t = texture_region(&long);
        assert_eq!((t.w, t.h), (500, 8000));
        let square = texture_region(&Region::on_grid(1.0, 0, 0, 4096, 4096));
        assert_eq!((square.w, square.h), (4096, 4096));
    }

    #[test]
    fn spans_share_their_end_points_and_cover_the_build() {
        assert_eq!(spans(10, 4), vec![0..=4, 4..=8, 8..=9]);
        assert_eq!(spans(9, 4), vec![0..=4, 4..=8]);
        assert_eq!(spans(2, 2048), vec![0..=1]);
    }

    #[test]
    fn tiles_run_row_major_from_the_south_west() {
        let t = MeshTiling::new(Region::on_grid(1.0, 0, 0, 10, 6), 4).unwrap();
        assert_eq!(t.count(), 6);
        assert_eq!(t.tile(4), ([1, 1], 4..=8, 4..=5));
        assert!(MeshTiling::new(Region::on_grid(1.0, 0, 0, 1, 6), 4).is_none());
    }

    #[test]
    fn a_normal_of_a_slope_leans_downhill() {
        let r = Region::on_grid(2.0, 0, 0, 4, 4);
        let field = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32 * 2.0);
        let heights = HaloHeights {
            field,
            x0: 0,
            y0: 0,
        };
        let n = heights.normal(0, 1);
        let s = 1.0 / 2.0f32.sqrt();
        assert!(
            (n[0] + s).abs() < 1e-6 && n[1].abs() < 1e-6 && (n[2] - s).abs() < 1e-6,
            "{n:?}"
        );
        assert_eq!(heights.normal(2, 2), n);
    }
}
