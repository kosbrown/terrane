//! The context pass of a build (`terrane_core::eval::context`) gives the bits of the normal plan.
//!
//! For the project files of the nodes, one tile of each end of the graph is made two times: as a request of
//! its own, which makes everything that the simulations read in one piece, and after a context
//! pass in small tiles that all go to the disk and back. Each result that the pass keeps and the
//! tile itself must be equal bit by bit, and the tile may run no simulation of its own.
//!
//! `CONTEXT_BITS_FILE=<project>` with `CONTEXT_BITS_SIZE=<res>,<context>,<tile>` checks one file
//! at another size.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::{Data, PortKind};
use terrane_core::eval::budget::Budget;
use terrane_core::eval::cache::CacheValue;
use terrane_core::eval::context::{ContextLayout, ContextRun};
use terrane_core::eval::engine::{Engine, StepKind};
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::spill::SpillDir;
use terrane_core::eval::tiled::tile_grid;
use terrane_core::graph::{GraphSnapshot, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Arc::new(r)
}

fn same(a: &Data, b: &Data) -> Result<(), String> {
    match (a, b) {
        (Data::Field(x), Data::Field(y)) if x.bits_eq(y) => Ok(()),
        (Data::Field(x), Data::Field(y)) => {
            let pairs = || x.data().iter().zip(y.data());
            let other = pairs().filter(|(p, q)| p.to_bits() != q.to_bits()).count();
            let most = pairs().map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
            Err(format!("{other} of {} values, {most:e}", x.data().len()))
        }
        (Data::Masks(x), Data::Masks(y)) => {
            if !x.maps.keys().eq(y.maps.keys()) {
                return Err("other maps".into());
            }
            for (k, f) in &x.maps {
                let (f, g) = (Data::Field(f.clone()), Data::Field(y.maps[k].clone()));
                same(&f, &g).map_err(|e| format!("map {k}: {e}"))?;
            }
            Ok(())
        }
        (Data::Paths(x), Data::Paths(y)) if x == y => Ok(()),
        (Data::Points(x), Data::Points(y)) if x == y => Ok(()),
        _ => Err("other data".into()),
    }
}

