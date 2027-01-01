//! The facts of the guided tutorial (design C.4): one snapshot per frame from the app state, the
//! script probes of the other panels (viewport camera, layers and display mode; the build state)
//! and the hit registry of the last frame, plus target resolution for the spotlight.
//!
//! The facts carry the parameters that any step of the lesson watches, not only the current
//! step's: a step that goes on by itself hands its facts to the next step as that step's
//! baseline, and a "change a value" step needs its parameter in that baseline (a value that is
//! missing there would count as changed at once). A watched parameter that a node does not store
//! carries its default from the node spec, so "set Sea to Custom level" sees the value the
//! inspector shows. The node and wire scan and the watched parameter values are rebuilt only
//! when the document revision changes; everything else is a few lookups.

use std::collections::{BTreeMap, BTreeSet};

use egui::Rect;
use serde_json::Value;
use terrane_app_core::action::ViewLayer;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::automation::target::find_entry;
use terrane_app_core::guide::maps;
use terrane_app_core::state::AppState;
use terrane_app_core::tutorial::condition::{
    CameraFacts, Condition, EdgeFact, Facts, LoggedAction, param_key,
};
use terrane_app_core::tutorial::{Lesson, LessonTarget, Step};
use terrane_core::graph::NodeId;
use terrane_ui_kit::hit::HitRegistry;

/// What the cached document part of the facts was built from: document generation, revision
/// and the watched (node type, parameter) pairs.
type CacheKey = (u64, u64, Vec<(String, String)>);

/// Builds [`Facts`] each frame and keeps the document part until the document changes.
#[derive(Debug, Default)]
pub struct FactsBuilder {
    key: Option<CacheKey>,
    nodes: Vec<(u64, String)>,
    edges: Vec<EdgeFact>,
    params: BTreeMap<String, Vec<Value>>,
    keys: BTreeMap<String, u64>,
    bypassed: BTreeSet<u64>,
}

/// What the builder reads besides the app state.
pub struct Sources<'a> {
    pub probes: &'a ScriptProbes,
    pub registry: &'a HitRegistry,
    /// The template the last opened template document came from.
    pub opened_template: Option<String>,
    pub card_focus: bool,
}

impl FactsBuilder {
    /// The facts of this frame for `step` of `lesson`: the params every step of the lesson
    /// watches, the targets of `step`.
    pub fn build(
        &mut self,
        app: &AppState,
        lesson: &Lesson,
        step: &Step,
        src: &Sources<'_>,
    ) -> Facts {
        let watched = lesson_watched_params(lesson);
        self.refresh_nodes(app, &watched);
        let world = &app.doc.project.world;
        let graph = &app.doc.project.graph;
        let type_of =
            |id: terrane_core::graph::NodeId| graph.nodes.get(&id).map(|n| n.type_id.clone());
        let viewport = src.probes.get("viewport");
        let build = src.probes.get("build");
        let shown = step_watched_targets(step)
            .into_iter()
            .filter(|t| resolve(app, src.registry, t).is_some())
            .map(|t| t.key())
            .collect::<BTreeSet<_>>();
        Facts {
            document: app.document_generation(),
            opened_template: src.opened_template.clone(),
            nodes: self.nodes.clone(),
            edges: self.edges.clone(),
            params: self.params.clone(),
            selected_type: app.selection.primary().and_then(type_of),
            selected_node: app.selection.primary().map(|n| n.0),
            keys: self.keys.clone(),
            bypassed: self.bypassed.clone(),
            calculating: app.is_calculating() || build.is_some_and(build_runs),
            world: [
                world.rect.min.x,
                world.rect.min.y,
                world.rect.max.x,
                world.rect.max.y,
                f64::from(world.height_range.0),
                f64::from(world.height_range.1),
            ],
            saved: app.doc.path.is_some() && !app.doc.is_dirty(),
            viewed: app
                .viewed
                .as_ref()
                .and_then(|p| Some((p.node.0, type_of(p.node)?))),
            camera: viewport.and_then(camera_facts),
            layers: viewport.map(layer_facts).unwrap_or_default(),
            display_mode: viewport
                .and_then(|v| v.get("mode"))
                .and_then(Value::as_str)
                .map(str::to_string),
            tabs: [
                ("sidebar", app.ui.sidebar_tab),
                ("inspector", app.ui.inspector_tab),
                ("editor", app.ui.editor_tab),
            ]
            .into_iter()
            .map(|(p, t)| (p.to_string(), t.to_string()))
            .collect(),
            actions: app
                .action_log
                .records()
                .map(|r| LoggedAction {
                    seq: r.seq,
                    id: r.id.to_string(),
                    ok: r.ok,
                    finished: r.finished.clone(),
                })
                .collect(),
            builds_started: build
                .and_then(|b| b.get("builds_started"))
                .and_then(Value::as_u64)
                .unwrap_or(0),
            build_ok: build.is_some_and(build_ok),
            shown,
            card_focus: src.card_focus,
        }
    }

