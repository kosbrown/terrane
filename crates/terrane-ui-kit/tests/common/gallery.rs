//! The kit gallery (K1): every base widget in a layout modelled on the Main screen of the
//! approved mockup (toolbar, library sidebar, canvas, inspector, status bar). Used by the
//! snapshot tests (tests/kit.rs) and by the gallery window (examples/gallery.rs).

#![allow(dead_code)]

use egui::{Color32, CornerRadius, Frame, Margin, Stroke, Ui};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::controls::{
    self, Button, ButtonKind, IconButton, checkbox, key_cap, section_header, tag,
};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Category, DataKind, Status, metrics};
use terrane_ui_kit::widgets::banner::Banner;
use terrane_ui_kit::widgets::context_menu::context_menu;
use terrane_ui_kit::widgets::disclosure::Disclosure;
use terrane_ui_kit::widgets::empty_state::EmptyState;
use terrane_ui_kit::widgets::popover::popover;
use terrane_ui_kit::widgets::popup_menu::PopupMenu;
use terrane_ui_kit::widgets::progress::Progress;
use terrane_ui_kit::widgets::search_field::SearchField;
use terrane_ui_kit::widgets::segmented::Segmented;
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole, SheetResponse};
use terrane_ui_kit::widgets::slider_field::SliderField;
use terrane_ui_kit::widgets::stepper_field::StepperField;
use terrane_ui_kit::widgets::thumbnail::Thumbnail;
use terrane_ui_kit::widgets::toast::Toasts;
use terrane_ui_kit::widgets::toolbar_overflow::{ToolItem, toolbar};
use terrane_ui_kit::widgets::tooltip::tooltip;

/// Everything the gallery edits.
pub struct GalleryState {
    pub search: String,
    pub sidebar_tab: usize,
    pub inspector_tab: usize,
    pub tool: usize,
    pub preview: usize,
    pub profile: usize,
    pub resolution: usize,
    pub duration: f64,
    pub rainfall: f64,
    pub capacity: f64,
    pub talus: f64,
    pub keep_volume: bool,
    pub seed: f64,
    pub thumb: usize,
    pub clicks: Vec<String>,
    pub show_sheet: bool,
    pub sheet_result: Option<SheetResponse>,
    pub toasts: Toasts,
}

impl Default for GalleryState {
    fn default() -> Self {
        Self {
            search: String::new(),
            sidebar_tab: 0,
            inspector_tab: 0,
            tool: 0,
            preview: 2,
            profile: 1,
            resolution: 0,
            duration: 0.62,
            rainfall: 0.40,
            capacity: 0.55,
            talus: 34.0,
            keep_volume: true,
            seed: 48213.0,
            thumb: 0,
            clicks: Vec::new(),
            show_sheet: false,
            sheet_result: None,
            toasts: Toasts::new(),
        }
    }
}

pub const TOOLS: [(&str, Icon, &str); 5] = [
    ("Navigate", Icon::Pointer, "V"),
    ("Move", Icon::Move, "M"),
    ("Path", Icon::Path, "P"),
    ("Paint", Icon::Brush, "B"),
    ("Region", Icon::Region, "G"),
];

fn kind_chip(ui: &mut Ui, kind: DataKind) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let (r, _) = ui.allocate_exact_size(
            egui::vec2(metrics::PORT, metrics::PORT),
            egui::Sense::hover(),
        );
        ui.painter().circle(
            r.center(),
            metrics::PORT * 0.5,
            t.kind_color(kind),
            Stroke::new(1.0, t.canvas),
        );
        ui.label(TextRole::Caption.rich(kind.label()).color(t.text_secondary));
    });
}