/// The faults of one project, and the number of kept results that were compared.
fn check(reg: &Arc<Registry>, file: &Path, size: [u32; 3]) -> (Vec<String>, usize) {
    let [res, context, tile] = size;
    let mut project = Project::load(file).unwrap().project;
    project.resolve_files_next_to(file.parent().unwrap());
    let mut opts = EvalOpts::build(context);
    opts.world = project.world.clone();
    opts.resources = project.resource_table();
    opts.threads = Some(4);
    let g = GraphSnapshot::new(project.graph.clone(), 0);
    let tiles = tile_grid(&opts.world.grid_region(res), res / 2);
    let region = tiles[tiles.len() / 2].region;
    // the ends of the graph, with everything that the build could write
    let read: BTreeSet<NodeId> = (g.doc().edges.iter()).map(|e| e.from.node).collect();
    let mut targets = Vec::new();
    for (id, n) in g.doc().nodes.iter().filter(|(id, _)| !read.contains(id)) {
        let Some(spec) = reg.spec(&n.type_id) else {
            continue;
        };
        for o in spec.outputs {
            if o.kind.field_kind().is_some() || o.kind == PortKind::Masks {
                targets.push((PortRef::new(*id, o.id), region));
            }
        }
    }
    let (mut bad, mut compared) = (Vec::new(), 0);
    let name = file.file_stem().unwrap().to_string_lossy().to_string();
    let engine = || Arc::new(Engine::new(reg.clone(), Budget::new(64 << 30)));
    let (old, new) = (engine(), engine());
    let cancel = CancelToken::new();
    let layout = ContextLayout::new(&new, &g, &opts, &targets, tile).unwrap();
    let Some(layout) = layout else {
        return (bad, 0);
    };
    let disk = tempfile::tempdir().unwrap();
    let (old_exec, new_exec) = (
        ParallelExecutor::new(old.clone()),
        ParallelExecutor::new(new.clone()),
    );
    let pins = layout.run(&ContextRun {
        exec: &new_exec,
        window: 2,
        spill: Some(SpillDir {
            dir: disk.path().into(),
            keep: 0,
        }),
        progress: None,
        cancel: &cancel,
    });
    assert_eq!(std::fs::read_dir(disk.path()).unwrap().count(), 0, "{name}");
    let wanted: Vec<_> = (targets.iter())
        .map(|(t, r)| old_exec.evaluate(&g, t, *r, &opts, &cancel))
        .collect();
    let pins = match pins {
        Ok(p) => p,
        Err(e) => {
            if wanted.iter().all(|w| w.result.is_ok()) {
                bad.push(format!("{name}: {e}"));
            }
            return (bad, 0);
        }
    };
    for (key, at) in pins.keys() {
        let (Some(a), Some(b)) = (old.cache().get(key), new.cache().get(at)) else {
            bad.push(format!("{name}: a result is not in both caches"));
            continue;
        };
        compared += 1;
        match (&a, &b) {
            (CacheValue::Outputs(a), CacheValue::Outputs(b)) => {
                for (port, d) in b.iter() {
                    if let Err(e) = same(&a[port], d) {
                        bad.push(format!("{name}: {port}: {e}"));
                    }
                }
            }
            (CacheValue::State(a, _), CacheValue::State(b, _)) if a.bytes() == b.bytes() => {}
            _ => bad.push(format!("{name}: another kind of result")),
        }
    }
    for ((t, r), want) in targets.iter().zip(wanted) {
        let got = new_exec.evaluate_after(&pins, &g, t, *r, &opts, &cancel);
        let ran = |what: &str| {
            let steps = got.report.timings.iter();
            steps.filter(|s| s.what == what && !s.cached).count()
        };
        if ran(StepKind::Prepare.name()) > 0 {
            bad.push(format!("{name}: {} runs a simulation again", t.port));
        }
        match (want.result, got.result) {
            (Ok(a), Ok(b)) => {
                if let Err(e) = same(&a, &b) {
                    bad.push(format!("{name}: {}: {e}", t.port));
                }
            }
            (a, b) if a.is_ok() != b.is_ok() => bad.push(format!("{name}: one failed")),
            _ => {}
        }
    }
    (bad, compared)
}

fn files(dir: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let all = std::fs::read_dir(root.join(dir)).unwrap();
    let paths = all.map(|e| e.unwrap().path());
    let mut v: Vec<PathBuf> = paths
        .filter(|p| p.extension().is_some_and(|e| e == "terrane"))
        .collect();
    v.sort();
    v
}

fn check_all(files: &[PathBuf], size: [u32; 3]) {
    let reg = registry();
    let (mut bad, mut compared) = (Vec::new(), 0);
    for f in files {
        let t = std::time::Instant::now();
        let (b, n) = check(&reg, f, size);
        let name = f.file_stem().unwrap().to_string_lossy();
        println!("{:6.1} s {n:3} {name} {b:?}", t.elapsed().as_secs_f64());
        bad.extend(b);
        compared += n;
    }
    assert!(bad.is_empty(), "{bad:#?}");
    assert!(compared > 0);
}

#[test]
fn the_examples_keep_their_bits() {
    check_all(&files("examples"), [512, 128, 128]);
}

#[test]
#[ignore = "some minutes: every template"]
fn the_templates_keep_their_bits() {
    check_all(&files("templates"), [512, 256, 192]);
}

#[test]
#[ignore = "needs CONTEXT_BITS_FILE"]
fn one_file_keeps_its_bits() {
    let file = std::env::var("CONTEXT_BITS_FILE").unwrap();
    let size = std::env::var("CONTEXT_BITS_SIZE").unwrap_or("1024,256,256".into());
    let size: Vec<u32> = size.split(',').map(|v| v.parse().unwrap()).collect();
    check_all(&[file.into()], size.try_into().unwrap());
}
