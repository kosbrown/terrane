//! Completion conditions of tutorial steps (design C.4) and the facts they read.
//!
//! A [`Condition`] is a closed set of kinds, parsed from the lesson files with
//! `deny_unknown_fields`, so the app never meets an unknown kind at run time. Conditions are
//! checked against a [`Facts`] snapshot that the tutorial card builds each frame from the app
//! state, the script probes and the hit registry, and against the facts of the moment the step
//! was entered (the baseline): "change a value" needs a change made in this step, not before.
//! Without a baseline (resuming a lesson) a condition asks whether its state holds now.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;

use super::lesson::LessonTarget;

/// Smallest turn of the 3D view (azimuth or elevation, degrees) that counts as "turned".
pub const ORBIT_MIN_DEG: f64 = 10.0;
/// Smallest relative change of the camera distance (or orthographic height) that counts as
/// "zoomed": 20 %.
pub const ZOOM_MIN_RATIO: f64 = 0.2;

/// How the camera must move for [`Condition::CameraMoved`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraMove {
    /// Azimuth or elevation changed by at least [`ORBIT_MIN_DEG`].
    Orbit,
    /// Distance or orthographic height changed by at least [`ZOOM_MIN_RATIO`].
    Zoom,
}

/// One end of a wire in [`Condition::EdgeAdded`]: a node type and one of its port ids.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EdgeEnd {
    #[serde(rename = "type")]
    pub type_id: String,
    pub port: String,
}

/// When a step is complete (JSON `{"kind": ...}`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    /// The user presses Next.
    Manual,
    /// Another document became the open one (from this template, when given).
    DocumentOpened {
        #[serde(default)]
        template: Option<String>,
    },
    /// More nodes of this type than at the baseline.
    NodeAdded {
        #[serde(rename = "type")]
        type_id: String,
    },
    /// A node of this type exists.
    NodeExists {
        #[serde(rename = "type")]
        type_id: String,
    },
    /// No node of this type exists (a step that only one way through a lesson needs: the
    /// Import settings steps skip a generated terrain, which has no Import node).
    NodeMissing {
        #[serde(rename = "type")]
        type_id: String,
    },
    /// The primary selection is a node (of this type). A `key` here and below names one node of a
    /// map graph, where a type can stand two times (see [`Facts::keys`]).
    NodeSelected {
        #[serde(default, rename = "type")]
        type_id: Option<String>,
        #[serde(default)]
        key: Option<String>,
    },
    /// The node of a map graph with this key is bypassed, or it is not.
    BypassIs { key: String, on: bool },
    /// A node of this type has another value of the parameter than at the baseline.
    ParamChanged {
        #[serde(rename = "type")]
        type_id: String,
        #[serde(default)]
        key: Option<String>,
        param: String,
    },
    /// A node of this type has this parameter value: the plain value (`"custom"`, `200.0`,
    /// `true`), compared with the `v` of the stored parameter. A parameter that the node does not
    /// store counts as its default (the facts carry it).
    ParamIs {
        #[serde(rename = "type")]
        type_id: String,
        #[serde(default)]
        key: Option<String>,
        param: String,
        value: Value,
    },
    /// More wires from this output to this input than at the baseline; without a baseline
    /// (resume), one such wire exists.
    EdgeAdded { from: EdgeEnd, to: EdgeEnd },
    /// The world rectangle or height range changed.
    WorldChanged,
    /// The document is in a file and has no unsaved changes (Save, or Save As, finished).
    DocumentSaved,
    /// The viewed node changed (to a node of this type).
    NodeViewed {
        #[serde(default, rename = "type")]
        type_id: Option<String>,
        #[serde(default)]
        key: Option<String>,
    },
    /// The 3D view turned or zoomed.
    CameraMoved { how: CameraMove },
    /// A viewport layer is on or off.
    LayerIs { layer: String, on: bool },
    /// A viewport layer was switched since the baseline.
    LayerToggled { layer: String },
    /// The viewport display mode has this label.
    DisplayModeIs { mode: String },
    /// A pane shows this tab.
    TabIs { pane: String, tab: String },
    /// An action ran after the baseline (and did not fail, with `ok`).
    /// With `finished`, the action of a node with this id ended without an error.
    ActionRan {
        id: String,
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        finished: Option<String>,
    },
    /// A build started after the baseline finished without an error.
    BuildFinished,
    /// The target is on screen (a sheet or window opened).
    UiShown { target: LessonTarget },
    /// Every inner condition holds.
    All { of: Vec<Condition> },
    /// One of the inner conditions holds.
    Any { of: Vec<Condition> },
    /// The inner conditions become true one after the other; each one counts from the moment
    /// the one before it was met (the engine keeps the place).
    Sequence { of: Vec<Condition> },
}

