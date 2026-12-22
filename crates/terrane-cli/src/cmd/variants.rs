//! Seed variants in one build: `terrane build <project> --variants N [--vary NODE,...]`.
//! Owner: HL15 (plan 5 "CLI", plan 11 "Change of 2026-12-20", review L15). Own design.
//!
//! Variant `i` (1 ... N) is the project with every `Seed` parameter (or only those of the nodes
//! named with `--vary`) set to [`variant_seed`]`(seed, i)`, a hash of the parameter's seed and
//! the variant index. Nothing else changes: the world seed, the profile and every other
//! parameter stay as they are. The hash depends only on the seed and the index, so a variant is
//! the same for any thread count, on a resume and on another machine, and two parameters that
//! share a seed keep sharing one.
//!
//! Each variant is built into its own folder `<out>/variant-NN` ([`variant_dir_name`]) by the
//! ordinary build driver, so it has the outputs, its `manifest.json` and its resumable journal.
//! The folder also gets a copy of the project with the variant's seeds (`<project>.terrane`,
//! with its assets): building that copy with the same profile gives the same files. After the
//! last variant the output folder gets a `manifest.json` that lists every variant's files under
//! their folder, the seeds of each variant, and `complete` only when every variant is complete.
//!
//! The variants run one after another in one process with one evaluation setup. A cancel stops
//! the variant that runs and skips the rest (exit code 2). `--resume` skips the variants whose
//! manifest is complete for the same build key and resumes the first unfinished one.

use crate::cmd::build::{BuildArgs, Prepared, outcome_name, outcome_result, replan, run_one};
use crate::cmd::eval::find_node;
use crate::{CliError, emit, registry};
use clap::Args;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use terrane_core::build::driver::{BuildOutcome, BuildReport, EventSink};
use terrane_core::eval::request::CancelToken;
use terrane_core::graph::{GraphDoc, NodeId};
use terrane_core::io::manifest::ExportManifest;
use terrane_core::ops::hash::combine_seeds;
use terrane_core::params::{ParamKind, ParamValue, Params};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// Largest `--variants` (one folder each; the folder names have at least two digits).
pub const MAX_VARIANTS: u32 = 256;
/// Prefix of a variant's folder name.
pub const VARIANT_DIR_PREFIX: &str = "variant-";
/// Smallest number of digits in a variant folder name (`variant-01`).
const VARIANT_DIR_DIGITS: usize = 2;
/// Salt of the variant hash ("variants" in ASCII), so variant seeds do not collide with other
/// uses of `combine_seeds` on the same seed.
const VARIANT_SALT: u64 = 0x7661_7269_616e_7473;

/// The variant options of `terrane build`.
#[derive(Args, Debug, Clone, Default, PartialEq)]
pub struct VariantArgs {
    /// Build N seed variants, each in its own folder (variant-01 ...) with its outputs, its
    /// manifest and a copy of the project with the variant's seeds. Variant i sets every Seed
    /// parameter to a hash of its seed and i.
    #[arg(long, value_name = "N",
          value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_VARIANTS)))]
    pub variants: Option<u32>,
    /// Vary only the Seed parameters of these nodes (id, label or type id; repeat the flag or
    /// separate with commas). Default: every node.
    #[arg(
        long,
        value_name = "NODE",
        requires = "variants",
        value_delimiter = ','
    )]
    pub vary: Vec<String>,
}

/// The seed of a Seed parameter in variant `index`: a hash of the seed and the index.
pub fn variant_seed(seed: u64, index: u32) -> u64 {
    combine_seeds(seed, combine_seeds(VARIANT_SALT, u64::from(index)))
}

/// The folder name of variant `index` of `count`: `variant-01`, or more digits for more
/// variants, so the folders sort in order.
pub fn variant_dir_name(index: u32, count: u32) -> String {
    let width = count.to_string().len().max(VARIANT_DIR_DIGITS);
    format!("{VARIANT_DIR_PREFIX}{index:0width$}")
}

