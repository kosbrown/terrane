//! The button Edit settlements directly above the list My places of Settlements.

mod common;

use common::*;
use egui::Context;
use terrane_app_core::action::{Action, Tool};
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::panel::PanelId;
use terrane_core::graph::NodeId;
use terrane_core::params::{ParamValue, Params};
use terrane_core::registry::Registry;
use terrane_ui_kit::hit::{HitEntry, HitRegistry};

/// The buttons, pressed or not.
fn buttons(ctx: &Context) -> Vec<HitEntry> {
    let hits = HitRegistry::frame(ctx);
    let is_it = |e: &&HitEntry| e.label.starts_with("Edit settlements");
    hits.entries().iter().filter(is_it).cloned().collect()
}

#[test]
fn the_button_above_the_list_starts_and_ends_the_tool() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let mut c = core(d.path(), reg);
    frame(&ctx, &mut c, window());
    let id = NodeId(c.app().doc.project.graph.next_id);
    c.app_mut().queue(Action::InsertNode {
        type_id: "resources.settlements".into(),
        pos: Some([0.0, 0.0]),
    });
    frame(&ctx, &mut c, window());
    let node = c.app_mut().doc.project.graph.nodes.get_mut(&id).unwrap();
    let row = Params::new()
        .with("x", ParamValue::Float(1000.0))
        .with("y", ParamValue::Float(2000.0));
    node.params.set("my_places", ParamValue::List(vec![row]));
    c.app_mut().queue(Action::Select(vec![id]));
    // a high window: the whole inspector is in view
    let high = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1600.0, 3000.0),
        )),
        ..Default::default()
    };
    for _ in 0..6 {
        frame(&ctx, &mut c, high());
    }
    let two = buttons(&ctx);
    assert_eq!(two.len(), 2, "near the top, and at the list");
    let list = entry(&ctx, "Add row").expect("the list").rect;
    // the lesson and scripts find the first one by its name
    assert_eq!(two[0].label, "Edit settlements");
    assert_eq!(two[1].label, "Edit settlements, My places");
    assert!(two[1].rect.bottom() < list.top(), "{two:?} {list:?}");
    assert!(two[1].rect.height() >= 28.0);
    for tool in [Tool::Places, Tool::Navigate] {
        let at = buttons(&ctx)[1].rect.center();
        for pressed in [None, Some(true), Some(false)] {
            let mut raw = high();
            raw.events = vec![match pressed {
                None => egui::Event::PointerMoved(at),
                Some(pressed) => egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            }];
            frame(&ctx, &mut c, raw);
        }
        frame(&ctx, &mut c, high());
        if tool == Tool::Places {
            // the viewport starts the tool; it is not in this window
            let asked = c.app_mut().take_panel_actions(PanelId("viewport"));
            let asked: Vec<_> = (asked.into_iter())
                .filter_map(|a| a.into_any().downcast::<Forwarded>().ok())
                .collect();
            assert!(
                (asked.iter()).any(|f| matches!(f.action, Action::Tool(Tool::Places))),
                "the button asks for the tool"
            );
            c.app_mut().ui.tool = tool;
            frame(&ctx, &mut c, high());
        }
        assert_eq!(c.app().ui.tool, tool);
        assert_eq!(c.app().selection.primary(), Some(id));
    }
    let hidden = HitRegistry::frame(&ctx);
    let has = |l: &str| hidden.entries().iter().any(|e| e.label.contains(l));
    assert!(!has("Look"), "the new columns are not in the list");
}
