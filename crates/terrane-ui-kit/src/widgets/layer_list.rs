//! Layer list (K2; `LayerList` params such as Layer Stack and Color Layers, plan section 4):
//! rows with a drag grip, visibility and solo toggles, the name, a blend pop-up and an opacity
//! field, an "Add layer" button and a count. The list is drawn top first; with
//! [`LayerList::top_is_last`] (the default, as in the mockup) the top row is the last item,
//! i.e. the layer applied last.
//!
//! The widget edits the rows in place and also returns [`LayerEvent`]s, because a host must move
//! other per-item data with the rows (connection `i` of every variadic input belongs to item
//! `i`, node contract `LayerList`).
//!
//! Pointer: click a row to select it; drag a row (anywhere outside its controls) up or down and
//! let go to reorder; right-click for the context menu (Move up, Move down, Duplicate, Show
//! source, Delete).
//!
//! Keyboard (row focused): Up/Down select the row above/below; Alt+Up / Alt+Down move the layer
//! up/down (focus follows); Delete removes it; Menu or Shift+F10 opens the context menu; Tab
//! goes through each row's controls.
//!
//! HitRegistry labels for a layer named `Base`: `Base` (row, value = item index, selected flag),
//! `Base visible`, `Base solo` (toggles), `Base blend` (menu button), `Base opacity` (number
//! field); and `Add layer` (button).

use egui::{
    Align, CornerRadius, DragValue, EventFilter, Key, Layout, Pos2, Rect, Response, Role, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::{self, Icon};
use crate::theme::controls::{Button, focus_ring};
use crate::theme::tokens;
use crate::tokens::metrics;
use crate::widgets::context_menu::context_menu;
use crate::widgets::empty_state::EmptyState;
use crate::widgets::popup_menu::PopupMenu;

/// Height of a row.
pub const ROW_HEIGHT: f32 = 32.0;
/// Gap between rows.
pub const ROW_GAP: f32 = 4.0;

/// One layer row as the list shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerRow {
    /// Display name.
    pub name: String,
    /// Eye toggle.
    pub visible: bool,
    /// Solo toggle.
    pub solo: bool,
    /// Index into the list's blend modes.
    pub blend: usize,
    /// Opacity in percent, 0..100.
    pub opacity: f64,
}

impl LayerRow {
    /// A visible layer, not solo, first blend mode, 100 % opacity.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            visible: true,
            solo: false,
            blend: 0,
            opacity: 100.0,
        }
    }
}

/// What happened in a pass. Indices are item indices (not row positions on screen).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerEvent {
    /// A row was selected.
    Selected(usize),
    /// A new layer was added at this index.
    Added(usize),
    /// The layer at this index was removed.
    Removed(usize),
    /// The layer at `from` was copied to `to` (`from + 1`).
    Duplicated {
        /// Source index.
        from: usize,
        /// Index of the copy.
        to: usize,
    },
    /// The layer at `from` now sits at `to` (the others shift).
    Moved {
        /// Index before.
        from: usize,
        /// Index after.
        to: usize,
    },
    /// Visibility, solo, blend or opacity of this layer changed.
    Changed(usize),
    /// "Show source" was picked for this layer.
    ShowSource(usize),
}

/// What [`LayerList::show`] returns.
pub struct LayerListOutput {
    /// The response of the whole list (changed when anything changed).
    pub response: Response,
    /// The events of this pass, in order.
    pub events: Vec<LayerEvent>,
}

/// Item index of screen position `pos` (or the reverse; the mapping is its own inverse).
pub fn flip(len: usize, pos: usize, top_is_last: bool) -> usize {
    if top_is_last && pos < len {
        len - 1 - pos
    } else {
        pos
    }
}

/// Insertion slot (0..=n) for pointer `y` over rows whose vertical centres are `centers`.
pub fn drop_slot(centers: &[f32], y: f32) -> usize {
    centers.iter().filter(|&&c| c < y).count()
}