/// The ids of the Seed parameters of a node type.
fn seed_params(reg: &Registry, type_id: &str) -> Vec<&'static str> {
    reg.spec(type_id).map_or_else(Vec::new, |spec| {
        spec.params
            .iter()
            .filter(|p| matches!(p.kind, ParamKind::Seed))
            .map(|p| p.id)
            .collect()
    })
}

/// The nodes named with `--vary`; `None` (every node) when none is named. A name that matches
/// no node, a port, or a node without a Seed parameter is a usage error.
pub fn vary_selection(
    doc: &GraphDoc,
    reg: &Registry,
    names: &[String],
) -> Result<Option<BTreeSet<NodeId>>, CliError> {
    if names.is_empty() {
        return Ok(None);
    }
    let mut set = BTreeSet::new();
    for name in names {
        let (id, port) = find_node(doc, name)?;
        if port.is_some() {
            return Err(CliError::Usage(format!(
                "--vary {name}: name a node, not a port"
            )));
        }
        let type_id = doc.nodes.get(&id).map_or("", |n| n.type_id.as_str());
        if seed_params(reg, type_id).is_empty() {
            return Err(CliError::Usage(format!(
                "--vary {name}: the node has no Seed parameter"
            )));
        }
        set.insert(id);
    }
    Ok(Some(set))
}

/// The project of variant `index` and its seeds (`"<node id>.<param>"` to the new seed).
/// `only` limits the change to these nodes; nodes of unknown types are left as they are.
pub fn variant_project(
    project: &Project,
    reg: &Registry,
    only: Option<&BTreeSet<NodeId>>,
    index: u32,
) -> (Project, BTreeMap<String, u64>) {
    let mut variant = project.clone();
    let mut seeds = BTreeMap::new();
    for (id, node) in &mut variant.graph.nodes {
        if only.is_some_and(|s| !s.contains(id)) {
            continue;
        }
        let Some(spec) = reg.spec(&node.type_id) else {
            continue;
        };
        // the defaults fill parameters the file leaves out
        let current = Params::normalize(spec.params, &node.params).unwrap_or_default();
        for param in seed_params(reg, &node.type_id) {
            let seed = match current.get(param) {
                Some(ParamValue::Seed(s)) => *s,
                _ => 0,
            };
            let new = variant_seed(seed, index);
            node.params.set(param, ParamValue::Seed(new));
            seeds.insert(format!("{}.{param}", id.0), new);
        }
    }
    (variant, seeds)
}

/// What one variant produced.
struct VariantRun {
    index: u32,
    dir: String,
    seeds: BTreeMap<String, u64>,
    /// `None` when the variant was skipped on a resume (its manifest was complete).
    report: Option<BuildReport>,
}

impl VariantRun {
    fn complete(&self) -> bool {
        self.report
            .as_ref()
            .is_none_or(|r| r.outcome == BuildOutcome::Complete)
    }

    fn to_json(&self) -> Value {
        let r = self.report.as_ref();
        json!({
            "index": self.index,
            "dir": self.dir,
            "outcome": r.map_or("complete", |r| outcome_name(&r.outcome)),
            "skipped": r.is_none(),
            "seeds": self.seeds,
            "files": r.map(|r| r.files.iter().map(|f| f.rel.clone()).collect::<Vec<_>>()),
            "tiles_total": r.map_or(0, |r| r.tiles_total),
            "tiles_written": r.map_or(0, |r| r.tiles_written),
            "tiles_skipped": r.map_or(0, |r| r.tiles_skipped),
            "elapsed_s": r.map_or(0.0, |r| r.elapsed.as_secs_f64()),
        })
    }
}

