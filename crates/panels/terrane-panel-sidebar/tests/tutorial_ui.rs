//! The guided tutorial (M4 guide, part C) in the real core with the real packs: the first-run
//! offer after the Welcome sheet, the card of the first lesson (its target found, the card not
//! over it, Escape without focus leaves it open, both themes), closing it keeps the place,
//! Help > Tutorials... offers Resume, and the offer and the card work from the keyboard (focus,
//! F6, Enter, Escape with focus). The lessons themselves are driven to their end by the UI
//! scripts `tests/ui/tutorial_lesson{1,2,3}.jsonl` in terrane-app.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::HostInfo;
use terrane_app_core::state::AppState;
use terrane_core::registry::Registry;

fn real_core(dir: &Path) -> AppCore {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let state = AppState::new(Arc::new(reg))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    AppCore::new(panels(), HostInfo::default()).with_state(state)
}

const SCRIPT: &str = r#"
{"action": "help.welcome"}
{"wait": {"until": {"label": "Welcome to Terrane", "role": "sheet"}}, "timeout": 10}
{"wait": {"until": {"all": [{"label": "Take the tutorial", "role": "label"}, {"target": {"label": "Start", "role": "button"}, "enabled": true}]}}, "timeout": 10}
{"wait": {"frames": 30}}
{"dump_ui": "welcome.json"}
{"key": "Escape"}
{"wait": {"until": {"state": "/panels/welcome/coach", "eq": 0}}, "timeout": 10}
{"assert": {"all": [{"label": "New to Terrane?", "role": "popover"}, {"label": "Start tutorial", "role": "button"}, {"label": "Not now", "role": "button"}, {"state": "/panels/tutorial/available", "eq": ["first-terrain", "import-and-refine", "color-and-render", "from-scratch", "how-nodes-work", "village-place", "ore-to-trade", "color-map", "volcano", "topographic-map", "3d-picture", "weather-map", "life-and-civilization"]}]}}
{"click": {"label": "Start tutorial"}}
{"wait": {"until": {"state": "/panels/tutorial/lesson", "eq": "first-terrain"}}, "timeout": 5}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/panels/tutorial/step", "eq": 1}, {"state": "/panels/tutorial/of", "eq": 11}, {"state": "/panels/tutorial/target_found", "eq": true}, {"state": "/panels/tutorial/waiting", "eq": true}, {"state": "/panels/welcome/coach", "eq": null}, {"label": "Tutorial", "role": "popover"}, {"label": "Close tutorial", "role": "button"}, {"label": "Skip step", "role": "button"}, {"target": {"label": "Back", "role": "button"}, "enabled": false}]}}
{"dump_ui": "step1.json"}
{"key": "Escape", "comment": "the card has no focus: Escape is not for it"}
{"wait": {"frames": 3}}
{"assert": {"state": "/panels/tutorial/open", "eq": true}}
{"action": "view.theme"}
{"wait": {"frames": 3}}
{"assert": {"label": "Tutorial", "role": "popover"}}
{"action": "view.theme"}
{"click": {"label": "Skip step", "role": "button"}}
{"wait": {"until": {"state": "/panels/tutorial/step", "eq": 2}}, "timeout": 5}
{"wait": {"frames": 3}, "comment": "the card grows with the step; the hit registry is one frame behind"}
{"assert": {"target": {"label": "Back", "role": "button"}, "enabled": true}}
{"click": {"label": "Close tutorial", "role": "button"}}
{"wait": {"until": {"state": "/panels/tutorial/open", "eq": false}}, "timeout": 5}
{"assert": {"all": [{"state": "/panels/tutorial/progress/first-terrain/step", "eq": "orbit"}, {"state": "/panels/tutorial/offer_seen", "eq": true}, {"not": {"label": "Tutorial", "role": "popover"}}]}}
{"action": "help.tutorials"}
{"wait": {"until": {"state": "/panels/tutorial/window", "eq": true}}, "timeout": 5}
{"assert": {"all": [{"label": "Tutorials", "role": "popover"}, {"label": "Resume", "role": "button"}, {"label": "Start", "role": "button"}]}}
{"click": {"label": "Resume", "role": "button"}}
{"wait": {"until": {"state": "/panels/tutorial/open", "eq": true}}, "timeout": 5}
{"assert": {"state": "/panels/tutorial/step", "eq": 1}, "comment": "no template is open: the lesson goes back to its checkpoint, step 1"}
{"action": "tutorial.skip"}
{"wait": {"until": {"state": "/panels/tutorial/step", "eq": 2}}, "timeout": 5}
{"action": "tutorial.back"}
{"wait": {"until": {"state": "/panels/tutorial/step", "eq": 1}}, "timeout": 5}
{"action": "tutorial.close"}
{"wait": {"until": {"state": "/panels/tutorial/open", "eq": false}}, "timeout": 5}
"#;

