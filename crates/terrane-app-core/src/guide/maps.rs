//! The four types of map that a lesson makes (`assets/guide/map_types.json`, built into the
//! program): what each node of the lesson graph is for, which nodes the map can do without, and
//! which nodes it does not need at all. The lesson card, the node cards and the Node guide read
//! it.
//!
//! A type can stand in a graph two times, so each node of a map has a **key**. The template of
//! the map says which node has which key, in its document setting [`SETTING`]:
//!
//! ```json
//! "guide.graph": {"map": "topographic", "nodes": {"hills": 0, "range": 1},
//!                 "wires": [["hills.height", "range.base", 0]]}
//! ```
//!
//! `wires` are the wires of the template, so that "Use it again" can bring back a wire that
//! "Try without it" removed, also after the program was closed.
//!
//! [`MapGraph`] joins the two with an open graph. It plans the edits; the caller applies them.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::{Map, Value};
use terrane_core::graph::{Edge, GraphDoc, GraphOp, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params};

/// The built-in map types.
pub const MAPS_JSON: &str = include_str!("../../../../assets/guide/map_types.json");
/// The version of the format that this program reads.
pub const VERSION: u32 = 1;
/// The document setting with the keys of the nodes.
pub const SETTING: &str = "guide.graph";
/// The list parameter with the layers of a Color Layers node, and its switch.
const LAYERS: &str = "layers";
const VISIBLE: &str = "visible";
/// Its input with the masks of the layers, one slot for each layer.
const LAYER_MASKS: &str = "layer_masks";

/// Whether the map works without the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Needed,
    Optional,
}

impl Role {
    /// The word on the screen.
    pub fn word(self) -> &'static str {
        match self {
            Role::Needed => "Needed",
            Role::Optional => "Optional",
        }
    }
}

/// How to see the map without a node.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Without {
    /// Switch the node off.
    Bypass,
    /// Remove the wires that leave the node.
    Disconnect,
    /// Remove and add wires, each as `["<key>.<port>", "<key>.<port>"]`.
    Reconnect {
        remove: Vec<(String, String)>,
        add: Vec<(String, String)>,
    },
    /// Hide the layer of the Color Layers node of the map that has the mask of the node. It is
    /// this layer in the template (the first one is 1); the user can move it.
    HideLayer { layer: usize },
}

/// What can do the work of a node instead.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "use", rename_all = "snake_case")]
pub enum ChoiceUse {
    /// A node of another type.
    Node {
        #[serde(rename = "type")]
        type_id: String,
    },
    /// A setting of the node with this key.
    Setting { key: String, param: String },
    /// An output of the node with this key.
    Output { key: String, port: String },
}

/// One other choice for a node.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Choice {
    #[serde(flatten)]
    pub what: ChoiceUse,
    pub text: String,
}

/// One node of the lesson graph of a map.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MapNode {
    pub key: String,
    #[serde(rename = "type")]
    pub type_id: String,
    pub role: Role,
    /// What the node does for the map, in one or two sentences.
    pub why: String,
    #[serde(default)]
    pub without: Option<Without>,
    #[serde(default)]
    pub choices: Vec<Choice>,
}

impl MapNode {
    /// The word above the card of the node: Optional, or Other choice for a node that another
    /// one can replace. A node that is needed as it is has none.
    pub fn caption(&self) -> Option<&'static str> {
        match self.role {
            Role::Optional => Some(Role::Optional.word()),
            Role::Needed if !self.choices.is_empty() => Some("Other choice"),
            Role::Needed => None,
        }
    }
}

/// Why a node is not in the graph of a map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftOutKind {
    /// Another node of the map does the same.
    Overlap,
    NotNeeded,
    /// It makes the map worse.
    Harmful,
}

/// A node that a map does not use.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LeftOut {
    #[serde(rename = "type")]
    pub type_id: String,
    pub kind: LeftOutKind,
    pub why: String,
}

/// A titled frame of the template: the keys of its nodes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct FrameNodes {
    pub title: String,
    pub nodes: Vec<String>,
}

