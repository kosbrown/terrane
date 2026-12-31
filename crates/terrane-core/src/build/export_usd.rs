//! Export of the USD scene layout of the Output node (plan 5 "Formats", package HL25).
//!
//! Owner: HL25.
//!
//! One `.usda` text stage ([`crate::io::usda`], from the OpenUSD specification) per Output:
//!
//! - the terrain: the adaptive mesh of the Output's Height (HL10, [`build_adaptive_mesh`],
//!   Garland and Heckbert 1995), one `Mesh` prim per mesh tile, with Max Error and Max Triangles
//!   of the Output node;
//! - a material: UsdPreviewSurface with the colour wired into Color as a texture reference,
//!   written next to the stage as `<name>_color.png`;
//! - the point set wired into Points (plants, fragments) as one `Points` prim with ids (the
//!   index in the set), widths and scales;
//! - the curves wired into Curves (roads, rivers; one slot per source) as `BasisCurves` prims,
//!   flattened at [`GLOBAL_TOLERANCE_M`] and laid on the terrain (a knot elevation, where set,
//!   wins over the terrain height).
//!
//! Positions are metres relative to the world's south-west corner; the root prim is translated
//! there, so the stage keeps the world placement. The up axis is the Output's Up Axis.

use crate::build::export::{
    ExportError, ExportSource, OutLayout, OutPort, OutputInputs, OutputSettings, PlannedOutput,
    WrittenFile, settings_error,
};
use crate::build::export_mesh::{AdaptiveMesh, build_adaptive_mesh, texture_region};
use crate::data::Data;
use crate::field::Field;
use crate::graph::{GraphSnapshot, NodeId, PortRef};
use crate::io::common::{IoError, MAX_MESH_VERTS, write_file_with};
use crate::io::usda::{SceneCurves, ScenePoints, UsdScene, UsdStats, write_usda};
use crate::ops::resample::{Filter, sample_bilinear};
use crate::paths::{GLOBAL_TOLERANCE_M, PathCurve, PathSet};
use crate::points::PointSet;
use crate::region::Region;
use crate::registry::Registry;
use glam::DVec2;
use std::sync::Arc;

/// Upper bound of the `.usda` bytes per triangle: half a vertex (point, normal and st as text,
/// about 90 bytes) plus a face (count and three indices, about 30 bytes); measured on the test
/// scenes at about 100.
const USDA_BYTES_PER_TRIANGLE: u64 = 128;
/// Default width of a curve whose knots carry no width (metres).
const DEFAULT_CURVE_WIDTH_M: f32 = 1.0;

/// The variadic path input of the Output node whose slots are the curves of a USD scene.
pub const CURVES_INPUT: &str = "curves";
/// The point input of the Output node.
const POINTS_INPUT: &str = "points";

/// The non-raster sources a USD scene output evaluates once: its own Points output (the point
/// set wired into Points, passed through) when connected, then the source of each Curves slot.
/// Empty for other layouts.
pub fn usd_scene_sources(graph: &GraphSnapshot, out: &PlannedOutput) -> Vec<PortRef> {
    if out.settings.layout != OutLayout::UsdScene {
        return Vec::new();
    }
    let points = (!graph.inputs(out.node, POINTS_INPUT).is_empty())
        .then(|| PortRef::new(out.node, POINTS_INPUT));
    points
        .into_iter()
        .chain(graph.inputs(out.node, CURVES_INPUT).into_iter().cloned())
        .collect()
}

/// The evaluated non-raster inputs of one USD scene output.
#[derive(Clone, Debug, Default)]
pub struct UsdSources {
    pub points: Option<Arc<PointSet>>,
    /// The label of the node wired into Points.
    pub points_label: Option<String>,
    pub curves: Vec<SceneCurveSet>,
}

impl UsdSources {
    /// Adds the evaluated `data` of `target` (one of [`usd_scene_sources`] of `out`); other data
    /// kinds are ignored.
    pub fn add(
        &mut self,
        graph: &GraphSnapshot,
        registry: &Registry,
        out: &PlannedOutput,
        target: &PortRef,
        data: Data,
    ) {
        match data {
            Data::Points(p) => {
                let source = graph.inputs(out.node, POINTS_INPUT).first().map(|s| s.node);
                self.points_label = source.map(|n| node_label(graph, registry, n));
                self.points = Some(p);
            }
            Data::Paths(paths) => self.curves.push(SceneCurveSet {
                name: node_label(graph, registry, target.node),
                paths,
            }),
            _ => {}
        }
    }
}

