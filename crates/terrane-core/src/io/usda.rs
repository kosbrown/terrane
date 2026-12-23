//! USD scene export as `.usda` text (package HL25, plan 5 "Formats").
//!
//! Owner: HL25.
//!
//! Writes a small subset of the USD text format from the OpenUSD specification (openusd.org:
//! "USD file formats: usda", the `UsdGeom` schemas `Xform`, `Scope`, `Mesh`, `Points` and
//! `BasisCurves`, the `UsdShade` schemas `Material` and `Shader`, and the UsdPreviewSurface
//! specification for the material). No USD library is used: the format is plain text.
//!
//! The stage:
//!
//! ```text
//! /World                 Xform: world placement (translate to the world's south-west corner)
//!   /World/Terrain       Scope: one Mesh per mesh part (tile), triangles, normals, st
//!   /World/Looks         Scope: the terrain Material (UsdPreviewSurface, optional colour texture)
//!   /World/Points        Scope: one Points prim per point set (ids, widths, scale, yaw, class)
//!   /World/Curves        Scope: one BasisCurves prim per curve set (linear, widths)
//! ```
//!
//! Units are metres (`metersPerUnit = 1`). The data comes in Terrane's frame (z up, metres
//! relative to [`UsdScene::origin`]); with [`UpAxis::Y`] every position and normal is written as
//! `(x, z, -y)` (a rotation, so triangle winding and handedness stay) and the stage says
//! `upAxis = "Y"`. Numbers are written with Rust's shortest round-trip formatting, so the same
//! scene gives the same bytes.

use crate::io::common::{IoError, IoResult};
use crate::io::mesh_adaptive::{MeshPart, TerrainMesh};
use std::collections::BTreeSet;
use std::io::Write;

/// The file extension of a USD text stage.
pub const USDA_EXTENSION: &str = "usda";
/// Name of the root prim (the stage's default prim).
pub const ROOT_PRIM: &str = "World";
/// Path of the terrain material.
const MATERIAL_PATH: &str = "/World/Looks/TerrainMaterial";
/// Values per line of a long array (keeps lines readable in a text editor).
const VALUES_PER_LINE: usize = 8;
/// Colour of the terrain when no texture is given: a neutral mid grey (linear 0.5).
const UNTEXTURED_GREY: f32 = 0.5;
/// Roughness of the terrain material: fully rough (ground is not glossy).
const TERRAIN_ROUGHNESS: f32 = 1.0;

/// The up axis of the written stage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UpAxis {
    /// Z up, as Terrane (Blender, Unreal, Houdini can read either).
    #[default]
    Z,
    /// Y up (Maya, Unity, the USD default).
    Y,
}

impl UpAxis {
    /// The option id of the Output node's `usd_up_axis` parameter.
    pub fn id(self) -> &'static str {
        match self {
            UpAxis::Z => "z",
            UpAxis::Y => "y",
        }
    }

    /// The value of an option id.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "z" => Some(UpAxis::Z),
            "y" => Some(UpAxis::Y),
            _ => None,
        }
    }

    /// The `upAxis` token of the stage metadata.
    fn token(self) -> &'static str {
        match self {
            UpAxis::Z => "Z",
            UpAxis::Y => "Y",
        }
    }

    /// A z-up vector in this axis convention.
    fn convert(self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        match self {
            UpAxis::Z => [x, y, z],
            // `0 - y` rather than `-y`: a zero stays `0`, not `-0`.
            UpAxis::Y => [x, z, 0.0 - y],
        }
    }
}

/// A set of points (plants, fragments) in metres relative to [`UsdScene::origin`], z up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScenePoints {
    /// Prim name wish (made a valid, unique identifier by the writer).
    pub name: String,
    pub positions: Vec<[f64; 3]>,
    /// Stable ids (the index in the source point set).
    pub ids: Vec<i64>,
    /// Scale factor of each point; also written as the point width.
    pub scales: Vec<f32>,
    /// Rotation about the up axis, as the point set carries it.
    pub yaws: Vec<f32>,
    pub classes: Vec<u16>,
    /// sRGB colour, 8 bits per channel (alpha is not written).
    pub colors: Vec<[u8; 4]>,
}

