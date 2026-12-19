//! M1 verify threads-gpu: the engine bridge's preview gives the same bits for 1 and 3 threads,
//! and the same bits as an evaluation with the options of `terrane eval` (final quality, context
//! 4096, CPU) at the same resolution, when the preview's simulation cap is "Same as build".
//!
//! Checked by hand once against the CLI binary itself: `terrane eval
//! tests/fixtures/trial-landscape.terrane --node 8 --res 512 --compute cpu --threads 3` wrote an
//! EXR whose 262,144 values (rows north-up) equal this preview bit for bit.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use terrane_app_core::engine_bridge::{EngineBridge, ThreadOverrides, default_target};
use terrane_app_core::state::document::Document;
use terrane_app_core::state::prefs::{PerfPrefs, PreviewPrefs};
use terrane_core::data::Data;
use terrane_core::eval::budget::{Budget, default_limit};
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, DEFAULT_CONTEXT_RES, EvalOpts};
use terrane_core::eval::threads::ThreadSetting;
use terrane_core::gpu::types::ComputePolicy;
use terrane_core::graph::GraphSnapshot;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

const RES: u32 = 512;

fn bits(d: &Data) -> Vec<u32> {
    match d {
        Data::Field(f) => f.data().iter().map(|x| x.to_bits()).collect(),
        other => panic!("not a field: {other:?}"),
    }
}

#[test]
fn the_preview_is_thread_independent_and_equals_the_cli_evaluation() {
    let mut r = Registry::new();
    terrane_pack_trial::register(&mut r);
    let reg = Arc::new(r);
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/trial-landscape.terrane");
    let loaded = Project::load(&path).expect("fixture");
    let doc = Document::from_project(loaded.project, Some(path));
    let target = default_target(&doc.project.graph, &reg).expect("target");
    let mut previews = Vec::new();
    for t in [1u32, 3] {
        let mut b = EngineBridge::new(reg.clone());
        b.set_overrides(ThreadOverrides {
            cli: Some(ThreadSetting::Count(t)),
            env: None,
        });
        let perf = PerfPrefs {
            compute: ComputePolicy::CpuOnly,
            ..PerfPrefs::default()
        };
        b.set_prefs(
            &perf,
            &PreviewPrefs {
                res_cap: RES,
                sim_res: None,
            },
        );
        assert!(
            b.request_preview(&doc, Some(target.clone()), false)
                .is_some()
        );
        assert!(b.wait_idle(Duration::from_secs(300)));
        let l = b.latest().expect("a preview result");
        assert_eq!((l.res, &l.target), (RES, &target));
        assert_eq!(b.engine_threads(), t);
        previews.push(bits(&l.data));
    }
    assert!(previews[0] == previews[1], "1 and 3 threads differ");
    // `terrane eval --res 512 --compute cpu`: cmd/eval.rs `eval_opts`
    let engine = Engine::new(reg, Budget::new(default_limit()));
    let opts = EvalOpts {
        world: doc.project.world.clone(),
        resources: doc.project.resource_table(),
        threads: Some(2),
        ..EvalOpts::build(DEFAULT_CONTEXT_RES)
    };
    let g = GraphSnapshot::new(doc.project.graph.clone(), 0);
    let region = doc.project.world.grid_region(RES);
    let cli = engine
        .evaluate(&g, &target, region, &opts, &CancelToken::new())
        .expect("evaluation");
    assert!(
        bits(&cli) == previews[0],
        "the preview differs from the CLI"
    );
}