/// Builds the variants of `a.variants` with the prepared setup (`p` is re-planned for each).
pub fn build_variants(
    p: &mut Prepared,
    a: &BuildArgs,
    count: u32,
    sink: &EventSink,
    json: bool,
    cancel: &CancelToken,
) -> Result<(), CliError> {
    let reg = registry();
    let base = p.project.clone();
    let only = vary_selection(&base.graph, &reg, &a.variants.vary)?;
    let top = p.out_dir.clone();
    create_dir(&top)?;
    let mut runs = Vec::new();
    for index in 1..=count {
        if cancel.is_cancelled() {
            break;
        }
        let dir = variant_dir_name(index, count);
        let (project, seeds) = variant_project(&base, &reg, only.as_ref(), index);
        replan(p, project, top.join(&dir), &a.project)?;
        let skip = a.resume && finished(&p.out_dir, &p.plan.key);
        announce(index, count, &dir, skip, json);
        let report = if skip {
            None
        } else {
            create_dir(&p.out_dir)?;
            save_copy(&p.project, &p.out_dir, &a.project)?;
            Some(run_one(p, a, sink, json, cancel)?)
        };
        let run = VariantRun {
            index,
            dir,
            seeds,
            report,
        };
        let stop = !run.complete();
        runs.push(run);
        if stop {
            break;
        }
    }
    let manifest = write_manifest(&top, &runs, count, only.as_ref())?;
    let summary = summary_json(p, &top, &manifest, &runs, count);
    if json {
        let mut done = summary;
        done["event"] = json!("done");
        crate::cmd::build::print_line(&done);
    } else {
        emit(&format!("{summary}\n"))?;
    }
    let last = runs
        .iter()
        .rev()
        .find_map(|r| r.report.as_ref().map(|r| r.outcome.clone()));
    match last {
        Some(o) => outcome_result(&o),
        // every variant skipped, or cancelled before the first one started
        None if runs.len() == count as usize => Ok(()),
        None => Err(CliError::Cancelled),
    }
}

/// The `variant` progress line (JSON) or log line (text) before a variant starts.
fn announce(index: u32, count: u32, dir: &str, skipped: bool, json: bool) {
    if json {
        crate::cmd::build::print_line(&json!({
            "event": "variant", "index": index, "count": count, "dir": dir, "skipped": skipped,
        }));
    } else if skipped {
        eprintln!("terrane: variant {index} of {count} ({dir}): complete, skipped");
    } else {
        eprintln!("terrane: variant {index} of {count} ({dir})");
    }
}

fn create_dir(dir: &Path) -> Result<(), CliError> {
    std::fs::create_dir_all(dir).map_err(|e| CliError::Failed(format!("{}: {e}", dir.display())))
}

/// True when the folder holds a complete build of `key` whose files are all there.
fn finished(dir: &Path, key: &str) -> bool {
    let Ok(m) = ExportManifest::read(dir) else {
        return false;
    };
    let same_key = m
        .info
        .get("build")
        .and_then(|b| b.get("key"))
        .and_then(Value::as_str)
        == Some(key);
    let files_there = m.files.iter().all(|f| {
        std::fs::metadata(dir.join(&f.path)).is_ok_and(|md| md.is_file() && md.len() == f.bytes)
    });
    m.complete && same_key && files_there
}

/// Saves the variant's project (and its assets) into its folder under the project's file name.
fn save_copy(project: &Project, dir: &Path, project_path: &Path) -> Result<PathBuf, CliError> {
    let name = project_path.file_name().map_or_else(
        || "project.terrane".into(),
        |n| n.to_string_lossy().into_owned(),
    );
    let path = dir.join(name);
    project
        .save(&path)
        .map_err(|e| CliError::Failed(format!("{}: {e}", path.display())))?;
    Ok(path)
}

