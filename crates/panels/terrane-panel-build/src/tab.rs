//! The inspector's Build tab (plan 5 "Build tab"): the profile editor, the estimate and the
//! notices, and while a build runs its progress, tile grid, Cancel, Show log and Open folder.
//!
//! Layout, top to bottom: the running or last build (when there is one), Profile, Area, Image
//! size, Resolution, Output, Compute, Memory, Estimate, Notices and the Build button. Labels sit
//! in a fixed column so the controls line up; numbers use the monospace role through the kit's
//! widgets. Every control is registered in the `HitRegistry` under its label for scripts.

use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use terrane_app_core::action::Action;
use terrane_app_core::edits::Transaction;
use terrane_app_core::image_size::{self, ProfileWidth};
use terrane_app_core::panel::AppCtx;
use terrane_core::build::profile::BuildProfile;
use terrane_core::eval::threads::available_cores;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button, ButtonKind};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, metrics};
use terrane_ui_kit::widgets::banner::Banner;
use terrane_ui_kit::widgets::disclosure::Disclosure;
use terrane_ui_kit::widgets::image_size_field::image_size_field;
use terrane_ui_kit::widgets::popup_menu::PopupMenu;
use terrane_ui_kit::widgets::progress::Progress;
use terrane_ui_kit::widgets::reveal::scroll_into_view;
use terrane_ui_kit::widgets::segmented::Segmented;
use terrane_ui_kit::widgets::slider_field::SliderField;

use crate::editor::{
    ALWAYS_TILED_ABOVE, AREA_LABELS, COMPUTE_LABELS, CONTEXT_RES, GIB, GPU_FAILURE_LABELS,
    ProfileEditor, RESOLUTIONS, TILES, auto_budget_text, region_fractions, region_from_fractions,
    save_tx, saved_profiles,
};
use crate::progress::{BuildProgress, MemoryProblem, Outcome, PlanSummary, SmallerSize, TileState};
use crate::report::ReportPart;
use crate::state::{BuildRun, BuildState, PlanState, auto_mem_budget};
use crate::variants::VARIANTS_LABEL;

/// Shown under the Output toggles when two outputs write files with the same base name.
const SHARED_NAME_CAPTION: &str = "Outputs with the same Name can write over each other\u{2019}s files. Give each output its own Name.";

/// Width of the label column in points.
const LABEL_WIDTH: f32 = 104.0;
/// Width of the pop-ups in the control column.
const POPUP_WIDTH: f32 = 150.0;
/// Largest side of the area map in points.
const AREA_MAP_MAX: f32 = 220.0;
/// Largest cell of the tile grid in points, and the most cells drawn per side (larger grids
/// are drawn in groups of tiles).
const TILE_CELL_MAX: f32 = 14.0;
const TILE_CELLS_MAX: u32 = 48;
/// Space between sections.
const SECTION_GAP: f32 = 12.0;
/// Label of the area map (scripts drag on it).
pub const AREA_MAP_LABEL: &str = "Build area";
/// The button that opens the folder dialog for the output folder, and its hover text.
pub const CHOOSE_FOLDER_LABEL: &str = "Choose folder...";
const CHOOSE_FOLDER_HELP: &str = "Choose the folder for the build files.";
/// Label of the tile grid.
pub const TILE_GRID_LABEL: &str = "Tile grid";

/// Why an edit changes no picture now.
const PREVIEW_WAITS: &str = "The preview and the cards continue when the build ends.";

/// Draw the Build tab (it scrolls: the inspector leaves that to its hooked tabs).
pub fn tab_ui(ui: &mut Ui, cx: &mut AppCtx<'_>) {
    let mut st = cx.ext.remove::<BuildState>().unwrap_or_default();
    st.tab_drawn_at = Some(std::time::Instant::now());
    let mut area = egui::ScrollArea::vertical()
        .id_salt("inspector-build-tab")
        .auto_shrink([false, false]);
    if std::mem::take(&mut st.show_run) {
        area = area.vertical_scroll_offset(0.0);
    }
    area.show(ui, |ui| {
        ui.set_width(ui.available_width());
        if let Some(rect) = cx.app.ui.inspector_reveal.take() {
            scroll_into_view(ui, rect);
        }
        tab_contents(ui, cx, &mut st);
    });
    cx.ext.insert(st);
}

