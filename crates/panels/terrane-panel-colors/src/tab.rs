//! The Colors tab of the sidebar (plan 4): search, tag chips, a virtualised grid of palettes
//! (or their gradients, or their swatches), Find Similar, copy and paste of hex lists, the
//! palette context menu (Apply, Find similar, Copy, Edit, Duplicate, Delete), drag to a node or
//! to a Palette or Gradient setting, the Palette Editor and New from Image sheets.
//!
//! Keyboard: Ctrl+F focuses the search. With the search or the list active, Up and Down move
//! the selection, Enter applies the selected palette to the selected node, Ctrl+C copies the
//! palette as hex colours and Ctrl+V turns copied hex colours into a new palette. With the list
//! active, Delete deletes a palette of yours and Escape leaves Find Similar. Every change is one
//! undo step.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Instant;

use egui::{
    Color32, CornerRadius, Event, Frame, Key, Margin, Modifiers, Rect, Response, Sense, Stroke,
    StrokeKind, Ui, pos2, vec2,
};
use terrane_app_core::action::Action;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::AppState;
use terrane_color::{Library, Palette, Rgba, Swatch};
use terrane_core::eval::threads::IoTicket;
use terrane_core::graph::NodeId;
use terrane_core::params::ParamKind;
use terrane_panel_sidebar::SidebarTab;
use terrane_panel_sidebar::util::{caption, note};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::pace;
use terrane_ui_kit::theme::controls::{Button, focus_ring};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, Tokens, metrics};
use terrane_ui_kit::widgets::color_well::paint_swatch;
use terrane_ui_kit::widgets::context_menu::context_menu;
use terrane_ui_kit::widgets::gradient_editor::ColorDrop;
use terrane_ui_kit::widgets::search_field::SearchField;
use terrane_ui_kit::widgets::segmented::Segmented;

use crate::draw::{paint_ramp, paint_strip};
use crate::editor::{EditorOutcome, PaletteEditor};
use crate::hex::{format_hex_list, gradient_of, palette_colors, parse_hex_list};
use crate::image_sheet::{ImageOutcome, ImageSheet};
use crate::model::{
    CHIPS, Catalog, Filter, MINE, apply_plan, is_user, new_id, new_name, palettes_in_use,
};
use crate::store::{self, UserStore};

/// The tab id (`AppState::ui.sidebar_tab`).
pub const TAB_ID: &str = "colors";
/// HitRegistry label of the search field.
pub const SEARCH_LABEL: &str = "Find a palette";
/// The views of the list.
pub const VIEWS: [&str; 3] = ["Palettes", "Gradients", "Swatches"];
/// Height of one palette cell (strip, name, padding).
pub const CELL_H: f32 = 44.0;
/// Narrowest palette cell; a wide sidebar shows several columns.
pub const CELL_MIN_W: f32 = 200.0;
/// Side of a swatch cell and the gap between them.
pub const SWATCH: f32 = 24.0;
const SWATCH_GAP: f32 = 2.0;

/// What a drag carries.
#[derive(Clone, Debug, PartialEq)]
enum DragItem {
    Palette(usize),
    Swatch(usize, Rgba),
}

/// What happened in the list this frame (applied after drawing).
#[derive(Clone, Debug, PartialEq)]
enum Ev {
    Select(usize),
    Apply(usize),
    Edit(usize),
    Similar(usize),
    Copy(usize),
    Duplicate(usize),
    Delete(usize),
    Drag(DragItem),
}

/// The Colors tab.
pub struct ColorsTab {
    store_dir: Option<PathBuf>,
    builtin: Option<Library>,
    builtin_job: Option<IoTicket<Result<Library, String>>>,
    load_error: Option<String>,
    user_job: Option<IoTicket<Result<Vec<Palette>, String>>>,
    user_loaded: bool,
    /// The file could not be read: keep it as it is (nothing is written this session).
    save_blocked: bool,
    save_job: Option<IoTicket<Result<(), String>>>,
    store: UserStore,
    catalog: Catalog,
    catalog_of: Option<u64>,
    filter: Filter,
    view: usize,
    shown: Vec<usize>,
    shown_key: Option<(Filter, u64)>,
    swatches: Vec<(usize, Rgba)>,
    swatches_key: Option<(Filter, u64)>,
    selected: Option<String>,
    pending_select: Option<String>,
    in_use: BTreeSet<String>,
    in_use_rev: Option<u64>,
    focus: bool,
    search_focused: bool,
    list_active: bool,
    row_focused: bool,
    scroll_to_selected: bool,
    list_rect: Rect,
    tab_rect: Rect,
    scroll: f32,
    drag: Option<DragItem>,
    editor: Option<PaletteEditor>,
    image: Option<ImageSheet>,
    last_applied: Option<String>,
    clipboard_colors: usize,
    footer_h: f32,
    frame_ms: f32,
    drawn: usize,
}

impl Default for ColorsTab {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorsTab {
    /// The tab with the user palettes under `$XDG_DATA_HOME/terrane/palettes/`.
    pub fn new() -> Self {
        Self::with_store_dir(store::default_dir())
    }

