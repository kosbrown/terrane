//! Editor widget tests (K2): kittest interaction tests for the colour well, gradient editor
//! (add, move and delete a stop by pointer and keyboard; drop target), curve editor (add, move
//! and delete a knot), angle dial, layer list (reorder by drag and by keyboard) and table editor
//! (edit a cell), plus snapshots of all editors in both themes (CPU renderer, no GPU).

mod common;

use common::soft_render::SoftRenderer;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use egui_kittest::Harness;
use terrane_color::{Gradient, Rgba};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::Theme;
use terrane_ui_kit::theme::controls;
use terrane_ui_kit::widgets::color_well::{ColorWell, hex_text};
use terrane_ui_kit::widgets::curve_editor::CurveEditor;
use terrane_ui_kit::widgets::dial::AngleDial;
use terrane_ui_kit::widgets::gradient_editor::{ColorDrop, GradientEditor};
use terrane_ui_kit::widgets::layer_list::{LayerEvent, LayerList, LayerRow};
use terrane_ui_kit::widgets::table_editor::{Cell, TableColumn, TableEditor, TableEvent};

const W: f32 = 900.0;
const H: f32 = 700.0;
const BLENDS: [&str; 4] = ["Normal", "Multiply", "Overlay", "Screen"];

struct Editors {
    color: Rgba,
    gradient: Gradient,
    curve: Vec<[f32; 2]>,
    angle: f64,
    layers: Vec<LayerRow>,
    layer_sel: Option<usize>,
    layer_events: Vec<LayerEvent>,
    columns: Vec<TableColumn>,
    rows: Vec<Vec<Cell>>,
    table_events: Vec<TableEvent>,
}

impl Default for Editors {
    fn default() -> Self {
        let hex = |s: &str| Rgba::from_hex(s).unwrap_or(Rgba::BLACK);
        let gradient = Gradient::from_colors_even(&[
            hex("#3E5B45"),
            hex("#8FB86A"),
            hex("#8A8378"),
            hex("#F4F4F2"),
        ])
        .unwrap_or_else(|_| Gradient::two(Rgba::BLACK, Rgba::WHITE));
        let mut layers = vec![
            LayerRow::new("Base palette"),
            LayerRow::new("Rock on slopes"),
            LayerRow::new("Water tint"),
            LayerRow::new("Mineral staining"),
        ];
        layers[2].opacity = 60.0;
        layers[3].opacity = 35.0;
        layers[3].blend = 1;
        Self {
            color: hex("#8A8378"),
            gradient,
            curve: vec![[0.0, 0.0], [0.4, 0.2], [1.0, 1.0]],
            angle: 45.0,
            layers,
            layer_sel: Some(3),
            layer_events: Vec::new(),
            columns: vec![
                TableColumn::float("Width", 0.0, 500.0, 1),
                TableColumn::float("Elevation", -100.0, 100.0, 1),
                TableColumn::bool("Smooth").width(56.0),
                TableColumn::choice("Mode", &["Add", "Max", "Min"]).width(72.0),
            ],
            rows: vec![
                vec![
                    Cell::Float(12.0),
                    Cell::Float(0.0),
                    Cell::Bool(true),
                    Cell::Choice(0),
                ],
                vec![
                    Cell::Float(18.5),
                    Cell::Float(4.0),
                    Cell::Bool(false),
                    Cell::Choice(1),
                ],
            ],
            table_events: Vec::new(),
        }
    }
}

fn showcase(ui: &mut egui::Ui, s: &mut Editors) {
    let t = terrane_ui_kit::theme::tokens(ui.ctx());
    ui.painter()
        .rect_filled(ui.ctx().content_rect(), 0.0, t.panel);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(24.0, 8.0);
        ui.allocate_ui(Vec2::new(400.0, H - 20.0), |ui| {
            ui.vertical(|ui| {
                ui.set_width(400.0);
                controls::section_header(ui, "Color");
                ui.add(ColorWell::new("Fill", &mut s.color));
                controls::section_header(ui, "Angle");
                ui.add(AngleDial::new("Direction", &mut s.angle));
                controls::section_header(ui, "Gradient");
                ui.add(GradientEditor::new("Gradient", &mut s.gradient));
                controls::section_header(ui, "Curve");
                ui.add(CurveEditor::new("Curve", &mut s.curve).height(150.0));
            });
        });
        ui.allocate_ui(Vec2::new(440.0, H - 20.0), |ui| {
            ui.vertical(|ui| {
                ui.set_width(440.0);
                controls::section_header(ui, "Color layers");
                let out = LayerList::new("Color layers", &mut s.layers, &mut s.layer_sel)
                    .blend_modes(&BLENDS)
                    .show(ui);
                s.layer_events.extend(out.events);
                controls::section_header(ui, "Knots");
                let out = TableEditor::new("Knots", &s.columns, &mut s.rows)
                    .max_rows(8)
                    .show(ui);
                s.table_events.extend(out.events);
            });
        });
    });
}