impl ScenePoints {
    fn is_consistent(&self) -> bool {
        let n = self.positions.len();
        [
            self.ids.len(),
            self.scales.len(),
            self.yaws.len(),
            self.classes.len(),
            self.colors.len(),
        ]
        .iter()
        .all(|&l| l == n)
    }
}

/// A set of polylines (roads, rivers) in metres relative to [`UsdScene::origin`], z up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SceneCurves {
    /// Prim name wish (made a valid, unique identifier by the writer).
    pub name: String,
    /// The vertices of each curve (at least 2 each).
    pub curves: Vec<Vec<[f64; 3]>>,
    /// Width of each curve in metres.
    pub widths: Vec<f32>,
}

/// Everything one `.usda` stage holds.
#[derive(Clone, Debug, Default)]
pub struct UsdScene<'a> {
    pub up_axis: UpAxis,
    /// World metres (x east, y north) of the scene's local origin; the root prim is translated
    /// there, so the file keeps the world placement while positions stay small.
    pub origin: [f64; 2],
    /// The terrain mesh; its positions are relative to `origin`.
    pub terrain: Option<&'a TerrainMesh>,
    /// Asset path of the colour texture, relative to the `.usda` file.
    pub color_texture: Option<String>,
    pub points: Vec<ScenePoints>,
    pub curves: Vec<SceneCurves>,
}

/// What a stage holds, for the manifest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UsdStats {
    pub meshes: u64,
    pub vertices: u64,
    pub triangles: u64,
    pub points: u64,
    pub curves: u64,
}

/// Writes `scene` as a USD text stage.
pub fn write_usda<W: Write>(mut w: W, scene: &UsdScene<'_>) -> IoResult<UsdStats> {
    check_scene(scene)?;
    let mut stats = UsdStats::default();
    write_header(&mut w, scene)?;
    write_root_open(&mut w, scene)?;
    if let Some(mesh) = scene.terrain {
        write_terrain(&mut w, scene.up_axis, mesh, &mut stats)?;
        write_material(&mut w, scene.color_texture.as_deref())?;
    }
    write_point_sets(&mut w, scene.up_axis, &scene.points, &mut stats)?;
    write_curve_sets(&mut w, scene.up_axis, &scene.curves, &mut stats)?;
    writeln!(w, "}}")?;
    w.flush()?;
    Ok(stats)
}

// ---- checks ----

fn check_scene(scene: &UsdScene<'_>) -> IoResult<()> {
    if !scene.origin.iter().all(|v| v.is_finite()) {
        return Err(invalid("the scene origin is not finite"));
    }
    if let Some(mesh) = scene.terrain {
        mesh.parts.iter().try_for_each(check_part)?;
    }
    for p in &scene.points {
        if !p.is_consistent() {
            return Err(invalid(format!(
                "point set `{}`: columns differ in length",
                p.name
            )));
        }
        if !p.positions.iter().flatten().all(|v| v.is_finite()) {
            return Err(invalid(format!(
                "point set `{}`: a position is not finite",
                p.name
            )));
        }
    }
    for c in &scene.curves {
        if c.widths.len() != c.curves.len() {
            return Err(invalid(format!(
                "curve set `{}`: one width per curve",
                c.name
            )));
        }
        if c.curves.iter().any(|v| v.len() < 2) {
            return Err(invalid(format!(
                "curve set `{}`: a curve has fewer than 2 points",
                c.name
            )));
        }
        if !c.curves.iter().flatten().flatten().all(|v| v.is_finite()) {
            return Err(invalid(format!(
                "curve set `{}`: a point is not finite",
                c.name
            )));
        }
    }
    Ok(())
}