    /// The tab with the user palettes in `dir` (`None`: kept for this session only).
    pub fn with_store_dir(dir: Option<PathBuf>) -> Self {
        Self {
            store_dir: dir,
            builtin: None,
            builtin_job: None,
            load_error: None,
            user_job: None,
            user_loaded: false,
            save_blocked: false,
            save_job: None,
            store: UserStore::new(),
            catalog: Catalog::default(),
            catalog_of: None,
            filter: Filter::default(),
            view: 0,
            shown: Vec::new(),
            shown_key: None,
            swatches: Vec::new(),
            swatches_key: None,
            selected: None,
            pending_select: None,
            in_use: BTreeSet::new(),
            in_use_rev: None,
            focus: false,
            search_focused: false,
            list_active: false,
            row_focused: false,
            scroll_to_selected: false,
            list_rect: Rect::NOTHING,
            tab_rect: Rect::NOTHING,
            scroll: 0.0,
            drag: None,
            editor: None,
            image: None,
            last_applied: None,
            clipboard_colors: 0,
            footer_h: 120.0,
            frame_ms: 0.0,
            drawn: 0,
        }
    }

    /// The catalog (user palettes, then the built-in ones); empty until loaded.
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// True once the built-in library is loaded.
    pub fn loaded(&self) -> bool {
        self.builtin.is_some()
    }

    fn selected_index(&self) -> Option<usize> {
        self.selected
            .as_deref()
            .and_then(|id| self.catalog.index_of(id))
    }

    /// Start loading, poll the jobs, keep the user store in step with the document.
    fn background(&mut self, app: &mut AppState) {
        if self.builtin.is_none()
            && self.builtin_job.is_none()
            && self.load_error.is_none()
            && let Some(io) = app.io()
        {
            self.builtin_job = Some(io.submit(|| Library::builtin().map_err(|e| e.to_string())));
        }
        if let Some(j) = self.builtin_job.take() {
            match j.try_take() {
                None => self.builtin_job = Some(j),
                Some(Ok(Ok(lib))) => self.builtin = Some(lib),
                Some(Ok(Err(e))) => self.load_error = Some(e),
                Some(Err(e)) => self.load_error = Some(e.to_string()),
            }
        }
        if !self.user_loaded && self.user_job.is_none() {
            match self.store_dir.clone() {
                Some(dir) => {
                    if let Some(io) = app.io() {
                        self.user_job = Some(io.submit(move || store::load(&dir)));
                    }
                }
                None => self.user_loaded = true,
            }
        }
        if let Some(j) = self.user_job.take() {
            match j.try_take() {
                None => self.user_job = Some(j),
                Some(r) => {
                    self.user_loaded = true;
                    match r.map_err(|e| e.to_string()).and_then(|r| r) {
                        Ok(ps) => self.store.merge_loaded(ps),
                        Err(e) => {
                            self.save_blocked = true;
                            app.toast(
                                Status::Warning,
                                format!(
                                    "Your palettes could not be read ({e}). New palettes are kept for this session only."
                                ),
                            );
                        }
                    }
                }
            }
        }
        if let Some(j) = self.save_job.take() {
            match j.try_take() {
                None => self.save_job = Some(j),
                Some(Ok(Ok(()))) => {}
                Some(Ok(Err(e))) => {
                    app.toast(Status::Error, format!("Cannot save your palettes: {e}"))
                }
                Some(Err(e)) => app.toast(Status::Error, format!("Cannot save your palettes: {e}")),
            }
        }
        self.store.sync(&app.doc.palettes, app.doc.revision());
        if self.store.dirty && self.user_loaded && self.save_job.is_none() {
            self.store.dirty = false;
            if let (Some(dir), false) = (self.store_dir.clone(), self.save_blocked) {
                let ps = self.store.palettes().to_vec();
                if let Some(io) = app.io() {
                    self.save_job = Some(io.submit(move || store::save(&dir, &ps)));
                }
            }
        }
        if let Some(b) = &self.builtin
            && self.catalog_of != Some(self.store.generation)
        {
            self.catalog.set_user(self.store.palettes(), b);
            self.catalog_of = Some(self.store.generation);
        }
        if let Some(id) = self.pending_select.clone()
            && self.catalog.index_of(&id).is_some()
        {
            self.selected = Some(id);
            self.pending_select = None;
            self.scroll_to_selected = true;
        }
        if self.in_use_rev != Some(app.doc.revision()) {
            self.in_use = palettes_in_use(&app.doc.project.graph);
            self.in_use_rev = Some(app.doc.revision());
        }
        let key = (self.filter.clone(), self.catalog.generation);
        if self.shown_key.as_ref() != Some(&key) {
            self.shown = self.filter.apply(&self.catalog);
            self.shown_key = Some(key);
        }
        if self.view == 2 {
            let key = (self.filter.clone(), self.catalog.generation);
            if self.swatches_key.as_ref() != Some(&key) {
                self.swatches = self
                    .shown
                    .iter()
                    .filter_map(|&i| self.catalog.get(i).map(|p| (i, p)))
                    .flat_map(|(i, p)| palette_colors(p).into_iter().map(move |c| (i, c)))
                    .collect();
                self.swatches_key = Some(key);
            }
        }
    }

    // ---- actions -------------------------------------------------------------------------