    fn refresh_nodes(&mut self, app: &AppState, watched: &[(String, String)]) {
        let key = (
            app.document_generation(),
            app.doc.revision(),
            watched.to_vec(),
        );
        if self.key.as_ref() == Some(&key) {
            return;
        }
        let graph = &app.doc.project.graph;
        self.nodes = graph
            .nodes
            .iter()
            .map(|(id, n)| (id.0, n.type_id.clone()))
            .collect();
        self.keys = maps::live_keys(graph, &app.doc.project.settings)
            .into_iter()
            .map(|(k, id)| (k, id.0))
            .collect();
        let off = graph.nodes.iter().filter(|(_, n)| n.bypass);
        self.bypassed = off.map(|(id, _)| id.0).collect();
        let type_of = |id| graph.nodes.get(&id).map(|n| n.type_id.clone());
        self.edges = graph
            .edges
            .iter()
            .filter_map(|e| {
                Some(EdgeFact {
                    from_type: type_of(e.from.node)?,
                    from_port: e.from.port.clone(),
                    to_type: type_of(e.to.node)?,
                    to_port: e.to.port.clone(),
                })
            })
            .collect();
        let registry = app.registry();
        self.params = watched
            .iter()
            .map(|(type_id, param)| {
                let default = registry
                    .spec(type_id)
                    .and_then(|s| s.param(param))
                    .map(|p| p.default_value());
                let values = graph
                    .nodes
                    .values()
                    .filter(|n| &n.type_id == type_id)
                    .map(|n| {
                        n.params
                            .get(param)
                            .or(default.as_ref())
                            .and_then(|v| serde_json::to_value(v).ok())
                            .unwrap_or(Value::Null)
                    })
                    .collect();
                (param_key(type_id, param), values)
            })
            .collect();
        self.key = Some(key);
    }
}

/// The params the conditions of every step of a lesson watch (done_when and skip_if), each
/// once, in a stable order.
fn lesson_watched_params(lesson: &Lesson) -> Vec<(String, String)> {
    let set: BTreeSet<(String, String)> = lesson
        .steps
        .iter()
        .flat_map(|s| {
            let mut v = s.done_when.watched_params();
            v.extend(s.skip_if.iter().flat_map(Condition::watched_params));
            v
        })
        .collect();
    set.into_iter().collect()
}

/// The targets a step's conditions watch.
fn step_watched_targets(step: &Step) -> Vec<LessonTarget> {
    let mut v = step.done_when.watched_targets();
    v.extend(step.skip_if.iter().flat_map(Condition::watched_targets));
    v
}

/// The node of a node type target: the node with its key in a map graph, else the node of that
/// type with the lowest id (the one that [`resolve`] looks for).
pub fn target_node(app: &AppState, target: &LessonTarget) -> Option<NodeId> {
    let LessonTarget::NodeType { node_type, key, .. } = target else {
        return None;
    };
    let nodes = &app.doc.project.graph.nodes;
    let project = &app.doc.project;
    let keyed = key
        .as_ref()
        .and_then(|k| maps::live_keys(&project.graph, &project.settings).remove(k));
    if keyed.is_some() {
        return keyed;
    }
    nodes
        .iter()
        .find(|(_, n)| &n.type_id == node_type)
        .map(|(id, _)| *id)
}

