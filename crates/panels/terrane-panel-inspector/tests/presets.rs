//! The Presets menu of the Node tab (HL2) in the real `AppCore`, clicked through the hit
//! registry like a user: save a preset, apply it as one undo step, delete it, and apply a preset
//! saved by an older node version whose parameter is gone.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use egui::Context;
use terrane_app_core::action::Action;
use terrane_app_core::core::{AppCore, shell_panels};
use terrane_app_core::ctx::HostInfo;
use terrane_app_core::panel::{Panel, PanelId};
use terrane_app_core::presets::{APPLY_LABEL, Preset, PresetLibrary};
use terrane_app_core::state::AppState;
use terrane_core::graph::NodeId;
use terrane_core::params::{ParamValue, Params};
use terrane_panel_inspector::InspectorPanel;
use terrane_panel_inspector::presets_menu::{DELETE_ITEM, FOLDER_ITEM, MENU_LABEL, SAVE_ITEM};

const BLUR: NodeId = NodeId(0);

/// A core with one Trial Blur node selected; user presets under `dir/presets`.
fn core_with_blur(dir: &Path) -> (Context, AppCore) {
    let root = Some(dir.join("presets"));
    let panels: Vec<Box<dyn Panel>> = shell_panels()
        .into_iter()
        .map(|p| -> Box<dyn Panel> {
            if p.id() == PanelId("inspector") {
                Box::new(InspectorPanel::new().with_preset_root(root.clone()))
            } else {
                p
            }
        })
        .collect();
    let state = AppState::new(Arc::new(registry()))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    let mut core = AppCore::new(panels, HostInfo::default()).with_state(state);
    let ctx = Context::default();
    core.app_mut().queue(Action::InsertNode {
        type_id: "trial.blur".into(),
        pos: Some([0.0, 0.0]),
    });
    core.app_mut().queue(Action::Select(vec![BLUR]));
    // the evaluation adds the "Last run" row above the menu button: let it land before clicking
    settle(&ctx, &mut core);
    (ctx, core)
}

fn radius(core: &AppCore) -> Option<ParamValue> {
    core.app().doc.project.graph.nodes[&BLUR]
        .params
        .get("radius")
        .cloned()
}

fn set_radius(ctx: &Context, core: &mut AppCore, metres: f64) {
    core.app_mut().queue(Action::SetParam {
        node: BLUR,
        param: "radius".into(),
        value: Some(ParamValue::Float(metres)),
        drag: None,
    });
    core.app_mut().history.seal();
    frame(ctx, core, window());
    frame(ctx, core, window());
}

fn menu_pick(ctx: &Context, core: &mut AppCore, item: &str) {
    click(ctx, core, MENU_LABEL);
    click(ctx, core, item);
    frame(ctx, core, window());
}

fn save_as(ctx: &Context, core: &mut AppCore, name: &str) {
    menu_pick(ctx, core, SAVE_ITEM);
    assert_eq!(probe(core)["presets"]["sheet"], "save");
    frame(ctx, core, window());
    type_text(ctx, core, name); // Enter presses Save
    frame(ctx, core, window());
}

#[test]
fn save_apply_undo_and_delete_through_the_menu() {
    let d = tempfile::tempdir().expect("tmp");
    let (ctx, mut core) = core_with_blur(d.path());
    set_radius(&ctx, &mut core, 321.0);
    save_as(&ctx, &mut core, "Wide halo");
    assert_eq!(
        probe(&mut core)["presets"]["sheet"],
        serde_json::Value::Null
    );
    assert_eq!(probe(&mut core)["presets"]["user"][0], "Wide halo");
    let file = d.path().join("presets/trial.blur/wide-halo.tpreset.json");
    let text = std::fs::read_to_string(&file).expect("preset file");
    assert_eq!(Preset::parse(&text).expect("parse").to_json(), text);

    set_radius(&ctx, &mut core, 50.0);
    let steps = core.app().history.len();
    menu_pick(&ctx, &mut core, "Wide halo");
    frame(&ctx, &mut core, window());
    assert_eq!(radius(&core), Some(ParamValue::Float(321.0)));
    assert_eq!(core.app().history.len(), steps + 1);
    assert_eq!(core.app().history.undo_label(), Some(APPLY_LABEL));
    core.app_mut().queue(Action::Undo);
    frame(&ctx, &mut core, window());
    assert_eq!(radius(&core), Some(ParamValue::Float(50.0)));

    menu_pick(&ctx, &mut core, DELETE_ITEM);
    assert_eq!(probe(&mut core)["presets"]["sheet"], "delete");
    click(&ctx, &mut core, "Delete");
    frame(&ctx, &mut core, window());
    assert!(!file.exists());
    assert_eq!(probe(&mut core)["presets"]["user"], serde_json::json!([]));
}