/// The output folder's manifest: every variant's files under its folder, the seeds, and
/// `complete` only when all `count` variants are complete.
fn write_manifest(
    top: &Path,
    runs: &[VariantRun],
    count: u32,
    only: Option<&BTreeSet<NodeId>>,
) -> Result<PathBuf, CliError> {
    let mut m = ExportManifest::default();
    for run in runs {
        // a variant cancelled before its driver wrote anything has no manifest yet
        let Ok(vm) = ExportManifest::read(&top.join(&run.dir)) else {
            continue;
        };
        for mut f in vm.files {
            f.path = format!("{}/{}", run.dir, f.path);
            m.files.push(f);
        }
    }
    m.files.sort_by(|a, b| a.path.cmp(&b.path));
    m.complete = runs.len() == count as usize && runs.iter().all(VariantRun::complete);
    let vary = only.map_or(json!("all"), |s| {
        json!(s.iter().map(|n| n.0).collect::<Vec<_>>())
    });
    m.info.insert(
        "variants".into(),
        json!({
            "count": count,
            "vary": vary,
            "variants": runs.iter().map(|r| json!({
                "index": r.index,
                "dir": r.dir,
                "complete": r.complete(),
                "seeds": r.seeds,
            })).collect::<Vec<_>>(),
        }),
    );
    m.write(top)
        .map_err(|e| CliError::Failed(format!("{}: {e}", top.display())))
}