/// The screen rect of a lesson target in the last frame, if it is on screen. A node type target
/// is the card (or the port) of the node of that type with the lowest id, cut to the graph
/// pane: a card that is panned under another pane is not on screen.
pub fn resolve(app: &AppState, reg: &HitRegistry, target: &LessonTarget) -> Option<Rect> {
    match target {
        LessonTarget::NodeType { port, .. } => {
            let id = target_node(app, target)?;
            let rect = match port {
                None => reg.node(id.0)?.rect,
                Some(port) => reg.port(id.0, port)?.rect,
            };
            let visible = reg
                .pane("editor")
                .map_or(rect, |pane| rect.intersect(pane.rect));
            (visible.is_positive() && visible.contains(rect.center())).then_some(visible)
        }
        other => {
            let script = other.script_target()?;
            find_entry(reg, &script).ok().flatten().map(|e| e.rect)
        }
    }
}

/// The camera of the viewport probe.
fn camera_facts(viewport: &Value) -> Option<CameraFacts> {
    let c = viewport.get("camera")?;
    let num = |k: &str| c.get(k).and_then(Value::as_f64);
    Some(CameraFacts {
        azimuth_deg: num("azimuth")?,
        elevation_deg: num("elevation")?,
        distance: num("distance").unwrap_or(0.0),
        ortho_height: num("ortho_height").unwrap_or(0.0),
    })
}

/// The layer switches of the viewport probe by key: `view.layers.<key>`, Water as `view.water`.
fn layer_facts(viewport: &Value) -> BTreeMap<String, bool> {
    let view = viewport.get("view");
    ViewLayer::ALL
        .into_iter()
        .filter_map(|l| {
            let v = view?;
            let on = v
                .get("layers")
                .and_then(|layers| layers.get(l.key()))
                .or_else(|| v.get(l.key()))
                .and_then(Value::as_bool)?;
            Some((l.key().to_string(), on))
        })
        .collect()
}

/// The build probe says that a build runs.
fn build_runs(build: &Value) -> bool {
    let state = build.get("state").and_then(Value::as_str);
    matches!(state, Some("starting" | "running"))
}