/// Final screen position of a row dragged from position `from` to insertion slot `slot`.
pub fn slot_to_position(from: usize, slot: usize) -> usize {
    if slot > from { slot - 1 } else { slot }
}

/// Move `v[from]` to index `to` (others shift); returns whether anything moved.
pub fn move_item<T>(v: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from >= v.len() || to >= v.len() || from == to {
        return false;
    }
    let x = v.remove(from);
    v.insert(to, x);
    true
}

/// Item index after moving the layer at `i` one row up (`up`) or down on screen.
pub fn step_index(len: usize, i: usize, up: bool, top_is_last: bool) -> Option<usize> {
    let pos = flip(len, i, top_is_last);
    let np = if up {
        pos.checked_sub(1)?
    } else if pos + 1 < len {
        pos + 1
    } else {
        return None;
    };
    Some(flip(len, np, top_is_last))
}

#[derive(Clone, Copy, Debug, Default)]
struct ListState {
    dragging: Option<usize>,
    focus_next: Option<usize>,
}

/// A layer list.
pub struct LayerList<'a> {
    label: String,
    rows: &'a mut Vec<LayerRow>,
    selected: &'a mut Option<usize>,
    blend_modes: &'a [&'a str],
    max: usize,
    top_is_last: bool,
}

impl<'a> LayerList<'a> {
    /// A list over `rows`; `selected` is the selected item index.
    pub fn new(
        label: impl Into<String>,
        rows: &'a mut Vec<LayerRow>,
        selected: &'a mut Option<usize>,
    ) -> Self {
        Self {
            label: label.into(),
            rows,
            selected,
            blend_modes: &[],
            max: 16,
            top_is_last: true,
        }
    }

