//! Quick-add (plan 4: Tab, or a wire dropped on empty canvas): a search field over the installed
//! nodes, filtered to those that fit the wire, keyboard driven (Up/Down, Enter, Escape). With
//! the graph hints on, a dropped wire lists the nodes of its common chains first
//! ([`QuickAdd::first`], Guide 2 design C.4).

use std::cmp::Reverse;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align2, Key, Pos2, Rect, Sense, Stroke, Ui, vec2};
use terrane_app_core::guide::find::{Finder, Scene};
use terrane_core::graph::GraphDoc;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use crate::model;
use crate::ops::{self, Pending};

/// Rows shown at once.
pub const MAX_ROWS: usize = 10;
/// Width of the pop-up.
pub const WIDTH: f32 = 280.0;
/// Height of one row (the 24 px minimum target plus spacing).
pub const ROW: f32 = 26.0;

/// An open quick-add pop-up.
#[derive(Clone, Debug, PartialEq)]
pub struct QuickAdd {
    /// Canvas position of the new node.
    pub pos: [f32; 2],
    /// Screen position of the pop-up.
    pub at: Pos2,
    pub query: String,
    pub pending: Pending,
    /// Highlighted row.
    pub index: usize,
    /// The search field had focus once (it is focused when the pop-up opens).
    pub focused: bool,
    /// Node types listed first, in this order, while the query is empty (the common chains of
    /// the wire's port).
    pub first: Vec<&'static str>,
}

/// What the user did in the pop-up this frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Open,
    Pick(&'static str),
    Close,
}

impl QuickAdd {
    pub fn new(pos: [f32; 2], at: Pos2, pending: Pending) -> Self {
        Self {
            pos,
            at,
            query: String::new(),
            pending,
            index: 0,
            focused: false,
            first: Vec::new(),
        }
    }
}

/// Rank of `spec` for the search of `finder`: `None` if it does not match. Lower is better. The
/// score is the one of all node lists, and the query can have their filter words (`in:mask`).
pub fn rank(finder: &Finder<'_>, spec: &NodeSpec) -> Option<Reverse<u32>> {
    finder.score(spec).map(Reverse)
}

/// The text of a row: the name of the node, and the port when the search found that.
// PROPOSED word: docs/dev/v127/words.md
pub fn row_text(finder: &Finder<'_>, spec: &NodeSpec) -> String {
    match finder.port(spec) {
        Some(port) => format!("{}: {port}", spec.label),
        None => spec.label.to_string(),
    }
}

/// The node types offered for `query` and `pending`, best first (then by label).
pub fn candidates(
    reg: &Registry,
    g: &GraphDoc,
    query: &str,
    pending: &Pending,
) -> Vec<&'static NodeSpec> {
    ranked(reg, g, query, pending, &[])
}

fn finder<'a>(reg: &'a Registry, g: &'a GraphDoc, query: &str, pending: &Pending) -> Finder<'a> {
    let selected = match pending {
        Pending::Node(n) => Some(*n),
        _ => None,
    };
    Finder::of_field(Scene::new(reg, g, selected), query)
}

/// [`candidates`], with the types of `first` at the top in their order while the query is
/// empty; a typed query ranks as [`candidates`] does.
pub fn ranked(
    reg: &Registry,
    g: &GraphDoc,
    query: &str,
    pending: &Pending,
    first: &[&str],
) -> Vec<&'static NodeSpec> {
    let lead = |s: &NodeSpec| {
        if query.trim().is_empty() {
            first
                .iter()
                .position(|t| *t == s.type_id)
                .unwrap_or(usize::MAX)
        } else {
            usize::MAX
        }
    };
    let finder = finder(reg, g, query, pending);
    let mut v: Vec<(usize, Reverse<u32>, &'static NodeSpec)> = ops::addable(reg, g, pending)
        .into_iter()
        .filter_map(|s| rank(&finder, s).map(|r| (lead(s), r, s)))
        .collect();
    v.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.cmp(&b.1))
            .then(a.2.label.cmp(b.2.label))
    });
    v.into_iter().map(|(_, _, s)| s).collect()
}

