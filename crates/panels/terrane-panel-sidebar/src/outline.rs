//! The Outline tab (plan 4): every node of the document in a keyboard-navigable list with its
//! status word. Click selects; with the list focused Up/Down move the selection, Home/End jump,
//! Enter views the node (the viewport shows its output).
//!
//! HL11: a Sort control orders the list by graph position (default) or by the node's compute
//! time in its last computing preview rung, slowest first. The time sort is stable: equal times
//! and nodes without a time keep the position order, and a node keeps its time while a new
//! request runs, so rows do not jump while the preview computes.

use egui::{Key, Modifiers, Sense, Ui};
use terrane_app_core::action::Action;
use terrane_app_core::engine_bridge::{NodeState, short_time};
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::AppState;
use terrane_core::graph::NodeId;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::focus_ring;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, Tokens};
use terrane_ui_kit::widgets::empty_state::EmptyState;
use terrane_ui_kit::widgets::segmented::Segmented;

use crate::nodes_tab::square_color;
use crate::sidebar::SidebarTab;
use crate::util::{RowSpec, caption, note, row};

/// HitRegistry label of the focusable list.
pub const LIST_LABEL: &str = "Outline";

/// One line of the outline.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineItem {
    pub id: NodeId,
    pub label: String,
    pub category: String,
    /// The status word (colour is never the only signal).
    pub status: String,
    /// The colour of the status word: none for a neutral state.
    pub tone: Option<Status>,
    pub bypass: bool,
    /// Compute time of the node in its last computing preview rung, milliseconds (HL11).
    pub time_ms: Option<f64>,
}

/// The order of the outline (HL11).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutlineSort {
    /// Left to right, then top to bottom (the graph's reading order).
    #[default]
    Position,
    /// Slowest node first; nodes without a time last.
    Time,
}

impl OutlineSort {
    /// Every order, in the Sort control's order.
    pub const ALL: [OutlineSort; 2] = [OutlineSort::Position, OutlineSort::Time];

    /// The word of the Sort control.
    pub const fn label(self) -> &'static str {
        match self {
            OutlineSort::Position => "Position",
            OutlineSort::Time => "Time",
        }
    }
}

/// HitRegistry label of the Sort control.
pub const SORT_LABEL: &str = "Sort";

/// The outline of the document: nodes ordered by graph position (left to right, then top to
/// bottom, then id), with their status words.
pub fn items(app: &AppState) -> Vec<OutlineItem> {
    let reg = app.registry();
    let g = &app.doc.project.graph;
    let mut v: Vec<(&NodeId, &terrane_core::graph::NodeDoc)> = g.nodes.iter().collect();
    v.sort_by(|(ia, a), (ib, b)| {
        a.pos[0]
            .total_cmp(&b.pos[0])
            .then(a.pos[1].total_cmp(&b.pos[1]))
            .then(ia.cmp(ib))
    });
    v.into_iter()
        .map(|(id, n)| {
            let spec = reg.spec(&n.type_id);
            let label = n
                .label
                .clone()
                .or_else(|| spec.map(|s| s.label.to_string()))
                .unwrap_or_else(|| n.type_id.clone());
            let (status, tone) = match (spec, app.bridge.node_status(*id)) {
                (None, _) => ("unknown type".to_string(), Some(Status::Error)),
                (_, _) if n.bypass => ("bypassed".to_string(), None),
                (_, Some(s)) => (s.state.word().to_string(), state_tone(&s.state)),
                (_, None) => (NodeState::Idle.word().to_string(), None),
            };
            OutlineItem {
                id: *id,
                label,
                category: spec.map(|s| s.category.to_string()).unwrap_or_default(),
                status,
                tone,
                bypass: n.bypass,
                time_ms: app.bridge.node_status(*id).and_then(|s| s.time_ms),
            }
        })
        .collect()
}

/// Order `list` (in position order, as [`items`] returns it) by `sort`. Stable: equal times
/// and nodes without a time keep their position order.
pub fn sort_items(list: &mut [OutlineItem], sort: OutlineSort) {
    if sort == OutlineSort::Time {
        // slowest first; `None` (never computed) after every time
        list.sort_by(|a, b| match (a.time_ms, b.time_ms) {
            (Some(x), Some(y)) => y.total_cmp(&x),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => std::cmp::Ordering::Equal,
        });
    }
}

/// The trailing text of a row: the status word, after the time when sorted by time.
pub fn trailing_text(item: &OutlineItem, sort: OutlineSort) -> String {
    match (sort, item.time_ms) {
        (OutlineSort::Time, Some(ms)) => format!("{} · {}", short_time(ms), item.status),
        _ => item.status.clone(),
    }
}

/// The index after a key: Up/Down by one, Home/End to the ends (`None` = no key).
pub fn step(current: Option<usize>, len: usize, key: Key) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match (key, current) {
        (Key::ArrowDown, None) | (Key::Home, _) => 0,
        (Key::ArrowUp, None) | (Key::End, _) => len - 1,
        (Key::ArrowDown, Some(i)) => (i + 1).min(len - 1),
        (Key::ArrowUp, Some(i)) => i.saturating_sub(1),
        _ => return None,
    })
}