/// The sections of the tab, top to bottom.
fn tab_contents(ui: &mut Ui, cx: &mut AppCtx<'_>, st: &mut BuildState) {
    let can_resume = st.can_resume(cx.app);
    let mut smaller = None;
    if st.starting() {
        start_section(ui, cx);
        ui.add_space(SECTION_GAP);
    } else if let Some(b) = &st.build {
        match run_section(ui, cx, b, &mut st.report, can_resume) {
            Some(RunClick::Resume) => st.request_resume(),
            Some(RunClick::ForceResume) => st.request_force_resume(),
            Some(RunClick::Smaller(size)) => smaller = Some(size),
            None => {}
        }
        ui.add_space(SECTION_GAP);
    }
    if let Some((status, msg)) = st.message.clone() {
        if Banner::new(status, msg)
            .dismissible(true)
            .show(ui)
            .dismissed
        {
            st.message = None;
        }
        ui.add_space(8.0);
    }
    if st.cli().is_none() {
        let msg = "The terrane command was not found, so builds cannot start.";
        let _ = Banner::new(Status::Warning, msg).show(ui);
        ui.add_space(8.0);
    }
    profile_section(ui, cx, st);
    area_section(ui, cx, &mut st.editor);
    let current = st.plan_is_current(cx.app.doc.revision());
    let fresh_plan = plan_of(&st.plan).filter(|_| current).cloned();
    image_size_section(ui, cx, st);
    resolution_section(ui, &mut st.editor, fresh_plan.as_ref());
    output_section(ui, cx, st);
    compute_section(ui, &mut st.editor);
    memory_section(ui, &mut st.editor, fresh_plan.as_ref());
    smaller = estimate_section(ui, &st.plan, current).or(smaller);
    if let Some(size) = smaller {
        st.use_smaller(cx.app, size);
    }
    notices_section(ui, st);
    ui.add_space(SECTION_GAP);
    build_button(ui, cx, st);
    ui.add_space(SECTION_GAP);
}

/// The plan summary when one is ready.
fn plan_of(p: &PlanState) -> Option<&PlanSummary> {
    match p {
        PlanState::Ready(s, _) => Some(s),
        _ => None,
    }
}

/// A row: the label in its column, then the control.
fn field_row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (rect, _) =
            ui.allocate_exact_size(vec2(LABEL_WIDTH, metrics::CONTROL_HEIGHT), Sense::hover());
        let t = tokens(ui.ctx());
        ui.painter().text(
            pos2(rect.left(), rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            TextRole::Label.font(),
            t.text_secondary,
        );
        add(ui)
    })
    .inner
}

/// A row with a text field as wide as the pop-ups, registered under `label`.
fn text_row(ui: &mut Ui, label: &str, text: &mut String, hint: &str) {
    field_row(ui, label, |ui| {
        let size = vec2(POPUP_WIDTH, metrics::CONTROL_HEIGHT);
        ui.allocate_ui(size, |ui| {
            ui.spacing_mut().text_edit_width = POPUP_WIDTH;
            controls::text_field(ui, text, label, hint)
        });
    });
}

/// A secondary caption line.
pub(crate) fn caption(ui: &mut Ui, text: impl Into<String>) {
    let t = tokens(ui.ctx());
    let text: String = text.into();
    ui.add(egui::Label::new(TextRole::Caption.rich(&text).color(t.text_secondary)).wrap());
}

/// A pop-up over string labels; returns the new index.
fn popup(ui: &mut Ui, label: &str, index: usize, options: &[String]) -> usize {
    let refs: Vec<&str> = options.iter().map(String::as_str).collect();
    let mut i = index.min(refs.len().saturating_sub(1));
    ui.add(PopupMenu::new(label, &mut i, &refs).width(POPUP_WIDTH));
    i
}

/// The profile pop-up, its name and Save profile.
fn profile_section(ui: &mut Ui, cx: &mut AppCtx<'_>, st: &mut BuildState) {
    controls::section_header(ui, "Profile");
    let saved = saved_profiles(&cx.app.doc.project.settings);
    let names = ProfileEditor::names(&saved);
    let picked = field_row(ui, "Profile", |ui| {
        popup(ui, "Profile", st.editor.selected, &names)
    });
    if picked != st.editor.selected {
        st.pick_profile(cx.app, cx.ext, picked);
        st.keep_picked_width(cx.app);
    }
    text_row(ui, "Name", &mut st.editor.profile.name, "Profile name");
    let can_save = st.editor.can_save() && st.editor.edited();
    field_row(ui, "", |ui| {
        let r = ui
            .add_enabled(can_save, Button::new("Save profile").dense(true))
            .on_hover_text("Saves the profile in the document (a new name keeps the built-in one).")
            .on_disabled_hover_text("Change a value and give the profile a name of its own.");
        if r.clicked() {
            save_profile(cx, st, &saved);
        }
    });
    ui.add_space(SECTION_GAP);
}

fn save_profile(cx: &mut AppCtx<'_>, st: &mut BuildState, saved: &[BuildProfile]) {
    let tx: Transaction = save_tx(saved, &st.editor.profile);
    match cx.app.commit(tx) {
        Ok(()) => {
            let saved = saved_profiles(&cx.app.doc.project.settings);
            let names = ProfileEditor::names(&saved);
            st.editor.selected = names
                .iter()
                .position(|n| *n == st.editor.profile.name)
                .unwrap_or(st.editor.selected);
            st.editor.mark_saved();
        }
        Err(e) => cx
            .app
            .toast(Status::Error, format!("The profile was not saved: {e}")),
    }
}

