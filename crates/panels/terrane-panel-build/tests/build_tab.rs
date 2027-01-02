//! The build panel in an app core: Build and Cancel build from the Build menu start and stop a
//! child (a fake `terrane` command written by the test), the app has no preview while the child
//! runs, and the probe reports the files, the manifest and the memory peaks.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Context, RawInput, Rect, Ui, UiBuilder, pos2, vec2};
use serde_json::Value;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_build::progress::SmallerSize;
use terrane_panel_build::report::{COPY, EARLIER, FOLDER, GRAPH_LABEL, LABEL, SAVE};
use terrane_panel_build::{BuildPanel, BuildState, tab_ui};
use terrane_ui_kit::hit::HitRegistry;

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
echo '{"event":"nodes","nodes":[[1,"done",100],[2,"running",40]]}'
i=0
while [ $i -lt "${FAKE_STEPS:-5}" ]; do sleep 0.1; i=$((i+1)); done
if [ -e "$here/stop-once" ]; then
  rm "$here/stop-once"
  echo '{"event":"done","outcome":"stopped","message":"little memory","files":[],"notices":[]}'
  echo '{"event":"error","message":"the build stopped","exit_code":1}'
  exit 1
fi
if [ -e "$here/die-once" ]; then
  rm "$here/die-once"
  kill -9 $$
fi
if [ -e "$here/ask-once" ]; then
  rm "$here/ask-once"
  kill -INT $$
fi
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

/// The room for the tab in the narrowest inspector (260 points).
const NARROW: f32 = 236.0;

/// Draws the Build tab in the place of the inspector.
struct TabPanel;

impl Panel for TabPanel {
    fn id(&self) -> PanelId {
        PanelId("inspector")
    }
    fn title(&self) -> &str {
        "Inspector"
    }
    fn slot(&self) -> Slot {
        Slot::Inspector
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let mut room = ui.available_rect_before_wrap();
        room.set_width(NARROW);
        ui.scope_builder(UiBuilder::new().max_rect(room), |ui| tab_ui(ui, cx));
    }
}

/// An app core with the build panel, the basic pack and the N01 document after its first frame
/// on `ctx`; builds go to `out` and use the command `cli`.
fn core_for(ctx: &Context, out: &Path, cli: &Path) -> AppCore {
    let mut reg = Registry::new();
    terrane_pack_basic::register(&mut reg);
    let project = Project::load(&fixture()).unwrap().project;
    let doc = Document::from_project(project, Some(fixture()));
    core_with(reg, doc, ctx, out, cli)
}

/// [`core_for`] with other nodes and another document.
fn core_with(reg: Registry, doc: Document, ctx: &Context, out: &Path, cli: &Path) -> AppCore {
    let mut app = AppState::new(Arc::new(reg));
    app.doc = doc;
    let panels: Vec<Box<dyn Panel>> = vec![Box::new(BuildPanel), Box::new(TabPanel)];
    let mut core = AppCore::new(panels, HostInfo::default()).with_state(app);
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
        "other work of the app has one thread"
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
    // the squares of its nodes: the lines come one after the other
    let end = Instant::now() + Duration::from_secs(20);
    let squares = loop {
        frame(&mut core, &ctx);
        let b = &mut core.app_mut().bridge;
        if let Some(s) = b.node_squares(Instant::now(), false) {
            break s;
        }
        assert!(Instant::now() < end, "no squares");
        std::thread::sleep(Duration::from_millis(5));
    };
    let parts: Vec<u8> = squares.iter().map(|s| s.2).collect();
    assert_eq!(parts, [100, 40]);
    assert_eq!(core.app().ui.inspector_tab, "build");
    assert!(core.app().ui.inspector_visible);
    core.app_mut().queue(Action::CancelBuild);
    run_until(&mut core, &ctx, |p| p["state"] == "finished");
}

/// A cancel in the frame of the start is not lost: no child starts.
#[test]
fn a_cancel_right_after_the_start_ends_the_build() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let ctx = Context::default();
    let mut core = core_for(&ctx, &out, &write_fake_cli(dir.path(), 300));
    core.app_mut().queue(Action::Build);
    core.app_mut().queue(Action::CancelBuild);
    for _ in 0..5 {
        frame(&mut core, &ctx);
        std::thread::sleep(Duration::from_millis(20));
    }
    let p = probe(&mut core);
    assert_eq!(
        (&p["state"], &p["builds_started"]),
        (&"idle".into(), &0.into())
    );
    assert_eq!(p["app_build_mode"], false);
    assert!(!dir.path().join("args.txt").exists());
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