/// One dispatched action in [`Facts::actions`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoggedAction {
    /// Grows by one per action (see `AppState::action_log`).
    pub seq: u64,
    pub id: String,
    /// Done or Started (not refused, failed or not available).
    pub ok: bool,
    /// The action of a node that finished without an error.
    pub finished: Option<String>,
}

/// The action that shows a node in the 3D view.
const VIEW_NODE: &str = "graph.view_node";

/// One wire of the graph in [`Facts::edges`], by node types and port ids.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct EdgeFact {
    pub from_type: String,
    pub from_port: String,
    pub to_type: String,
    pub to_port: String,
}

impl EdgeFact {
    /// Whether this wire runs from `from` to `to`.
    pub fn matches(&self, from: &EdgeEnd, to: &EdgeEnd) -> bool {
        self.from_type == from.type_id
            && self.from_port == from.port
            && self.to_type == to.type_id
            && self.to_port == to.port
    }
}

/// The camera of the 3D view.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraFacts {
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub distance: f64,
    pub ortho_height: f64,
}

/// What the conditions read, taken once per frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// Changes whenever another document becomes the open one.
    pub document: u64,
    /// The template the last opened template document came from.
    pub opened_template: Option<String>,
    /// Every node as (id, type id), in id order.
    pub nodes: Vec<(u64, String)>,
    /// Every wire, in the order of the graph.
    pub edges: Vec<EdgeFact>,
    /// Values of the watched parameters ([`Condition::watched_params`]), one per node of the
    /// type in id order, keyed by `"<type>/<param>"`.
    pub params: BTreeMap<String, Vec<Value>>,
    /// The type and the id of the primary selected node.
    pub selected_type: Option<String>,
    pub selected_node: Option<u64>,
    /// The nodes of a map graph by their key (`guide::maps::keys`).
    pub keys: BTreeMap<String, u64>,
    /// The bypassed nodes.
    pub bypassed: BTreeSet<u64>,
    /// A picture, a node action or a build is not ready: a step waits before it goes on.
    pub calculating: bool,
    /// World rectangle (min x, min y, max x, max y) and height range (low, high).
    pub world: [f64; 6],
    /// The document is in a file and has no unsaved changes.
    pub saved: bool,
    /// The node that the user chose to view (double-click, View), as (id, type). `None` while
    /// the 3D view shows the automatic default (the last sink): that default changes when nodes
    /// are added, so it would count as "viewed" without the user doing anything.
    pub viewed: Option<(u64, String)>,
    pub camera: Option<CameraFacts>,
    /// Viewport layers by key (`shape`, `color`, ...).
    pub layers: BTreeMap<String, bool>,
    /// Label of the viewport display mode.
    pub display_mode: Option<String>,
    /// The shown tab of each pane (`sidebar`, `inspector`, `editor`).
    pub tabs: BTreeMap<String, String>,
    /// The recent actions, oldest first.
    pub actions: Vec<LoggedAction>,
    /// Builds started in this session.
    pub builds_started: u64,
    /// The last build finished without an error.
    pub build_ok: bool,
    /// Keys ([`LessonTarget::key`]) of the watched targets that are on screen.
    pub shown: BTreeSet<String>,
    /// A control of the tutorial card has keyboard focus.
    pub card_focus: bool,
}

impl Facts {
    /// Nodes of a type.
    pub fn count(&self, type_id: &str) -> usize {
        self.nodes.iter().filter(|(_, t)| t == type_id).count()
    }

