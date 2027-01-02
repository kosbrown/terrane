//! Panel `build`: the inspector's Build tab and the build child runner (plan 5 "Build tab",
//! 2.9 "Threads in the app process", 2.10 "GPU memory budget").
//!
//! Owner: A9 (the whole crate). egui only, no wgpu.
//!
//! A build started from the app is a separate `terrane build` process (plan 2.9: "A build
//! started from the app is a separate `terrane-cli build` process with its own pool"). The
//! crate has three parts:
//!
//! - [`BuildPanel`], registered under the panel id `build`: it receives the Build menu's
//!   actions (Build, Cancel build, Plan, Open folder) and, every frame whether its tab is shown
//!   or not ([`terrane_app_core::panel::Panel::tick`]), polls the children and keeps the app's
//!   limits on while a build runs;
//! - [`tab_ui`], the body of the inspector's Build tab (the app installs it as
//!   `InspectorTabs::build`): the profile editor, area and region, estimate and disk check,
//!   notices, and during a build the tile grid, Cancel, Show log and Open folder;
//! - the modules below: [`launch`] (command line, threads, compute and the memory and GPU
//!   budget split), [`child`] (the process and its output), [`progress`] (the JSON lines),
//!   [`editor`] (profiles, saved in the document), [`memory`] (resident memory samples),
//!   [`report`] (the part "Build report" of the tab; the facts are in
//!   `terrane_app_core::debug::build_report`),
//!   [`room`] (the app gives its memory back before a build),
//!   [`variants`] (seed variants, HL15) and [`state`] (what ties them together).
//!
//! Scripts read `/panels/build` (see [`state::BuildState`]) and drag on the area map
//! ([`tab::AREA_MAP_LABEL`]).

pub mod child;
pub mod editor;
pub mod launch;
pub mod memory;
pub mod progress;
pub mod report;
pub mod room;
pub mod state;
pub mod tab;
pub mod variants;

use egui::Ui;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};

pub use state::BuildState;
pub use tab::tab_ui;

/// The panel id the core forwards the Build menu's actions to.
pub const PANEL_ID: PanelId = PanelId("build");

/// The build panel. It draws nothing in its slot (the inspector's Build tab is its face); its
/// state is [`BuildState`] in the shared `Extensions`.
#[derive(Debug, Default)]
pub struct BuildPanel;

impl Panel for BuildPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        "Build"
    }
    /// The status bar slot draws only its first panel, the status bar, so this panel never
    /// takes space or a tab (the same as the Welcome inbox).
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}
    fn tick(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>) {
        let mut st = cx.ext.remove::<BuildState>().unwrap_or_default();
        st.tick(ctx, cx);
        cx.ext.insert(st);
    }
}