/// The build probe says the last build finished without an error.
fn build_ok(build: &Value) -> bool {
    let state = build.get("state").and_then(Value::as_str);
    let run = build.get("build");
    let outcome = run.and_then(|r| r.get("outcome")).and_then(Value::as_str);
    let exit = run.and_then(|r| r.get("exit_code")).and_then(Value::as_i64);
    state == Some("finished") && outcome == Some("complete") && exit.is_none_or(|c| c == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use terrane_core::graph::NodeDoc;
    use terrane_ui_kit::hit::{HitEntry, HitRole};

    fn step(done: Value) -> Step {
        serde_json::from_value(json!({"id": "s", "title": "S", "body": ["B."], "done_when": done}))
            .expect("step")
    }

    /// A lesson of a "select the node" step, then a "change its height" step.
    fn lesson() -> Lesson {
        let v = json!({"id": "t", "version": 1, "title": "T", "minutes": 5, "summary": ["S."],
            "steps": [
                {"id": "a", "title": "A", "body": ["B."],
                 "done_when": {"kind": "node_selected", "type": "landform.landform"}},
                {"id": "b", "title": "B", "body": ["B."],
                 "done_when": {"kind": "param_changed", "type": "landform.landform",
                               "param": "height"}}]});
        Lesson::parse(&v.to_string()).expect("lesson")
    }

    #[test]
    fn facts_read_the_document_and_the_probes() {
        let mut app = AppState::default();
        let mut n = NodeDoc::new("landform.landform");
        n.params = n
            .params
            .with("height", terrane_core::params::ParamValue::Float(2400.0));
        let id = app.doc.project.graph.add_node(n);
        app.selection.set(vec![id]);
        let mut probes = ScriptProbes::new();
        probes.set(
            "viewport",
            json!({"camera": {"azimuth": 30.0, "elevation": 35.0, "distance": 900.0,
                              "ortho_height": 700.0},
                   "mode": "Lit",
                   "view": {"layers": {"shape": true, "color": false}, "water": true}}),
        );
        probes.set(
            "build",
            json!({"state": "finished", "builds_started": 2,
                   "build": {"outcome": "complete", "exit_code": 0}}),
        );
        let reg = HitRegistry::default();
        let src = Sources {
            probes: &probes,
            registry: &reg,
            opened_template: Some("Mountain Range".into()),
            card_focus: true,
        };
        let l = lesson();
        let s =
            step(json!({"kind": "param_changed", "type": "landform.landform", "param": "height"}));
        let f = FactsBuilder::default().build(&app, &l, &s, &src);
        assert_eq!(f.nodes, [(id.0, "landform.landform".to_string())]);
        assert_eq!(f.selected_type.as_deref(), Some("landform.landform"));
        assert_eq!(
            f.params[&param_key("landform.landform", "height")],
            [json!({"t": "Float", "v": 2400.0})]
        );
        assert_eq!(f.camera.map(|c| c.distance), Some(900.0));
        assert_eq!(f.layers.get("color"), Some(&false));
        assert_eq!(f.layers.get("water"), Some(&true));
        assert_eq!(f.display_mode.as_deref(), Some("Lit"));
        assert_eq!(f.tabs.get("inspector").map(String::as_str), Some("node"));
        assert_eq!(
            (f.builds_started, f.build_ok, f.card_focus),
            (2, true, true)
        );
    }

    #[test]
    fn only_a_node_that_the_user_views_counts_as_viewed() {
        let mut app = AppState::default();
        let id = app
            .doc
            .project
            .graph
            .add_node(NodeDoc::new("landform.landform"));
        let probes = ScriptProbes::new();
        let hits = HitRegistry::default();
        let src = Sources {
            probes: &probes,
            registry: &hits,
            opened_template: None,
            card_focus: false,
        };
        let l = lesson();
        let s = step(json!({"kind": "node_viewed", "type": "landform.landform"}));
        let f = FactsBuilder::default().build(&app, &l, &s, &src);
        assert_eq!(f.viewed, None, "the automatic default is not a choice");
        app.viewed = Some(terrane_core::graph::PortRef::new(id, "height"));
        let f = FactsBuilder::default().build(&app, &l, &s, &src);
        assert_eq!(f.viewed, Some((id.0, "landform.landform".to_string())));
        app.doc.project.graph.nodes.clear();
        let f = FactsBuilder::default().build(&app, &l, &s, &src);
        assert_eq!(f.viewed, None, "a deleted node");
    }

    #[test]
    fn facts_carry_the_wires_and_the_defaults_of_unstored_params() {
        let mut reg = terrane_core::registry::Registry::new();
        terrane_nodes::register_all(&mut reg);
        let mut app = AppState::new(std::sync::Arc::new(reg));
        let g = &mut app.doc.project.graph;
        let water = g.add_node(NodeDoc::new("water.water_bodies"));
        let mut n = NodeDoc::new("color.palette_map");
        n.params = n.params.with(
            "mode",
            terrane_core::params::ParamValue::Enum("natural".into()),
        );
        let palette = g.add_node(n);
        g.edges.push(terrane_core::graph::Edge {
            from: terrane_core::graph::PortRef::new(water, "height"),
            to: terrane_core::graph::PortRef::new(palette, "value"),
            slot: 0,
        });
        let l: Lesson = serde_json::from_value(json!({"id": "t", "version": 1, "title": "T",
            "minutes": 5, "summary": ["S."], "steps": [
                {"id": "a", "title": "A", "body": ["B."], "done_when": {"kind": "all", "of": [
                    {"kind": "param_is", "type": "water.water_bodies", "param": "sea",
                     "value": "world"},
                    {"kind": "param_is", "type": "color.palette_map", "param": "mode",
                     "value": "natural"}]}}]}))
        .expect("lesson");
        let probes = ScriptProbes::new();
        let hits = HitRegistry::default();
        let src = Sources {
            probes: &probes,
            registry: &hits,
            opened_template: None,
            card_focus: false,
        };
        let f = FactsBuilder::default().build(&app, &l, &l.steps[0], &src);
        assert_eq!(
            f.edges,
            [EdgeFact {
                from_type: "water.water_bodies".into(),
                from_port: "height".into(),
                to_type: "color.palette_map".into(),
                to_port: "value".into(),
            }]
        );
        assert_eq!(
            f.params[&param_key("water.water_bodies", "sea")],
            [json!({"t": "Enum", "v": "world"})],
            "the default of the spec"
        );
        assert!(l.steps[0].done_when.holds(&f, None));
    }

    #[test]
    fn the_facts_of_any_step_carry_the_params_of_the_later_steps() {
        let mut app = AppState::default();
        let id = app
            .doc
            .project
            .graph
            .add_node(NodeDoc::new("landform.landform"));
        let probes = ScriptProbes::new();
        let reg = HitRegistry::default();
        let src = Sources {
            probes: &probes,
            registry: &reg,
            opened_template: None,
            card_focus: false,
        };
        let l = lesson();
        let mut b = FactsBuilder::default();
        let at_select = b.build(&app, &l, &l.steps[0], &src);
        assert!(
            at_select
                .params
                .contains_key(&param_key("landform.landform", "height")),
            "the baseline handed to the next step has its parameter"
        );
        // selecting the node is no edit: the next step must not count it as a change
        app.selection.set(vec![id]);
        let at_change = b.build(&app, &l, &l.steps[1], &src);
        assert!(
            !l.steps[1].done_when.holds(&at_change, Some(&at_select)),
            "no change of the height"
        );
    }

    #[test]
    fn targets_resolve_by_label_pane_and_node_type() {
        let mut app = AppState::default();
        let id = app
            .doc
            .project
            .graph
            .add_node(NodeDoc::new("color.palette_map"));
        let r = |x: f32| Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(40.0, 24.0));
        let reg = HitRegistry::from_entries(vec![
            HitEntry::new("viewport", HitRole::Pane, r(0.0)).with_pane("viewport"),
            HitEntry::new("Layers", HitRole::Button, r(10.0)),
            HitEntry::new("Palette Map", HitRole::Node, r(100.0)).with_node(id.0),
            HitEntry::new("Value", HitRole::Port, r(90.0))
                .with_node(id.0)
                .with_port("in:value"),
        ]);
        let layers = LessonTarget::Label {
            label: "Layers".into(),
            role: None,
            pane: Some("viewport".into()),
        };
        assert_eq!(resolve(&app, &reg, &layers), Some(r(10.0)));
        let node = LessonTarget::NodeType {
            node_type: "color.palette_map".into(),
            key: None,
            port: None,
        };
        assert_eq!(resolve(&app, &reg, &node), Some(r(100.0)));
        let missing = LessonTarget::NodeType {
            node_type: "basic.blur".into(),
            key: None,
            port: None,
        };
        assert_eq!(resolve(&app, &reg, &missing), None);
        let port = |p: &str| LessonTarget::NodeType {
            node_type: "color.palette_map".into(),
            key: None,
            port: Some(p.into()),
        };
        assert_eq!(resolve(&app, &reg, &port("in:value")), Some(r(90.0)));
        assert_eq!(resolve(&app, &reg, &port("in:flow")), None, "not drawn");
        let pane = LessonTarget::Pane {
            pane: "viewport".into(),
        };
        assert_eq!(resolve(&app, &reg, &pane), Some(r(0.0)));
        // a card panned under the inspector: only its part in the graph pane counts
        let mut entries = reg.entries().to_vec();
        let graph = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(115.0, 24.0));
        entries.push(HitEntry::new("editor", HitRole::Pane, graph).with_pane("editor"));
        let reg = HitRegistry::from_entries(entries);
        assert_eq!(resolve(&app, &reg, &node), None, "its centre is outside");
        let cut = Rect::from_min_max(egui::pos2(90.0, 0.0), egui::pos2(115.0, 24.0));
        assert_eq!(resolve(&app, &reg, &port("in:value")), Some(cut));
    }
}
