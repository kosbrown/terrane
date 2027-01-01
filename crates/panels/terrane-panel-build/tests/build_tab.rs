//! The build panel in an app core: Build and Cancel build from the Build menu start and stop a
//! child (a fake `terrane` command written by the test), the app previews with one thread while
//! the child runs, and the probe reports the files, the manifest and the memory peaks.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Context, RawInput, Rect, pos2, vec2};
use serde_json::Value;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_build::progress::SmallerSize;
use terrane_panel_build::{BuildPanel, BuildState};

/// The fake command: `plan` prints a plan object; `build` prints progress, writes the output
/// file and a manifest into `--out`, and on SIGINT writes an incomplete manifest and exits 2.
/// Every call appends its arguments to `args.txt` next to the script.
const FAKE_CLI: &str = r#"#!/bin/sh
here=$(dirname "$0")
echo "$@" >> "$here/args.txt"
cmd=$1
out=""
prev=""
for a in "$@"; do
  if [ "$prev" = "--out" ]; then out=$a; fi
  prev=$a
done
if [ "$cmd" = "plan" ]; then
  echo '{"tiles": 4, "tile": 512, "region_px": [1024, 1024], "threads": 3, "workers": 3,'
  echo ' "bytes": {"output": 2097152, "scratch": 4194304, "refine": 0, "peak": 1073741824,'
  echo '   "budget": 4294967296}, "preflight": {"needed": 1, "free": 99999999, "refused": false},'
  echo ' "seconds": {"total": 1.5, "gpu_estimate": false},'
  echo ' "nodes": [{"label": "Noise", "backend": "cpu", "padding": 1.0}], "notices": []}'
  exit 0
fi
mkdir -p "$out"
trap 'echo "{\"complete\": false}" > "$out/manifest.json"; echo "{\"event\":\"error\",\"message\":\"cancelled\",\"exit_code\":2}"; exit 2' INT
echo '{"event":"phase","phase":"load"}'
if [ -n "$FAKE_LOW_MEMORY" ]; then
  echo '{"event":"memory","memory":{"refused":true,"needed":12884901888,"free":9663676416,"node":"Volcano","smaller":[{"res":512,"context_res":1024,"changes":"res"},{"res":1024,"context_res":512,"changes":"context_res"}]}}'
  echo '{"event":"error","message":"not enough memory","exit_code":3}'
  exit 3
fi
echo '{"event":"phase","phase":"plan"}'
echo '{"event":"start","tile":512,"region_px":[1024,1024],"tiles":4,"layers":1,"threads":3,"backend":"cpu","out_dir":"o","estimate_seconds":1.0}'
echo 'terrane: compute: no GPU; CPU' >&2
echo '{"event":"phase","phase":"sweep"}'
echo '{"event":"work","node":"Volcano","nodes_done":1,"nodes":4,"tiles":4}'
i=0
while [ $i -lt "${FAKE_STEPS:-5}" ]; do sleep 0.1; i=$((i+1)); done
echo '{"event":"tile","layer":"h","tx":0,"ty":0,"state":"done","done":1,"total":4}'
echo '{"event":"tile","layer":"h","tx":1,"ty":0,"state":"done","done":2,"total":4}'
echo '{"event":"tile","layer":"h","tx":0,"ty":1,"state":"done","done":3,"total":4}'
echo '{"event":"tile","layer":"h","tx":1,"ty":1,"state":"done","done":4,"total":4}'
echo x > "$out/n01.png"
echo '{"complete": true}' > "$out/manifest.json"
echo '{"event":"done","outcome":"complete","files":["n01.png"],"fallbacks":0,"notices":[],"elapsed_s":0.5}'
"#;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m2/N01.terrane")
}

/// Write the fake command into `dir`, wrapped so that its sweep waits `steps` x 0.1 s; returns
/// the wrapper.
fn write_fake_cli(dir: &Path, steps: u32) -> PathBuf {
    let cli = dir.join("terrane");
    let wrapper = dir.join("terrane-wrapper");
    std::fs::write(&cli, FAKE_CLI).unwrap();
    let body = format!(
        "#!/bin/sh\nFAKE_STEPS={steps} exec \"{}\" \"$@\"\n",
        cli.display()
    );
    std::fs::write(&wrapper, body).unwrap();
    for f in [&cli, &wrapper] {
        let mut perm = std::fs::metadata(f).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
        std::fs::set_permissions(f, perm).unwrap();
    }
    wrapper
}