/// Draw the pop-up; returns what happened.
pub fn show(ui: &mut Ui, qa: &mut QuickAdd, reg: &Registry, g: &GraphDoc) -> Outcome {
    let list = ranked(reg, g, &qa.query, &qa.pending, &qa.first);
    // a pop-up opened from a menu item this frame must not take that click as a click elsewhere
    let was_open = qa.focused;
    let t = tokens(ui.ctx());
    let esc = terrane_ui_kit::escape::closes(ui.ctx());
    let (down, up, enter) = ui.input(|i| {
        (
            i.key_pressed(Key::ArrowDown),
            i.key_pressed(Key::ArrowUp),
            i.key_pressed(Key::Enter),
        )
    });
    if down && !list.is_empty() {
        qa.index = (qa.index + 1).min(list.len() - 1);
    }
    if up {
        qa.index = qa.index.saturating_sub(1);
    }
    qa.index = qa.index.min(list.len().saturating_sub(1));
    let mut out = Outcome::Open;
    let shown = list.len().min(MAX_ROWS);
    let first = qa.index.saturating_sub(MAX_ROWS - 1);
    let area = egui::Area::new(egui::Id::unique("terrane-graph-quick-add"))
        .order(egui::Order::Foreground)
        .fixed_pos(qa.at)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(t.card)
                .stroke(Stroke::new(metrics::BORDER, t.control_border))
                .corner_radius(metrics::RADIUS_SURFACE)
                .shadow(egui::Shadow {
                    offset: [0, metrics::SHADOW_Y],
                    blur: metrics::SHADOW_BLUR,
                    spread: 0,
                    color: egui::Color32::from_black_alpha(metrics::SHADOW_ALPHA),
                })
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ui.set_width(WIDTH);
                    let title = match &qa.pending {
                        Pending::None | Pending::Node(_) => "Add node",
                        Pending::Wire(_) => "Insert node on wire",
                        Pending::Replace(_) => "Replace with",
                        _ => "Add and connect",
                    };
                    ui.label(TextRole::Section.rich(title).color(t.text_secondary));
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut qa.query)
                            .hint_text("Search nodes")
                            .desired_width(WIDTH),
                    );
                    HitRegistry::register(
                        ui.ctx(),
                        HitEntry::from_response("Search nodes", HitRole::Search, &field)
                            .with_value(qa.query.clone()),
                    );
                    if !qa.focused {
                        field.request_focus();
                        qa.focused = true;
                    }
                    if field.changed() {
                        qa.index = 0;
                    }
                    if list.is_empty() {
                        ui.label(
                            TextRole::Label
                                .rich("No node fits here.")
                                .color(t.text_secondary),
                        );
                    }
                    let finder = finder(reg, g, &qa.query, &qa.pending);
                    for (i, s) in list.iter().enumerate().skip(first).take(shown) {
                        let (rect, resp) = ui.allocate_exact_size(vec2(WIDTH, ROW), Sense::click());
                        let selected = i == qa.index;
                        let text = row_text(&finder, s);
                        row(ui, rect, s, &text, (selected, resp.hovered()));
                        HitRegistry::register(
                            ui.ctx(),
                            HitEntry::from_response(text, HitRole::MenuItem, &resp)
                                .with_selected(selected)
                                .with_value(s.type_id),
                        );
                        if resp.clicked() {
                            out = Outcome::Pick(s.type_id);
                        }
                    }
                });
        });
    if out == Outcome::Open {
        if enter && let Some(s) = list.get(qa.index) {
            out = Outcome::Pick(s.type_id);
        } else if esc || (area.response.clicked_elsewhere() && was_open && !enter) {
            out = Outcome::Close;
        }
    }
    out
}