    /// Blend mode names for the pop-up (no pop-up when empty).
    pub fn blend_modes(mut self, modes: &'a [&'a str]) -> Self {
        self.blend_modes = modes;
        self
    }

    /// Most layers (the Add button is disabled at the limit; default 16).
    pub fn max(mut self, max: usize) -> Self {
        self.max = max.max(1);
        self
    }

    /// Whether the top row is the last item (default `true`).
    pub fn top_is_last(mut self, on: bool) -> Self {
        self.top_is_last = on;
        self
    }

    /// Show the list.
    pub fn show(self, ui: &mut Ui) -> LayerListOutput {
        let t = tokens(ui.ctx());
        let LayerList {
            label,
            rows,
            selected,
            blend_modes,
            max,
            top_is_last,
        } = self;
        let base = ui.make_persistent_id(("terrane-ui-kit::layers", label.as_str()));
        let mut st: ListState = ui.data(|d| d.get_temp(base)).unwrap_or_default();
        let mut events = Vec::new();
        if selected.is_some_and(|s| s >= rows.len()) {
            *selected = None;
        }
        for r in rows.iter_mut() {
            if !r.opacity.is_finite() {
                r.opacity = 100.0;
            }
            r.opacity = r.opacity.clamp(0.0, 100.0);
            if r.blend >= blend_modes.len() {
                r.blend = 0;
            }
        }

        let out = ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            let w = ui.available_width().max(200.0);
            let n = rows.len();
            if n == 0 {
                if let Some(b) = EmptyState::new(Icon::Layers, "No layers", "Add a layer to start.")
                    .action("Add layer")
                    .show(ui)
                    && b.clicked()
                {
                    rows.push(LayerRow::new("Layer 1"));
                    *selected = Some(0);
                    events.push(LayerEvent::Added(0));
                }
                return;
            }
            // Reserve the rows, then interact.
            let mut rects = Vec::with_capacity(n);
            for _ in 0..n {
                let (r, _) = ui.allocate_exact_size(Vec2::new(w, ROW_HEIGHT), Sense::hover());
                rects.push(r);
            }
            let mut row_resp: Vec<Response> = Vec::with_capacity(n);
            for (pos, r) in rects.iter().enumerate() {
                let i = flip(n, pos, top_is_last);
                row_resp.push(ui.interact(*r, base.with(("row", i)), Sense::click_and_drag()));
            }
            if let Some(f) = st.focus_next.take()
                && f < n
            {
                row_resp[flip(n, f, top_is_last)].request_focus();
            }
            let centers: Vec<f32> = rects.iter().map(|r| r.center().y).collect();
            let mut action: Option<Action> = None;
            let mut drop_line: Option<f32> = None;
            for (pos, resp) in row_resp.iter().enumerate() {
                let i = flip(n, pos, top_is_last);
                if resp.clicked() || resp.drag_started() {
                    if *selected != Some(i) {
                        *selected = Some(i);
                        events.push(LayerEvent::Selected(i));
                    }
                    resp.request_focus();
                }
                if resp.drag_started() {
                    st.dragging = Some(i);
                }
                if st.dragging == Some(i)
                    && (resp.dragged() || resp.drag_stopped())
                    && let Some(p) = resp.interact_pointer_pos()
                {
                    let slot = drop_slot(&centers, p.y);
                    let target_pos = slot_to_position(pos, slot);
                    if resp.drag_stopped() {
                        st.dragging = None;
                        let to = flip(n, target_pos, top_is_last);
                        if to != i {
                            action = Some(Action::Move(i, to));
                        }
                    } else if target_pos != pos {
                        drop_line = Some(if slot == 0 {
                            rects[0].top() - ROW_GAP * 0.5
                        } else {
                            rects[slot - 1].bottom() + ROW_GAP * 0.5
                        });
                    }
                }
                if resp.has_focus() {
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            resp.id,
                            EventFilter {
                                vertical_arrows: true,
                                ..Default::default()
                            },
                        )
                    });
                    let (up, down, alt, del) = ui.input(|inp| {
                        (
                            inp.key_pressed(Key::ArrowUp),
                            inp.key_pressed(Key::ArrowDown),
                            inp.modifiers.alt,
                            inp.key_pressed(Key::Delete),
                        )
                    });
                    if up || down {
                        if let Some(j) = step_index(n, i, up, top_is_last) {
                            if alt {
                                action = Some(Action::Move(i, j));
                            } else {
                                *selected = Some(j);
                                events.push(LayerEvent::Selected(j));
                                st.focus_next = Some(j);
                            }
                        }
                    } else if del {
                        action = Some(Action::Remove(i));
                    }
                }
                let _ = context_menu(ui, resp, |menu| {
                    let up = step_index(n, i, true, top_is_last);
                    let down = step_index(n, i, false, top_is_last);
                    if let Some(j) = up {
                        if menu.item("Move up", Some("Alt Up")).clicked() {
                            action = Some(Action::Move(i, j));
                        }
                    } else {
                        menu.disabled("Move up", Some("Alt Up"));
                    }
                    if let Some(j) = down {
                        if menu.item("Move down", Some("Alt Down")).clicked() {
                            action = Some(Action::Move(i, j));
                        }
                    } else {
                        menu.disabled("Move down", Some("Alt Down"));
                    }
                    if n < max {
                        if menu.item("Duplicate", None).clicked() {
                            action = Some(Action::Duplicate(i));
                        }
                    } else {
                        menu.disabled("Duplicate", None);
                    }
                    if menu.item("Show source", None).clicked() {
                        action = Some(Action::ShowSource(i));
                    }
                    menu.separator();
                    if menu.destructive("Delete", Some("Delete")).clicked() {
                        action = Some(Action::Remove(i));
                    }
                });
            }

            // Rows: background, then controls in a child UI.
            for (pos, r) in rects.iter().enumerate() {
                let i = flip(n, pos, top_is_last);
                let resp = &row_resp[pos];
                let sel = *selected == Some(i);
                let dragging = st.dragging == Some(i) && resp.dragged();
                let fill = if dragging || sel {
                    t.tint_over(t.card)
                } else if resp.hovered() {
                    t.row_hover
                } else {
                    t.card
                };
                let border = if sel { t.accent } else { t.separator };
                ui.painter().rect(
                    *r,
                    CornerRadius::same(metrics::RADIUS_CONTROL),
                    fill,
                    Stroke::new(metrics::BORDER, border),
                    StrokeKind::Inside,
                );
                if resp.has_focus() {
                    focus_ring(ui, *r, resp);
                }
                // Grip: two columns of three dots.
                let g = Pos2::new(r.left() + 10.0, r.center().y);
                for dx in [-2.0, 2.0] {
                    for dy in [-4.0, 0.0, 4.0] {
                        ui.painter()
                            .circle_filled(g + Vec2::new(dx, dy), 1.2, t.text_secondary);
                    }
                }
                let row = &mut rows[i];
                let inner = Rect::from_min_max(
                    Pos2::new(r.left() + 20.0, r.top()),
                    Pos2::new(r.right() - 4.0, r.bottom()),
                );
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .max_rect(inner)
                        .layout(Layout::left_to_right(Align::Center)),
                );
                child.spacing_mut().item_spacing.x = 4.0;
                let mut row_changed = false;
                // Visible.
                let vl = format!("{} visible", row.name);
                if small_toggle(&mut child, &vl, &mut row.visible, Glyph::Eye) {
                    row_changed = true;
                }
                // Solo.
                let sl = format!("{} solo", row.name);
                if small_toggle(&mut child, &sl, &mut row.solo, Glyph::Solo) {
                    row_changed = true;
                }
                // Right part first (right-to-left), then the name in what is left.
                let name = row.name.clone();
                child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let ol = format!("{name} opacity");
                    let o = ui
                        .add_sized(
                            Vec2::new(44.0, metrics::MIN_TARGET),
                            DragValue::new(&mut row.opacity)
                                .range(0.0..=100.0)
                                .speed(1.0)
                                .fixed_decimals(0),
                        )
                        .accessible_name(ol.as_str());
                    if o.changed() {
                        row_changed = true;
                    }
                    HitRegistry::register(
                        ui.ctx(),
                        HitEntry::from_response(ol.as_str(), HitRole::NumberField, &o)
                            .with_value(format!("{:.0}", row.opacity)),
                    );
                    if !blend_modes.is_empty() {
                        let bl = format!("{name} blend");
                        if ui
                            .add(PopupMenu::new(bl, &mut row.blend, blend_modes).width(88.0))
                            .changed()
                        {
                            row_changed = true;
                        }
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        let color = if row.visible {
                            t.text
                        } else {
                            t.text_secondary
                        };
                        let g = ui.painter().layout(
                            name.clone(),
                            TextRole::Body.font(),
                            color,
                            ui.available_width().max(8.0),
                        );
                        let y = r.center().y - g.size().y * 0.5;
                        let x = ui.max_rect().left() + 4.0;
                        ui.painter().with_clip_rect(ui.max_rect()).galley(
                            Pos2::new(x, y),
                            g,
                            color,
                        );
                    });
                });
                if row_changed {
                    events.push(LayerEvent::Changed(i));
                }
                resp.widget_info(|| WidgetInfo::selected(Role::ListItem, true, sel, &rows[i].name));
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response(rows[i].name.as_str(), HitRole::Row, resp)
                        .with_value(i.to_string())
                        .with_selected(sel),
                );
            }
            if let Some(y) = drop_line {
                ui.painter().line_segment(
                    [
                        Pos2::new(rects[0].left(), y),
                        Pos2::new(rects[0].right(), y),
                    ],
                    Stroke::new(2.0, t.accent),
                );
            }

            // Footer.
            ui.horizontal(|ui| {
                let add = ui.add_enabled(
                    n < max,
                    Button::new("Add layer").icon(Icon::Plus).dense(true),
                );
                if add.clicked() {
                    action = Some(Action::Add);
                }
                let note = if top_is_last {
                    format!("{n} of {max} · top is last")
                } else {
                    format!("{n} of {max}")
                };
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(TextRole::Caption.rich(&note).color(t.text_secondary))
                            .selectable(false),
                    );
                });
            });

            if let Some(a) = action {
                apply(a, rows, selected, &mut events, &mut st, max);
            }
        });
        ui.data_mut(|d| d.insert_temp(base, st));
        let mut response = out.response;
        if events.iter().any(|e| !matches!(e, LayerEvent::Selected(_))) {
            response.mark_changed();
        }
        LayerListOutput { response, events }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Add,
    Move(usize, usize),
    Remove(usize),
    Duplicate(usize),
    ShowSource(usize),
}