/// An app core with the build panel, the basic pack and the N01 document after its first frame
/// on `ctx`; builds go to `out` and use the command `cli`.
fn core_for(ctx: &Context, out: &Path, cli: &Path) -> AppCore {
    let mut reg = Registry::new();
    terrane_pack_basic::register(&mut reg);
    let mut app = AppState::new(Arc::new(reg));
    let project = Project::load(&fixture()).unwrap().project;
    app.doc = Document::from_project(project, Some(fixture()));
    let mut core = AppCore::new(vec![Box::new(BuildPanel)], HostInfo::default()).with_state(app);
    // the first frame loads the toolbar's profile; the test's output folder goes into it
    frame(&mut core, ctx);
    let st = core.extensions().get_or_default::<BuildState>();
    st.editor.profile.out_dir = out.display().to_string();
    st.set_cli(cli.is_file().then(|| cli.to_path_buf()));
    core
}

fn frame(core: &mut AppCore, ctx: &Context) {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
        ..RawInput::default()
    };
    let mut out = ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
    out.textures_delta.clear();
}

fn probe(core: &mut AppCore) -> Value {
    core.extensions()
        .get::<ScriptProbes>()
        .and_then(|p| p.get("build").cloned())
        .unwrap_or(Value::Null)
}

/// Run frames until `done` holds for the probe (at most 30 s).
fn run_until(core: &mut AppCore, ctx: &Context, done: impl Fn(&Value) -> bool) -> Value {
    let start = Instant::now();
    loop {
        frame(core, ctx);
        let p = probe(core);
        if done(&p) {
            return p;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "timed out: {p:#}"
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[test]
fn a_build_runs_in_a_child_and_its_files_are_found() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let mut core = core_for(&ctx, &out, &write_fake_cli(dir.path(), 5));
    core.app_mut().queue(Action::Build);
    let running = run_until(&mut core, &ctx, |p| p["state"] == "running");
    assert_eq!(running["app_build_mode"], true);
    assert_eq!(
        running["app_eval_threads"], 1,
        "the preview drops to one thread"
    );
    let done = run_until(&mut core, &ctx, |p| {
        p["build"]["files_found"] == true && p["state"] == "finished"
    });
    let b = &done["build"];
    assert_eq!(b["outcome"], "complete");
    assert_eq!(b["manifest_complete"], true);
    assert_eq!(b["tiles_finished"], 4);
    assert_eq!(b["grid"], serde_json::json!([2, 2]));
    assert_eq!(b["notices"][0], "compute: no GPU; CPU");
    assert_eq!(b["rss"]["under_budget"], true);
    assert!(b["rss"]["samples"].as_u64().unwrap() >= 1);
    assert_eq!(done["app_build_mode"], false);
    assert!(out.join("n01.png").is_file());
    let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
    let build_line = args.lines().find(|l| l.starts_with("build ")).unwrap();
    for flag in [
        "--progress json",
        "--profile-json",
        "--threads",
        "--mem-budget",
        "--out",
    ] {
        assert!(build_line.contains(flag), "{flag} in {build_line}");
    }
}

#[test]
fn cancel_build_stops_the_child_and_leaves_an_incomplete_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let mut core = core_for(&ctx, &out, &write_fake_cli(dir.path(), 300));
    core.app_mut().queue(Action::Build);
    run_until(&mut core, &ctx, |p| p["build"]["phase"] == "sweep");
    core.app_mut().queue(Action::CancelBuild);
    let done = run_until(&mut core, &ctx, |p| p["state"] == "finished");
    let b = &done["build"];
    assert_eq!(b["outcome"], "cancelled");
    assert_eq!(b["exit_code"], 2);
    assert_eq!(b["manifest_complete"], false);
    assert_eq!(b["cancel_sent"], true);
    assert!(
        b["elapsed_s"].as_f64().unwrap() < 20.0,
        "cancel within the run"
    );
    assert_eq!(done["app_build_mode"], false);
}

/// The user sees the build and the node that runs before the first tile, also when another tab
/// was open.
#[test]
fn a_build_shows_its_node_before_the_first_tile() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let mut core = core_for(&ctx, &out, &write_fake_cli(dir.path(), 300));
    core.app_mut().ui.inspector_tab = "view";
    core.app_mut().ui.inspector_visible = false;
    core.app_mut().queue(Action::Build);
    let p = run_until(&mut core, &ctx, |p| p["build"]["node"] == "Volcano");
    assert_eq!(p["build"]["step"], "prepare");
    assert_eq!(p["build"]["percent"], 25.0);
    assert_eq!(core.app().ui.inspector_tab, "build");
    assert!(core.app().ui.inspector_visible);
    core.app_mut().queue(Action::CancelBuild);
    run_until(&mut core, &ctx, |p| p["state"] == "finished");
}