/// The tone of a node state: failures are errors, pending work a warning, a result ok.
fn state_tone(state: &NodeState) -> Option<Status> {
    match state {
        NodeState::Error(_) | NodeState::Blocked(_) => Some(Status::Error),
        NodeState::Computing | NodeState::Stale => Some(Status::Warning),
        NodeState::Done | NodeState::Cached => Some(Status::Ok),
        NodeState::Idle | NodeState::Cancelled => None,
    }
}

/// The colour of a status word of `tone`.
fn tone_color(t: &Tokens, tone: Option<Status>) -> egui::Color32 {
    tone.map_or(t.text_secondary, |s| t.status_color(s))
}

/// The Outline tab.
#[derive(Default)]
pub struct OutlineTab {
    focus: bool,
    focused: bool,
    shown: usize,
    sort: OutlineSort,
    /// Node ids in the shown order (for the probe).
    order: Vec<u64>,
}

impl SidebarTab for OutlineTab {
    fn id(&self) -> &'static str {
        "outline"
    }
    fn title(&self) -> &str {
        "Outline"
    }
    fn activated(&mut self) {
        self.focus = true;
    }
    fn probe(&self) -> serde_json::Value {
        serde_json::json!({
            "focused": self.focused,
            "shown": self.shown,
            "sort": self.sort.label(),
            "order": self.order,
        })
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let t = tokens(ui.ctx());
        let mut list = items(cx.app);
        sort_items(&mut list, self.sort);
        self.shown = list.len();
        self.order = list.iter().map(|i| i.id.0).collect();
        self.header_ui(ui, list.len());
        if list.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                let _ = EmptyState::new(
                    Icon::Layers,
                    "No nodes yet",
                    "Add nodes from the Nodes tab; they are listed here.",
                )
                .show(ui);
            });
            return;
        }
        let primary = cx.app.selection.primary();
        let current = primary.and_then(|p| list.iter().position(|i| i.id == p));
        // The list is one focusable widget; rows are its items.
        let id = ui.scope_id().with("outline-list");
        let h = (ui.available_height() - 28.0).max(80.0);
        let rect = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), h));
        let list_resp = ui.interact(rect, id, Sense::focusable_noninteractive());
        if self.focus {
            list_resp.request_focus();
            self.focus = false;
        }
        let has_focus = list_resp.has_focus();
        self.focused = has_focus;
        if has_focus {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let mut next = None;
            let mut view = false;
            ui.input_mut(|i| {
                for k in [Key::ArrowDown, Key::ArrowUp, Key::Home, Key::End] {
                    if i.consume_key(Modifiers::NONE, k) {
                        next = step(current, list.len(), k);
                    }
                }
                if i.consume_key(Modifiers::NONE, Key::Enter) {
                    view = true;
                }
            });
            if let Some(n) = next.and_then(|n| list.get(n)) {
                cx.app.queue(Action::Select(vec![n.id]));
            }
            if view && let Some(p) = primary {
                cx.app.queue(Action::ViewNode(p));
            }
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(LIST_LABEL, HitRole::Row, rect)
                .with_value(format!("{} nodes", list.len())),
        );
        let mut clicked = None;
        let mut viewed = None;
        egui::ScrollArea::vertical()
            .id_salt("outline-scroll")
            .max_height(h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                for it in &list {
                    let selected = cx.app.selection.contains(it.id);
                    let trailing = trailing_text(it, self.sort);
                    let r = row(
                        ui,
                        egui::Id::unique(("outline-row", it.id.0)),
                        &RowSpec {
                            label: &it.label,
                            trailing: Some(&trailing),
                            trailing_color: Some(tone_color(&t, it.tone)),
                            square: Some(square_color(&t, &it.category)),
                            selected,
                            value: Some(format!("{} {}", it.id.0, it.status)),
                            ..Default::default()
                        },
                    );
                    if selected && has_focus {
                        r.scroll_to_me(None);
                    }
                    if r.clicked() {
                        clicked = Some(it.id);
                    }
                    if r.double_clicked() {
                        viewed = Some(it.id);
                    }
                }
            });
        focus_ring(ui, rect, &list_resp);
        if let Some(c) = clicked {
            cx.app.queue(Action::Select(vec![c]));
            list_resp.request_focus();
        }
        if let Some(v) = viewed {
            cx.app.queue(Action::ViewNode(v));
        }
        note(ui, "Up and Down select, Enter views the node");
    }
}

