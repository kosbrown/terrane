//! The node library model (Nodes tab): entries from the registry, ranked search, category
//! groups, favourites and recents, and the insert plan ("Enter to insert": the new node is wired
//! after the selected node when their kinds fit, as one undo step).
//!
//! Everything here is pure (no egui), so it is tested without a frame.

use std::collections::BTreeMap;

use terrane_app_core::edits::{Edit, Transaction};
use terrane_core::data::{Connect, PortKind};
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::tokens::Category;

/// One node type as the library shows it.
#[derive(Clone, Copy, Debug)]
pub struct LibraryEntry {
    pub spec: &'static NodeSpec,
}

impl LibraryEntry {
    pub fn type_id(&self) -> &'static str {
        self.spec.type_id
    }
    pub fn label(&self) -> &'static str {
        self.spec.label
    }
    /// The group the entry is listed under.
    pub fn group(&self) -> String {
        group_label(self.spec.category)
    }
}

/// Every installed node type in `type_id` order.
pub fn entries(registry: &Registry) -> Vec<LibraryEntry> {
    registry
        .iter()
        .map(|n| LibraryEntry { spec: n.spec() })
        .collect()
}

/// The UI-kit category of a pack's category string (`None` for others, such as the trial
/// pack's `trial`).
pub fn category(cat: &str) -> Option<Category> {
    // case-insensitive: packs write "Weather", "Compose", ...
    Some(match cat.trim().to_ascii_lowercase().as_str() {
        "landform" => Category::Landform,
        "erosion" => Category::Erosion,
        "water" => Category::Water,
        "snow" | "sand" | "aeolian" | "ice" | "weather" | "snow_sand" => Category::SnowSand,
        "rock" => Category::Rock,
        "route" | "path" => Category::RoutePath,
        "color" | "colour" => Category::Color,
        "life" => Category::Life,
        "mask" => Category::Mask,
        "output" => Category::Output,
        _ => return None,
    })
}

/// The heading of a category: the UI-kit label for known categories, else the category string
/// in sentence case (`"trial"` gives `"Trial"`).
pub fn group_label(cat: &str) -> String {
    match category(cat) {
        Some(c) => c.label().to_string(),
        None => sentence_case(cat),
    }
}

/// `"rock_layers"` gives `"Rock layers"`.
pub fn sentence_case(s: &str) -> String {
    let s = s.replace(['_', '-', '.'], " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Order of groups: the UI-kit categories first (in their order), then the rest by name.
fn group_rank(cat: &str) -> (usize, String) {
    match category(cat) {
        Some(c) => (
            Category::ALL
                .iter()
                .position(|x| *x == c)
                .unwrap_or(Category::ALL.len()),
            String::new(),
        ),
        None => (Category::ALL.len(), group_label(cat)),
    }
}

/// The entries grouped for the list: `(heading, entries sorted by label)` in group order.
pub fn groups(entries: &[LibraryEntry]) -> Vec<(String, Vec<LibraryEntry>)> {
    let mut by: BTreeMap<(usize, String), (String, Vec<LibraryEntry>)> = BTreeMap::new();
    for e in entries {
        let key = group_rank(e.spec.category);
        by.entry(key)
            .or_insert_with(|| (e.group(), Vec::new()))
            .1
            .push(*e);
    }
    by.into_values()
        .map(|(h, mut v)| {
            v.sort_by(|a, b| a.label().cmp(b.label()).then(a.type_id().cmp(b.type_id())));
            (h, v)
        })
        .collect()
}

/// How well `query` matches an entry; `None` = no match. Higher is better.
///
/// Label equal 1000, label prefix 800, word prefix 600, label substring 400, type id substring
/// 300, category 200, help text 100, letters in order (fuzzy) 50. Ties are broken by shorter
/// labels.
pub fn score(e: &LibraryEntry, query: &str) -> Option<u32> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Some(0);
    }
    let label = e.label().to_lowercase();
    let base = if label == q {
        1000
    } else if label.starts_with(&q) {
        800
    } else if label.split_whitespace().any(|w| w.starts_with(&q)) {
        600
    } else if label.contains(&q) {
        400
    } else if e.type_id().to_lowercase().contains(&q) {
        300
    } else if e.group().to_lowercase().contains(&q) {
        200
    } else if e.spec.help.to_lowercase().contains(&q) {
        100
    } else if subsequence(&q, &label) {
        50
    } else {
        return None;
    };
    let short = 64u32.saturating_sub(label.chars().count().min(64) as u32);
    Some(base + short)
}

/// True if the letters of `needle` appear in `hay` in order (spaces ignored).
pub fn subsequence(needle: &str, hay: &str) -> bool {
    let mut h = hay.chars();
    needle
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|c| h.any(|x| x == c))
}

/// The entries matching `query`, best first (stable by label then type id).
pub fn search(entries: &[LibraryEntry], query: &str) -> Vec<LibraryEntry> {
    let mut v: Vec<(u32, LibraryEntry)> = entries
        .iter()
        .filter_map(|e| score(e, query).map(|s| (s, *e)))
        .collect();
    v.sort_by(|(sa, a), (sb, b)| {
        sb.cmp(sa)
            .then(a.label().cmp(b.label()))
            .then(a.type_id().cmp(b.type_id()))
    });
    v.into_iter().map(|(_, e)| e).collect()
}

