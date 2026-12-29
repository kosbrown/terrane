//! The suggestions area under the selected card: its place, its chips, and the look of a ghost
//! wire. What is suggested comes from [`terrane_app_core::wiring`]; this module only lays it out
//! and draws it.
//!
//! The area is always directly under the card, never above it, and never covers another card:
//!
//! 1. a [`Shape::Row`]: one line for each group, the caption and then its chips. It can move left
//!    past a card or the edge of the graph, but it keeps touching its own card;
//! 2. else a [`Shape::Column`]: the captions and the chips under each other, about as wide as the
//!    card, so a card at the lower right is not in its way;
//! 3. else the same two without the last group, then with fewer chips;
//! 4. else nothing: the card menu has all entries.
//!
//! The lines come first: the bar "Combine | Replace" after a drop on a wired input, then the
//! [`Line`] about what the node still needs. They are the last ones that are left out, the bar
//! after the other one.
//!
//! Each chip keeps a target of 44 pt (HIG) in both shapes.

use std::sync::Arc;

use egui::text::{LayoutJob, TextWrapping};
use egui::{Align2, Color32, Galley, Pos2, Rect, RectAlign, Sense, Stroke, Ui, Vec2, pos2, vec2};
use terrane_app_core::action::Tool;
use terrane_app_core::wiring::{Group, Step, Suggestion};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::ButtonKind;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Tokens, contrast_ratio, metrics, mix};

use crate::hints::{CHIP_H, TARGET_H, button_at, paint_button};

/// Space at the left and right end of the area, and between its parts.
const GAP: f32 = 8.0;
/// Space around the text of a chip.
const CHIP_PAD: f32 = 12.0;
/// A longer chip text ends in an ellipsis; the tooltip has all of it.
const MAX_TEXT_W: f32 = 220.0;
/// The longest text of the [`Line`]; a tooltip has all of a longer one.
const MAX_LINE_W: f32 = 400.0;
/// The height of a caption in a column.
const CAPTION_H: f32 = 24.0;
/// The area keeps at least this much of its width under its card.
const TOUCH: f32 = 24.0;
/// The area can pass the top and the bottom of the graph by this much: a view that puts it
/// exactly at the edge is a part of a point off after the zoom.
const EDGE: f32 = 0.5;
/// Dots of a ghost wire (screen points): much shorter than the dashes of a hidden Send link.
const DOT: f32 = 2.0;
const DOT_GAP: f32 = 5.0;

/// The least contrast of a ghost wire on the canvas (WCAG, for graphics).
const GHOST_CONTRAST: f32 = 3.0;

/// How the chips stand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// One line for each group.
    Row,
    /// One line for each caption and each chip.
    Column,
}

impl Shape {
    /// The word of the probe `/panels/graph/hints/chips_place`.
    pub fn word(self) -> &'static str {
        match self {
            Shape::Row => "row",
            Shape::Column => "column",
        }
    }
}

/// A line with buttons above the suggestions: "Missing: Color, Water Depth.", or the bar, which
/// has no text.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub buttons: Vec<LineButton>,
}

/// A button of the [`Line`].
#[derive(Clone, Debug, PartialEq)]
pub struct LineButton {
    pub label: String,
    pub tip: Option<String>,
    /// For a button that is one of a choice: this is the present one. It has a check mark.
    pub chosen: Option<bool>,
    pub act: LineAct,
}

/// The bar "Combine | Replace" for a drop that `replaced` the wire or combined the two.
pub fn choice_bar(replaced: bool) -> Line {
    let button = |label: &str, replace: bool| LineButton {
        label: label.into(),
        tip: None,
        chosen: Some(replace == replaced),
        act: LineAct::Choose { replace },
    };
    Line {
        text: String::new(),
        buttons: vec![button("Combine", false), button("Replace", true)],
    }
}

