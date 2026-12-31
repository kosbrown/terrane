use std::path::PathBuf;

use proptest::prelude::*;
use terrane_core::graph::NodeDoc;
use terrane_core::project::format::Project;

use super::*;

fn known(words: &[&str]) -> Private {
    let mut p = Private::default();
    words.iter().for_each(|w| p.word(w));
    p
}

fn plain(text: &str) -> String {
    clean(text, &Private::default())
}

#[test]
fn paths_and_file_names_go_and_the_reason_stays() {
    for (text, want) in [
        (
            "cannot read /home/anna/map.png: denied",
            "cannot read <path>.png: denied",
        ),
        (
            "cannot read /home/anna/My Maps/Big Lake.png: No such file or directory (os error 2)",
            "cannot read <path>.png: No such file or directory (os error 2)",
        ),
        (
            "The folder /srv/Zoë's maps was not found.",
            "The folder <path> was not found.",
        ),
        ("Saved ~/maps/x.terrane.", "Saved <path>.terrane."),
        (
            "open file:///home/anna/a%20b.tif now",
            "open <path>.tif now",
        ),
        (
            "The file `/a b/c d.svg` was not found.",
            "The file `<path>.svg` was not found.",
        ),
        (
            "The file `maps/c d.svg` was not found.",
            "The file `<path>.svg` was not found.",
        ),
        (
            "Cannot open \"Emma's lake.PNG\"",
            "Cannot open \"<path>.png\"",
        ),
        ("Saved My Island of Emma.png.", "Saved <path>.png."),
        ("cannot create C:\\Users\\Anna\\x", "cannot create <path>"),
        ("(/tmp/a.json)", "(<path>.json)"),
        ("/a/b.png and /c/d.obj", "<path>.png and <path>.obj"),
        (
            "script fixtures/lake.jsonl (3 steps), artefacts in /x/y z",
            "script <path>.jsonl (3 steps), artefacts in <path>",
        ),
    ] {
        assert_eq!(plain(text), want, "{text}");
        assert_eq!(plain(want), want, "two times");
    }
}

#[test]
fn addresses_go() {
    assert_eq!(plain("from anna@example.org."), "from <removed>");
    assert_eq!(plain("bound to 127.0.0.1:4455"), "bound to <removed>");
    assert_eq!(plain("bound to fe80::1c2d"), "bound to <removed>");
}

#[test]
fn normal_messages_stay_as_they_are() {
    for text in [
        "threads 3 of 4 cores (Auto); compute auto",
        "The input Height has no wire.",
        "node erosion.hydraulic_erosion 42 ms, 1024 px, CPU",
        "missing input `color`",
        "Terrane 1.1.3, CPU/GPU, 9.8 m/s and/or 3/4",
        "called `Option::unwrap()` on a `None` value",
        "10:15:30",
        "two  spaces and an odd ` quote",
        "",
    ] {
        assert_eq!(plain(text), text);
    }
}

#[test]
fn known_names_go_wherever_they_are() {
    let p = known(&["Anna", "Big Lake", "/home/anna", "secret-token-1"]);
    let c = |t: &str| clean(t, &p);
    assert_eq!(c("BIG LAKE failed"), "<removed> failed");
    assert_eq!(c("key=secret-token-1!"), "key=<removed>!");
    assert_eq!(
        c("anna_maps anna2 Anna"),
        "<removed>_maps <removed>2 <removed>"
    );
    let home = c("cannot read /home/anna/x y/z: denied");
    assert_eq!(home, "cannot read <path>: denied");
    assert_eq!(c("in /home/anna."), "in <path>.");
    let p = known(&["/srv/My Maps/Big Lake.terrane"]);
    let text = "Saved /srv/my maps/big lake.terrane.";
    assert_eq!(clean(text, &p), "Saved <path>.terrane.");
}

#[test]
fn a_short_name_does_not_damage_other_words() {
    let p = known(&["al", "ann"]);
    assert_eq!(
        clean("total: cannot; al, ann", &p),
        "total: cannot; <removed>, <removed>"
    );
}

