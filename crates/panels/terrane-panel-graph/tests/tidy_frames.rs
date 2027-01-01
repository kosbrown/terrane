//! Tidy with frames: each frame holds its nodes and no others, frames are apart, no wire goes
//! under a card, a second Tidy changes nothing, and all of it is one undo step.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use common::*;
use egui::Context;
use terrane_app_core::core::AppCore;
use terrane_app_core::edits::{Edit, FrameDoc};
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_graph::card_preview::{CardPreviews, PreviewMode, PreviewModes};
use terrane_panel_graph::frames;
use terrane_panel_graph::model::{self, Geometry};
use terrane_panel_graph::route;
use terrane_panel_graph::tidy::{tidy, tidy_framed};

fn run(ctx: &Context, c: &mut AppCore, out: &Path, text: &str) {
    let mut r = runner(text, out);
    let (code, h) = drive(ctx, c, &mut r, 2000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
}

/// The templates of `assets/templates` that have frames.
fn templates() -> Vec<(String, Project)> {
    let dir = repo_tests().join("../assets/templates");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("templates folder")
        .map(|f| f.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "terrane"))
        .collect();
    files.sort();
    let load = |p: &PathBuf| {
        let name = p.file_stem().expect("name").to_string_lossy().into_owned();
        (name, Project::load(p).expect("template loads").project)
    };
    let all = files.iter().map(load);
    all.filter(|(_, p)| !frames::load(p).is_empty()).collect()
}

fn frame(id: u64, nodes: &[u64]) -> FrameDoc {
    FrameDoc {
        id,
        title: format!("Frame {id}"),
        rect: [0.0, 0.0, 100.0, 100.0],
        nodes: nodes.iter().map(|n| NodeId(*n)).collect(),
    }
}

/// Tidy and apply it; checks that a second Tidy changes nothing.
fn tidied(
    g: &mut GraphDoc,
    fr: &mut Vec<FrameDoc>,
    reg: &Registry,
    modes: &PreviewModes,
    what: &str,
) {
    let new = tidy_framed(&Geometry::new(g, reg, modes), None, fr);
    for (id, p) in new.moves {
        g.nodes.get_mut(&id).expect("node").pos = p;
    }
    if let Some(f) = new.frames {
        *fr = f;
    }
    let again = tidy_framed(&Geometry::new(g, reg, modes), None, fr);
    assert_eq!(again, Default::default(), "{what}: a second tidy");
}

fn inside(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] >= b[0] && a[1] >= b[1] && a[2] <= b[2] && a[3] <= b[3]
}

/// Frames that share no node are apart, a frame in a frame is inside it, and a frame covers the
/// cards of its nodes and no other card; no wire goes under a card.
fn check(g: &GraphDoc, fr: &[FrameDoc], reg: &Registry, modes: &PreviewModes, what: &str) {
    let geo = Geometry::new(g, reg, modes);
    let known = |f: &FrameDoc| -> BTreeSet<NodeId> {
        f.nodes
            .iter()
            .copied()
            .filter(|n| g.nodes.contains_key(n))
            .collect()
    };
    for (i, f) in fr.iter().enumerate() {
        let own = known(f);
        for id in g.nodes.keys() {
            let card = geo.rect_of(*id).expect("card");
            if own.contains(id) {
                let inner = [f.rect[0], f.rect[1] + frames::TITLE_H, f.rect[2], f.rect[3]];
                assert!(inside(card, inner), "{what}: {id:?} in {}", f.title);
            } else {
                assert!(
                    !model::overlaps(card, f.rect),
                    "{what}: {id:?} under {}",
                    f.title
                );
            }
        }
        for o in &fr[i + 1..] {
            let other = known(o);
            if own.is_disjoint(&other) {
                assert!(
                    !model::overlaps(f.rect, o.rect),
                    "{what}: {} {}",
                    f.title,
                    o.title
                );
            } else if other.is_subset(&own) {
                assert!(inside(o.rect, f.rect), "{what}: {} in {}", o.title, f.title);
            } else if own.is_subset(&other) {
                assert!(inside(f.rect, o.rect), "{what}: {} in {}", f.title, o.title);
            }
        }
    }
    let cards: Vec<(NodeId, [f32; 4])> = g
        .nodes
        .keys()
        .map(|id| (*id, geo.block_of(*id).expect("card")))
        .collect();
    for (i, a) in cards.iter().enumerate() {
        for b in &cards[i + 1..] {
            assert!(
                !model::overlaps(a.1, b.1),
                "{what}: cards {:?} {:?}",
                a.0,
                b.0
            );
        }
    }
    let routes = route::routes(&geo, &g.edges);
    let wires = g.edges.iter().zip(routes.iter().flatten());
    assert_eq!(
        route::under_cards(&geo, wires),
        0,
        "{what}: wires under cards"
    );
}