fn check_part(p: &MeshPart) -> IoResult<()> {
    let n = p.positions.len();
    if p.normals.len() != n || p.uvs.len() != n || !p.indices.len().is_multiple_of(3) {
        return Err(invalid(format!(
            "mesh part `{}`: inconsistent columns",
            p.name
        )));
    }
    if p.indices.iter().any(|&i| i as usize >= n) {
        return Err(invalid(format!(
            "mesh part `{}`: index out of range",
            p.name
        )));
    }
    if !p.positions.iter().flatten().all(|v| v.is_finite()) {
        return Err(invalid(format!(
            "mesh part `{}`: a position is not finite",
            p.name
        )));
    }
    Ok(())
}

fn invalid(msg: impl Into<String>) -> IoError {
    IoError::Invalid(format!("USD scene: {}", msg.into()))
}

// ---- stage ----

fn write_header<W: Write>(w: &mut W, scene: &UsdScene<'_>) -> IoResult<()> {
    writeln!(w, "#usda 1.0")?;
    writeln!(w, "(")?;
    writeln!(w, "    defaultPrim = \"{ROOT_PRIM}\"")?;
    writeln!(
        w,
        "    doc = \"Terrane scene: metres, {}-up, root translated to the world origin\"",
        scene.up_axis.token()
    )?;
    writeln!(w, "    metersPerUnit = 1")?;
    writeln!(w, "    upAxis = \"{}\"", scene.up_axis.token())?;
    writeln!(w, ")")?;
    writeln!(w)?;
    Ok(())
}

fn write_root_open<W: Write>(w: &mut W, scene: &UsdScene<'_>) -> IoResult<()> {
    let [ox, oy] = scene.origin;
    let t = scene.up_axis.convert([ox, oy, 0.0]);
    writeln!(w, "def Xform \"{ROOT_PRIM}\" (")?;
    writeln!(w, "    kind = \"assembly\"")?;
    writeln!(w, ")")?;
    writeln!(w, "{{")?;
    writeln!(
        w,
        "    double3 xformOp:translate = ({}, {}, {})",
        t[0], t[1], t[2]
    )?;
    writeln!(
        w,
        "    uniform token[] xformOpOrder = [\"xformOp:translate\"]"
    )?;
    Ok(())
}

// ---- terrain ----

fn write_terrain<W: Write>(
    w: &mut W,
    axis: UpAxis,
    mesh: &TerrainMesh,
    stats: &mut UsdStats,
) -> IoResult<()> {
    writeln!(w)?;
    writeln!(w, "    def Scope \"Terrain\"")?;
    writeln!(w, "    {{")?;
    let mut names = BTreeSet::new();
    for part in &mesh.parts {
        let name = unique_prim_name(&part.name, "Part", &mut names);
        write_mesh_part(w, axis, part, &name)?;
        stats.meshes += 1;
        stats.vertices += part.positions.len() as u64;
        stats.triangles += part.indices.len() as u64 / 3;
    }
    writeln!(w, "    }}")?;
    Ok(())
}

fn write_mesh_part<W: Write>(w: &mut W, axis: UpAxis, part: &MeshPart, name: &str) -> IoResult<()> {
    let ind = "        ";
    let positions: Vec<[f64; 3]> = part
        .positions
        .iter()
        .map(|p| axis.convert(widen(*p)))
        .collect();
    let normals: Vec<[f64; 3]> = part
        .normals
        .iter()
        .map(|n| axis.convert(widen(*n)))
        .collect();
    writeln!(w, "{ind}def Mesh \"{name}\" (")?;
    writeln!(w, "{ind}    prepend apiSchemas = [\"MaterialBindingAPI\"]")?;
    writeln!(w, "{ind})")?;
    writeln!(w, "{ind}{{")?;
    write_extent(w, ind, &positions, no_width)?;
    let counts = vec![3u32; part.indices.len() / 3];
    write_array(w, ind, "int[] faceVertexCounts", &counts, |w, c| {
        write!(w, "{c}")
    })?;
    write_array(w, ind, "int[] faceVertexIndices", &part.indices, |w, i| {
        write!(w, "{i}")
    })?;
    writeln!(w, "{ind}    rel material:binding = <{MATERIAL_PATH}>")?;
    write_array_meta(
        w,
        ind,
        "normal3f[] normals",
        &normals,
        write_vec3,
        "interpolation = \"vertex\"",
    )?;
    write_array(w, ind, "point3f[] points", &positions, write_vec3)?;
    write_array_meta(
        w,
        ind,
        "texCoord2f[] primvars:st",
        &part.uvs,
        |w, [u, v]| write!(w, "({u}, {v})"),
        "interpolation = \"vertex\"",
    )?;
    writeln!(w, "{ind}    uniform token subdivisionScheme = \"none\"")?;
    writeln!(w, "{ind}}}")?;
    Ok(())
}