/// A cancel in the frame of the start is not lost.
#[test]
fn a_cancel_right_after_the_start_ends_the_build() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let mut core = core_for(&ctx, &out, &write_fake_cli(dir.path(), 300));
    core.app_mut().queue(Action::Build);
    core.app_mut().queue(Action::CancelBuild);
    let p = run_until(&mut core, &ctx, |p| p["state"] == "finished");
    assert_eq!(p["build"]["outcome"], "cancelled");
    assert!(p["build"]["elapsed_s"].as_f64().unwrap() < 10.0);
}

/// A resume that is refused for the memory keeps the finished tiles: Resume stays.
#[test]
fn a_refused_resume_can_be_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let cli = write_fake_cli(dir.path(), 300);
    let low = dir.path().join("low");
    let body = format!(
        "#!/bin/sh\ncase \"$*\" in *--resume*) export FAKE_LOW_MEMORY=1;; esac\nexec \"{}\" \"$@\"\n",
        cli.display()
    );
    std::fs::write(&low, body).unwrap();
    std::fs::set_permissions(&low, std::fs::metadata(&cli).unwrap().permissions()).unwrap();
    let mut core = core_for(&ctx, &out, &low);
    core.app_mut().queue(Action::Build);
    run_until(&mut core, &ctx, |p| p["build"]["node"] == "Volcano");
    core.app_mut().queue(Action::CancelBuild);
    let p = run_until(&mut core, &ctx, |p| p["state"] == "finished");
    assert_eq!(p["can_resume"], true);
    let mut st = core.extensions().remove::<BuildState>().unwrap();
    st.request_resume();
    core.extensions().insert(st);
    let p = run_until(&mut core, &ctx, |p| {
        p["builds_started"] == 2 && p["state"] == "finished"
    });
    assert_eq!(p["build"]["memory_refused"], true);
    assert_eq!(p["can_resume"], true);
}

/// The sizes of a refused build become the settings with one click.
#[test]
fn a_refused_build_offers_sizes_that_fit() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let cli = write_fake_cli(dir.path(), 1);
    let low = dir.path().join("low");
    let body = format!(
        "#!/bin/sh\nFAKE_LOW_MEMORY=1 exec \"{}\" \"$@\"\n",
        cli.display()
    );
    std::fs::write(&low, body).unwrap();
    std::fs::set_permissions(&low, std::fs::metadata(&cli).unwrap().permissions()).unwrap();
    let mut core = core_for(&ctx, &out, &low);
    core.app_mut().queue(Action::Build);
    let p = run_until(&mut core, &ctx, |p| p["state"] == "finished");
    assert_eq!(p["build"]["outcome"], "failed");
    assert_eq!(p["build"]["memory_refused"], true);
    assert_eq!(p["can_resume"], false);
    frame(&mut core, &ctx);
    let mut st = core.extensions().remove::<BuildState>().unwrap();
    st.use_smaller(core.app_mut(), SmallerSize::Context(512));
    assert_eq!(st.editor.profile.context_res, 512);
    st.use_smaller(core.app_mut(), SmallerSize::Image(512));
    core.extensions().insert(st);
    frame(&mut core, &ctx);
    let st = core.extensions().get_or_default::<BuildState>();
    assert_eq!(st.editor.profile.res, 512);
    assert_eq!(st.editor.profile.context_res, 512);
}

#[test]
fn plan_fills_the_estimate() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let mut core = core_for(&ctx, &out, &write_fake_cli(dir.path(), 1));
    core.app_mut().queue(Action::BuildPlan);
    let p = run_until(&mut core, &ctx, |p| p["plan"]["state"] == "ready");
    assert_eq!(p["plan"]["tiles"], 4);
    assert_eq!(p["plan"]["backends"], 1);
    let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
    assert!(args.starts_with("plan "), "{args}");
    assert!(args.contains("--json"));
}