fn row(ui: &Ui, rect: Rect, s: &NodeSpec, text: &str, (selected, hovered): (bool, bool)) {
    let t = tokens(ui.ctx());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, metrics::RADIUS_CONTROL, t.selection_tint());
    } else if hovered {
        p.rect_filled(rect, metrics::RADIUS_CONTROL, t.row_hover);
    }
    let sq = Rect::from_center_size(
        rect.left_center() + vec2(12.0, 0.0),
        vec2(metrics::CATEGORY_SQUARE, metrics::CATEGORY_SQUARE),
    );
    p.rect_filled(sq, 2.0, model::category_color(&t, s.category));
    let mut right = rect.right() - 6.0;
    // a row that names a port needs all its room for the names
    if text == s.label {
        let category = p.text(
            rect.right_center() - vec2(6.0, 0.0),
            Align2::RIGHT_CENTER,
            s.category,
            TextRole::Caption.font(),
            t.text_secondary,
        );
        right = category.left() - 8.0;
    }
    // a longer name ends with three dots
    let left = rect.left() + 24.0;
    let format = TextFormat::simple(TextRole::Body.font(), t.text);
    let mut job = LayoutJob::single_section(text.to_string(), format);
    job.wrap = TextWrapping::truncate_at_width((right - left).max(0.0));
    let name = p.layout_job(job);
    let at = Pos2::new(left, rect.center().y - name.size().y / 2.0);
    p.galley(at, name, t.text);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_nodes::{self, registry};

    #[test]
    fn ranking_prefers_label_prefixes() {
        let r = registry();
        let g = GraphDoc::new();
        let rank = |spec: &NodeSpec, query: &str| {
            super::rank(&Finder::of_field(Scene::new(&r, &g, None), query), spec)
        };
        let (chain, color) = (&test_nodes::CHAIN, &test_nodes::COLOR);
        assert_eq!(rank(chain, ""), rank(color, ""), "no query, no order");
        // lower is better: label prefix, word prefix, substring of the label, category
        let order = [
            rank(chain, "ch"),
            rank(color, "step"),
            rank(color, "lour"),
            rank(chain, "erosion"),
        ];
        assert!(order.iter().all(Option::is_some), "{order:?}");
        assert!(order.is_sorted() && order[0] < order[3], "{order:?}");
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
        assert_eq!(rank(chain, "zzz"), None);
    }

    #[test]
    fn filter_words_work_in_the_field() {
        let r = registry();
        let g = GraphDoc::new();
        let all = candidates(&r, &g, "", &Pending::None);
        let mask = candidates(&r, &g, "out:mask", &Pending::None);
        assert!(!mask.is_empty() && mask.len() < all.len());
        let has = |s: &&'static NodeSpec| {
            let mut outs = s.outputs.iter();
            outs.any(|o| o.kind == terrane_core::data::PortKind::Mask)
        };
        assert!(mask.iter().all(has));
        // a wrong word finds nothing, so Enter adds nothing
        assert!(candidates(&r, &g, "out:zzz", &Pending::None).is_empty());
    }

    #[test]
    fn candidates_filter_and_sort() {
        let r = registry();
        let g = GraphDoc::new();
        let all = candidates(&r, &g, "", &Pending::None);
        assert_eq!(all.len(), r.len());
        let m = candidates(&r, &g, "mask", &Pending::None);
        assert_eq!(m[0].type_id, "t.mask", "label prefix first");
        assert!(m.iter().any(|s| s.type_id == "t.mask_to_color"));
        assert!(candidates(&r, &g, "qqq", &Pending::None).is_empty());
    }

    #[test]
    fn the_chain_types_come_first_until_the_user_types() {
        let r = registry();
        let mut g = GraphDoc::new();
        let a = g.add_node(terrane_core::graph::NodeDoc::new("t.source"));
        let p = Pending::FromOutput(terrane_core::graph::PortRef::new(a, "height"));
        let first = ["t.var", "t.scalar"];
        let ids = |v: Vec<&'static NodeSpec>| v.iter().map(|s| s.type_id).collect::<Vec<_>>();
        let all = ids(ranked(&r, &g, "", &p, &first));
        assert_eq!(&all[..2], ["t.var", "t.scalar"]);
        assert_eq!(all.len(), ids(candidates(&r, &g, "", &p)).len());
        assert_eq!(
            ids(ranked(&r, &g, "ch", &p, &first)),
            ids(candidates(&r, &g, "ch", &p)),
            "a typed query ranks as before"
        );
    }

    #[test]
    fn the_pop_up_picks_with_the_keyboard() {
        let r = registry();
        let g = GraphDoc::new();
        let ctx = egui::Context::default();
        terrane_ui_kit::theme::Theme::dark().apply(&ctx);
        let mut qa = QuickAdd::new([0.0, 0.0], Pos2::new(10.0, 10.0), Pending::None);
        qa.query = "chain".into();
        let mut outs = Vec::new();
        for i in 0..3 {
            let mut raw = egui::RawInput::default();
            if i == 2 {
                raw.events.push(egui::Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            ctx.run_ui(raw, |ui| outs.push(show(ui, &mut qa, &r, &g)))
                .textures_delta
                .clear();
        }
        assert_eq!(outs[0], Outcome::Open);
        assert_eq!(outs[2], Outcome::Pick("t.chain"));
        let reg = HitRegistry::frame(&ctx);
        assert!(reg.by_label("Chain").is_some());
        assert!(reg.by_label("Search nodes").is_some());
        // Escape closes
        let mut raw = egui::RawInput::default();
        raw.events.push(egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut last = Outcome::Open;
        ctx.run_ui(raw, |ui| last = show(ui, &mut qa, &r, &g))
            .textures_delta
            .clear();
        assert_eq!(last, Outcome::Close);
    }
}