/// What a button of the [`Line`] does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineAct {
    /// Add and connect the missing nodes (`graph.add_missing`).
    AddMissing,
    /// Choose the file for this setting of the node.
    ChooseFile(String),
    /// Edit in the viewport with this tool.
    Tool(Tool),
    /// Take this choice for the last drop.
    Choose { replace: bool },
}

/// The widths of one group, screen points.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupSize {
    /// This is the [`Line`]: it is always there, and its text does not move the chips below it.
    pub line: bool,
    /// The width of the caption; `None` for a group without one.
    pub caption: Option<f32>,
    /// The width of each chip.
    pub chips: Vec<f32>,
}

/// One way to show the groups: how many chips of each, in a shape. A group that is not in
/// `chips` is left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    pub shape: Shape,
    pub chips: Vec<usize>,
}

/// A form and its place on the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub form: Form,
    pub rect: Rect,
}

/// How many of the groups are lines.
fn line_count(groups: &[GroupSize]) -> usize {
    groups.iter().take_while(|g| g.line).count()
}

/// All forms for these groups, the best first.
pub fn forms(groups: &[GroupSize]) -> Vec<Form> {
    let all: Vec<usize> = groups.iter().map(|g| g.chips.len()).collect();
    let line = line_count(groups);
    let fewer_groups = (line + 1..=all.len()).rev().map(|n| all[..n].to_vec());
    let fewer_chips = (1..all.get(line).copied().unwrap_or(0)).rev().map(|n| {
        let mut chips = all[..line].to_vec();
        chips.push(n);
        chips
    });
    let only_lines = (1..=line).rev().map(|n| all[..n].to_vec());
    fewer_groups
        .chain(fewer_chips)
        .chain(only_lines)
        .flat_map(|chips| {
            [Shape::Row, Shape::Column].map(|shape| Form {
                shape,
                chips: chips.clone(),
            })
        })
        .collect()
}

/// The width of the captions of a row: all chips start at the same place.
fn caption_w(groups: &[GroupSize]) -> f32 {
    let captions = groups.iter().filter(|g| !g.line).filter_map(|g| g.caption);
    captions.reduce(f32::max).map_or(0.0, |w| w + GAP)
}

/// Where the chips of group `g` start in a row.
fn chips_x(g: &GroupSize, shown: &[GroupSize]) -> f32 {
    match g.line {
        true => g.caption.map_or(0.0, |w| w + GAP),
        false => caption_w(shown),
    }
}

/// The size of `form` under a card that is `card_w` wide on the screen.
pub fn size(form: &Form, groups: &[GroupSize], card_w: f32) -> Vec2 {
    let shown = &groups[..form.chips.len()];
    let chips = || {
        shown
            .iter()
            .zip(&form.chips)
            .map(|(g, n)| &g.chips[..*n])
            .collect::<Vec<_>>()
    };
    match form.shape {
        Shape::Row => {
            let width = |(g, c): (&GroupSize, &[f32])| {
                if c.is_empty() {
                    return g.caption.unwrap_or(0.0);
                }
                chips_x(g, shown) + c.iter().sum::<f32>() + GAP * c.len().saturating_sub(1) as f32
            };
            let rows = shown.iter().zip(chips());
            let widest = rows.map(width).fold(0.0, f32::max);
            vec2(GAP + widest + GAP, TARGET_H * shown.len() as f32)
        }
        Shape::Column => {
            let widest = chips()
                .into_iter()
                .flatten()
                .copied()
                .chain(shown.iter().filter_map(|g| g.caption))
                .fold(0.0, f32::max);
            let captions = shown.iter().filter(|g| g.caption.is_some()).count();
            let count: usize = form.chips.iter().sum();
            vec2(
                (widest + 2.0 * GAP).max(card_w),
                CAPTION_H * captions as f32 + TARGET_H * count as f32,
            )
        }
    }
}