/// The summary of a variant build (stdout, or the `done` progress object): the totals of every
/// variant, and `files` relative to the output folder (`variant-01/<file>` ...).
fn summary_json(
    p: &Prepared,
    top: &Path,
    manifest: &Path,
    runs: &[VariantRun],
    count: u32,
) -> Value {
    let reports = || runs.iter().filter_map(|r| r.report.as_ref());
    let outcome = if runs.len() == count as usize && runs.iter().all(VariantRun::complete) {
        "complete"
    } else {
        reports()
            .next_back()
            .map_or("cancelled", |r| outcome_name(&r.outcome))
    };
    let files: Vec<String> = ExportManifest::read(top)
        .map(|m| m.files.into_iter().map(|f| f.path).collect())
        .unwrap_or_default();
    let mut notices: Vec<String> = Vec::new();
    for n in reports().flat_map(|r| r.notices.iter()) {
        if !notices.contains(n) {
            notices.push(n.clone());
        }
    }
    json!({
        "outcome": outcome,
        "message": reports().next_back().and_then(|r| match &r.outcome {
            BuildOutcome::Stopped(m) => Some(m.clone()),
            _ => None,
        }),
        "project": p.project.name,
        "profile": p.profile.name,
        "res": p.profile.res,
        "out_dir": top.display().to_string(),
        "manifest": manifest.display().to_string(),
        "files": files,
        "variants": runs.iter().map(VariantRun::to_json).collect::<Vec<_>>(),
        "variants_count": count,
        "tiles_total": reports().map(|r| r.tiles_total).sum::<u64>(),
        "tiles_written": reports().map(|r| r.tiles_written).sum::<u64>(),
        "tiles_skipped": reports().map(|r| r.tiles_skipped).sum::<u64>(),
        "fallbacks": reports().map(|r| r.fallbacks.len()).sum::<usize>(),
        "notices": notices,
        "threads": p.setup.threads,
        "backend": p.setup.backend_name(),
        "elapsed_s": reports().map(|r| r.elapsed.as_secs_f64()).sum::<f64>(),
        "peak_scratch_bytes": reports().map(|r| r.peak_scratch_bytes).max().unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::graph::NodeDoc;

    fn project_with_noises() -> (Project, NodeId, NodeId, NodeId) {
        let mut p = Project::default();
        let mut a = NodeDoc::new("basic.noise");
        a.params.set("seed", ParamValue::Seed(11));
        a.label = Some("Base".into());
        let a = p.graph.add_node(a);
        // seed left out: the default (0) is varied
        let b = p.graph.add_node(NodeDoc::new("basic.noise"));
        let c = p.graph.add_node(NodeDoc::new("basic.constant"));
        (p, a, b, c)
    }

    fn seed_of(p: &Project, id: NodeId) -> Option<u64> {
        match p.graph.nodes[&id].params.get("seed") {
            Some(ParamValue::Seed(s)) => Some(*s),
            _ => None,
        }
    }

    #[test]
    fn variant_seeds_depend_on_seed_and_index_only() {
        assert_eq!(variant_seed(11, 1), variant_seed(11, 1));
        assert_ne!(variant_seed(11, 1), variant_seed(11, 2));
        assert_ne!(variant_seed(11, 1), variant_seed(12, 1));
        assert_ne!(variant_seed(11, 1), 11);
        // pinned values (computed outside Rust from the MurmurHash3 rounds of `combine_seeds`):
        // a change of the hash would change every variant users have built
        assert_eq!(variant_seed(11, 1), 8_604_906_962_529_463_939);
        assert_eq!(variant_seed(0, 1), 17_651_603_349_692_094_962);
        let seen: BTreeSet<u64> = (1..=MAX_VARIANTS).map(|i| variant_seed(7, i)).collect();
        assert_eq!(seen.len(), MAX_VARIANTS as usize);
    }

    #[test]
    fn folder_names_sort_in_order() {
        assert_eq!(variant_dir_name(1, 4), "variant-01");
        assert_eq!(variant_dir_name(12, 99), "variant-12");
        assert_eq!(variant_dir_name(7, 256), "variant-007");
        let names: Vec<String> = (1..=120).map(|i| variant_dir_name(i, 120)).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
    }

    #[test]
    fn every_seed_parameter_varies_unless_nodes_are_named() {
        let reg = registry();
        let (p, a, b, c) = project_with_noises();
        let (v, seeds) = variant_project(&p, &reg, None, 3);
        assert_eq!(seed_of(&v, a), Some(variant_seed(11, 3)));
        assert_eq!(seed_of(&v, b), Some(variant_seed(0, 3)));
        assert_eq!(seed_of(&v, c), None);
        assert_eq!(seeds.len(), 2);
        assert_eq!(seeds[&format!("{}.seed", a.0)], variant_seed(11, 3));
        // the original is untouched
        assert_eq!(seed_of(&p, a), Some(11));

        let only: BTreeSet<NodeId> = [b].into();
        let (v, seeds) = variant_project(&p, &reg, Some(&only), 3);
        assert_eq!(seed_of(&v, a), Some(11));
        assert_eq!(seed_of(&v, b), Some(variant_seed(0, 3)));
        assert_eq!(seeds.len(), 1);
    }

    #[test]
    fn vary_names_nodes_with_seeds() {
        let reg = registry();
        let (p, a, b, c) = project_with_noises();
        assert_eq!(vary_selection(&p.graph, &reg, &[]).unwrap(), None);
        let names = vec!["Base".to_string(), b.0.to_string()];
        let set = vary_selection(&p.graph, &reg, &names).unwrap().unwrap();
        assert_eq!(set, [a, b].into());
        for bad in [c.0.to_string(), "Base:height".into(), "Nope".into()] {
            let e = vary_selection(&p.graph, &reg, std::slice::from_ref(&bad)).unwrap_err();
            assert!(matches!(e, CliError::Usage(_)), "{bad}: {e}");
        }
    }

    #[test]
    fn a_complete_manifest_of_the_same_key_is_finished() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!finished(dir.path(), "k"));
        std::fs::write(dir.path().join("a.png"), b"abc").unwrap();
        let mut m = ExportManifest::default();
        m.add_file(dir.path(), "a.png", "png").unwrap();
        m.info.insert("build".into(), json!({"key": "k"}));
        m.write(dir.path()).unwrap();
        assert!(!finished(dir.path(), "k"), "incomplete");
        m.complete = true;
        m.write(dir.path()).unwrap();
        assert!(finished(dir.path(), "k"));
        assert!(!finished(dir.path(), "other"));
        std::fs::write(dir.path().join("a.png"), b"ab").unwrap();
        assert!(!finished(dir.path(), "k"), "a changed file");
    }
}
