//! The node note (HL13, own design): a short line of the user's text on a node, stored in
//! `NodeDoc::note` and changed with `Edit::SetNote` (one undo step).
//!
//! The card shows the note as one line just under its bottom edge, in the secondary text colour
//! and cut to the card width with an ellipsis; the whole text is in the card's tooltip. The card
//! menu's **Add note...** / **Edit note...** opens a one-line field under the card: Enter or a
//! click elsewhere keeps the text, Escape cancels, and an empty field removes the note.

use egui::{Align2, FontId, Key, Painter, Pos2, Rect, Ui, pos2, vec2};
use terrane_app_core::edits::{Edit, NOTE_MAX_CHARS, Transaction};
use terrane_core::graph::NodeId;
use terrane_ui_kit::fonts::{self, Weight};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::graph_tokens;
use terrane_ui_kit::tokens::metrics;

use crate::canvas::PANE;

/// HitRegistry label of a drawn note (its value is the whole note, its node the card's node).
pub const NOTE_LABEL: &str = "Node note";
/// HitRegistry label of the note field.
pub const FIELD_LABEL: &str = "Note";
/// Hint text of the empty note field.
pub const FIELD_HINT: &str = "Add a short note";
/// Menu item of a card without a note.
pub const ADD_ITEM: &str = "Add note...";
/// Menu item of a card with a note.
pub const EDIT_ITEM: &str = "Edit note...";

/// Gap between the card's bottom edge and the note line, canvas pixels at 100 % zoom.
const NOTE_GAP: f32 = 4.0;
/// Height that the note line takes under a card, with its gap, canvas pixels at 100 % zoom.
pub const LINE_H: f32 = 18.0;
/// Width of the note field, screen points (about 40 characters of body text).
const FIELD_WIDTH: f32 = 260.0;
/// The ellipsis that ends a cut note.
const ELLIPSIS: char = '\u{2026}';

/// The menu item for a node with or without a note.
pub fn menu_item(has_note: bool) -> &'static str {
    if has_note { EDIT_ITEM } else { ADD_ITEM }
}

/// The longest prefix of `text` that `fits` (a width test), ending with an ellipsis when cut.
pub fn cut_to_fit(text: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(text) {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    // binary search over the number of kept characters
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().chain([&ELLIPSIS]).collect();
        if fits(&candidate) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let kept: String = chars[..lo].iter().collect();
    format!("{}{ELLIPSIS}", kept.trim_end())
}

/// Draw `note` under the card `card` (screen rect) at zoom `z` and register it.
pub fn paint(ui: &Ui, painter: &Painter, card: Rect, z: f32, note: &str, node: NodeId) {
    let t = graph_tokens(ui.ctx());
    let font = FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular));
    let width = card.width();
    let shown = cut_to_fit(note, |s| {
        painter
            .layout_no_wrap(s.to_string(), font.clone(), t.text_secondary)
            .size()
            .x
            <= width
    });
    let at = pos2(card.left(), card.bottom() + NOTE_GAP * z);
    let r = painter.text(at, Align2::LEFT_TOP, shown, font, t.text_secondary);
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(NOTE_LABEL, HitRole::Label, r.intersect(painter.clip_rect()))
            .with_node(node.0)
            .with_value(note)
            .with_pane(PANE),
    );
}

/// Draw a short word above the card `card` (a map lesson says there that the map can do without
/// the node) and register it.
pub fn paint_caption(ui: &Ui, painter: &Painter, card: Rect, z: f32, word: &str, node: NodeId) {
    let t = graph_tokens(ui.ctx());
    let font = FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular));
    let at = pos2(card.left(), card.top() - NOTE_GAP * z);
    let r = painter.text(at, Align2::LEFT_BOTTOM, word, font, t.text_secondary);
    let visible = r.intersect(painter.clip_rect());
    if visible.is_positive() {
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(word, HitRole::Label, visible)
                .with_node(node.0)
                .with_pane(PANE),
        );
    }
}

/// An open note field.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteEditor {
    pub node: NodeId,
    pub text: String,
    /// The text when the field opened (no edit when it is unchanged).
    pub original: String,
    /// The field had focus once (it is focused when it opens).
    focused: bool,
}