/// Whether two rectangles overlap (not when they only touch).
fn overlap(a: Rect, b: Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

/// Where an area of `size` goes under `card`: inside `canvas`, over none of the `others`. A row
/// (`can_move`) goes left past a card in its way.
pub fn fit(canvas: Rect, card: Rect, size: Vec2, can_move: bool, others: &[Rect]) -> Option<Rect> {
    let top = card.bottom();
    if size.x > canvas.width() || top < canvas.top() - EDGE || top + size.y > canvas.bottom() + EDGE
    {
        return None;
    }
    let mut x = card.left().clamp(canvas.left(), canvas.right() - size.x);
    loop {
        let r = Rect::from_min_size(pos2(x, top), size);
        let touch = r.right().min(card.right()) - r.left().max(card.left());
        if x < canvas.left() || touch < TOUCH.min(card.width()) {
            return None;
        }
        let in_way = others.iter().filter(|o| overlap(**o, r));
        match in_way.map(|o| o.left()).reduce(f32::min) {
            None => return Some(r),
            Some(left) if can_move => x = left - GAP - size.x,
            Some(_) => return None,
        }
    }
}

/// The place of `form` under `card`; `None` when it does not fit there.
pub fn place_form(
    form: &Form,
    groups: &[GroupSize],
    canvas: Rect,
    card: Rect,
    others: &[Rect],
) -> Option<Place> {
    let size = size(form, groups, card.width());
    let rect = fit(canvas, card, size, form.shape == Shape::Row, others)?;
    Some(Place {
        form: form.clone(),
        rect,
    })
}

/// The best form that fits under `card`, and its place.
pub fn place(groups: &[GroupSize], canvas: Rect, card: Rect, others: &[Rect]) -> Option<Place> {
    forms(groups)
        .iter()
        .find_map(|f| place_form(f, groups, canvas, card, others))
}

/// The parts of a placed area: each caption, and each chip as (group, chip, its target).
struct Parts {
    captions: Vec<(usize, Pos2)>,
    chips: Vec<(usize, usize, Rect)>,
}

fn parts(place: &Place, groups: &[GroupSize]) -> Parts {
    let shown = &groups[..place.form.chips.len()];
    let r = place.rect;
    let (mut captions, mut chips) = (Vec::new(), Vec::new());
    let mut y = r.top();
    for (g, (group, n)) in shown.iter().zip(&place.form.chips).enumerate() {
        let left = r.left() + GAP;
        match place.form.shape {
            Shape::Row => {
                if group.caption.is_some() {
                    captions.push((g, pos2(left, y + TARGET_H / 2.0)));
                }
                let mut x = left + chips_x(group, shown);
                for (i, w) in group.chips[..*n].iter().enumerate() {
                    let chip = Rect::from_min_size(pos2(x, y), vec2(*w, TARGET_H));
                    chips.push((g, i, chip));
                    x += w + GAP;
                }
                y += TARGET_H;
            }
            Shape::Column => {
                if group.caption.is_some() {
                    // nearer to its chips than to the group above
                    captions.push((g, pos2(left, y + CAPTION_H * 0.6)));
                    y += CAPTION_H;
                }
                for i in 0..*n {
                    let w = r.width() - 2.0 * GAP;
                    let chip = Rect::from_min_size(pos2(left, y), vec2(w, TARGET_H));
                    chips.push((g, i, chip));
                    y += TARGET_H;
                }
            }
        }
    }
    Parts { captions, chips }
}

/// The text of a chip, with an ellipsis when it is too long.
fn chip_text(ui: &Ui, text: &str, color: Color32) -> Arc<Galley> {
    one_line(ui, text, TextRole::Button, color, MAX_TEXT_W)
}

/// The text of the [`Line`].
fn line_text(ui: &Ui, text: &str, color: Color32) -> Arc<Galley> {
    one_line(ui, text, TextRole::Label, color, MAX_LINE_W)
}

fn one_line(ui: &Ui, text: &str, role: TextRole, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_string(), role.font(), color);
    job.wrap = TextWrapping {
        max_width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('\u{2026}'),
    };
    ui.painter().layout_job(job)
}

