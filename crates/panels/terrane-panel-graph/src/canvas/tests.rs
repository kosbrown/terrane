//! Tests of the graph canvas (`canvas.rs`).

use super::*;

#[test]
fn chips_and_times() {
    assert_eq!(res_chip(1024), "1K");
    assert_eq!(res_chip(512), "512");
    assert_eq!(format_ms(1500.0), "1.5 s");
    assert_eq!(format_ms(12.4), "12 ms");
    assert_eq!(cat_word("landform"), "Landform");
    assert_eq!(cat_word("trial"), "Trial");
    assert_eq!(port_target(Side::In, "height"), "in:height");
    assert_eq!(port_target(Side::Out, "height"), "out:height");
}

#[test]
fn issues_follow_the_types_params_and_wires() {
    use std::sync::Arc;
    use terrane_app_core::edits::{Edit, Transaction};
    use terrane_app_core::state::document::Document;
    use terrane_core::graph::NodeDoc;
    use terrane_core::project::format::Project;
    let reg = crate::test_nodes::registry();
    let mut p = Project::new("Test");
    let a = p.graph.add_node(NodeDoc::new("t.source"));
    let b = p.graph.add_node(NodeDoc::new("t.chain"));
    let mut app = AppState::new(Arc::new(crate::test_nodes::registry()));
    app.replace_document(Document::from_project(p, None));
    let mut panel = GraphPanel::new();
    let mut found = |app: &AppState| {
        panel.refresh_issues(app, &reg);
        // the same as a new check
        let mut new = BTreeMap::new();
        for i in app.doc.project.graph.check(&reg) {
            new.entry(i.node).or_insert(i.msg);
        }
        let known = panel.issues.found.iter().map(|(n, i)| (*n, i.text.clone()));
        assert_eq!(known.collect::<BTreeMap<_, _>>(), new);
        new.contains_key(&b)
    };
    let commit = |app: &mut AppState, edit: Edit| {
        app.commit(Transaction::new("Edit").with(edit))
            .expect("commit");
    };
    assert!(found(&app), "the input has no wire");
    commit(&mut app, Edit::MoveNodes(vec![(b, [400.0, 0.0])]));
    assert!(found(&app), "a card moved");
    let wire = Edge {
        from: PortRef::new(a, "height"),
        to: PortRef::new(b, "height"),
        slot: 0,
    };
    commit(&mut app, Edit::Connect(wire.clone()));
    assert!(!found(&app), "wired");
    commit(&mut app, Edit::MoveNodes(vec![(b, [500.0, 0.0])]));
    assert!(!found(&app), "a card moved");
    commit(&mut app, Edit::Disconnect(wire));
    assert!(found(&app), "the wire is gone");
}
