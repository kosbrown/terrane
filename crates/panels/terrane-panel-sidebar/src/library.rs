//! The node library model (Nodes tab): entries from the registry, favourites and recents, the
//! insert plan ("Enter to insert": the new node is wired after the selected node when their
//! kinds fit, or before it with the filter Before, as one undo step), and the node presets
//! (short chains of nodes with set parameters, such as the rock presets of plan 3.7, which the
//! host installs as [`NodePresets`]). The search, the filters and the headings are in
//! `terrane_app_core::guide::find`.
//!
//! Everything here is pure (no egui), so it is tested without a frame.

use std::sync::Arc;

use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::guide::catalog::Catalog;
use terrane_app_core::guide::chains::Chains;
use terrane_app_core::guide::find::{self, Fit, Scene, Words};
use terrane_app_core::state::prefs::MissingNodes;
use terrane_app_core::wiring::{self, AddRules, Completion, Wiring};
use terrane_core::graph::{Edge, GraphDoc, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef};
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
    /// The function group the entry is listed under.
    pub fn group(&self) -> &'static str {
        Catalog::builtin().group_label(self.spec.type_id)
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

/// The name of a category: the UI-kit label for known categories, else the category string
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

/// The result of planning an insert.
#[derive(Debug)]
pub struct InsertPlan {
    /// One undo step: add the node (and its wires).
    pub tx: Transaction,
    /// The id the new node gets.
    pub id: NodeId,
    /// The wire made from the previous node, if any.
    pub wired: Option<Edge>,
    /// What to tell the user about the inputs ([`wiring::message`]).
    pub message: Option<String>,
    /// The missing nodes that come with it (Add missing nodes: Always).
    pub added: Vec<NodeId>,
}

/// Distance between an inserted node and the node it follows, in canvas units.
pub const INSERT_STEP: [f32; 2] = [240.0, 0.0];
/// Distance below the lowest node for a node inserted with nothing selected: a card with its
/// preview, two port rows and the folded row is about 200 pt tall.
pub const BELOW_STEP: f32 = 208.0;

/// Where an inserted node goes: `pos`, else right of `after`, else below every node; moved
/// on while another node sits exactly there.
fn insert_pos(graph: &GraphDoc, after: Option<NodeId>, pos: Option<[f32; 2]>) -> [f32; 2] {
    let prev = after.and_then(|a| graph.nodes.get(&a));
    let mut p = pos.unwrap_or_else(|| match prev {
        Some(n) => [n.pos[0] + INSERT_STEP[0], n.pos[1] + INSERT_STEP[1]],
        None => graph
            .nodes
            .values()
            .map(|n| n.pos)
            .fold(None, |acc: Option<[f32; 2]>, q| match acc {
                None => Some([q[0], q[1] + BELOW_STEP]),
                Some(a) => Some([a[0].min(q[0]), a[1].max(q[1] + BELOW_STEP)]),
            })
            .unwrap_or([0.0, 0.0]),
    });
    while graph.nodes.values().any(|n| n.pos == p) {
        p = [p[0] + 24.0, p[1] + 24.0];
    }
    p
}

/// Plan inserting a node of `spec` after `after` (the selected node): the new node is placed
/// right of it (or at `pos`) and its fitting input is wired from `after`'s output. With `rules`,
/// its other inputs with one clear source are wired too, and with "Always" it gets the nodes that
/// it needs (the rules of [`wiring`]). A lesson gives no rules: it shows how to connect a node.
pub fn plan_insert(
    graph: &GraphDoc,
    registry: &Registry,
    spec: &'static NodeSpec,
    after: Option<NodeId>,
    pos: Option<[f32; 2]>,
    rules: Option<&AddRules>,
) -> InsertPlan {
    let link = after
        .and_then(|a| registry.spec(&graph.nodes.get(&a)?.type_id))
        .and_then(|from| wiring::first_link(Chains::builtin(), from, spec));
    plan_after(graph, registry, spec, after, link, pos, rules)
}