    fn apply(&mut self, app: &mut AppState, i: usize) {
        let Some(node) = app.selection.primary() else {
            app.toast(
                Status::Info,
                "Select a node first, then apply the palette.".to_string(),
            );
            return;
        };
        self.apply_to(app, i, node);
    }

    fn apply_to(&mut self, app: &mut AppState, i: usize, node: NodeId) {
        let Some(p) = self.catalog.get(i) else {
            return;
        };
        let builtin = !self.catalog.is_user_index(i);
        let reg = app.registry().clone();
        match apply_plan(&app.doc.project.graph, &reg, node, p, builtin) {
            Ok(tx) => {
                self.last_applied = Some(p.id.clone());
                self.selected = Some(p.id.clone());
                app.history.seal();
                app.queue(Action::Apply(tx));
            }
            Err(e) => app.toast(Status::Warning, e),
        }
    }

    fn taken(&self, id: &str) -> bool {
        self.catalog.by_id(id).is_some() || self.store.get(id).is_some()
    }

    /// Add `p` as one undo step and select it once it is in the catalog.
    fn put_new(&mut self, app: &mut AppState, p: Palette, label: String) {
        self.pending_select = Some(p.id.clone());
        // a filter that hides the new palette is cleared
        self.filter.similar_to = None;
        if !self.filter.query.is_empty() || (self.filter.chip != 0 && self.filter.chip != MINE) {
            self.filter = Filter::default();
        }
        app.history.seal();
        let mut tx = Transaction::new(label);
        tx.push(Edit::PutPalette(p));
        app.queue(Action::Apply(tx));
    }

    /// A new palette from hex colours.
    fn paste_colors(&mut self, app: &mut AppState, colors: Vec<Rgba>) {
        let Some(g) = gradient_of(&colors) else {
            return;
        };
        let name = new_name("Pasted colors", &self.catalog);
        let id = new_id(&name, |s| self.taken(s));
        let mut p = Palette::new(id, name, g);
        p.swatches = colors.into_iter().map(Swatch::new).collect();
        p.tags = vec!["pasted".into()];
        self.put_new(app, p, "Paste palette".into());
    }

    fn copy(&mut self, app: &mut AppState, i: usize) {
        let Some(p) = self.catalog.get(i) else {
            return;
        };
        let colors = palette_colors(p);
        self.clipboard_colors = colors.len();
        app.clipboard = Some(format_hex_list(&colors));
        app.toast(
            Status::Ok,
            format!("Copied {} colours of {}.", colors.len(), p.name),
        );
    }

    fn duplicate(&mut self, app: &mut AppState, i: usize) {
        let Some(p) = self.catalog.get(i) else {
            return;
        };
        let mut q = p.clone();
        q.name = new_name(&format!("{} copy", p.name), &self.catalog);
        q.id = new_id(&q.name, |s| self.taken(s));
        q.source = terrane_color::PaletteSource::User;
        q.tags.retain(|t| t != "curated" && t != "generated");
        let label = format!("Duplicate palette {}", p.name);
        self.put_new(app, q, label);
    }

    fn delete(&mut self, app: &mut AppState, i: usize) {
        let Some(p) = self.catalog.get(i).cloned() else {
            return;
        };
        if !self.catalog.is_user_index(i) {
            app.toast(
                Status::Info,
                format!(
                    "{} is a built-in palette; only your own palettes can be deleted.",
                    p.name
                ),
            );
            return;
        }
        if app.doc.palettes.get(&p.id).is_none() {
            // a palette from an earlier session: put it in the document first, so the delete
            // is an edit that undoes
            let _ = app.doc.palettes.upsert(p.clone());
            self.store.mark_seen(&p);
        }
        // the next palette in the list keeps the selection
        let pos = self.shown.iter().position(|&k| k == i);
        self.selected = pos
            .and_then(|k| {
                self.shown
                    .get(k + 1)
                    .or_else(|| k.checked_sub(1).and_then(|k| self.shown.get(k)))
            })
            .and_then(|&k| self.catalog.get(k))
            .map(|q| q.id.clone());
        if self.filter.similar_to.as_deref() == Some(p.id.as_str()) {
            self.filter.similar_to = None;
        }
        app.history.seal();
        let mut tx = Transaction::new(format!("Delete palette {}", p.name));
        tx.push(Edit::RemovePalette(p.id.clone()));
        app.queue(Action::Apply(tx));
    }

    fn edit(&mut self, i: usize) {
        let Some(p) = self.catalog.get(i) else {
            return;
        };
        let user = self.catalog.is_user_index(i) && is_user(p);
        let id = new_id(&p.name, |s| self.taken(s));
        self.editor = Some(PaletteEditor::open(p, user, id));
    }

    fn open_image(&mut self) {
        let id = new_id("picture colours", |s| self.taken(s));
        self.image = Some(ImageSheet::new(id));
    }

    fn similar(&mut self, i: usize) {
        if let Some(p) = self.catalog.get(i) {
            self.filter.similar_to = Some(p.id.clone());
            self.selected = Some(p.id.clone());
            self.scroll = 0.0;
            self.scroll_to_selected = true;
        }
    }