fn category_row(ui: &mut Ui, cat: Category, label: &str, selected: bool) {
    let t = tokens(ui.ctx());
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(w, metrics::CONTROL_HEIGHT_DENSE),
        egui::Sense::click(),
    );
    let fill = if selected {
        t.tint_over(t.panel)
    } else if resp.hovered() {
        t.row_hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter()
        .rect_filled(rect, CornerRadius::same(metrics::RADIUS_CONTROL), fill);
    let sq = egui::Rect::from_center_size(
        egui::pos2(rect.left() + 12.0, rect.center().y),
        egui::Vec2::splat(metrics::CATEGORY_SQUARE),
    );
    ui.painter()
        .rect_filled(sq, CornerRadius::same(2), t.category_color(cat));
    controls::paint_text(
        ui,
        sq.right() + 8.0,
        rect.center().y,
        label,
        TextRole::Body,
        t.text,
    );
    terrane_ui_kit::hit::HitRegistry::register(
        ui.ctx(),
        terrane_ui_kit::hit::HitEntry::from_response(
            label,
            terrane_ui_kit::hit::HitRole::Row,
            &resp,
        )
        .with_selected(selected),
    );
}

fn top_bar(ui: &mut Ui, s: &mut GalleryState) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if ui
            .add(
                Button::new("Node")
                    .icon(Icon::Plus)
                    .shortcut("Tab")
                    .dense(true),
            )
            .clicked()
        {
            s.clicks.push("Node".into());
        }
        controls::separator(ui);
        let items: Vec<ToolItem> = TOOLS
            .iter()
            .enumerate()
            .map(|(i, (l, ic, k))| {
                ToolItem::new(*l)
                    .icon(*ic)
                    .shortcut(*k)
                    .selected(i == s.tool)
            })
            .collect();
        let tb = toolbar(ui, "Tools", &items, Some(560.0));
        if let Some(i) = tb.clicked {
            s.tool = i;
        }
        controls::separator(ui);
        ui.label(
            TextRole::Label
                .rich("Preview")
                .color(tokens(ui.ctx()).text_secondary),
        );
        let opts = ["512", "1024", "2048", "4096"];
        ui.add(PopupMenu::new("Preview resolution", &mut s.preview, &opts));
        let pin = ui.add(IconButton::new(Icon::Pin, "Pin node"));
        let _ = tooltip(pin, "Pin node", Some("Ctrl P"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add(Button::primary("Build").dense(true)).clicked() {
                s.clicks.push("Build".into());
            }
            let profiles = ["Draft 1K", "Draft 4K", "Final 8K"];
            ui.add(PopupMenu::new("Profile", &mut s.profile, &profiles));
            ui.label(
                TextRole::Label
                    .rich("Profile")
                    .color(tokens(ui.ctx()).text_secondary),
            );
        });
    });
}

fn sidebar(ui: &mut Ui, s: &mut GalleryState) {
    let t = tokens(ui.ctx());
    ui.spacing_mut().item_spacing.y = 4.0;
    let tabs = ["Nodes", "Templates", "Colors"];
    ui.add(Segmented::new("Sidebar", &mut s.sidebar_tab, &tabs));
    ui.add_space(4.0);
    ui.label(TextRole::Label.rich("Search").color(t.text_secondary));
    ui.add(SearchField::new(&mut s.search, "Find a node").label("Find a node"));
    ui.add_space(4.0);
    Disclosure::new("Landform").show(ui, |ui| {
        for (i, n) in ["Mountain", "Canyon", "Ridge", "Crater"].iter().enumerate() {
            category_row(ui, Category::Landform, n, i == 0);
        }
    });
    Disclosure::new("Erosion").show(ui, |ui| {
        for n in ["Hydraulic Erosion", "Thermal Erosion"] {
            category_row(ui, Category::Erosion, n, false);
        }
    });
    Disclosure::new("Water")
        .default_open(false)
        .show(ui, |_| {});
    Disclosure::new("Rock")
        .default_open(false)
        .trailing("3")
        .show(ui, |_| {});
}