/// What the user did with the field this frame.
#[derive(Clone, Debug)]
pub enum NoteOutcome {
    Open,
    /// Keep the text: the transaction to apply (`None` when nothing changed).
    Done(Option<Transaction>),
    Cancel,
}

impl NoteEditor {
    pub fn new(node: NodeId, note: Option<&str>) -> Self {
        let text = note.unwrap_or_default().to_string();
        Self {
            node,
            original: text.clone(),
            text,
            focused: false,
        }
    }

    /// The edit that stores the field's text; `None` when it did not change.
    pub fn commit(&self) -> Option<Transaction> {
        let text = self.text.trim();
        if text == self.original.trim() {
            return None;
        }
        let note = (!text.is_empty()).then(|| text.to_string());
        Some(Transaction::single(Edit::SetNote {
            node: self.node,
            note,
        }))
    }

    /// Show the field with its top-left corner at `at` (screen).
    pub fn show(&mut self, ui: &Ui, at: Pos2) -> NoteOutcome {
        let mut out = NoteOutcome::Open;
        egui::Area::new(egui::Id::unique(("terrane-graph-note", self.node.0)))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.text)
                        .hint_text(FIELD_HINT)
                        .char_limit(NOTE_MAX_CHARS)
                        .desired_width(FIELD_WIDTH),
                );
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response(FIELD_LABEL, HitRole::TextField, &resp)
                        .with_node(self.node.0)
                        .with_value(self.text.clone())
                        .with_pane(PANE),
                );
                if !self.focused {
                    resp.request_focus();
                    self.focused = true;
                }
                let (enter, esc) =
                    ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                if esc {
                    out = NoteOutcome::Cancel;
                } else if enter || resp.lost_focus() {
                    out = NoteOutcome::Done(self.commit());
                }
            });
        out
    }
}

/// Where the note field opens for a card at `card` (screen): under its bottom-left corner.
pub fn field_pos(card: Rect, z: f32) -> Pos2 {
    card.left_bottom() + vec2(0.0, NOTE_GAP * z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_note_is_cut_with_an_ellipsis() {
        let fits = |s: &str| s.chars().count() <= 8;
        assert_eq!(cut_to_fit("short", fits), "short");
        assert_eq!(cut_to_fit("a much longer note", fits), "a much\u{2026}");
        assert_eq!(cut_to_fit("xyz", |_| false), "\u{2026}");
    }

    #[test]
    fn commit_trims_removes_blank_and_skips_no_change() {
        let mut e = NoteEditor::new(NodeId(3), Some("old"));
        assert!(e.commit().is_none());
        e.text = "  new text ".into();
        let tx = e.commit().expect("changed");
        assert_eq!(tx.label, "Edit note");
        assert!(matches!(
            &tx.edits[0],
            Edit::SetNote { node: NodeId(3), note: Some(n) } if n == "new text"
        ));
        e.text = "   ".into();
        assert!(matches!(
            &e.commit().expect("removed").edits[0],
            Edit::SetNote { note: None, .. }
        ));
        assert_eq!(menu_item(true), EDIT_ITEM);
        assert_eq!(menu_item(false), ADD_ITEM);
    }

    #[test]
    fn the_field_opens_focused_and_escape_cancels() {
        let ctx = egui::Context::default();
        terrane_ui_kit::theme::Theme::dark().apply(&ctx);
        let mut e = NoteEditor::new(NodeId(1), None);
        let mut outs = Vec::new();
        for i in 0..3 {
            let mut raw = egui::RawInput::default();
            if i == 2 {
                raw.events.push(egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            ctx.run_ui(raw, |ui| outs.push(e.show(ui, Pos2::new(10.0, 10.0))))
                .textures_delta
                .clear();
        }
        assert!(matches!(outs[0], NoteOutcome::Open));
        assert!(matches!(outs[2], NoteOutcome::Cancel));
        assert!(HitRegistry::frame(&ctx).by_label(FIELD_LABEL).is_some());
    }
}
