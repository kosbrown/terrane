//! The toolbar (plan 4 "Toolbar"): sidebar toggle; `+ Node`; the tool control Navigate, Move,
//! Path, Paint, Region (a tool is disabled with an explaining tooltip when the selected node has
//! no matching parameter); preview resolution and pin; profile pull-down and Build (a progress
//! capsule with Cancel while a build runs); inspector toggle.
//!
//! Width: items show icon and text label from 1300 px of window width; below 1300 px the labels
//! hide (icons with tooltips); below 1150 px the least used items (preview resolution, pin and
//! profile) move into a `>>` overflow menu ("More toolbar items").

use egui::{Align, Layout, Ui};
use terrane_app_core::action::{Action, Tool};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_core::params::ParamKind;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button, IconButton};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::widgets::popup_menu::{MenuItem, PopupMenu};
use terrane_ui_kit::widgets::tooltip::tooltip;

/// Panel id of the toolbar.
pub const PANEL_ID: PanelId = PanelId("toolbar");

/// Window width from which items show text labels.
pub const LABELS_MIN_WIDTH: f32 = 1300.0;
/// Window width below which the least used items move into the overflow menu.
pub const OVERFLOW_BELOW_WIDTH: f32 = 1150.0;
/// HitRegistry label of the overflow button.
pub const MORE_LABEL: &str = "More toolbar items";

/// Preview resolutions offered (pixels across the world).
pub const PREVIEW_RES: [u32; 4] = [512, 1024, 2048, 4096];
/// Build profiles (approved names, docs/names.md).
pub const PROFILES: [&str; 7] = [
    "Draft 1K",
    "Preview 4K",
    "Final 8K",
    "Large 16K",
    "Huge 64K",
    "World 256K",
    "Region x4",
];

/// The tools, with their keys (plan 4: V, W, P, B, G).
pub const TOOLS: [(Tool, Icon, &str); 5] = [
    (Tool::Navigate, Icon::Pointer, "V"),
    (Tool::Move, Icon::Move, "W"),
    (Tool::Path, Icon::Path, "P"),
    (Tool::Paint, Icon::Brush, "B"),
    (Tool::Region, Icon::Region, "G"),
];

/// Items that can move into the overflow menu, least used first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Overflow {
    PreviewRes,
    Pin,
    Profile,
}

impl Overflow {
    /// The order in which items leave the bar.
    pub const ORDER: [Overflow; 3] = [Overflow::PreviewRes, Overflow::Pin, Overflow::Profile];

    pub const fn label(self) -> &'static str {
        match self {
            Overflow::PreviewRes => "Preview resolution",
            Overflow::Pin => "Pin preview",
            Overflow::Profile => "Profile",
        }
    }
}

/// What the toolbar shows at a window width.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolbarLayout {
    /// Text labels next to the icons.
    pub labels: bool,
    /// Items in the overflow menu (empty: no `>>` button).
    pub overflow: Vec<Overflow>,
}

/// The layout for a window `width` in points.
pub fn layout_for(width: f32) -> ToolbarLayout {
    ToolbarLayout {
        labels: width >= LABELS_MIN_WIDTH,
        overflow: if width < OVERFLOW_BELOW_WIDTH {
            Overflow::ORDER.to_vec()
        } else {
            Vec::new()
        },
    }
}

/// The selected build profile (shared with the build panel through `Extensions`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildProfileChoice(pub usize);

impl Default for BuildProfileChoice {
    /// Draft 1K.
    fn default() -> Self {
        Self(0)
    }
}

impl BuildProfileChoice {
    pub fn name(self) -> &'static str {
        PROFILES.get(self.0).copied().unwrap_or(PROFILES[0])
    }
}

/// Whether a tool can work on the selected node, and why not.
pub fn tool_state(app: &AppState, tool: Tool) -> Result<(), String> {
    let want: fn(&ParamKind) -> bool = match tool {
        Tool::Navigate => return Ok(()),
        Tool::Move => |k| matches!(k, ParamKind::Transform2D | ParamKind::Transform3D),
        Tool::Path => |k| matches!(k, ParamKind::Paths { .. }),
        Tool::Paint => |k| matches!(k, ParamKind::Paint { .. }),
        Tool::Region => |k| matches!(k, ParamKind::Region),
        // not in the bar: the Inspector, the Terrain menu and the key T start it
        Tool::Places => return Ok(()),
    };
    let what = match tool {
        Tool::Move => "a transform",
        Tool::Path => "a path",
        Tool::Paint => "a paint",
        Tool::Region => "a region",
        Tool::Navigate | Tool::Places => "",
    };
    let Some(sel) = app.selection.primary() else {
        return Err(format!(
            "{}: select a node with {what} parameter first.",
            tool.label()
        ));
    };
    let spec = app
        .doc
        .project
        .graph
        .nodes
        .get(&sel)
        .and_then(|n| app.registry().spec(&n.type_id));
    match spec {
        Some(s) if s.params.iter().any(|p| want(&p.kind)) => Ok(()),
        Some(s) => Err(format!(
            "{}: {} has no {} parameter.",
            tool.label(),
            s.label,
            &what[2..]
        )),
        None => Err(format!(
            "{}: the selected node is not installed.",
            tool.label()
        )),
    }
}