/// After a stop, and after an end by the system, both resumes are there. Force resume leaves out
/// the check before the start.
#[test]
fn a_stopped_or_killed_build_can_be_resumed_also_by_force() {
    for (how, outcome) in [("stop-once", "stopped"), ("die-once", "failed")] {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let ctx = Context::default();
        let mut core = core_for(&ctx, &out, &write_fake_cli(dir.path(), 1));
        std::fs::write(dir.path().join(how), "").unwrap();
        core.app_mut().queue(Action::Build);
        let p = run_until(&mut core, &ctx, |p| p["state"] == "finished");
        assert_eq!(p["build"]["outcome"], outcome, "{p:#}");
        assert_eq!(p["can_resume"], true, "{how}");
        core.extensions()
            .get_or_default::<BuildState>()
            .request_force_resume();
        let p = run_until(&mut core, &ctx, |p| p["build"]["outcome"] == "complete");
        assert_eq!(p["can_resume"], false);
        let args = std::fs::read_to_string(dir.path().join("args.txt")).unwrap();
        let builds: Vec<&str> = args.lines().filter(|l| l.starts_with("build ")).collect();
        assert_eq!(builds.len(), 2, "{args}");
        assert!(!builds[0].contains("--force"), "{}", builds[0]);
        assert!(builds[1].contains("--resume --force"), "{}", builds[1]);
    }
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

/// Every build has a report, also with debug mode off: folded in when all is well, open after a
/// stop.
#[test]
fn each_build_writes_a_report_and_the_tab_shows_it() {
    for (how, result) in [
        (None, "Complete"),
        (Some("die-once"), "Stopped from outside"),
        (Some("ask-once"), "Stopped from outside"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut core = core_for(
            &ctx,
            &dir.path().join("out"),
            &write_fake_cli(dir.path(), 25),
        );
        core.app_mut().log_dir = Some(dir.path().join("logs"));
        assert!(core.app().debug.is_none());
        if let Some(how) = how {
            std::fs::write(dir.path().join(how), "").unwrap();
        }
        core.app_mut().queue(Action::Build);
        run_until(&mut core, &ctx, |p| {
            p["build"]["report"]["result"] == "Running" && p["build"]["report"]["samples"] != 0
        });
        let shown = |label: &str| !HitRegistry::frame(&ctx).all_by_label(label).is_empty();
        frame(&mut core, &ctx);
        assert!(shown(LABEL) && !shown(COPY), "quiet while it runs");
        let p = run_until(&mut core, &ctx, |p| p["state"] == "finished");
        assert_eq!(p["build"]["report"]["result"], result, "{p:#}");
        let st = core.extensions().get_or_default::<BuildState>();
        let outcome = format!("{:?}", st.build.as_ref().unwrap().progress.outcome);
        let want = match how {
            None => "Complete",
            Some("die-once") => "program stopped it (SIGKILL, 9)",
            Some(_) => "program asked the build to stop",
        };
        assert!(outcome.contains(want), "{outcome}");
        // the tab says it: no message on top of the report
        assert_eq!(core.toasts().items().is_empty(), how.is_some());
        frame(&mut core, &ctx);
        frame(&mut core, &ctx);
        for label in [COPY, SAVE, FOLDER, GRAPH_LABEL, EARLIER] {
            assert_eq!(shown(label), how.is_some(), "{label}");
        }
        let hits = HitRegistry::frame(&ctx);
        for label in [LABEL, COPY, SAVE, FOLDER, GRAPH_LABEL, EARLIER] {
            for h in hits.all_by_label(label) {
                assert!(h.rect.width() > 40.0 && h.rect.width() <= NARROW, "{h:?}");
            }
        }
        let all = std::fs::read_dir(dir.path().join("builds")).unwrap();
        let mut all: Vec<PathBuf> = all.flatten().map(|e| e.path()).collect();
        all.sort();
        assert_eq!(all.len(), 2, "the facts and the report: {all:?}");
        let text = std::fs::read_to_string(&all[1]).unwrap();
        for want in [
            "Terrane build report",
            "1024 x 1024 px",
            "(node 2, ",
            "Tiles:",
        ] {
            assert!(text.contains(want), "{want} in\n{text}");
        }
        assert_eq!(text.contains("SIGKILL, 9"), how == Some("die-once"));
        assert_eq!(text.contains("Likely cause:"), how.is_some(), "{text}");
        // no name of the document, no folder
        for no in ["N01", "n01", &*dir.path().to_string_lossy()] {
            assert!(!text.contains(no), "{no} in\n{text}");
        }
    }
}

/// The room in the memory that the app makes before a build (`terrane_panel_build::room`).
mod room {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use terrane_core::ctx::EvalCtx;
    use terrane_core::data::PortKind;
    use terrane_core::error::NodeError;
    use terrane_core::eval::budget::default_limit;
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::graph::{Edge, NodeDoc, PortRef};
    use terrane_core::node::Node;
    use terrane_core::perf_check::CHECKS;
    use terrane_core::spec::{Locality, NodeSpec, OutputSpec};
    use terrane_panel_build::launch::child_budget;

    /// While it is set, the node does not stop, also when it is cancelled.
    static HOLD: AtomicBool = AtomicBool::new(false);
    /// Copies of the node that run now, and all runs.
    static RUNNING: AtomicUsize = AtomicUsize::new(0);
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    /// Held by each test of the node.
    static SERIAL: Mutex<()> = Mutex::new(());
    /// The memory of the app that the false reader gives.
    const APP_BYTES: u64 = (3 << 30) + 12345;

    static OUTPUTS: [OutputSpec; 1] = [OutputSpec::new("height", "Height", PortKind::Height)];
    static SPEC: NodeSpec = NodeSpec {
        outputs: &OUTPUTS,
        locality: Locality::Halo,
        ..NodeSpec::new("test.slow", "Slow", "landform")
    };

    struct Slow;

    impl Node for Slow {
        fn spec(&self) -> &'static NodeSpec {
            &SPEC
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            RUNS.fetch_add(1, Ordering::SeqCst);
            RUNNING.fetch_add(1, Ordering::SeqCst);
            while HOLD.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            RUNNING.fetch_sub(1, Ordering::SeqCst);
            ctx.cancelled()?;
            ctx.set(
                "height",
                Field::filled(FieldKind::Height, ctx.region(), 1.0),
            );
            Ok(())
        }
    }

    /// What the false reader saw at each read: the copies of the node that ran.
    type Reads = Arc<Mutex<Vec<usize>>>;

    fn read_with(core: &mut AppCore, seen: impl Fn() -> usize + Send + Sync + 'static) -> Reads {
        let reads = Reads::default();
        let list = reads.clone();
        let st = core.extensions().get_or_default::<BuildState>();
        st.set_memory_reader(Arc::new(move || {
            list.lock().unwrap().push(seen());
            APP_BYTES
        }));
        reads
    }

    /// An app whose preview runs the slow node now and holds it.
    fn slow_core(ctx: &Context, out: &Path, cli: &Path) -> (AppCore, Reads) {
        HOLD.store(true, Ordering::SeqCst);
        let mut reg = Registry::new();
        terrane_pack_basic::register(&mut reg);
        reg.add(Slow);
        let mut project = Project::new("slow");
        let g = &mut project.graph;
        let slow = g.add_node(NodeDoc::new("test.slow"));
        let output = g.add_node(NodeDoc::new("basic.output"));
        g.connect(Edge {
            from: PortRef::new(slow, "height"),
            to: PortRef::new(output, "height"),
            slot: 0,
        })
        .unwrap();
        let mut core = core_with(reg, Document::from_project(project, None), ctx, out, cli);
        let reads = read_with(&mut core, || RUNNING.load(Ordering::SeqCst));
        core.app_mut().schedule_preview(false);
        run_until(&mut core, ctx, |_| RUNNING.load(Ordering::SeqCst) == 1);
        (core, reads)
    }

    fn build_lines(dir: &Path) -> Vec<String> {
        let text = std::fs::read_to_string(dir.join("args.txt")).unwrap_or_default();
        let lines = text.lines().filter(|l| l.starts_with("build "));
        lines.map(Into::into).collect()
    }

    /// After a build the stopped preview comes by itself.
    fn preview_comes(core: &mut AppCore, ctx: &Context, runs: usize) {
        HOLD.store(false, Ordering::SeqCst);
        let start = Instant::now();
        while core.app().bridge.latest().is_none() || !core.app().bridge.is_idle() {
            frame(core, ctx);
            assert!(start.elapsed() < Duration::from_secs(30), "no preview");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(RUNS.load(Ordering::SeqCst) > runs);
        assert!(!core.app().bridge.build_running());
        assert_eq!(core.app().bridge.budget().cap(), u64::MAX);
    }

    #[test]
    fn a_build_waits_for_the_preview_and_gets_the_memory_read_after_it() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let cli = write_fake_cli(dir.path(), 5);
        let (mut core, reads) = slow_core(&ctx, &dir.path().join("out"), &cli);
        core.app_mut().queue(Action::Build);
        let p = run_until(&mut core, &ctx, |p| p["state"] == "starting");
        assert_eq!(p["app_build_mode"], true);
        assert_eq!(core.app().ui.inspector_tab, "build");
        // the node does not stop: no frame waits for it, and nothing starts
        for _ in 0..10 {
            let t = Instant::now();
            frame(&mut core, &ctx);
            assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(probe(&mut core)["state"], "starting");
        assert!(reads.lock().unwrap().is_empty() && build_lines(dir.path()).is_empty());
        HOLD.store(false, Ordering::SeqCst);
        run_until(&mut core, &ctx, |p| p["build"]["phase"] == "sweep");
        assert_eq!(*reads.lock().unwrap(), [0], "one read, after the preview");
        let budget = child_budget(default_limit(), APP_BYTES, None);
        let line = build_lines(dir.path()).remove(0);
        assert!(line.contains(&format!("--mem-budget {budget} ")), "{line}");
        // no preview while the build runs, also after an edit
        let runs = RUNS.load(Ordering::SeqCst);
        core.app_mut().schedule_preview(true);
        frame(&mut core, &ctx);
        frame(&mut core, &ctx);
        assert!(core.app().bridge.is_idle() && core.app().is_calculating());
        assert_eq!(RUNS.load(Ordering::SeqCst), runs);
        let p = run_until(&mut core, &ctx, |p| p["state"] == "finished");
        assert_eq!(p["build"]["outcome"], "complete");
        preview_comes(&mut core, &ctx, runs);
    }

    #[test]
    fn cancel_while_the_app_makes_room_starts_no_child() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let cli = write_fake_cli(dir.path(), 5);
        let (mut core, reads) = slow_core(&ctx, &dir.path().join("out"), &cli);
        core.app_mut().queue(Action::Build);
        run_until(&mut core, &ctx, |p| p["state"] == "starting");
        core.app_mut().queue(Action::CancelBuild);
        let p = run_until(&mut core, &ctx, |p| p["state"] != "starting");
        assert_eq!(p["state"], "idle");
        let runs = RUNS.load(Ordering::SeqCst);
        preview_comes(&mut core, &ctx, runs);
        assert!(reads.lock().unwrap().is_empty());
        assert!(build_lines(dir.path()).is_empty());
    }

    #[test]
    fn after_a_refused_or_failed_start_the_preview_comes_back() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for start in ["refused", "failed"] {
            let dir = tempfile::tempdir().unwrap();
            let ctx = Context::default();
            let cli = write_fake_cli(dir.path(), 1);
            let low = dir.path().join("low");
            let body = format!(
                "#!/bin/sh\nFAKE_LOW_MEMORY=1 exec \"{}\" \"$@\"\n",
                cli.display()
            );
            std::fs::write(&low, body).unwrap();
            if start == "refused" {
                let mode = std::fs::metadata(&cli).unwrap().permissions();
                std::fs::set_permissions(&low, mode).unwrap();
            }
            let (mut core, _) = slow_core(&ctx, &dir.path().join("out"), &low);
            core.app_mut().queue(Action::Build);
            run_until(&mut core, &ctx, |p| p["state"] == "starting");
            let runs = RUNS.load(Ordering::SeqCst);
            HOLD.store(false, Ordering::SeqCst);
            let p = run_until(&mut core, &ctx, |p| p["state"] == "finished");
            assert_eq!(p["build"]["outcome"], "failed", "{start}");
            assert_eq!(p["build"]["memory_refused"], start == "refused");
            preview_comes(&mut core, &ctx, runs);
        }
    }

    #[test]
    fn a_performance_check_ends_before_the_memory_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let mut project = Project::new("check");
        project.graph.add_node(NodeDoc::new("basic.output"));
        let doc = Document::from_project(project, None);
        let cli = write_fake_cli(dir.path(), 1);
        let mut core = core_with(reg, doc, &ctx, &dir.path().join("out"), &cli);
        core.app_mut().set_debug(true);
        let app = core.app();
        let debug = app.debug.as_ref().unwrap();
        let board = debug.check.clone();
        assert!(debug.start_check(vec![&CHECKS[1]], app, &GpuHandles::none()));
        let seen = board.clone();
        let reads = read_with(&mut core, move || usize::from(seen.is_running()));
        let start = Instant::now();
        while board.now().is_none() {
            assert!(board.is_running() && start.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(1));
        }
        core.app_mut().queue(Action::Build);
        run_until(&mut core, &ctx, |p| p["state"] == "finished");
        assert_eq!(*reads.lock().unwrap(), [0]);
    }
}