fn apply(
    a: Action,
    rows: &mut Vec<LayerRow>,
    selected: &mut Option<usize>,
    events: &mut Vec<LayerEvent>,
    st: &mut ListState,
    max: usize,
) {
    match a {
        Action::Add => {
            if rows.len() < max {
                let i = rows.len();
                rows.push(LayerRow::new(format!("Layer {}", i + 1)));
                *selected = Some(i);
                events.push(LayerEvent::Added(i));
            }
        }
        Action::Move(from, to) => {
            if move_item(rows, from, to) {
                if let Some(s) = *selected {
                    *selected = Some(moved_index(s, from, to));
                }
                st.focus_next = Some(to);
                events.push(LayerEvent::Moved { from, to });
            }
        }
        Action::Remove(i) => {
            if i < rows.len() {
                rows.remove(i);
                events.push(LayerEvent::Removed(i));
                *selected = if rows.is_empty() {
                    None
                } else {
                    Some(i.min(rows.len() - 1))
                };
                st.focus_next = *selected;
            }
        }
        Action::Duplicate(i) => {
            if i < rows.len() && rows.len() < max {
                let mut c = rows[i].clone();
                c.name = format!("{} copy", c.name);
                rows.insert(i + 1, c);
                *selected = Some(i + 1);
                events.push(LayerEvent::Duplicated { from: i, to: i + 1 });
            }
        }
        Action::ShowSource(i) => events.push(LayerEvent::ShowSource(i)),
    }
}