/// The label of a node: its own label, else the label of its type (empty for an unknown node).
fn node_label(graph: &GraphSnapshot, registry: &Registry, node: NodeId) -> String {
    let Some(doc) = graph.node(node) else {
        return String::new();
    };
    doc.label.clone().unwrap_or_else(|| {
        registry
            .get(&doc.type_id)
            .map_or_else(String::new, |n| n.spec().label.to_string())
    })
}

/// The curves wired into one slot of an Output's Curves input.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneCurveSet {
    /// The source node's label (becomes the prim name).
    pub name: String,
    pub paths: Arc<PathSet>,
}

/// Writes the USD scene layout of `out`.
pub fn export_usd_scene(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    inputs: &OutputInputs<'_>,
) -> Result<Vec<WrittenFile>, ExportError> {
    if out.settings.port != OutPort::Height {
        return Err(settings_error(out, "a USD scene is made from Height"));
    }
    let built = build_adaptive_mesh(src, out)?;
    let rel = out.settings.file_name();
    let mut files = Vec::new();
    let texture_rel = write_texture(src, &rel, &built)?;
    let origin = [src.world.rect.min.x, src.world.rect.min.y];
    let curves = match inputs.curves.is_empty() {
        true => Vec::new(),
        false => {
            let ground = read_ground(src, out)?;
            inputs
                .curves
                .iter()
                .map(|set| scene_curves(set, &ground, origin))
                .collect()
        }
    };
    let scene = UsdScene {
        up_axis: out.settings.usd_up_axis,
        origin,
        terrain: Some(&built.mesh),
        color_texture: texture_rel.clone(),
        points: inputs
            .points
            .map(|p| scene_points(&points_name(inputs), p, origin))
            .into_iter()
            .collect(),
        curves,
    };
    let mut stats = UsdStats::default();
    write_file_with(&src.out_dir.join(&rel), |w| {
        stats = write_usda(w, &scene)?;
        Ok(())
    })?;
    files.push(WrittenFile {
        rel,
        format: out.settings.format_name().into(),
        meta: scene_meta(out, &built, &stats),
    });
    if let Some(png) = texture_rel {
        files.push(WrittenFile {
            rel: png,
            format: "png".into(),
            meta: Vec::new(),
        });
    }
    Ok(files)
}

/// File bytes of a USD scene of `region` (an upper bound for the preflight; points and curves
/// are not counted, their sizes are unknown before the build).
pub fn usd_scene_file_bytes(settings: &OutputSettings, region: &Region, textured: bool) -> u64 {
    let triangles = settings.mesh_max_triangles.min(2 * region.pixel_count());
    let texture = if textured {
        texture_region(region).pixel_count() * 4
    } else {
        0
    };
    triangles * USDA_BYTES_PER_TRIANGLE + texture
}

/// Writes the colour texture next to the stage; returns its path relative to the output folder.
/// The file name is [`texture_file_name`], so the stage's asset path names the written file.
fn write_texture(
    src: &ExportSource<'_>,
    rel: &str,
    built: &AdaptiveMesh,
) -> Result<Option<String>, ExportError> {
    let Some(texture) = &built.texture else {
        return Ok(None);
    };
    let png = texture_file_name(rel);
    let path = src.out_dir.join(&png);
    std::fs::write(&path, &texture.png).map_err(|e| IoError::os(&path, &e))?;
    Ok(Some(png))
}

/// The colour texture's file name for the stage `rel`: `<stem>_color.png`, with `@` replaced by
/// `_` because a USD asset path (`@...@`) cannot hold an `@`; the written file and the asset
/// path then agree.
pub(crate) fn texture_file_name(rel: &str) -> String {
    let stem = rel.strip_suffix(".usda").unwrap_or(rel);
    format!("{stem}_color.png").replace('@', "_")
}

/// The name of the points prim: the label of the node wired into Points, else `Points`.
fn points_name(inputs: &OutputInputs<'_>) -> String {
    inputs.points_label.unwrap_or("Points").to_string()
}