fn inspector(ui: &mut Ui, s: &mut GalleryState) {
    let t = tokens(ui.ctx());
    ui.spacing_mut().item_spacing.y = 6.0;
    let tabs = ["Node", "Build", "View"];
    ui.add(Segmented::new("Inspector", &mut s.inspector_tab, &tabs));
    ui.horizontal(|ui| {
        ui.label(TextRole::Title.rich("Hydraulic Erosion").color(t.text));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            tag(ui, "Cached", Some(Status::Ok));
        });
    });
    ui.horizontal(|ui| {
        ui.label(TextRole::Label.rich("Resolution").color(t.text_secondary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let opts = ["No override", "512", "1024", "2048"];
            ui.add(PopupMenu::new("Resolution", &mut s.resolution, &opts));
        });
    });
    Disclosure::new("Water").show(ui, |ui| {
        ui.add(SliderField::new("Duration", &mut s.duration, 0.0..=1.0).step(0.01));
        ui.add(SliderField::new("Rainfall", &mut s.rainfall, 0.0..=1.0).step(0.01));
    });
    Disclosure::new("Sediment").show(ui, |ui| {
        ui.add(SliderField::new("Carry capacity", &mut s.capacity, 0.0..=1.0).step(0.01));
        ui.add(
            SliderField::new("Talus angle", &mut s.talus, 0.0..=60.0)
                .step(1.0)
                .decimals(0)
                .suffix("°"),
        );
        checkbox(ui, &mut s.keep_volume, "Keep volume");
    });
    ui.horizontal(|ui| {
        ui.label(TextRole::Label.rich("Seed").color(t.text_secondary));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let dice = ui.add(Button::new("Dice").icon(Icon::Dice).dense(true));
            if dice.clicked() {
                s.seed = (s.seed * 7.0 + 13.0) % 100_000.0;
            }
            ui.add(StepperField::new("Seed", &mut s.seed, 0.0..=99_999.0).width(64.0));
        });
    });
    let b = Banner::new(
        Status::Error,
        "Segment 5 to 6 climbs 14 %. The limit is 10 %.",
    )
    .word("1 issue")
    .action("Assist route 5 to 6", ButtonKind::Secondary)
    .show(ui);
    if b.action {
        s.clicks.push("Assist".into());
    }
    section_header(ui, "Outputs");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for (i, n) in ["Height", "Flow", "Wear", "Deposit"].iter().enumerate() {
            let r = ui.add(
                Thumbnail::new(None, *n)
                    .selected(i == s.thumb)
                    .size(egui::Vec2::splat(56.0)),
            );
            if r.clicked() {
                s.thumb = i;
            }
        }
    });
    ui.label(
        TextRole::Caption
            .rich("Rivers come from the 1024 simulation.")
            .color(t.text_secondary),
    );
}

fn showcase(ui: &mut Ui, s: &mut GalleryState) {
    let t = tokens(ui.ctx());
    ui.spacing_mut().item_spacing = egui::vec2(8.0, 10.0);
    section_header(ui, "Buttons");
    ui.horizontal(|ui| {
        ui.add(Button::primary("Build"));
        ui.add(Button::new("Show log"));
        ui.add(Button::new("Folder").icon(Icon::Folder));
        ui.add(Button::new("Cancel").kind(ButtonKind::Plain));
        ui.add(Button::new("Delete").kind(ButtonKind::Destructive));
        ui.add(Button::new("Top").selected(true).dense(true));
        ui.add_enabled(false, Button::new("Disabled"));
        ui.add(IconButton::new(Icon::Settings, "Settings"));
        ui.add(IconButton::new(Icon::Grid, "Grid").selected(true));
    });
    ui.horizontal(|ui| {
        let open = ui.add(Button::new("Open sheet").dense(true));
        if open.clicked() {
            s.show_sheet = true;
        }
        let ctxr = ui.add(Button::new("Context menu").dense(true));
        if let Some(c) = context_menu(ui, &ctxr, |m| {
            m.item("Copy", Some("Ctrl C"));
            m.item("Paste", Some("Ctrl V"));
            m.separator();
            m.destructive("Delete", Some("Del"));
        }) {
            s.clicks.push(c);
        }
    });
    section_header(ui, "Tags, keys, kinds");
    ui.horizontal(|ui| {
        tag(ui, "Draft", None);
        tag(ui, "Pinned", Some(Status::Info));
        tag(ui, "Passed", Some(Status::Ok));
        tag(ui, "Stale", Some(Status::Warning));
        tag(ui, "Over limit", Some(Status::Error));
        ui.add_space(8.0);
        key_cap(ui, "Ctrl");
        key_cap(ui, "B");
        ui.add_space(8.0);
        for k in DataKind::ALL {
            kind_chip(ui, k);
        }
    });
    ui.horizontal(|ui| {
        for c in Category::ALL {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let (r, _) = ui.allocate_exact_size(egui::Vec2::splat(8.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(r, CornerRadius::same(2), t.category_color(c));
                ui.label(TextRole::Caption.rich(c.label()).color(t.text_secondary));
            });
        }
    });
    section_header(ui, "Progress");
    ui.add(Progress::new(Some(0.37)).label("Building").width(360.0));
    ui.add(Progress::new(None).label("Solving").width(360.0));
    section_header(ui, "Toolbar overflow at 260 px");
    let items: Vec<ToolItem> = TOOLS
        .iter()
        .map(|(l, ic, k)| ToolItem::new(*l).icon(*ic).shortcut(*k))
        .collect();
    let tb = toolbar(ui, "Narrow tools", &items, Some(260.0));
    if let Some(i) = tb.clicked {
        s.clicks.push(format!("narrow {i}"));
    }
    section_header(ui, "Popover and empty state");
    ui.horizontal(|ui| {
        let anchor = ui.add(Button::new("Brush").icon(Icon::Paintbrush).dense(true));
        let _ = popover(&anchor, "Brush options", 220.0, |ui| {
            ui.add(SliderField::new("Size", &mut s.capacity, 0.0..=1.0));
        });
    });
    Frame::new()
        .fill(t.panel)
        .stroke(Stroke::new(1.0, t.separator))
        .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(360.0);
            if let Some(r) = EmptyState::new(
                Icon::Workflow,
                "No nodes yet",
                "Drag a node to the graph, or press Tab.",
            )
            .action("Add a node")
            .show(ui)
                && r.clicked()
            {
                s.clicks.push("Add a node".into());
            }
        });
}