#[test]
fn the_frames_of_every_template_follow_their_nodes() {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let all = templates();
    assert!(all.len() >= 13, "{} templates", all.len());
    for (name, p) in all {
        let ids: Vec<NodeId> = p.graph.nodes.keys().copied().collect();
        let previews = PreviewModes::default().with(&ids, Some(PreviewMode::Grey));
        for modes in [PreviewModes::default(), previews] {
            let (mut g, mut fr) = (p.graph.clone(), frames::load(&p));
            tidied(&mut g, &mut fr, &reg, &modes, &name);
            check(&g, &fr, &reg, &modes, &name);
        }
    }
}

/// A small random number generator (xorshift).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

fn random_graph(r: &mut Rng) -> GraphDoc {
    let mut g = GraphDoc::new();
    let n = 2 + r.below(28);
    for i in 0..n {
        let source = i == 0 || r.below(5) == 0;
        let mut d = NodeDoc::new(if source { "t.source" } else { "t.var" });
        d.pos = [r.below(2000) as f32, r.below(1500) as f32 + 0.5];
        d.bypass = r.below(6) == 0;
        if r.below(4) == 0 {
            d.note = Some("A note".into());
        }
        let id = g.add_node(d);
        if source {
            continue;
        }
        for slot in 0..1 + r.below(3) {
            let _ = g.connect(Edge {
                from: PortRef::new(NodeId(r.below(i)), "height"),
                to: PortRef::new(id, "items"),
                slot: slot as u32,
            });
        }
    }
    g
}

#[test]
fn random_graphs_keep_their_frames_apart() {
    let reg = registry(true);
    let modes = PreviewModes::default();
    for seed in 1..400u64 {
        let what = format!("seed {seed}");
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut g = random_graph(&mut r);
        // each node in one of some frames or in none, and a part of each frame in an inner frame
        let count = 1 + r.below(5);
        let mut lists = vec![Vec::new(); 2 * count as usize];
        for id in g.nodes.keys() {
            let k = r.below(count + 1);
            if k < count {
                lists[k as usize].push(id.0);
                if r.below(3) == 0 {
                    lists[(k + count) as usize].push(id.0);
                }
            }
        }
        // a node that is not in the document any more
        lists[0].push(999);
        let named = lists
            .iter()
            .enumerate()
            .filter(|(_, l)| l.iter().any(|n| *n != 999));
        let mut fr: Vec<FrameDoc> = named.map(|(i, l)| frame(i as u64, l)).collect();
        let (g0, fr0) = (g.clone(), fr.clone());
        tidied(&mut g, &mut fr, &reg, &modes, &what);
        check(&g, &fr, &reg, &modes, &what);
        // the same again from the start
        let (mut g1, mut fr1) = (g0, fr0);
        g1.edges.reverse();
        tidied(&mut g1, &mut fr1, &reg, &modes, &what);
        assert_eq!(
            (&g1.nodes, &fr1),
            (&g.nodes, &fr),
            "{what}: the same result"
        );
    }
}

#[test]
fn without_frames_the_layout_is_that_of_tidy() {
    let reg = registry(true);
    let modes = PreviewModes::default();
    for seed in 1..50u64 {
        let g = random_graph(&mut Rng(seed * 7919));
        let geo = Geometry::new(&g, &reg, &modes);
        let new = tidy_framed(&geo, None, &[]);
        assert_eq!(new.moves, tidy(&geo, None));
        assert_eq!(new.frames, None);
    }
}

/// 0 -> 1 -> 2 -> 3, all in a row, and 4 alone.
fn chain() -> GraphDoc {
    let mut g = GraphDoc::new();
    for i in 0..5 {
        let first = i == 0 || i == 4;
        let mut d = NodeDoc::new(if first { "t.source" } else { "t.chain" });
        d.pos = [i as f32 * 240.0, 0.0];
        let id = g.add_node(d);
        if !first {
            let edge = Edge {
                from: PortRef::new(NodeId(i - 1), "height"),
                to: PortRef::new(id, "height"),
                slot: 0,
            };
            g.connect(edge).expect("wire");
        }
    }
    g
}

