//! The Tempestarium layout of the Output node (plan 5.1, package X1): the build writes
//! `tempestarium-height.png` and the two settings files of [`crate::io::tempestarium`] into the
//! build folder, and its warnings become Build notices.
//!
//! The sweep stores the Output's Height like any raster output (the scratch store needs a
//! layer), but the files are not made from those tiles: after the sweep the build evaluates the
//! Height once more on the whole world at [`EVAL_SUPERSAMPLE`] times the image size
//! ([`eval_region`]) with the CPU kernels only ([`cpu_only`]), so the files are equal on every
//! machine whatever the build's compute setting, region or resolution. `terrane export tempestarium` uses the same functions,
//! so the command and the layout write the same files for the same height.
//!
//! The values besides the height ([`export_inputs`]):
//! - Sea level ([`sea_level`]): the sea of a Water Bodies node (the first one upstream of the
//!   exported node, else the first in the graph), unless its Sea is None; else the world sea
//!   level of the project.
//! - Latitude ([`latitude`]): the Latitude of the first node with that parameter (Sun Shadow,
//!   Sun Exposure, the render nodes), upstream first; else [`DEFAULT_LATITUDE_DEG`].
//! - World width: the longer side of the world ([`square_width_km`]).
//!
//! The settings file names the source of the sea level and of the latitude.

use crate::build::export::{
    ExportError, ExportSource, OutLayout, PlannedOutput, WrittenFile, settings_error,
};
use crate::data::Data;
use crate::eval::request::EvalOpts;
use crate::eval::threads::{EvalPool, IoThreads};
use crate::field::FieldKind;
use crate::graph::{GraphDoc, NodeId};
use crate::io::common::{IoResult, export_job, wait_export};
use crate::io::tempestarium::{
    ExportInputs, HEIGHT_FILE_NAME, IMAGE_SIZE_PX, SETTINGS_JSON_FILE_NAME,
    SETTINGS_TEXT_FILE_NAME, TempestariumExport, export,
};
use crate::params::Params;
use crate::region::Region;
use crate::registry::Registry;
use crate::world::WorldInfo;
use std::collections::BTreeSet;
use std::path::Path;

/// Evaluation pixels per image pixel along each axis: the area filter averages 2 x 2.
pub const EVAL_SUPERSAMPLE: u32 = 2;
/// Type id of the node whose sea level the export takes (approved name Water Bodies).
pub const WATER_BODIES_TYPE: &str = "water.water_bodies";
/// The latitude when no node has one: the default of the Latitude parameter of Sun Shadow, Sun
/// Exposure and the render nodes (`datamaps` and `render` packs).
pub const DEFAULT_LATITUDE_DEG: f64 = 45.0;
/// Metres per kilometre.
const M_PER_KM: f64 = 1000.0;
/// Bytes of the two settings files (an upper bound for the preflight).
const SETTINGS_FILES_BYTES: u64 = 16 * 1024;

/// True for an Output node with the Tempestarium layout.
pub fn is_tempestarium(out: &PlannedOutput) -> bool {
    out.settings.layout == OutLayout::Tempestarium
}

/// The region the height is evaluated on: the whole world, [`IMAGE_SIZE_PX`] times
/// [`EVAL_SUPERSAMPLE`] pixels along its longer side.
pub fn eval_region(world: &WorldInfo) -> Region {
    let size = world.rect.size();
    let across = (IMAGE_SIZE_PX * EVAL_SUPERSAMPLE) as f64 * size.x / size.x.max(size.y);
    world.grid_region((across.round() as u32).max(1))
}

/// `opts` with the CPU kernels only (plan 2.10: the export is equal on every machine).
pub fn cpu_only(opts: &EvalOpts) -> EvalOpts {
    EvalOpts {
        compute: None,
        ..opts.clone()
    }
}

/// The west-east width of the exported square in kilometres: the longer side of the world. The
/// image is square and a non-square world is centred in it with open sea around, so for a world
/// taller than wide the square is as wide as the world is tall.
pub fn square_width_km(world: &WorldInfo) -> f64 {
    let size = world.rect.size();
    size.x.max(size.y) / M_PER_KM
}

/// Where the export of one node looks for its values.
#[derive(Clone, Copy)]
pub struct InputSources<'a> {
    pub graph: &'a GraphDoc,
    pub registry: &'a Registry,
    pub world: &'a WorldInfo,
    /// The exported node: its upstream is searched first.
    pub target: NodeId,
}

