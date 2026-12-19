//! Panel `colors`: the colour library panel (plan 4 "Colors" sidebar tab, plan 3.21).
//!
//! Owner: A10 (the whole crate). egui only, no wgpu. File reads and writes run on the IO
//! threads (`AppState::io()`).
//!
//! - [`ColorsTab`]: the Colors tab of the sidebar host: search, tag chips, a virtualised grid of
//!   the 2,534 built-in palettes and the user's own (as swatch strips, gradients or swatches),
//!   Find Similar, copy and paste of hex lists, the palette context menu, drag to a node or a
//!   Palette/Gradient setting, the Palette Editor and New from Image sheets.
//! - [`with_colors`]: put the sidebar with this tab into an app's panel list.
//! - User palettes live in the document (`Edit::PutPalette`, so they undo) and in
//!   `$XDG_DATA_HOME/terrane/palettes/library.tpal.json` ([`store`]).

pub mod draw;
pub mod editor;
pub mod hex;
pub mod image_palette;
pub mod image_sheet;
pub mod model;
pub mod store;
pub mod tab;

use terrane_app_core::panel::Panel;
use terrane_panel_sidebar::SidebarPanel;

pub use tab::ColorsTab;

/// The sidebar panel (A6's host) with the Colors tab in place of its placeholder.
pub fn sidebar_panel() -> SidebarPanel {
    SidebarPanel::new().with_tab(Box::new(ColorsTab::new()))
}

/// `panels` with the panel whose id is `sidebar` replaced by [`sidebar_panel`] (kept in its
/// place); appended when there is none.
pub fn with_colors(panels: Vec<Box<dyn Panel>>) -> Vec<Box<dyn Panel>> {
    with_colors_tab(panels, ColorsTab::new())
}

/// [`with_colors`] with a given tab (tests use a tab with its own palette folder).
pub fn with_colors_tab(mut panels: Vec<Box<dyn Panel>>, tab: ColorsTab) -> Vec<Box<dyn Panel>> {
    let p: Box<dyn Panel> = Box::new(SidebarPanel::new().with_tab(Box::new(tab)));
    match panels.iter().position(|q| q.id() == p.id()) {
        Some(i) => panels[i] = p,
        None => panels.push(p),
    }
    panels
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_app_core::panel::PanelId;

    #[test]
    fn the_sidebar_is_replaced_in_place_and_has_the_colors_tab() {
        let v = terrane_panel_sidebar::with_shell(terrane_app_core::core::shell_panels());
        let before: Vec<&str> = v.iter().map(|p| p.id().0).collect();
        let before: Vec<String> = before.into_iter().map(String::from).collect();
        let v = with_colors_tab(v, ColorsTab::with_store_dir(None));
        let after: Vec<String> = v.iter().map(|p| p.id().0.to_string()).collect();
        assert_eq!(before, after);
        assert_eq!(v.iter().filter(|p| p.id() == PanelId("sidebar")).count(), 1);
        let v = with_colors_tab(Vec::new(), ColorsTab::with_store_dir(None));
        assert_eq!(v.len(), 1);
        assert_eq!(
            sidebar_panel().tab_ids(),
            ["nodes", "templates", "colors", "outline"]
        );
    }
}
