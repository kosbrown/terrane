//! Panel registration list (owner: I0).
//!
//! The M1 panels in place of the A0 shell's look-alikes: graph, stack, inspector, viewport
//! (render bridge), toolbar, sidebar, status bar and the Welcome inbox. Both hosts build their
//! core from [`all`] (through `render_bridge::panels`).

use terrane_app_core::core::shell_panels;
use terrane_app_core::panel::Panel;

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
        Box::new(terrane_panel_inspector::InspectorPanel::new()),
    );
    terrane_panel_sidebar::with_shell(v)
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
}