fn harness(theme: Theme) -> Harness<'static, Editors> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(W, H))
        .with_pixels_per_point(1.0)
        .renderer(SoftRenderer::new())
        .with_context_setup(move |ctx| theme.apply(ctx))
        .build_ui_state(showcase, Editors::default());
    h.run_ok();
    h
}

fn reg(h: &Harness<'_, Editors>) -> HitRegistry {
    HitRegistry::frame(&h.ctx)
}

fn entry(h: &Harness<'_, Editors>, label: &str) -> HitEntry {
    reg(h)
        .entries()
        .iter()
        .rev()
        .find(|e| e.label == label)
        .cloned()
        .unwrap_or_else(|| panic!("{label} not in the HitRegistry"))
}

fn press(h: &mut Harness<'_, Editors>, pos: Pos2, pressed: bool) {
    h.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
}

fn click(h: &mut Harness<'_, Editors>, pos: Pos2) {
    h.hover_at(pos);
    h.run_ok();
    press(h, pos, true);
    h.run_ok();
    press(h, pos, false);
    h.run_ok();
}

/// Advance the input clock (kittest keeps it still unless told).
fn advance(h: &mut Harness<'_, Editors>, dt: f64) {
    let t = h.ctx.input(|i| i.time) + dt;
    h.input_mut().time = Some(t);
}

fn double_click(h: &mut Harness<'_, Editors>, pos: Pos2) {
    // Far from any earlier click, so this is a double and not a triple click.
    advance(h, 2.0);
    h.hover_at(pos);
    h.step();
    for _ in 0..2 {
        advance(h, 0.05);
        press(h, pos, true);
        h.step();
        advance(h, 0.05);
        press(h, pos, false);
        h.step();
    }
    h.run_ok();
}

/// Press at `from`, move in steps to `to`, release there (the pointer stays).
fn drag(h: &mut Harness<'_, Editors>, from: Pos2, to: Pos2) {
    h.hover_at(from);
    h.run_ok();
    press(h, from, true);
    h.run_ok();
    for k in 1..=8 {
        h.hover_at(from + (to - from) * (k as f32 / 8.0));
        h.run_ok();
    }
    press(h, to, false);
    h.run_ok();
    h.event(Event::PointerGone);
    h.run_ok();
}

fn focus(h: &mut Harness<'_, Editors>, label: &str) {
    let e = entry(h, label);
    assert!(e.id != egui::Id::NULL, "{label} has no id");
    h.ctx.memory_mut(|m| m.request_focus(e.id));
    h.run_ok();
}

/// Click the centre of a registered target (focuses text fields the way a user does).
fn click_label(h: &mut Harness<'_, Editors>, label: &str) {
    let c = entry(h, label).rect.center();
    click(h, c);
}

fn key(h: &mut Harness<'_, Editors>, k: Key) {
    h.key_press(k);
    h.run_ok();
}

fn stops(h: &Harness<'_, Editors>) -> Vec<f32> {
    h.state().gradient.stops().iter().map(|s| s.pos).collect()
}

/// Gradient position under screen x (the markers sit on the bar inset by 6 px at each end).
fn bar_x(h: &Harness<'_, Editors>, pos: f32) -> Pos2 {
    let bar = entry(h, "Gradient").rect;
    Pos2::new(
        bar.left() + 6.0 + pos * (bar.width() - 12.0),
        bar.center().y,
    )
}

