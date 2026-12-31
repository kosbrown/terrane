//! The preset menu of the Node tab (HL2): a "Presets" button under the node's header opens a
//! menu with the node type's built-in presets, the user's saved presets, and the items
//! **Save as preset...**, **Delete preset...** and **Show folder**. A long list of presets has a
//! scroll bar; the three items stay in view under it.
//!
//! Picking a preset applies it as one undo step ("Apply preset"); parameters the node type no
//! longer has are skipped and named in a warning toast (see `terrane_app_core::presets`). Save
//! and Delete open a sheet: Save asks for the name, Delete asks which saved preset to delete and
//! confirms it, because deleting a file cannot be undone. Show folder opens the type's preset
//! folder in the file manager (made when missing), on an IO thread. Built-in presets are
//! read-only and are not offered for deletion.
//!
//! The listing is read from disk when another node type is shown, when the menu opens and after
//! a save or delete; preset files are small (at most 1 MiB, normally a few KiB).

use std::path::PathBuf;

use egui::{Context, Popup, PopupCloseBehavior, Rect, Ui};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::panel::AppCtx;
use terrane_app_core::presets::{
    Listing, Preset, PresetEntry, PresetError, PresetLibrary, PresetSource, plan_apply,
};
use terrane_core::graph::{NodeDoc, NodeId};
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, metrics};
use terrane_ui_kit::widgets::popup_menu::{MenuItem, PopupMenu, scrolling_rows};
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

use crate::panel::InspectorPanel;

/// The menu button's label and hit label.
pub const MENU_LABEL: &str = "Presets";
/// Menu item that opens the save sheet (docs/names.md "Node actions": Save as preset).
pub const SAVE_ITEM: &str = "Save as preset...";
/// Menu item that opens the delete sheet.
pub const DELETE_ITEM: &str = "Delete preset...";
/// Menu item that opens the preset folder.
pub const FOLDER_ITEM: &str = "Show folder";
/// Hit label of the name field of the save sheet.
pub const NAME_FIELD: &str = "Preset name";
/// Hit label of the preset pop-up of the delete sheet.
pub const DELETE_CHOICE: &str = "Preset to delete";

/// Width of the menu, in points: about 30 characters of body text, and narrower than the
/// inspector's narrowest width.
const MENU_WIDTH: f32 = 220.0;
/// Left inset of a menu heading, in points: the text inset of a `MenuItem` row, so headings line
/// up with the preset names under them.
const MENU_ITEM_INSET: f32 = 8.0;
/// Space above a menu heading, in points (4 px grid, plan 4 "Theme").
const HEADING_GAP: f32 = 4.0;
/// Width of the save and delete sheets, in points.
const SHEET_WIDTH: f32 = 400.0;

/// The preset state of the inspector.
pub(crate) struct PresetsMenu {
    library: PresetLibrary,
    /// The listing of the type shown last: `(type id, listing)`.
    listing: Option<(String, Listing)>,
    save: Option<SaveSheet>,
    delete: Option<DeleteSheet>,
    /// The notice of the last apply that skipped parameters.
    notice: Option<String>,
    /// The folder Show folder opened last.
    shown_folder: Option<PathBuf>,
}

/// The open "Save as preset" sheet.
struct SaveSheet {
    node: NodeId,
    name: String,
    error: Option<String>,
    /// Frames since the sheet opened (the name field takes focus on the second one, after the
    /// sheet has put its first focus on Cancel).
    frames: u32,
}

/// The open "Delete preset" sheet.
struct DeleteSheet {
    type_id: String,
    choice: usize,
    error: Option<String>,
}

/// What was picked in the menu this frame.
enum Pick {
    Apply(PresetEntry),
    Save,
    Delete,
    ShowFolder,
}

impl PresetsMenu {
    /// The menu with user presets in the user's data folder.
    pub(crate) fn new() -> Self {
        Self::with_library(PresetLibrary::for_user())
    }

    pub(crate) fn with_library(library: PresetLibrary) -> Self {
        Self {
            library,
            listing: None,
            save: None,
            delete: None,
            notice: None,
            shown_folder: None,
        }
    }

    /// The listing of `type_id`, read again when `refresh` or when another type was listed.
    fn listing(&mut self, type_id: &str, refresh: bool) -> &Listing {
        let stale = refresh || self.listing.as_ref().is_none_or(|(t, _)| t != type_id);
        if stale {
            self.listing = Some((type_id.to_string(), self.library.list(type_id)));
        }
        &self.listing.get_or_insert_with(Default::default).1
    }

    fn invalidate(&mut self) {
        self.listing = None;
    }
}

