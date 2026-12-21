//! Tests of the stack panel (`panel.rs`).

use super::*;

#[test]
fn masonry_fills_the_shortest_column_first() {
    // 1000 px: three columns of (1000 - 24) / 3
    let (cards, h) = masonry(1000.0, &[100.0, 50.0, 80.0, 60.0, 30.0]);
    let w = (1000.0 - 2.0 * GAP) / 3.0;
    assert_eq!(cards[0], [0.0, 0.0, w, 100.0]);
    assert_eq!(cards[1], [w + GAP, 0.0, w, 50.0]);
    assert_eq!(cards[2], [2.0 * (w + GAP), 0.0, w, 80.0]);
    // the fourth goes under the shortest (column 1, bottom 50 + gap)
    assert_eq!(cards[3], [w + GAP, 50.0 + GAP, w, 60.0]);
    // the fifth under column 2 (bottom 80 + gap) rather than column 0 (100 + gap)
    assert_eq!(cards[4], [2.0 * (w + GAP), 80.0 + GAP, w, 30.0]);
    assert_eq!(h, 50.0 + GAP + 60.0);
}

#[test]
fn masonry_keeps_one_column_when_narrow() {
    let (cards, h) = masonry(200.0, &[40.0, 40.0]);
    assert_eq!(cards.len(), 2);
    assert_eq!(cards[0][0], 0.0);
    assert_eq!(cards[1][1], 40.0 + GAP);
    assert!(cards[0][2] <= 200.0);
    assert_eq!(h, 80.0 + GAP);
    assert_eq!(masonry(500.0, &[]).1, 0.0);
}

#[test]
fn card_height_grows_with_rows() {
    assert_eq!(card_h(2) - card_h(1), ROW_H + ROW_GAP);
    assert!(card_h(0) > HEADER_H + ADD_H);
}

#[test]
fn status_words_follow_the_graph_cards() {
    let s = AppState::default();
    assert_eq!(
        status(&s, NodeId(0), false, false, false),
        (Some("Unknown".into()), Some(Status::Error))
    );
    assert_eq!(
        status(&s, NodeId(0), true, true, false),
        (Some("Bypassed".into()), None)
    );
    assert_eq!(
        status(&s, NodeId(0), false, true, true),
        (Some("Needs input".into()), Some(Status::Warning))
    );
    assert_eq!(status(&s, NodeId(0), false, true, false), (None, None));
}

#[test]
fn a_new_panel_is_empty_and_idle() {
    let p = StackPanel::new();
    assert!(p.stacks().is_empty());
    assert!(p.message().is_none());
    assert!(p.picker().is_none());
    assert!(p.dragging().is_none());
    assert_eq!(p.id(), PANEL_ID);
    assert_eq!(p.title(), "Stack");
    assert_eq!(p.slot(), Slot::Editor);
    assert_eq!(p.shortcut(), Some("Ctrl 2"));
    let pk = AddPicker::new(NodeId(3), AddAt::Above, pos2(1.0, 2.0));
    assert_eq!(pk.anchor, NodeId(3));
    assert!(pk.query.is_empty());
}