#[test]
fn gradient_stop_add_move_delete_by_pointer() {
    let mut h = harness(Theme::dark());
    assert_eq!(stops(&h).len(), 4);
    // Add: click the bar at 0.15.
    let p = bar_x(&h, 0.15);
    click(&mut h, p);
    let s = stops(&h);
    assert_eq!(s.len(), 5, "{s:?}");
    assert!((s[1] - 0.15).abs() < 0.01, "{s:?}");
    let r = reg(&h);
    let new = r
        .by_label("Gradient stop 2")
        .cloned()
        .unwrap_or_else(|| panic!("stop 2"));
    assert_eq!(new.selected, Some(true));
    assert_eq!(entry(&h, "Gradient").value.as_deref(), Some("5"));
    // The new stop has the colour the gradient had there.
    let before = Editors::default().gradient.sample(s[1]);
    assert_eq!(
        hex_text(h.state().gradient.stops()[1].color),
        hex_text(before)
    );
    // Move: drag stop 2 past stop 3 (at 1/3) to 0.6; it becomes stop 3 and stays selected.
    let from = new.rect.center();
    let to = Pos2::new(bar_x(&h, 0.6).x, from.y);
    drag(&mut h, from, to);
    let s = stops(&h);
    assert_eq!(s.len(), 5);
    assert!((s[2] - 0.6).abs() < 0.01, "{s:?}");
    assert_eq!(entry(&h, "Gradient stop 3").selected, Some(true));
    // Delete: drag the stop well below the markers and let go.
    let m = entry(&h, "Gradient stop 3").rect.center();
    drag(&mut h, m, m + Vec2::new(0.0, 80.0));
    let s = stops(&h);
    assert_eq!(s.len(), 4, "{s:?}");
    assert!(s.iter().all(|p| (p - 0.6).abs() > 0.01), "{s:?}");
    // Delete by double-click.
    let m = entry(&h, "Gradient stop 2").rect.center();
    double_click(&mut h, m);
    assert_eq!(stops(&h).len(), 3);
}

#[test]
fn gradient_stop_add_move_delete_by_keyboard() {
    let mut h = harness(Theme::dark());
    focus(&mut h, "Gradient stop 1");
    assert_eq!(
        reg(&h).focused().map(|e| e.label.clone()).as_deref(),
        Some("Gradient stop 1")
    );
    // Insert adds a stop halfway to the next one and focuses it.
    key(&mut h, Key::Insert);
    let s = stops(&h);
    assert_eq!(s.len(), 5);
    assert!((s[1] - 1.0 / 6.0).abs() < 1e-4, "{s:?}");
    assert_eq!(
        reg(&h).focused().map(|e| e.label.clone()).as_deref(),
        Some("Gradient stop 2")
    );
    // Right moves it by 0.01, Shift+Right by 0.1.
    key(&mut h, Key::ArrowRight);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.run_ok();
    let s = stops(&h);
    assert!((s[1] - (1.0 / 6.0 + 0.11)).abs() < 1e-4, "{s:?}");
    // The stop row follows the selection.
    let pos = entry(&h, "Stop position");
    assert_eq!(pos.value.as_deref(), Some(format!("{:.2}", s[1]).as_str()));
    // Delete removes it; focus stays in the editor.
    key(&mut h, Key::Delete);
    assert_eq!(stops(&h).len(), 4);
    assert!(
        reg(&h)
            .focused()
            .is_some_and(|e| e.label.starts_with("Gradient stop"))
    );
    // The Delete stop button works too, but never removes the last stop.
    for _ in 0..5 {
        let b = entry(&h, "Delete stop");
        if !b.enabled {
            break;
        }
        click(&mut h, b.rect.center());
    }
    assert_eq!(stops(&h).len(), 1);
    assert!(!entry(&h, "Delete stop").enabled);
}

#[test]
fn gradient_accepts_dropped_colour_and_gradient() {
    let mut h = harness(Theme::dark());
    let red = Rgba::rgb(1.0, 0.0, 0.0);
    let p = bar_x(&h, 0.9);
    ColorDrop::Color(red).start_drag(&h.ctx);
    h.hover_at(p);
    h.run_ok();
    press(&mut h, p, false);
    h.run_ok();
    let g = &h.state().gradient;
    assert_eq!(g.len(), 5);
    let i = g
        .stops()
        .iter()
        .position(|s| s.color == red)
        .unwrap_or_else(|| panic!("no red stop"));
    assert!((g.stops()[i].pos - 0.9).abs() < 0.01);
    // A gradient replaces the whole value.
    let two = Gradient::two(Rgba::WHITE, red);
    ColorDrop::Gradient(two.clone()).start_drag(&h.ctx);
    h.hover_at(p + Vec2::new(0.0, 1.0));
    h.run_ok();
    press(&mut h, p, false);
    h.run_ok();
    assert_eq!(h.state().gradient, two);
}

