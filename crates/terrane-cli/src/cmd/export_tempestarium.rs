//! `terrane export tempestarium` (plan 5.1, package X1): a heightmap and the values to type for
//! the "Your own world" panel of Tempestarium.
//!
//! ```text
//! terrane export tempestarium <project> --node <id|label>[:port] --out <dir>
//!                             [--sea-level M] [--latitude DEG]
//! ```
//!
//! Writes `tempestarium-height.png` (1000 x 1000, 8-bit grey), `tempestarium-settings.txt` and
//! `tempestarium-settings.json` into `<dir>` (created when missing). The image and the values
//! come from `terrane_core::io::tempestarium`, which documents the mapping and the warnings.
//!
//! The node output is evaluated on the whole world at twice the image size, then area-filtered
//! to the image. The evaluation always uses the CPU kernels, whatever `--compute` or
//! `TERRANE_COMPUTE` say, so the files are equal on every machine (plan 2.10, 5.1). The image
//! and settings are made in the evaluation pool; the files are written by the IO threads.
//!
//! Sea level: `--sea-level` when given; else the sea of a Water Bodies node (the first one
//! upstream of the exported node, else the first in the graph), unless its Sea is None; else the
//! project's world sea level. Latitude: `--latitude` when given; else the Latitude of the first
//! node with that parameter (Sun Shadow, Sun Exposure, the render nodes), upstream first; else
//! 45 degrees, the default of those nodes. The settings file names the source of both.

use crate::cmd::eval::{eval_error, export_file, find_node, load_project, pick_port};
use crate::{CliError, EvalFlags, Setup, emit, registry};
use clap::Args;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::request::CancelToken;
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::types::ComputePolicy;
use terrane_core::graph::{GraphSnapshot, NodeId, PortRef};
use terrane_core::io::tempestarium::{
    ExportInputs, HEIGHT_FILE_NAME, IMAGE_SIZE_PX, SETTINGS_JSON_FILE_NAME,
    SETTINGS_TEXT_FILE_NAME, TempestariumExport, export,
};
use terrane_core::params::Params;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// Evaluation pixels per image pixel along each axis: the area filter averages 2 x 2.
pub const EVAL_SUPERSAMPLE: u32 = 2;
/// Type id of the node whose sea level the export takes (approved name Water Bodies).
pub const WATER_BODIES_TYPE: &str = "water.water_bodies";
/// The latitude when no node has one: the default of the Latitude parameter of Sun Shadow, Sun
/// Exposure and the render nodes (`datamaps` and `render` packs).
pub const DEFAULT_LATITUDE_DEG: f64 = 45.0;
/// Metres per kilometre.
const M_PER_KM: f64 = 1000.0;

/// Arguments of `terrane export tempestarium`.
#[derive(Args, Debug, Clone)]
pub struct TempestariumArgs {
    /// The project file (`.terrane`).
    pub project: PathBuf,
    /// The height output: a node id, label or type id, optionally `:port`.
    #[arg(long)]
    pub node: String,
    /// The folder for the three files (created when missing).
    #[arg(long)]
    pub out: PathBuf,
    /// Sea level in metres (default: the Water Bodies node of the graph, else the world sea level).
    #[arg(long, allow_negative_numbers = true)]
    pub sea_level: Option<f64>,
    /// Centre latitude in degrees, north positive (default: the Latitude of a sun or render node,
    /// else 45).
    #[arg(long, allow_negative_numbers = true)]
    pub latitude: Option<f64>,
    /// `--compute` is ignored: this export always evaluates on the CPU.
    #[command(flatten)]
    pub flags: EvalFlags,
}

/// Runs the command: CPU-only setup, export, JSON summary on stdout.
pub fn main(a: &TempestariumArgs) -> Result<(), CliError> {
    let reg = registry();
    let setup = Setup::from_flags(&cpu_only(&a.flags), &reg)?;
    for n in &setup.notes {
        eprintln!("terrane: {n}");
    }
    let summary = run(a, &setup, &reg)?;
    emit(&format!("{summary:#}\n"))
}

