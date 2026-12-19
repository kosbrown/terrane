//! `tests/ui/inspector_params.jsonl` headless (tier A), driven like a host.

mod common;

use common::*;
use egui::Context;

#[test]
fn the_inspector_params_script_passes() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    let mut r = runner_file(&repo_tests().join("ui/inspector_params.jsonl"), d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 20_000);
    assert_eq!(code, 0, "{:#?}", h.log);
    assert!(h.frames > 20, "the script ran ({} frames)", h.frames);
}
