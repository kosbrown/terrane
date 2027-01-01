//! Tests of the card previews: the setting, the card geometry, and the job end to end with the
//! trial pack (pictures arrive without the UI thread evaluating, and change after an edit).

use std::sync::Arc;
use std::time::{Duration, Instant};

use terrane_app_core::edits::Transaction;
use terrane_core::graph::{Edge, NodeDoc};
use terrane_core::params::ParamValue;

use super::*;
use crate::model;
use crate::test_nodes;

/// Longest a test waits for a job, seconds (a debug build evaluates 256 px trial nodes in well
/// under a second each).
const JOB_TIMEOUT_S: u64 = 60;

fn project_with(types: &[&str]) -> (Project, Vec<NodeId>) {
    let mut p = Project::new("Card previews");
    let ids = types
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut n = NodeDoc::new(t);
            n.pos = [i as f32 * 240.0, 0.0];
            p.graph.add_node(n)
        })
        .collect();
    (p, ids)
}

#[test]
fn modes_load_from_the_setting_and_skip_damaged_entries() {
    let (mut p, ids) = project_with(&["t.source", "t.chain"]);
    p.settings.insert(
        SETTING.into(),
        json!({ ids[0].0.to_string(): "hillshade", ids[1].0.to_string(): "sepia", "999": "grey" }),
    );
    let modes = PreviewModes::load(&p);
    assert_eq!(modes.get(ids[0]), Some(PreviewMode::Hillshade));
    assert_eq!(modes.get(ids[1]), None, "an unknown mode is left out");
    assert_eq!(modes.len(), 1, "a node that does not exist is left out");
}

#[test]
fn storing_no_previews_removes_the_setting() {
    let (_, ids) = project_with(&["t.source"]);
    let on = PreviewModes::default().with(&ids, Some(PreviewMode::Grey));
    let Edit::SetSetting { key, value } = on.store() else {
        panic!("a setting edit");
    };
    assert_eq!(key, SETTING);
    assert_eq!(value, Some(json!({ ids[0].0.to_string(): "grey" })));
    let off = on.with(&ids, None);
    assert!(matches!(off.store(), Edit::SetSetting { value: None, .. }));
}

#[test]
fn a_card_with_a_preview_has_the_picture_under_its_header() {
    let reg = test_nodes::registry();
    let (p, ids) = project_with(&["t.chain"]);
    let n = &p.graph.nodes[&ids[0]];
    let none = PreviewModes::default();
    let plain = model::Geometry::new(&p.graph, &reg, &none).card_rect(ids[0], n);
    let modes = none.with(&ids, Some(PreviewMode::Grey));
    let geo = model::Geometry::new(&p.graph, &reg, &modes);
    let tall = geo.card_rect(ids[0], n);
    assert_eq!(tall[3] - plain[3], model::PREVIEW_H);
    let layout = geo.layout_of(ids[0]).expect("layout");
    let picture = layout.preview_rect(n.pos).expect("a picture");
    assert_eq!(picture[1], tall[1] + model::HEADER_H, "under the header");
    let first_port = layout.row_pos(n.pos, model::Side::Out, 0)[1] - model::ROW_H * 0.5;
    assert!(picture[3] <= first_port, "above the port rows");
    assert!(
        picture[0] > tall[0] && picture[2] < tall[2],
        "inside the card"
    );
}

