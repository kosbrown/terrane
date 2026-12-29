//! In-app file browser (plan 4: Linux conventions). Owner: A0.
//!
//! The file dialog of the desktop is the default ([`crate::native_dialog`]). This browser
//! describes the question in both cases; it shows itself when the desktop has no file dialog,
//! and always in scripts, tests and `--offscreen`.
//!
//! A modal dialog drawn with egui and the ui-kit theme: Open, Save (with a name field and an
//! overwrite sheet) and Choose Folder. It lists one directory at a time (folders first, then
//! files matching the active filter, by name, case-insensitive), with a path bar, Up and Home
//! buttons and a hidden-files toggle. Keyboard: Up/Down move the selection, Enter opens a folder
//! or chooses a file, Backspace goes up, Escape cancels. Every row and button registers in the
//! `HitRegistry`, so scripts can drive it.
//!
//! The listing is one `read_dir` on the UI thread when the folder changes, capped at
//! [`MAX_ENTRIES`]; the browser never reads file contents.

use std::cmp::Ordering;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use egui::{
    Align, Context, CornerRadius, Frame, Key, Layout, Margin, Modal, Rect, Sense, Stroke, Ui,
    WidgetInfo,
};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::controls::{Button, ButtonKind, IconButton, checkbox, text_field};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::popup_menu::PopupMenu;
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

/// At most this many entries are listed per folder (a note says when more exist).
pub const MAX_ENTRIES: usize = 5000;

/// Row height of the list.
const ROW_HEIGHT: f32 = 26.0;

/// What the browser is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrowserMode {
    /// Choose an existing file.
    Open,
    /// Choose a file name to write (asks before replacing a file).
    Save,
    /// Choose a folder.
    Folder,
}

/// A named filter: file extensions without the dot, lower case; empty = all files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

impl FileFilter {
    /// A filter for some extensions (given with or without a dot, any case).
    pub fn new(name: impl Into<String>, extensions: &[&str]) -> Self {
        Self {
            name: name.into(),
            extensions: extensions
                .iter()
                .map(|e| e.trim_start_matches('.').to_ascii_lowercase())
                .collect(),
        }
    }

    /// The "All files" filter.
    pub fn all() -> Self {
        Self::new("All files", &[])
    }

    /// Whether `name` passes the filter. A compound extension such as `tpal.json` matches the end
    /// of the name.
    pub fn matches(&self, name: &str) -> bool {
        if self.extensions.is_empty() {
            return true;
        }
        let lower = name.to_ascii_lowercase();
        self.extensions.iter().any(|e| {
            lower.len() > e.len() + 1
                && lower.ends_with(e.as_str())
                && lower.as_bytes()[lower.len() - e.len() - 1] == b'.'
        })
    }
}

/// One listed entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    /// Size in bytes (files only).
    pub size: Option<u64>,
}

/// The browser's answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChoice {
    pub path: PathBuf,
}

/// The state of the browser after a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserOutcome {
    /// Still open.
    Open,
    /// A file or folder was chosen.
    Chosen(FileChoice),
    /// Cancelled.
    Cancelled,
    /// The extra button of [`FileBrowser::with_alternative`] was pressed: the browser closes
    /// without a file and the panel that asked does the other thing.
    Alternative,
}

/// A listing of one folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// More than [`MAX_ENTRIES`] entries existed.
    pub truncated: bool,
}

/// List `dir`: folders first, then files, each by name (case-insensitive, then exact). Hidden
/// entries (a leading dot) only with `show_hidden`. Entries whose type cannot be read are
/// skipped. At most `cap` entries are kept.
pub fn list_dir(dir: &Path, show_hidden: bool, cap: usize) -> io::Result<Listing> {
    let mut entries = Vec::new();
    let mut truncated = false;
    for item in fs::read_dir(dir)? {
        let Ok(item) = item else { continue };
        let name = item.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        let path = item.path();
        // Follow symbolic links for the type, as a file manager does.
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if entries.len() >= cap {
            truncated = true;
            break;
        }
        entries.push(Entry {
            name,
            is_dir: meta.is_dir(),
            size: meta.is_file().then_some(meta.len()),
            path,
        });
    }
    entries.sort_by(compare_entries);
    Ok(Listing { entries, truncated })
}

/// Folders first, then by name ignoring case, then by exact name.
pub fn compare_entries(a: &Entry, b: &Entry) -> Ordering {
    b.is_dir
        .cmp(&a.is_dir)
        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        .then_with(|| a.name.cmp(&b.name))
}

/// The path bar: one `(label, path)` per component, the root first (`/`).
pub fn breadcrumbs(path: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut acc = PathBuf::new();
    for c in path.components() {
        acc.push(c);
        let label = match c {
            std::path::Component::RootDir => "/".to_string(),
            other => other.as_os_str().to_string_lossy().into_owned(),
        };
        out.push((label, acc.clone()));
    }
    out
}

/// The user's home folder (`$HOME`), if set and absolute.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// `name` with `.ext` appended unless the filter already matches it (Save mode).
pub fn with_default_extension(name: &str, filter: &FileFilter) -> String {
    let name = name.trim();
    match filter.extensions.first() {
        Some(ext) if !filter.matches(name) => format!("{name}.{ext}"),
        _ => name.to_string(),
    }
}