/// The entries of `ids` that are installed, in the order of `ids` (favourites, recents).
pub fn pick(entries: &[LibraryEntry], ids: &[String]) -> Vec<LibraryEntry> {
    ids.iter()
        .filter_map(|id| entries.iter().find(|e| e.type_id() == id).copied())
        .collect()
}

/// Add or remove `type_id` from the favourites; returns true if it is a favourite afterwards.
pub fn toggle_favourite(favourites: &mut Vec<String>, type_id: &str) -> bool {
    if let Some(i) = favourites.iter().position(|f| f == type_id) {
        favourites.remove(i);
        false
    } else {
        favourites.push(type_id.to_string());
        true
    }
}

/// The ports of a spec that the library's auto-wiring uses: the primary output of `from` (else
/// its first output) to the primary input of `to` (else its first input that fits).
pub fn auto_link(from: &NodeSpec, to: &NodeSpec) -> Option<(&'static str, &'static str)> {
    let out = from
        .primary
        .and_then(|(_, o)| from.output(o))
        .or_else(|| from.outputs.first())?;
    let fits = |k: PortKind| out.kind.connect_to(k) != Connect::NeedsConvert;
    if let Some((i, _)) = to.primary
        && let Some(inp) = to.input(i)
        && fits(inp.kind)
    {
        return Some((out.id, inp.id));
    }
    to.inputs
        .iter()
        .find(|i| fits(i.kind))
        .map(|i| (out.id, i.id))
}

/// The result of planning an insert.
#[derive(Debug)]
pub struct InsertPlan {
    /// One undo step: add the node (and the wire from `after`).
    pub tx: Transaction,
    /// The id the new node gets.
    pub id: NodeId,
    /// The wire made from the previous node, if any.
    pub wired: Option<Edge>,
}

/// Distance between an inserted node and the node it follows, in canvas units.
pub const INSERT_STEP: [f32; 2] = [240.0, 0.0];