/// The space for the check mark of a chosen button. Both buttons of a choice have it, so that
/// nothing moves when the choice changes.
const CHECK_W: f32 = 16.0;

/// The widths of the `lines` and of `groups` in the fonts of `ui`.
pub fn measure(ui: &Ui, lines: &[Line], groups: &[Group]) -> Vec<GroupSize> {
    let caption = |text: &str| {
        let font = TextRole::Caption.font();
        let g = ui
            .painter()
            .layout_no_wrap(text.to_string(), font, Color32::WHITE);
        g.size().x.ceil()
    };
    let chip = |text: &str| {
        let w = chip_text(ui, text, Color32::WHITE).size().x.ceil();
        (w + 2.0 * CHIP_PAD).max(TARGET_H)
    };
    let button = |b: &LineButton| chip(&b.label) + b.chosen.map_or(0.0, |_| CHECK_W);
    let text = |l: &Line| line_text(ui, &l.text, Color32::WHITE).size().x.ceil();
    let lines = lines.iter().map(|l| GroupSize {
        line: true,
        caption: (!l.text.is_empty()).then(|| text(l)),
        chips: l.buttons.iter().map(button).collect(),
    });
    let groups = groups.iter().map(|g| GroupSize {
        line: false,
        caption: g.kind.caption().map(caption),
        chips: g.entries.iter().map(|s| chip(&s.text)).collect(),
    });
    lines.chain(groups).collect()
}

/// What the user did with the chips in a frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    pub clicked: Option<Suggestion>,
    /// The chip under the pointer, else the one with the keyboard focus.
    pub hovered: Option<Suggestion>,
    /// The button of the [`Line`] that was clicked.
    pub pressed: Option<LineAct>,
    /// The pointer or the keyboard focus is on the button that adds the missing nodes.
    pub on_add: bool,
}

/// The layer of the area.
pub fn layer() -> egui::LayerId {
    egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::unique("terrane-graph-suggestions"),
    )
}

/// The colour of a ghost wire on the canvas: the kind colour at `strength`, or as much darker
/// (lighter in the dark theme) as [`GHOST_CONTRAST`] needs. The light kind colours are for
/// whole wires; dots in them are lost between the dots of the grid.
pub fn ghost_color(t: &Tokens, kind: Color32, strength: f32) -> Color32 {
    let enough = |c: &Color32| contrast_ratio(*c, t.canvas) >= GHOST_CONTRAST;
    let soft = mix(t.canvas, kind, strength);
    let stronger = (0..=20).map(|i| mix(kind, t.text, i as f32 / 20.0));
    std::iter::once(soft)
        .chain(stronger)
        .find(enough)
        .unwrap_or(t.text)
}