/// Human size: `512 B`, `1.5 KB`, `12.0 MB`, `3.2 GB` (powers of 1024).
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64 / 1024.0;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < UNITS.len() {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1} {}", UNITS[i])
}

/// A file name the user may type: not empty, no `/`, not `.` or `..`, no NUL.
pub fn valid_file_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty() && n != "." && n != ".." && !n.contains('/') && !n.contains('\0')
}

/// The in-app file browser.
#[derive(Clone, Debug)]
pub struct FileBrowser {
    mode: BrowserMode,
    title: String,
    dir: PathBuf,
    filters: Vec<FileFilter>,
    filter: usize,
    show_hidden: bool,
    name: String,
    selected: Option<usize>,
    listing: Listing,
    listed: Option<(PathBuf, bool)>,
    error: Option<String>,
    confirm_replace: Option<PathBuf>,
    /// The label of the confirm button when it is not the mode's own (Import).
    confirm_label: Option<String>,
    /// The label of an extra button left of Cancel ("Generate heightmap" in the Import
    /// browser), if any.
    alternative: Option<String>,
    /// Save mode: the name field got the focus (with the name before the extension selected)
    /// when the browser opened, so typing replaces the name.
    name_focused: bool,
}

impl FileBrowser {
    fn new(mode: BrowserMode, dir: impl Into<PathBuf>, title: &str) -> Self {
        Self {
            mode,
            title: title.into(),
            dir: dir.into(),
            filters: vec![FileFilter::all()],
            filter: 0,
            show_hidden: false,
            name: String::new(),
            selected: None,
            listing: Listing::default(),
            listed: None,
            error: None,
            confirm_replace: None,
            confirm_label: None,
            alternative: None,
            name_focused: false,
        }
    }

    /// Choose an existing file, starting in `dir`.
    pub fn open_file(dir: impl Into<PathBuf>) -> Self {
        Self::new(BrowserMode::Open, dir, "Open")
    }

    /// Choose the file of a node setting that takes `filters` (`*.png`): in the folder of the
    /// `current` file, else in the folder of the document, else at home.
    pub fn for_setting(filters: &[String], current: &str, document: Option<&Path>) -> Self {
        let folder = |p: &Path| p.parent().filter(|d| d.is_dir()).map(PathBuf::from);
        let start = folder(Path::new(current))
            .or_else(|| document.and_then(folder))
            .or_else(home_dir)
            .unwrap_or_else(|| PathBuf::from("/"));
        let exts: Vec<&str> = filters
            .iter()
            .map(|f| f.trim_start_matches("*.").trim_start_matches('.'))
            .filter(|f| !f.is_empty())
            .collect();
        let browser = Self::open_file(start).with_title("Choose file");
        if exts.is_empty() {
            browser
        } else {
            browser.with_filter(FileFilter::new("Supported files", &exts))
        }
    }

    /// Choose a file name to write, starting in `dir` with `name` in the name field.
    pub fn save_file(dir: impl Into<PathBuf>, name: impl Into<String>) -> Self {
        let mut b = Self::new(BrowserMode::Save, dir, "Save");
        b.name = name.into();
        b
    }

    /// Choose a folder.
    pub fn choose_folder(dir: impl Into<PathBuf>) -> Self {
        Self::new(BrowserMode::Folder, dir, "Choose folder")
    }

    /// Replace the title.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// Replace the label of the confirm button ("Import" in place of "Open").
    pub fn with_confirm(mut self, label: impl Into<String>) -> Self {
        self.confirm_label = Some(label.into());
        self
    }

    /// Add an extra button left of Cancel that closes the browser with
    /// [`BrowserOutcome::Alternative`] (a way on for a user who has no file).
    pub fn with_alternative(mut self, label: impl Into<String>) -> Self {
        self.alternative = Some(label.into());
        self
    }

    /// The label of the extra button, if any.
    pub fn alternative(&self) -> Option<&str> {
        self.alternative.as_deref()
    }

    /// Add a filter; the first filter added replaces "All files" as the active one, and "All
    /// files" stays last in the list.
    pub fn with_filter(mut self, filter: FileFilter) -> Self {
        let all = self.filters.iter().position(|f| f.extensions.is_empty());
        match all {
            Some(i) => self.filters.insert(i, filter),
            None => self.filters.push(filter),
        }
        self.filter = 0;
        self
    }