/// [`plan_insert`] with the ports of the first wire given: (output of `after`, input of the new
/// node). The filter After uses the ports of its list ([`Fit`]).
pub fn plan_after(
    graph: &GraphDoc,
    registry: &Registry,
    spec: &'static NodeSpec,
    after: Option<NodeId>,
    link: Option<(&'static str, &'static str)>,
    pos: Option<[f32; 2]>,
    rules: Option<&AddRules>,
) -> InsertPlan {
    let id = NodeId(graph.next_id);
    let prev = after.filter(|a| graph.nodes.contains_key(a));
    let p = insert_pos(graph, after, pos);
    let mut node = NodeDoc::new(spec.type_id);
    node.pos = p;
    let mut wired = None;
    if let Some((a, (o, i))) = prev.zip(link) {
        let e = Edge {
            from: PortRef::new(a, o),
            to: PortRef::new(id, i),
            slot: 0,
        };
        wiring::start_values(&mut node, &e);
        wired = Some(e);
    }
    let mut tx = Transaction::new(format!("Add {}", spec.label)).with(Edit::AddNode {
        id,
        node: node.clone(),
    });
    if let Some(e) = &wired {
        tx.push(Edit::Connect(e.clone()));
    }
    let mut more = Completion::default();
    if let Some(rules) = rules
        && let Some(start) = rules.start(graph, prev.map(|a| vec![a]))
    {
        let patch = wiring::add_patch(id, node, wired.as_ref());
        more = wiring::complete(graph, registry, &patch, id, &start, rules);
        complete_tx(&mut tx, &more);
    }
    InsertPlan {
        tx,
        id,
        wired,
        added: more.added(),
        message: more.message,
    }
}

/// Put `more` into the undo step `tx` that adds a node.
fn complete_tx(tx: &mut Transaction, more: &Completion) {
    if !more.nodes.is_empty() {
        tx.label = format!("{} and missing nodes", tx.label);
    }
    let ops: Vec<GraphOp> = more.ops().collect();
    if !ops.is_empty() {
        tx.push(Edit::Graph(GraphPatch { ops }));
    }
}

/// Plan inserting a node of `spec` before the selected node `next`, with the ports of `fit`: the
/// new node is placed left of it (or at `pos`), below a card that is there. When the input has
/// a wire, the new node goes into this wire. `rules` are for the other inputs of the new node, as
/// in [`plan_insert`]. `None` when the wire of `fit` is gone.
pub fn plan_before(
    graph: &GraphDoc,
    registry: &Registry,
    spec: &'static NodeSpec,
    next: NodeId,
    fit: &Fit,
    pos: Option<[f32; 2]>,
    rules: Option<&AddRules>,
) -> Option<InsertPlan> {
    let id = NodeId(graph.next_id);
    let at = graph.nodes.get(&next)?.pos;
    let mut p = pos.unwrap_or([at[0] - INSERT_STEP[0], at[1]]);
    let covered = |p: [f32; 2]| {
        graph.nodes.values().any(|n| {
            (n.pos[0] - p[0]).abs() < INSERT_STEP[0] && (n.pos[1] - p[1]).abs() < BELOW_STEP
        })
    };
    while pos.is_none() && covered(p) {
        p[1] += BELOW_STEP;
    }
    let mut node = NodeDoc::new(spec.type_id);
    node.pos = p;
    let mut ops = vec![GraphOp::AddNode { id, node }];
    let to = PortRef::new(next, fit.to);
    let mut start = wiring::feeders(graph, next);
    let slot = match &fit.wire {
        Some(old) => {
            let scene = Scene::new(registry, graph, Some(next));
            let input = find::wire_input(&scene, spec, old)?;
            if !graph.edges.contains(old) {
                return None;
            }
            ops.push(GraphOp::Disconnect(old.clone()));
            ops.push(GraphOp::Connect(Edge {
                from: old.from.clone(),
                to: PortRef::new(id, input),
                slot: 0,
            }));
            start = vec![old.from.node];
            old.slot
        }
        // the next free place of an input that takes many wires
        None => {
            let wires = graph.edges.iter().filter(|e| e.to == to);
            wires.map(|e| e.slot + 1).max().unwrap_or(0)
        }
    };
    let wire = Edge {
        from: PortRef::new(id, fit.from),
        to,
        slot,
    };
    ops.push(GraphOp::Connect(wire.clone()));
    let patch = GraphPatch { ops };
    // with the wire to `next` in the patch, a source after the new node makes a loop and is not
    // taken
    let more = rules
        .map(|r| wiring::complete(graph, registry, &patch, id, &start, r))
        .unwrap_or_default();
    let mut tx = Transaction::new(format!("Add {}", spec.label)).with(Edit::Graph(patch));
    complete_tx(&mut tx, &more);
    Some(InsertPlan {
        tx,
        id,
        wired: Some(wire),
        added: more.added(),
        message: more.message,
    })
}