fn area_section(ui: &mut Ui, cx: &mut AppCtx<'_>, ed: &mut ProfileEditor) {
    controls::section_header(ui, "Area");
    let world = cx.app.doc.project.world.clone();
    let mut area = ed.area_index();
    ui.add(Segmented::new("Area", &mut area, &AREA_LABELS));
    ed.set_area(area, &world);
    if let Some(r) = ed.profile.region {
        ui.add_space(4.0);
        if let Some(new) = area_map(ui, &world.rect, &r) {
            ed.profile.region = Some(new);
        }
        let w = r.max - r.min;
        caption(
            ui,
            format!(
                "Drag on the map to draw the region: {:.0} x {:.0} m from ({:.0}, {:.0}).",
                w.x, w.y, r.min.x, r.min.y
            ),
        );
    }
    ui.add_space(SECTION_GAP);
}

/// The map's field, frame and quarter lines.
fn map_background(p: &egui::Painter, rect: Rect, t: &terrane_ui_kit::tokens::Tokens) {
    let radius = CornerRadius::same(metrics::RADIUS_CONTROL);
    p.rect(
        rect,
        radius,
        t.field,
        Stroke::new(metrics::BORDER, t.control_border),
        StrokeKind::Inside,
    );
    for q in 1..4 {
        let f = q as f32 / 4.0;
        let stroke = Stroke::new(metrics::BORDER, t.separator);
        p.line_segment(
            [
                rect.lerp_inside(vec2(f, 0.0)),
                rect.lerp_inside(vec2(f, 1.0)),
            ],
            stroke,
        );
        p.line_segment(
            [
                rect.lerp_inside(vec2(0.0, f)),
                rect.lerp_inside(vec2(1.0, f)),
            ],
            stroke,
        );
    }
}

/// The size of the area map in points: the shape of the world with `side` as its longer side. The
/// shorter side of a long strip stays wide enough for the pointer.
fn area_map_size(world: &terrane_core::region::DRect, side: f32) -> egui::Vec2 {
    let s = world.max - world.min;
    let long = s.x.max(s.y);
    let part = |v: f64| (side * (v / long) as f32).max(metrics::MIN_TARGET.min(side));
    vec2(part(s.x), part(s.y))
}

/// The world as a map with the region on it; a drag draws a new region.
fn area_map(
    ui: &mut Ui,
    world: &terrane_core::region::DRect,
    region: &terrane_core::region::DRect,
) -> Option<terrane_core::region::DRect> {
    let side = ui.available_width().min(AREA_MAP_MAX);
    let (rect, resp) = ui.allocate_exact_size(area_map_size(world, side), Sense::drag());
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(AREA_MAP_LABEL, HitRole::Pane, &resp),
    );
    let t = tokens(ui.ctx());
    let p = ui.painter();
    map_background(p, rect, &t);
    // world fractions have y to the north; the map has north up
    let to_screen = |fx: f64, fy: f64| rect.lerp_inside(vec2(fx as f32, 1.0 - fy as f32));
    let at_pointer = |pos: egui::Pos2| {
        let uv = (pos - rect.min) / rect.size();
        [f64::from(uv.x), 1.0 - f64::from(uv.y)]
    };
    let drawn = match (resp.interact_pointer_pos(), resp.dragged()) {
        (Some(now), true) => {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or(now);
            region_from_fractions(world, at_pointer(start), at_pointer(now))
        }
        _ => None,
    };
    let f = region_fractions(world, drawn.as_ref().unwrap_or(region));
    let r = Rect::from_two_pos(to_screen(f[0], f[1]), to_screen(f[2], f[3]));
    let tint = Color32::from_rgba_unmultiplied(t.accent.r(), t.accent.g(), t.accent.b(), 38);
    p.rect(
        r,
        CornerRadius::ZERO,
        tint,
        Stroke::new(1.5, t.accent),
        StrokeKind::Inside,
    );
    drawn
}

/// The image size of the project (the same value as in the inspector) and the menu of presets,
/// which keep the shape. The next tick gives the new width to the profile.
fn image_size_section(ui: &mut Ui, cx: &mut AppCtx<'_>, st: &mut BuildState) {
    controls::section_header(ui, "Image size");
    let project = &cx.app.doc.project;
    let size = image_size::shown(project, ProfileWidth(st.editor.profile.res));
    let dragging = ui.input(|i| i.pointer.any_down());
    let mut change = None;
    if let Some([w, h]) = image_size_field(ui, [size.width, size.height], image_size::side_range())
    {
        change = image_size::set_field(project, size, [w, h], dragging);
        st.size_drag |= dragging;
    }
    caption(ui, image_size::caption(project, size));
    // A size of the user's own is the first entry, so the closed menu never names another size.
    let mut sizes = image_size::presets(project, &RESOLUTIONS);
    if !sizes.contains(&size) {
        sizes.insert(0, size);
    }
    let labels: Vec<String> = sizes
        .iter()
        .map(|s| format!("{} x {} px", s.width, s.height))
        .collect();
    let now = sizes.iter().position(|s| *s == size).unwrap_or(0);
    let picked = field_row(ui, "Presets", |ui| popup(ui, "Presets", now, &labels));
    if picked != now {
        change = image_size::set(project, sizes[picked], false);
    }
    if let Some(tx) = change {
        cx.app.queue(Action::Apply(tx));
    }
    if st.size_drag && !dragging {
        st.size_drag = false;
        cx.app.queue(Action::EndGesture);
    }
    ui.add_space(SECTION_GAP);
}