#[test]
fn the_offer_starts_the_first_lesson_and_the_card_keeps_clear_of_its_target() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = egui::Context::default();
    let mut c = real_core(d.path());
    let mut r = runner(SCRIPT, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 6_000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    let rect_in = |dump: &serde_json::Value, label: &str, role: &str| {
        let e = dump["hit"]
            .as_array()
            .expect("hit entries")
            .iter()
            .find(|e| e["label"] == label && e["role"] == role)
            .unwrap_or_else(|| panic!("{label} {role}"))
            .clone();
        let n = |k: usize| e["rect"][k].as_f64().expect("rect number") as f32;
        egui::Rect::from_min_max(egui::pos2(n(0), n(1)), egui::pos2(n(2), n(3)))
    };
    // the "Take the tutorial" card keeps the Welcome sheet inside the window
    let sheet = rect_in(&h.dumps[0].1, "Welcome to Terrane", "sheet");
    assert!(sheet.height() < 900.0, "{sheet:?}");
    let card = rect_in(&h.dumps[0].1, "Take the tutorial", "label");
    assert!(card.height() < 120.0, "{card:?}");
    let (_, dump) = &h.dumps[1];
    let hit = dump["hit"].as_array().expect("hit entries");
    let rect = |label: &str, role: &str| {
        let e = hit
            .iter()
            .find(|e| e["label"] == label && e["role"] == role)
            .unwrap_or_else(|| panic!("{label} {role}"));
        let r = &e["rect"];
        let n = |k: usize| r[k].as_f64().expect("rect number") as f32;
        egui::Rect::from_min_max(egui::pos2(n(0), n(1)), egui::pos2(n(2), n(3)))
    };
    let card = rect("Tutorial", "popover");
    let target = rect("Templates", "tab");
    assert!(!card.intersects(target), "{card:?} over {target:?}");
    for label in ["Close tutorial", "Skip step", "Back"] {
        let b = rect(label, "button");
        assert!(b.width() >= 24.0 && b.height() >= 24.0, "{label}: {b:?}");
        assert!(card.contains_rect(b), "{label} outside the card");
    }
}