#[test]
fn the_thumbnail_fills_the_picture_cut_at_top_and_bottom_and_never_grows_much() {
    let frame = Rect::from_min_size(pos2(0.0, 0.0), vec2(156.0, 92.0));
    // a square 128 px thumbnail at 100 %: the width fills (1.22x), top and bottom are cut
    let (rect, uv) = cover(frame, [128, 128], 1.0);
    assert_eq!(rect, frame);
    assert!((uv.width() - 1.0).abs() < 1e-6);
    assert!((uv.height() - 92.0 / 156.0).abs() < 1e-4, "{uv:?}");
    assert!((uv.center().y - 0.5).abs() < 1e-6, "cut evenly");
    // a small thumbnail is not scaled up by more than 1.25: it sits in the middle
    let (rect, uv) = cover(frame, [32, 32], 1.0);
    assert_eq!(rect.size(), vec2(40.0, 40.0));
    assert_eq!(rect.center(), frame.center());
    assert_eq!(uv, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
    // at 50 % zoom the frame is half as large and the same thumbnail fills it
    let half = Rect::from_min_size(pos2(0.0, 0.0), vec2(78.0, 46.0));
    assert_eq!(cover(half, [128, 128], 0.5).0, half);
}

#[test]
fn a_height_output_starts_in_hillshade_and_a_mask_in_grey() {
    let reg = test_nodes::registry();
    let (p, ids) = project_with(&["t.source", "t.mask"]);
    assert_eq!(default_mode(&p.graph, &reg, ids[0]), PreviewMode::Hillshade);
    assert_eq!(default_mode(&p.graph, &reg, ids[1]), PreviewMode::Grey);
}

/// An app with trial noise -> trial blur, both previewed.
fn trial_app() -> (AppState, Vec<NodeId>) {
    let mut reg = Registry::new();
    terrane_pack_trial::register(&mut reg);
    let mut app = AppState::new(Arc::new(reg));
    let (mut p, ids) = project_with(&["trial.noise", "trial.blur"]);
    p.graph
        .connect(Edge {
            from: PortRef::new(ids[0], "height"),
            to: PortRef::new(ids[1], "height"),
            slot: 0,
        })
        .expect("wire");
    app.doc = terrane_app_core::state::document::Document::from_project(p, None);
    let modes = PreviewModes::default()
        .with(&ids[..1], Some(PreviewMode::Hillshade))
        .with(&ids[1..], Some(PreviewMode::SlopeElevation));
    app.commit(Transaction::new("Card preview").with(modes.store()))
        .expect("store the modes");
    (app, ids)
}

/// Run `update` like frames do until every previewed node shows a picture newer than `before`
/// (by key), or panic after [`JOB_TIMEOUT_S`]. Returns the longest `update` call.
fn run_until_ready(
    previews: &mut CardPreviews,
    ctx: &Context,
    app: &mut AppState,
    before: &BTreeMap<NodeId, PreviewKey>,
) -> Duration {
    let end = Instant::now() + Duration::from_secs(JOB_TIMEOUT_S);
    let mut longest = Duration::ZERO;
    loop {
        let t0 = Instant::now();
        previews.update(ctx, app, false);
        longest = longest.max(t0.elapsed());
        let ready = previews.modes().iter().all(|(id, _)| {
            previews
                .shown(id)
                .is_some_and(|s| s.picture.is_ok() && before.get(&id).is_none_or(|k| *k != s.key))
        });
        if ready && !previews.busy() {
            return longest;
        }
        assert!(Instant::now() < end, "card previews did not arrive");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn keys(previews: &CardPreviews) -> BTreeMap<NodeId, PreviewKey> {
    previews
        .modes()
        .iter()
        .filter_map(|(id, _)| Some((id, previews.shown(id)?.key)))
        .collect()
}

#[test]
fn pictures_arrive_from_the_background_and_follow_an_edit() {
    let (mut app, ids) = trial_app();
    let ctx = Context::default();
    let mut previews = CardPreviews::default();
    let longest = run_until_ready(&mut previews, &ctx, &mut app, &BTreeMap::new());
    // the UI thread only reads results and uploads 128 px textures: far below a frame
    assert!(
        longest < Duration::from_millis(50),
        "update took {longest:?}"
    );
    let first = keys(&previews);
    let shown = previews.shown(ids[1]).expect("blur preview");
    let summary = &shown.picture.as_ref().expect("picture").summary;
    assert!(summary.starts_with("Slope and elevation"), "{summary}");
    let probe = previews.probe(&app);
    assert_eq!(probe["nodes"][ids[0].0.to_string()]["ready"], json!(true));

    // an edit of the blur changes its picture, not the noise's
    app.commit(Transaction::new("Radius").with(Edit::SetParam {
        node: ids[1],
        param: "radius".into(),
        value: Some(ParamValue::Float(400.0)),
    }))
    .expect("edit");
    let before: BTreeMap<NodeId, PreviewKey> = first
        .iter()
        .filter(|(id, _)| **id == ids[1])
        .map(|(i, k)| (*i, *k))
        .collect();
    run_until_ready(&mut previews, &ctx, &mut app, &before);
    let second = keys(&previews);
    assert_eq!(second[&ids[0]], first[&ids[0]], "the noise did not change");
    assert_ne!(
        second[&ids[1]], first[&ids[1]],
        "the blur has a new picture"
    );
}

#[test]
fn an_edit_cancels_the_running_job_and_removing_the_previews_clears_them() {
    let (mut app, ids) = trial_app();
    let ctx = Context::default();
    let mut previews = CardPreviews::default();
    previews.update(&ctx, &mut app, false);
    assert!(previews.busy(), "a job started for the two previews");
    // a gesture: the job is cancelled at the edit and none starts while the gesture runs
    app.commit(Transaction::new("Radius").with(Edit::SetParam {
        node: ids[1],
        param: "radius".into(),
        value: Some(ParamValue::Float(300.0)),
    }))
    .expect("edit");
    previews.update(&ctx, &mut app, true);
    assert!(
        !previews.busy(),
        "cancelled and not started during a gesture"
    );
    let off = previews.modes().with(&ids, None);
    app.commit(Transaction::new("Card preview").with(off.store()))
        .expect("remove");
    previews.update(&ctx, &mut app, false);
    assert!(previews.modes().is_empty());
    assert!(previews.shown(ids[0]).is_none() && !previews.busy());
}

#[test]
fn a_very_long_world_has_small_previews() {
    let world = |w: f64, h: f64| {
        let mut world = WorldInfo::default();
        world.rect.max.x = world.rect.min.x + w;
        world.rect.max.y = world.rect.min.y + h;
        world
    };
    let pixels = |world: &WorldInfo, res: u32| {
        let r = preview_region(world, res);
        u64::from(r.w) * u64::from(r.h)
    };
    // the image size 16 x 262,144: 256 px across would be 4 million rows
    let long = world(1000.0, 16_384_000.0);
    assert!(pixels(&long, PREVIEW_RES) <= 4 * 256 * 256);
    assert!(pixels(&long, 4096) <= 4 * 4096 * 4096);
    // a usual world keeps the resolution of the preview, so its results come from the cache
    let usual = world(16_384.0, 32_768.0);
    let r = preview_region(&usual, PREVIEW_RES);
    assert_eq!((r.w, r.h), (256, 512));

    let (mut app, ids) = trial_app();
    app.commit(Transaction::new("World").with(Edit::SetWorld(long)))
        .expect("a world inside the limits");
    let mut previews = CardPreviews::default();
    run_until_ready(
        &mut previews,
        &Context::default(),
        &mut app,
        &BTreeMap::new(),
    );
    assert!(previews.shown(ids[1]).is_some());
}

/// Run `update` until the job after the last edit or request has ended.
fn run_job(previews: &mut CardPreviews, ctx: &Context, app: &mut AppState) {
    let end = Instant::now() + Duration::from_secs(JOB_TIMEOUT_S);
    previews.update(ctx, app, false);
    while previews.busy() {
        assert!(Instant::now() < end, "the job did not end");
        std::thread::sleep(Duration::from_millis(5));
        previews.update(ctx, app, false);
    }
}

fn text_of(previews: &CardPreviews, app: &AppState, id: NodeId) -> String {
    let probe = previews.probe(app);
    probe["nodes"][id.0.to_string()]["summary"].to_string()
}

/// The blur loses its wire: the card says so in simple words, although the main preview never
/// asked for the node, and the text is gone in the first frame after the repair.
#[test]
fn a_failed_card_has_a_simple_reason_until_the_node_is_repaired() {
    let (mut app, ids) = trial_app();
    let (ctx, mut previews) = (Context::default(), CardPreviews::default());
    let blur = ids[1];
    let wire = app.doc.project.graph.edges[0].clone();
    app.commit(Transaction::new("Cut").with(Edit::Disconnect(wire.clone())))
        .expect("cut");
    run_job(&mut previews, &ctx, &mut app);
    let e = app.failure_of(blur).expect("the blur failed");
    assert_eq!(e.why, "The input Height has no wire.");
    assert_eq!(text_of(&previews, &app, blur), format!("{:?}", e.why));
    assert!(e.when.is_some_and(|w| w.contains("256 px preview")));
    assert_eq!(app.failure_of(ids[0]), None);
    app.commit(Transaction::new("Wire").with(Edit::Connect(wire)))
        .expect("wire");
    // the repair: no failure in the next frame, before any new picture
    previews.update(&ctx, &mut app, true);
    assert_eq!(app.failure_of(blur), None);
    assert_eq!(text_of(&previews, &app, blur), "null");
    run_job(&mut previews, &ctx, &mut app);
    assert!(previews.shown(blur).is_some_and(|s| s.picture.is_ok()));
}

/// "Try again" changes no node, only the request of the main preview: what failed runs again.
#[test]
fn a_new_request_runs_the_failed_cards_again() {
    let (mut app, ids) = trial_app();
    let (ctx, mut previews) = (Context::default(), CardPreviews::default());
    let wire = app.doc.project.graph.edges[0].clone();
    app.commit(Transaction::new("Cut").with(Edit::Disconnect(wire)))
        .expect("cut");
    run_job(&mut previews, &ctx, &mut app);
    let since = |p: &CardPreviews| p.failures().map(|(_, _, run)| run.since).next();
    let first = since(&previews).expect("a failure");
    previews.update(&ctx, &mut app, false);
    assert!(!previews.busy(), "nothing new: no job");
    let noise = PortRef::new(ids[0], "height");
    app.bridge.request_preview(&app.doc, Some(noise), false);
    assert!(app.bridge.wait_idle(Duration::from_secs(JOB_TIMEOUT_S)));
    run_job(&mut previews, &ctx, &mut app);
    assert!(since(&previews).expect("it fails again") > first);
    previews.update(&ctx, &mut app, false);
    assert!(!previews.busy(), "one time for each request");
}

/// A build stops the job, the pictures stay, and the job starts again when the build ends.
#[test]
fn a_build_stops_the_job_and_its_end_starts_it_again() {
    let (mut app, ids) = trial_app();
    let (ctx, mut previews) = (Context::default(), CardPreviews::default());
    run_until_ready(&mut previews, &ctx, &mut app, &BTreeMap::new());
    let first = keys(&previews);
    app.commit(Transaction::new("Radius").with(Edit::SetParam {
        node: ids[1],
        param: "radius".into(),
        value: Some(ParamValue::Float(400.0)),
    }))
    .expect("edit");
    previews.update(&ctx, &mut app, false);
    assert!(previews.busy());
    app.bridge.set_build_running(true);
    let work = app.bridge.app_work();
    let end = Instant::now() + Duration::from_secs(JOB_TIMEOUT_S);
    while previews.busy() || work.busy() {
        previews.update(&ctx, &mut app, false);
        assert!(Instant::now() < end, "the job goes on");
        std::thread::sleep(Duration::from_millis(2));
    }
    previews.update(&ctx, &mut app, false);
    assert!(!previews.busy(), "no job while a build runs");
    assert_eq!(keys(&previews).len(), 2, "the pictures stay");
    app.bridge.set_build_running(false);
    let before = first.into_iter().filter(|(id, _)| *id == ids[1]).collect();
    run_until_ready(&mut previews, &ctx, &mut app, &before);
}