/// One type of map.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct MapType {
    /// The id of the graph type in the catalog.
    pub id: String,
    pub label: String,
    /// The name of its template.
    pub template: String,
    /// The id of its lesson.
    pub lesson: String,
    pub frames: Vec<FrameNodes>,
    pub nodes: Vec<MapNode>,
    pub left_out: Vec<LeftOut>,
}

/// All types of map.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Maps {
    pub version: u32,
    #[serde(rename = "graph_types")]
    pub types: Vec<MapType>,
}

/// What a map says about a node type (the block "In map types" of the Node guide).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InMap<'a> {
    Used(&'a MapNode),
    LeftOut(&'a LeftOut),
}

impl InMap<'_> {
    /// The word for its part: Needed, Optional or Not in this graph.
    pub fn word(&self) -> &'static str {
        match self {
            InMap::Used(n) => n.role.word(),
            InMap::LeftOut(_) => "Not in this graph",
        }
    }

    pub fn why(&self) -> &str {
        match self {
            InMap::Used(n) => &n.why,
            InMap::LeftOut(l) => &l.why,
        }
    }
}

impl Maps {
    /// Parse the map types.
    pub fn parse(json: &str) -> Result<Maps, String> {
        let m: Maps = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if m.version != VERSION {
            return Err(format!(
                "map types version {}; this program reads {VERSION}",
                m.version
            ));
        }
        Ok(m)
    }

    /// The built-in map types, parsed once (the test `the_map_types_parse` keeps a file that
    /// does not parse from shipping).
    pub fn builtin() -> &'static Maps {
        static TABLE: OnceLock<Maps> = OnceLock::new();
        TABLE.get_or_init(|| Maps::parse(MAPS_JSON).unwrap_or_default())
    }

    /// The map type with this id.
    pub fn get(&self, id: &str) -> Option<&MapType> {
        self.types.iter().find(|t| t.id == id)
    }

    /// The map type that this lesson makes.
    pub fn of_lesson(&self, lesson: &str) -> Option<&MapType> {
        self.types.iter().find(|t| t.lesson == lesson)
    }

    /// What each map type says about a node type, in the order of the maps. A type that stands
    /// two times in a map has two entries there.
    pub fn about(&self, type_id: &str) -> Vec<(&MapType, InMap<'_>)> {
        let mut out = Vec::new();
        for t in &self.types {
            let used = t.nodes.iter().filter(|n| n.type_id == type_id);
            out.extend(used.map(|n| (t, InMap::Used(n))));
            let left = t.left_out.iter().filter(|l| l.type_id == type_id);
            out.extend(left.map(|l| (t, InMap::LeftOut(l))));
        }
        out
    }
}

/// The key of each node of the document (empty when it does not come from a map template).
pub fn keys(settings: &Map<String, Value>) -> BTreeMap<String, NodeId> {
    let nodes = settings.get(SETTING).and_then(|s| s.get("nodes"));
    nodes
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, id)| Some((k.clone(), NodeId(id.as_u64()?))))
        .collect()
}

/// The key of each node that the graph has. When the user deleted the node of a key and made a new
/// one of the same type, this new node has the key: a lesson can go on with it.
pub fn live_keys(graph: &GraphDoc, settings: &Map<String, Value>) -> BTreeMap<String, NodeId> {
    let all = keys(settings);
    let id = settings.get(SETTING).and_then(|s| s.get("map")?.as_str());
    let map = id.and_then(|id| Maps::builtin().get(id));
    let (mut live, lost): (BTreeMap<_, _>, BTreeMap<_, _>) = all
        .into_iter()
        .partition(|(_, id)| graph.nodes.contains_key(id));
    for (key, _) in lost {
        let node = map.and_then(|m| m.nodes.iter().find(|n| n.key == key));
        let free = node.and_then(|n| {
            let mut of_type = graph.nodes.iter().filter(|(_, g)| g.type_id == n.type_id);
            of_type.find(|(id, _)| !live.values().any(|used| used == *id))
        });
        if let Some((id, _)) = free {
            live.insert(key, *id);
        }
    }
    live
}

/// The wires of the template that the document came from.
fn template_wires(settings: &Map<String, Value>, keys: &BTreeMap<String, NodeId>) -> Vec<Edge> {
    let wires = settings.get(SETTING).and_then(|s| s.get("wires"));
    let wire = |w: &Value| {
        Some(Edge {
            from: port_ref(keys, w.get(0)?.as_str()?)?,
            to: port_ref(keys, w.get(1)?.as_str()?)?,
            slot: u32::try_from(w.get(2)?.as_u64()?).ok()?,
        })
    };
    wires
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(wire)
        .collect()
}