#[test]
fn a_build_without_the_command_is_refused_with_a_message() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut core = core_for(&ctx, &dir.path().join("out"), &dir.path().join("missing"));
    core.app_mut().queue(Action::Build);
    frame(&mut core, &ctx);
    frame(&mut core, &ctx);
    let p = probe(&mut core);
    assert_eq!(p["state"], "idle");
    assert!(
        p["message"]
            .as_str()
            .unwrap_or("")
            .contains("terrane command"),
        "{p:#}"
    );
}

#[test]
fn a_cancelled_build_resumes_with_its_journal_and_a_new_build_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let mut core = core_for(&ctx, &out, &write_fake_cli(dir.path(), 300));
    assert_eq!(
        probe(&mut core)["can_resume"],
        false,
        "nothing to resume yet"
    );
    core.app_mut().queue(Action::Build);
    run_until(&mut core, &ctx, |p| p["build"]["phase"] == "sweep");
    assert_eq!(probe(&mut core)["can_resume"], false, "not while it runs");
    core.app_mut().queue(Action::CancelBuild);
    let cancelled = run_until(&mut core, &ctx, |p| p["state"] == "finished");
    assert_eq!(cancelled["can_resume"], true);
    core.extensions()
        .get_or_default::<BuildState>()
        .request_resume();
    run_until(&mut core, &ctx, |p| p["build"]["phase"] == "sweep");
    core.app_mut().queue(Action::CancelBuild);
    run_until(&mut core, &ctx, |p| p["state"] == "finished");
    let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
    let builds: Vec<&str> = args.lines().filter(|l| l.starts_with("build ")).collect();
    assert_eq!(builds.len(), 2, "{args}");
    assert!(!builds[0].contains("--resume"), "{}", builds[0]);
    assert!(builds[1].contains("--resume"), "{}", builds[1]);
}

#[test]
fn a_resume_into_another_output_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let mut core = core_for(&ctx, &out, &write_fake_cli(dir.path(), 300));
    core.app_mut().queue(Action::Build);
    run_until(&mut core, &ctx, |p| p["build"]["phase"] == "sweep");
    core.app_mut().queue(Action::CancelBuild);
    run_until(&mut core, &ctx, |p| p["state"] == "finished");
    let st = core.extensions().get_or_default::<BuildState>();
    st.editor.profile.out_dir = dir.path().join("elsewhere").display().to_string();
    st.request_resume();
    frame(&mut core, &ctx);
    let p = probe(&mut core);
    assert_eq!(p["can_resume"], false);
    assert_eq!(p["state"], "finished", "no new child: {p:#}");
    assert!(
        p["message"].as_str().unwrap_or("").contains("resume"),
        "{p:#}"
    );
}

#[test]
fn a_built_in_profile_picked_in_the_tab_shows_in_the_toolbar() {
    use terrane_panel_sidebar::toolbar::{BuildProfileChoice, PROFILES};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut core = core_for(&ctx, &dir.path().join("out"), &dir.path().join("missing"));
    let final_8k = PROFILES.iter().position(|n| *n == "Final 8K").unwrap();
    // a document without saved profiles: the pop-up lists the built-in ones
    let app = AppState::new(Arc::new(Registry::new()));
    let mut st = core.extensions().remove::<BuildState>().unwrap();
    st.pick_profile(&app, core.extensions(), final_8k);
    core.extensions().insert(st);
    frame(&mut core, &ctx);
    assert_eq!(
        probe(&mut core)["profile"],
        "Final 8K",
        "the next frame keeps it"
    );
    assert_eq!(
        core.extensions().get_or_default::<BuildProfileChoice>().0,
        final_8k
    );
}