/// The toolbar panel.
#[derive(Default)]
pub struct ToolbarPanel {
    width: f32,
}

impl ToolbarPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Actions for a hidden sidebar: show it and hand the action on (A1 forwards Library search
    /// and Add node to the sidebar, which draws nothing while hidden).
    fn wake_sidebar(cx: &mut AppCtx<'_>) {
        if cx.app.ui.sidebar_visible {
            return;
        }
        let acts = cx.app.take_panel_actions(crate::sidebar::PANEL_ID);
        if acts.is_empty() {
            return;
        }
        cx.app.ui.sidebar_visible = true;
        for a in acts {
            cx.app.post_to_panel(crate::sidebar::PANEL_ID, a);
        }
    }
}

/// Spec 6: the hit area of a toolbar button is the full height of the 44 pt bar. The button
/// keeps its drawn size; two bands above and below it (inside the bar) also take the click.
/// The bands are not focus stops and are not HitRegistry targets, so the Tab order, the
/// AccessKit tree and the scripts stay the same. A disabled button gets no bands.
fn full_height(ui: &Ui, r: egui::Response) -> egui::Response {
    if !r.enabled() {
        return r;
    }
    let bar = ui.clip_rect();
    let x = r.rect.x_range();
    let mut out = r.clone();
    for (i, y) in [bar.top()..=r.rect.top(), r.rect.bottom()..=bar.bottom()]
        .into_iter()
        .enumerate()
    {
        if y.end() - y.start() > 0.5 {
            let band = egui::Rect::from_x_y_ranges(x, y);
            out = out.union(ui.interact(band, r.id.with(("bar_hit", i)), egui::Sense::CLICK));
        }
    }
    out
}

fn icon_or_label(
    ui: &mut Ui,
    labels: bool,
    icon: Icon,
    label: &str,
    keys: Option<&str>,
    selected: bool,
    enabled: bool,
) -> egui::Response {
    if labels {
        let mut b = Button::new(label)
            .icon(icon)
            .dense(true)
            .kind(controls::ButtonKind::Plain)
            .selected(selected);
        if let Some(k) = keys {
            b = b.shortcut(k);
        }
        let r = ui.add_enabled(enabled, b);
        tooltip(full_height(ui, r), label, keys)
    } else {
        let r = ui.add_enabled(
            enabled,
            IconButton::new(icon, label)
                .selected(selected)
                .tooltip(false),
        );
        tooltip(full_height(ui, r), label, keys)
    }
}

impl Panel for ToolbarPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        "Toolbar"
    }
    fn slot(&self) -> Slot {
        Slot::Toolbar
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        Self::wake_sidebar(cx);
        let width = ui.ctx().content_rect().width();
        self.width = width;
        let lay = layout_for(width);
        let mut profile = *cx.ext.get_or_default::<BuildProfileChoice>();
        let tools_enabled = ui
            .horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                left_group(ui, cx, lay.labels);
                controls::separator(ui);
                let tools_enabled = tool_buttons(ui, cx, lay.labels);
                controls::separator(ui);
                if !lay.overflow.contains(&Overflow::PreviewRes) {
                    preview_res_menu(ui, cx, lay.labels);
                }
                if !lay.overflow.contains(&Overflow::Pin) {
                    pin_button(ui, cx, lay.labels);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    right_group(ui, cx, &lay, &mut profile);
                });
                tools_enabled
            })
            .inner;
        *cx.ext.get_or_default::<BuildProfileChoice>() = profile;
        let probe = serde_json::json!({
            "width": width,
            "labels": lay.labels,
            "overflow": lay.overflow.iter().map(|o| o.label()).collect::<Vec<_>>(),
            "tools": tools_enabled,
            "profile": profile.name(),
        });
        cx.ext
            .get_or_default::<ScriptProbes>()
            .set("toolbar", probe);
    }
}

/// The sidebar toggle and the `+ Node` button.
fn left_group(ui: &mut Ui, cx: &mut AppCtx<'_>, labels: bool) {
    let r = ui.add(
        IconButton::new(Icon::Menu, "Sidebar")
            .selected(cx.app.ui.sidebar_visible)
            .tooltip(false),
    );
    if tooltip(full_height(ui, r), "Sidebar", Some("Ctrl Alt S")).clicked() {
        cx.app.queue(Action::ToggleSidebar);
    }
    let mut b = Button::new("Node").icon(Icon::Plus).dense(true);
    if labels {
        b = b.shortcut("Tab");
    }
    let r = ui.add(b);
    if tooltip(full_height(ui, r), "Add a node", Some("Tab")).clicked() {
        cx.app.queue(Action::AddNodeDialog);
    }
}