fn resolution_section(ui: &mut Ui, ed: &mut ProfileEditor, plan: Option<&PlanSummary>) {
    controls::section_header(ui, "Resolution");
    let tiles: Vec<String> = TILES.iter().map(|t| format!("{t} px")).collect();
    let i = field_row(ui, "Tile", |ui| popup(ui, "Tile", ed.tile_index(), &tiles));
    ed.profile.tile = TILES[i];
    caption(ui, tiling_readout(ed, plan));
    let ctx: Vec<String> = CONTEXT_RES.iter().map(|c| format!("{c} px")).collect();
    let i = field_row(ui, "Context resolution", |ui| {
        popup(ui, "Context resolution", ed.context_index(), &ctx)
    });
    ed.profile.context_res = CONTEXT_RES[i];
    ui.add_space(SECTION_GAP);
}

/// "Tiled: 4 tiles of 512 px, halo up to 25 %" or "One request" (plan 5: tiling and halo).
fn tiling_readout(ed: &ProfileEditor, plan: Option<&PlanSummary>) -> String {
    let p = &ed.profile;
    let tiled = p.res > ALWAYS_TILED_ABOVE || p.res > p.tile || p.region.is_some();
    let mut s = match plan {
        Some(s) => format!("{} tiles of {} px", s.tiles, s.tile_px),
        None if tiled => format!("Tiles of {} px", p.tile),
        None => "One request".to_string(),
    };
    if let Some(s2) = plan.filter(|s| s.halo > 0.0) {
        s.push_str(&format!(", halo up to {:.0} %", s2.halo * 100.0));
    }
    if p.res > ALWAYS_TILED_ABOVE {
        s.push_str(". Above 4096 px a build is always tiled.");
    }
    s
}

fn memory_section(ui: &mut Ui, ed: &mut ProfileEditor, plan: Option<&PlanSummary>) {
    controls::section_header(ui, "Memory");
    let total = terrane_core::eval::budget::default_limit() as f64 / GIB;
    // The start of the slider is Auto (no budget in the profile): the field names the budget
    // the build gets then, never "0.00 GiB".
    let mut gib = ed.profile.mem_budget.map_or(0.0, |b| b as f64 / GIB);
    ui.add(
        SliderField::new("Memory budget", &mut gib, 0.0..=total.floor().max(1.0))
            .step(0.25)
            .decimals(2)
            .suffix(" GiB")
            .start_text(auto_budget_text(auto_mem_budget())),
    );
    ed.profile.mem_budget = (gib > 0.0).then(|| (gib.max(0.25) * GIB) as u64);
    let mut text = if gib > 0.0 {
        String::new()
    } else {
        "Auto gives the build the memory the app does not use. ".into()
    };
    if let Some(s) = plan {
        text.push_str(&format!(
            "Estimated peak {} of {}.",
            bytes(s.peak_bytes),
            bytes(s.budget_bytes)
        ));
    }
    if !text.is_empty() {
        caption(ui, text);
    }
    seed_and_cache(ui, ed);
    ui.add_space(SECTION_GAP);
}

fn seed_and_cache(ui: &mut Ui, ed: &mut ProfileEditor) {
    let mut seed = ed.profile.seed.map(|s| s.to_string()).unwrap_or_default();
    text_row(ui, "Seed", &mut seed, "Document seed");
    let trimmed = seed.trim();
    if trimmed.is_empty() {
        ed.profile.seed = None;
    } else if let Ok(n) = trimmed.parse::<u64>() {
        ed.profile.seed = Some(n);
    }
    controls::checkbox(ui, &mut ed.profile.bypass_cache, "Bypass cache")
        .on_hover_text("Do not read or write the evaluation cache.");
}

fn compute_section(ui: &mut Ui, ed: &mut ProfileEditor) {
    controls::section_header(ui, "Compute");
    let cores = available_cores();
    let labels = ProfileEditor::thread_labels(cores);
    let i = field_row(ui, "Threads", |ui| {
        popup(ui, "Threads", ed.threads_index(cores), &labels)
    });
    ed.set_threads_index(i);
    let labels: Vec<String> = COMPUTE_LABELS.iter().map(|s| s.to_string()).collect();
    let i = field_row(ui, "Compute", |ui| {
        popup(ui, "Compute", ed.compute_index(), &labels)
    });
    ed.set_compute_index(i);
    let labels: Vec<String> = GPU_FAILURE_LABELS.iter().map(|s| s.to_string()).collect();
    let i = field_row(ui, "On GPU failure", |ui| {
        popup(ui, "On GPU failure", ed.gpu_failure_index(), &labels)
    })
    .min(GPU_FAILURE_LABELS.len() - 1);
    ed.set_gpu_failure_index(i);
    caption(
        ui,
        "Default recomputes up to 256 finished tiles on the CPU and stops above that.",
    );
    controls::checkbox(ui, &mut ed.profile.low_priority, "Run at low priority")
        .on_hover_text("The build process runs at nice +10 with the idle disk class.");
    ui.add_space(SECTION_GAP);
}