#[test]
fn curve_knot_add_move_delete() {
    let mut h = harness(Theme::dark());
    let plot = entry(&h, "Curve").rect.shrink(10.0);
    let at = |x: f32, y: f32| {
        Pos2::new(
            plot.left() + x * plot.width(),
            plot.bottom() - y * plot.height(),
        )
    };
    // Add with a click on the plot.
    click(&mut h, at(0.7, 0.9));
    let k = h.state().curve.clone();
    assert_eq!(k.len(), 4, "{k:?}");
    assert!(
        (k[2][0] - 0.7).abs() < 0.01 && (k[2][1] - 0.9).abs() < 0.01,
        "{k:?}"
    );
    assert_eq!(entry(&h, "Curve knot 3").selected, Some(true));
    // Move knot 2 (0.4, 0.2) to (0.5, 0.6).
    let from = entry(&h, "Curve knot 2").rect.center();
    drag(&mut h, from, at(0.5, 0.6));
    let k = h.state().curve.clone();
    assert!(
        (k[1][0] - 0.5).abs() < 0.01 && (k[1][1] - 0.6).abs() < 0.01,
        "{k:?}"
    );
    // Moving past a neighbour stops in front of it.
    let from = entry(&h, "Curve knot 2").rect.center();
    drag(&mut h, from, at(0.95, 0.6));
    let k = h.state().curve.clone();
    assert!(
        k[1][0] < k[2][0] && (k[2][0] - k[1][0] - 0.01).abs() < 1e-4,
        "{k:?}"
    );
    // Delete with the keyboard: focus knot 2, Delete.
    focus(&mut h, "Curve knot 2");
    key(&mut h, Key::Delete);
    assert_eq!(h.state().curve.len(), 3);
    // Insert adds one back halfway, on the curve.
    focus(&mut h, "Curve knot 1");
    key(&mut h, Key::Insert);
    let k = h.state().curve.clone();
    assert_eq!(k.len(), 4);
    assert!((k[1][0] - k[2][0] * 0.5).abs() < 1e-5, "{k:?}");
    // Arrow keys move the focused knot.
    let before = h.state().curve[1];
    key(&mut h, Key::ArrowUp);
    let after = h.state().curve[1];
    assert!((after[1] - before[1] - 0.01).abs() < 1e-5);
    // Delete by tearing off and by double-click; never below two knots.
    let m = entry(&h, "Curve knot 2").rect.center();
    drag(&mut h, m, m + Vec2::new(0.0, plot.height() + 60.0));
    assert_eq!(h.state().curve.len(), 3);
    let m = entry(&h, "Curve knot 2").rect.center();
    double_click(&mut h, m);
    assert_eq!(h.state().curve.len(), 2);
    let m = entry(&h, "Curve knot 1").rect.center();
    double_click(&mut h, m);
    assert_eq!(h.state().curve.len(), 2);
    assert!(!entry(&h, "Delete knot").enabled);
}

