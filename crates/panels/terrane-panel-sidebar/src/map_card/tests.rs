use std::path::Path;
use std::sync::Arc;

use terrane_core::project::format::Project;

use super::*;

/// The app with the template of `map` open.
fn app(map: &MapType) -> AppState {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let mut app = AppState::new(Arc::new(reg));
    let stem = crate::templates::slug(&map.template);
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../assets/templates");
    let loaded = Project::load(&dir.join(format!("{stem}.terrane"))).expect("template");
    app.doc.project = loaded.project;
    app
}

/// "Replace with" is only there when no wire is lost and the node needs no file.
#[test]
fn only_relief_shade_can_take_the_place_of_a_node() {
    let mut found = Vec::new();
    for map in &Maps::builtin().types {
        let app = app(map);
        let g = open_map(&app, &map.lesson).expect("the map is open");
        for n in &map.nodes {
            for c in &n.choices {
                let id = g.node(&n.key).expect("node");
                if let Some(r) = replacement(&app, app.registry(), id, c) {
                    assert_eq!(r.dropped, 0);
                    found.push((map.id.as_str(), n.key.as_str(), r.to));
                }
            }
        }
    }
    assert_eq!(found, [("weather", "shaded", "Relief Shade")]);
}

#[test]
fn the_captions_are_there_only_for_the_map_of_the_lesson() {
    let map = &Maps::builtin().types[0];
    let app = app(map);
    let words = captions(&app, Some(&map.lesson));
    let of = |key: &str| {
        let g = open_map(&app, &map.lesson).expect("open");
        words.get(&g.node(key).expect(key)).copied()
    };
    assert_eq!(of("smooth"), Some("Optional"));
    assert_eq!(
        of("hills"),
        Some("Other choice"),
        "Import can take its place"
    );
    assert_eq!(of("sheet"), None, "needed");
    assert!(captions(&app, None).is_empty(), "no lesson runs");
    assert!(captions(&app, Some("first-terrain")).is_empty());
    let other = &Maps::builtin().types[1].lesson;
    assert!(captions(&app, Some(other)).is_empty(), "another graph");
}