/// The whole gallery.
pub fn gallery(root: &mut Ui, s: &mut GalleryState) {
    let ctx = root.ctx().clone();
    let ctx = &ctx;
    let t = tokens(ctx);
    ctx.layer_painter(egui::LayerId::background())
        .rect_filled(ctx.content_rect(), 0.0, t.window);
    let bar = |fill: Color32| {
        Frame::new()
            .fill(fill)
            .inner_margin(Margin::symmetric(8, 4))
    };
    egui::Panel::top("gallery-top")
        .frame(bar(t.panel).stroke(Stroke::new(1.0, t.separator)))
        .show(root, |ui| top_bar(ui, s));
    egui::Panel::bottom("gallery-status")
        .frame(bar(t.window))
        .show(root, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    TextRole::Caption
                        .rich("Ready · Preview 3.3 s · Cache 2.1 of 7.5 GB")
                        .color(t.text_secondary),
                );
                key_cap(ui, "V");
                ui.label(TextRole::Caption.rich("navigate").color(t.text_secondary));
                key_cap(ui, "Ctrl");
                key_cap(ui, "B");
                ui.label(TextRole::Caption.rich("build").color(t.text_secondary));
            });
        });
    egui::Panel::left("gallery-sidebar")
        .exact_size(230.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(t.panel)
                .inner_margin(Margin::same(10))
                .stroke(Stroke::new(1.0, t.separator)),
        )
        .show(root, |ui| sidebar(ui, s));
    egui::Panel::right("gallery-inspector")
        .exact_size(300.0)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(t.panel)
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0, t.separator)),
        )
        .show(root, |ui| inspector(ui, s));
    egui::CentralPanel::default()
        .frame(Frame::new().fill(t.canvas).inner_margin(Margin::same(16)))
        .show(root, |ui| showcase(ui, s));
    if s.show_sheet {
        let r = Sheet::new("gallery-sheet", "Delete 3 nodes?")
            .message("The nodes and their wires are removed. You can undo this.")
            .button("Delete", SheetButtonRole::Destructive)
            .button("Cancel", SheetButtonRole::Cancel)
            .show(ctx, |_| {});
        if r.cancelled || r.pressed.is_some() {
            s.show_sheet = false;
            s.sheet_result = Some(r);
        }
    }
    let _ = s.toasts.show(ctx, 36.0);
    let _ = icons::LICENSE;
}