/// Plan inserting a node of `spec` after `after` (the selected node): the new node is placed
/// right of it (or at `pos`) and its fitting input is wired from `after`'s output.
pub fn plan_insert(
    graph: &GraphDoc,
    registry: &Registry,
    spec: &'static NodeSpec,
    after: Option<NodeId>,
    pos: Option<[f32; 2]>,
) -> InsertPlan {
    let id = NodeId(graph.next_id);
    let prev = after.and_then(|a| graph.nodes.get(&a).map(|n| (a, n)));
    let mut p = pos.unwrap_or_else(|| match prev {
        Some((_, n)) => [n.pos[0] + INSERT_STEP[0], n.pos[1] + INSERT_STEP[1]],
        None => graph
            .nodes
            .values()
            .map(|n| n.pos)
            .fold(None, |acc: Option<[f32; 2]>, q| match acc {
                None => Some([q[0], q[1] + 160.0]),
                Some(a) => Some([a[0].min(q[0]), a[1].max(q[1] + 160.0)]),
            })
            .unwrap_or([0.0, 0.0]),
    });
    while graph.nodes.values().any(|n| n.pos == p) {
        p = [p[0] + 24.0, p[1] + 24.0];
    }
    let mut node = NodeDoc::new(spec.type_id);
    node.pos = p;
    let mut tx = Transaction::new(format!("Add {}", spec.label)).with(Edit::AddNode { id, node });
    let mut wired = None;
    if let Some((a, n)) = prev
        && let Some(from) = registry.spec(&n.type_id)
        && let Some((o, i)) = auto_link(from, spec)
    {
        let e = Edge {
            from: PortRef::new(a, o),
            to: PortRef::new(id, i),
            slot: 0,
        };
        tx.push(Edit::Connect(e.clone()));
        wired = Some(e);
    }
    InsertPlan { tx, id, wired }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg() -> Registry {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        r
    }

    #[test]
    fn pack_categories_match_without_regard_to_case() {
        // the weather pack writes "Weather": it belongs under "Wind and snow", not a grey group
        assert_eq!(category("Weather"), Some(Category::SnowSand));
        assert_eq!(group_label("Weather"), "Wind and snow");
        assert_eq!(group_rank("Weather"), group_rank("aeolian"));
        assert_eq!(category("LANDFORM"), Some(Category::Landform));
        assert_eq!(group_label("Compose"), "Compose");
    }

    #[test]
    fn search_ranks_label_matches_first() {
        let r = reg();
        let e = entries(&r);
        assert_eq!(e.len(), r.len());
        let hits = search(&e, "blur");
        assert_eq!(hits[0].type_id(), "trial.blur");
        let hits = search(&e, "trial noise");
        assert_eq!(hits[0].type_id(), "trial.noise");
        // an exact label wins over a prefix
        let hits = search(&e, "Trial Place");
        assert_eq!(hits[0].type_id(), "trial.place");
        assert!(search(&e, "zzzz-nothing").is_empty());
        // empty query lists everything
        assert_eq!(search(&e, "  ").len(), e.len());
        // type id and fuzzy
        assert!(
            search(&e, "trial.thermal")
                .iter()
                .any(|x| x.type_id() == "trial.thermal")
        );
        assert!(subsequence("tnz", "trial noise z"));
        assert!(!subsequence("zt", "trial"));
    }

    #[test]
    fn scores_follow_the_documented_order() {
        let r = reg();
        let e = entries(&r);
        let blur = e
            .iter()
            .find(|x| x.type_id() == "trial.blur")
            .copied()
            .unwrap();
        let s = |q: &str| score(&blur, q).unwrap() / 50 * 50;
        assert!(score(&blur, "trial blur").unwrap() > score(&blur, "trial b").unwrap());
        assert!(s("trial b") > s("blu"));
        assert!(score(&blur, "blu").unwrap() > score(&blur, "rial bl").unwrap());
        assert!(score(&blur, "box mean").is_some(), "help text matches");
        assert_eq!(score(&blur, ""), Some(0));
    }

    #[test]
    fn groups_put_known_categories_first() {
        let r = reg();
        let g = groups(&entries(&r));
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].0, "Trial");
        let labels: Vec<&str> = g[0].1.iter().map(|e| e.label()).collect();
        let mut sorted = labels.clone();
        sorted.sort();
        assert_eq!(labels, sorted);
        assert_eq!(group_label("erosion"), "Erosion");
        assert_eq!(group_label("snow"), "Wind and snow");
        assert_eq!(group_label("rock_layers"), "Rock layers");
        assert_eq!(sentence_case(""), "");
        assert!(group_rank("landform") < group_rank("output"));
        assert!(group_rank("output") < group_rank("aaa-unknown"));
        assert_eq!(category("path"), Some(Category::RoutePath));
        assert_eq!(category("trial"), None);
    }

    #[test]
    fn favourites_and_recents_keep_their_order() {
        let r = reg();
        let e = entries(&r);
        let mut fav = Vec::new();
        assert!(toggle_favourite(&mut fav, "trial.blur"));
        assert!(toggle_favourite(&mut fav, "trial.noise"));
        assert!(toggle_favourite(&mut fav, "not.installed"));
        let p = pick(&e, &fav);
        assert_eq!(
            p.iter().map(|x| x.type_id()).collect::<Vec<_>>(),
            ["trial.blur", "trial.noise"]
        );
        assert!(!toggle_favourite(&mut fav, "trial.blur"));
        assert_eq!(fav, ["trial.noise", "not.installed"]);
    }

    #[test]
    fn insert_wires_after_the_selected_node() {
        let r = reg();
        let mut g = GraphDoc::default();
        let noise_spec = r.spec("trial.noise").unwrap();
        let first = plan_insert(&g, &r, noise_spec, None, None);
        assert!(first.wired.is_none());
        assert_eq!(first.id, NodeId(g.next_id));
        let mut n = NodeDoc::new("trial.noise");
        n.pos = [10.0, 20.0];
        let a = g.add_node(n);
        let blur = r.spec("trial.blur").unwrap();
        let p = plan_insert(&g, &r, blur, Some(a), None);
        let e = p.wired.clone().expect("wired");
        assert_eq!(e.from, PortRef::new(a, "height"));
        assert_eq!(e.to, PortRef::new(p.id, "height"));
        assert_eq!(p.tx.edits.len(), 2);
        assert_eq!(p.tx.label, "Add Trial Blur");
        match &p.tx.edits[0] {
            Edit::AddNode { node, .. } => assert_eq!(node.pos, [250.0, 20.0]),
            other => panic!("{other:?}"),
        }
        // a node without a fitting input is added without a wire
        let masks = r.spec("trial.masks").unwrap();
        assert!(plan_insert(&g, &r, masks, Some(a), None).wired.is_none());
        // an explicit position is kept, a taken one is shifted
        let p = plan_insert(&g, &r, blur, None, Some([10.0, 20.0]));
        match &p.tx.edits[0] {
            Edit::AddNode { node, .. } => assert_eq!(node.pos, [34.0, 44.0]),
            other => panic!("{other:?}"),
        }
        // with no selection the node goes below the others
        let p = plan_insert(&g, &r, blur, None, None);
        match &p.tx.edits[0] {
            Edit::AddNode { node, .. } => assert_eq!(node.pos, [10.0, 180.0]),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn auto_link_uses_primary_ports_and_kinds() {
        let r = reg();
        let noise = r.spec("trial.noise").unwrap();
        let stack = r.spec("trial.stack").unwrap();
        let points = r.spec("trial.points").unwrap();
        let masks = r.spec("trial.masks").unwrap();
        assert_eq!(auto_link(noise, stack), Some(("height", "base")));
        assert_eq!(auto_link(noise, points), Some(("height", "height")));
        assert_eq!(auto_link(noise, masks), None);
        assert_eq!(auto_link(masks, noise), None, "no inputs");
        let e = LibraryEntry { spec: noise };
        assert_eq!(e.group(), "Trial");
    }
}