fn output_section(ui: &mut Ui, cx: &mut AppCtx<'_>, st: &mut BuildState) {
    controls::section_header(ui, "Output");
    text_row(
        ui,
        "Output folder",
        &mut st.editor.profile.out_dir,
        "{project}-{profile}",
    );
    // under the text field, in the control column
    field_row(ui, "", |ui| {
        let r = ui
            .add(Button::new(CHOOSE_FOLDER_LABEL))
            .on_hover_text(CHOOSE_FOLDER_HELP);
        if r.clicked() {
            st.choose_out_dir(cx);
        }
    });
    caption(ui, st.out_dir(cx.app).display().to_string());
    field_row(ui, VARIANTS_LABEL, |ui| st.variants.stepper(ui));
    caption(ui, st.variants.caption());
    let outputs = BuildState::output_nodes(cx.app);
    if outputs.is_empty() {
        caption(ui, "The document has no Output node.");
    }
    let all = st.editor.profile.outputs.is_empty();
    for output in &outputs {
        let id = output.id;
        let mut on = all || st.editor.profile.outputs.contains(&id);
        let was = on;
        controls::checkbox(ui, &mut on, &output.label);
        if on != was {
            let list = &mut st.editor.profile.outputs;
            if all {
                list.extend(outputs.iter().map(|o| o.id));
            }
            list.retain(|n| *n != id || on);
            if list.len() == outputs.len() {
                list.clear();
            }
        }
    }
    if outputs.iter().any(|o| o.shares_file_name) {
        caption(ui, SHARED_NAME_CAPTION);
    }
    ui.add_space(SECTION_GAP);
}

/// The estimate. Returns the smaller size that the user clicked.
fn estimate_section(ui: &mut Ui, plan: &PlanState, current: bool) -> Option<SmallerSize> {
    let mut smaller = None;
    controls::section_header(ui, "Estimate");
    if !current && matches!(plan, PlanState::Ready(..)) {
        caption(
            ui,
            "Out of date: the profile or the document changed since this plan.",
        );
    }
    match plan {
        PlanState::None => caption(ui, "Plan the build to see the estimate (Build > Plan)."),
        PlanState::Running(..) => caption(ui, "Planning..."),
        PlanState::Failed(m) => {
            let _ = Banner::new(Status::Error, format!("The plan failed: {m}")).show(ui);
        }
        PlanState::Ready(s, _) => {
            estimate_rows(ui, s);
            smaller = s.memory.as_ref().and_then(|m| memory_banner(ui, m));
        }
    }
    ui.add_space(SECTION_GAP);
    smaller
}

/// Why a build does not start with the memory that is free.
pub(crate) fn memory_text(m: &MemoryProblem) -> String {
    let mut s = format!(
        "Not enough memory. This build needs {}, and {} is free.",
        bytes(m.needed),
        bytes(m.free)
    );
    if !m.node.is_empty() {
        s.push_str(&format!(" {} needs the most.", m.node));
    }
    s.push_str(" Close other programs, or use a smaller size.");
    s
}

/// The text and a button for each size that fits. Returns the size that was clicked.
fn memory_banner(ui: &mut Ui, m: &MemoryProblem) -> Option<SmallerSize> {
    let _ = Banner::new(Status::Error, memory_text(m)).show(ui);
    let mut clicked = None;
    for size in &m.smaller {
        let label = match size {
            SmallerSize::Image(px) => format!("Use image width {px} px"),
            SmallerSize::Context(px) => format!("Use context resolution {px} px"),
        };
        if ui.add(Button::new(label).dense(true)).clicked() {
            clicked = Some(*size);
        }
    }
    ui.add_space(4.0);
    clicked
}

fn estimate_rows(ui: &mut Ui, s: &PlanSummary) {
    let time = if s.gpu_estimate {
        format!("{} (GPU times are estimates)", duration(s.seconds))
    } else {
        duration(s.seconds)
    };
    value_row(ui, "Time", &time);
    value_row(ui, "Disk", &bytes(s.disk_bytes()));
    caption(
        ui,
        format!(
            "Output {}, scratch {}, refine levels {}.",
            bytes(s.output_bytes),
            bytes(s.scratch_bytes),
            bytes(s.refine_bytes)
        ),
    );
    if let Some(free) = s.disk_free {
        value_row(ui, "Free disk", &bytes(free));
    }
    value_row(
        ui,
        "Threads",
        &format!("{} ({} tile workers)", s.threads, s.workers),
    );
    if s.disk_refused {
        let msg = format!(
            "Not enough free disk: the build needs {}. Free space or choose another folder.",
            bytes(s.disk_needed)
        );
        let _ = Banner::new(Status::Warning, msg).show(ui);
    }
}

/// A label and a value in the field columns (not interactive).
fn value_row(ui: &mut Ui, label: &str, value: &str) {
    field_row(ui, label, |ui| {
        let t = tokens(ui.ctx());
        ui.add(egui::Label::new(TextRole::Body.rich(value).color(t.text)).wrap());
    });
}