/// The export inputs: sea level and latitude by their sources (a value given here wins, as
/// the command-line flags do), the world width and height range. `heights` names the exported
/// heights in the settings file.
pub fn export_inputs(
    src: &InputSources<'_>,
    sea_level_m: Option<f64>,
    latitude_deg: Option<f64>,
    heights: String,
) -> ExportInputs {
    let (sea_level_m, sea_note) = sea_level(src, sea_level_m);
    let (latitude_deg, latitude_note) = latitude(src, latitude_deg);
    ExportInputs {
        sea_level_m,
        world_width_km: square_width_km(src.world),
        latitude_deg,
        world_height_span_m: f64::from(src.world.height_span()),
        notes: vec![
            heights,
            sea_note,
            latitude_note,
            "evaluated with CPU kernels".into(),
        ],
    }
}

/// The sea level in metres and a line that names its source (see the module docs). `given`
/// (the `--sea-level` flag) wins.
pub fn sea_level(src: &InputSources<'_>, given: Option<f64>) -> (f64, String) {
    if let Some(m) = given {
        return (m, format!("sea level {m} m: --sea-level"));
    }
    let world = f64::from(src.world.sea_level);
    for id in nodes_upstream_first(src.graph, src.target) {
        let Some(doc) = src.graph.nodes.get(&id) else {
            continue;
        };
        if doc.type_id != WATER_BODIES_TYPE {
            continue;
        }
        let Some(p) = normalized_params(src.registry, &doc.type_id, &doc.params) else {
            continue;
        };
        let level = match p.choice("sea").unwrap_or("world") {
            "none" => continue,
            "custom" => p.float("sea_level").unwrap_or(world),
            _ => world,
        };
        return (
            level,
            format!("sea level {level} m: Water Bodies node {}", id.0),
        );
    }
    (
        world,
        format!("sea level {world} m: the project's world sea level"),
    )
}

/// The latitude in degrees and a line that names its source (see the module docs). `given`
/// (the `--latitude` flag) wins.
pub fn latitude(src: &InputSources<'_>, given: Option<f64>) -> (f64, String) {
    if let Some(deg) = given {
        return (deg, format!("latitude {deg}: --latitude"));
    }
    for id in nodes_upstream_first(src.graph, src.target) {
        let Some(doc) = src.graph.nodes.get(&id) else {
            continue;
        };
        let has_latitude = src
            .registry
            .spec(&doc.type_id)
            .is_some_and(|s| s.param("latitude").is_some());
        if !has_latitude {
            continue;
        }
        if let Some(deg) = normalized_params(src.registry, &doc.type_id, &doc.params)
            .and_then(|p| p.float("latitude").ok())
        {
            return (
                deg,
                format!("latitude {deg}: node {} ({})", id.0, doc.type_id),
            );
        }
    }
    (
        DEFAULT_LATITUDE_DEG,
        format!(
            "latitude {DEFAULT_LATITUDE_DEG}: no node has a latitude; the default of the sun nodes"
        ),
    )
}

/// The nodes of the graph: `target` and its upstream first, then the rest, each part by id.
fn nodes_upstream_first(graph: &GraphDoc, target: NodeId) -> Vec<NodeId> {
    let mut upstream: BTreeSet<NodeId> = graph.upstream(target);
    upstream.insert(target);
    let rest = graph.nodes.keys().filter(|id| !upstream.contains(id));
    upstream.iter().copied().chain(rest.copied()).collect()
}

/// The parameters of a node with the defaults of its spec filled in; `None` for an unknown type
/// or parameters that do not fit the spec.
fn normalized_params(reg: &Registry, type_id: &str, raw: &Params) -> Option<Params> {
    Params::normalize(reg.spec(type_id)?.params, raw).ok()
}

/// The image, values and warnings of Output `out` from its evaluated `height` (in the
/// evaluation pool of the caller).
pub fn output_export(
    out: &PlannedOutput,
    height: &Data,
    src: &InputSources<'_>,
) -> Result<TempestariumExport, ExportError> {
    let height = match height {
        Data::Field(f) if f.kind == FieldKind::Height => f,
        _ => return Err(settings_error(out, "Tempestarium writes Height")),
    };
    let heights = format!(
        "heights: Height of Output node {} ({})",
        out.node.0, out.label
    );
    Ok(export(height, &export_inputs(src, None, None, heights))?)
}

/// The Build notices of an export: one per warning, naming the Output node.
pub fn notices(out: &PlannedOutput, result: &TempestariumExport) -> Vec<String> {
    result
        .warnings
        .iter()
        .map(|w| format!("Output {} (Tempestarium): {w}.", out.label))
        .collect()
}

