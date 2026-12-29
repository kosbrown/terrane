//! Panel `sidebar`: sidebar, toolbar, status bar and welcome.
//!
//! Owner: A6 (the whole crate). egui only, no wgpu.
//!
//! - [`SidebarPanel`]: the sidebar host with its tab registry ([`SidebarTab`]): Nodes (node
//!   library with search, favourites, recents and a help card), Templates, Colors (placeholder
//!   until the colour library registers its tab) and Outline.
//! - [`ToolbarPanel`]: the toolbar with labels and the overflow menu.
//! - [`StatusBarPanel`]: the status bar with the compute chip and the keys of the focused pane;
//!   it hosts the window overlays: the Welcome sheet, the guided tutorial and file drop, and it
//!   decides about the About window of the start ([`about_start`]).
//! - [`WelcomeInbox`]: the panel id `welcome` that Help > Welcome is forwarded to.
//! - [`TutorialInbox`]: the panel id `tutorial` of Help > Tutorials... and the tutorial
//!   actions; the guided tutorial itself is drawn by the overlays ([`tutorial_card`]).
//! - [`ImportFlowPanel`]: the panel id `import`, the Import heightmap command (file browser,
//!   new-or-add sheet, starter document).
//! - [`GenerateFlowPanel`]: the panel id `generate`, Generate heightmap (its sheet, the
//!   generated document or chain) and Save as heightmap.
//! - [`ExportColorPanel`]: the panel id `export_color`, Export color image (its sheet, the save
//!   browser and the export on a worker thread).
//!
//! Hosts put these panels in place of the A0 shell's toolbar, sidebar and status bar with
//! [`with_shell`] (or take them all from [`panels`]).

pub mod about_start;
pub mod coach;
pub mod drop;
pub mod export_color;
pub mod generate_flow;
pub mod guide_page;
pub mod import_flow;
pub mod library;
pub mod library_filter;
pub mod map_card;
pub mod nodes_tab;
pub mod outline;
pub mod overlays;
pub mod sidebar;
pub mod splash;
pub mod statusbar;
pub mod templates;
pub mod templates_ui;
pub mod toolbar;
pub mod tour_card;
pub mod tour_list;
pub mod tutorial_card;
pub mod tutorial_facts;
pub mod tutorial_reveal;
pub mod tutorials_window;
pub mod util;
pub mod welcome;

use terrane_app_core::panel::Panel;

pub use export_color::ExportColorPanel;
pub use generate_flow::GenerateFlowPanel;
pub use import_flow::ImportFlowPanel;
pub use sidebar::{SidebarPanel, SidebarTab};
pub use statusbar::{StatusBarPanel, TutorialInbox, WelcomeInbox};
pub use toolbar::ToolbarPanel;

/// The panels of this crate: toolbar, sidebar, status bar, the Welcome inbox, the import,
/// generate and export controllers.
pub fn panels() -> Vec<Box<dyn Panel>> {
    vec![
        Box::new(ToolbarPanel::new()),
        Box::new(SidebarPanel::new()),
        Box::new(StatusBarPanel::new()),
        Box::new(WelcomeInbox),
        Box::new(TutorialInbox),
        Box::new(ImportFlowPanel::new()),
        Box::new(GenerateFlowPanel::new()),
        Box::new(ExportColorPanel::new()),
    ]
}

/// `panels` with this crate's toolbar, sidebar and status bar in place of the panels with the
/// same ids (the A0 shell's look-alikes), keeping the order; the Welcome inbox, the import
/// and the generate controllers are added after them. Panels this crate does not provide are
/// kept as they are.
pub fn with_shell(panels: Vec<Box<dyn Panel>>) -> Vec<Box<dyn Panel>> {
    let mut mine = self::panels();
    let mut out: Vec<Box<dyn Panel>> = Vec::with_capacity(panels.len() + 1);
    for p in panels {
        match mine.iter().position(|m| m.id() == p.id()) {
            Some(i) => out.push(mine.remove(i)),
            None => out.push(p),
        }
    }
    out.extend(mine);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_app_core::core::shell_panels;
    use terrane_app_core::panel::PanelId;

    #[test]
    fn the_shell_panels_are_replaced_in_place() {
        let ids = |v: &[Box<dyn Panel>]| v.iter().map(|p| p.id()).collect::<Vec<_>>();
        let shell = shell_panels();
        let before = ids(&shell);
        let v = with_shell(shell);
        let after = ids(&v);
        assert_eq!(after.len(), before.len() + 5);
        assert_eq!(&after[..before.len()], &before[..]);
        assert_eq!(
            &after[before.len()..],
            &[
                PanelId("welcome"),
                PanelId("tutorial"),
                PanelId("import"),
                PanelId("generate"),
                PanelId("export_color")
            ]
        );
        let side = v.iter().find(|p| p.id() == PanelId("sidebar")).unwrap();
        assert_eq!(side.title(), "Library");
        assert_eq!(ids(&panels()).len(), 8);
        // no shell: everything of this crate is added
        assert_eq!(ids(&with_shell(Vec::new())).len(), 8);
    }
}