/// `"<key>.<port>"` as a port of the graph.
fn port_ref(keys: &BTreeMap<String, NodeId>, text: &str) -> Option<PortRef> {
    let (key, port) = text.split_once('.')?;
    Some(PortRef::new(*keys.get(key)?, port))
}

/// A map type and the open graph that was made from its template.
#[derive(Clone, Debug)]
pub struct MapGraph<'a> {
    pub map: &'a MapType,
    graph: &'a GraphDoc,
    keys: BTreeMap<String, NodeId>,
    wires: Vec<Edge>,
}

impl<'a> MapGraph<'a> {
    /// The open graph, when it was made from the template of `map`.
    pub fn open(
        map: &'a MapType,
        graph: &'a GraphDoc,
        settings: &Map<String, Value>,
    ) -> Option<Self> {
        let id = settings.get(SETTING)?.get("map")?.as_str()?;
        (id == map.id).then(|| Self::new(map, graph, settings))
    }

    /// The open graph as a graph of `map`.
    pub fn new(map: &'a MapType, graph: &'a GraphDoc, settings: &Map<String, Value>) -> Self {
        let keys = live_keys(graph, settings);
        let wires = template_wires(settings, &keys);
        Self {
            map,
            graph,
            keys,
            wires,
        }
    }

    /// The node with this key, when the graph still has it.
    pub fn node(&self, key: &str) -> Option<NodeId> {
        self.keys.get(key).copied()
    }

    /// The map works without this node at the moment: it is off, not connected or hidden.
    pub fn is_out(&self, n: &MapNode) -> bool {
        let Some(id) = self.node(&n.key) else {
            return false;
        };
        match &n.without {
            None => false,
            Some(Without::Bypass) => self.graph.nodes[&id].bypass,
            Some(Without::Disconnect) => self.template_wires_of(id).all(|w| self.find(w).is_none()),
            Some(Without::Reconnect { remove, .. }) => {
                self.pairs(remove).iter().all(|w| self.find(w).is_none())
            }
            Some(Without::HideLayer { .. }) => self.layer(id).is_some_and(|l| !l.visible),
        }
    }

    /// The edits that take the node out of the map, or that bring it back when it is out.
    /// `None` when there is nothing to change (the user deleted a part of the graph).
    ///
    /// No [`crate::wiring::clean_up`] here: the empty place stays, because the second click puts
    /// the same wire back into it.
    pub fn toggle(&self, n: &MapNode) -> Option<Vec<GraphOp>> {
        let id = self.node(&n.key)?;
        let out = self.is_out(n);
        let ops = match n.without.as_ref()? {
            Without::Bypass => vec![GraphOp::SetBypass {
                node: id,
                bypass: !out,
            }],
            Without::Disconnect if out => {
                let back = self.template_wires_of(id).cloned().collect();
                self.connect(back, &[])?
            }
            Without::Disconnect => {
                // a wire that the user made to a node of their own stays
                let leave = self.template_wires_of(id).filter_map(|w| self.find(w));
                leave.map(GraphOp::Disconnect).collect()
            }
            Without::Reconnect { remove, add } => {
                let (take, give) = if out { (add, remove) } else { (remove, add) };
                let gone: Vec<Edge> = self
                    .pairs(take)
                    .iter()
                    .filter_map(|w| self.find(w))
                    .collect();
                let new = self.connect(self.pairs(give), &gone)?;
                let old = gone.into_iter().map(GraphOp::Disconnect);
                old.chain(new).collect()
            }
            Without::HideLayer { .. } => {
                let mut l = self.layer(id)?;
                l.list
                    .get_mut(l.index)?
                    .set(VISIBLE, ParamValue::Bool(!l.visible));
                vec![GraphOp::SetParam {
                    node: l.node,
                    param: LAYERS.into(),
                    value: Some(ParamValue::List(l.list)),
                }]
            }
        };
        (!ops.is_empty()).then_some(ops)
    }