#[test]
fn layer_reorder_by_drag() {
    let mut h = harness(Theme::dark());
    // Top is last: the screen order is the reverse of the items.
    let names: Vec<String> = reg(&h)
        .by_role(HitRole::Row)
        .iter()
        .map(|e| e.label.clone())
        .collect();
    assert_eq!(
        names,
        [
            "Mineral staining",
            "Water tint",
            "Rock on slopes",
            "Base palette"
        ]
    );
    // Drag the bottom row (item 0) above the top row.
    let from = entry(&h, "Base palette").rect;
    let top = entry(&h, "Mineral staining").rect;
    let grip = Pos2::new(from.left() + 10.0, from.center().y);
    drag(&mut h, grip, Pos2::new(grip.x, top.top() + 2.0));
    let order: Vec<&str> = h.state().layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        order,
        [
            "Rock on slopes",
            "Water tint",
            "Mineral staining",
            "Base palette"
        ]
    );
    assert!(
        h.state()
            .layer_events
            .contains(&LayerEvent::Moved { from: 0, to: 3 })
    );
    assert_eq!(h.state().layer_sel, Some(3));
    assert_eq!(entry(&h, "Base palette").selected, Some(true));
    // Drag it down one row (between Mineral staining and Water tint).
    let from = entry(&h, "Base palette").rect;
    let second = entry(&h, "Mineral staining").rect;
    let grip = Pos2::new(from.left() + 10.0, from.center().y);
    drag(&mut h, grip, Pos2::new(grip.x, second.center().y + 4.0));
    let order: Vec<&str> = h.state().layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        order,
        [
            "Rock on slopes",
            "Water tint",
            "Base palette",
            "Mineral staining"
        ]
    );
}

#[test]
fn layer_reorder_by_keyboard() {
    let mut h = harness(Theme::dark());
    focus(&mut h, "Water tint");
    // Alt+Up moves the layer up on screen (to a higher index) and keeps focus on it.
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    h.run_ok();
    let order: Vec<&str> = h.state().layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        order,
        [
            "Base palette",
            "Rock on slopes",
            "Mineral staining",
            "Water tint"
        ]
    );
    assert!(
        h.state()
            .layer_events
            .contains(&LayerEvent::Moved { from: 2, to: 3 })
    );
    assert_eq!(
        reg(&h).focused().map(|e| e.label.clone()).as_deref(),
        Some("Water tint")
    );
    // At the top it cannot go further.
    h.key_press_modifiers(Modifiers::ALT, Key::ArrowUp);
    h.run_ok();
    assert_eq!(h.state().layers[3].name, "Water tint");
    // Alt+Down twice.
    for _ in 0..2 {
        h.key_press_modifiers(Modifiers::ALT, Key::ArrowDown);
        h.run_ok();
    }
    let order: Vec<&str> = h.state().layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        order,
        [
            "Base palette",
            "Water tint",
            "Rock on slopes",
            "Mineral staining"
        ]
    );
    // Down (no Alt) moves the selection and focus only.
    key(&mut h, Key::ArrowDown);
    assert_eq!(h.state().layer_sel, Some(0));
    assert_eq!(
        reg(&h).focused().map(|e| e.label.clone()).as_deref(),
        Some("Base palette")
    );
    // Delete removes the focused layer; Add layer adds one at the top.
    key(&mut h, Key::Delete);
    assert_eq!(h.state().layers.len(), 3);
    assert!(h.state().layer_events.contains(&LayerEvent::Removed(0)));
    let add = entry(&h, "Add layer");
    click(&mut h, add.rect.center());
    assert_eq!(h.state().layers.len(), 4);
    assert_eq!(h.state().layers[3].name, "Layer 4");
    // Row toggles and fields register under the layer name.
    let vis = entry(&h, "Water tint visible");
    assert_eq!(vis.role, HitRole::Toggle);
    click(&mut h, vis.rect.center());
    assert!(!h.state().layers[0].visible);
    assert_eq!(
        entry(&h, "Mineral staining blend").value.as_deref(),
        Some("Multiply")
    );
    assert_eq!(entry(&h, "Water tint opacity").value.as_deref(), Some("60"));
}

#[test]
fn layer_context_menu() {
    let mut h = harness(Theme::dark());
    focus(&mut h, "Rock on slopes");
    key(&mut h, Key::Menu);
    h.run_ok();
    let dup = entry(&h, "Duplicate");
    click(&mut h, dup.rect.center());
    let names: Vec<&str> = h.state().layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names[2], "Rock on slopes copy");
    focus(&mut h, "Base palette");
    key(&mut h, Key::Menu);
    h.run_ok();
    let src = entry(&h, "Show source");
    click(&mut h, src.rect.center());
    assert!(h.state().layer_events.contains(&LayerEvent::ShowSource(0)));
}