fn notices_section(ui: &mut Ui, st: &BuildState) {
    controls::section_header(ui, "Notices");
    let mut lines: Vec<String> = Vec::new();
    if let PlanState::Ready(s, log) = &st.plan {
        lines.extend(log.iter().filter_map(|l| compute_note(l)));
        lines.extend(s.notices.iter().cloned());
    }
    if let Some(b) = &st.build {
        for n in &b.progress.notices {
            if !lines.contains(n) {
                lines.push(n.clone());
            }
        }
        if b.progress.fallbacks > 0 {
            lines.push(format!(
                "{} GPU fallbacks in the last build.",
                b.progress.fallbacks
            ));
        }
    }
    if lines.is_empty() {
        caption(ui, "No notices.");
    }
    for l in &lines {
        notice_line(ui, l);
    }
    if let PlanState::Ready(s, _) = &st.plan {
        backends(ui, s);
    }
}

/// A compute note of the command's log, without its prefix.
fn compute_note(line: &str) -> Option<String> {
    line.starts_with(crate::progress::COMPUTE_LOG_PREFIX)
        .then(|| {
            line.trim_start_matches(crate::progress::LOG_PREFIX)
                .to_string()
        })
}

fn notice_line(ui: &mut Ui, text: &str) {
    ui.horizontal_wrapped(|ui| {
        let t = tokens(ui.ctx());
        let (r, _) = ui.allocate_exact_size(vec2(metrics::ICON, metrics::ICON), Sense::hover());
        terrane_ui_kit::icons::paint(ui, r, Icon::Info, metrics::ICON, t.text_secondary);
        ui.add(egui::Label::new(TextRole::Body.rich(text).color(t.text)).wrap());
    });
}

/// The planned backend of every node, in a disclosure.
fn backends(ui: &mut Ui, s: &PlanSummary) {
    let trailing = format!(
        "{} on the GPU, {} on the CPU",
        s.gpu_nodes(),
        s.backends.len() - s.gpu_nodes()
    );
    let _ = Disclosure::new("Backends")
        .id_salt("build-backends")
        .trailing(trailing)
        .show(ui, |ui| {
            for (label, backend) in &s.backends {
                value_row(ui, label, backend);
            }
        });
}

fn build_button(ui: &mut Ui, cx: &mut AppCtx<'_>, st: &BuildState) {
    let running = st.building();
    let r = ui
        .add_enabled(
            !running,
            Button::new("Build").icon(Icon::Play).shortcut("Ctrl B"),
        )
        .on_disabled_hover_text("A build is running.");
    if r.clicked() {
        cx.app.queue(Action::Build);
    }
}

/// A click in the section of the running or last build.
enum RunClick {
    Resume,
    ForceResume,
    Smaller(SmallerSize),
}

/// "Hydraulic Erosion runs now. 3 of 21 nodes are ready."
fn work_text(p: &BuildProgress) -> Option<String> {
    let w = p.work.as_ref().filter(|w| !w.node.is_empty())?;
    Some(format!(
        "{} runs now. {} of {} nodes are ready.",
        w.node, w.nodes_done, w.nodes
    ))
}

/// "0 of 16 tiles. Elapsed 1:02, remaining 12:00."
fn time_text(p: &BuildProgress, elapsed_s: f64) -> String {
    let mut s = String::new();
    if p.grid.cells() > 0 {
        s = format!("{} of {} tiles. ", p.grid.finished_tiles(), p.grid.cells());
    }
    s.push_str(&format!("Elapsed {}", duration(elapsed_s)));
    if let Some(left) = p.remaining_s(elapsed_s) {
        s.push_str(&format!(", remaining {}", duration(left)));
    }
    s.push('.');
    s
}

/// A build that is about to start: the app makes room in the memory for it.
fn start_section(ui: &mut Ui, cx: &mut AppCtx<'_>) {
    controls::section_header(ui, "Build");
    ui.add(Progress::new(None).label("Building (memory)"));
    caption(
        ui,
        "The app gives memory to the build. This can take some seconds.",
    );
    caption(ui, PREVIEW_WAITS);
    ui.horizontal(|ui| cancel_button(ui, cx));
}

fn cancel_button(ui: &mut Ui, cx: &mut AppCtx<'_>) {
    let r = ui.add(
        Button::new("Cancel")
            .kind(ButtonKind::Destructive)
            .dense(true)
            .shortcut("Ctrl ."),
    );
    if r.clicked() {
        cx.app.queue(Action::CancelBuild);
    }
}

