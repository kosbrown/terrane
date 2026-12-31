//! "Import settings" and the Refine chips of an Import node (M4 guide design, A.5 and B) in the
//! real core with the real packs: the sections and their labelled fields are in the inspector
//! in both themes, the chips are at least the minimum target and reachable with Tab, a chip
//! click is one undo step, and a chip of a node the chain has shows "Added".

mod common;

use std::path::{Path, PathBuf};

use common::*;
use egui::{Context, Event, Key, Modifiers};
use serde_json::Value;
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::import::{ImportHighlight, probe_file, starter};
use terrane_app_core::state::document::Document;
use terrane_core::registry::Registry;
use terrane_ui_kit::hit::HitRole;
use terrane_ui_kit::tokens::metrics;

/// The chips of a starter document with the real packs.
const CHIPS: [&str; 5] = [
    "Blur",
    "Surface Style",
    "Hydraulic Erosion",
    "Thermal Erosion",
    "Palette Map",
];

fn real_registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

/// The Imported Heightmap template's sample: 512 x 512, 16-bit grey.
fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../assets/templates/imported-heightmap.files/heightmap.png")
}

/// A core with the starter document of the sample, its Import node selected and outlined,
/// after the file's facts arrived.
fn starter_core(dir: &Path, ctx: &Context) -> AppCore {
    let reg = real_registry();
    let facts = probe_file(&sample()).expect("the sample reads");
    let (project, ids) = starter(&sample(), &facts, &reg);
    let mut c = core(dir, reg);
    c.app_mut()
        .replace_document(Document::from_project(project, None));
    c.app_mut().queue(Action::Select(vec![ids.import]));
    c.extensions().insert(ImportHighlight::on(ids.import));
    for _ in 0..200 {
        frame(ctx, &mut c, window());
        if !probe(&mut c)["import_settings"]["facts"].is_null() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    frame(ctx, &mut c, window());
    c
}

fn labels(ctx: &Context) -> Vec<String> {
    inspector_entries(ctx)
        .into_iter()
        .map(|e| e.label)
        .collect()
}

#[test]
fn import_settings_and_refine_show_in_both_themes() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = starter_core(d.path(), &ctx);
    for theme in ["dark", "light"] {
        if c.app().prefs.ui.theme != theme {
            c.app_mut().queue(Action::ToggleTheme);
            frame(&ctx, &mut c, window());
            frame(&ctx, &mut c, window());
        }
        let p = probe(&mut c);
        let s = &p["import_settings"];
        assert_eq!(
            s["facts"]["size_px"],
            serde_json::json!([512, 512]),
            "{theme}"
        );
        assert_eq!(s["facts"]["bits"], 16);
        assert_eq!(s["pixel_m"], 8.0);
        assert_eq!(s["follows"], true);
        assert_eq!(s["eight_bit"], false);
        assert_eq!(s["highlight"], true);
        let found = labels(&ctx);
        for l in [
            "Import settings",
            "Check the size and height of the terrain.",
            "Pixel size",
            "World width",
            "World depth",
            "Import low height",
            "Import high height",
            "Refine",
        ]
        .into_iter()
        .chain(CHIPS)
        {
            assert!(found.iter().any(|f| f == l), "{theme}: `{l}` in {found:?}");
        }
        let chips: Vec<&Value> = p["refine"].as_array().expect("chips").iter().collect();
        assert_eq!(chips.len(), 5);
        let added: Vec<bool> = chips.iter().map(|c| c["added"] == true).collect();
        assert_eq!(
            added,
            [false, false, false, false, true],
            "the starter has its Palette Map"
        );
        for e in inspector_entries(&ctx)
            .into_iter()
            .filter(|e| e.role == HitRole::Button && CHIPS.contains(&e.label.as_str()))
        {
            assert!(
                e.rect.width() >= metrics::MIN_TARGET && e.rect.height() >= metrics::MIN_TARGET,
                "{theme}: chip `{}` is {:?}",
                e.label,
                e.rect.size()
            );
        }
        // the chip's own entry with its value comes after the button's (scripts take the last)
        let pm = inspector_entries(&ctx)
            .into_iter()
            .rev()
            .find(|e| e.label == "Palette Map" && e.role == HitRole::Button)
            .expect("Palette Map chip");
        assert_eq!(pm.value.as_deref(), Some("Added"));
    }
}