#[test]
fn the_names_in_a_document_are_known() {
    let mut project = Project::new("Emmas Reich");
    let mut n = NodeDoc::new("no.such_type_of_anna");
    n.label = Some("Omas Garten".into());
    n.note = Some("ask Bernd".into());
    n.params
        .set("file", ParamValue::FilePath("bilder/geheim.png".into()));
    let mut row = Params::new();
    row.set("name", ParamValue::Text("Karls Ebene".into()));
    n.params.set("layers", ParamValue::List(vec![row]));
    project.graph.add_node(n);
    let frames = serde_json::json!([{"title": "Rolfs Rahmen", "mode": "hillshade"}]);
    project.settings.insert("graph.frames".into(), frames);
    let doc = Document::from_project(project, Some(PathBuf::from("/data/Zwerg.terrane")));
    let mut p = Private::default();
    p.document(&doc, &Registry::new());
    for name in [
        "Emmas Reich",
        "no.such_type_of_anna",
        "Omas Garten",
        "ask Bernd",
        "geheim",
        "Karls Ebene",
        "Rolfs Rahmen",
        "Zwerg",
    ] {
        let text = clean(&format!("node {name} failed"), &p);
        assert_eq!(text, "node <removed> failed", "{name}");
    }
    assert_eq!(clean("hillshade", &p), "hillshade");
    // the list only grows
    p.document(&Document::new("Next"), &Registry::new());
    assert_eq!(clean("Zwerg", &p), REMOVED);
}

/// A new name is private at once, and a word of the program does not become private.
#[test]
fn names_given_in_a_session_are_private() {
    let mut reg = Registry::new();
    terrane_pack_trial::register(&mut reg);
    let spec = reg.iter().next().expect("a node").spec();
    let word = spec.label.split(' ').next().expect("a word").to_string();
    let mut s = crate::state::AppState::new(std::sync::Arc::new(reg));
    let mut n = NodeDoc::new(spec.type_id);
    n.label = Some("Omas Garten".into());
    s.doc.project.graph.add_node(n);
    s.doc.touch();
    s.end_frame();
    let text = clean_with(&s.private, &format!("Omas Garten {} {word}", spec.type_id));
    assert_eq!(text, format!("<removed> {} {word}", spec.type_id));
    for n in s.doc.project.graph.nodes.values_mut() {
        n.label = Some(word.clone());
    }
    s.doc.touch();
    s.end_frame();
    let text = clean_with(&s.private, &format!("Omas Garten {} {word}", spec.type_id));
    assert_eq!(text, format!("<removed> {} {word}", spec.type_id));
}

/// A setting of a document that holds a node type does not hide the type in the log.
#[test]
fn a_node_type_in_a_setting_is_not_private() {
    let mut reg = Registry::new();
    terrane_pack_trial::register(&mut reg);
    let ids: Vec<_> = reg.iter().map(|n| n.spec().type_id.to_string()).collect();
    let mut project = Project::new("Emmas Reich");
    let last = serde_json::json!({"last": ids});
    project.settings.insert("library".into(), last);
    let mut p = Private::default();
    p.document(&Document::from_project(project, None), &reg);
    for id in &ids {
        let text = format!("node {id} (node 1) ran");
        assert_eq!(clean(&text, &p), text);
    }
    assert_eq!(clean("Emmas Reich", &p), REMOVED);
}

/// A name that no message of the program has.
fn name() -> impl Strategy<Value = String> {
    "[A-ZÄÖ][a-zäöéñ]{4,9}q[0-9]{0,2}"
}

proptest! {
    #[test]
    fn no_known_name_is_left(names in prop::collection::vec(name(), 1..6), joint in "[ /_.,:-]") {
        let mut p = Private::default();
        names.iter().for_each(|n| p.word(n));
        let text = format!("cannot read {}: denied", names.join(&joint)).to_uppercase();
        let out = clean(&text, &p).to_lowercase();
        for n in &names {
            prop_assert!(!out.contains(&n.to_lowercase()), "{n} in {out}");
        }
    }

    /// Nobody told the app about these names.
    #[test]
    fn no_part_of_an_unknown_path_is_left(
        folders in prop::collection::vec(prop::collection::vec(name(), 1..4), 1..4),
        file in name(),
        start in prop::sample::select(vec!["/", "~/", "file:///", ""]),
        ext in prop::sample::select(vec![".png", ".terrane", ".OBJ"]),
        frame in prop::sample::select(vec![
            "cannot read {}: denied", "Saved {}.", "The file `{}` was not found.", "{}", "({})",
        ]),
    ) {
        let folders: Vec<String> = folders.iter().map(|f| f.join(" ")).collect();
        let text = frame.replace("{}", &format!("{start}{}/{file}{ext}", folders.join("/")));
        let out = plain(&text);
        prop_assert!(!out.contains('q'), "{text} -> {out}");
        prop_assert!(out.contains(&format!("<path>{}", ext.to_lowercase())), "{out}");
    }
}