/// Exports with `setup` (which should be CPU only) and returns the JSON summary. Warnings go to
/// stderr and into the settings files.
pub fn run(a: &TempestariumArgs, setup: &Setup, reg: &Registry) -> Result<Value, CliError> {
    let project = load_project(setup, &a.project)?;
    let (id, port) = find_node(&project.graph, &a.node)?;
    let port = pick_port(reg, &project.graph, id, port.as_deref())?;
    let height = evaluate_height(&project, setup, &PortRef::new(id, &port))?;
    let inputs = export_inputs(a, &project, reg, id);
    let result = setup
        .pool
        .install(|| export(&height, &inputs))
        .map_err(|e| CliError::Failed(format!("Tempestarium export: {e}")))?;
    for w in &result.warnings {
        eprintln!("terrane: warning: {w}");
    }
    write_files(&result, &a.out, setup)?;
    Ok(summary(&result, &a.out))
}

/// The flags with the compute policy forced to CPU only.
fn cpu_only(flags: &EvalFlags) -> EvalFlags {
    if flags.compute.is_some_and(|c| c != ComputePolicy::CpuOnly) {
        eprintln!(
            "terrane: the Tempestarium export always evaluates on the CPU; --compute is ignored"
        );
    }
    EvalFlags {
        compute: Some(ComputePolicy::CpuOnly),
        ..flags.clone()
    }
}

/// Pixels across the world of the evaluation: the image size times [`EVAL_SUPERSAMPLE`] along
/// the longer side of the world.
fn eval_res(project: &Project) -> u32 {
    let size = project.world.rect.size();
    let across = (IMAGE_SIZE_PX * EVAL_SUPERSAMPLE) as f64 * size.x / size.x.max(size.y);
    (across.round() as u32).max(1)
}

/// Evaluates `target` on the whole world with CPU kernels; it must be a height field.
fn evaluate_height(
    project: &Project,
    setup: &Setup,
    target: &PortRef,
) -> Result<Arc<Field>, CliError> {
    let opts = terrane_core::eval::request::EvalOpts {
        compute: None,
        ..crate::cmd::eval::eval_opts(project, setup)
    };
    let snap = GraphSnapshot::new(project.graph.clone(), 0);
    let out = tiled::evaluate(
        &setup.exec,
        &snap,
        target,
        project.world.grid_region(eval_res(project)),
        &opts,
        &TiledOpts::default(),
        &CancelToken::new(),
    );
    for n in &out.report.notices {
        eprintln!("terrane: {n}");
    }
    for (node, w) in &out.report.warnings {
        eprintln!("terrane: node {}: {w}", node.0);
    }
    match out.result.map_err(eval_error)? {
        Data::Field(f) if f.kind == FieldKind::Height => Ok(f),
        other => Err(CliError::Usage(format!(
            "node {} output `{}` is {}, not a height field; give a height output",
            target.node.0,
            target.port,
            data_kind(&other)
        ))),
    }
}

/// A short name of the kind of `d` for error messages.
fn data_kind(d: &Data) -> String {
    match d {
        Data::Field(f) => format!("a {:?} field", f.kind),
        _ => "not a field".into(),
    }
}

/// The export inputs: sea level and latitude by their sources, world width and height range.
fn export_inputs(
    a: &TempestariumArgs,
    project: &Project,
    reg: &Registry,
    target: NodeId,
) -> ExportInputs {
    let (sea_level_m, sea_note) = sea_level(a.sea_level, project, reg, target);
    let (latitude_deg, latitude_note) = latitude(a.latitude, project, reg, target);
    ExportInputs {
        sea_level_m,
        world_width_km: square_width_km(project),
        latitude_deg,
        world_height_span_m: f64::from(project.world.height_span()),
        notes: vec![
            format!("heights: node {} of {}", a.node, a.project.display()),
            sea_note,
            latitude_note,
            "evaluated with CPU kernels".into(),
        ],
    }
}

/// The west-east width of the exported square in kilometres: the longer side of the world. The
/// image is square and a non-square world is centred in it with open sea around, so for a world
/// taller than wide the square is as wide as the world is tall.
fn square_width_km(project: &Project) -> f64 {
    let size = project.world.rect.size();
    size.x.max(size.y) / M_PER_KM
}

