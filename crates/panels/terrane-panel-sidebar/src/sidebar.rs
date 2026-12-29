//! The sidebar host (plan 4 "Sidebar tabs"): a tab strip and a registry of tabs. A6 registers
//! Nodes, Templates and Outline, and a Colors placeholder that the colour library panel (A10)
//! replaces with [`SidebarPanel::with_tab`]. The selected tab is `AppState::ui.sidebar_tab`, so
//! the Window menu, the command palette and scripts (`window.nodes` ...) choose it.
//!
//! Forwarded actions: Library search (Ctrl+F) and Add node show the Nodes tab and focus its
//! search field.

use egui::Ui;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::widgets::empty_state::EmptyState;

use crate::nodes_tab::NodesTab;
use crate::outline::OutlineTab;
use crate::templates_ui::TemplatesTab;
use crate::util::{tab_button, tab_padding};

/// Panel id of the sidebar (A1 forwards Library search and Add node to it).
pub const PANEL_ID: PanelId = PanelId("sidebar");

/// A tab of the sidebar.
pub trait SidebarTab {
    /// Stable id, also `AppState::ui.sidebar_tab` (`"nodes"`, `"templates"`, `"colors"`,
    /// `"outline"`).
    fn id(&self) -> &'static str;
    /// The tab label (approved names: Nodes, Templates, Colors, Outline).
    fn title(&self) -> &str;
    /// Draw the tab's body.
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>);
    /// The tab was chosen (by a click, an action or a key): put the keyboard focus where the
    /// user starts.
    fn activated(&mut self) {}
    /// Library search (Ctrl+F) while this tab is shown; return true if the tab has a search
    /// field and focused it.
    fn focus_search(&mut self) -> bool {
        false
    }
    /// Set the filters of the tab's list from search words (action `library.filter`).
    fn set_filter(&mut self, _words: &str, _app: &mut AppState) {}
    /// Values for scripts under `/panels/sidebar/<id>/`.
    fn probe(&self) -> serde_json::Value {
        serde_json::Value::Null
    }
}

/// The Colors tab until the colour library panel (A10) registers its own.
pub struct ColorsPlaceholder;

impl SidebarTab for ColorsPlaceholder {
    fn id(&self) -> &'static str {
        "colors"
    }
    fn title(&self) -> &str {
        "Colors"
    }
    fn ui(&mut self, ui: &mut Ui, _cx: &mut AppCtx<'_>) {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            let _ = EmptyState::new(
                Icon::Palette,
                "No colour library yet",
                "Palettes and gradients arrive with the colour library.",
            )
            .show(ui);
        });
    }
}

/// The sidebar panel.
pub struct SidebarPanel {
    tabs: Vec<Box<dyn SidebarTab>>,
    last_tab: Option<&'static str>,
}

impl Default for SidebarPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl SidebarPanel {
    /// Nodes, Templates, Colors (placeholder) and Outline.
    pub fn new() -> Self {
        Self {
            tabs: vec![
                Box::new(NodesTab::new()),
                Box::new(TemplatesTab::default()),
                Box::new(ColorsPlaceholder),
                Box::new(OutlineTab::default()),
            ],
            last_tab: None,
        }
    }

    /// Register a tab: it replaces a tab with the same id, else it goes before Outline.
    pub fn with_tab(mut self, tab: Box<dyn SidebarTab>) -> Self {
        if let Some(i) = self.tabs.iter().position(|t| t.id() == tab.id()) {
            self.tabs[i] = tab;
        } else {
            let at = self
                .tabs
                .iter()
                .position(|t| t.id() == "outline")
                .unwrap_or(self.tabs.len());
            self.tabs.insert(at, tab);
        }
        self
    }