    fn run(&mut self, app: &mut AppState, ev: Ev) {
        match ev {
            Ev::Select(i) => {
                self.selected = self.catalog.get(i).map(|p| p.id.clone());
                self.list_active = true;
            }
            Ev::Apply(i) => self.apply(app, i),
            Ev::Edit(i) => self.edit(i),
            Ev::Similar(i) => self.similar(i),
            Ev::Copy(i) => self.copy(app, i),
            Ev::Duplicate(i) => self.duplicate(app, i),
            Ev::Delete(i) => self.delete(app, i),
            Ev::Drag(d) => {
                let (DragItem::Palette(i) | DragItem::Swatch(i, _)) = &d;
                self.selected = self.catalog.get(*i).map(|p| p.id.clone());
                self.drag = Some(d);
            }
        }
    }

    // ---- keyboard and clipboard ----------------------------------------------------------

    /// Copy, paste and the list keys, before anything is drawn (a pasted hex list must not
    /// reach the search field; the global Copy / Paste / Delete actions are taken back).
    fn keys(&mut self, ui: &mut Ui, app: &mut AppState) {
        if self.editor.is_some() || self.image.is_some() {
            return;
        }
        let ctx = ui.ctx().clone();
        let typing = ctx.egui_wants_keyboard_input() && !self.search_focused && !self.row_focused;
        let hover = ctx.pointer_hover_pos();
        let pointer_in = hover.is_some_and(|p| self.tab_rect.contains(p));
        if ctx.input(|i| i.pointer.any_pressed()) {
            let p = ctx.input(|i| i.pointer.interact_pos());
            if !p.is_some_and(|p| self.list_rect.contains(p)) {
                self.list_active = false;
            }
        }
        let engaged = self.search_focused || self.list_active || pointer_in;
        if !engaged || typing {
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        let mut taken: Vec<&'static str> = Vec::new();
        for e in &events {
            match e {
                Event::Paste(text) => match parse_hex_list(text, 2) {
                    Some(colors) => {
                        self.paste_colors(app, colors);
                        taken.push("edit.paste");
                        ctx.input_mut(|i| i.events.retain(|e| !matches!(e, Event::Paste(_))));
                    }
                    None if !self.search_focused => {
                        taken.push("edit.paste");
                        app.toast(
                            Status::Info,
                            "The clipboard holds no colours. Copy a list like #2f4a2a #8a7f6a #f2f4f7."
                                .to_string(),
                        );
                    }
                    None => {}
                },
                Event::Copy | Event::Cut if !self.search_focused => {
                    if let Some(i) = self.selected_index() {
                        self.copy(app, i);
                    }
                    taken.extend(["edit.copy", "edit.cut"]);
                }
                _ => {}
            }
        }
        // list keys
        let n = match self.view {
            2 => self.swatches.len(),
            _ => self.shown.len(),
        };
        let cols = self.columns(self.list_rect.width().max(1.0));
        let mut step: i64 = 0;
        let mut enter = false;
        let mut delete = false;
        let mut escape = false;
        // the pointer over the tab is enough for copy and paste; the keys need the search or
        // the list
        let keyboard = self.search_focused || self.list_active || self.row_focused;
        ui.input_mut(|i| {
            if !keyboard {
                return;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                step += cols as i64;
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                step -= cols as i64;
            }
            if self.list_active {
                if i.consume_key(Modifiers::NONE, Key::ArrowRight) {
                    step += 1;
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowLeft) {
                    step -= 1;
                }
                delete = i.key_pressed(Key::Delete);
                escape = i.key_pressed(Key::Escape);
            }
            enter = i.key_pressed(Key::Enter);
        });
        if step != 0 && n > 0 && self.view != 2 {
            let cur = self
                .selected_index()
                .and_then(|i| self.shown.iter().position(|&k| k == i));
            let next = match cur {
                None => 0,
                Some(c) => (c as i64 + step).clamp(0, n as i64 - 1) as usize,
            };
            self.selected = self.catalog.get(self.shown[next]).map(|p| p.id.clone());
            self.scroll_to_selected = true;
        }
        if enter && let Some(i) = self.selected_index() {
            self.apply(app, i);
        }
        if delete {
            taken.push("edit.delete");
            if let Some(i) = self.selected_index() {
                self.delete(app, i);
            }
        }
        if escape && self.filter.similar_to.is_some() {
            self.filter.similar_to = None;
            taken.push("edit.escape");
            self.scroll_to_selected = true;
        }
        if !taken.is_empty() {
            let q = app.take_queue();
            for a in q {
                if !taken.contains(&a.id()) {
                    app.queue(a);
                }
            }
        }
    }

    // ---- drawing -------------------------------------------------------------------------

    fn columns(&self, w: f32) -> usize {
        match self.view {
            2 => (((w + SWATCH_GAP) / (SWATCH + SWATCH_GAP)).floor() as usize).max(1),
            _ => ((w / CELL_MIN_W).floor() as usize).max(1),
        }
    }

    fn header(&mut self, ui: &mut Ui, t: &Tokens) {
        caption(ui, "Search");
        let before = self.filter.query.clone();
        let r = ui.add(SearchField::new(&mut self.filter.query, SEARCH_LABEL).label(SEARCH_LABEL));
        if self.filter.query != before {
            self.filter.similar_to = None;
            self.scroll = 0.0;
        }
        if self.focus {
            r.request_focus();
            self.focus = false;
        }
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        if enter && r.lost_focus() {
            // a single-line field gives up focus on Enter (which applied): take it back
            r.request_focus();
        }
        self.search_focused = r.has_focus() || (enter && r.lost_focus());
        if self.search_focused {
            self.list_active = false;
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (k, c) in CHIPS.iter().enumerate() {
                let on = self.filter.chip == k && self.filter.similar_to.is_none();
                if ui
                    .add(Button::new(c.label).dense(true).selected(on))
                    .on_hover_text(chip_help(k))
                    .clicked()
                {
                    self.filter.chip = k;
                    self.filter.similar_to = None;
                    self.scroll = 0.0;
                }
            }
        });
        ui.add_space(6.0);
        ui.add(Segmented::new("Show", &mut self.view, &VIEWS));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let text = match &self.filter.similar_to {
                Some(id) => format!(
                    "{} similar to {}",
                    self.shown.len(),
                    self.catalog
                        .by_id(id)
                        .map_or(id.as_str(), |p| p.name.as_str())
                ),
                None if self.view == 2 => format!(
                    "{} swatches in {} palettes",
                    thousands(self.swatches.len()),
                    thousands(self.shown.len())
                ),
                None => format!(
                    "{} of {} palettes",
                    thousands(self.shown.len()),
                    thousands(self.catalog.len())
                ),
            };
            let r = ui.label(TextRole::Caption.rich(&text).color(t.text_secondary));
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response("Palette count", HitRole::Label, &r).with_value(text),
            );
            if self.filter.similar_to.is_some() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(Button::new("Show all").dense(true)).clicked() {
                        self.filter.similar_to = None;
                        self.scroll_to_selected = true;
                    }
                });
            }
        });
        ui.add_space(4.0);
    }

    fn list(&mut self, ui: &mut Ui, t: &Tokens) -> Vec<Ev> {
        let mut evs = Vec::new();
        let list_h = (ui.available_height() - self.footer_h).max(80.0);
        let w = ui.available_width();
        let cols = self.columns(w);
        let n = if self.view == 2 {
            self.swatches.len()
        } else {
            self.shown.len()
        };
        let rows = n.div_ceil(cols);
        let row_h = if self.view == 2 {
            SWATCH + SWATCH_GAP
        } else {
            CELL_H
        };
        let mut sa = egui::ScrollArea::vertical()
            .id_salt("colors-list")
            .max_height(list_h)
            .min_scrolled_height(list_h)
            .auto_shrink([false, false]);
        if self.scroll_to_selected {
            self.scroll_to_selected = false;
            let sel = self.selected_index();
            let pos = match self.view {
                2 => sel.and_then(|s| self.swatches.iter().position(|(i, _)| *i == s)),
                _ => sel.and_then(|s| self.shown.iter().position(|&k| k == s)),
            };
            if let Some(k) = pos {
                let y = (k / cols) as f32 * row_h;
                if y < self.scroll || y + row_h > self.scroll + list_h {
                    self.scroll = (y - (list_h - row_h) * 0.5).max(0.0);
                }
            }
            sa = sa.vertical_scroll_offset(self.scroll);
        }
        let mut drawn = 0usize;
        let mut first = 0usize;
        let out = sa.show_rows(ui, row_h, rows, |ui, range| {
            first = range.start * cols;
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for r in range {
                let (row_rect, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                for c in 0..cols {
                    let k = r * cols + c;
                    if k >= n {
                        break;
                    }
                    drawn += 1;
                    if self.view == 2 {
                        let rect = Rect::from_min_size(
                            pos2(
                                row_rect.left() + c as f32 * (SWATCH + SWATCH_GAP),
                                row_rect.top(),
                            ),
                            vec2(SWATCH, SWATCH),
                        );
                        let (i, col) = self.swatches[k];
                        self.swatch_cell(ui, t, rect, k, i, col, &mut evs);
                    } else {
                        let cw = w / cols as f32;
                        let rect = Rect::from_min_size(
                            pos2(row_rect.left() + c as f32 * cw, row_rect.top()),
                            vec2(cw, CELL_H),
                        )
                        .shrink2(vec2(if cols > 1 { 2.0 } else { 0.0 }, 1.0));
                        let i = self.shown[k];
                        self.palette_cell(ui, t, rect, i, &mut evs);
                    }
                }
            }
            if n == 0 {
                ui.add_space(8.0);
                note(
                    ui,
                    "No palette matches. Try another word or chip, or clear the search.",
                );
            }
        });
        self.drawn = drawn;
        // a focused cell is not a text field: the list keys work while it has focus
        let focused = ui.ctx().memory(|m| m.focused());
        self.row_focused = focused.is_some_and(|f| {
            out.inner_rect.is_positive()
                && (0..n).skip(first).take(drawn).any(|k| {
                    if self.view == 2 {
                        self.swatches
                            .get(k)
                            .is_some_and(|(i, _)| cell_id(2, *i, k) == f)
                    } else {
                        self.shown
                            .get(k)
                            .is_some_and(|&i| cell_id(self.view, i, 0) == f)
                    }
                })
        });
        self.scroll = out.state.clamped_offset().y;
        self.list_rect = out.inner_rect;
        evs
    }

    fn palette_cell(&self, ui: &mut Ui, t: &Tokens, rect: Rect, i: usize, evs: &mut Vec<Ev>) {
        let Some(p) = self.catalog.get(i) else {
            return;
        };
        let id = cell_id(self.view, i, 0);
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let selected = self.selected.as_deref() == Some(p.id.as_str());
        let user = self.catalog.is_user_index(i);
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, p.name.as_str())
        });
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let fill = if selected {
                t.tint_over(t.panel)
            } else if resp.hovered() {
                t.row_hover
            } else {
                Color32::TRANSPARENT
            };
            painter.rect_filled(rect, CornerRadius::same(metrics::RADIUS_CONTROL), fill);
            if selected {
                painter.rect_stroke(
                    rect,
                    CornerRadius::same(metrics::RADIUS_CONTROL),
                    Stroke::new(metrics::BORDER, t.accent),
                    StrokeKind::Inside,
                );
            }
            let strip =
                Rect::from_min_size(rect.min + vec2(6.0, 5.0), vec2(rect.width() - 12.0, 14.0));
            if self.view == 1 {
                paint_ramp(painter, strip, p, t.separator);
            } else {
                paint_strip(painter, strip, p, t.separator);
            }
            let in_use = self.in_use.contains(&p.id);
            let trailing = if in_use {
                Some(("In use", t.accent_text))
            } else if user {
                Some(("Mine", t.text_secondary))
            } else {
                None
            };
            let ty = strip.bottom() + 3.0;
            let mut right = rect.right() - 6.0;
            if let Some((s, c)) = trailing {
                let g = painter.layout_no_wrap(s.to_owned(), TextRole::Caption.font(), c);
                right -= g.size().x;
                let r = Rect::from_min_size(pos2(right, ty + 1.0), g.size());
                painter.galley(r.min, g, c);
                HitRegistry::register(ui.ctx(), HitEntry::new(s, HitRole::Label, r));
                right -= 6.0;
            }
            let g = painter.layout_no_wrap(p.name.clone(), TextRole::Body.font(), t.text);
            painter
                .with_clip_rect(Rect::from_min_max(
                    pos2(rect.left(), rect.top()),
                    pos2(right, rect.bottom()),
                ))
                .galley(pos2(strip.left(), ty), g, t.text);
            focus_ring(ui, rect, &resp);
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response(p.name.as_str(), HitRole::Row, &resp)
                    .with_selected(selected)
                    .with_value(p.id.clone()),
            );
        }
        self.cell_events(ui, &resp, i, None, evs);
        if !resp.dragged() {
            let _ = resp.on_hover_ui(|ui| hover_card(ui, p));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn swatch_cell(
        &self,
        ui: &mut Ui,
        t: &Tokens,
        rect: Rect,
        k: usize,
        i: usize,
        col: Rgba,
        evs: &mut Vec<Ev>,
    ) {
        let id = cell_id(2, i, k);
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let selected = self.selected_index() == Some(i);
        let border = if selected {
            t.accent
        } else if resp.hovered() {
            t.control_border_hover
        } else {
            t.separator
        };
        paint_swatch(ui.painter(), rect, col, border);
        let name = self.catalog.get(i).map_or("", |p| p.name.as_str());
        let hex = col.clamped().to_hex();
        let label = format!("{name} {hex}");
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(label.as_str(), HitRole::Thumbnail, &resp)
                .with_selected(selected)
                .with_value(hex.clone()),
        );
        self.cell_events(ui, &resp, i, Some(col), evs);
        let _ = resp.on_hover_text(label);
    }

    fn cell_events(
        &self,
        ui: &Ui,
        resp: &Response,
        i: usize,
        swatch: Option<Rgba>,
        evs: &mut Vec<Ev>,
    ) {
        if resp.clicked() || resp.secondary_clicked() {
            evs.push(Ev::Select(i));
            resp.request_focus();
        }
        if resp.double_clicked() {
            evs.push(Ev::Edit(i));
        }
        if resp.drag_started() {
            match swatch {
                Some(c) => {
                    ColorDrop::Color(c).start_drag(ui.ctx());
                    evs.push(Ev::Drag(DragItem::Swatch(i, c)));
                }
                None => {
                    if let Some(p) = self.catalog.get(i) {
                        ColorDrop::Gradient(p.gradient.clone()).start_drag(ui.ctx());
                    }
                    evs.push(Ev::Drag(DragItem::Palette(i)));
                }
            }
        }
        let user = self.catalog.is_user_index(i);
        if let Some(item) = context_menu(ui, resp, |m| {
            m.item("Apply", Some("Enter"));
            m.item("Find similar", None);
            m.item("Copy", Some("Ctrl+C"));
            m.separator();
            m.item("Edit...", None);
            m.item("Duplicate", None);
            if user {
                m.destructive("Delete", Some("Delete"));
            } else {
                m.disabled("Delete", Some("Delete"));
            }
        }) {
            evs.push(Ev::Select(i));
            evs.push(match item.as_str() {
                "Apply" => Ev::Apply(i),
                "Find similar" => Ev::Similar(i),
                "Copy" => Ev::Copy(i),
                "Edit..." => Ev::Edit(i),
                "Duplicate" => Ev::Duplicate(i),
                _ => Ev::Delete(i),
            });
        }
    }

    fn footer(&mut self, ui: &mut Ui, t: &Tokens) -> Vec<Ev> {
        let mut evs = Vec::new();
        let top = ui.cursor().top();
        ui.add_space(6.0);
        let sel = self.selected_index();
        let name = sel
            .and_then(|i| self.catalog.get(i))
            .map(|p| p.name.clone());
        let text = match &name {
            Some(n) => format!("Selected: {n}"),
            None => "No palette selected".to_string(),
        };
        let r = ui.label(TextRole::Caption.rich(&text).color(t.text_secondary));
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response("Selected palette", HitRole::Label, &r).with_value(text),
        );
        let w = ui.available_width();
        if ui
            .add_enabled(sel.is_some(), Button::new("Find similar").min_width(w))
            .clicked()
            && let Some(i) = sel
        {
            evs.push(Ev::Similar(i));
        }
        if ui
            .add(Button::new("New from image...").min_width(w))
            .clicked()
        {
            self.open_image();
        }
        ui.add_space(2.0);
        note(
            ui,
            "Drag a palette to a node, or press Enter to apply it to the selected node.",
        );
        let h = ui.cursor().top() - top + 10.0;
        if (h - self.footer_h).abs() > 0.5 {
            self.footer_h = h;
            ui.ctx().request_repaint();
        }
        evs
    }

    /// The drag ghost, and the drop onto a graph node or a Palette setting in the inspector.
    fn drag_ui(&mut self, ui: &Ui, app: &mut AppState, t: &Tokens) {
        let Some(d) = self.drag.clone() else {
            return;
        };
        let ctx = ui.ctx().clone();
        let (released, pos) = ctx.input(|i| (i.pointer.any_released(), i.pointer.interact_pos()));
        let (label, colors) = match &d {
            DragItem::Palette(i) => (
                self.catalog
                    .get(*i)
                    .map_or(String::new(), |p| p.name.clone()),
                self.catalog.get(*i),
            ),
            DragItem::Swatch(_, c) => (c.clamped().to_hex(), None),
        };
        if let Some(p) = pos {
            egui::Area::new(egui::Id::unique("colors-drag-ghost"))
                .order(egui::Order::Tooltip)
                .fixed_pos(p + vec2(12.0, 8.0))
                .interactable(false)
                .show(&ctx, |ui| {
                    Frame::new()
                        .fill(t.card)
                        .stroke(Stroke::new(metrics::BORDER, t.accent))
                        .corner_radius(CornerRadius::same(metrics::RADIUS_CONTROL))
                        .inner_margin(Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            if let Some(pal) = colors {
                                let (r, _) =
                                    ui.allocate_exact_size(vec2(120.0, 10.0), Sense::hover());
                                paint_strip(ui.painter(), r, pal, t.separator);
                            }
                            ui.label(TextRole::Body.rich(&label).color(t.text));
                        });
                });
        }
        if !released {
            return;
        }
        self.drag = None;
        let (Some(p), DragItem::Palette(i)) = (pos, d) else {
            return;
        };
        let reg = HitRegistry::frame(&ctx);
        // a node card of the graph
        if let Some(node) = reg
            .entries()
            .iter()
            .rev()
            .find(|e| e.role == HitRole::Node && e.rect.contains(p))
            .and_then(|e| e.node)
        {
            self.apply_to(app, i, NodeId(node));
            return;
        }
        // the Palette setting of the selected node in the inspector (gradient editors take the
        // dropped gradient themselves)
        let in_inspector = reg.pane("inspector").is_some_and(|e| e.rect.contains(p));
        if in_inspector && let Some(node) = app.selection.primary() {
            let label = app
                .doc
                .project
                .graph
                .nodes
                .get(&node)
                .and_then(|n| app.registry().spec(&n.type_id))
                .and_then(|s| {
                    s.params
                        .iter()
                        .find(|q| matches!(q.kind, ParamKind::PaletteRef))
                        .map(|q| q.label)
                });
            if let Some(l) = label
                && reg
                    .entries()
                    .iter()
                    .any(|e| e.label == l && e.rect.expand(4.0).contains(p))
            {
                self.apply_to(app, i, node);
            }
        }
    }

    fn sheets(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>) {
        if let Some(e) = &mut self.editor {
            match e.show(ctx) {
                EditorOutcome::Open => {}
                EditorOutcome::Cancel => self.editor = None,
                EditorOutcome::Save(p) => {
                    let label = format!("Save palette {}", p.name);
                    self.editor = None;
                    self.put_new(cx.app, *p, label);
                }
            }
        }
        if let Some(s) = &mut self.image {
            let waited = s.busy();
            let created = s.poll();
            let out = s.show(ctx, cx);
            let done = match (created, out) {
                (Some(p), _) => Some(p),
                (None, ImageOutcome::Create(p)) => Some(*p),
                (None, ImageOutcome::Read) => {
                    if let (Some(io), Some(s)) = (cx.app.io(), self.image.as_mut()) {
                        s.start(io, false);
                    }
                    None
                }
                (None, ImageOutcome::Cancel) => {
                    self.image = None;
                    None
                }
                (None, _) => None,
            };
            if let Some(p) = done {
                self.image = None;
                let label = format!("New palette {}", p.name);
                self.put_new(cx.app, p, label);
            }
            if self.image.as_ref().is_some_and(ImageSheet::busy) {
                pace::wait_frame(ctx);
            } else if waited {
                pace::settle(ctx);
            }
        }
    }
}