/// Draw the `lines` and the chips of `groups` at `place`. With `focus` the chosen button of the
/// bar takes the keyboard focus. Each chip is a button in the Tab order with the name of
/// its suggestion ([`Suggestion::name`]).
pub fn show(
    ui: &Ui,
    place: &Place,
    sizes: &[GroupSize],
    lines: &[Line],
    groups: &[Group],
    focus: bool,
) -> Picked {
    let t = tokens(ui.ctx());
    let mut picked = Picked::default();
    let mut focused = None;
    let layer = layer();
    egui::Area::new(layer.id)
        .order(layer.order)
        .fixed_pos(place.rect.min)
        .constrain(false)
        .show(ui.ctx(), |ui| {
            // the backing takes the clicks between the chips: the canvas is not under them
            ui.allocate_rect(place.rect, Sense::hover());
            ui.painter().rect(
                place.rect,
                metrics::RADIUS_SURFACE,
                t.panel,
                Stroke::new(metrics::BORDER, t.separator),
                egui::StrokeKind::Inside,
            );
            let parts = parts(place, sizes);
            let first = lines.len();
            for (g, at) in parts.captions {
                if let Some(l) = lines.get(g) {
                    paint_line(ui, place, l, at, &t);
                    continue;
                }
                let g = g - first;
                ui.painter().text(
                    at,
                    Align2::LEFT_CENTER,
                    groups[g].kind.caption().unwrap_or_default(),
                    TextRole::Caption.font(),
                    t.text_secondary,
                );
            }
            for (g, i, rect) in parts.chips {
                if let Some(l) = lines.get(g) {
                    let b = &l.buttons[i];
                    match b.chosen {
                        Some(on) => choice_button(ui, l, i, rect, focus && on, &mut picked),
                        None => line_button(ui, place, b, rect, &t, &mut picked),
                    }
                    continue;
                }
                let g = g - first;
                let s = &groups[g].entries[i];
                let resp = ui.interact(rect, ui.scope_id().with(s.key()), Sense::click());
                let text = chip_text(ui, &s.text, t.text);
                let cut = text.elided;
                button_at(ui, &resp, text, &s.name(), &value(s), CHIP_H);
                if resp.clicked() {
                    picked.clicked = Some(s.clone());
                }
                if resp.hovered() {
                    picked.hovered = Some(s.clone());
                } else if resp.has_focus() {
                    focused = Some(s.clone());
                }
                let whole = cut.then(|| s.text.clone());
                let tip: Vec<String> = whole.into_iter().chain(s.why.clone()).collect();
                if !tip.is_empty() {
                    tooltip(place, &resp, &tip.join("\n"));
                }
            }
        });
    picked.hovered = picked.hovered.or(focused);
    picked
}

/// The text of the line: a label for the screen reader and for scripts too.
fn paint_line(ui: &Ui, place: &Place, line: &Line, at: Pos2, t: &Tokens) {
    let text = line_text(ui, &line.text, t.text);
    let cut = text.elided;
    let rect = Align2::LEFT_CENTER.anchor_size(at, text.size());
    ui.painter().galley(rect.min, text, t.text);
    let resp = ui.interact(rect, ui.scope_id().with("missing"), Sense::hover());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &line.text));
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(line.text.clone(), HitRole::Label, &resp)
            .with_pane(crate::canvas::PANE),
    );
    if cut {
        tooltip(place, &resp, &line.text);
    }
}

fn line_button(
    ui: &Ui,
    place: &Place,
    button: &LineButton,
    rect: Rect,
    t: &Tokens,
    picked: &mut Picked,
) {
    let id = ui.scope_id().with(("missing", &button.label));
    let resp = ui.interact(rect, id, Sense::click());
    let add = button.act == LineAct::AddMissing;
    // the one main action of the area
    let (kind, color, value) = match add {
        true => (ButtonKind::Primary, t.on_accent, "add_missing"),
        false => (ButtonKind::Secondary, t.text, "content"),
    };
    let text = chip_text(ui, &button.label, color);
    paint_button(ui, &resp, text, &button.label, value, kind, CHIP_H);
    if resp.clicked() {
        picked.pressed = Some(button.act.clone());
    }
    if add && (resp.hovered() || resp.has_focus()) {
        picked.on_add = true;
    }
    if let Some(tip) = &button.tip {
        tooltip(place, &resp, tip);
    }
}