fn widen([a, b, c]: [f32; 3]) -> [f64; 3] {
    [f64::from(a), f64::from(b), f64::from(c)]
}

/// The terrain material: UsdPreviewSurface, rough and not metallic, with the colour texture
/// read through the `st` primvar (UsdPreviewSurface specification, "UsdUVTexture" and
/// "UsdPrimvarReader") or a flat grey.
fn write_material<W: Write>(w: &mut W, color_texture: Option<&str>) -> IoResult<()> {
    let m = MATERIAL_PATH;
    writeln!(w)?;
    writeln!(w, "    def Scope \"Looks\"")?;
    writeln!(w, "    {{")?;
    writeln!(w, "        def Material \"TerrainMaterial\"")?;
    writeln!(w, "        {{")?;
    writeln!(
        w,
        "            token outputs:surface.connect = <{m}/Surface.outputs:surface>"
    )?;
    writeln!(w)?;
    writeln!(w, "            def Shader \"Surface\"")?;
    writeln!(w, "            {{")?;
    writeln!(
        w,
        "                uniform token info:id = \"UsdPreviewSurface\""
    )?;
    match color_texture {
        Some(_) => writeln!(
            w,
            "                color3f inputs:diffuseColor.connect = <{m}/ColorTexture.outputs:rgb>"
        )?,
        None => {
            let g = UNTEXTURED_GREY;
            writeln!(
                w,
                "                color3f inputs:diffuseColor = ({g}, {g}, {g})"
            )?
        }
    }
    writeln!(w, "                float inputs:metallic = 0")?;
    writeln!(
        w,
        "                float inputs:roughness = {TERRAIN_ROUGHNESS}"
    )?;
    writeln!(w, "                token outputs:surface")?;
    writeln!(w, "            }}")?;
    if let Some(file) = color_texture {
        write_texture_shaders(w, file)?;
    }
    writeln!(w, "        }}")?;
    writeln!(w, "    }}")?;
    Ok(())
}

fn write_texture_shaders<W: Write>(w: &mut W, file: &str) -> IoResult<()> {
    let m = MATERIAL_PATH;
    writeln!(w)?;
    writeln!(w, "            def Shader \"StReader\"")?;
    writeln!(w, "            {{")?;
    writeln!(
        w,
        "                uniform token info:id = \"UsdPrimvarReader_float2\""
    )?;
    writeln!(w, "                string inputs:varname = \"st\"")?;
    writeln!(w, "                float2 outputs:result")?;
    writeln!(w, "            }}")?;
    writeln!(w)?;
    writeln!(w, "            def Shader \"ColorTexture\"")?;
    writeln!(w, "            {{")?;
    writeln!(
        w,
        "                uniform token info:id = \"UsdUVTexture\""
    )?;
    writeln!(
        w,
        "                asset inputs:file = @{}@",
        asset_path(file)
    )?;
    writeln!(
        w,
        "                float2 inputs:st.connect = <{m}/StReader.outputs:result>"
    )?;
    writeln!(
        w,
        "                token inputs:sourceColorSpace = \"sRGB\""
    )?;
    writeln!(w, "                token inputs:wrapS = \"clamp\"")?;
    writeln!(w, "                token inputs:wrapT = \"clamp\"")?;
    writeln!(w, "                float3 outputs:rgb")?;
    writeln!(w, "            }}")?;
    Ok(())
}