/// The egui id of a list cell: palette `i` (Palettes and Gradients views) or swatch `k` of
/// palette `i` (Swatches view).
fn cell_id(view: usize, i: usize, k: usize) -> egui::Id {
    egui::Id::unique(("terrane-colors-cell", view == 2, i, k))
}

fn chip_help(k: usize) -> String {
    match k {
        0 => "Every palette".to_string(),
        crate::model::MINE => "Palettes you made".to_string(),
        _ => format!("Tags: {}", CHIPS[k].tags.join(", ")),
    }
}

fn hover_card(ui: &mut Ui, p: &Palette) {
    let t = tokens(ui.ctx());
    ui.set_max_width(260.0);
    ui.label(TextRole::Body.rich(&p.name).color(t.text));
    if !p.description.is_empty() {
        ui.add(
            egui::Label::new(
                TextRole::Caption
                    .rich(&p.description)
                    .color(t.text_secondary),
            )
            .wrap(),
        );
    }
    if !p.tags.is_empty() {
        ui.label(
            TextRole::Caption
                .rich(&format!("Tags: {}", p.tags.join(", ")))
                .color(t.text_secondary),
        );
    }
}

/// `2534` as `2,534`.
pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (k, ch) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

impl SidebarTab for ColorsTab {
    fn id(&self) -> &'static str {
        TAB_ID
    }
    fn title(&self) -> &str {
        "Colors"
    }
    fn activated(&mut self) {
        self.focus = true;
    }
    fn focus_search(&mut self) -> bool {
        self.focus = true;
        true
    }
    fn probe(&self) -> serde_json::Value {
        let sel = self.selected_index().and_then(|i| self.catalog.get(i));
        serde_json::json!({
            "loaded": self.loaded(),
            "error": self.load_error,
            "total": self.catalog.len(),
            "user": self.catalog.user_count(),
            "user_ids": self.store.palettes().iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
            "shown": self.shown.len(),
            "swatches": self.swatches.len(),
            "query": self.filter.query,
            "chip": CHIPS.get(self.filter.chip).map(|c| c.label),
            "view": VIEWS.get(self.view),
            "similar_to": self.filter.similar_to,
            "selected": self.selected,
            "selected_name": sel.map(|p| p.name.clone()),
            "selected_stops": sel.map(|p| p.gradient.len()),
            "in_use": self.in_use.iter().collect::<Vec<_>>(),
            "last_applied": self.last_applied,
            "clipboard_colors": self.clipboard_colors,
            "editor_open": self.editor.is_some(),
            "editor_stops": self.editor.as_ref().map(|e| e.working.gradient.len()),
            "image_open": self.image.is_some(),
            "image_busy": self.image.as_ref().is_some_and(ImageSheet::busy),
            "image_colors": self.image.as_ref().and_then(|s| s.preview.as_ref()).map(|p| p.gradient.len()),
            "search_focused": self.search_focused,
            "list_active": self.list_active,
            "dragging": self.drag.is_some(),
            "scroll": self.scroll,
            "drawn": self.drawn,
            "frame_ms": self.frame_ms,
        })
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let t0 = Instant::now();
        let t = tokens(ui.ctx());
        self.tab_rect = ui.available_rect_before_wrap();
        let waited = self.builtin.is_none() && self.load_error.is_none();
        self.background(cx.app);
        if waited && (self.builtin.is_some() || self.load_error.is_some()) {
            pace::settle(ui.ctx());
        }
        if self.builtin.is_none() {
            caption(ui, "Search");
            ui.add_space(8.0);
            match &self.load_error {
                Some(e) => note(ui, &format!("The palette library could not be loaded: {e}")),
                None => {
                    note(ui, "Loading palettes...");
                    pace::wait_frame(ui.ctx());
                }
            }
            return;
        }
        self.keys(ui, cx.app);
        self.header(ui, &t);
        let mut evs = self.list(ui, &t);
        evs.extend(self.footer(ui, &t));
        for e in evs {
            self.run(cx.app, e);
        }
        self.drag_ui(ui, cx.app, &t);
        let ctx = ui.ctx().clone();
        self.sheets(&ctx, cx);
        self.frame_ms = t0.elapsed().as_secs_f32() * 1000.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands_groups_digits() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(2534), "2,534");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn columns_follow_the_width_and_view() {
        let mut c = ColorsTab::with_store_dir(None);
        assert_eq!(c.columns(240.0), 1);
        assert_eq!(c.columns(420.0), 2);
        c.view = 2;
        assert_eq!(c.columns(240.0), 9);
        assert_eq!(c.columns(10.0), 1);
        assert!(chip_help(0).contains("Every"));
        assert!(chip_help(1).contains("alpine"));
    }
}
