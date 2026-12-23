//! `terrane spec` (HL16): the compact graph spec for scripts. Owner: HL16.
//!
//! - `terrane spec from <project> [--out FILE] [--positions]`: writes the spec of a project
//!   (to stdout without `--out`). Parts a spec does not carry are listed on stderr.
//! - `terrane spec validate <spec>`: checks node types, parameters and link ports against the
//!   registry, then the graph check of the app. Every problem is printed on stderr as
//!   `file:line: error|warning: message`; stdout gets one JSON object. Exit 1 on any error.
//! - `terrane spec make <spec> --out <project.terrane> [--force]`: validates, lays the graph
//!   out in columns by depth (nodes with `at` keep their place) and writes the project.
//!
//! `-` as the spec file reads stdin. The format: `docs/dev/graph-spec.md` and
//! `terrane_core::project::spec`.

use crate::{CliError, emit, registry};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::io::Read;
use std::path::{Path, PathBuf};
use terrane_core::project::format::Project;
use terrane_core::project::resources::write_atomic;
use terrane_core::project::spec::{FromOptions, GraphSpec, SpecProblem};
use terrane_core::registry::Registry;

/// The spec file name that means stdin.
const STDIN_NAME: &str = "-";
/// Largest spec read, in bytes (a spec of 100,000 nodes is far smaller).
const MAX_SPEC_BYTES: u64 = 64 << 20;

/// `terrane spec`.
#[derive(Subcommand, Debug)]
pub enum SpecCommand {
    /// Write the compact graph spec of a project.
    From(FromArgs),
    /// Check a spec's node types, parameters and link ports; problems carry their line.
    Validate {
        /// The spec file (`-` = stdin).
        spec: PathBuf,
    },
    /// Turn a spec into a project file with a tidy layout.
    Make(MakeArgs),
}

/// `terrane spec from`.
#[derive(Args, Debug)]
pub struct FromArgs {
    /// The project file.
    pub project: PathBuf,
    /// Write the spec to this file instead of stdout.
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Keep the node positions (`at x y` lines).
    #[arg(long)]
    pub positions: bool,
}

/// `terrane spec make`.
#[derive(Args, Debug)]
pub struct MakeArgs {
    /// The spec file (`-` = stdin).
    pub spec: PathBuf,
    /// The project file to write.
    #[arg(long)]
    pub out: PathBuf,
    /// Replace an existing project file.
    #[arg(long)]
    pub force: bool,
}

/// Runs `terrane spec`.
pub fn main(c: &SpecCommand) -> Result<(), CliError> {
    let reg = registry();
    match c {
        SpecCommand::From(a) => from(a, &reg),
        SpecCommand::Validate { spec } => validate(spec, &reg),
        SpecCommand::Make(a) => make(a, &reg),
    }
}

fn from(a: &FromArgs, reg: &Registry) -> Result<(), CliError> {
    let project = crate::cmd::build::load_project(&a.project)?;
    let opts = FromOptions {
        positions: a.positions,
    };
    let (spec, warnings) = GraphSpec::from_project(&project, reg, opts);
    for w in &warnings {
        eprintln!("terrane: {}: {w}", a.project.display());
    }
    let text = spec.to_text();
    match &a.out {
        None => emit(&text),
        Some(out) => {
            write_atomic(out, text.as_bytes())
                .map_err(|e| CliError::Failed(format!("{}: {e}", out.display())))?;
            let summary = json!({
                "project": a.project, "out": out,
                "nodes": spec.nodes.len(), "links": spec.links.len(), "warnings": warnings,
            });
            emit(&format!("{summary}\n"))
        }
    }
}

fn validate(path: &Path, reg: &Registry) -> Result<(), CliError> {
    let problems = match GraphSpec::parse(&read_spec(path)?) {
        Ok(spec) => spec.validate(reg),
        Err(problems) => problems,
    };
    report(path, &problems);
    let errors = problems.iter().filter(|p| p.is_error()).count();
    let summary = json!({
        "spec": path, "ok": errors == 0, "errors": errors,
        "warnings": problems.len() - errors, "problems": problems_json(&problems),
    });
    emit(&format!("{summary}\n"))?;
    if errors > 0 {
        return Err(CliError::Failed(format!(
            "{}: {errors} errors",
            path.display()
        )));
    }
    Ok(())
}

fn make(a: &MakeArgs, reg: &Registry) -> Result<(), CliError> {
    if a.out.exists() && !a.force {
        return Err(CliError::Usage(format!(
            "{} exists (use --force to replace it)",
            a.out.display()
        )));
    }
    let mut spec = GraphSpec::parse(&read_spec(&a.spec)?).map_err(|p| refused(&a.spec, &p))?;
    let problems = spec.validate(reg);
    if problems.iter().any(SpecProblem::is_error) {
        return Err(refused(&a.spec, &problems));
    }
    report(&a.spec, &problems);
    if spec.name.is_none() {
        spec.name = project_name(&a.out);
    }
    let project = spec.to_project(reg).map_err(|p| refused(&a.spec, &p))?;
    let saved = save(&project, &a.out)?;
    let summary = json!({
        "spec": a.spec, "out": a.out, "bytes": saved,
        "nodes": project.graph.nodes.len(), "links": project.graph.edges.len(),
        "warnings": problems_json(&problems),
    });
    emit(&format!("{summary}\n"))
}

fn save(project: &Project, out: &Path) -> Result<u64, CliError> {
    project
        .save(out)
        .map(|r| r.bytes)
        .map_err(|e| CliError::Failed(format!("{}: {e}", out.display())))
}

