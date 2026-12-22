//! `terrane info`: a project's world, nodes, resources and problems, or (without a project) this
//! build's set-up: version, features, cores, Auto threads and registered nodes (plan 5 "CLI").
//! Owner: E9. Text by default, JSON with `--json`.

use crate::CliError;
use clap::Args;
use serde_json::{Value, json};
use std::path::PathBuf;
use terrane_core::eval::threads::{IoThreads, Role, auto_threads, available_cores};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// Arguments of `terrane info`.
#[derive(Args, Debug, Clone, Default)]
pub struct InfoArgs {
    /// A project file; without one, information about this build.
    pub project: Option<PathBuf>,
    /// Print JSON instead of text.
    #[arg(long)]
    pub json: bool,
}

/// Runs `terrane info`; returns the text to print (ends with a newline). The project is read on
/// an IO thread of `io` (plan 2.9).
pub fn run(a: &InfoArgs, reg: &Registry, io: &IoThreads) -> Result<String, CliError> {
    let v = match &a.project {
        Some(p) => {
            let loaded = Project::load_on(io, p.clone())
                .wait()
                .map_err(|e| CliError::Failed(format!("{}: {e}", p.display())))?
                .map_err(|e| CliError::Usage(format!("{}: {e}", p.display())))?;
            let mut v = project_json(&loaded.project, reg);
            v["file"] = json!(p.display().to_string());
            v["load_warnings"] = json!(loaded.report.warnings);
            v["resource_problems"] = loaded
                .report
                .resource_problems
                .iter()
                .map(|r| json!(format!("{r:?}")))
                .collect();
            v
        }
        None => build_json(reg),
    };
    if a.json {
        serde_json::to_string_pretty(&v)
            .map(|s| s + "\n")
            .map_err(|e| CliError::Failed(e.to_string()))
    } else {
        Ok(to_text(&v))
    }
}

/// Information about this build.
pub fn build_json(reg: &Registry) -> Value {
    let cores = available_cores();
    json!({
        "program": "terrane",
        "version": env!("CARGO_PKG_VERSION"),
        "features": crate::features(),
        "cores": cores,
        "auto_threads": auto_threads(Role::Cli, cores),
        "nodes": reg.len(),
        "registry_problems": reg.problems(),
    })
}

/// A project summary: name, world, nodes (with unknown types marked), edge and resource counts,
/// graph issues against `reg`.
pub fn project_json(p: &Project, reg: &Registry) -> Value {
    let w = &p.world;
    let nodes: Vec<Value> = p
        .graph
        .nodes
        .iter()
        .map(|(id, n)| {
            json!({
                "id": id.0,
                "type": n.type_id,
                "label": n.label,
                "known": reg.get(&n.type_id).is_some(),
                "bypass": n.bypass,
                "override_res": n.override_res,
                "outputs": reg.spec(&n.type_id).map(|s| s.outputs.iter().map(|o| o.id).collect::<Vec<_>>()),
            })
        })
        .collect();
    let issues: Vec<Value> = p
        .graph
        .check(reg)
        .into_iter()
        .map(|i| json!({"node": i.node.0, "msg": i.msg}))
        .collect();
    json!({
        "name": p.name,
        "world": {
            "min": [w.rect.min.x, w.rect.min.y],
            "max": [w.rect.max.x, w.rect.max.y],
            "height_range": [w.height_range.0, w.height_range.1],
            "sea_level": w.sea_level,
            "seed": w.seed,
        },
        "nodes": nodes,
        "edges": p.graph.edges.len(),
        "resources": p.resource_table().len(),
        "unknown_types": p.placeholders(reg).len(),
        "issues": issues,
    })
}

/// Width of the label column of the text form.
const LABEL_WIDTH: usize = 14;

/// The text form of [`build_json`] or [`project_json`].
pub fn to_text(v: &Value) -> String {
    if v.get("program").is_some() {
        build_text(v)
    } else {
        project_text(v)
    }
}

/// One `label  value` line; a string value is written without quotes.
fn line(s: &mut String, k: &str, val: &Value) {
    let t = match val {
        Value::String(x) => x.clone(),
        other => other.to_string(),
    };
    s.push_str(&format!("{k:<LABEL_WIDTH$}{t}\n"));
}

/// The text form of [`build_json`].
fn build_text(v: &Value) -> String {
    let mut s = String::new();
    for k in ["version", "features", "cores", "auto_threads", "nodes"] {
        line(&mut s, k, &v[k]);
    }
    if let Some(p) = v["registry_problems"].as_array().filter(|p| !p.is_empty()) {
        line(&mut s, "problems", &json!(p.len()));
    }
    s
}