/// An asset path as `@...@` holds it: a relative path written with `./` (USD resolves paths
/// with a leading `./` against the layer's folder); `@` is not allowed inside.
fn asset_path(file: &str) -> String {
    let clean = file.replace('@', "_");
    if clean.starts_with("./") || clean.starts_with('/') {
        clean
    } else {
        format!("./{clean}")
    }
}

// ---- points and curves ----

fn write_point_sets<W: Write>(
    w: &mut W,
    axis: UpAxis,
    sets: &[ScenePoints],
    stats: &mut UsdStats,
) -> IoResult<()> {
    if sets.is_empty() {
        return Ok(());
    }
    writeln!(w)?;
    writeln!(w, "    def Scope \"Points\"")?;
    writeln!(w, "    {{")?;
    let mut names = BTreeSet::new();
    for set in sets {
        let name = unique_prim_name(&set.name, "Points", &mut names);
        write_points(w, axis, set, &name)?;
        stats.points += set.positions.len() as u64;
    }
    writeln!(w, "    }}")?;
    Ok(())
}

/// One `Points` prim: `ids` and `widths` (UsdGeomPoints), the scale, yaw, class and colour as
/// primvars, one value per point.
fn write_points<W: Write>(w: &mut W, axis: UpAxis, set: &ScenePoints, name: &str) -> IoResult<()> {
    let ind = "        ";
    let positions: Vec<[f64; 3]> = set.positions.iter().map(|p| axis.convert(*p)).collect();
    let vertex = "interpolation = \"vertex\"";
    writeln!(w, "{ind}def Points \"{name}\"")?;
    writeln!(w, "{ind}{{")?;
    write_extent(w, ind, &positions, |i| 0.5 * set.scales[i])?;
    write_array(w, ind, "int64[] ids", &set.ids, |w, i| write!(w, "{i}"))?;
    write_array(w, ind, "point3f[] points", &positions, write_vec3)?;
    let colors: Vec<[f32; 3]> = set.colors.iter().map(|&c| srgb_to_linear(c)).collect();
    write_array_meta(
        w,
        ind,
        "color3f[] primvars:displayColor",
        &colors,
        |w, [r, g, b]| write!(w, "({r}, {g}, {b})"),
        vertex,
    )?;
    write_array_meta(
        w,
        ind,
        "int[] primvars:terrane:class",
        &set.classes,
        |w, c| write!(w, "{c}"),
        vertex,
    )?;
    write_array_meta(
        w,
        ind,
        "float[] primvars:terrane:scale",
        &set.scales,
        |w, s| write!(w, "{s}"),
        vertex,
    )?;
    write_array_meta(
        w,
        ind,
        "float[] primvars:terrane:yaw",
        &set.yaws,
        |w, y| write!(w, "{y}"),
        vertex,
    )?;
    write_array_meta(
        w,
        ind,
        "float[] widths",
        &set.scales,
        |w, s| write!(w, "{s}"),
        vertex,
    )?;
    writeln!(w, "{ind}}}")?;
    Ok(())
}

/// An 8-bit sRGB colour as linear floats (IEC 61966-2-1 transfer function), as USD colours are
/// linear.
fn srgb_to_linear([r, g, b, _]: [u8; 4]) -> [f32; 3] {
    let lin = |c: u8| -> f32 {
        let v = f64::from(c) / 255.0;
        let l = if v <= 0.04045 {
            v / 12.92
        } else {
            crate::ops::fmath::powf64((v + 0.055) / 1.055, 2.4)
        };
        l as f32
    };
    [lin(r), lin(g), lin(b)]
}

fn write_curve_sets<W: Write>(
    w: &mut W,
    axis: UpAxis,
    sets: &[SceneCurves],
    stats: &mut UsdStats,
) -> IoResult<()> {
    if sets.is_empty() {
        return Ok(());
    }
    writeln!(w)?;
    writeln!(w, "    def Scope \"Curves\"")?;
    writeln!(w, "    {{")?;
    let mut names = BTreeSet::new();
    for set in sets {
        let name = unique_prim_name(&set.name, "Curves", &mut names);
        write_curves(w, axis, set, &name)?;
        stats.curves += set.curves.len() as u64;
    }
    writeln!(w, "    }}")?;
    Ok(())
}