/// Where index `s` ends up when the item at `from` moves to `to`.
pub fn moved_index(s: usize, from: usize, to: usize) -> usize {
    if s == from {
        to
    } else if from < s && s <= to {
        s - 1
    } else if to <= s && s < from {
        s + 1
    } else {
        s
    }
}

#[derive(Clone, Copy)]
enum Glyph {
    Eye,
    Solo,
}

/// A 24 x 24 toggle drawn as an icon (eye) or a letter (solo). Returns whether it changed.
fn small_toggle(ui: &mut Ui, label: &str, on: &mut bool, glyph: Glyph) -> bool {
    let t = tokens(ui.ctx());
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(metrics::MIN_TARGET), Sense::click());
    let mut changed = false;
    if resp.clicked() {
        *on = !*on;
        changed = true;
    }
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, ui.is_enabled(), *on, label));
    if ui.is_rect_visible(rect) {
        let hot = resp.hovered() || resp.has_focus();
        let fill = match glyph {
            Glyph::Solo if *on => t.tint_over(t.card),
            _ if hot => t.row_hover,
            _ => egui::Color32::TRANSPARENT,
        };
        let border = if matches!(glyph, Glyph::Solo) && *on {
            t.accent
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter().rect(
            rect,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            fill,
            Stroke::new(metrics::BORDER, border),
            StrokeKind::Inside,
        );
        match glyph {
            Glyph::Eye => {
                let (icon, color) = if *on {
                    (Icon::Eye, t.text)
                } else {
                    (Icon::EyeOff, t.text_secondary)
                };
                icons::paint(ui, rect, icon, metrics::ICON, color);
            }
            Glyph::Solo => {
                let color = if *on { t.accent_text } else { t.text_secondary };
                let g = ui
                    .painter()
                    .layout_no_wrap("S".into(), TextRole::Value.font(), color);
                ui.painter()
                    .galley(rect.center() - g.size() * 0.5, g, color);
            }
        }
        focus_ring(ui, rect, &resp);
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::Toggle, &resp).with_selected(*on),
    );
    let _ = resp.on_hover_text(match glyph {
        Glyph::Eye => "Visible",
        Glyph::Solo => "Solo",
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flip_positions() {
        assert_eq!(flip(4, 0, true), 3);
        assert_eq!(flip(4, 3, true), 0);
        assert_eq!(flip(4, 1, false), 1);
        assert_eq!(flip(4, 9, true), 9);
    }

    #[test]
    fn slots() {
        let c = [10.0, 40.0, 70.0];
        assert_eq!(drop_slot(&c, 0.0), 0);
        assert_eq!(drop_slot(&c, 50.0), 2);
        assert_eq!(drop_slot(&c, 99.0), 3);
        assert_eq!(slot_to_position(0, 3), 2);
        assert_eq!(slot_to_position(2, 0), 0);
        assert_eq!(slot_to_position(1, 1), 1);
        assert_eq!(slot_to_position(1, 2), 1);
    }

    #[test]
    fn moves() {
        let mut v = vec!['a', 'b', 'c', 'd'];
        assert!(move_item(&mut v, 0, 2));
        assert_eq!(v, vec!['b', 'c', 'a', 'd']);
        assert!(!move_item(&mut v, 1, 1));
        assert!(!move_item(&mut v, 9, 1));
        assert_eq!(moved_index(0, 0, 2), 2);
        assert_eq!(moved_index(1, 0, 2), 0);
        assert_eq!(moved_index(3, 0, 2), 3);
        assert_eq!(moved_index(1, 3, 0), 2);
    }

    #[test]
    fn keyboard_steps() {
        // Top is last: "up" on screen is a higher index.
        assert_eq!(step_index(3, 0, true, true), Some(1));
        assert_eq!(step_index(3, 2, true, true), None);
        assert_eq!(step_index(3, 0, false, true), None);
        assert_eq!(step_index(3, 0, false, false), Some(1));
        assert_eq!(step_index(3, 1, true, false), Some(0));
    }

    #[test]
    fn actions() {
        let mut rows = vec![LayerRow::new("A"), LayerRow::new("B")];
        let mut sel = Some(0);
        let mut ev = Vec::new();
        let mut st = ListState::default();
        apply(Action::Move(0, 1), &mut rows, &mut sel, &mut ev, &mut st, 3);
        assert_eq!(rows[1].name, "A");
        assert_eq!(sel, Some(1));
        apply(
            Action::Duplicate(1),
            &mut rows,
            &mut sel,
            &mut ev,
            &mut st,
            3,
        );
        assert_eq!(rows[2].name, "A copy");
        apply(Action::Add, &mut rows, &mut sel, &mut ev, &mut st, 3);
        assert_eq!(rows.len(), 3);
        apply(Action::Remove(2), &mut rows, &mut sel, &mut ev, &mut st, 3);
        apply(
            Action::ShowSource(0),
            &mut rows,
            &mut sel,
            &mut ev,
            &mut st,
            3,
        );
        assert_eq!(
            ev,
            vec![
                LayerEvent::Moved { from: 0, to: 1 },
                LayerEvent::Duplicated { from: 1, to: 2 },
                LayerEvent::Removed(2),
                LayerEvent::ShowSource(0),
            ]
        );
        assert_eq!(sel, Some(1));
        let r = LayerRow::new("X");
        assert!(r.visible && !r.solo && r.blend == 0 && r.opacity == 100.0);
    }
}