/// Keyboard only: the offer takes the focus (so Tab stays in it), Enter starts the lesson, F6
/// from the last pane focuses the card, Enter on Skip step keeps the focus on the card's main
/// button of the next step, and Escape with the focus on the card closes it.
const KEYBOARD: &str = r#"
{"action": "help.welcome"}
{"wait": {"until": {"label": "Welcome to Terrane", "role": "sheet"}}, "timeout": 10}
{"key": "Escape"}
{"wait": {"until": {"state": "/panels/welcome/coach", "eq": 0}}, "timeout": 10}
{"wait": {"until": {"target": {"label": "Start tutorial", "role": "button"}, "focused": true}}, "timeout": 5}
{"key": "Tab"}
{"wait": {"until": {"target": {"label": "Not now", "role": "button"}, "focused": true}}, "timeout": 5}
{"assert": {"state": "/panels/welcome/coach", "eq": 0}}
{"key": "Shift+Tab"}
{"wait": {"until": {"target": {"label": "Start tutorial", "role": "button"}, "focused": true}}, "timeout": 5}
{"key": "Enter"}
{"wait": {"until": {"state": "/panels/tutorial/lesson", "eq": "first-terrain"}}, "timeout": 5}
{"wait": {"frames": 3}}
{"assert": {"state": "/panels/tutorial/card_focus", "eq": false}}
{"key": "F6", "comment": "the 3D view has the focus at start: F6 goes to the graph"}
{"wait": {"frames": 2}}
{"key": "F6", "comment": "the inspector"}
{"wait": {"frames": 2}}
{"key": "F6", "comment": "the card, between the inspector and the sidebar"}
{"wait": {"until": {"state": "/panels/tutorial/card_stop", "eq": true}}, "timeout": 5}
{"wait": {"until": {"target": {"label": "Skip step", "role": "button"}, "focused": true}}, "timeout": 5}
{"key": "Enter"}
{"wait": {"until": {"state": "/panels/tutorial/step", "eq": 2}}, "timeout": 5}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/panels/tutorial/card_focus", "eq": true}, {"target": {"label": "Skip step", "role": "button"}, "focused": true}]}}
{"key": "Escape", "comment": "the card has the focus: Escape closes it"}
{"wait": {"until": {"state": "/panels/tutorial/open", "eq": false}}, "timeout": 5}
{"assert": {"state": "/panels/tutorial/progress/first-terrain/step", "eq": "orbit"}}
{"action": "help.start_lesson", "args": {"lesson": "first-terrain", "from_start": true}}
{"wait": {"until": {"state": "/panels/tutorial/step", "eq": 1}}, "timeout": 5}
{"key": "F6", "comment": "the inspector kept the focus when the card closed: F6 goes to the card"}
{"wait": {"until": {"state": "/panels/tutorial/card_stop", "eq": true}}, "timeout": 5}
{"key": "Shift+F6", "comment": "backwards: the inspector"}
{"wait": {"until": {"state": "/panels/tutorial/card_stop", "eq": false}}, "timeout": 5}
{"wait": {"frames": 2}}
{"assert": {"state": "/panels/tutorial/card_focus", "eq": false}}
{"key": "F6"}
{"wait": {"until": {"state": "/panels/tutorial/card_stop", "eq": true}}, "timeout": 5}
{"key": "F6", "comment": "forwards: the sidebar"}
{"wait": {"until": {"state": "/panels/tutorial/card_stop", "eq": false}}, "timeout": 5}
{"key": "Shift+F6", "comment": "from the sidebar backwards: the card"}
{"wait": {"until": {"state": "/panels/tutorial/card_stop", "eq": true}}, "timeout": 5}
{"wait": {"until": {"target": {"label": "Skip step", "role": "button"}, "focused": true}}, "timeout": 5}
{"action": "tutorial.close"}
{"wait": {"until": {"state": "/panels/tutorial/open", "eq": false}}, "timeout": 5}
{"action": "help.tutorials", "comment": "the first lesson has the focus; Down and Up move one lesson"}
{"wait": {"until": {"target": {"label": "Resume", "role": "button"}, "focused": true}}, "timeout": 5}
{"key": "Down"}
{"wait": {"frames": 3}}
{"assert": {"target": {"label": "Start", "role": "button", "index": 0}, "focused": true}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"assert": {"target": {"label": "Start", "role": "button", "index": 1}, "focused": true}}
{"key": "Up"}
{"wait": {"frames": 3}}
{"assert": {"target": {"label": "Start", "role": "button", "index": 0}, "focused": true}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Up", "comment": "from the button of the tour to the last lesson, and back"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"key": "Down"}
{"wait": {"frames": 3}}
{"wait": {"until": {"target": {"label": "Find a node", "index": 0}, "focused": true}}, "timeout": 5}
"#;

#[test]
fn the_offer_and_the_card_work_from_the_keyboard() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = egui::Context::default();
    let mut c = real_core(d.path());
    let mut r = runner(KEYBOARD, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 6_000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
}