/// One `BasisCurves` prim of linear, open curves with one width per curve.
fn write_curves<W: Write>(w: &mut W, axis: UpAxis, set: &SceneCurves, name: &str) -> IoResult<()> {
    let ind = "        ";
    let points: Vec<[f64; 3]> = set
        .curves
        .iter()
        .flatten()
        .map(|p| axis.convert(*p))
        .collect();
    let counts: Vec<usize> = set.curves.iter().map(Vec::len).collect();
    writeln!(w, "{ind}def BasisCurves \"{name}\"")?;
    writeln!(w, "{ind}{{")?;
    write_array(w, ind, "int[] curveVertexCounts", &counts, |w, c| {
        write!(w, "{c}")
    })?;
    let half_width = 0.5 * set.widths.iter().copied().fold(0.0f32, f32::max);
    write_extent(w, ind, &points, |_| half_width)?;
    write_array(w, ind, "point3f[] points", &points, write_vec3)?;
    writeln!(w, "{ind}    uniform token type = \"linear\"")?;
    write_array_meta(
        w,
        ind,
        "float[] widths",
        &set.widths,
        |w, s| write!(w, "{s}"),
        "interpolation = \"uniform\"",
    )?;
    writeln!(w, "{ind}    uniform token wrap = \"nonperiodic\"")?;
    writeln!(w, "{ind}}}")?;
    Ok(())
}

// ---- values ----

/// A valid USD prim name from `wish`: letters, digits and `_`, not starting with a digit
/// (`fallback` when nothing is left), made unique among `used` with a `_<n>` suffix.
pub fn unique_prim_name(wish: &str, fallback: &str, used: &mut BTreeSet<String>) -> String {
    let mut base: String = wish
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if base.trim_matches('_').is_empty() {
        base = fallback.to_string();
    }
    if base.starts_with(|c: char| c.is_ascii_digit()) {
        base.insert(0, '_');
    }
    let mut name = base.clone();
    let mut n = 1;
    while used.contains(&name) {
        name = format!("{base}_{n}");
        n += 1;
    }
    used.insert(name.clone());
    name
}

/// The `extent` attribute (bounding box) of `points`, each grown by its half width
/// `half_width(i)` (UsdGeom: the extent of Points and BasisCurves includes their widths); an
/// empty prim gets none (an empty box has no valid value). Computed in f32 from the written
/// values, as USD computes it.
fn write_extent<W: Write>(
    w: &mut W,
    ind: &str,
    points: &[[f64; 3]],
    half_width: impl Fn(usize) -> f32,
) -> IoResult<()> {
    if points.is_empty() {
        return Ok(());
    }
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for (i, p) in points.iter().enumerate() {
        let r = half_width(i);
        for (a, v) in as_f32(*p).into_iter().enumerate() {
            lo[a] = lo[a].min(v - r);
            hi[a] = hi[a].max(v + r);
        }
    }
    writeln!(
        w,
        "{ind}    float3[] extent = [({}, {}, {}), ({}, {}, {})]",
        lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
    )?;
    Ok(())
}

/// No width (meshes).
fn no_width(_: usize) -> f32 {
    0.0
}

/// The values as the file's floats hold them (so the extent matches the written points).
fn as_f32(v: [f64; 3]) -> [f32; 3] {
    v.map(|c| c as f32)
}

fn write_vec3<W: Write>(w: &mut W, p: &[f64; 3]) -> std::io::Result<()> {
    let [x, y, z] = as_f32(*p);
    write!(w, "({x}, {y}, {z})")
}

fn write_array<W: Write, T>(
    w: &mut W,
    ind: &str,
    decl: &str,
    values: &[T],
    item: impl Fn(&mut W, &T) -> std::io::Result<()>,
) -> IoResult<()> {
    write_array_meta(w, ind, decl, values, item, "")
}