#[test]
fn a_saved_profile_missing_from_the_next_document_falls_back_to_the_toolbars() {
    use terrane_core::build::profile::BuildProfile;
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut core = core_for(&ctx, &dir.path().join("out"), &dir.path().join("missing"));
    let mut mine = BuildProfile::built_in().swap_remove(0);
    mine.name = "Mine".into();
    mine.tile = 256;
    core.app_mut().doc.project.settings.insert(
        "build_profiles".into(),
        serde_json::json!([serde_json::to_value(&mine).unwrap()]),
    );
    frame(&mut core, &ctx);
    let saved_index = BuildProfile::built_in().len();
    let mut st = core.extensions().remove::<BuildState>().unwrap();
    st.select_profile(core.app(), saved_index);
    core.extensions().insert(st);
    frame(&mut core, &ctx);
    assert_eq!(probe(&mut core)["profile"], "Mine");
    // another document without saved profiles
    let project = Project::load(&fixture()).unwrap().project;
    core.app_mut().doc = Document::from_project(project, None);
    frame(&mut core, &ctx);
    let p = probe(&mut core);
    assert_eq!(
        p["profile"], "Draft 1K",
        "the toolbar's profile, not another one: {p:#}"
    );
    assert_ne!(
        core.extensions()
            .get_or_default::<BuildState>()
            .editor
            .selected,
        saved_index
    );
}

#[test]
fn a_fresh_profile_names_its_outputs_and_its_auto_memory_budget() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut core = core_for(&ctx, &dir.path().join("out"), &dir.path().join("missing"));
    let p = probe(&mut core);
    assert_eq!(
        p["outputs"],
        serde_json::json!(["n01"]),
        "the Output node titled \"Output\" is named after its files: {p:#}"
    );
    assert_eq!(p["outputs_share_a_name"], false);
    assert_eq!(
        p["mem_budget_auto"], true,
        "a built-in profile leaves it at Auto"
    );
    let budget = p["mem_budget_bytes"].as_u64().unwrap();
    assert!(
        budget >= terrane_core::build::profile::MIN_MEM_BUDGET,
        "Auto shows the budget a build gets, not 0: {budget}"
    );
    let text = p["mem_budget_text"].as_str().unwrap();
    assert!(
        text.starts_with("Auto (") && text.ends_with(" GiB)") && !text.contains("(0.0 "),
        "{text}"
    );
}

#[test]
fn two_unnamed_outputs_get_distinct_toggles_named_after_their_files() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut core = core_for(&ctx, &dir.path().join("out"), &dir.path().join("missing"));
    for _ in 0..2 {
        // as the node library adds one: no Name, no label
        let node = serde_json::from_value(serde_json::json!({"type_id": "basic.output"})).unwrap();
        core.app_mut().doc.project.graph.add_node(node);
    }
    frame(&mut core, &ctx);
    let p = probe(&mut core);
    assert_eq!(
        p["outputs"],
        serde_json::json!(["n01", "terrain", "terrain (2)"]),
        "unnamed outputs read the build's default file name, numbered when shared: {p:#}"
    );
    assert_eq!(
        p["outputs_share_a_name"], true,
        "the tab says why they are numbered"
    );
    let outputs = BuildState::output_nodes(core.app());
    assert!(outputs[1].shares_file_name && outputs[2].shares_file_name);
    assert!(!outputs[0].shares_file_name);
}

/// Give the document of `core` the image size `w` x `h`, as a panel does.
fn set_image_size(core: &mut AppCore, w: u32, h: u32) {
    use terrane_app_core::image_size::{ImageSize, set};
    let tx = set(&core.app().doc.project, ImageSize::new(w, h), false).unwrap();
    core.app_mut().commit(tx).unwrap();
}

#[test]
fn the_build_has_the_image_size_of_the_document_and_undo_gives_the_old_one_back() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut core = core_for(&ctx, &dir.path().join("out"), &dir.path().join("missing"));
    let old = probe(&mut core);
    assert_eq!(
        old["res"], 1024,
        "a document without a size has the one of the profile"
    );
    let settings = core.app().doc.project.settings.clone();
    assert!(
        !settings.contains_key("image_width"),
        "opening writes nothing"
    );

    set_image_size(&mut core, 800, 600);
    frame(&mut core, &ctx);
    let p = probe(&mut core);
    assert_eq!(
        (p["res"].as_u64(), &p["profile"]),
        (Some(800), &old["profile"])
    );
    assert_eq!(p["image_size"], serde_json::json!([800, 600]));

    core.app_mut().queue(Action::Undo);
    frame(&mut core, &ctx);
    frame(&mut core, &ctx);
    let p = probe(&mut core);
    assert_eq!(
        (&p["res"], &p["image_size"]),
        (&old["res"], &old["image_size"])
    );
    assert_eq!(core.app().doc.project.settings, settings);
}