    /// Wires from `from` to `to`.
    pub fn count_edges(&self, from: &EdgeEnd, to: &EdgeEnd) -> usize {
        self.edges.iter().filter(|e| e.matches(from, to)).count()
    }

    /// Whether node `id` is the one that `key` names. A key that this graph does not know names
    /// each node: the user can have opened another graph.
    /// An action like this ran after the baseline.
    fn ran_after(&self, base: Option<&Facts>, like: impl Fn(&LoggedAction) -> bool) -> bool {
        let after = base.map_or(0, Facts::last_action);
        self.actions.iter().any(|a| a.seq > after && like(a))
    }

    fn is_key(&self, id: Option<u64>, key: Option<&String>) -> bool {
        let want = key.and_then(|k| self.keys.get(k));
        want.is_none_or(|w| id == Some(*w))
    }

    /// The values of a watched parameter: of every node of the type, or of the node with `key`.
    fn values(&self, type_id: &str, param: &str, key: Option<&String>) -> Vec<&Value> {
        let all = self.params.get(&param_key(type_id, param));
        let mut values: Vec<&Value> = all.into_iter().flatten().collect();
        let known = key.is_some_and(|k| self.keys.contains_key(k));
        if known {
            // the values are in the order of the nodes of the type
            let of_type = self.nodes.iter().filter(|(_, t)| t == type_id);
            let at = of_type
                .map(|(id, _)| *id)
                .position(|id| self.is_key(Some(id), key));
            values = at
                .and_then(|i| values.get(i).copied())
                .into_iter()
                .collect();
        }
        values
    }

    /// The highest action sequence number seen (0 when none).
    pub fn last_action(&self) -> u64 {
        self.actions.last().map_or(0, |a| a.seq)
    }
}

/// The key of a watched parameter in [`Facts::params`].
pub fn param_key(type_id: &str, param: &str) -> String {
    format!("{type_id}/{param}")
}

impl Condition {
    /// Whether the condition holds for `now`, counting changes since `base` (the facts when the
    /// step was entered). Without a baseline the change conditions ask whether their end state
    /// holds now (resume). [`Condition::Manual`] never holds by itself; a sequence holds when
    /// all its parts hold.
    pub fn holds(&self, now: &Facts, base: Option<&Facts>) -> bool {
        use Condition::*;
        match self {
            Manual => false,
            DocumentOpened { template } => {
                let replaced = base.is_none_or(|b| b.document != now.document);
                let from_template = template
                    .as_ref()
                    .is_none_or(|t| now.opened_template.as_ref() == Some(t));
                replaced && from_template && !now.nodes.is_empty()
            }
            NodeAdded { type_id } => now.count(type_id) > base.map_or(0, |b| b.count(type_id)),
            NodeExists { type_id } => now.count(type_id) > 0,
            NodeMissing { type_id } => now.count(type_id) == 0,
            NodeSelected { type_id, key } => {
                let of_type = match (&now.selected_type, type_id) {
                    (Some(t), Some(want)) => t == want,
                    (selected, None) => selected.is_some(),
                    (None, Some(_)) => false,
                };
                of_type && now.is_key(now.selected_node, key.as_ref())
            }
            BypassIs { key, on } => now
                .keys
                .get(key)
                .is_some_and(|id| now.bypassed.contains(id) == *on),
            ParamChanged {
                type_id,
                key,
                param,
            } => base.is_some_and(|b| {
                let of = |f: &Facts| -> Vec<Value> {
                    let values = f.values(type_id, param, key.as_ref());
                    values.into_iter().cloned().collect()
                };
                now.count(type_id) > 0 && of(now) != of(b)
            }),
            ParamIs {
                type_id,
                key,
                param,
                value,
            } => now
                .values(type_id, param, key.as_ref())
                .iter()
                .any(|v| same_value(v.get("v"), value)),
            EdgeAdded { from, to } => {
                now.count_edges(from, to) > base.map_or(0, |b| b.count_edges(from, to))
            }
            WorldChanged => base.is_some_and(|b| b.world != now.world),
            DocumentSaved => now.saved,
            NodeViewed { type_id, key } => {
                // a node that is viewed already can be viewed again: the user did the step
                let again = |a: &LoggedAction| a.id == VIEW_NODE && a.ok;
                let changed =
                    base.is_none_or(|b| b.viewed != now.viewed) || now.ran_after(base, again);
                let of_type = type_id
                    .as_ref()
                    .is_none_or(|t| now.viewed.as_ref().is_some_and(|(_, v)| v == t));
                let id = now.viewed.as_ref().map(|(id, _)| *id);
                changed && id.is_some() && of_type && now.is_key(id, key.as_ref())
            }
            CameraMoved { how } => match (base.and_then(|b| b.camera), now.camera) {
                (Some(a), Some(b)) => camera_moved(*how, &a, &b),
                _ => false,
            },
            LayerIs { layer, on } => now.layers.get(layer) == Some(on),
            LayerToggled { layer } => base.is_some_and(|b| {
                matches!((b.layers.get(layer), now.layers.get(layer)), (Some(was), Some(is)) if was != is)
            }),
            DisplayModeIs { mode } => now.display_mode.as_deref() == Some(mode.as_str()),
            TabIs { pane, tab } => now.tabs.get(pane) == Some(tab),
            ActionRan { id, ok, finished } => now.ran_after(base, |a| {
                let ended = finished.is_none() || a.finished == *finished;
                a.id == *id && (a.ok || !ok) && ended
            }),
            BuildFinished => {
                base.is_none_or(|b| now.builds_started > b.builds_started) && now.build_ok
            }
            UiShown { target } => now.shown.contains(&target.key()),
            All { of } | Sequence { of } => of.iter().all(|c| c.holds(now, base)),
            Any { of } => of.iter().any(|c| c.holds(now, base)),
        }
    }