impl InspectorPanel {
    /// Use `root` as the user preset folder (`None`: built-in presets only); for tests.
    pub fn with_preset_root(mut self, root: Option<PathBuf>) -> Self {
        self.presets = PresetsMenu::with_library(PresetLibrary::new(root));
        self
    }

    /// The "Presets" button and its menu, for node `id` of type `spec`.
    pub(crate) fn presets_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        spec: &NodeSpec,
        id: NodeId,
        nd: &NodeDoc,
        probe: &mut Value,
    ) {
        let button = ui.add(Button::new(MENU_LABEL).icon(Icon::Star).dense(true));
        let listing = self.presets.listing(spec.type_id, button.clicked()).clone();
        let mut pick = None;
        let user_dir = self.presets.library.type_dir(spec.type_id);
        let popup = Popup::menu(&button)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(MENU_WIDTH);
        let shown = popup.show(|ui| {
            ui.set_min_width(MENU_WIDTH);
            pick = menu_ui(ui, button.rect, &listing, user_dir.is_some());
        });
        if shown.is_some() && pick.is_some() {
            Popup::close_id(ui.ctx(), Popup::default_response_id(&button));
        }
        match pick {
            Some(Pick::Apply(entry)) => self.apply_preset(cx, spec, id, nd, &entry),
            Some(Pick::Save) => self.open_save_sheet(id, spec),
            Some(Pick::Delete) => {
                self.presets.delete = Some(DeleteSheet {
                    type_id: spec.type_id.to_string(),
                    choice: 0,
                    error: None,
                });
            }
            Some(Pick::ShowFolder) => self.show_folder(cx, spec.type_id),
            None => {}
        }
        probe["presets"] = self.presets_probe(&listing);
        ui.add_space(6.0);
    }

    /// Draw an open save or delete sheet (every frame, whatever the tab shows).
    pub(crate) fn preset_sheets(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        self.save_sheet_ui(ctx, cx);
        self.delete_sheet_ui(ctx, cx);
    }

    fn presets_probe(&self, listing: &Listing) -> Value {
        let names = |s: PresetSource| -> Vec<&str> {
            listing.of(s).map(|e| e.preset.name.as_str()).collect()
        };
        let sheet = if self.presets.save.is_some() {
            Some("save")
        } else if self.presets.delete.is_some() {
            Some("delete")
        } else {
            None
        };
        json!({
            "built_in": names(PresetSource::BuiltIn),
            "user": names(PresetSource::User),
            "warnings": listing.warnings,
            "notice": self.presets.notice,
            "sheet": sheet,
            "folder": self.presets.shown_folder.as_ref().map(|p| p.display().to_string()),
        })
    }

    fn apply_preset(
        &mut self,
        cx: &mut AppCtx<'_>,
        spec: &NodeSpec,
        id: NodeId,
        nd: &NodeDoc,
        entry: &PresetEntry,
    ) {
        let name = &entry.preset.name;
        // `nd` has no long tables
        let nodes = &cx.app.doc.project.graph.nodes;
        let stored = nodes.get(&id).map_or(&nd.params, |n| &n.params);
        let plan = match plan_apply(spec, id, stored, &entry.preset) {
            Ok(plan) => plan,
            Err(e) => {
                cx.app.toast(Status::Warning, e.to_string());
                return;
            }
        };
        let notice = plan.notice(name, spec.label);
        if plan.tx.is_empty() && notice.is_none() {
            cx.app.toast(
                Status::Info,
                format!("The parameters already match \u{201c}{name}\u{201d}."),
            );
        }
        if !plan.tx.is_empty() {
            cx.app.history.seal();
            cx.app.queue(Action::Apply(plan.tx));
        }
        if let Some(n) = &notice {
            cx.app.toast(Status::Warning, n.clone());
        }
        self.presets.notice = notice;
    }

    fn open_save_sheet(&mut self, node: NodeId, spec: &NodeSpec) {
        self.presets.save = Some(SaveSheet {
            node,
            name: String::new(),
            error: None,
            frames: 0,
        });
        // the listing is needed to say when a name replaces a saved preset
        self.presets.listing(spec.type_id, true);
    }

    fn show_folder(&mut self, cx: &mut AppCtx<'_>, type_id: &str) {
        let Some(dir) = self.presets.library.type_dir(type_id) else {
            cx.app
                .toast(Status::Warning, PresetError::NoFolder.to_string());
            return;
        };
        if let Err(e) = std::fs::create_dir_all(&dir) {
            cx.app.toast(
                Status::Warning,
                format!("{} could not be made: {e}", dir.display()),
            );
            return;
        }
        self.presets.shown_folder = Some(dir.clone());
        let Some(io) = cx.app.io() else { return };
        // the file manager is started on an IO thread; the app does not wait for it
        drop(io.submit(move || std::process::Command::new("xdg-open").arg(dir).status()));
    }

    fn save_sheet_ui(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        let Some(sheet) = self.presets.save.as_mut() else {
            return;
        };
        let reg = cx.app.registry().clone();
        let node = cx.app.doc.project.graph.nodes.get(&sheet.node).cloned();
        let Some((nd, spec)) = node.and_then(|n| reg.spec(&n.type_id).map(|s| (n, s))) else {
            self.presets.save = None; // the node is gone
            return;
        };
        let replaces = self
            .presets
            .listing
            .as_ref()
            .and_then(|(_, l)| replaced_name(l, &sheet.name));
        let message = format!(
            "Saves the parameters of this {} node under a name, in your presets folder.",
            spec.label
        );
        sheet.frames += 1;
        let response = Sheet::new("inspector-save-preset", "Save as preset")
            .message(message)
            .width(SHEET_WIDTH)
            .button("Cancel", SheetButtonRole::Cancel)
            .button("Save", SheetButtonRole::Default)
            .show(ctx, |ui| save_body(ui, sheet, replaces.as_deref()));
        if response.cancelled {
            self.presets.save = None;
        } else if response.pressed == Some(1) {
            self.save_preset(cx, spec, &nd);
        }
    }

    fn save_preset(&mut self, cx: &mut AppCtx<'_>, spec: &NodeSpec, nd: &NodeDoc) {
        let Some(sheet) = self.presets.save.as_mut() else {
            return;
        };
        let saved = Preset::from_node(&sheet.name, spec, &nd.params)
            .and_then(|p| self.presets.library.save(&p).map(|_| p.name));
        match saved {
            Ok(name) => {
                cx.app.toast(
                    Status::Ok,
                    format!("Saved the preset \u{201c}{name}\u{201d}."),
                );
                self.presets.save = None;
                self.presets.invalidate();
            }
            Err(e) => sheet.error = Some(e.to_string()),
        }
    }

    fn delete_sheet_ui(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        let Some(sheet) = self.presets.delete.as_mut() else {
            return;
        };
        let type_id = sheet.type_id.clone();
        let users: Vec<PresetEntry> = self
            .presets
            .library
            .list(&type_id)
            .of(PresetSource::User)
            .cloned()
            .collect();
        if users.is_empty() {
            self.presets.delete = None;
            return;
        }
        sheet.choice = sheet.choice.min(users.len() - 1);
        let names: Vec<&str> = users.iter().map(|e| e.preset.name.as_str()).collect();
        let response = Sheet::new("inspector-delete-preset", "Delete preset")
            .message("The preset's file is deleted. This cannot be undone.")
            .width(SHEET_WIDTH)
            .button("Cancel", SheetButtonRole::Cancel)
            .button("Delete", SheetButtonRole::Destructive)
            .show(ctx, |ui| delete_body(ui, sheet, &names));
        if response.cancelled {
            self.presets.delete = None;
        } else if response.pressed == Some(1) {
            let entry = &users[sheet.choice];
            match self.presets.library.delete(entry) {
                Ok(()) => {
                    cx.app.toast(
                        Status::Ok,
                        format!("Deleted the preset \u{201c}{}\u{201d}.", entry.preset.name),
                    );
                    self.presets.delete = None;
                    self.presets.invalidate();
                }
                Err(e) => sheet.error = Some(e.to_string()),
            }
        }
    }
}