#[test]
fn a_profile_picked_in_the_toolbar_sets_the_width_and_keeps_the_shape() {
    use terrane_panel_sidebar::toolbar::{BuildProfileChoice, PROFILES};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut core = core_for(&ctx, &dir.path().join("out"), &dir.path().join("missing"));
    let preview_4k = PROFILES.iter().position(|n| *n == "Preview 4K").unwrap();
    let pick = |core: &mut AppCore, i: usize| {
        *core.extensions().get_or_default::<BuildProfileChoice>() = BuildProfileChoice(i);
        frame(core, &ctx);
        probe(core)
    };
    // without an image size in the document the document does not change
    let revision = core.app().doc.revision();
    assert_eq!(pick(&mut core, preview_4k)["res"], 4096);
    assert_eq!(core.app().doc.revision(), revision);
    assert_eq!(pick(&mut core, 0)["res"], 1024);

    set_image_size(&mut core, 800, 1600);
    frame(&mut core, &ctx);
    let world = core.app().doc.project.world.clone();
    let p = pick(&mut core, preview_4k);
    assert_eq!(p["image_size"], serde_json::json!([4096, 8192]));
    assert_eq!(core.app().doc.project.world, world);
    core.app_mut().queue(Action::Undo);
    frame(&mut core, &ctx);
    frame(&mut core, &ctx);
    assert_eq!(
        probe(&mut core)["image_size"],
        serde_json::json!([800, 1600])
    );
}

#[test]
fn a_picked_profile_never_gives_an_image_outside_the_limits() {
    use terrane_panel_sidebar::toolbar::{BuildProfileChoice, PROFILES};
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut core = core_for(&ctx, &dir.path().join("out"), &dir.path().join("missing"));
    for (size, profile, expected) in [
        ([8000, 16_000], "World 256K", [131_072, 262_144]),
        ([16_000, 100], "Draft 1K", [2401, 16]),
    ] {
        set_image_size(&mut core, size[0], size[1]);
        frame(&mut core, &ctx);
        let world = core.app().doc.project.world.clone();
        // the choice must be a new one
        for name in ["Preview 4K", profile] {
            let i = PROFILES.iter().position(|n| *n == name).unwrap();
            *core.extensions().get_or_default::<BuildProfileChoice>() = BuildProfileChoice(i);
            frame(&mut core, &ctx);
        }
        assert_eq!(
            probe(&mut core)["image_size"],
            serde_json::json!(expected),
            "{size:?} {profile}"
        );
        assert_eq!(core.app().doc.project.world, world, "the shape stays");
    }
}

#[test]
fn a_new_size_that_undo_takes_back_leaves_the_profile_unedited() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut core = core_for(&ctx, &dir.path().join("out"), &dir.path().join("missing"));
    // the output folder of the test is a change too
    let state = core.extensions().get_or_default::<BuildState>();
    state.editor.mark_saved();
    frame(&mut core, &ctx);
    assert_eq!(probe(&mut core)["edited"], false);
    set_image_size(&mut core, 800, 600);
    frame(&mut core, &ctx);
    assert_eq!(probe(&mut core)["edited"], true);
    core.app_mut().queue(Action::Undo);
    frame(&mut core, &ctx);
    frame(&mut core, &ctx);
    assert_eq!(probe(&mut core)["edited"], false);
}

#[test]
fn only_a_build_that_ran_and_gave_no_result_makes_a_debug_report() {
    let report = |script: &str, mode: u32| {
        let dir = tempfile::tempdir().unwrap();
        let cli = dir.path().join("terrane");
        std::fs::write(&cli, script).unwrap();
        std::fs::set_permissions(&cli, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
        let ctx = Context::default();
        let mut core = core_for(&ctx, &dir.path().join("out"), &cli);
        core.app_mut().set_debug(true);
        core.app_mut().queue(Action::Build);
        run_until(&mut core, &ctx, |p| p["state"] == "finished");
        let debug = core.app_mut().debug.as_mut().unwrap();
        debug.take_build_report()
    };
    let killed = report(
        "#!/bin/sh\necho 'terrane: last words' >&2\nkill -KILL $$\n",
        0o755,
    );
    let killed = killed.expect("a report");
    assert!(
        killed.contains("SIGKILL") && killed.contains("last words"),
        "{killed}"
    );
    assert_eq!(
        report("#!/bin/sh\nexit 1\n", 0o755),
        None,
        "it says what is wrong"
    );
    assert_eq!(report("no program", 0o644), None, "it did not start");
}