/// A point set as scene points relative to `origin`.
fn scene_points(name: &str, set: &PointSet, origin: [f64; 2]) -> ScenePoints {
    let n = set.len();
    ScenePoints {
        name: name.into(),
        positions: (0..n)
            .map(|i| {
                let [x, y] = set.pos[i];
                let z = set.z.get(i).copied().unwrap_or(0.0);
                [x - origin[0], y - origin[1], f64::from(z)]
            })
            .collect(),
        ids: (0..n as i64).collect(),
        scales: column(&set.scale, n, 1.0),
        yaws: column(&set.yaw, n, 0.0),
        classes: column(&set.class, n, 0),
        colors: column(&set.color, n, [255; 4]),
    }
}

/// `n` values of a column (a short column, from an inconsistent set, is filled with `fill`).
fn column<T: Copy>(values: &[T], n: usize, fill: T) -> Vec<T> {
    (0..n)
        .map(|i| values.get(i).copied().unwrap_or(fill))
        .collect()
}

/// The terrain height the curves are laid on: the Output's height, coarsened to at most
/// [`MAX_MESH_VERTS`] pixels a side.
fn read_ground(src: &ExportSource<'_>, out: &PlannedOutput) -> Result<Field, ExportError> {
    let height = out
        .layers
        .iter()
        .find(|l| l.port == OutPort::Height.id())
        .ok_or_else(|| settings_error(out, "no height layer"))?;
    let side = src.region.w.max(src.region.h);
    let grid = src.region.coarsen(side.div_ceil(MAX_MESH_VERTS).max(1));
    Ok(src.store.read_region(&height.layer, grid, Filter::Area)?)
}

/// The curves of one source, flattened and laid on `ground`, relative to `origin`.
fn scene_curves(set: &SceneCurveSet, ground: &Field, origin: [f64; 2]) -> SceneCurves {
    let mut out = SceneCurves {
        name: set.name.clone(),
        ..SceneCurves::default()
    };
    for curve in &set.paths.paths {
        let points = curve_points(curve, ground, origin);
        if points.len() >= 2 && points.iter().flatten().all(|v| v.is_finite()) {
            out.curves.push(points);
            out.widths.push(curve_width(curve));
        }
    }
    out
}

/// The flattened curve: each point on the terrain, or at the elevation of the knot it lies on
/// when the curve's knots all carry one (linear in between, by the flattened length).
fn curve_points(curve: &PathCurve, ground: &Field, origin: [f64; 2]) -> Vec<[f64; 3]> {
    let flat = curve.flatten(GLOBAL_TOLERANCE_M);
    let elevations: Option<Vec<f32>> = curve.knots.iter().map(|k| k.elevation).collect();
    let z_of = |i: usize, p: DVec2| match &elevations {
        Some(e) if e.len() >= 2 => knot_elevation(e, i, flat.len()),
        _ => f64::from(sample_bilinear(ground, p, 0)),
    };
    flat.iter()
        .enumerate()
        .map(|(i, p)| [p.x - origin[0], p.y - origin[1], z_of(i, *p)])
        .collect()
}

/// The elevation at flattened point `i` of `n`, linear between the knot elevations `e` spread
/// evenly over the points (the flattening does not keep the knot positions).
fn knot_elevation(e: &[f32], i: usize, n: usize) -> f64 {
    let t = i as f64 / (n.max(2) - 1) as f64 * (e.len() - 1) as f64;
    let k = (t.floor() as usize).min(e.len() - 2);
    let f = t - k as f64;
    f64::from(e[k]) * (1.0 - f) + f64::from(e[k + 1]) * f
}

/// The mean knot width of a curve (metres).
fn curve_width(curve: &PathCurve) -> f32 {
    let widths: Vec<f32> = curve
        .knots
        .iter()
        .map(|k| k.width)
        .filter(|w| w.is_finite() && *w > 0.0)
        .collect();
    if widths.is_empty() {
        return DEFAULT_CURVE_WIDTH_M;
    }
    widths.iter().sum::<f32>() / widths.len() as f32
}