/// The rows of the menu of a button at `button`; returns what was picked.
fn menu_ui(ui: &mut Ui, button: Rect, listing: &Listing, has_folder: bool) -> Option<Pick> {
    // the separator is not as high as a row
    let items = 4.0 * (metrics::CONTROL_HEIGHT_DENSE + ui.spacing().item_spacing.y);
    let mut pick = scrolling_rows(ui, button, items, |ui| preset_rows(ui, listing));
    controls::separator(ui);
    if ui.add(MenuItem::new(SAVE_ITEM)).clicked() {
        pick = Some(Pick::Save);
    }
    let has_user = listing.of(PresetSource::User).next().is_some();
    if ui
        .add_enabled(has_user, MenuItem::new(DELETE_ITEM).destructive(true))
        .clicked()
    {
        pick = Some(Pick::Delete);
    }
    if ui
        .add_enabled(has_folder, MenuItem::new(FOLDER_ITEM))
        .clicked()
    {
        pick = Some(Pick::ShowFolder);
    }
    pick
}

/// The rows of the presets, under a heading for each source.
fn preset_rows(ui: &mut Ui, listing: &Listing) -> Option<Pick> {
    let mut pick = None;
    let mut any = false;
    for (source, heading) in [
        (PresetSource::BuiltIn, "Built-in"),
        (PresetSource::User, "Saved"),
    ] {
        let mut entries = listing.of(source).peekable();
        if entries.peek().is_none() {
            continue;
        }
        any = true;
        menu_heading(ui, heading);
        for entry in entries {
            let r = ui.add(MenuItem::new(&entry.preset.name));
            if r.gained_focus() {
                r.scroll_to_me(None);
            }
            if r.clicked() {
                pick = Some(Pick::Apply(entry.clone()));
            }
        }
    }
    if !any {
        menu_heading(ui, "No presets yet");
    }
    pick
}