#[test]
fn layer_list_empty_state() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(400.0, 300.0))
        .renderer(SoftRenderer::new())
        .with_context_setup(|ctx| Theme::dark().apply(ctx))
        .build_ui_state(
            |ui, s: &mut (Vec<LayerRow>, Option<usize>)| {
                let _ = LayerList::new("Layers", &mut s.0, &mut s.1).show(ui);
            },
            (Vec::new(), None),
        );
    h.run_ok();
    assert!(HitRegistry::frame(&h.ctx).by_label("No layers").is_some());
    let add = HitRegistry::frame(&h.ctx)
        .by_label("Add layer")
        .map(|e| e.rect.center())
        .unwrap_or_else(|| panic!("Add layer"));
    h.hover_at(add);
    h.run_ok();
    h.drag_at(add);
    h.run_ok();
    h.drop_at(add);
    h.run_ok();
    assert_eq!(h.state().0.len(), 1);
    assert_eq!(h.state().1, Some(0));
}

#[test]
fn table_cell_edit() {
    let mut h = harness(Theme::dark());
    // Focus selects the text, so typing replaces it; Enter commits.
    click_label(&mut h, "Row 2 Width");
    h.event(Event::Text("42".into()));
    h.run_ok();
    key(&mut h, Key::Enter);
    assert_eq!(h.state().rows[1][0], Cell::Float(42.0));
    assert!(
        h.state()
            .table_events
            .contains(&TableEvent::CellEdited { row: 1, col: 0 })
    );
    assert_eq!(entry(&h, "Row 2 Width").value.as_deref(), Some("42.0"));
    // Out of range is clamped.
    click_label(&mut h, "Row 1 Elevation");
    h.event(Event::Text("-900".into()));
    h.run_ok();
    key(&mut h, Key::Enter);
    assert_eq!(h.state().rows[0][1], Cell::Float(-100.0));
    // Text that is not a number keeps the old value and shows an error.
    click_label(&mut h, "Row 1 Width");
    h.event(Event::Text("wide".into()));
    h.run_ok();
    key(&mut h, Key::Enter);
    assert_eq!(h.state().rows[0][0], Cell::Float(12.0));
    assert_eq!(entry(&h, "Row 1 Width").value.as_deref(), Some("wide"));
    // Escape while editing restores the value.
    click_label(&mut h, "Row 1 Width");
    h.event(Event::Text("7".into()));
    h.run_ok();
    key(&mut h, Key::Escape);
    assert_eq!(h.state().rows[0][0], Cell::Float(12.0));
    assert_eq!(entry(&h, "Row 1 Width").value.as_deref(), Some("12.0"));
    // Check-box cells toggle with Space.
    focus(&mut h, "Row 2 Smooth");
    key(&mut h, Key::Space);
    assert_eq!(h.state().rows[1][2], Cell::Bool(true));
    // Add and delete rows.
    let add = entry(&h, "Add row");
    click(&mut h, add.rect.center());
    assert_eq!(h.state().rows.len(), 3);
    assert_eq!(
        h.state().rows[2],
        vec![
            Cell::Float(0.0),
            Cell::Float(0.0),
            Cell::Bool(false),
            Cell::Choice(0)
        ]
    );
    let del = entry(&h, "Delete row 1");
    click(&mut h, del.rect.center());
    assert_eq!(h.state().rows.len(), 2);
    assert_eq!(h.state().rows[0][0], Cell::Float(42.0));
    assert!(h.state().table_events.contains(&TableEvent::RowRemoved(0)));
}