/// The tool buttons; a tool that cannot work on the selected node is disabled and says why.
/// Returns whether each tool is enabled, by label, for the probe.
fn tool_buttons(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    labels: bool,
) -> serde_json::Map<String, serde_json::Value> {
    let mut tools_enabled = serde_json::Map::new();
    for (tool, icon, key) in TOOLS {
        let state = tool_state(cx.app, tool);
        tools_enabled.insert(tool.label().into(), state.is_ok().into());
        let r = icon_or_label(
            ui,
            labels,
            icon,
            tool.label(),
            Some(key),
            cx.app.ui.tool == tool,
            state.is_ok(),
        );
        let r = match &state {
            Err(why) => r.on_disabled_hover_text(why),
            Ok(()) => r,
        };
        if r.clicked() {
            cx.app.queue(Action::Tool(tool));
        }
    }
    tools_enabled
}

/// The preview resolution pop-up. A cap that is not one of [`PREVIEW_RES`] (set in the
/// preferences) shows as an extra, last entry.
fn preview_res_menu(ui: &mut Ui, cx: &mut AppCtx<'_>, labels: bool) {
    let t = tokens(ui.ctx());
    let res_cap = cx.app.prefs.preview.res_cap;
    let mut res_idx = PREVIEW_RES
        .iter()
        .position(|r| *r == res_cap)
        .unwrap_or(PREVIEW_RES.len());
    let res_labels: Vec<String> = PREVIEW_RES
        .iter()
        .map(|r| r.to_string())
        .chain(std::iter::once(res_cap.to_string()))
        .collect();
    let res_opts: Vec<&str> = res_labels.iter().map(String::as_str).collect();
    if labels {
        ui.label(TextRole::Label.rich("Preview").color(t.text_secondary));
    }
    let n = if res_idx < PREVIEW_RES.len() {
        PREVIEW_RES.len()
    } else {
        res_opts.len()
    };
    let r = ui.add(PopupMenu::new(
        Overflow::PreviewRes.label(),
        &mut res_idx,
        &res_opts[..n],
    ));
    if r.changed()
        && let Some(v) = PREVIEW_RES.get(res_idx)
    {
        cx.app.queue(Action::PreviewRes(*v));
    }
}

/// The pin button.
fn pin_button(ui: &mut Ui, cx: &mut AppCtx<'_>, labels: bool) {
    let r = icon_or_label(
        ui,
        labels,
        Icon::Pin,
        if labels { "Pin" } else { "Pin preview" },
        Some("Ctrl P"),
        cx.app.pinned.is_some(),
        true,
    );
    if r.clicked() {
        cx.app.queue(Action::PinPreview);
    }
}

/// The right-hand group, laid out right to left: the inspector toggle, Build (or Cancel while a
/// build runs), the profile pop-up and the overflow button.
fn right_group(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    lay: &ToolbarLayout,
    profile: &mut BuildProfileChoice,
) {
    let r = ui.add(
        IconButton::new(Icon::Sliders, "Inspector")
            .selected(cx.app.ui.inspector_visible)
            .tooltip(false),
    );
    if tooltip(full_height(ui, r), "Inspector", Some("Ctrl Alt I")).clicked() {
        cx.app.queue(Action::ToggleInspector);
    }
    build_controls(ui, cx, lay.labels);
    if !lay.overflow.contains(&Overflow::Profile) {
        profile_menu(ui, lay.labels, profile);
    }
    if !lay.overflow.is_empty() {
        overflow_menu(ui, cx, &lay.overflow, profile);
    }
}

/// Build, or Cancel and a "Building" tag while a build runs.
fn build_controls(ui: &mut Ui, cx: &mut AppCtx<'_>, labels: bool) {
    if cx.app.bridge.build_running() {
        let r = ui.add(Button::new("Cancel").dense(true));
        if full_height(ui, r).clicked() {
            cx.app.queue(Action::CancelBuild);
        }
        controls::tag(ui, "Building", Some(terrane_ui_kit::tokens::Status::Info));
    } else {
        let mut b = Button::primary("Build").dense(true);
        if labels {
            b = b.shortcut("Ctrl B");
        }
        let r = ui.add(b);
        if tooltip(full_height(ui, r), "Build", Some("Ctrl B")).clicked() {
            cx.app.queue(Action::Build);
        }
    }
}