/// Button `i` of the bar. The present choice has a check mark and the main fill. The arrow keys
/// take the other one, as in a group of radio buttons.
fn choice_button(ui: &Ui, bar: &Line, i: usize, rect: Rect, focus: bool, picked: &mut Picked) {
    let t = tokens(ui.ctx());
    let id = |i: usize| ui.scope_id().with(("choice", i));
    let button = &bar.buttons[i];
    let on = button.chosen == Some(true);
    let resp = ui.interact(rect, id(i), Sense::click());
    let (kind, color) = match on {
        true => (ButtonKind::Primary, t.on_accent),
        false => (ButtonKind::Secondary, t.text),
    };
    let text = chip_text(ui, &button.label, color);
    let value = if on { "on" } else { "off" };
    let space = pos2(rect.left() + CHIP_PAD, rect.center().y);
    crate::hints::paint_button_at(
        ui,
        &resp,
        (text, if on { CHECK_W * 0.5 } else { 0.0 }),
        &button.label,
        value,
        kind,
        CHIP_H,
    );
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, &button.label)
    });
    if on {
        let at = |x: f32, y: f32| space + vec2(x, y);
        let mark = vec![at(0.0, 0.0), at(3.5, 3.5), at(10.0, -4.0)];
        let stroke = Stroke::new(1.8, color);
        ui.painter().add(egui::Shape::line(mark, stroke));
    }
    if focus {
        resp.request_focus();
    }
    if resp.clicked() {
        picked.pressed = Some(button.act.clone());
    }
    if resp.has_focus() {
        let arrows = egui::EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, arrows));
        let pressed = |k| ui.input(|i| i.key_pressed(k));
        let next = pressed(egui::Key::ArrowRight) || pressed(egui::Key::ArrowDown);
        let before = pressed(egui::Key::ArrowLeft) || pressed(egui::Key::ArrowUp);
        let other = match (next, before) {
            (true, false) => (i + 1).min(bar.buttons.len() - 1),
            (false, true) => i.saturating_sub(1),
            _ => i,
        };
        if other != i {
            ui.memory_mut(|m| m.request_focus(id(other)));
            picked.pressed = Some(bar.buttons[other].act.clone());
        }
    }
}

/// The tooltip of a chip, beside the area: below a row and at the right of a column. Right under
/// the chip it would cover the next chips.
fn tooltip(place: &Place, chip: &egui::Response, text: &str) {
    let (anchor, align) = match place.form.shape {
        Shape::Row => (
            Rect::from_x_y_ranges(chip.rect.x_range(), place.rect.y_range()),
            RectAlign::BOTTOM_START,
        ),
        Shape::Column => (
            Rect::from_x_y_ranges(place.rect.x_range(), chip.rect.y_range()),
            RectAlign::RIGHT,
        ),
    };
    let mut tip = egui::Tooltip::for_enabled(chip);
    tip.popup = tip.popup.anchor(anchor).align(align);
    tip.show(|ui| ui.label(text));
}

/// What scripts read for a chip: the type of the node that it adds after this one, else the key
/// of the suggestion.
pub fn value(s: &Suggestion) -> String {
    match &s.step {
        Step::AddAfter { type_id, .. } => (*type_id).to_string(),
        _ => s.key(),
    }
}

/// The part of the segment `a`-`b` inside `r`, as distances from `a`.
fn inside(a: Pos2, b: Pos2, r: Rect) -> Option<[f32; 2]> {
    let len = a.distance(b);
    if len < 1e-3 {
        return None;
    }
    let d = (b - a) / len;
    let (mut lo, mut hi) = (0.0f32, len);
    for (at, step, min, max) in [(a.x, d.x, r.min.x, r.max.x), (a.y, d.y, r.min.y, r.max.y)] {
        if step.abs() < 1e-6 {
            if at < min || at > max {
                return None;
            }
            continue;
        }
        let (p, q) = ((min - at) / step, (max - at) / step);
        lo = lo.max(p.min(q));
        hi = hi.min(p.max(q));
    }
    (lo < hi).then_some([lo, hi])
}