/// The sea level in metres and a line that names its source (see the module docs).
fn sea_level(
    flag: Option<f64>,
    project: &Project,
    reg: &Registry,
    target: NodeId,
) -> (f64, String) {
    if let Some(m) = flag {
        return (m, format!("sea level {m} m: --sea-level"));
    }
    let world = f64::from(project.world.sea_level);
    for id in nodes_upstream_first(project, target) {
        let Some(doc) = project.graph.nodes.get(&id) else {
            continue;
        };
        if doc.type_id != WATER_BODIES_TYPE {
            continue;
        }
        let Some(p) = normalized_params(reg, &doc.type_id, &doc.params) else {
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

/// The latitude in degrees and a line that names its source (see the module docs).
fn latitude(flag: Option<f64>, project: &Project, reg: &Registry, target: NodeId) -> (f64, String) {
    if let Some(deg) = flag {
        return (deg, format!("latitude {deg}: --latitude"));
    }
    for id in nodes_upstream_first(project, target) {
        let Some(doc) = project.graph.nodes.get(&id) else {
            continue;
        };
        let has_latitude = reg
            .spec(&doc.type_id)
            .is_some_and(|s| s.param("latitude").is_some());
        if !has_latitude {
            continue;
        }
        if let Some(deg) =
            normalized_params(reg, &doc.type_id, &doc.params).and_then(|p| p.float("latitude").ok())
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
fn nodes_upstream_first(project: &Project, target: NodeId) -> Vec<NodeId> {
    let mut upstream: BTreeSet<NodeId> = project.graph.upstream(target);
    upstream.insert(target);
    let rest = project
        .graph
        .nodes
        .keys()
        .filter(|id| !upstream.contains(id));
    upstream.iter().copied().chain(rest.copied()).collect()
}

/// The parameters of a node with the defaults of its spec filled in; `None` for an unknown type
/// or parameters that do not fit the spec.
fn normalized_params(reg: &Registry, type_id: &str, raw: &Params) -> Option<Params> {
    Params::normalize(reg.spec(type_id)?.params, raw).ok()
}

/// Writes the three files into `dir` (created when missing): encoded in the evaluation pool,
/// written atomically by an IO thread.
fn write_files(result: &TempestariumExport, dir: &Path, setup: &Setup) -> Result<(), CliError> {
    std::fs::create_dir_all(dir).map_err(|e| {
        CliError::Failed(format!("{}: cannot create the folder: {e}", dir.display()))
    })?;
    export_file(setup, &dir.join(HEIGHT_FILE_NAME), || result.encode_png())?;
    export_file(setup, &dir.join(SETTINGS_TEXT_FILE_NAME), || {
        Ok(result.settings_text().into_bytes())
    })?;
    export_file(setup, &dir.join(SETTINGS_JSON_FILE_NAME), || {
        result.settings_json().map(String::into_bytes)
    })?;
    Ok(())
}

/// The JSON summary on stdout: the files, the values to type and the warnings.
fn summary(result: &TempestariumExport, dir: &Path) -> Value {
    let s = &result.settings;
    let files = [
        HEIGHT_FILE_NAME,
        SETTINGS_TEXT_FILE_NAME,
        SETTINGS_JSON_FILE_NAME,
    ]
    .map(|f| dir.join(f).display().to_string());
    json!({
        "files": files,
        "sea_level_pct": s.sea_level_pct.typed,
        "highest_peak_m": s.highest_peak_m.typed,
        "world_width_km": s.world_width_km.typed,
        "latitude_deg": s.latitude_deg.typed,
        "warnings": result.warnings.iter().map(ToString::to_string).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::NodeDoc;
    use terrane_core::io::tempestarium::read_as_tempestarium;
    use terrane_core::params::ParamValue;

    fn trial_registry() -> Arc<Registry> {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        Arc::new(r)
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    fn args(out: &Path) -> TempestariumArgs {
        TempestariumArgs {
            project: fixture("trial-landscape.terrane"),
            node: "Noise".into(),
            out: out.to_path_buf(),
            sea_level: None,
            latitude: None,
            flags: EvalFlags::default(),
        }
    }

    /// A project with one Water Bodies node and one Sun Shadow node, not wired.
    fn project_with(sea: &str, sea_level_m: f64, latitude_deg: Option<f64>) -> (Project, NodeId) {
        let mut p = Project::new("t");
        p.world.sea_level = 7.0;
        let target = p.graph.add_node(NodeDoc::new("basic.constant"));
        let mut water = NodeDoc::new(WATER_BODIES_TYPE);
        water.params.set("sea", ParamValue::Enum(sea.into()));
        water
            .params
            .set("sea_level", ParamValue::Float(sea_level_m));
        p.graph.add_node(water);
        if let Some(deg) = latitude_deg {
            let mut sun = NodeDoc::new("datamaps.sun_shadow");
            sun.params.set("latitude", ParamValue::Float(deg));
            p.graph.add_node(sun);
        }
        (p, target)
    }

    #[test]
    fn exports_three_files_that_read_back_like_the_terrain() {
        let reg = trial_registry();
        let setup = Setup::cpu(&reg, 2).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let summary = run(&args(dir.path()), &setup, &reg).unwrap();
        for f in [
            HEIGHT_FILE_NAME,
            SETTINGS_TEXT_FILE_NAME,
            SETTINGS_JSON_FILE_NAME,
        ] {
            assert!(dir.path().join(f).is_file(), "{f}");
        }
        // the default world is 16.4 km wide: the width warning fires
        assert_eq!(summary["world_width_km"], 200.0);
        let warnings = summary["warnings"].as_array().unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.as_str().unwrap().contains("16.4 km wide"))
        );
        let png = std::fs::read(dir.path().join(HEIGHT_FILE_NAME)).unwrap();
        let sea = summary["sea_level_pct"].as_f64().unwrap();
        let peak = summary["highest_peak_m"].as_f64().unwrap();
        let reading = read_as_tempestarium(&png, sea, peak).unwrap();
        assert!(!reading.refused);
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_TEXT_FILE_NAME)).unwrap();
        assert!(text.contains("evaluated with CPU kernels"), "{text}");
        assert!(text.contains("the project's world sea level"), "{text}");
    }

    #[test]
    fn exports_are_equal_byte_for_byte() {
        let reg = trial_registry();
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        run(&args(a.path()), &Setup::cpu(&reg, 1).unwrap(), &reg).unwrap();
        run(&args(b.path()), &Setup::cpu(&reg, 3).unwrap(), &reg).unwrap();
        for f in [HEIGHT_FILE_NAME, SETTINGS_JSON_FILE_NAME] {
            assert_eq!(
                std::fs::read(a.path().join(f)).unwrap(),
                std::fs::read(b.path().join(f)).unwrap(),
                "{f}"
            );
        }
    }

    #[test]
    fn a_non_height_output_is_refused() {
        let reg = trial_registry();
        let setup = Setup::cpu(&reg, 1).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut a = args(dir.path());
        a.node = "Points:density".into();
        assert!(
            matches!(run(&a, &setup, &reg), Err(CliError::Usage(m)) if m.contains("not a height"))
        );
    }

    #[test]
    fn sea_level_comes_from_the_flag_then_water_bodies_then_the_world() {
        let reg = registry();
        let (p, t) = project_with("custom", -40.0, None);
        assert_eq!(sea_level(Some(3.5), &p, &reg, t).0, 3.5);
        let (level, note) = sea_level(None, &p, &reg, t);
        assert_eq!(level, -40.0);
        assert!(note.contains("Water Bodies node"), "{note}");
        let (p, t) = project_with("world", -40.0, None);
        assert_eq!(sea_level(None, &p, &reg, t).0, 7.0);
        let (p, t) = project_with("none", -40.0, None);
        let (level, note) = sea_level(None, &p, &reg, t);
        assert_eq!(level, 7.0);
        assert!(note.contains("world sea level"), "{note}");
    }

    #[test]
    fn latitude_comes_from_the_flag_then_a_sun_node_then_the_default() {
        let reg = registry();
        let (p, t) = project_with("world", 0.0, Some(-33.5));
        assert_eq!(latitude(Some(12.0), &p, &reg, t).0, 12.0);
        assert_eq!(latitude(None, &p, &reg, t).0, -33.5);
        let (p, t) = project_with("world", 0.0, None);
        assert_eq!(latitude(None, &p, &reg, t).0, DEFAULT_LATITUDE_DEG);
    }

    #[test]
    fn the_square_is_as_wide_as_the_longer_side_of_the_world() {
        let mut p = Project::new("t");
        p.world.rect.max.x = p.world.rect.min.x + 150_000.0;
        p.world.rect.max.y = p.world.rect.min.y + 300_000.0;
        assert_eq!(square_width_km(&p), 300.0);
        p.world.rect.max.x = p.world.rect.min.x + 400_000.0;
        assert_eq!(square_width_km(&p), 400.0);
    }

    #[test]
    fn compute_is_forced_to_cpu() {
        let flags = EvalFlags {
            compute: Some(ComputePolicy::GpuPreferred),
            ..EvalFlags::default()
        };
        assert_eq!(cpu_only(&flags).compute, Some(ComputePolicy::CpuOnly));
    }
}