    /// The inner conditions of `all`, `any` and `sequence` (empty for the others).
    pub fn children(&self) -> &[Condition] {
        match self {
            Condition::All { of } | Condition::Any { of } | Condition::Sequence { of } => of,
            _ => &[],
        }
    }

    /// Every condition of the tree, this one first.
    pub fn walk(&self) -> Vec<&Condition> {
        let mut out = vec![self];
        for c in self.children() {
            out.extend(c.walk());
        }
        out
    }

    /// The (type, param) pairs whose values the facts must carry.
    pub fn watched_params(&self) -> Vec<(String, String)> {
        self.walk()
            .into_iter()
            .filter_map(|c| match c {
                Condition::ParamChanged { type_id, param, .. }
                | Condition::ParamIs { type_id, param, .. } => {
                    Some((type_id.clone(), param.clone()))
                }
                _ => None,
            })
            .collect()
    }

    /// The targets whose presence the facts must carry ([`Facts::shown`]).
    pub fn watched_targets(&self) -> Vec<LessonTarget> {
        self.walk()
            .into_iter()
            .filter_map(|c| match c {
                Condition::UiShown { target } => Some(target.clone()),
                _ => None,
            })
            .collect()
    }
}

/// Whether a stored plain value is `want`; numbers compare by value (`200` is `200.0`).
fn same_value(stored: Option<&Value>, want: &Value) -> bool {
    match (stored.and_then(Value::as_f64), want.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() <= f64::EPSILON * a.abs().max(1.0),
        _ => stored == Some(want),
    }
}

