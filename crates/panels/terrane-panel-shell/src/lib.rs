//! Panel `shell` (A11): the shell's dialogs and polish.
//!
//! - [`settings`]: the Settings window (Appearance, Performance, Shortcuts), opened by
//!   Edit > Settings..., Ctrl+, and the status bar's compute chip.
//! - [`help`]: Help > Node guide (and F1 on a selected node), Help > About Terrane, and
//!   Help > Keyboard shortcuts (the Shortcuts page of Settings).
//! - [`issues`]: the Issues popover over the status bar.
//! - [`debug`]: the Debug window (Help > Debug mode).
//! - [`render_sheet`]: the Render sheet (Terrain > Render...), which renders through a Camera
//!   View node.
//!
//! The windows float over the main window and never block it (HIG checklist item 11); each is
//! drawn from its panel's `tick`, registers its controls by label in the `HitRegistry` and a pane
//! of its own for scripts, and reports its state as a script probe. egui only, no wgpu.

pub mod debug;
pub mod frame;
pub mod gpu_tools;
pub mod help;
pub mod issues;
pub mod render_sheet;
pub mod settings;

use terrane_app_core::panel::Panel;

pub use debug::DebugPanel;
pub use help::HelpPanel;
pub use issues::IssuesPopover;
pub use render_sheet::RenderSheet;
pub use settings::SettingsPanel;

/// The panels of this crate, for the app's registration list.
pub fn panels() -> Vec<Box<dyn Panel>> {
    vec![
        Box::new(SettingsPanel::new()),
        Box::new(HelpPanel::new()),
        Box::new(IssuesPopover::default()),
        Box::new(RenderSheet::new()),
        Box::new(DebugPanel::default()),
    ]
}