/// The running or last build: progress, tile grid and its buttons. Returns what was clicked.
fn run_section(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    b: &BuildRun,
    report: &mut ReportPart,
    can_resume: bool,
) -> Option<RunClick> {
    controls::section_header(ui, "Build");
    let p = &b.progress;
    let mut click = None;
    if let (Some(m), Some(_)) = (&p.memory, &p.outcome) {
        click = memory_banner(ui, m).map(RunClick::Smaller);
    } else if let Some(o) = &p.outcome {
        outcome_banner(ui, b, o);
    } else {
        let fraction = Some(p.fraction()).filter(|f| *f > 0.0);
        let step = if b.run.cancelling() {
            "Cancel: the build stops".to_string()
        } else {
            format!("Building ({})", p.step())
        };
        ui.add(Progress::new(fraction).label(step));
        if let Some(text) = work_text(p) {
            caption(ui, text);
        }
        if p.step() == "prepare" {
            caption(ui, "The simulations run first. The tiles come after them.");
        }
        caption(ui, time_text(p, b.elapsed_s));
        caption(ui, PREVIEW_WAITS);
    }
    if let Some(text) = b.variant.label() {
        caption(ui, text);
    }
    tile_grid(ui, b);
    click = run_buttons(ui, cx, b, can_resume).or(click);
    report.show(ui, cx, &b.report);
    log_disclosure(ui, b);
    click
}

fn outcome_banner(ui: &mut Ui, b: &BuildRun, o: &Outcome) {
    let (status, msg) = match o {
        Outcome::Complete => (
            Status::Ok,
            format!(
                "Build complete in {}: {}.",
                // the clock of the report, which is just below
                duration(b.report.view().map_or(b.elapsed_s, |v| v.seconds)),
                files_word(b.progress.files.len())
            ),
        ),
        Outcome::Cancelled => (
            Status::Warning,
            "Build cancelled. Resume continues it with the finished tiles; Build starts again."
                .into(),
        ),
        Outcome::Stopped(m) => (Status::Warning, format!("Build stopped: {m}")),
        Outcome::Failed(m) => (Status::Error, format!("Build failed: {m}")),
    };
    let _ = Banner::new(status, msg).show(ui);
    ui.add_space(4.0);
}

/// Cancel (while running), Resume and Force resume (after a cancel or stop) and Open folder.
/// Returns the resume that was clicked.
fn run_buttons(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    b: &BuildRun,
    can_resume: bool,
) -> Option<RunClick> {
    let mut resume = None;
    ui.horizontal_wrapped(|ui| {
        if can_resume {
            let r = ui
                .add(Button::new("Resume").icon(Icon::Play).dense(true))
                .on_hover_text("Continue this build; its finished tiles are kept.");
            if r.clicked() {
                resume = Some(RunClick::Resume);
            }
            let r = ui
                .add(Button::new("Force resume").icon(Icon::Play).dense(true))
                .on_hover_text(
                    "Continue also when the free memory or disk looks too small. The build still \
                     stops before the computer runs out of memory.",
                );
            if r.clicked() {
                resume = Some(RunClick::ForceResume);
            }
        }
        if b.running() {
            cancel_button(ui, cx);
        }
        let r = ui.add(
            Button::new("Open folder")
                .icon(Icon::FolderOpen)
                .dense(true),
        );
        if r.clicked() {
            cx.app.queue(Action::OpenBuildFolder);
        }
    });
    resume
}

fn log_disclosure(ui: &mut Ui, b: &BuildRun) {
    let _ = Disclosure::new("Show log")
        .id_salt("build-log")
        .default_open(false)
        .trailing(format!("{} lines", b.log.len()))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(160.0)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    let t = tokens(ui.ctx());
                    for l in &b.log {
                        ui.add(
                            egui::Label::new(TextRole::Caption.rich(l).color(t.text_secondary))
                                .wrap(),
                        );
                    }
                });
        });
}

/// The tiles of the build coloured by state (row 0 in the south, drawn at the bottom).
fn tile_grid(ui: &mut Ui, b: &BuildRun) {
    let g = &b.progress.grid;
    if g.cols == 0 || g.rows == 0 {
        return;
    }
    let group = g.cols.max(g.rows).div_ceil(TILE_CELLS_MAX).max(1);
    let (cols, rows) = (g.cols.div_ceil(group), g.rows.div_ceil(group));
    let cell = (ui.available_width() / cols as f32).clamp(2.0, TILE_CELL_MAX);
    let (rect, resp) =
        ui.allocate_exact_size(vec2(cell * cols as f32, cell * rows as f32), Sense::hover());
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(TILE_GRID_LABEL, HitRole::Progress, &resp).with_value(format!(
            "{} of {}",
            g.finished_tiles(),
            g.cols * g.rows
        )),
    );
    let t = tokens(ui.ctx());
    for cy in 0..rows {
        for cx in 0..cols {
            let state = group_state(g, cx * group, cy * group, group);
            let fill = match state {
                TileState::Pending => t.field,
                TileState::Partial => t.accent,
                TileState::Done => t.ok,
                TileState::Skipped => t.text_secondary,
            };
            let min = pos2(
                rect.left() + cx as f32 * cell,
                rect.bottom() - (cy + 1) as f32 * cell,
            );
            let r = Rect::from_min_size(min, vec2(cell, cell)).shrink(0.5);
            ui.painter().rect(
                r,
                CornerRadius::same(1),
                fill,
                Stroke::new(metrics::BORDER, t.separator),
                StrokeKind::Inside,
            );
        }
    }
    ui.add_space(4.0);
}