/// Builds a preset's chain for a document: nodes with ids from `doc.next_id`, stages wired in
/// order, node positions relative to the first node at (0, 0).
pub type PresetBuild = Arc<dyn Fn(&GraphDoc) -> Result<GraphPatch, String> + Send + Sync>;

/// A node preset: a short chain of nodes with set parameter values, inserted as one undo step.
#[derive(Clone)]
pub struct NodePreset {
    pub id: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    /// Category string as in `NodeSpec` (the colour of the square).
    pub category: &'static str,
    /// Type ids of the nodes the preset adds, in order (the help card lists them).
    pub nodes: Vec<&'static str>,
    pub build: PresetBuild,
}

impl std::fmt::Debug for NodePreset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodePreset")
            .field("id", &self.id)
            .field("label", &self.label)
            .finish()
    }
}

/// The presets the Nodes tab lists (the host puts them into the extensions).
#[derive(Clone, Debug, Default)]
pub struct NodePresets(pub Vec<NodePreset>);

/// Heading of the presets group.
pub const PRESETS_GROUP: &str = "Presets";

/// How well `query` matches a preset, with the score of all node lists ([`find::score`]). Its
/// groups are its category and "Presets"; a query with the word "preset" lists every preset.
pub fn preset_score(p: &NodePreset, query: &str) -> Option<u32> {
    let category = group_label(p.category);
    let words = Words {
        label: p.label,
        id: "",
        groups: &[&category, PRESETS_GROUP],
        help: p.help,
    };
    find::score(&words, query).or_else(|| {
        let named = query.to_lowercase().contains("preset");
        named.then_some(200)
    })
}

/// The presets matching `query`, best first (indices into `presets`).
pub fn search_presets(presets: &[NodePreset], query: &str) -> Vec<usize> {
    let mut v: Vec<(u32, usize)> = presets
        .iter()
        .enumerate()
        .filter_map(|(i, p)| preset_score(p, query).map(|s| (s, i)))
        .collect();
    v.sort_by(|(sa, a), (sb, b)| {
        sb.cmp(sa)
            .then(presets[*a].label.cmp(presets[*b].label))
            .then(a.cmp(b))
    });
    v.into_iter().map(|(_, i)| i).collect()
}

/// Plan inserting `preset` after `after` (the selected node), like [`plan_insert`]: its chain is
/// placed right of the selection (or at `pos`), the first node's fitting input is wired from
/// `after`, and the plan's id is the last node of the chain.
///
/// Only the first node of a chain can miss an input. With `rules` it gets the nodes that it needs
/// ("Always"), else the plan's id is that node, so that the line under its card says what is
/// missing.
pub fn plan_preset(
    graph: &GraphDoc,
    registry: &Registry,
    preset: &NodePreset,
    after: Option<NodeId>,
    pos: Option<[f32; 2]>,
    rules: Option<&AddRules>,
) -> Result<InsertPlan, String> {
    let mut patch = (preset.build)(graph)?;
    let origin = insert_pos(graph, after, pos);
    let mut added: Vec<(NodeId, String)> = Vec::new();
    for op in &mut patch.ops {
        if let GraphOp::AddNode { id, node } = op {
            if graph.nodes.contains_key(id) || added.iter().any(|(a, _)| a == id) {
                return Err(format!("The preset {} uses a node id twice.", preset.label));
            }
            if registry.spec(&node.type_id).is_none() {
                return Err(format!(
                    "The preset {} needs the node type `{}`, which is not installed.",
                    preset.label, node.type_id
                ));
            }
            node.pos = [origin[0] + node.pos[0], origin[1] + node.pos[1]];
            added.push((*id, node.type_id.clone()));
        }
    }
    let (Some((first, first_type)), Some(&(last, _))) = (added.first().cloned(), added.last())
    else {
        return Err(format!("The preset {} adds no node.", preset.label));
    };
    let mut all = patch.clone();
    let mut tx = Transaction::new(format!("Add {}", preset.label)).with(Edit::Graph(patch));
    let mut wired = None;
    if let Some(a) = after
        && let Some(n) = graph.nodes.get(&a)
        && let (Some(from), Some(to)) = (registry.spec(&n.type_id), registry.spec(&first_type))
        && let Some((o, i)) = wiring::first_link(Chains::builtin(), from, to)
    {
        let e = Edge {
            from: PortRef::new(a, o),
            to: PortRef::new(first, i),
            slot: 0,
        };
        tx.push(Edit::Connect(e.clone()));
        all.ops.push(GraphOp::Connect(e.clone()));
        wired = Some(e);
    }
    let mut more = Completion::default();
    let mut id = last;
    if let Some(rules) = rules.filter(|r| r.mode != MissingNodes::Never) {
        let mut whole = graph.clone();
        all.apply(&mut whole).map_err(|e| e.to_string())?;
        if !Wiring::new(&whole, registry).needs(first).is_empty() {
            let start = rules.start(graph, after.map(|a| vec![a]));
            match start.filter(|_| rules.mode == MissingNodes::Always) {
                Some(start) => {
                    more = wiring::complete(graph, registry, &all, first, &start, rules);
                    complete_tx(&mut tx, &more);
                }
                None => id = first,
            }
        }
    }
    Ok(InsertPlan {
        tx,
        id,
        wired,
        added: more.added(),
        message: more.message,
    })
}