    pub fn mode(&self) -> BrowserMode {
        self.mode
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// The folder shown.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The name field (Save mode).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Set the name field.
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    /// The filters (the active one is [`FileBrowser::active_filter`]).
    pub fn filters(&self) -> &[FileFilter] {
        &self.filters
    }

    /// The active filter.
    pub fn active_filter(&self) -> &FileFilter {
        // `filters` is never empty and `filter` stays in range.
        &self.filters[self.filter.min(self.filters.len() - 1)]
    }

    /// Choose the active filter by index (out of range is ignored).
    pub fn set_filter(&mut self, index: usize) {
        if index < self.filters.len() {
            self.filter = index;
            self.selected = None;
        }
    }

    /// Show hidden entries.
    pub fn set_show_hidden(&mut self, on: bool) {
        if self.show_hidden != on {
            self.show_hidden = on;
            self.listed = None;
        }
    }

    /// The last listing error, if any.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Go to `dir` (listed on the next refresh).
    pub fn set_dir(&mut self, dir: impl Into<PathBuf>) {
        self.dir = dir.into();
        self.selected = None;
        self.listed = None;
    }

    /// Go to the parent folder (no-op at the root).
    pub fn go_up(&mut self) {
        if let Some(p) = self.dir.parent().map(Path::to_path_buf) {
            self.set_dir(p);
        }
    }

    /// List the folder if it changed since the last listing (or `force`).
    pub fn refresh(&mut self, force: bool) {
        let key = (self.dir.clone(), self.show_hidden);
        if !force && self.listed.as_ref() == Some(&key) {
            return;
        }
        match list_dir(&self.dir, self.show_hidden, MAX_ENTRIES) {
            Ok(l) => {
                self.listing = l;
                self.error = None;
            }
            Err(e) => {
                self.listing = Listing::default();
                self.error = Some(format!("Cannot read {}: {e}", self.dir.display()));
            }
        }
        self.listed = Some(key);
    }

    /// The entries shown: every folder, and the files that pass the active filter (none in
    /// Folder mode).
    pub fn visible(&self) -> Vec<&Entry> {
        let f = self.active_filter();
        self.listing
            .entries
            .iter()
            .filter(|e| e.is_dir || (self.mode != BrowserMode::Folder && f.matches(&e.name)))
            .collect()
    }

    /// Whether more entries existed than were listed.
    pub fn truncated(&self) -> bool {
        self.listing.truncated
    }

    /// The selected index into [`FileBrowser::visible`].
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Select a visible entry; a file's name goes to the name field in Save mode.
    pub fn select(&mut self, index: Option<usize>) {
        let vis_len = self.visible().len();
        self.selected = index.filter(|&i| i < vis_len);
        if self.mode == BrowserMode::Save
            && let Some(i) = self.selected
            && let Some(e) = self.visible().get(i).copied()
            && !e.is_dir
        {
            self.name = e.name.clone();
        }
    }

    /// Move the selection by `delta` rows (clamped).
    pub fn move_selection(&mut self, delta: i32) {
        let n = self.visible().len();
        if n == 0 {
            return;
        }
        let cur = self.selected.map_or(-1, |i| i as i64);
        let next = (cur + i64::from(delta)).clamp(0, n as i64 - 1) as usize;
        self.select(Some(next));
    }

    /// Activate a visible entry (double-click or Enter): a folder is entered, a file is
    /// chosen (Open), or taken as the name to save (Save, with the overwrite question).
    pub fn activate(&mut self, index: usize) -> BrowserOutcome {
        let Some(e) = self.visible().get(index).map(|e| (*e).clone()) else {
            return BrowserOutcome::Open;
        };
        if e.is_dir {
            self.set_dir(e.path);
            return BrowserOutcome::Open;
        }
        match self.mode {
            BrowserMode::Open => BrowserOutcome::Chosen(FileChoice { path: e.path }),
            BrowserMode::Save => {
                self.name = e.name;
                self.confirm()
            }
            BrowserMode::Folder => BrowserOutcome::Open,
        }
    }

    /// The main button (Open, Save, Choose).
    pub fn confirm(&mut self) -> BrowserOutcome {
        match self.mode {
            BrowserMode::Open => match self.selected.and_then(|i| self.visible().get(i).copied()) {
                Some(e) if !e.is_dir => BrowserOutcome::Chosen(FileChoice {
                    path: e.path.clone(),
                }),
                Some(e) => {
                    let p = e.path.clone();
                    self.set_dir(p);
                    BrowserOutcome::Open
                }
                None => BrowserOutcome::Open,
            },
            BrowserMode::Folder => {
                let path = match self.selected.and_then(|i| self.visible().get(i).copied()) {
                    Some(e) if e.is_dir => e.path.clone(),
                    _ => self.dir.clone(),
                };
                BrowserOutcome::Chosen(FileChoice { path })
            }
            BrowserMode::Save => {
                if !valid_file_name(&self.name) {
                    self.error = Some("Type a file name.".into());
                    return BrowserOutcome::Open;
                }
                let name = with_default_extension(&self.name, self.active_filter());
                let path = self.dir.join(&name);
                if path.is_dir() {
                    self.set_dir(path);
                    self.name.clear();
                    return BrowserOutcome::Open;
                }
                if path.exists() {
                    self.confirm_replace = Some(path);
                    return BrowserOutcome::Open;
                }
                BrowserOutcome::Chosen(FileChoice { path })
            }
        }
    }

    /// The file waiting for the "Replace?" answer, if any.
    pub fn pending_replace(&self) -> Option<&Path> {
        self.confirm_replace.as_deref()
    }

    /// Answer the "Replace?" sheet.
    pub fn answer_replace(&mut self, replace: bool) -> BrowserOutcome {
        match self.confirm_replace.take() {
            Some(path) if replace => BrowserOutcome::Chosen(FileChoice { path }),
            _ => BrowserOutcome::Open,
        }
    }

    /// The label of the confirm button.
    pub fn confirm_label(&self) -> &str {
        if let Some(l) = &self.confirm_label {
            return l;
        }
        match self.mode {
            BrowserMode::Open => "Open",
            BrowserMode::Save => "Save",
            BrowserMode::Folder => "Choose",
        }
    }

    /// Show the browser this frame as a modal dialog.
    pub fn show(&mut self, ctx: &Context) -> BrowserOutcome {
        self.refresh(false);
        let t = tokens(ctx);
        let mut outcome = BrowserOutcome::Open;
        let frame = Frame::new()
            .fill(t.panel)
            .stroke(Stroke::new(metrics::BORDER, t.control_border))
            .corner_radius(CornerRadius::same(metrics::RADIUS_DIALOG))
            .inner_margin(Margin::same(16))
            .shadow(ctx.style_of(ctx.theme()).visuals.window_shadow);
        let replace_open = self.confirm_replace.is_some();
        let modal = Modal::new(egui::Id::unique("terrane-app-core::file-browser"))
            .backdrop_color(t.scrim)
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(640.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                let r = ui.label(TextRole::Title.rich(&self.title).color(t.text));
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response(self.title.clone(), HitRole::Sheet, &r),
                );
                self.path_bar(ui);
                if let Some(o) = self.list(ui, !replace_open) {
                    outcome = o;
                }
                if let Some(e) = &self.error {
                    ui.label(
                        TextRole::Label
                            .rich(e)
                            .color(t.status_text(terrane_ui_kit::tokens::Status::Error)),
                    );
                } else if self.listing.truncated {
                    ui.label(
                        TextRole::Label
                            .rich(&format!("Showing the first {MAX_ENTRIES} entries."))
                            .color(t.text_secondary),
                    );
                }
                if let Some(o) = self.footer(ui) {
                    outcome = o;
                }
            });
        if !replace_open && modal.should_close() && outcome == BrowserOutcome::Open {
            outcome = BrowserOutcome::Cancelled;
        }
        if !replace_open && outcome == BrowserOutcome::Open {
            outcome = self.keyboard(ctx);
        }
        if self.confirm_replace.is_some()
            && let o @ BrowserOutcome::Chosen(_) = self.replace_sheet(ctx)
        {
            outcome = o;
        }
        outcome
    }

    /// The "Replace?" sheet for the file of [`FileBrowser::pending_replace`]. Cancel clears it.
    pub(crate) fn replace_sheet(&mut self, ctx: &Context) -> BrowserOutcome {
        let Some(path) = &self.confirm_replace else {
            return BrowserOutcome::Open;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let r = Sheet::new(
            "file-browser-replace",
            format!("Replace \u{201c}{name}\u{201d}?"),
        )
        .message("A file with this name already exists. Replacing it overwrites its contents.")
        .button("Replace", SheetButtonRole::Destructive)
        .button("Cancel", SheetButtonRole::Cancel)
        .show(ctx, |_| {});
        if r.pressed == Some(0) {
            self.answer_replace(true)
        } else if r.cancelled || r.pressed.is_some() {
            self.answer_replace(false)
        } else {
            BrowserOutcome::Open
        }
    }

    /// Take the path that the desktop's dialog gave. In Save mode a name without an extension
    /// of the first filter gets it. The desktop asked before it replaces the file it was given,
    /// but not about the longer name: when that file exists, the path waits in
    /// [`FileBrowser::pending_replace`] and this returns `None`.
    pub(crate) fn accept(&mut self, path: PathBuf) -> Option<PathBuf> {
        if self.mode != BrowserMode::Save {
            return Some(path);
        }
        // A name that is not UTF-8 stays as it is.
        let name = path.file_name().and_then(|n| n.to_str());
        let (Some(filter), Some(name)) = (self.filters.first(), name) else {
            return Some(path);
        };
        if filter.extensions.is_empty() || filter.matches(name) {
            return Some(path);
        }
        let name = with_default_extension(name, filter);
        let full = path.with_file_name(&name);
        if !full.is_file() {
            return Some(full);
        }
        if let Some(dir) = full.parent() {
            self.dir = dir.to_path_buf();
        }
        self.name = name;
        self.confirm_replace = Some(full);
        None
    }

    fn keyboard(&mut self, ctx: &Context) -> BrowserOutcome {
        // Keys act on the list unless a text field has focus.
        if ctx.egui_wants_keyboard_input() {
            return BrowserOutcome::Open;
        }
        let (down, up, enter, back) = ctx.input_mut(|i| {
            (
                i.count_and_consume_key(egui::Modifiers::NONE, Key::ArrowDown),
                i.count_and_consume_key(egui::Modifiers::NONE, Key::ArrowUp),
                i.consume_key(egui::Modifiers::NONE, Key::Enter),
                i.consume_key(egui::Modifiers::NONE, Key::Backspace),
            )
        });
        let delta = down as i64 - up as i64;
        if delta != 0 {
            self.move_selection(delta.clamp(-10_000, 10_000) as i32);
        }
        if back {
            self.go_up();
        }
        if enter {
            return match self.selected {
                Some(i) => self.activate(i),
                None => self.confirm(),
            };
        }
        BrowserOutcome::Open
    }

    fn path_bar(&mut self, ui: &mut Ui) {
        let t = tokens(ui.ctx());
        let mut go: Option<PathBuf> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui
                .add(IconButton::new(Icon::ChevronUp, "Parent folder"))
                .clicked()
            {
                go = self.dir.parent().map(Path::to_path_buf);
            }
            if ui.add(IconButton::new(Icon::Home, "Home folder")).clicked() {
                go = home_dir();
            }
            if ui
                .add(IconButton::new(Icon::Refresh, "Reload folder"))
                .clicked()
            {
                self.listed = None;
            }
            let crumbs = breadcrumbs(&self.dir);
            let n = crumbs.len();
            // Long paths keep the last components.
            let skip = n.saturating_sub(6);
            if skip > 0 {
                ui.label(TextRole::Label.rich("\u{2026}").color(t.text_secondary));
            }
            for (i, (label, path)) in crumbs.into_iter().enumerate().skip(skip) {
                let last = i + 1 == n;
                let r = ui.add(
                    Button::new(label.as_str())
                        .kind(ButtonKind::Plain)
                        .dense(true)
                        .selected(last),
                );
                if r.clicked() {
                    go = Some(path);
                }
                if !last {
                    icons::show(
                        ui,
                        Icon::ChevronRight,
                        metrics::ICON_SMALL,
                        t.text_secondary,
                    );
                }
            }
        });
        if let Some(p) = go {
            self.set_dir(p);
        }
    }

    fn list(&mut self, ui: &mut Ui, interactive: bool) -> Option<BrowserOutcome> {
        let t = tokens(ui.ctx());
        let mut outcome = None;
        let mut clicked: Option<usize> = None;
        let mut activated: Option<usize> = None;
        let rows: Vec<Entry> = self.visible().into_iter().cloned().collect();
        Frame::new()
            .fill(t.field)
            .stroke(Stroke::new(metrics::BORDER, t.separator))
            .corner_radius(CornerRadius::same(metrics::RADIUS_CONTROL))
            .inner_margin(Margin::same(4))
            .show(ui, |ui| {
                ui.set_min_height(300.0);
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .auto_shrink([false, false])
                    .show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
                        for i in range {
                            let Some(e) = rows.get(i) else { continue };
                            let r = entry_row(ui, e, self.selected == Some(i));
                            if interactive && r.double_clicked() {
                                activated = Some(i);
                            } else if interactive && r.clicked() {
                                clicked = Some(i);
                            }
                        }
                        if rows.is_empty() {
                            ui.label(
                                TextRole::Label
                                    .rich("This folder is empty.")
                                    .color(t.text_secondary),
                            );
                        }
                    });
            });
        if let Some(i) = clicked {
            self.select(Some(i));
        }
        if let Some(i) = activated {
            let o = self.activate(i);
            if o != BrowserOutcome::Open {
                outcome = Some(o);
            }
        }
        outcome
    }

    /// The name field (Save), the file type on its own row (a filter label can be long), then
    /// "Show hidden files" on the left of the button row.
    fn footer(&mut self, ui: &mut Ui) -> Option<BrowserOutcome> {
        let t = tokens(ui.ctx());
        let mut outcome = None;
        if self.mode == BrowserMode::Save {
            let mut submitted = false;
            ui.horizontal(|ui| {
                ui.label(TextRole::Label.rich("Name").color(t.text_secondary));
                let r = text_field(ui, &mut self.name, "File name", "Name");
                if !self.name_focused {
                    self.name_focused = true;
                    r.request_focus();
                    select_stem(ui.ctx(), r.id, &self.name);
                }
                submitted = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            });
            if submitted && valid_file_name(&self.name) {
                let o = self.confirm();
                if o != BrowserOutcome::Open {
                    outcome = Some(o);
                }
            }
        }
        if self.mode != BrowserMode::Folder {
            let names: Vec<String> = self.filters.iter().map(filter_label).collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut f = self.filter;
            ui.add(PopupMenu::new("File type", &mut f, &refs));
            if f != self.filter {
                self.set_filter(f);
            }
        }
        ui.horizontal(|ui| {
            let mut hidden = self.show_hidden;
            checkbox(ui, &mut hidden, "Show hidden files");
            self.set_show_hidden(hidden);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can = match self.mode {
                    BrowserMode::Open => self.selected.is_some(),
                    BrowserMode::Save => valid_file_name(&self.name),
                    BrowserMode::Folder => true,
                };
                let r = ui.add_enabled(can, Button::primary(self.confirm_label()).min_width(80.0));
                if r.clicked() {
                    let o = self.confirm();
                    if o != BrowserOutcome::Open {
                        outcome = Some(o);
                    }
                }
                if ui.add(Button::new("Cancel").min_width(80.0)).clicked() {
                    outcome = Some(BrowserOutcome::Cancelled);
                }
                if let Some(label) = &self.alternative
                    && ui
                        .add(Button::new(label.as_str()).min_width(80.0))
                        .clicked()
                {
                    outcome = Some(BrowserOutcome::Alternative);
                }
            });
        });
        outcome
    }
}