/// The dots of the line `pts` that are in `view`: a ghost can be much longer than the view.
pub fn dots(pts: &[Pos2], view: Rect) -> Vec<[Pos2; 2]> {
    let step = DOT + DOT_GAP;
    let mut out = Vec::new();
    let mut before = 0.0;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let len = a.distance(b);
        if let Some([lo, hi]) = inside(a, b, view) {
            let at = |s: f32| a + (b - a) * ((s - before) / len);
            let mut k = ((before + lo) / step).floor();
            while k * step < before + hi {
                let (s, e) = (
                    (k * step).max(before + lo),
                    (k * step + DOT).min(before + hi),
                );
                if s < e {
                    out.push([at(s), at(e)]);
                }
                k += 1.0;
            }
        }
        before += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANVAS: Rect = Rect {
        min: Pos2::ZERO,
        max: Pos2 { x: 800.0, y: 500.0 },
    };

    fn group(caption: bool, chips: &[f32]) -> GroupSize {
        GroupSize {
            line: false,
            caption: caption.then_some(60.0),
            chips: chips.to_vec(),
        }
    }

    fn groups() -> Vec<GroupSize> {
        vec![
            group(true, &[100.0, 80.0, 90.0]),
            group(true, &[150.0, 60.0]),
        ]
    }

    fn card(x: f32, y: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(168.0, 100.0))
    }

    #[test]
    fn a_free_place_gives_a_row_directly_under_the_card() {
        let c = card(100.0, 50.0);
        let p = place(&groups(), CANVAS, c, &[]).expect("a place");
        assert_eq!(p.form.shape, Shape::Row);
        assert_eq!(p.form.chips, [3, 2]);
        assert_eq!(p.rect.min, c.left_bottom());
        assert_eq!(p.rect.height(), 2.0 * TARGET_H);
    }

    #[test]
    fn a_row_moves_left_but_keeps_touching_the_card() {
        // the right edge of the graph
        let c = card(600.0, 50.0);
        let p = place(&groups(), CANVAS, c, &[]).expect("a place");
        assert_eq!(p.form.shape, Shape::Row);
        assert!(p.rect.right() <= CANVAS.right() && p.rect.right() > c.left());
        // a card at the lower right
        let c = card(300.0, 50.0);
        let near = card(540.0, 120.0);
        let p = place(&groups(), CANVAS, c, &[near]).expect("a place");
        assert_eq!(p.form.shape, Shape::Row);
        assert!(p.rect.right() < near.left() && p.rect.left() < c.left());
    }

    #[test]
    fn a_blocked_row_becomes_a_column_and_then_smaller() {
        let c = card(300.0, 50.0);
        let both = [card(60.0, 120.0), card(540.0, 120.0)];
        let p = place(&groups(), CANVAS, c, &both).expect("a place");
        assert_eq!(p.form.shape, Shape::Column);
        assert_eq!(p.form.chips, [3, 2]);
        assert_eq!(p.rect.left(), c.left());
        assert!(p.rect.width() >= c.width());
        // less height: the last group goes first, then the chips
        let low = |h: f32| {
            let canvas = Rect::from_min_size(Pos2::ZERO, vec2(800.0, h));
            place(&groups(), canvas, c, &both).map(|p| p.form.chips)
        };
        assert_eq!(low(310.0), Some(vec![3]));
        assert_eq!(low(265.0), Some(vec![2]));
        // a row of two chips is short enough to go between the cards
        assert_eq!(low(200.0), Some(vec![2]));
        assert_eq!(low(190.0), None);
    }

    #[test]
    fn the_line_is_the_last_thing_that_is_left_out() {
        let line = GroupSize {
            line: true,
            caption: Some(180.0),
            chips: vec![130.0],
        };
        let sizes: Vec<GroupSize> = std::iter::once(line).chain(groups()).collect();
        let c = card(300.0, 50.0);
        let low = |h: f32| {
            let canvas = Rect::from_min_size(Pos2::ZERO, vec2(800.0, h));
            place(&sizes, canvas, c, &[]).map(|p| (p.form.chips, p.rect.width()))
        };
        // the long text of the line does not push the chips to the right
        let without = place(&groups(), CANVAS, c, &[]).map(|p| p.rect.width());
        assert_eq!(low(500.0).map(|p| p.1), without);
        assert_eq!(low(500.0).map(|p| p.0), Some(vec![1, 3, 2]));
        assert_eq!(low(240.0).map(|p| p.0), Some(vec![1, 3]));
        assert_eq!(low(195.0).map(|p| p.0), Some(vec![1]));
        assert_eq!(low(190.0), None);
        // a node that only the user can complete has a line without a button
        let text = GroupSize {
            line: true,
            caption: Some(100.0),
            chips: Vec::new(),
        };
        let p = place(&[text], CANVAS, c, &[]).expect("a place");
        assert_eq!(p.rect.size(), vec2(116.0, TARGET_H));
    }

    #[test]
    fn no_place_is_above_the_card_or_over_another_card() {
        let sizes = [groups(), vec![group(false, &[120.0])]];
        let mut found = 0;
        for i in 0..4000u32 {
            // a fixed spread of places, not a random one
            let at = |k: u32, n: u32| (i.wrapping_mul(k) % n) as f32;
            let c = card(at(37, 900) - 100.0, at(53, 600) - 80.0);
            let others = [
                card(at(71, 900) - 100.0, at(91, 600) - 80.0),
                card(at(113, 900) - 100.0, at(17, 600) - 80.0),
            ];
            for s in &sizes {
                let Some(p) = place(s, CANVAS, c, &others) else {
                    continue;
                };
                found += 1;
                assert_eq!(p.rect.top(), c.bottom());
                assert!(CANVAS.contains_rect(p.rect), "{:?}", p.rect);
                assert!(p.rect.left() < c.right() && c.left() < p.rect.right());
                assert!(!others.iter().any(|o| overlap(*o, p.rect)));
                for (_, _, chip) in parts(&p, s).chips {
                    assert!(p.rect.contains_rect(chip), "{chip:?} in {:?}", p.rect);
                    assert!(chip.height() >= 44.0 && chip.width() >= 44.0);
                }
            }
        }
        assert!(found > 2000, "{found}");
    }

    #[test]
    fn a_view_that_shows_the_area_at_its_edge_has_room_for_it() {
        use crate::view::View;
        // the graph is lower than the card with one row
        let canvas = Rect::from_min_size(pos2(412.0, 610.0), vec2(700.0, 150.0));
        let area = vec2(400.0, TARGET_H);
        for zoom in [0.5, 0.64, 0.8, 1.0, 1.25, 1.5625, 1.953_125] {
            for i in 0..500 {
                let (x, y) = (i as f32 * 16.0 - 3000.0, i as f32 * 48.0 - 9000.0);
                let card = [x, y, x + 168.0, y + 330.0];
                let mut v = View {
                    pan: vec2(0.3 * i as f32, 0.7),
                    zoom,
                };
                v.reveal_low(canvas, [x, y, card[2], card[3] + area.y / zoom]);
                let on_screen = v.rect_to_screen(canvas, card);
                let place = fit(canvas, on_screen, area, true, &[]);
                assert!(place.is_some(), "{on_screen:?} at zoom {zoom}");
            }
        }
    }

    #[test]
    fn a_ghost_wire_has_contrast_in_both_themes() {
        use terrane_core::data::PortKind::*;
        for t in [Tokens::dark(), Tokens::light()] {
            for k in [Height, Mask, Scalar, Vector2, Color, Path, Points, Masks] {
                let kind = crate::model::kind_color(&t, k);
                for strength in [0.7, 1.0] {
                    let c = ghost_color(&t, kind, strength);
                    let ratio = contrast_ratio(c, t.canvas);
                    assert!(ratio >= 3.0, "{k:?} at {strength}: {ratio}");
                }
            }
        }
    }

    #[test]
    fn the_dots_are_short_and_stop_at_the_view() {
        let far = [pos2(-7000.0, 10.0), pos2(7000.0, 10.0), pos2(7000.0, 90.0)];
        let d = dots(&far, CANVAS);
        assert!(d.len() < 130, "{}", d.len());
        assert!(d.len() > 100);
        for [a, b] in d {
            assert!(a.distance(b) <= DOT + 1e-2);
            assert!(CANVAS.expand(0.1).contains(a) && CANVAS.expand(0.1).contains(b));
        }
        assert!(dots(&[pos2(5.0, 5.0)], CANVAS).is_empty());
    }
}