fn menu_heading(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add_space(HEADING_GAP);
    ui.horizontal(|ui| {
        ui.add_space(MENU_ITEM_INSET);
        controls::label(ui, TextRole::Caption.rich(text).color(t.text_secondary));
    });
}

/// The body of the save sheet: the name field, and a line when the name replaces a preset or
/// could not be saved.
fn save_body(ui: &mut Ui, sheet: &mut SaveSheet, replaces: Option<&str>) {
    let t = tokens(ui.ctx());
    ui.label(TextRole::Caption.rich("Name").color(t.text_secondary));
    let field = ui
        .scope(|ui| {
            ui.spacing_mut().text_edit_width = ui.available_width();
            controls::text_field(ui, &mut sheet.name, NAME_FIELD, "Name")
        })
        .inner;
    if sheet.frames == 2 {
        field.request_focus();
    }
    if field.changed() {
        sheet.error = None;
    }
    if let Some(old) = replaces {
        ui.label(
            TextRole::Caption
                .rich(&format!("Replaces the saved preset \u{201c}{old}\u{201d}."))
                .color(t.warn),
        );
    }
    if let Some(e) = &sheet.error {
        ui.add(egui::Label::new(TextRole::Caption.rich(e).color(t.error)).wrap());
    }
}

/// The body of the delete sheet: which saved preset.
fn delete_body(ui: &mut Ui, sheet: &mut DeleteSheet, names: &[&str]) {
    let t = tokens(ui.ctx());
    ui.label(TextRole::Caption.rich("Preset").color(t.text_secondary));
    ui.add(PopupMenu::new(DELETE_CHOICE, &mut sheet.choice, names).width(SHEET_WIDTH));
    if let Some(e) = &sheet.error {
        ui.add(egui::Label::new(TextRole::Caption.rich(e).color(t.error)).wrap());
    }
}

/// The name of the saved preset that a save under `name` replaces (same file name).
fn replaced_name(listing: &Listing, name: &str) -> Option<String> {
    let stem = terrane_app_core::presets::slug(name);
    if stem.is_empty() {
        return None;
    }
    listing
        .of(PresetSource::User)
        .find(|e| terrane_app_core::presets::slug(&e.preset.name) == stem)
        .map(|e| e.preset.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_app_core::presets::PresetLibrary;

    fn listing_with_user(names: &[&str]) -> Listing {
        let dir = tempfile::tempdir().expect("tmp");
        let lib = PresetLibrary::new(Some(dir.path().to_path_buf()));
        let spec = &terrane_pack_trial::blur::SPEC;
        for n in names {
            let p = Preset::from_node(n, spec, &Default::default()).expect("preset");
            lib.save(&p).expect("save");
        }
        lib.list(spec.type_id)
    }

    #[test]
    fn a_name_with_the_same_file_name_replaces_the_saved_preset() {
        let listing = listing_with_user(&["Wide blur"]);
        assert_eq!(
            replaced_name(&listing, "wide  BLUR!").as_deref(),
            Some("Wide blur")
        );
        assert_eq!(replaced_name(&listing, "Narrow"), None);
        assert_eq!(replaced_name(&listing, "!!"), None);
    }

    #[test]
    fn the_listing_is_read_again_for_another_type_or_on_refresh() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut menu = PresetsMenu::with_library(PresetLibrary::new(Some(dir.path().into())));
        assert_eq!(menu.listing("basic.noise", false).entries.len(), 3);
        let spec = &terrane_pack_trial::blur::SPEC;
        assert!(menu.listing(spec.type_id, false).entries.is_empty());
        let p = Preset::from_node("Wide", spec, &Default::default()).expect("preset");
        menu.library.save(&p).expect("save");
        assert!(menu.listing(spec.type_id, false).entries.is_empty());
        assert_eq!(menu.listing(spec.type_id, true).entries.len(), 1);
    }
}