/// The project name of a spec that names none: the output file's stem.
fn project_name(out: &Path) -> Option<String> {
    out.file_stem().map(|s| s.to_string_lossy().into_owned())
}

/// Read a spec file, or stdin for `-`.
fn read_spec(path: &Path) -> Result<String, CliError> {
    let fail = |e: std::io::Error| CliError::Usage(format!("{}: {e}", path.display()));
    let mut text = String::new();
    if path.as_os_str() == STDIN_NAME {
        std::io::stdin()
            .take(MAX_SPEC_BYTES)
            .read_to_string(&mut text)
            .map_err(fail)?;
    } else {
        std::fs::File::open(path)
            .map_err(fail)?
            .take(MAX_SPEC_BYTES)
            .read_to_string(&mut text)
            .map_err(fail)?;
    }
    Ok(text)
}

/// Print every problem as `file:line: severity: message` on stderr.
fn report(path: &Path, problems: &[SpecProblem]) {
    for p in problems {
        let what = if p.is_error() { "error" } else { "warning" };
        eprintln!("{}:{}: {what}: {}", path.display(), p.line, p.msg);
    }
}

fn refused(path: &Path, problems: &[SpecProblem]) -> CliError {
    report(path, problems);
    let errors = problems.iter().filter(|p| p.is_error()).count();
    CliError::Failed(format!(
        "{}: {errors} errors; no project written",
        path.display()
    ))
}

fn problems_json(problems: &[SpecProblem]) -> Value {
    problems
        .iter()
        .map(|p| json!({ "line": p.line, "error": p.is_error(), "msg": p.msg }))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::project::spec::same_graph;

    /// The registry of this binary plus the trial pack, which the fixtures `trial-*` use
    /// (the binary registers it only with the feature `trial-nodes`).
    fn full_registry() -> Registry {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        if reg.spec("trial.noise").is_none() {
            terrane_pack_trial::register(&mut reg);
        }
        reg
    }

    fn fixtures_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
    }

    /// Every `.terrane` file below `dir`, sorted.
    fn projects(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                out.extend(projects(&p));
            } else if p.extension().is_some_and(|e| e == "terrane") {
                out.push(p);
            }
        }
        out
    }

    #[test]
    fn every_fixture_project_converts_to_a_spec_and_back() {
        let reg = full_registry();
        let files = projects(&fixtures_dir());
        assert!(files.len() >= 50, "found only {} fixtures", files.len());
        for path in files {
            let project = Project::load(&path).expect("fixture loads").project;
            let (spec, _) = GraphSpec::from_project(&project, &reg, FromOptions::default());
            let text = spec.to_text();
            let parsed = GraphSpec::parse(&text)
                .unwrap_or_else(|p| panic!("{}: {p:?}\n{text}", path.display()));
            let made = parsed
                .to_project(&reg)
                .unwrap_or_else(|p| panic!("{}: {p:?}\n{text}", path.display()));
            if let Err(e) = same_graph(&project.graph, &made.graph) {
                panic!("{}: {e}", path.display());
            }
            assert_eq!(made.world, project.world, "{}", path.display());
            assert_eq!(made.name, project.name, "{}", path.display());
            assert_eq!(made.settings, project.settings, "{}", path.display());
            let (again, _) = GraphSpec::from_project(&made, &reg, FromOptions::default());
            assert_eq!(again.to_text(), text, "{}", path.display());
        }
    }

    #[test]
    fn positions_are_kept_on_request() {
        let reg = registry();
        let project = Project::load(&fixtures_dir().join("m3/HL20.terrane"))
            .unwrap()
            .project;
        let opts = FromOptions { positions: true };
        let (spec, _) = GraphSpec::from_project(&project, &reg, opts);
        let made = GraphSpec::parse(&spec.to_text())
            .unwrap()
            .to_project(&reg)
            .unwrap();
        for (a, b) in project.graph.nodes.values().zip(made.graph.nodes.values()) {
            assert_eq!(a.pos, b.pos);
        }
    }

    #[test]
    fn make_writes_a_loadable_project_and_validate_names_lines() {
        let reg = registry();
        let dir = std::env::temp_dir().join(format!("terrane-spec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spec_path = dir.join("hl20.tspec");
        let project = Project::load(&fixtures_dir().join("m3/HL20.terrane"))
            .unwrap()
            .project;
        let (spec, _) = GraphSpec::from_project(&project, &reg, FromOptions::default());
        std::fs::write(&spec_path, spec.to_text()).unwrap();
        let out = dir.join("made.terrane");
        let args = MakeArgs {
            spec: spec_path.clone(),
            out: out.clone(),
            force: true,
        };
        make(&args, &reg).unwrap();
        let loaded = Project::load(&out).unwrap().project;
        same_graph(&project.graph, &loaded.graph).unwrap();
        let refused = make(
            &MakeArgs {
                force: false,
                ..args
            },
            &reg,
        );
        assert!(matches!(refused, Err(CliError::Usage(_))));
        let bad = spec
            .to_text()
            .replace("-> tile_cut.height", "-> tile_cut.heigth");
        std::fs::write(&spec_path, bad).unwrap();
        assert!(validate(&spec_path, &reg).is_err());
        let problems = GraphSpec::parse(&read_spec(&spec_path).unwrap())
            .unwrap()
            .validate(&reg);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].msg.contains("no input port `heigth`"));
        std::fs::remove_dir_all(&dir).ok();
    }
}
