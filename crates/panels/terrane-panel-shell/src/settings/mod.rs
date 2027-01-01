//! Settings (plan 4, plan 2.9, plan 2.10; Edit > Settings..., Ctrl+,, the status bar's compute
//! chip): a floating window with three pages, chosen with a segmented control.
//!
//! - **Appearance** ([`appearance`]): Theme, Accent, UI scale, Reduce motion, Increase contrast,
//!   Check for updates at start.
//! - **Performance** ([`performance`]): Threads (Auto or a number, with the detected core
//!   count), Low-priority builds, Compute, GPU adapter (with type and limits), GPU memory budget,
//!   the self-test state of every GPU kernel with "Run self-test", and "Run benchmark".
//! - **Shortcuts** ([`shortcuts`]): every key of the keymap.
//!
//! Every control edits a copy of the preferences; a changed copy goes back as one
//! `Action::SetPrefs`, which applies it (theme, thread pool, compute policy) and saves
//! `prefs.json`. The window is not modal: the terrain stays usable while it is open.

pub mod appearance;
pub mod performance;
pub mod shortcuts;

use egui::{Context, Ui};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::prefs::Prefs;
use terrane_panel_sidebar::statusbar::SettingsPage;
use terrane_ui_kit::press::click_pending;
use terrane_ui_kit::widgets::segmented::Segmented;

use crate::frame::DialogWindow;
use performance::GpuTools;

/// Panel id that receives Edit > Settings... (`dispatch::owner_panel`).
pub const PANEL_ID: PanelId = PanelId("settings");

/// Window title, popover label and pane name.
pub const TITLE: &str = "Settings";
/// Pane name of the window in the `HitRegistry`.
pub const PANE: &str = "settings";
/// HitRegistry label of the page switch.
pub const PAGE_LABEL: &str = "Settings page";

/// Content width of the window in points (room for the adapter limits on one line).
const WINDOW_WIDTH: f32 = 520.0;
/// Largest content height in points before the page scrolls (the Performance page whole at the
/// default 1600 x 1000 window; smaller windows scroll it).
const WINDOW_MAX_HEIGHT: f32 = 760.0;

/// A page of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Appearance,
    Performance,
    Shortcuts,
}

impl Page {
    /// Every page, in the order of the switch.
    pub const ALL: [Page; 3] = [Page::Appearance, Page::Performance, Page::Shortcuts];
    /// The labels of the switch.
    pub const LABELS: [&'static str; 3] = ["Appearance", "Performance", "Shortcuts"];

    /// The page's id (`appearance`, `performance`, `shortcuts`), as `SettingsPage` names it.
    pub const fn id(self) -> &'static str {
        match self {
            Page::Appearance => "appearance",
            Page::Performance => "performance",
            Page::Shortcuts => "shortcuts",
        }
    }

    /// The page with id `id`, if any.
    pub fn from_id(id: &str) -> Option<Page> {
        Page::ALL.into_iter().find(|p| p.id() == id)
    }

    fn index(self) -> usize {
        Page::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
}

/// The Settings window.
#[derive(Default)]
pub struct SettingsPanel {
    open: bool,
    page: Page,
    gpu: GpuTools,
}

impl SettingsPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open on `page` (or on the page shown last).
    pub fn open(&mut self, page: Option<Page>) {
        self.open = true;
        if let Some(p) = page {
            self.page = p;
        }
    }

    /// Whether the window is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The page shown.
    pub fn page(&self) -> Page {
        self.page
    }

    /// Open the window for every Settings action in the inbox, on the page a sender asked for.
    fn take_actions(&mut self, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(PANEL_ID) {
            let Ok(f) = a.into_any().downcast::<Forwarded>() else {
                continue;
            };
            if matches!(f.action, Action::Settings) {
                let asked = cx.ext.remove::<SettingsPage>().and_then(|p| p.0);
                self.open(asked.as_deref().and_then(Page::from_id));
            }
        }
    }

    /// The window's body: the page switch and the page.
    fn body(&mut self, ui: &mut Ui, prefs: &mut Prefs, cx: &mut AppCtx<'_>) {
        let mut index = self.page.index();
        ui.add(Segmented::new(PAGE_LABEL, &mut index, &Page::LABELS));
        self.page = Page::ALL.get(index).copied().unwrap_or_default();
        ui.add_space(4.0);
        match self.page {
            Page::Appearance => {
                appearance::ui(ui, &mut prefs.ui);
                appearance::update_row(ui, &mut prefs.update);
            }
            Page::Performance => self.gpu.page_ui(ui, prefs, cx),
            Page::Shortcuts => shortcuts::ui(ui),
        }
    }

    fn probe(&self, cx: &mut AppCtx<'_>) {
        let p = &cx.app.prefs;
        let value = json!({
            "open": self.open,
            "page": self.page.id(),
            "theme": p.ui.theme,
            "accent": p.ui.accent,
            "scale": p.ui.scale,
            "add_missing": p.ui.add_missing.label(),
            "progress_place": p.ui.progress_place.id(),
            "graph_colors": p.ui.graph_colors.id(),
            "threads": performance::threads_text(p.perf.threads),
            "compute": performance::compute_id(p.perf.compute),
            "low_priority": p.perf.low_priority,
            "gpu_adapter": p.perf.gpu_adapter,
            "gpu_mem_mib": p.perf.gpu_mem_budget,
            "update_at_start": p.update.at_start,
            "gpu": self.gpu.probe(),
        });
        cx.ext
            .get_or_default::<ScriptProbes>()
            .set("settings", value);
    }

    fn window(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        let mut prefs = cx.app.prefs.clone();
        let window = DialogWindow {
            title: TITLE,
            pane: PANE,
            width: WINDOW_WIDTH,
            max_height: WINDOW_MAX_HEIGHT,
            close_on_escape: true,
            centred: false,
        };
        let r = window.show(ctx, |ui| self.body(ui, &mut prefs, cx));
        if prefs != cx.app.prefs {
            cx.app.queue(Action::SetPrefs(Box::new(prefs)));
        }
        if r.closed {
            self.open = false;
        }
    }
}

impl Panel for SettingsPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        TITLE
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    /// Drawn from [`Panel::tick`]: the window floats over every slot.
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}

    fn tick(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        self.take_actions(cx);
        if !click_pending(ctx) && self.gpu.poll(cx) {
            ctx.request_repaint();
        }
        if self.open {
            self.window(ctx, cx);
        }
        if self.gpu.running() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        self.probe(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_round_trip_through_their_ids() {
        for p in Page::ALL {
            assert_eq!(Page::from_id(p.id()), Some(p));
            assert_eq!(Page::LABELS[p.index()].to_lowercase(), p.id());
        }
        assert_eq!(Page::from_id("general"), None);
    }

    #[test]
    fn opening_keeps_the_last_page_unless_one_is_asked_for() {
        let mut s = SettingsPanel::new();
        assert!(!s.is_open());
        s.open(Some(Page::Performance));
        assert!(s.is_open());
        s.open(None);
        assert_eq!(s.page(), Page::Performance);
    }
}