#[cfg(test)]
mod tests {
    use terrane_app_core::guide::find::Finder;
    use terrane_core::project::format::Project;

    use super::*;

    /// The rules with the message about each open input.
    fn ask() -> AddRules {
        AddRules::wires_only(Project::new("Test").world.rect)
    }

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
        assert_eq!(category("Weather"), category("aeolian"));
        assert_eq!(category("LANDFORM"), Some(Category::Landform));
        assert_eq!(group_label("Compose"), "Compose");
    }

    /// A preset of two trial nodes (noise, then blur), built like the rock presets.
    fn trial_preset() -> NodePreset {
        NodePreset {
            id: "smooth_twice",
            label: "Smooth twice",
            help: "Two blurs in a row.",
            category: "trial",
            nodes: vec!["trial.blur", "trial.blur"],
            build: Arc::new(|g: &GraphDoc| {
                let a = NodeId(g.next_id);
                let b = NodeId(g.next_id + 1);
                let mut na = NodeDoc::new("trial.blur");
                na.label = Some("Base".into());
                let mut nb = NodeDoc::new("trial.blur");
                nb.pos = [240.0, 0.0];
                Ok(GraphPatch {
                    ops: vec![
                        GraphOp::AddNode { id: a, node: na },
                        GraphOp::AddNode { id: b, node: nb },
                        GraphOp::Connect(Edge {
                            from: PortRef::new(a, "height"),
                            to: PortRef::new(b, "height"),
                            slot: 0,
                        }),
                    ],
                })
            }),
        }
    }

    #[test]
    fn presets_are_searched_and_planned() {
        let r = reg();
        let p = trial_preset();
        let presets = vec![p.clone()];
        assert_eq!(search_presets(&presets, "smooth"), vec![0]);
        assert_eq!(search_presets(&presets, "presets"), vec![0]);
        assert_eq!(search_presets(&presets, "in a row"), vec![0], "help text");
        assert!(search_presets(&presets, "zzzz").is_empty());
        assert!(preset_score(&p, "Smooth twice") > preset_score(&p, "smo"));
        // into an empty graph: both nodes at the origin row, wired, nothing before them
        let mut doc = terrane_app_core::state::document::Document::default();
        let plan = plan_preset(&doc.project.graph, &r, &p, None, None, None).unwrap();
        assert!(plan.wired.is_none());
        assert_eq!(plan.id, NodeId(doc.project.graph.next_id + 1));
        plan.tx.apply(&mut doc).unwrap();
        let g = &doc.project.graph;
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.edges.len(), 1);
        let first = g.nodes.values().next().unwrap();
        assert_eq!(first.label.as_deref(), Some("Base"));
        // after the selected last blur: right of it, its height wired into the chain
        let sel = g.nodes.keys().last().copied();
        let before = g.nodes[&sel.unwrap()].pos;
        let plan = plan_preset(g, &r, &p, sel, None, None).unwrap();
        let wire = plan.wired.clone().expect("wired");
        assert_eq!(wire.from.node, sel.unwrap());
        plan.tx.apply(&mut doc).unwrap();
        let g = &doc.project.graph;
        assert_eq!(g.nodes.len(), 4);
        assert_eq!(g.edges.len(), 3);
        assert_eq!(g.nodes[&wire.to.node].pos[0], before[0] + INSERT_STEP[0]);
        // a preset that needs an uninstalled node type is refused
        let bad = NodePreset {
            build: Arc::new(|g: &GraphDoc| {
                Ok(GraphPatch {
                    ops: vec![GraphOp::AddNode {
                        id: NodeId(g.next_id),
                        node: NodeDoc::new("no.such"),
                    }],
                })
            }),
            ..p.clone()
        };
        assert!(plan_preset(&doc.project.graph, &r, &bad, None, None, None).is_err());
        let empty = NodePreset {
            build: Arc::new(|_: &GraphDoc| Ok(GraphPatch { ops: vec![] })),
            ..p
        };
        assert!(plan_preset(&doc.project.graph, &r, &empty, None, None, None).is_err());
    }

    #[test]
    fn an_added_output_writes_its_wired_input() {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut doc = terrane_app_core::state::document::Document::default();
        let g = &mut doc.project.graph;
        let palette = g.add_node(NodeDoc::new("color.palette_map"));
        let spec = r.spec("basic.output").unwrap();
        let plan = plan_insert(g, &r, spec, Some(palette), None, Some(&ask()));
        plan.tx.apply(&mut doc).unwrap();
        let output = &doc.project.graph.nodes[&plan.id];
        assert!(terrane_app_core::import::writes(output, "color"));
        assert_eq!(doc.project.graph.incoming(plan.id)[0].to.port, "color");
    }

    #[test]
    fn search_ranks_label_matches_first() {
        let r = reg();
        let e = entries(&r);
        assert_eq!(e.len(), r.len());
        let g = GraphDoc::default();
        let search = |query: &str| {
            let finder = Finder::of_field(Scene::new(&r, &g, None), query);
            finder.search(e.iter().map(|e| e.spec))
        };
        assert_eq!(search("blur")[0].type_id, "trial.blur");
        assert_eq!(search("trial noise")[0].type_id, "trial.noise");
        // an exact label wins over a prefix
        assert_eq!(search("Trial Place")[0].type_id, "trial.place");
        assert!(search("zzzz-nothing").is_empty());
        // empty query lists everything
        assert_eq!(search("  ").len(), e.len());
        // type id and fuzzy
        assert!(
            search("trial.thermal")
                .iter()
                .any(|x| x.type_id == "trial.thermal")
        );
        assert!(find::subsequence("tnz", "trial noise z"));
        assert!(!find::subsequence("zt", "trial"));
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
        let score = |e: &LibraryEntry, q: &str| find::score_node(Catalog::builtin(), e.spec, q);
        let s = |q: &str| score(&blur, q).unwrap() / 50 * 50;
        assert!(score(&blur, "trial blur").unwrap() > score(&blur, "trial b").unwrap());
        assert!(s("trial b") > s("blu"));
        assert!(score(&blur, "blu").unwrap() > score(&blur, "rial bl").unwrap());
        assert!(score(&blur, "box mean").is_some(), "help text matches");
        assert_eq!(score(&blur, ""), Some(0));
    }

    #[test]
    fn categories_have_a_name_and_nodes_a_function_group() {
        assert_eq!(group_label("erosion"), "Erosion");
        assert_eq!(group_label("snow"), "Wind and snow");
        assert_eq!(group_label("rock_layers"), "Rock layers");
        assert_eq!(sentence_case(""), "");
        assert_eq!(category("path"), Some(Category::RoutePath));
        assert_eq!(category("trial"), None);
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let group = |id: &str| {
            let spec = r.spec(id).unwrap();
            LibraryEntry { spec }.group()
        };
        assert_eq!(group("landform.landform"), "Make ground");
        assert_eq!(group("erosion.hydraulic_erosion"), "Erosion and rock");
    }

    /// Noise, Landform and Hydraulic Erosion in a chain (nodes 0 to 2).
    fn chain() -> (Registry, terrane_app_core::state::document::Document) {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut doc = terrane_app_core::state::document::Document::default();
        let mut last = None;
        for id in [
            "basic.noise",
            "landform.landform",
            "erosion.hydraulic_erosion",
        ] {
            let g = &doc.project.graph;
            let plan = plan_insert(g, &r, r.spec(id).unwrap(), last, None, Some(&ask()));
            last = Some(plan.id);
            plan.tx.apply(&mut doc).unwrap();
        }
        assert_eq!(doc.project.graph.edges.len(), 2);
        (r, doc)
    }

    #[test]
    fn a_node_before_the_selected_one_goes_into_its_main_wire() {
        let (r, mut doc) = chain();
        let hydraulic = NodeId(2);
        let g = &doc.project.graph;
        let fits = find::before(&Scene::new(&r, g, Some(hydraulic)));
        let fit = fits.iter().find(|f| f.type_id == "basic.blur").unwrap();
        assert!(fit.wire.is_some());
        let blur = r.spec("basic.blur").unwrap();
        let plan = plan_before(g, &r, blur, hydraulic, fit, None, Some(&ask())).unwrap();
        let new = plan.id;
        let undo = plan.tx.apply(&mut doc).unwrap();
        assert_eq!(undo.len(), 1, "one step");
        let g = &doc.project.graph;
        // Landform, Blur, Hydraulic Erosion: one wire more
        assert_eq!(g.edges.len(), 3);
        assert_eq!(g.incoming(new)[0].from.node, NodeId(1));
        let height = g.incoming(hydraulic);
        assert_eq!(height.len(), 1);
        assert_eq!(height[0].from, PortRef::new(new, "height"));
        // the cards stand 240 apart, so the new one is below Landform
        let (up, at) = (g.nodes[&NodeId(1)].pos, g.nodes[&new].pos);
        assert_eq!(at, [up[0], up[1] + BELOW_STEP]);
        // one undo step brings the old wire back
        undo[0].apply(&mut doc).unwrap();
        assert_eq!(doc.project.graph.edges.len(), 2);
        assert_eq!(
            doc.project.graph.incoming(hydraulic)[0].from.node,
            NodeId(1)
        );
    }

    #[test]
    fn each_node_of_after_and_before_gets_a_wire_and_no_loop() {
        let (r, doc) = chain();
        let g = &doc.project.graph;
        for sel in [NodeId(0), NodeId(1), NodeId(2)] {
            let scene = Scene::new(&r, g, Some(sel));
            let after = find::after(&scene);
            let before = find::before(&scene);
            assert!(!after.is_empty());
            for fit in after {
                let spec = r.spec(fit.type_id).unwrap();
                let link = Some((fit.from, fit.to));
                let plan = plan_after(g, &r, spec, Some(sel), link, None, Some(&ask()));
                assert!(plan.wired.is_some(), "{fit:?}");
                let mut doc = doc.clone();
                plan.tx
                    .apply(&mut doc)
                    .unwrap_or_else(|e| panic!("{fit:?}: {e}"));
            }
            for fit in before {
                let spec = r.spec(fit.type_id).unwrap();
                let plan =
                    plan_before(g, &r, spec, sel, &fit, None, Some(&ask())).expect("a place");
                let mut doc = doc.clone();
                plan.tx
                    .apply(&mut doc)
                    .unwrap_or_else(|e| panic!("{fit:?}: {e}"));
                let wire = plan.wired.unwrap();
                assert!(doc.project.graph.edges.contains(&wire), "{fit:?}");
            }
        }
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
        let first = plan_insert(&g, &r, noise_spec, None, None, Some(&ask()));
        assert!(first.wired.is_none());
        assert_eq!(first.id, NodeId(g.next_id));
        let mut n = NodeDoc::new("trial.noise");
        n.pos = [10.0, 20.0];
        let a = g.add_node(n);
        let blur = r.spec("trial.blur").unwrap();
        let p = plan_insert(&g, &r, blur, Some(a), None, Some(&ask()));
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
        assert!(
            plan_insert(&g, &r, masks, Some(a), None, Some(&ask()))
                .wired
                .is_none()
        );
        // an explicit position is kept, a taken one is shifted
        let p = plan_insert(&g, &r, blur, None, Some([10.0, 20.0]), Some(&ask()));
        match &p.tx.edits[0] {
            Edit::AddNode { node, .. } => assert_eq!(node.pos, [34.0, 44.0]),
            other => panic!("{other:?}"),
        }
        // with no selection the node goes below the others
        let p = plan_insert(&g, &r, blur, None, None, Some(&ask()));
        match &p.tx.edits[0] {
            Edit::AddNode { node, .. } => assert_eq!(node.pos, [10.0, 20.0 + BELOW_STEP]),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn auto_link_uses_primary_ports_and_kinds() {
        let link = |from: &NodeSpec, to: &NodeSpec| wiring::first_link(Chains::builtin(), from, to);
        let r = reg();
        let noise = r.spec("trial.noise").unwrap();
        let stack = r.spec("trial.stack").unwrap();
        let points = r.spec("trial.points").unwrap();
        let masks = r.spec("trial.masks").unwrap();
        assert_eq!(link(noise, stack), Some(("height", "base")));
        assert_eq!(link(noise, points), Some(("height", "height")));
        assert_eq!(link(noise, masks), None);
        assert_eq!(link(masks, noise), None, "no inputs");
        let e = LibraryEntry { spec: noise };
        assert_eq!(e.group(), "Other");
    }
}
