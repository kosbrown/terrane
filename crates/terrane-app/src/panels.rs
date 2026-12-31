//! Panel registration list (owner: I0).
//!
//! The M1 panels in place of the A0 shell's look-alikes: graph, stack, inspector, viewport
//! (render bridge), toolbar, sidebar, status bar and the Welcome inbox. Both hosts build their
//! core from [`all`] (through `render_bridge::panels`).

use std::sync::Arc;
use terrane_app_core::core::shell_panels;
use terrane_app_core::panel::{Extensions, Panel};

use terrane_panel_inspector::InspectorTabs;
use terrane_panel_sidebar::library::{NodePreset, NodePresets};

/// Replace the panel with `p`'s id by `p`, keeping its place (appended when absent).
fn put(v: &mut Vec<Box<dyn Panel>>, p: Box<dyn Panel>) {
    match v.iter().position(|q| q.id() == p.id()) {
        Some(i) => v[i] = p,
        None => v.push(p),
    }
}

/// Every panel of the app, viewport excluded (the render bridge puts its own in).
pub fn all() -> Vec<Box<dyn Panel>> {
    let mut v = shell_panels();
    put(&mut v, Box::new(terrane_panel_graph::GraphPanel::new()));
    put(&mut v, Box::new(terrane_panel_stack::StackPanel::new()));
    put(
        &mut v,
        Box::new(
            terrane_panel_inspector::InspectorPanel::new()
                .with_output_colors(terrane_nodes::data_display::display_rgba),
        ),
    );
    // the Build menu's actions and the build child runner (A9); its face is the Build tab
    put(&mut v, Box::new(terrane_panel_build::BuildPanel));
    // Settings, the Help windows and the Issues popover (A11)
    for p in terrane_panel_shell::panels() {
        put(&mut v, p);
    }
    // File > Live link to Blender... (HL31)
    put(&mut v, Box::new(crate::live_link::LiveLinkPanel::new()));
    // Help > Check for updates, and the check at start
    put(&mut v, Box::new(crate::update::UpdatePanel::default()));
    // the toasts after a graphics reset and for unsaved work
    put(&mut v, Box::new(crate::recover::RecoverPanel::default()));
    // the sidebar with the colour library's Colors tab (A10) in place of its placeholder
    terrane_panel_colors::with_colors(terrane_panel_sidebar::with_shell(v))
}

/// Fill the inspector's tabs that other panels draw: View is the viewport's view options
/// (`terrane_panel_viewport::view_tab::shared_view_tab_ui` on the shared `ViewState`); Build is
/// the build panel's tab (`terrane_panel_build::tab_ui`). Both hosts call this through
/// `record::prepare_core`.
///
/// It also installs the node presets the sidebar's Nodes tab lists ([`node_presets`]).
pub fn install_tabs(ext: &mut Extensions) {
    ext.get_or_default::<InspectorTabs>().view = Some(Box::new(|ui, cx| {
        // HA1: the View tab names the node whose water is on screen
        let note = cx.app.bridge.water_note(&cx.app.doc);
        let _ = terrane_panel_viewport::view_tab::shared_view_tab_ui_with(
            ui,
            cx.ext,
            note.as_deref(),
            cx.app.ui.inspector_reveal.take(),
        );
    }));
    ext.get_or_default::<InspectorTabs>().build = Some(Box::new(terrane_panel_build::tab_ui));
    ext.insert(node_presets());
}