/// Whether the camera moved from `a` to `b` the way `how` asks.
fn camera_moved(how: CameraMove, a: &CameraFacts, b: &CameraFacts) -> bool {
    match how {
        CameraMove::Orbit => {
            let turn = (b.azimuth_deg - a.azimuth_deg).rem_euclid(360.0);
            let turn = turn.min(360.0 - turn);
            turn >= ORBIT_MIN_DEG || (b.elevation_deg - a.elevation_deg).abs() >= ORBIT_MIN_DEG
        }
        CameraMove::Zoom => {
            let changed = |x: f64, y: f64| x > 0.0 && ((y - x) / x).abs() >= ZOOM_MIN_RATIO;
            changed(a.distance, b.distance) || changed(a.ortho_height, b.ortho_height)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(v: Value) -> Result<Condition, String> {
        serde_json::from_value(v).map_err(|e| e.to_string())
    }

    fn facts() -> Facts {
        Facts {
            document: 1,
            nodes: vec![(0, "basic.noise".into()), (1, "landform.landform".into())],
            camera: Some(CameraFacts {
                azimuth_deg: 30.0,
                elevation_deg: 35.0,
                distance: 1000.0,
                ortho_height: 800.0,
            }),
            layers: [("color".to_string(), true)].into(),
            ..Facts::default()
        }
    }

    #[test]
    fn document_saved_asks_for_a_file_without_unsaved_changes() {
        let c = parse(json!({"kind": "document_saved"})).expect("parses");
        let mut f = facts();
        assert!(!c.holds(&f, Some(&f)));
        f.saved = true;
        assert!(c.holds(&f, Some(&facts())));
        assert!(c.holds(&f, None), "resume: the work is saved");
    }

    #[test]
    fn conditions_parse_from_json_and_reject_unknown_kinds_and_fields() {
        assert_eq!(parse(json!({"kind": "manual"})), Ok(Condition::Manual));
        assert_eq!(
            parse(json!({"kind": "node_added", "type": "basic.blur"})),
            Ok(Condition::NodeAdded {
                type_id: "basic.blur".into()
            })
        );
        assert!(parse(json!({"kind": "teleport"})).is_err());
        assert!(parse(json!({"kind": "node_added", "type": "a", "colour": 1})).is_err());
        assert!(parse(json!({"kind": "camera_moved", "how": "spin"})).is_err());
        let all = parse(json!({"kind": "all", "of": [{"kind": "world_changed"},
            {"kind": "param_changed", "type": "a.b", "param": "p"}]}))
        .expect("all");
        assert_eq!(all.walk().len(), 3);
        assert_eq!(all.watched_params(), [("a.b".to_string(), "p".to_string())]);
    }

    #[test]
    fn a_change_before_the_step_does_not_count() {
        let base = facts();
        let mut now = base.clone();
        let changed = Condition::ParamChanged {
            key: None,
            type_id: "landform.landform".into(),
            param: "height".into(),
        };
        let key = param_key("landform.landform", "height");
        now.params.insert(key.clone(), vec![json!(2400.0)]);
        let mut base_with = base.clone();
        base_with.params.insert(key.clone(), vec![json!(2400.0)]);
        assert!(
            !changed.holds(&now, Some(&base_with)),
            "same value as at entry"
        );
        now.params.insert(key, vec![json!(2600.0)]);
        assert!(changed.holds(&now, Some(&base_with)));
        assert!(!changed.holds(&now, None), "no baseline: no change to see");
    }

    #[test]
    fn node_conditions_count_against_the_baseline() {
        let base = facts();
        let mut now = base.clone();
        let added = Condition::NodeAdded {
            type_id: "basic.blur".into(),
        };
        assert!(!added.holds(&now, Some(&base)));
        now.nodes.push((2, "basic.blur".into()));
        assert!(added.holds(&now, Some(&base)));
        assert!(added.holds(&now, None), "resume: it exists");
        let exists = Condition::NodeExists {
            type_id: "landform.landform".into(),
        };
        assert!(exists.holds(&base, Some(&base)));
        let missing = Condition::NodeMissing {
            type_id: "import.import".into(),
        };
        assert!(missing.holds(&base, Some(&base)));
        now.nodes.push((3, "import.import".into()));
        assert!(!missing.holds(&now, None));
        let selected = Condition::NodeSelected {
            key: None,
            type_id: Some("landform.landform".into()),
        };
        assert!(!selected.holds(&now, Some(&base)));
        now.selected_type = Some("landform.landform".into());
        assert!(selected.holds(&now, Some(&base)));
        assert!(
            Condition::NodeSelected {
                type_id: None,
                key: None
            }
            .holds(&now, None)
        );
    }

    /// A type that stands two times in the graph: only the node with the key counts.
    #[test]
    fn a_key_names_one_node_of_a_type() {
        let mut now = Facts {
            nodes: vec![(3, "basic.blur".into()), (5, "basic.blur".into())],
            keys: [("cover".to_string(), 5)].into(),
            ..Facts::default()
        };
        let radius = param_key("basic.blur", "radius");
        now.params
            .insert(radius.clone(), vec![json!({"v": 10.0}), json!({"v": 20.0})]);
        let base = now.clone();
        let c = |v: Value| parse(v).expect("parses");
        let selected = c(json!({"kind": "node_selected", "type": "basic.blur", "key": "cover"}));
        let viewed = c(json!({"kind": "node_viewed", "type": "basic.blur", "key": "cover"}));
        let changed = c(
            json!({"kind": "param_changed", "type": "basic.blur", "key": "cover", "param": "radius"}),
        );
        let is = c(
            json!({"kind": "param_is", "type": "basic.blur", "key": "cover",
                          "param": "radius", "value": 10.0}),
        );
        let off = c(json!({"kind": "bypass_is", "key": "cover", "on": true}));
        let on = c(json!({"kind": "bypass_is", "key": "cover", "on": false}));
        assert!(!is.holds(&now, None), "10 is the radius of the other one");
        assert!(on.holds(&now, None) && !off.holds(&now, None));
        now.selected_type = Some("basic.blur".into());
        now.selected_node = Some(3);
        now.viewed = Some((3, "basic.blur".into()));
        now.bypassed.insert(3);
        now.params
            .insert(radius.clone(), vec![json!({"v": 11.0}), json!({"v": 20.0})]);
        for c in [&selected, &viewed, &changed, &off] {
            assert!(!c.holds(&now, Some(&base)), "{c:?} for the other one");
        }
        now.selected_node = Some(5);
        now.viewed = Some((5, "basic.blur".into()));
        now.bypassed.insert(5);
        now.params
            .insert(radius, vec![json!({"v": 10.0}), json!({"v": 10.0})]);
        for c in [&selected, &viewed, &changed, &is, &off] {
            assert!(c.holds(&now, Some(&base)), "{c:?}");
        }
        // another graph has no keys: each node of the type counts, but no bypass
        now.keys.clear();
        now.selected_node = Some(3);
        assert!(selected.holds(&now, Some(&base)) && !off.holds(&now, None));
    }

    #[test]
    fn documents_views_and_world() {
        let base = facts();
        let mut now = base.clone();
        let opened = Condition::DocumentOpened {
            template: Some("Mountain Range".into()),
        };
        assert!(!opened.holds(&now, Some(&base)));
        now.document = 2;
        assert!(!opened.holds(&now, Some(&base)), "not from the template");
        now.opened_template = Some("Mountain Range".into());
        assert!(opened.holds(&now, Some(&base)));
        assert!(opened.holds(&now, None));
        let viewed = Condition::NodeViewed {
            key: None,
            type_id: Some("landform.landform".into()),
        };
        now.viewed = Some((0, "basic.noise".into()));
        assert!(!viewed.holds(&now, Some(&base)), "another type");
        now.viewed = Some((1, "landform.landform".into()));
        assert!(viewed.holds(&now, Some(&base)));
        let before = now.clone();
        assert!(!viewed.holds(&now, Some(&before)), "no change");
        now.actions.push(LoggedAction {
            seq: before.last_action() + 1,
            id: VIEW_NODE.into(),
            ok: true,
            finished: None,
        });
        assert!(viewed.holds(&now, Some(&before)), "viewed again");
        assert!(!Condition::WorldChanged.holds(&now, Some(&base)));
        now.world[2] = 8192.0;
        assert!(Condition::WorldChanged.holds(&now, Some(&base)));
    }

    #[test]
    fn the_camera_must_turn_ten_degrees_or_zoom_twenty_percent() {
        let base = facts();
        let mut now = base.clone();
        let orbit = Condition::CameraMoved {
            how: CameraMove::Orbit,
        };
        let zoom = Condition::CameraMoved {
            how: CameraMove::Zoom,
        };
        fn cam(f: &mut Facts) -> &mut CameraFacts {
            f.camera.as_mut().expect("camera")
        }
        cam(&mut now).azimuth_deg = 39.0;
        assert!(!orbit.holds(&now, Some(&base)));
        cam(&mut now).azimuth_deg = 380.0;
        assert!(orbit.holds(&now, Some(&base)), "the turn wraps at 360");
        cam(&mut now).azimuth_deg = 30.0;
        cam(&mut now).elevation_deg = 50.0;
        assert!(orbit.holds(&now, Some(&base)));
        assert!(!zoom.holds(&now, Some(&base)));
        cam(&mut now).distance = 1150.0;
        assert!(!zoom.holds(&now, Some(&base)));
        cam(&mut now).distance = 700.0;
        assert!(zoom.holds(&now, Some(&base)));
        assert!(!zoom.holds(&now, None), "no baseline: no move to see");
    }

    #[test]
    fn layers_modes_tabs_actions_and_builds() {
        let base = facts();
        let mut now = base.clone();
        let toggled = Condition::LayerToggled {
            layer: "color".into(),
        };
        let on = Condition::LayerIs {
            layer: "color".into(),
            on: true,
        };
        assert!(on.holds(&now, None) && !toggled.holds(&now, Some(&base)));
        now.layers.insert("color".into(), false);
        assert!(toggled.holds(&now, Some(&base)) && !on.holds(&now, None));
        let both = Condition::All {
            of: vec![toggled.clone(), on.clone()],
        };
        assert!(!both.holds(&now, Some(&base)));
        let mode = Condition::DisplayModeIs {
            mode: "Topographic".into(),
        };
        now.display_mode = Some("Topographic".into());
        assert!(mode.holds(&now, None));
        let tab = Condition::TabIs {
            pane: "inspector".into(),
            tab: "view".into(),
        };
        now.tabs.insert("inspector".into(), "view".into());
        assert!(tab.holds(&now, None));
        let ran = Condition::ActionRan {
            id: "edit.undo".into(),
            ok: true,
            finished: None,
        };
        let mut base2 = base.clone();
        base2.actions.push(LoggedAction {
            seq: 4,
            id: "edit.undo".into(),
            ok: true,
            finished: None,
        });
        now.actions = base2.actions.clone();
        assert!(!ran.holds(&now, Some(&base2)), "it ran before the step");
        now.actions.push(LoggedAction {
            seq: 5,
            id: "edit.undo".into(),
            ok: false,
            finished: None,
        });
        assert!(!ran.holds(&now, Some(&base2)), "it failed");
        now.actions.push(LoggedAction {
            seq: 6,
            id: "edit.undo".into(),
            ok: true,
            finished: None,
        });
        assert!(ran.holds(&now, Some(&base2)));
        let render = Condition::ActionRan {
            id: "graph.run_action".into(),
            ok: true,
            finished: Some("render".into()),
        };
        for (seq, finished) in [(7, None), (8, Some("viewport_sun")), (9, Some("render"))] {
            now.actions.push(LoggedAction {
                seq,
                id: "graph.run_action".into(),
                ok: true,
                finished: finished.map(String::from),
            });
            let end = finished == Some("render");
            assert_eq!(render.holds(&now, Some(&base2)), end, "{finished:?}");
        }
        now.build_ok = true;
        assert!(
            !Condition::BuildFinished.holds(&now, Some(&base)),
            "an old build"
        );
        now.builds_started = 1;
        assert!(Condition::BuildFinished.holds(&now, Some(&base)));
        let any = Condition::Any {
            of: vec![Condition::Manual, mode],
        };
        assert!(any.holds(&now, None));
        assert!(!Condition::Manual.holds(&now, None));
    }

    fn end(type_id: &str, port: &str) -> EdgeEnd {
        EdgeEnd {
            type_id: type_id.into(),
            port: port.into(),
        }
    }

    fn edge(from: (&str, &str), to: (&str, &str)) -> EdgeFact {
        EdgeFact {
            from_type: from.0.into(),
            from_port: from.1.into(),
            to_type: to.0.into(),
            to_port: to.1.into(),
        }
    }

    #[test]
    fn edge_added_counts_matching_wires_against_the_baseline() {
        let c = parse(json!({"kind": "edge_added",
            "from": {"type": "landform.landform", "port": "height"},
            "to": {"type": "basic.field_math", "port": "a"}}))
        .expect("parses");
        assert_eq!(
            c,
            Condition::EdgeAdded {
                from: end("landform.landform", "height"),
                to: end("basic.field_math", "a"),
            }
        );
        let base = facts();
        let mut now = base.clone();
        now.edges
            .push(edge(("basic.noise", "height"), ("basic.field_math", "b")));
        assert!(!c.holds(&now, Some(&base)), "another input");
        now.edges.push(edge(
            ("landform.landform", "height"),
            ("basic.field_math", "a"),
        ));
        assert!(c.holds(&now, Some(&base)));
        assert!(c.holds(&now, None), "resume: the wire is there");
        assert!(!c.holds(&now, Some(&now.clone())), "it was there at entry");
        assert!(!c.holds(&base, None));
        assert!(
            parse(
                json!({"kind": "edge_added", "from": {"type": "a", "port": "b", "x": 1},
                "to": {"type": "c", "port": "d"}})
            )
            .is_err()
        );
    }

    /// Lesson 4: the second wire into the one Layers input of Layer Stack counts on its own.
    #[test]
    fn edge_added_counts_a_second_wire_into_a_variadic_input() {
        let into_layers = |from: &str| {
            parse(
                json!({"kind": "edge_added", "from": {"type": from, "port": "height"},
                "to": {"type": "compose.layer_stack", "port": "layers"}}),
            )
            .expect("parses")
        };
        let (landform, noise) = (into_layers("landform.landform"), into_layers("basic.noise"));
        let mut base = facts();
        base.edges.push(edge(
            ("landform.landform", "height"),
            ("compose.layer_stack", "layers"),
        ));
        let mut now = base.clone();
        assert!(!noise.holds(&now, Some(&base)));
        now.edges.push(edge(
            ("basic.noise", "height"),
            ("compose.layer_stack", "layers"),
        ));
        assert!(noise.holds(&now, Some(&base)), "the first wire stays");
        assert!(!landform.holds(&now, Some(&base)), "no new Landform wire");
        now.edges.push(edge(
            ("landform.landform", "height"),
            ("compose.layer_stack", "layers"),
        ));
        assert!(
            landform.holds(&now, Some(&base)),
            "a second wire of the same pair"
        );
    }

    #[test]
    fn param_is_compares_the_plain_value_of_any_node_of_the_type() {
        let c = parse(json!({"kind": "param_is", "type": "water.water_bodies",
            "param": "sea", "value": "custom"}))
        .expect("parses");
        assert_eq!(
            c.watched_params(),
            [("water.water_bodies".to_string(), "sea".to_string())]
        );
        let key = param_key("water.water_bodies", "sea");
        let mut now = facts();
        assert!(!c.holds(&now, None), "no node of the type");
        now.params
            .insert(key.clone(), vec![json!({"t": "Enum", "v": "world"})]);
        assert!(!c.holds(&now, None));
        now.params.insert(
            key,
            vec![
                json!({"t": "Enum", "v": "world"}),
                json!({"t": "Enum", "v": "custom"}),
            ],
        );
        assert!(c.holds(&now, None), "the second node has it");
        let num = Condition::ParamIs {
            key: None,
            type_id: "basic.noise".into(),
            param: "amplitude".into(),
            value: json!(300),
        };
        now.params.insert(
            param_key("basic.noise", "amplitude"),
            vec![json!({"t": "Float", "v": 300.0})],
        );
        assert!(num.holds(&now, None), "300 is 300.0");
    }

    #[test]
    fn ui_shown_reads_the_watched_targets() {
        let target = LessonTarget::Label {
            label: "Render".into(),
            role: Some("popover".into()),
            pane: None,
        };
        let shown = Condition::UiShown {
            target: target.clone(),
        };
        assert_eq!(shown.watched_targets(), std::slice::from_ref(&target));
        let mut now = facts();
        assert!(!shown.holds(&now, None));
        now.shown.insert(target.key());
        assert!(shown.holds(&now, None));
    }
}