/// The profile pop-up (right to left: the pop-up, then its label).
fn profile_menu(ui: &mut Ui, labels: bool, profile: &mut BuildProfileChoice) {
    let t = tokens(ui.ctx());
    let mut i = profile.0;
    if ui
        .add(PopupMenu::new(Overflow::Profile.label(), &mut i, &PROFILES))
        .changed()
    {
        *profile = BuildProfileChoice(i);
    }
    if labels {
        ui.label(TextRole::Label.rich("Profile").color(t.text_secondary));
    }
}

/// The `>>` button and its menu of the items that left the bar.
fn overflow_menu(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    items: &[Overflow],
    profile: &mut BuildProfileChoice,
) {
    let more = ui.add(IconButton::new(Icon::More, MORE_LABEL));
    let _ = egui::Popup::menu(&more).show(|ui| {
        ui.set_min_width(200.0);
        for o in items {
            match o {
                Overflow::Pin => overflow_pin(ui, cx),
                Overflow::PreviewRes => overflow_preview_res(ui, cx),
                Overflow::Profile => overflow_profile(ui, profile),
            }
        }
    });
}

/// "Pin preview" in the overflow menu.
fn overflow_pin(ui: &mut Ui, cx: &mut AppCtx<'_>) {
    let item = MenuItem::new("Pin preview")
        .icon(Icon::Pin)
        .shortcut("Ctrl P")
        .checked(cx.app.pinned.is_some());
    if ui.add(item).clicked() {
        cx.app.queue(Action::PinPreview);
    }
}

/// The preview resolutions in the overflow menu.
fn overflow_preview_res(ui: &mut Ui, cx: &mut AppCtx<'_>) {
    let res_cap = cx.app.prefs.preview.res_cap;
    crate::util::caption(ui, "Preview resolution");
    for r in PREVIEW_RES {
        if ui
            .add(MenuItem::new(format!("{r} px")).checked(r == res_cap))
            .clicked()
        {
            cx.app.queue(Action::PreviewRes(r));
        }
    }
}

/// The build profiles in the overflow menu.
fn overflow_profile(ui: &mut Ui, profile: &mut BuildProfileChoice) {
    crate::util::caption(ui, "Profile");
    for (i, p) in PROFILES.iter().enumerate() {
        if ui.add(MenuItem::new(*p).checked(i == profile.0)).clicked() {
            *profile = BuildProfileChoice(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use terrane_core::graph::NodeDoc;
    use terrane_core::registry::Registry;

    #[test]
    fn the_layout_follows_the_window_width() {
        let wide = layout_for(1600.0);
        assert!(wide.labels && wide.overflow.is_empty());
        let mid = layout_for(1200.0);
        assert!(!mid.labels && mid.overflow.is_empty());
        let narrow = layout_for(1100.0);
        assert!(!narrow.labels);
        assert_eq!(narrow.overflow, Overflow::ORDER);
        assert!(layout_for(1300.0).labels);
        assert!(layout_for(1150.0).overflow.is_empty());
        assert_eq!(Overflow::Pin.label(), "Pin preview");
        assert_eq!(BuildProfileChoice::default().name(), "Draft 1K");
        assert_eq!(BuildProfileChoice(99).name(), "Draft 1K");
        assert_eq!(BuildProfileChoice(2).name(), "Final 8K");
    }

    #[test]
    fn tools_need_a_matching_parameter() {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        let reg = Arc::new(r);
        let mut app = AppState::new(reg.clone());
        assert!(tool_state(&app, Tool::Navigate).is_ok());
        let e = tool_state(&app, Tool::Paint).unwrap_err();
        assert!(e.contains("select a node with a paint parameter"), "{e}");
        let id = app.doc.project.graph.add_node(NodeDoc::new("trial.noise"));
        app.selection.select(id);
        let e = tool_state(&app, Tool::Path).unwrap_err();
        assert_eq!(e, "Path: Trial Noise has no path parameter.");
        // find a node with each kind among the trial and fixture nodes
        for (tool, want) in [
            (Tool::Move, "transform"),
            (Tool::Path, "path"),
            (Tool::Paint, "paint"),
            (Tool::Region, "region"),
        ] {
            let with = reg.iter().find(|n| {
                let mut a = AppState::new(reg.clone());
                let id = a.doc.project.graph.add_node(NodeDoc::new(n.spec().type_id));
                a.selection.select(id);
                tool_state(&a, tool).is_ok()
            });
            assert!(with.is_some(), "a trial node has a {want} parameter");
        }
        let id = app.doc.project.graph.add_node(NodeDoc::new("gone.type"));
        app.selection.select(id);
        assert!(
            tool_state(&app, Tool::Move)
                .unwrap_err()
                .contains("not installed")
        );
        let p = ToolbarPanel::new();
        assert_eq!(p.id(), PANEL_ID);
        assert_eq!(p.slot(), Slot::Toolbar);
        assert_eq!(p.title(), "Toolbar");
    }
}