#[test]
fn a_chip_click_is_one_undo_step_and_the_import_stays_selected() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = starter_core(d.path(), &ctx);
    let import = c
        .app()
        .selection
        .nodes()
        .iter()
        .copied()
        .next()
        .expect("selected");
    let nodes = c.app().doc.project.graph.nodes.len();
    click_chip(&ctx, &mut c, "Blur");
    assert_eq!(c.app().history.undo_label(), Some("Add Blur"));
    assert_eq!(c.app().history.len(), 1);
    assert_eq!(c.app().doc.project.graph.nodes.len(), nodes + 1);
    assert_eq!(
        c.app()
            .selection
            .nodes()
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [import]
    );
    click_chip(&ctx, &mut c, "Hydraulic Erosion");
    assert_eq!(c.app().history.len(), 2);
    let added: Vec<bool> = probe(&mut c)["refine"]
        .as_array()
        .expect("chips")
        .iter()
        .map(|c| c["added"] == true)
        .collect();
    assert_eq!(added, [true, false, true, false, true]);
    // an "Added" chip selects its node and changes nothing
    click_chip(&ctx, &mut c, "Blur");
    assert_eq!(c.app().history.len(), 2);
    assert_ne!(
        c.app().selection.nodes().iter().copied().next(),
        Some(import)
    );
    // undo twice: the starter graph again
    c.app_mut().queue(Action::Undo);
    c.app_mut().queue(Action::Undo);
    frame(&ctx, &mut c, window());
    assert_eq!(c.app().doc.project.graph.nodes.len(), nodes);
    // a changed field ends the outline (here: selecting another node did already)
    assert!(
        c.extensions()
            .get::<ImportHighlight>()
            .and_then(ImportHighlight::node)
            .is_none()
    );
}

#[test]
fn tab_reaches_every_chip() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = starter_core(d.path(), &ctx);
    let mut reached = std::collections::BTreeSet::new();
    for _ in 0..400 {
        let mut raw = window();
        raw.events = vec![Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        }];
        frame(&ctx, &mut c, raw);
        frame(&ctx, &mut c, window());
        for e in inspector_entries(&ctx).into_iter().filter(|e| e.focused) {
            reached.insert(e.label);
        }
        if CHIPS.iter().all(|l| reached.contains(*l)) {
            return;
        }
    }
    panic!("Tab reached {reached:?}");
}

/// Click the Refine chip `label` in the inspector and let the action run.
fn click_chip(ctx: &Context, c: &mut AppCore, label: &str) {
    let e = inspector_entries(ctx)
        .into_iter()
        .find(|e| e.label == label && e.role == HitRole::Button)
        .unwrap_or_else(|| panic!("no chip `{label}` in {:?}", labels(ctx)));
    click_at(ctx, c, e.center());
    frame(ctx, c, window());
    frame(ctx, c, window());
}

/// While the file of an Import node is read, the window has the rate of a wait and not the rate
/// of the monitor; the frame that has the facts asks for one more.
#[test]
fn the_facts_of_a_file_wait_slowly() {
    use std::time::{Duration, Instant};
    use terrane_ui_kit::pace::WORK_FRAME;
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let reg = real_registry();
    let facts = probe_file(&sample()).expect("the sample reads");
    let (project, ids) = starter(&sample(), &facts, &reg);
    let mut c = core(d.path(), reg);
    // hold each I/O thread
    let held: Vec<_> = (0..terrane_core::eval::threads::IO_THREADS)
        .map(|_| {
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            drop(c.app_mut().io().expect("io").submit(move || {
                let _ = rx.recv();
            }));
            tx
        })
        .collect();
    c.app_mut()
        .replace_document(Document::from_project(project, None));
    c.app_mut().queue(Action::Select(vec![ids.import]));
    let step = |c: &mut AppCore| {
        let gpu = terrane_app_core::ctx::GpuHandles::none();
        let mut raw = window();
        raw.time = Some(ctx.input(|i| i.time) + 1.0 / 30.0);
        let mut out = ctx.run_ui(raw, |ui| c.ui(ui, &gpu));
        out.textures_delta.clear();
        out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    };
    let waits = |c: &mut AppCore| probe(c)["import_settings"]["facts"].is_null();
    for _ in 0..30 {
        step(&mut c);
    }
    assert!(waits(&mut c), "the read is held");
    assert_eq!(step(&mut c), WORK_FRAME, "the rate of the wait");
    drop(held);
    let start = Instant::now();
    loop {
        let delay = step(&mut c);
        if !waits(&mut c) {
            assert_eq!(delay, Duration::ZERO, "one more frame after the wait");
            return;
        }
        assert!(start.elapsed().as_secs() < 60, "the read ends");
        std::thread::sleep(Duration::from_millis(1));
    }
}