    /// The wires of a list of pairs; one that is in the template has its slot from there.
    fn pairs(&self, list: &[(String, String)]) -> Vec<Edge> {
        let wire = |(from, to): &(String, String)| {
            let (from, to) = (port_ref(&self.keys, from)?, port_ref(&self.keys, to)?);
            let known = self.wires.iter().find(|e| e.from == from && e.to == to);
            let slot = known.map_or(0, |e| e.slot);
            Some(Edge { from, to, slot })
        };
        list.iter().filter_map(wire).collect()
    }

    /// The wire of the graph with these ends.
    fn find(&self, wire: &Edge) -> Option<Edge> {
        let same = |e: &&Edge| e.from == wire.from && e.to == wire.to;
        self.graph.edges.iter().find(same).cloned()
    }

    /// Connect these wires after the wires `gone` are gone; an input that another wire has taken
    /// since stays as it is. `None` when a wire would go to a node that the user replaced with
    /// another type: its ports are not known.
    fn connect(&self, wires: Vec<Edge>, gone: &[Edge]) -> Option<Vec<GraphOp>> {
        let known = |w: &Edge| self.is_own_type(w.from.node) && self.is_own_type(w.to.node);
        if !wires.iter().all(known) {
            return None;
        }
        let here = wires.into_iter().map(|w| self.in_its_layer(w));
        let wires: Vec<Edge> = here.collect::<Option<_>>()?;
        let taken = |w: &Edge| {
            let mut edges = self.graph.edges.iter().filter(|e| !gone.contains(e));
            edges.any(|e| e.to == w.to && e.slot == w.slot && e.from != w.from)
        };
        let new = |w: &Edge| self.find(w).is_none() && !taken(w);
        let new = wires.into_iter().filter(new);
        Some(new.map(GraphOp::Connect).collect())
    }

    /// A wire of the template to a layer, in the place that the layer has now: when the user
    /// deletes or moves a layer, the others get new numbers. `None` when the layer is gone.
    fn in_its_layer(&self, w: Edge) -> Option<Edge> {
        match w.to.port.as_str() {
            LAYER_MASKS => {
                let color =
                    |e: &&Edge| e.to.node == w.to.node && e.to.port == LAYERS && e.slot == w.slot;
                let slot = self.find(self.wires.iter().find(color)?)?.slot;
                Some(Edge { slot, ..w })
            }
            LAYERS => {
                let list = self.graph.nodes.get(&w.to.node)?.params.get(LAYERS);
                let there = matches!(list, Some(ParamValue::List(l)) if l.len() > w.slot as usize);
                there.then_some(w)
            }
            _ => Some(w),
        }
    }

    /// The node has the type that the map gives to its key.
    fn is_own_type(&self, id: NodeId) -> bool {
        let key = self.keys.iter().find(|(_, k)| **k == id).map(|(k, _)| k);
        let node = key.and_then(|k| self.map.nodes.iter().find(|n| &n.key == k));
        node.is_some_and(|n| n.type_id == self.graph.nodes[&id].type_id)
    }

    /// The wires of the template that leave the node.
    fn template_wires_of(&self, id: NodeId) -> impl Iterator<Item = &Edge> {
        self.wires.iter().filter(move |e| e.from.node == id)
    }

    /// The layer that has the mask of the node `mask`. The inspector moves the wires together
    /// with the layers, so the wire says which layer it is now.
    fn layer(&self, mask: NodeId) -> Option<Layer> {
        let node = self.node(LAYERS)?;
        let mut masks = self
            .template_wires_of(mask)
            .filter(|w| w.to.node == node && w.to.port == LAYER_MASKS);
        let index = usize::try_from(self.find(masks.next()?)?.slot).ok()?;
        let ParamValue::List(list) = self.graph.nodes[&node].params.get(LAYERS)? else {
            return None;
        };
        let visible = !matches!(list.get(index)?.get(VISIBLE), Some(ParamValue::Bool(false)));
        Some(Layer {
            node,
            list: list.clone(),
            index,
            visible,
        })
    }
}

/// A layer of the Color Layers node of a map.
struct Layer {
    node: NodeId,
    list: Vec<Params>,
    index: usize,
    visible: bool,
}

#[cfg(test)]
mod tests;