/// The node presets of the packs for the Nodes tab: the rock presets of plan 3.7
/// (Sandstone-like, Limestone-like, Layered rock), each a Rock Layers and Rock Joints chain.
pub fn node_presets() -> NodePresets {
    NodePresets(
        terrane_pack_rock::presets::PRESETS
            .iter()
            .map(|p| NodePreset {
                id: p.id,
                label: p.label,
                help: p.help,
                category: "rock",
                nodes: p.stages.iter().map(|s| s.type_id).collect(),
                build: Arc::new(move |g| p.patch_for(g).map_err(|e| e.to_string())),
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_m1_panels_replace_the_shell_look_alikes() {
        let v = all();
        let ids: Vec<&str> = v.iter().map(|p| p.id().0).collect();
        for id in [
            "graph",
            "stack",
            "inspector",
            "toolbar",
            "sidebar",
            "statusbar",
            "welcome",
        ] {
            assert_eq!(
                ids.iter().filter(|i| **i == id).count(),
                1,
                "{id} in {ids:?}"
            );
        }
        // the shell's order is kept: the editor tabs stay Graph then Stack
        let g = ids.iter().position(|i| *i == "graph");
        let s = ids.iter().position(|i| *i == "stack");
        assert!(g < s, "{ids:?}");
    }

    /// M4 guide, part C: every lesson file is valid against the app's real registry, the
    /// template names of the sidebar and the display mode labels of the viewport (the core's own
    /// test checks the registry and the actions only).
    #[test]
    fn every_tutorial_lesson_is_valid_in_the_app() {
        use terrane_app_core::tutorial::{Known, load};
        use terrane_core::registry::Registry;
        use terrane_panel_viewport::view_tab::DisplayMode;
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let modes: Vec<&str> = DisplayMode::ALL.iter().map(|m| m.label()).collect();
        let known = Known {
            registry: &reg,
            templates: Some(&terrane_panel_sidebar::templates::TEMPLATE_NAMES),
            display_modes: Some(&modes),
        };
        let lessons = load(&known);
        assert_eq!(lessons.errors, Vec::<String>::new());
        let ids: Vec<&str> = lessons.lessons.iter().map(|l| l.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "first-terrain",
                "import-and-refine",
                "color-and-render",
                "from-scratch",
                "how-nodes-work",
                "village-place",
                "ore-to-trade",
                "color-map",
                "volcano",
                "topographic-map",
                "3d-picture",
                "weather-map",
                "life-and-civilization"
            ]
        );
    }

    #[test]
    fn the_rock_presets_reach_the_nodes_tab_and_insert() {
        use terrane_app_core::state::document::Document;
        use terrane_core::registry::Registry;
        let mut ext = Extensions::new();
        install_tabs(&mut ext);
        let presets = ext.get::<NodePresets>().expect("installed").0.clone();
        let labels: Vec<&str> = presets.iter().map(|p| p.label).collect();
        assert_eq!(labels, ["Sandstone-like", "Limestone-like", "Layered rock"]);
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        for p in &presets {
            assert_eq!(p.category, "rock");
            assert!(!p.help.is_empty());
            let mut doc = Document::default();
            let plan = terrane_panel_sidebar::library::plan_preset(
                &doc.project.graph,
                &reg,
                p,
                None,
                None,
                None,
            )
            .unwrap_or_else(|e| panic!("{}: {e}", p.label));
            plan.tx.apply(&mut doc).expect("applies");
            let g = &doc.project.graph;
            let types: Vec<&str> = g.nodes.values().map(|n| n.type_id.as_str()).collect();
            assert_eq!(types, p.nodes, "{}", p.label);
            assert_eq!(g.edges.len(), p.nodes.len() - 1, "{}", p.label);
            assert!(g.check(&reg).iter().all(|i| !i.msg.contains("unknown")));
        }
    }

    #[test]
    fn the_inspector_view_tab_edits_the_viewport() {
        use egui::{Context, Event, PointerButton, RawInput, Rect, pos2, vec2};
        use terrane_app_core::automation::probes::ScriptProbes;
        use terrane_app_core::core::AppCore;
        use terrane_app_core::ctx::{GpuHandles, HostInfo};
        use terrane_ui_kit::hit::HitRegistry;

        let mut core = AppCore::new(crate::render_bridge::panels(), HostInfo::default());
        install_tabs(core.extensions());
        core.app_mut().ui.inspector_tab = "view";
        // no About window at start over the panels
        core.app_mut().prefs.extra.insert(
            terrane_panel_sidebar::about_start::PREF_AT_START.into(),
            serde_json::Value::Bool(false),
        );
        let ctx = Context::default();
        let run = |core: &mut AppCore, events: Vec<Event>| {
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
                events,
                ..RawInput::default()
            };
            let mut out = ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
            out.textures_delta.clear();
        };
        let shadows = |core: &mut AppCore| {
            core.extensions()
                .get::<ScriptProbes>()
                .and_then(|p| p.get("viewport").cloned())
                .map(|v| v["view"]["shadows"].clone())
        };
        run(&mut core, vec![]);
        run(&mut core, vec![]);
        let reg = HitRegistry::frame(&ctx);
        let inspector = reg.pane("inspector").expect("inspector pane").rect;
        for l in [
            "Display mode",
            "Sun azimuth",
            "Softness",
            "Fog",
            "Exaggeration",
        ] {
            let e = reg
                .by_label(l)
                .unwrap_or_else(|| panic!("{l} in the View tab"));
            assert!(inspector.contains(e.rect.center()), "{l} in the inspector");
        }
        assert!(
            reg.by_label("View options are not available yet.")
                .is_none(),
            "the empty state is gone"
        );
        let before = shadows(&mut core).expect("viewport probe");
        assert_eq!(before, serde_json::json!(true));
        let at = reg.by_label("Shadows").expect("Shadows").rect.center();
        let click = |pressed: bool| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        run(&mut core, vec![Event::PointerMoved(at)]);
        run(&mut core, vec![click(true)]);
        run(&mut core, vec![click(false)]);
        run(&mut core, vec![]);
        run(&mut core, vec![]);
        assert_eq!(shadows(&mut core), Some(serde_json::json!(false)));
    }
}