#[test]
fn an_older_preset_with_a_removed_parameter_applies_with_a_notice() {
    let d = tempfile::tempdir().expect("tmp");
    let (ctx, mut core) = core_with_blur(d.path());
    let spec = &terrane_pack_trial::blur::SPEC;
    let mut old = Preset::from_node("Old halo", spec, &Params::new()).expect("preset");
    old.impl_version = 0;
    old.params.set("radius", ParamValue::Float(640.0));
    old.params.set("passes", ParamValue::Int(3));
    PresetLibrary::new(Some(d.path().join("presets")))
        .save(&old)
        .expect("save");

    menu_pick(&ctx, &mut core, "Old halo");
    frame(&ctx, &mut core, window());
    assert_eq!(radius(&core), Some(ParamValue::Float(640.0)));
    assert_eq!(core.app().history.undo_label(), Some(APPLY_LABEL));
    let notice = probe(&mut core)["presets"]["notice"].clone();
    assert_eq!(
        notice,
        "\u{201c}Old halo\u{201d} was saved by an older version of Trial Blur: \
         1 parameter it no longer has was skipped (passes)."
    );
}

#[test]
fn a_name_that_cannot_name_a_preset_keeps_the_sheet_open_with_the_reason() {
    let d = tempfile::tempdir().expect("tmp");
    let (ctx, mut core) = core_with_blur(d.path());
    save_as(&ctx, &mut core, "!!");
    assert_eq!(probe(&mut core)["presets"]["sheet"], "save");
    assert!(entry(&ctx, "Save").is_some());
    assert_eq!(probe(&mut core)["presets"]["user"], serde_json::json!([]));
}

fn press_key(ctx: &Context, core: &mut AppCore, key: egui::Key) {
    for pressed in [true, false] {
        let mut raw = window();
        raw.events = vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }];
        frame(ctx, core, raw);
    }
    frame(ctx, core, window());
}

fn undersized(ctx: &Context) -> Vec<String> {
    terrane_ui_kit::hit::HitRegistry::frame(ctx)
        .undersized_targets()
        .iter()
        .map(|e| e.label.clone())
        .collect()
}

#[test]
fn the_menu_and_sheets_keep_hig_targets_and_never_delete_on_enter() {
    let d = tempfile::tempdir().expect("tmp");
    let (ctx, mut core) = core_with_blur(d.path());
    save_as(&ctx, &mut core, "Wide halo");
    let file = d.path().join("presets/trial.blur/wide-halo.tpreset.json");
    assert!(file.exists());

    click(&ctx, &mut core, MENU_LABEL);
    assert!(entry(&ctx, "Wide halo").is_some());
    assert_eq!(undersized(&ctx), Vec::<String>::new(), "menu targets");
    click(&ctx, &mut core, DELETE_ITEM);
    frame(&ctx, &mut core, window());
    assert_eq!(probe(&mut core)["presets"]["sheet"], "delete");
    assert_eq!(undersized(&ctx), Vec::<String>::new(), "sheet targets");

    // focus starts on Cancel, so Enter cancels
    press_key(&ctx, &mut core, egui::Key::Enter);
    assert!(file.exists(), "Enter must not press the destructive button");
    assert_eq!(
        probe(&mut core)["presets"]["sheet"],
        serde_json::Value::Null
    );
    menu_pick(&ctx, &mut core, DELETE_ITEM);
    assert_eq!(probe(&mut core)["presets"]["sheet"], "delete");
    press_key(&ctx, &mut core, egui::Key::Escape);
    assert_eq!(
        probe(&mut core)["presets"]["sheet"],
        serde_json::Value::Null
    );
    assert!(file.exists());
}

/// More presets than the window has room for: the menu stays inside the window, its three items
/// are in view, and the mouse wheel reaches the last preset.
#[test]
fn a_long_menu_stays_in_the_window_and_scrolls_to_every_preset() {
    const COUNT: usize = 60;
    let d = tempfile::tempdir().expect("tmp");
    let (ctx, mut core) = core_with_blur(d.path());
    let spec = &terrane_pack_trial::blur::SPEC;
    let library = PresetLibrary::new(Some(d.path().join("presets")));
    let name = |i: usize| format!("Halo {i:02}");
    for i in 0..COUNT {
        let mut p = Preset::from_node(&name(i), spec, &Params::new()).expect("preset");
        p.params
            .set("radius", ParamValue::Float(100.0 + 10.0 * i as f64));
        library.save(&p).expect("save");
    }
    click(&ctx, &mut core, MENU_LABEL);
    frame(&ctx, &mut core, window());

    let screen = window().screen_rect.expect("window");
    let items = [SAVE_ITEM, DELETE_ITEM, FOLDER_ITEM]
        .map(|item| entry(&ctx, item).unwrap_or_else(|| panic!("`{item}`")).rect);
    assert!(items.iter().all(|r| screen.contains_rect(*r)), "{items:?}");
    // the rows that are in view are above the items
    let row = |i: usize| {
        entry(&ctx, &name(i))
            .map(|e| e.rect)
            .filter(|r| r.top() >= 0.0 && r.bottom() <= items[0].top())
    };
    assert!(row(0).is_some());
    assert!(row(COUNT - 1).is_none(), "the list is longer than its room");

    let over = row(0).expect("in view").center();
    for _ in 0..12 {
        let mut raw = window();
        raw.events = vec![
            egui::Event::PointerMoved(over),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -300.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
                modifiers: egui::Modifiers::NONE,
            },
        ];
        frame(&ctx, &mut core, raw);
    }
    for _ in 0..30 {
        frame(&ctx, &mut core, window());
    }
    let last = row(COUNT - 1).expect("the wheel reaches the last preset");
    click_at(&ctx, &mut core, last.center());
    frame(&ctx, &mut core, window());
    assert_eq!(radius(&core), Some(ParamValue::Float(690.0)));
}