/// The three files, in the order [`write_files`] writes them.
pub const FILE_NAMES: [&str; 3] = [
    HEIGHT_FILE_NAME,
    SETTINGS_TEXT_FILE_NAME,
    SETTINGS_JSON_FILE_NAME,
];

/// The manifest formats of [`FILE_NAMES`].
const FILE_FORMATS: [&str; 3] = ["png", "txt", "json"];

/// Writes the three files of `result` into `dir`: encoded in `pool`, written atomically by the
/// IO threads. Returns the bytes of each file, in [`FILE_NAMES`] order.
pub fn write_files(
    result: &TempestariumExport,
    dir: &Path,
    pool: &EvalPool,
    io: &IoThreads,
) -> IoResult<[u64; 3]> {
    let png = export_job(pool, io, dir.join(HEIGHT_FILE_NAME), || result.encode_png())?;
    let text = export_job(pool, io, dir.join(SETTINGS_TEXT_FILE_NAME), || {
        Ok(result.settings_text().into_bytes())
    })?;
    let json = export_job(pool, io, dir.join(SETTINGS_JSON_FILE_NAME), || {
        result.settings_json().map(String::into_bytes)
    })?;
    Ok([wait_export(png)?, wait_export(text)?, wait_export(json)?])
}

/// Writes the files of a Tempestarium Output into the build folder (see the module docs).
pub fn export_tempestarium(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    result: Option<&TempestariumExport>,
) -> Result<Vec<WrittenFile>, ExportError> {
    let Some(result) = result else {
        return Err(settings_error(
            out,
            "the Tempestarium height was not evaluated",
        ));
    };
    write_files(result, src.out_dir, src.threads.pool, src.threads.io)?;
    let s = &result.settings;
    let values = serde_json::json!({
        "sea_level_pct": s.sea_level_pct.typed,
        "highest_peak_m": s.highest_peak_m.typed,
        "world_width_km": s.world_width_km.typed,
        "latitude_deg": s.latitude_deg.typed,
    });
    let warnings: Vec<String> = result.warnings.iter().map(ToString::to_string).collect();
    let meta = vec![
        ("node".to_string(), serde_json::json!(out.node.0)),
        ("tempestarium".to_string(), values),
        ("warnings".to_string(), serde_json::json!(warnings)),
    ];
    Ok(FILE_NAMES
        .iter()
        .zip(FILE_FORMATS)
        .map(|(rel, format)| WrittenFile {
            rel: (*rel).into(),
            format: format.into(),
            meta: meta.clone(),
        })
        .collect())
}

/// File bytes of a Tempestarium output (an upper bound for the preflight: the raw 8-bit image
/// and the settings files).
pub fn file_bytes() -> u64 {
    u64::from(IMAGE_SIZE_PX) * u64::from(IMAGE_SIZE_PX) + SETTINGS_FILES_BYTES
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;

    #[test]
    fn the_square_is_as_wide_as_the_longer_side_of_the_world() {
        let mut world = WorldInfo::default();
        world.rect.max = DVec2::new(300_000.0, 150_000.0);
        assert_eq!(square_width_km(&world), 300.0);
        let r = eval_region(&world);
        assert_eq!((r.w, r.h), (2000, 1000));
        world.rect.max = DVec2::new(100_000.0, 400_000.0);
        assert_eq!(square_width_km(&world), 400.0);
        assert_eq!(eval_region(&world).h, 2000);
    }

    #[test]
    fn compute_is_forced_to_cpu() {
        let opts = EvalOpts::default();
        assert!(cpu_only(&opts).compute.is_none());
    }

    #[test]
    fn without_nodes_the_world_sea_level_and_default_latitude_are_used() {
        let graph = GraphDoc::new();
        let reg = Registry::new();
        let world = WorldInfo {
            sea_level: 120.0,
            ..WorldInfo::default()
        };
        let src = InputSources {
            graph: &graph,
            registry: &reg,
            world: &world,
            target: NodeId(1),
        };
        assert_eq!(sea_level(&src, None).0, 120.0);
        assert_eq!(sea_level(&src, Some(-5.0)).0, -5.0);
        assert_eq!(latitude(&src, None).0, DEFAULT_LATITUDE_DEG);
        assert_eq!(latitude(&src, Some(12.0)).0, 12.0);
        let inputs = export_inputs(&src, None, None, "heights".into());
        assert_eq!(inputs.notes.len(), 4);
        assert_eq!(inputs.world_width_km, 16.384);
    }

    #[test]
    fn the_preflight_counts_the_image_and_settings() {
        assert!(file_bytes() >= 1_000_000);
    }
}