fn scene_meta(
    out: &PlannedOutput,
    built: &AdaptiveMesh,
    stats: &UsdStats,
) -> Vec<(String, serde_json::Value)> {
    vec![
        ("node".into(), serde_json::json!(out.node.0)),
        (
            "up_axis".into(),
            serde_json::json!(out.settings.usd_up_axis.id()),
        ),
        ("meshes".into(), serde_json::json!(stats.meshes)),
        ("vertices".into(), serde_json::json!(stats.vertices)),
        ("triangles".into(), serde_json::json!(stats.triangles)),
        ("tiles".into(), serde_json::json!(built.tiles)),
        (
            "max_error".into(),
            serde_json::json!(out.settings.mesh_max_error),
        ),
        (
            "measured_error".into(),
            serde_json::json!(built.measured_error),
        ),
        (
            "max_triangles".into(),
            serde_json::json!(out.settings.mesh_max_triangles),
        ),
        ("points".into(), serde_json::json!(stats.points)),
        ("curves".into(), serde_json::json!(stats.curves)),
    ]
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::field::FieldKind;
    use crate::paths::Knot;

    fn ground() -> Field {
        let r = Region::on_grid(1.0, 0, 0, 16, 16);
        Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32)
    }

    fn line(elevation: Option<f32>) -> PathCurve {
        let mut a = Knot::at(DVec2::new(2.5, 4.5));
        let mut b = Knot::at(DVec2::new(10.5, 4.5));
        a.elevation = elevation;
        b.elevation = elevation.map(|e| e + 8.0);
        a.width = 3.0;
        b.width = 5.0;
        PathCurve {
            knots: vec![a, b],
            closed: false,
            kind: crate::paths::CurveKind::Polyline,
        }
    }

    #[test]
    fn curves_lie_on_the_ground_or_at_their_knot_elevations() {
        let g = ground();
        let on_ground = curve_points(&line(None), &g, [0.0, 0.0]);
        assert_eq!(on_ground.first().unwrap()[2], 2.0, "height = pixel x");
        assert_eq!(on_ground.last().unwrap()[2], 10.0);
        let raised = curve_points(&line(Some(100.0)), &g, [1.0, 2.0]);
        assert_eq!(raised.first().unwrap(), &[1.5, 2.5, 100.0]);
        assert_eq!(raised.last().unwrap()[2], 108.0);
        assert_eq!(curve_width(&line(None)), 4.0);
    }

    #[test]
    fn knot_elevations_are_spread_linearly() {
        assert_eq!(knot_elevation(&[0.0, 10.0, 30.0], 0, 5), 0.0);
        assert_eq!(knot_elevation(&[0.0, 10.0, 30.0], 2, 5), 10.0);
        assert_eq!(knot_elevation(&[0.0, 10.0, 30.0], 3, 5), 20.0);
        assert_eq!(knot_elevation(&[0.0, 10.0, 30.0], 4, 5), 30.0);
    }

    #[test]
    fn points_keep_ids_scales_and_world_offsets() {
        let mut set = PointSet::default();
        let mut p = crate::points::Point::at([105.0, 210.0]);
        p.z = 7.0;
        p.scale = 2.5;
        set.push(p);
        set.push(crate::points::Point::at([100.0, 200.0]));
        let s = scene_points("trees", &set, [100.0, 200.0]);
        assert_eq!(s.positions, vec![[5.0, 10.0, 7.0], [0.0, 0.0, 0.0]]);
        assert_eq!(s.ids, vec![0, 1]);
        assert_eq!(s.scales, vec![2.5, 1.0]);
        // extra columns are left out: the prim is the same with and without them
        let mut more = set.clone();
        more.extra.set("people", vec![120.0, 80.0]);
        assert_eq!(
            format!("{:?}", scene_points("trees", &more, [100.0, 200.0])),
            format!("{s:?}")
        );
    }

    #[test]
    fn the_texture_file_is_the_one_the_asset_path_names() {
        assert_eq!(texture_file_name("isle.usda"), "isle_color.png");
        assert_eq!(texture_file_name("a@b.usda"), "a_b_color.png");
    }

    #[test]
    fn a_degenerate_curve_is_dropped() {
        let set = SceneCurveSet {
            name: "r".into(),
            paths: Arc::new(PathSet {
                paths: vec![PathCurve::default(), line(None)],
            }),
        };
        let c = scene_curves(&set, &ground(), [0.0, 0.0]);
        assert_eq!((c.curves.len(), c.widths.len()), (1, 1));
    }
}