/// `decl = [v, v, ...]` with [`VALUES_PER_LINE`] values per line, then `(meta)` when given.
fn write_array_meta<W: Write, T>(
    w: &mut W,
    ind: &str,
    decl: &str,
    values: &[T],
    item: impl Fn(&mut W, &T) -> std::io::Result<()>,
    meta: &str,
) -> IoResult<()> {
    write!(w, "{ind}    {decl} = [")?;
    for (i, v) in values.iter().enumerate() {
        if i > 0 {
            write!(w, ",")?;
            if i % VALUES_PER_LINE == 0 {
                write!(w, "\n{ind}        ")?;
            } else {
                write!(w, " ")?;
            }
        }
        item(w, v)?;
    }
    write!(w, "]")?;
    if meta.is_empty() {
        writeln!(w)?;
    } else {
        writeln!(w, " (")?;
        writeln!(w, "{ind}        {meta}")?;
        writeln!(w, "{ind}    )")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn square() -> TerrainMesh {
        TerrainMesh {
            parts: vec![MeshPart {
                name: "tile_0_0".into(),
                positions: vec![
                    [0.0, 0.0, 1.0],
                    [10.0, 0.0, 2.0],
                    [10.0, 10.0, 3.0],
                    [0.0, 10.0, 4.0],
                ],
                normals: vec![[0.0, 0.0, 1.0]; 4],
                uvs: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                indices: vec![0, 1, 2, 0, 2, 3],
            }],
            origin: [100.0, 200.0],
        }
    }

    fn text(scene: &UsdScene<'_>) -> (String, UsdStats) {
        let mut buf = Vec::new();
        let stats = write_usda(&mut buf, scene).unwrap();
        (String::from_utf8(buf).unwrap(), stats)
    }

    #[test]
    fn a_mesh_stage_has_header_mesh_and_material() {
        let mesh = square();
        let scene = UsdScene {
            origin: mesh.origin,
            terrain: Some(&mesh),
            ..UsdScene::default()
        };
        let (s, stats) = text(&scene);
        assert!(s.starts_with("#usda 1.0\n("));
        assert!(s.contains("upAxis = \"Z\""));
        assert!(s.contains("metersPerUnit = 1"));
        assert!(s.contains("double3 xformOp:translate = (100, 200, 0)"));
        assert!(s.contains("def Mesh \"tile_0_0\""));
        assert!(s.contains("int[] faceVertexCounts = [3, 3]"));
        assert!(s.contains("int[] faceVertexIndices = [0, 1, 2, 0, 2, 3]"));
        assert!(s.contains("float3[] extent = [(0, 0, 1), (10, 10, 4)]"));
        assert!(s.contains("color3f inputs:diffuseColor = (0.5, 0.5, 0.5)"));
        assert!(!s.contains("UsdUVTexture"));
        assert_eq!(
            stats,
            UsdStats {
                meshes: 1,
                vertices: 4,
                triangles: 2,
                ..UsdStats::default()
            }
        );
    }

    #[test]
    fn y_up_rotates_positions_and_the_origin() {
        let mesh = square();
        let scene = UsdScene {
            up_axis: UpAxis::Y,
            origin: mesh.origin,
            terrain: Some(&mesh),
            ..UsdScene::default()
        };
        let (s, _) = text(&scene);
        assert!(s.contains("upAxis = \"Y\""));
        assert!(s.contains("double3 xformOp:translate = (100, 0, -200)"));
        assert!(s.contains("(10, 2, 0)"), "x, z, -y");
        assert!(s.contains("float3[] extent = [(0, 1, -10), (10, 4, 0)]"));
        assert!(s.contains("(0, 1, 0)"), "normal up is +y");
    }

    #[test]
    fn a_texture_is_referenced_through_the_st_primvar() {
        let mesh = square();
        let scene = UsdScene {
            terrain: Some(&mesh),
            color_texture: Some("isle_color.png".into()),
            ..UsdScene::default()
        };
        let (s, _) = text(&scene);
        assert!(s.contains("asset inputs:file = @./isle_color.png@"));
        assert!(s.contains(
            "inputs:diffuseColor.connect = </World/Looks/TerrainMaterial/ColorTexture.outputs:rgb>"
        ));
        assert!(s.contains("string inputs:varname = \"st\""));
    }

    #[test]
    fn points_and_curves_are_written_with_their_columns() {
        let scene = UsdScene {
            points: vec![ScenePoints {
                name: "Plant Cover".into(),
                positions: vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]],
                ids: vec![0, 1],
                scales: vec![1.5, 2.0],
                yaws: vec![0.0, 90.0],
                classes: vec![3, 4],
                colors: vec![[255, 255, 255, 255], [0, 0, 0, 255]],
            }],
            curves: vec![SceneCurves {
                name: "1 river".into(),
                curves: vec![
                    vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 1.0, 0.0]],
                    vec![[5.0; 3], [6.0; 3]],
                ],
                widths: vec![4.0, 8.0],
            }],
            ..UsdScene::default()
        };
        let (s, stats) = text(&scene);
        assert!(s.contains("def Points \"Plant_Cover\""));
        assert!(s.contains("int64[] ids = [0, 1]"));
        assert!(s.contains("float[] widths = [1.5, 2]"));
        assert!(s.contains("color3f[] primvars:displayColor = [(1, 1, 1), (0, 0, 0)]"));
        assert!(s.contains("def BasisCurves \"_1_river\""));
        assert!(s.contains("int[] curveVertexCounts = [3, 2]"));
        assert!(!s.contains("def Mesh"));
        assert_eq!((stats.points, stats.curves), (2, 2));
    }

    #[test]
    fn an_empty_point_set_has_no_extent() {
        let scene = UsdScene {
            points: vec![ScenePoints {
                name: "none".into(),
                ..ScenePoints::default()
            }],
            ..UsdScene::default()
        };
        let (s, stats) = text(&scene);
        assert!(s.contains("def Points \"none\""));
        assert!(!s.contains("extent"));
        assert_eq!(stats.points, 0);
    }

    #[test]
    fn prim_names_are_valid_and_unique() {
        let mut used = BTreeSet::new();
        assert_eq!(
            unique_prim_name("River Channel", "C", &mut used),
            "River_Channel"
        );
        assert_eq!(
            unique_prim_name("River Channel", "C", &mut used),
            "River_Channel_1"
        );
        assert_eq!(unique_prim_name("", "C", &mut used), "C");
        assert_eq!(unique_prim_name("9", "C", &mut used), "_9");
        assert_eq!(unique_prim_name("--", "C", &mut used), "C_1");
    }

    #[test]
    fn bad_scenes_are_refused() {
        let mut mesh = square();
        mesh.parts[0].indices.push(9);
        let scene = UsdScene {
            terrain: Some(&mesh),
            ..UsdScene::default()
        };
        assert!(write_usda(Vec::new(), &scene).is_err());
        let scene = UsdScene {
            curves: vec![SceneCurves {
                name: "r".into(),
                curves: vec![vec![[0.0; 3]]],
                widths: vec![1.0],
            }],
            ..UsdScene::default()
        };
        assert!(write_usda(Vec::new(), &scene).is_err());
        let scene = UsdScene {
            points: vec![ScenePoints {
                name: "p".into(),
                positions: vec![[f64::NAN, 0.0, 0.0]],
                ids: vec![0],
                scales: vec![1.0],
                yaws: vec![0.0],
                classes: vec![0],
                colors: vec![[0; 4]],
            }],
            ..UsdScene::default()
        };
        assert!(write_usda(Vec::new(), &scene).is_err());
    }

    #[test]
    fn the_same_scene_gives_the_same_bytes() {
        let mesh = square();
        let scene = UsdScene {
            terrain: Some(&mesh),
            ..UsdScene::default()
        };
        assert_eq!(text(&scene).0, text(&scene).0);
    }

    #[test]
    fn up_axis_ids_round_trip() {
        for a in [UpAxis::Z, UpAxis::Y] {
            assert_eq!(UpAxis::parse(a.id()), Some(a));
        }
        assert_eq!(UpAxis::parse("x"), None);
    }
}