/// The text form of [`project_json`].
fn project_text(v: &Value) -> String {
    let mut s = String::new();
    for k in ["name", "file"] {
        if !v[k].is_null() {
            line(&mut s, k, &v[k]);
        }
    }
    let w = &v["world"];
    s.push_str(&format!(
        "{:<LABEL_WIDTH$}{} .. {} m, height {} m, sea level {}, seed {}\n",
        "world", w["min"], w["max"], w["height_range"], w["sea_level"], w["seed"]
    ));
    for k in ["edges", "resources", "unknown_types"] {
        line(&mut s, k, &v[k]);
    }
    let nodes = v["nodes"].as_array().cloned().unwrap_or_default();
    line(&mut s, "nodes", &json!(nodes.len()));
    for n in &nodes {
        let label = n["label"].as_str().unwrap_or("");
        let mark = if n["known"] == json!(true) {
            ""
        } else {
            "  (unknown type)"
        };
        s.push_str(&format!(
            "  {:>4}  {:<28}{}{}\n",
            n["id"],
            n["type"].as_str().unwrap_or(""),
            label,
            mark
        ));
    }
    let issues = v["issues"].as_array().cloned().unwrap_or_default();
    if !issues.is_empty() {
        line(&mut s, "issues", &json!(issues.len()));
        for i in &issues {
            s.push_str(&format!(
                "  node {}: {}\n",
                i["node"],
                i["msg"].as_str().unwrap_or("")
            ));
        }
    }
    for k in ["load_warnings", "resource_problems"] {
        for x in v[k].as_array().cloned().unwrap_or_default() {
            line(&mut s, "warning", &json!(x.as_str().unwrap_or("")));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn io() -> IoThreads {
        IoThreads::start().unwrap()
    }

    fn trial() -> Registry {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        r
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    #[test]
    fn build_info() {
        let reg = trial();
        let v = build_json(&reg);
        assert_eq!(v["nodes"], 32);
        assert!(v["auto_threads"].as_u64().unwrap() >= 1);
        assert_eq!(v["auto_threads"], v["cores"]);
        let t = run(&InfoArgs::default(), &reg, &io()).unwrap();
        assert!(t.contains("version") && t.contains("auto_threads"));
        let j = run(
            &InfoArgs {
                project: None,
                json: true,
            },
            &reg,
            &io(),
        )
        .unwrap();
        assert_eq!(serde_json::from_str::<Value>(&j).unwrap(), v);
    }

    #[test]
    fn project_info_json_and_text() {
        let reg = trial();
        let a = InfoArgs {
            project: Some(fixture("trial-landscape.terrane")),
            json: true,
        };
        let v: Value = serde_json::from_str(&run(&a, &reg, &io()).unwrap()).unwrap();
        assert_eq!(v["name"], "Trial landscape");
        assert_eq!(v["nodes"].as_array().unwrap().len(), 10);
        assert_eq!(v["edges"], 12);
        assert_eq!(v["resources"], 1);
        assert_eq!(v["unknown_types"], 0);
        assert_eq!(v["issues"], json!([]));
        let text = run(
            &InfoArgs {
                json: false,
                ..a.clone()
            },
            &reg,
            &io(),
        )
        .unwrap();
        assert!(text.contains("Trial landscape"));
        assert!(text.contains("trial.thermal"));
        assert!(!text.contains("unknown type"));
    }

    #[test]
    fn unknown_types_and_issues_are_reported() {
        // without the trial pack every node is unknown
        let a = InfoArgs {
            project: Some(fixture("trial-params.terrane")),
            json: false,
        };
        let text = run(&a, &Registry::new(), &io()).unwrap();
        assert!(text.contains("(unknown type)"));
        // with it, the unconnected `convert` node is the one issue
        let v = project_json(
            &Project::load(&fixture("trial-params.terrane"))
                .unwrap()
                .project,
            &trial(),
        );
        assert_eq!(v["unknown_types"], 0);
        assert!(!v["issues"].as_array().unwrap().is_empty());
        assert!(to_text(&v).contains("issues"));
    }

    #[test]
    fn missing_project_is_a_usage_error() {
        let a = InfoArgs {
            project: Some(PathBuf::from("/nonexistent/x.terrane")),
            json: false,
        };
        assert!(matches!(run(&a, &trial(), &io()), Err(CliError::Usage(_))));
    }
}