impl OutlineTab {
    /// The node count and, once there are nodes, the Sort control.
    fn header_ui(&mut self, ui: &mut Ui, count: usize) {
        ui.horizontal(|ui| {
            caption(ui, &format!("{count} nodes"));
            if count == 0 {
                return;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let labels = OutlineSort::ALL.map(OutlineSort::label);
                let mut index = OutlineSort::ALL
                    .iter()
                    .position(|s| *s == self.sort)
                    .unwrap_or(0);
                ui.add(Segmented::new(SORT_LABEL, &mut index, &labels))
                    .on_hover_text(
                        "Order by graph position, or by the last preview time (slowest first)",
                    );
                self.sort = OutlineSort::ALL.get(index).copied().unwrap_or_default();
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use terrane_core::graph::NodeDoc;
    use terrane_core::registry::Registry;

    #[test]
    fn items_are_ordered_by_position_with_status_words() {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        let mut app = AppState::new(Arc::new(r));
        let g = &mut app.doc.project.graph;
        let mut a = NodeDoc::new("trial.blur");
        a.pos = [300.0, 0.0];
        let a = g.add_node(a);
        let mut b = NodeDoc::new("trial.noise");
        b.pos = [0.0, 0.0];
        b.label = Some("Base".into());
        let b = g.add_node(b);
        let mut c = NodeDoc::new("gone.type");
        c.pos = [500.0, 0.0];
        c.bypass = true;
        let _ = g.add_node(c);
        let mut d = NodeDoc::new("trial.place");
        d.pos = [300.0, -50.0];
        d.bypass = true;
        let d = g.add_node(d);
        let v = items(&app);
        assert_eq!(v.iter().map(|i| i.id).collect::<Vec<_>>()[..3], [b, d, a]);
        assert_eq!(v[0].label, "Base");
        assert_eq!(v[0].status, "idle");
        assert_eq!(v[1].status, "bypassed");
        assert!(v[1].bypass);
        assert_eq!(v[3].status, "unknown type");
        assert_eq!(v[3].label, "gone.type");
    }

    fn timed(id: u64, time_ms: Option<f64>) -> OutlineItem {
        OutlineItem {
            id: NodeId(id),
            label: format!("N{id}"),
            category: String::new(),
            status: "done".into(),
            tone: None,
            bypass: false,
            time_ms,
        }
    }

    fn ids(list: &[OutlineItem]) -> Vec<u64> {
        list.iter().map(|i| i.id.0).collect()
    }

    #[test]
    fn time_sort_puts_the_slowest_first_and_untimed_last() {
        let mut list = vec![
            timed(1, None),
            timed(2, Some(5.0)),
            timed(3, Some(40.0)),
            timed(4, None),
            timed(5, Some(12.0)),
        ];
        sort_items(&mut list, OutlineSort::Time);
        assert_eq!(ids(&list), [3, 5, 2, 1, 4]);
    }

    #[test]
    fn time_sort_is_stable_for_equal_times() {
        let mut list = vec![
            timed(7, Some(10.0)),
            timed(2, Some(10.0)),
            timed(9, Some(10.0)),
        ];
        sort_items(&mut list, OutlineSort::Time);
        assert_eq!(ids(&list), [7, 2, 9], "position order is kept");
        sort_items(&mut list, OutlineSort::Time);
        assert_eq!(ids(&list), [7, 2, 9], "sorting again changes nothing");
    }

    #[test]
    fn position_sort_keeps_the_list() {
        let mut list = vec![timed(1, Some(1.0)), timed(2, Some(50.0))];
        sort_items(&mut list, OutlineSort::Position);
        assert_eq!(ids(&list), [1, 2]);
    }

    #[test]
    fn the_time_sort_shows_the_time_before_the_status() {
        assert_eq!(
            trailing_text(&timed(1, Some(42.4)), OutlineSort::Time),
            "42 ms · done"
        );
        assert_eq!(trailing_text(&timed(1, None), OutlineSort::Time), "done");
        assert_eq!(
            trailing_text(&timed(1, Some(42.4)), OutlineSort::Position),
            "done"
        );
    }

    #[test]
    fn keys_step_through_the_list() {
        assert_eq!(step(None, 0, Key::ArrowDown), None);
        assert_eq!(step(None, 3, Key::ArrowDown), Some(0));
        assert_eq!(step(None, 3, Key::ArrowUp), Some(2));
        assert_eq!(step(Some(0), 3, Key::ArrowDown), Some(1));
        assert_eq!(step(Some(2), 3, Key::ArrowDown), Some(2));
        assert_eq!(step(Some(0), 3, Key::ArrowUp), Some(0));
        assert_eq!(step(Some(1), 3, Key::Home), Some(0));
        assert_eq!(step(Some(1), 3, Key::End), Some(2));
        assert_eq!(step(Some(1), 3, Key::A), None);
        let t = Tokens::dark();
        assert_eq!(
            tone_color(&t, state_tone(&NodeState::Error("x".into()))),
            t.error
        );
        assert_eq!(tone_color(&t, state_tone(&NodeState::Cached)), t.ok);
        assert_eq!(tone_color(&t, state_tone(&NodeState::Stale)), t.warn);
        assert_eq!(
            tone_color(&t, state_tone(&NodeState::Idle)),
            t.text_secondary
        );
    }
}