#[test]
fn color_well_picker_and_hex() {
    let mut h = harness(Theme::dark());
    assert_eq!(entry(&h, "Fill").value.as_deref(), Some("#8A8378"));
    // Type a hex value.
    focus(&mut h, "Fill hex");
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_ok();
    h.event(Event::Text("#3D8BFD".into()));
    h.run_ok();
    key(&mut h, Key::Enter);
    assert_eq!(hex_text(h.state().color), "#3D8BFD");
    // A bad value is kept with an error and does not change the colour.
    focus(&mut h, "Fill hex");
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_ok();
    h.event(Event::Text("#12".into()));
    h.run_ok();
    key(&mut h, Key::Enter);
    assert_eq!(hex_text(h.state().color), "#3D8BFD");
    assert_eq!(entry(&h, "Fill hex").value.as_deref(), Some("#12"));
    // Open the picker with the keyboard.
    focus(&mut h, "Fill");
    key(&mut h, Key::Enter);
    assert!(reg(&h).by_label("Fill picker").is_some());
    assert_eq!(entry(&h, "Fill").selected, Some(true));
    // Lightness down with the plane's arrow keys keeps hue.
    let hue = entry(&h, "Hue strip").value.clone();
    focus(&mut h, "Lightness and chroma");
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowDown);
    h.run_ok();
    assert_ne!(hex_text(h.state().color), "#3D8BFD");
    assert_eq!(entry(&h, "Hue strip").value, hue);
    // Click on the hue strip changes the hue.
    let strip = entry(&h, "Hue strip").rect;
    click(
        &mut h,
        Pos2::new(strip.left() + strip.width() * 0.1, strip.center().y),
    );
    let v: f32 = entry(&h, "Hue strip")
        .value
        .as_deref()
        .unwrap_or("0")
        .parse()
        .unwrap_or(0.0);
    assert!((v - 36.0).abs() < 3.0, "{v}");
    // Escape closes the picker.
    focus(&mut h, "Hue strip");
    key(&mut h, Key::Escape);
    assert!(reg(&h).by_label("Fill picker").is_none());
}

#[test]
fn dial_pointer_and_keys() {
    let mut h = harness(Theme::dark());
    let d = entry(&h, "Direction");
    assert_eq!(d.value.as_deref(), Some("45.0"));
    // Press straight above the centre: 90 degrees.
    click(&mut h, d.rect.center() - Vec2::new(0.0, 12.0));
    assert!((h.state().angle - 90.0).abs() < 1e-6, "{}", h.state().angle);
    focus(&mut h, "Direction");
    key(&mut h, Key::ArrowLeft);
    assert!((h.state().angle - 89.0).abs() < 1e-6);
    h.key_press_modifiers(Modifiers::SHIFT, Key::ArrowRight);
    h.run_ok();
    assert!((h.state().angle - 104.0).abs() < 1e-6);
    key(&mut h, Key::Home);
    assert_eq!(h.state().angle, 0.0);
    key(&mut h, Key::ArrowLeft);
    assert_eq!(h.state().angle, 359.0);
    assert_eq!(entry(&h, "Direction value").value.as_deref(), Some("359.0"));
}

#[test]
fn editors_register_labels_and_targets() {
    let mut h = harness(Theme::dark());
    // Open the picker so that its parts are counted too.
    focus(&mut h, "Fill");
    key(&mut h, Key::Enter);
    let r = reg(&h);
    assert!(
        r.undersized_targets().is_empty(),
        "{:?}",
        r.undersized_targets()
    );
    for label in [
        "Fill",
        "Fill hex",
        "Fill picker",
        "Lightness and chroma",
        "Hue strip",
        "Lightness",
        "Chroma",
        "Hue",
        "Alpha",
        "Hex",
        "Direction",
        "Direction value",
        "Gradient",
        "Gradient stop 1",
        "Stop color",
        "Stop position",
        "Delete stop",
        "Curve",
        "Curve knot 1",
        "Curve knot x",
        "Curve knot y",
        "Delete knot",
        "Base palette",
        "Base palette visible",
        "Base palette solo",
        "Base palette blend",
        "Base palette opacity",
        "Add layer",
        "Row 1 Width",
        "Row 1 Smooth",
        "Row 1 Mode",
        "Delete row 1",
        "Add row",
    ] {
        assert!(r.by_label(label).is_some(), "{label} not registered");
    }
}

#[test]
fn snapshot_editors_dark() {
    let mut h = harness(Theme::dark());
    h.snapshot("editors_dark");
}

#[test]
fn snapshot_editors_light() {
    let mut h = harness(Theme::light());
    h.snapshot("editors_light");
}

fn picker_snapshot(theme: Theme, name: &str) {
    let mut h = harness(theme);
    focus(&mut h, "Fill");
    key(&mut h, Key::Enter);
    // Move focus into the picker so the well shows no focus ring.
    focus(&mut h, "Hue strip");
    h.snapshot(name);
}

#[test]
fn snapshot_color_picker_dark() {
    picker_snapshot(Theme::dark(), "color_picker_dark");
}

#[test]
fn snapshot_color_picker_light() {
    picker_snapshot(Theme::light(), "color_picker_light");
}