    /// The tab ids in strip order.
    pub fn tab_ids(&self) -> Vec<&'static str> {
        self.tabs.iter().map(|t| t.id()).collect()
    }

    fn index_of(&self, id: &str) -> usize {
        self.tabs.iter().position(|t| t.id() == id).unwrap_or(0)
    }

    /// Run the actions A1 forwarded to the sidebar.
    fn handle_actions(&mut self, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(PANEL_ID) {
            let Ok(f) = a.into_any().downcast::<Forwarded>() else {
                continue;
            };
            if let Action::LibraryFilter(words) = &f.action {
                // the filters are in the Nodes tab, so it must be on the screen
                cx.app.ui.sidebar_visible = true;
                cx.app.ui.sidebar_tab = "nodes";
                let n = self.index_of("nodes");
                if let Some(t) = self.tabs.get_mut(n) {
                    t.set_filter(words, cx.app);
                }
                self.last_tab = Some("nodes");
            }
            if matches!(f.action, Action::LibrarySearch | Action::AddNodeDialog) {
                cx.app.ui.sidebar_visible = true;
                let cur = cx.app.ui.sidebar_tab;
                let i = self.index_of(cur);
                let has_search = self.tabs.get(i).is_some_and(|t| t.id() == cur);
                if !(has_search && self.tabs[i].focus_search()) {
                    cx.app.ui.sidebar_tab = "nodes";
                    let n = self.index_of("nodes");
                    if let Some(t) = self.tabs.get_mut(n) {
                        t.focus_search();
                    }
                    self.last_tab = Some("nodes");
                }
            }
        }
    }
}

impl Panel for SidebarPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        "Library"
    }
    fn slot(&self) -> Slot {
        Slot::Sidebar
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        self.handle_actions(cx);
        // an unknown tab id (a tab that is not registered) falls back to the first tab
        if !self.tabs.iter().any(|t| t.id() == cx.app.ui.sidebar_tab)
            && let Some(t) = self.tabs.first()
        {
            cx.app.ui.sidebar_tab = t.id();
        }
        let mut current = cx.app.ui.sidebar_tab;
        let titles: Vec<&str> = self.tabs.iter().map(|t| t.title()).collect();
        let pad = tab_padding(ui, &titles, ui.available_width(), 2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for t in &self.tabs {
                if tab_button(ui, t.title(), t.id() == current, pad).clicked() {
                    current = t.id();
                }
            }
        });
        cx.app.ui.sidebar_tab = current;
        if self.last_tab != Some(current) {
            let i = self.index_of(current);
            if self.last_tab.is_some() {
                self.tabs[i].activated();
            }
            self.last_tab = Some(current);
        }
        ui.add_space(8.0);
        let i = self.index_of(current);
        if let Some(tab) = self.tabs.get_mut(i) {
            tab.ui(ui, cx);
        }
        let mut probe = serde_json::Map::new();
        probe.insert("tab".into(), current.into());
        probe.insert(
            "tabs".into(),
            serde_json::Value::from(
                self.tabs
                    .iter()
                    .map(|t| t.title().to_string())
                    .collect::<Vec<_>>(),
            ),
        );
        for t in &self.tabs {
            let v = t.probe();
            if !v.is_null() {
                probe.insert(t.id().into(), v);
            }
        }
        cx.ext
            .get_or_default::<ScriptProbes>()
            .set("sidebar", serde_json::Value::Object(probe));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(&'static str);
    impl SidebarTab for Fake {
        fn id(&self) -> &'static str {
            self.0
        }
        fn title(&self) -> &str {
            "Fake"
        }
        fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}
    }

    #[test]
    fn tabs_register_in_order_and_replace_by_id() {
        let s = SidebarPanel::new();
        assert_eq!(s.tab_ids(), ["nodes", "templates", "colors", "outline"]);
        let s = s.with_tab(Box::new(Fake("colors")));
        assert_eq!(s.tab_ids(), ["nodes", "templates", "colors", "outline"]);
        assert_eq!(s.tabs[2].title(), "Fake");
        let s = s.with_tab(Box::new(Fake("extra")));
        assert_eq!(
            s.tab_ids(),
            ["nodes", "templates", "colors", "extra", "outline"]
        );
        assert_eq!(s.index_of("missing"), 0);
        assert_eq!(s.id(), PANEL_ID);
        assert_eq!(s.slot(), Slot::Sidebar);
        assert_eq!(s.title(), "Library");
        let mut f = Fake("x");
        assert!(!f.focus_search());
        f.activated();
        assert!(f.probe().is_null());
        assert_eq!(ColorsPlaceholder.title(), "Colors");
    }
}