/// Select the name in the text field `id` up to its extension ("terrain" of "terrain.terrane").
fn select_stem(ctx: &Context, id: egui::Id, name: &str) {
    let stem = match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    };
    let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
    let range = egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(stem.chars().count()),
    );
    state.cursor.set_char_range(Some(range));
    state.store(ctx, id);
}

fn filter_label(f: &FileFilter) -> String {
    if f.extensions.is_empty() {
        f.name.clone()
    } else {
        let exts: Vec<String> = f.extensions.iter().map(|e| format!("*.{e}")).collect();
        format!("{} ({})", f.name, exts.join(", "))
    }
}

/// One list row: icon, name, size; registers as a `Row` under the entry name.
fn entry_row(ui: &mut Ui, e: &Entry, selected: bool) -> egui::Response {
    let t = tokens(ui.ctx());
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), Sense::click());
    response.widget_info(|| WidgetInfo::selected(egui::Role::ListItem, true, selected, &e.name));
    let p = ui.painter();
    if selected {
        p.rect_filled(
            rect,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            t.selection_tint(),
        );
    } else if response.hovered() {
        p.rect_filled(
            rect,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            t.row_hover,
        );
    }
    let icon = if e.is_dir { Icon::Folder } else { Icon::File };
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + 8.0 + metrics::ICON / 2.0, rect.center().y),
        egui::vec2(metrics::ICON, metrics::ICON),
    );
    icons::paint(
        ui,
        icon_rect,
        icon,
        metrics::ICON,
        if e.is_dir { t.accent } else { t.text_secondary },
    );
    p.text(
        egui::pos2(icon_rect.right() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        &e.name,
        TextRole::Body.font(),
        t.text,
    );
    if let Some(size) = e.size {
        p.text(
            egui::pos2(rect.right() - 8.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            format_size(size),
            TextRole::Value.font(),
            t.text_secondary,
        );
    }
    response.hit(ui, &e.name, HitRole::Row)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("beta")).unwrap();
        fs::create_dir(d.path().join("Alpha")).unwrap();
        fs::create_dir(d.path().join(".hidden_dir")).unwrap();
        fs::write(d.path().join("b.terrane"), b"{}").unwrap();
        fs::write(d.path().join("A.png"), vec![0u8; 2048]).unwrap();
        fs::write(d.path().join("c.tpal.json"), b"{}").unwrap();
        fs::write(d.path().join(".secret"), b"x").unwrap();
        d
    }

    fn names(b: &FileBrowser) -> Vec<String> {
        b.visible().iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn listing_puts_folders_first_and_sorts_by_name() {
        let d = tree();
        let l = list_dir(d.path(), false, MAX_ENTRIES).unwrap();
        let n: Vec<_> = l.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(n, ["Alpha", "beta", "A.png", "b.terrane", "c.tpal.json"]);
        assert!(!l.truncated);
        assert_eq!(l.entries[2].size, Some(2048));
        assert_eq!(l.entries[0].size, None);
        let all = list_dir(d.path(), true, MAX_ENTRIES).unwrap();
        assert_eq!(all.entries.len(), 7);
        let capped = list_dir(d.path(), true, 3).unwrap();
        assert_eq!(capped.entries.len(), 3);
        assert!(capped.truncated);
        assert!(list_dir(&d.path().join("missing"), false, 10).is_err());
    }

    #[test]
    fn filters_match_extensions_and_compound_extensions() {
        let f = FileFilter::new("Palettes", &[".TPAL.json"]);
        assert!(f.matches("x.tpal.json"));
        assert!(!f.matches("x.json"));
        assert!(!f.matches("tpal.json"));
        let p = FileFilter::new("Projects", &["terrane"]);
        assert!(p.matches("a.TERRANE"));
        assert!(!p.matches("terrane"));
        assert!(!p.matches("a.terranex"));
        assert!(FileFilter::all().matches("anything"));
        assert_eq!(filter_label(&p), "Projects (*.terrane)");
        assert_eq!(filter_label(&FileFilter::all()), "All files");
    }

    #[test]
    fn helpers_format_and_validate() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(5 << 30), "5.0 GB");
        assert!(valid_file_name("a.terrane"));
        assert!(!valid_file_name(" "));
        assert!(!valid_file_name(".."));
        assert!(!valid_file_name("a/b"));
        let p = FileFilter::new("Projects", &["terrane"]);
        assert_eq!(with_default_extension("map", &p), "map.terrane");
        assert_eq!(with_default_extension("map.terrane", &p), "map.terrane");
        assert_eq!(with_default_extension("map", &FileFilter::all()), "map");
        let c = breadcrumbs(Path::new("/home/user/x"));
        assert_eq!(c.len(), 4);
        assert_eq!(c[0], ("/".to_string(), PathBuf::from("/")));
        assert_eq!(c[3].1, PathBuf::from("/home/user/x"));
        if let Some(h) = home_dir() {
            assert!(h.is_absolute());
        }
        let a = Entry {
            name: "b".into(),
            path: "b".into(),
            is_dir: false,
            size: None,
        };
        let b = Entry {
            name: "A".into(),
            path: "A".into(),
            is_dir: false,
            size: None,
        };
        assert_eq!(compare_entries(&a, &b), Ordering::Greater);
    }

    #[test]
    fn open_mode_enters_folders_and_chooses_files() {
        let d = tree();
        let mut b =
            FileBrowser::open_file(d.path()).with_filter(FileFilter::new("Projects", &["terrane"]));
        assert_eq!(b.mode(), BrowserMode::Open);
        assert_eq!(b.title(), "Open");
        b.refresh(false);
        assert_eq!(names(&b), ["Alpha", "beta", "b.terrane"]);
        assert_eq!(b.filters().len(), 2);
        assert_eq!(b.active_filter().name, "Projects");
        b.set_filter(1);
        assert_eq!(names(&b).len(), 5);
        b.set_filter(9);
        assert_eq!(b.active_filter().name, "All files");
        b.set_filter(0);
        assert_eq!(b.confirm(), BrowserOutcome::Open, "nothing selected");
        b.move_selection(1);
        assert_eq!(b.selected(), Some(0));
        b.move_selection(10);
        assert_eq!(b.selected(), Some(2));
        assert_eq!(
            b.confirm(),
            BrowserOutcome::Chosen(FileChoice {
                path: d.path().join("b.terrane")
            })
        );
        assert_eq!(b.activate(0), BrowserOutcome::Open);
        assert_eq!(b.dir(), d.path().join("Alpha"));
        b.refresh(false);
        assert!(b.visible().is_empty());
        b.go_up();
        assert_eq!(b.dir(), d.path());
        assert_eq!(b.activate(99), BrowserOutcome::Open);
        b.set_dir(d.path().join("missing"));
        b.refresh(false);
        assert!(b.error().is_some());
    }

    #[test]
    fn hidden_files_show_on_request() {
        let d = tree();
        let mut b = FileBrowser::open_file(d.path());
        b.refresh(false);
        assert!(!names(&b).contains(&".secret".to_string()));
        b.set_show_hidden(true);
        b.refresh(false);
        assert!(names(&b).contains(&".secret".to_string()));
        assert!(names(&b).contains(&".hidden_dir".to_string()));
        assert!(!b.truncated());
    }

    #[test]
    fn save_mode_adds_the_extension_and_asks_before_replacing() {
        let d = tree();
        let mut b = FileBrowser::save_file(d.path(), "new")
            .with_filter(FileFilter::new("Projects", &["terrane"]));
        b.refresh(false);
        assert_eq!(
            b.confirm(),
            BrowserOutcome::Chosen(FileChoice {
                path: d.path().join("new.terrane")
            })
        );
        b.set_name("b");
        assert_eq!(b.confirm(), BrowserOutcome::Open);
        assert_eq!(
            b.pending_replace(),
            Some(d.path().join("b.terrane").as_path())
        );
        assert_eq!(b.answer_replace(false), BrowserOutcome::Open);
        assert_eq!(b.pending_replace(), None);
        assert_eq!(b.confirm(), BrowserOutcome::Open);
        assert_eq!(
            b.answer_replace(true),
            BrowserOutcome::Chosen(FileChoice {
                path: d.path().join("b.terrane")
            })
        );
        b.set_name("");
        assert_eq!(b.confirm(), BrowserOutcome::Open);
        assert!(b.error().is_some());
        // Selecting a file copies its name; a folder name enters the folder.
        b.select(Some(2));
        assert_eq!(b.name(), "b.terrane");
        b.set_name("Alpha");
        b.set_filter(1);
        assert_eq!(b.confirm(), BrowserOutcome::Open);
        assert_eq!(b.dir(), d.path().join("Alpha"));
    }

    #[test]
    fn a_name_from_the_desktop_gets_its_extension_and_asks_about_the_new_name() {
        let d = tree();
        let png = FileFilter::new("PNG images", &["png"]);
        let mut b = FileBrowser::save_file("/", "x.png").with_filter(png);
        let p = |n: &str| d.path().join(n);
        assert_eq!(b.accept(p("new.PNG")), Some(p("new.PNG")));
        assert_eq!(b.accept(p("new")), Some(p("new.png")));
        // the desktop asked about A.png already
        assert_eq!(b.accept(p("A.png")), Some(p("A.png")));
        assert_eq!(b.pending_replace(), None);
        assert_eq!(b.accept(p("A")), None);
        assert_eq!(b.pending_replace(), Some(p("A.png").as_path()));
        assert_eq!((b.dir(), b.name()), (d.path(), "A.png"));
        // open and folder answers, and a save without a file type, stay as they are
        let mut open = FileBrowser::open_file("/").with_filter(FileFilter::new("x", &["png"]));
        assert_eq!(open.accept(p("A")), Some(p("A")));
        let mut any = FileBrowser::save_file("/", "x");
        assert_eq!(any.accept(p("A")), Some(p("A")));
    }

    #[test]
    fn folder_mode_lists_only_folders_and_chooses_one() {
        let d = tree();
        let mut b = FileBrowser::choose_folder(d.path()).with_title("Output folder");
        assert_eq!(b.title(), "Output folder");
        assert_eq!(b.confirm_label(), "Choose");
        let import = FileBrowser::open_file(d.path()).with_confirm("Import");
        assert_eq!(import.confirm_label(), "Import");
        b.refresh(false);
        assert_eq!(names(&b), ["Alpha", "beta"]);
        assert_eq!(
            b.confirm(),
            BrowserOutcome::Chosen(FileChoice {
                path: d.path().to_path_buf()
            })
        );
        b.select(Some(1));
        assert_eq!(
            b.confirm(),
            BrowserOutcome::Chosen(FileChoice {
                path: d.path().join("beta")
            })
        );
    }

    fn run(ctx: &Context, b: &mut FileBrowser, events: Vec<egui::Event>) -> BrowserOutcome {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 800.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = BrowserOutcome::Open;
        let mut full = ctx.run_ui(input, |ui| {
            out = b.show(ui.ctx());
        });
        full.textures_delta.clear();
        out
    }

    fn key(k: Key) -> egui::Event {
        egui::Event::Key {
            key: k,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn dialog_registers_rows_and_buttons_and_takes_keys() {
        let d = tree();
        let ctx = Context::default();
        terrane_ui_kit::theme::Theme::dark().apply(&ctx);
        let mut b = FileBrowser::open_file(d.path());
        assert_eq!(run(&ctx, &mut b, vec![]), BrowserOutcome::Open);
        assert_eq!(run(&ctx, &mut b, vec![]), BrowserOutcome::Open);
        let reg = HitRegistry::frame(&ctx);
        for label in [
            "Open",
            "Cancel",
            "Parent folder",
            "Home folder",
            "Alpha",
            "A.png",
            "File type",
        ] {
            assert!(
                reg.by_label(label).is_some(),
                "missing {label}: {:?}",
                reg.entries().iter().map(|e| &e.label).collect::<Vec<_>>()
            );
        }
        assert!(reg.by_label(".secret").is_none());
        // Down Down Enter: selects "beta" and enters it.
        assert_eq!(
            run(&ctx, &mut b, vec![key(Key::ArrowDown), key(Key::ArrowDown)]),
            BrowserOutcome::Open
        );
        assert_eq!(b.selected(), Some(1));
        assert_eq!(
            run(&ctx, &mut b, vec![key(Key::Enter)]),
            BrowserOutcome::Open
        );
        assert_eq!(b.dir(), d.path().join("beta"));
        assert_eq!(
            run(&ctx, &mut b, vec![key(Key::Backspace)]),
            BrowserOutcome::Open
        );
        assert_eq!(b.dir(), d.path());
        // Choose a file by keys.
        for _ in 0..4 {
            let _ = run(&ctx, &mut b, vec![key(Key::ArrowDown)]);
        }
        assert_eq!(
            run(&ctx, &mut b, vec![key(Key::Enter)]),
            BrowserOutcome::Chosen(FileChoice {
                path: d.path().join("b.terrane")
            })
        );
        assert_eq!(
            run(&ctx, &mut b, vec![key(Key::Escape)]),
            BrowserOutcome::Cancelled
        );
    }

    #[test]
    fn the_footer_controls_do_not_overlap_with_a_long_filter_and_an_extra_button() {
        let d = tree();
        let ctx = Context::default();
        terrane_ui_kit::theme::Theme::dark().apply(&ctx);
        let exts = [
            "png", "tif", "tiff", "exr", "jpg", "jpeg", "webp", "r16", "r32", "raw", "svg",
        ];
        let mut b = FileBrowser::open_file(d.path())
            .with_title("Import heightmap")
            .with_confirm("Import")
            .with_filter(FileFilter::new("Height images", &exts))
            .with_alternative("Generate heightmap");
        let _ = run(&ctx, &mut b, vec![]);
        let _ = run(&ctx, &mut b, vec![]);
        let reg = HitRegistry::frame(&ctx);
        let rect = |l: &str| reg.by_label(l).unwrap_or_else(|| panic!("{l}")).rect;
        let controls = [
            "File type",
            "Show hidden files",
            "Generate heightmap",
            "Cancel",
            "Import",
        ];
        for (i, a) in controls.iter().enumerate() {
            for c in &controls[i + 1..] {
                assert!(
                    !rect(a).intersects(rect(c)),
                    "{a} {:?} overlaps {c} {:?}",
                    rect(a),
                    rect(c)
                );
            }
        }
        let sheet = rect("Import heightmap");
        assert!(rect("Import").right() <= sheet.left() + 640.0 + 1.0);
    }

    #[test]
    fn save_focuses_the_name_with_the_name_before_the_extension_selected() {
        let d = tree();
        let ctx = Context::default();
        terrane_ui_kit::theme::Theme::dark().apply(&ctx);
        let mut b = FileBrowser::save_file(d.path(), "heightmap.terrane");
        let _ = run(&ctx, &mut b, vec![]);
        let typed = egui::Event::Text("canyon".into());
        let _ = run(&ctx, &mut b, vec![typed]);
        assert_eq!(b.name(), "canyon.terrane");
        let out = run(&ctx, &mut b, vec![key(Key::Enter)]);
        assert_eq!(
            out,
            BrowserOutcome::Chosen(FileChoice {
                path: d.path().join("canyon.terrane")
            }),
            "Enter in the name field saves"
        );
    }

    #[test]
    fn replace_sheet_shows_for_an_existing_file() {
        let d = tree();
        let ctx = Context::default();
        terrane_ui_kit::theme::Theme::dark().apply(&ctx);
        let mut b = FileBrowser::save_file(d.path(), "A.png");
        let _ = run(&ctx, &mut b, vec![]);
        assert_eq!(b.confirm(), BrowserOutcome::Open);
        let _ = run(&ctx, &mut b, vec![]);
        let _ = run(&ctx, &mut b, vec![]);
        let reg = HitRegistry::frame(&ctx);
        assert!(reg.by_label("Replace").is_some());
        let _ = run(&ctx, &mut b, vec![key(Key::Escape)]);
        assert!(b.pending_replace().is_none());
    }
}