/// The state of a group of tiles: done when all are, pending when none started.
fn group_state(g: &crate::progress::TileGrid, x0: u32, y0: u32, group: u32) -> TileState {
    let mut states = Vec::new();
    for y in y0..(y0 + group).min(g.rows) {
        for x in x0..(x0 + group).min(g.cols) {
            states.push(g.state(x, y));
        }
    }
    if states.iter().all(|s| *s == TileState::Pending) {
        TileState::Pending
    } else if states.iter().all(|s| *s == TileState::Skipped) {
        TileState::Skipped
    } else if states
        .iter()
        .all(|s| matches!(s, TileState::Done | TileState::Skipped))
    {
        TileState::Done
    } else {
        TileState::Partial
    }
}

/// "1 file", "3 files".
pub fn files_word(n: usize) -> String {
    if n == 1 {
        "1 file".into()
    } else {
        format!("{n} files")
    }
}

/// "850 KiB", "1.2 GiB".
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit + 1 < UNITS.len() {
        v /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", UNITS[unit])
    }
}

/// "under 1 s", "12 s", "3:05", "1:02:03".
pub fn duration(seconds: f64) -> String {
    if seconds > 0.0 && seconds < 0.5 {
        return "under 1 s".into();
    }
    let s = seconds.max(0.0).round() as u64;
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{}:{:02}", s / 60, s % 60),
        _ => format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::{TileGrid, Work};

    #[test]
    fn sizes_and_durations_read_well() {
        assert_eq!(bytes(512), "512 B");
        assert_eq!(bytes(3 << 20), "3.0 MiB");
        assert_eq!(bytes((1 << 30) + (1 << 29)), "1.5 GiB");
        assert_eq!(duration(4.4), "4 s");
        assert_eq!(duration(185.0), "3:05");
        assert_eq!(duration(3723.0), "1:02:03");
        assert_eq!(duration(-3.0), "0 s");
        assert_eq!(duration(0.2), "under 1 s");
        assert_eq!(files_word(1), "1 file");
        assert_eq!(files_word(0), "0 files");
    }

    #[test]
    fn a_running_build_names_its_node_and_its_time() {
        let mut p = BuildProgress {
            estimate_s: Some(100.0),
            ..BuildProgress::default()
        };
        assert_eq!(time_text(&p, 1.0), "Elapsed 1 s, remaining 1:39.");
        assert_eq!(work_text(&p), None);
        p.grid = TileGrid::new([4, 4], 1, 1);
        p.work = Some(Work {
            node: "Volcano".into(),
            nodes_done: 3,
            nodes: 21,
            tiles: 4,
        });
        assert_eq!(time_text(&p, 200.0), "0 of 16 tiles. Elapsed 3:20.");
        assert_eq!(
            work_text(&p).as_deref(),
            Some("Volcano runs now. 3 of 21 nodes are ready.")
        );
        let m = MemoryProblem {
            needed: 12 << 30,
            free: 9 << 30,
            node: "Volcano".into(),
            smaller: Vec::new(),
        };
        assert_eq!(
            memory_text(&m),
            "Not enough memory. This build needs 12.0 GiB, and 9.0 GiB is free. Volcano needs \
             the most. Close other programs, or use a smaller size."
        );
    }

    #[test]
    fn grouped_tiles_are_done_only_when_every_tile_is() {
        let mut g = TileGrid::new([4, 4], 1, 1);
        assert_eq!(group_state(&g, 0, 0, 2), TileState::Pending);
        g.finish(0, 0, false);
        assert_eq!(group_state(&g, 0, 0, 2), TileState::Partial);
        for (x, y) in [(1, 0), (0, 1), (1, 1)] {
            g.finish(x, y, true);
        }
        assert_eq!(group_state(&g, 0, 0, 2), TileState::Done);
        assert_eq!(group_state(&g, 2, 2, 2), TileState::Pending);
    }

    #[test]
    fn the_tiling_readout_says_when_a_build_is_one_request() {
        let mut e = ProfileEditor::default();
        assert_eq!(tiling_readout(&e, None), "One request");
        e.profile.res = 8192;
        assert!(tiling_readout(&e, None).contains("always tiled"));
        let s = PlanSummary {
            tiles: 16,
            tile_px: 2048,
            halo: 0.25,
            ..PlanSummary::default()
        };
        assert!(tiling_readout(&e, Some(&s)).starts_with("16 tiles of 2048 px, halo up to 25 %"));
    }
}

#[cfg(test)]
mod area_map_tests {
    use super::*;
    use terrane_core::region::DRect;

    #[test]
    fn the_area_map_has_the_shape_of_the_world() {
        let of = |w: f64, h: f64| {
            let world = DRect::new(glam::DVec2::ZERO, glam::DVec2::new(w, h));
            area_map_size(&world, 200.0)
        };
        assert_eq!(of(16_384.0, 16_384.0), vec2(200.0, 200.0));
        assert_eq!(of(16_384.0, 12_288.0), vec2(200.0, 150.0));
        assert_eq!(of(8000.0, 16_000.0), vec2(100.0, 200.0));
        assert_eq!(of(16.0, 262_144.0), vec2(metrics::MIN_TARGET, 200.0));
    }
}