#[test]
fn two_frames_with_a_node_in_common_cover_only_their_own_nodes() {
    let reg = registry(true);
    let modes = PreviewModes::default();
    let mut g = chain();
    let mut fr = vec![frame(1, &[0, 1, 2]), frame(2, &[2, 3])];
    tidied(&mut g, &mut fr, &reg, &modes, "shared");
    check(&g, &fr, &reg, &modes, "shared");
    // two frames with the same nodes: one inside the other
    let mut g = chain();
    let mut fr = vec![frame(1, &[0, 1]), frame(2, &[0, 1])];
    tidied(&mut g, &mut fr, &reg, &modes, "equal");
    assert!(inside(fr[1].rect, fr[0].rect) && fr[0].rect != fr[1].rect);
    // three that overlap in a ring: there is no good place, but it ends and stays the same
    let mut g = chain();
    let mut fr = vec![frame(1, &[0, 1]), frame(2, &[1, 2]), frame(3, &[2, 0])];
    tidied(&mut g, &mut fr, &reg, &modes, "ring");
}

/// The frames that share nodes in any way that has a good place: two frames, a chain of frames
/// in any order in the document, and a small frame over the edge of a larger one.
#[test]
fn frames_that_share_nodes_cover_only_their_own_nodes() {
    let reg = registry(true);
    let modes = PreviewModes::default();
    for seed in 1..600u64 {
        let what = format!("seed {seed}");
        let mut r = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut g = random_graph(&mut r);
        // a place on a line for each node; each frame has the nodes of a part of the line
        let count = 2 + r.below(3);
        let mut lists = vec![Vec::new(); count as usize];
        for id in g.nodes.keys() {
            let at = r.below(4 * count + 4);
            for (k, l) in lists.iter_mut().enumerate() {
                if (4 * k as u64..4 * k as u64 + 6).contains(&at) {
                    l.push(id.0);
                }
            }
        }
        // a frame around the first two of them
        if r.below(3) == 0 {
            let both: BTreeSet<u64> = lists[0].iter().chain(&lists[1]).copied().collect();
            lists.push(both.into_iter().collect());
        }
        // the frames in some order
        for i in (1..lists.len()).rev() {
            lists.swap(i, r.below(i as u64 + 1) as usize);
        }
        let filled = lists.iter().enumerate().filter(|(_, l)| !l.is_empty());
        let mut fr: Vec<FrameDoc> = filled.map(|(i, l)| frame(i as u64, l)).collect();
        let what = format!("{what}, {lists:?}");
        tidied(&mut g, &mut fr, &reg, &modes, &what);
        check(&g, &fr, &reg, &modes, &what);
    }
}

#[test]
fn a_large_graph_with_many_frames_is_tidy() {
    let reg = registry(true);
    let modes = PreviewModes::default();
    let mut r = Rng(77);
    let mut g = GraphDoc::new();
    for i in 0..300u64 {
        let mut d = NodeDoc::new(if i == 0 { "t.source" } else { "t.var" });
        d.pos = [r.below(9000) as f32, r.below(5000) as f32];
        let id = g.add_node(d);
        for slot in 0..if i == 0 { 0 } else { 1 + r.below(2) } {
            let from = i - 1 - r.below(i.min(25));
            let _ = g.connect(Edge {
                from: PortRef::new(NodeId(from), "height"),
                to: PortRef::new(id, "items"),
                slot: slot as u32,
            });
        }
    }
    let mut fr: Vec<FrameDoc> = (0..25u64)
        .map(|k| frame(k, &(k * 12..k * 12 + 9).collect::<Vec<u64>>()))
        .collect();
    tidied(&mut g, &mut fr, &reg, &modes, "large");
    check(&g, &fr, &reg, &modes, "large");
}

#[test]
fn a_node_in_the_rectangle_only_goes_outside_and_an_empty_frame_out_of_the_way() {
    let reg = registry(true);
    let modes = PreviewModes::default();
    let mut g = chain();
    g.nodes.get_mut(&NodeId(4)).expect("node").pos = [240.0, 10.0];
    let mut fr = vec![frame(1, &[0, 1, 2]), frame(2, &[]), frame(3, &[])];
    fr[2].rect = [5000.0, 5000.0, 5100.0, 5100.0];
    tidied(&mut g, &mut fr, &reg, &modes, "empty");
    check(&g, &fr, &reg, &modes, "empty");
    assert_eq!(
        fr[2].rect,
        [5000.0, 5000.0, 5100.0, 5100.0],
        "not in the way"
    );
    assert_eq!(fr[1].rect[2] - fr[1].rect[0], 100.0, "the same size");
}

#[test]
fn a_tidy_of_some_nodes_leaves_the_others_and_their_frames() {
    let reg = registry(true);
    let modes = PreviewModes::default();
    let g = chain();
    let fr = [frame(1, &[0, 1]), frame(2, &[2, 3])];
    let only = BTreeSet::from([NodeId(0), NodeId(1), NodeId(4)]);
    let new = tidy_framed(&Geometry::new(&g, &reg, &modes), Some(&only), &fr);
    assert!(new.moves.iter().all(|(id, _)| only.contains(id)));
    let f = new.frames.expect("frames");
    assert_ne!(f[0].rect, fr[0].rect);
    assert_eq!(f[1], fr[1]);
}

#[test]
fn nodes_and_frames_are_one_undo_step() {
    let d = tempfile::tempdir().expect("dir");
    let ctx = Context::default();
    let mut g = chain();
    g.nodes.get_mut(&NodeId(1)).expect("node").pos = [900.0, 400.0];
    let fr = vec![frame(1, &[0, 1]), frame(2, &[2, 3])];
    let mut p = Project::new("Frames");
    p.graph = g;
    p.settings.insert(
        frames::SETTING.into(),
        serde_json::to_value(&fr).expect("frames"),
    );
    // the cards have pictures, and another document was open before this one
    let modes = PreviewModes::default().with(&[NodeId(0), NodeId(1)], Some(PreviewMode::Grey));
    let Edit::SetSetting { key, value } = modes.store() else {
        panic!("a document setting");
    };
    p.settings.insert(key, value.expect("modes"));
    let mut c = core(d.path(), registry(true));
    common::frame(&ctx, &mut c, window());
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    for _ in 0..3 {
        common::frame(&ctx, &mut c, window());
    }
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+L"}
{"wait": {"frames": 2}}
{"assert": {"all": [{"state": "/history/undo_label", "eq": "Tidy layout"}, {"state": "/history/len", "eq": 1}]}}
"#,
    );
    let now = c.app().doc.project.clone();
    let reg = registry(true);
    check(
        &now.graph,
        &frames::load(&now),
        &reg,
        &PreviewModes::load(&now),
        "the app",
    );
    // the second one is no step, and one undo brings all back
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+L"}
{"wait": {"frames": 2}}
{"assert": {"state": "/history/len", "eq": 1}}
{"key": "Ctrl+Z"}
{"wait": {"frames": 2}}
{"assert": {"state": "/history/can_undo", "eq": false}}
"#,
    );
    assert_eq!(frames::load(&c.app().doc.project), fr);
    assert_eq!(
        c.app().doc.project.graph.nodes[&NodeId(1)].pos,
        [900.0, 400.0]
    );
}

/// Two opened documents have the same revision. The cards show the pictures of the second one
/// without an edit.
#[test]
fn an_opened_document_shows_its_card_pictures() {
    let d = tempfile::tempdir().expect("dir");
    let ctx = Context::default();
    let mut c = core(d.path(), registry(true));
    let mut cards = CardPreviews::default();
    let mut open = |c: &mut AppCore, modes: &PreviewModes| {
        let mut p = Project::new("Cards");
        p.graph = chain();
        let Edit::SetSetting { key, value } = modes.store() else {
            panic!("a document setting");
        };
        value.map(|v| p.settings.insert(key, v));
        c.app_mut()
            .replace_document(Document::from_project(p, None));
        cards.update(&ctx, c.app_mut(), true);
        cards.modes().get(NodeId(0))
    };
    assert_eq!(open(&mut c, &PreviewModes::default()), None);
    let grey = PreviewModes::default().with(&[NodeId(0)], Some(PreviewMode::Grey));
    assert_eq!(open(&mut c, &grey), Some(PreviewMode::Grey));
}
