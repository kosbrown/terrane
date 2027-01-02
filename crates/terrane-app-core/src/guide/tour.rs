//! The tour of all nodes: one step for each node type, in 13 chapters, in one project that has
//! every node (`assets/tour/`).
//!
//! `assets/tour/all-nodes.tour.json` gives the order: the chapters with their node types. The
//! role of a node in the project is its note there, and its texts are its guide page
//! ([`super::pages`]). [`TourPlace`] is the place of the user, kept in the prefs:
//! `prefs.extra["tour"] = {"version": 1, "seen": [type ids], "last": type id, "file": path}`.
//! It is not a lesson progress, because a lesson has one step as its place and no list of the
//! steps that the user saw.
//!
//! The tour runs in the step engine of the lessons as one generated lesson ([`Tour::lesson`])
//! with a step for each node, so Back and Next also cross the border of a chapter.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use terrane_core::data::PortKind;
use terrane_core::graph::{GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::registry::Registry;

use super::catalog::Catalog;
use super::find::score_node;
use crate::tutorial::condition::Condition;
use crate::tutorial::lesson::{Lesson, LessonTarget, Step};

/// The title of the tour: its row in the Tutorials window and the name of its project.
pub const TITLE: &str = "Tour of all nodes";
/// The sentences under the title.
pub const SUMMARY: [&str; 2] = ["See every node in one graph.", "Start at any chapter."];
/// The id of the generated lesson, and the lesson id that starts the tour.
pub const LESSON_ID: &str = "tour";
/// The key in the prefs.
pub const PREF_KEY: &str = "tour";
/// The version of the prefs value.
const PREF_VERSION: u32 = 1;

const FILE: &str = include_str!("../../../../assets/tour/all-nodes.tour.json");

/// One chapter: a title and its node types.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chapter {
    pub title: String,
    pub nodes: Vec<String>,
}

/// Where the camera goes with "Go closer".
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Closer {
    /// The point to look at: east and north from the corner of the world, and the height, in
    /// metres.
    pub at: [f64; 3],
    /// How much ground the view shows from its bottom to its top, in metres.
    pub height: f64,
}

/// The tour.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tour {
    pub version: u32,
    /// The file name of the project, next to the tour file.
    pub project: String,
    pub chapters: Vec<Chapter>,
    /// The nodes with small shapes, which you see only from near.
    pub closer: BTreeMap<String, Closer>,
    /// The output that the view shows, for a node whose main output looks the same before and
    /// after it: Climate passes the height on, and its map has the rain.
    pub show: BTreeMap<String, String>,
    /// The output that the view shows after a try value, for a node whose try values work only on
    /// another output than the one of the step: the key of Mask Set Split sets its Selected output.
    #[serde(default)]
    pub try_show: BTreeMap<String, String>,
    /// The node whose ground the view shows under the lines or points of a node. Without an
    /// entry it is the height that comes into the node.
    pub ground: BTreeMap<String, String>,
}

impl Tour {
    /// Parse a tour file.
    pub fn parse(json: &str) -> Result<Tour, String> {
        serde_json::from_str(json).map_err(|e| format!("not a tour: {e}"))
    }

    /// The tour of the program (empty if its file is not correct; a test reads it).
    pub fn builtin() -> &'static Tour {
        static TOUR: OnceLock<Tour> = OnceLock::new();
        TOUR.get_or_init(|| {
            Tour::parse(FILE).unwrap_or_else(|_| Tour {
                version: 0,
                project: String::new(),
                chapters: Vec::new(),
                closer: BTreeMap::new(),
                show: BTreeMap::new(),
                try_show: BTreeMap::new(),
                ground: BTreeMap::new(),
            })
        })
    }

    /// The tour without the node types that `reg` does not have, and without empty chapters.
    pub fn for_registry(&self, reg: &Registry) -> Tour {
        let mut t = self.clone();
        for c in &mut t.chapters {
            c.nodes.retain(|n| reg.spec(n).is_some());
        }
        t.chapters.retain(|c| !c.nodes.is_empty());
        t
    }

    /// The node types in the order of the tour.
    pub fn nodes(&self) -> impl Iterator<Item = &str> {
        self.chapters
            .iter()
            .flat_map(|c| &c.nodes)
            .map(|n| n.as_str())
    }

    /// The number of nodes.
    pub fn len(&self) -> usize {
        self.chapters.iter().map(|c| c.nodes.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The step of a node type.
    pub fn index_of(&self, type_id: &str) -> Option<usize> {
        self.nodes().position(|n| n == type_id)
    }

    /// The output that the view shows for the node `id`: the one of [`Tour::show`], else the main
    /// output. `None` for a node without an output.
    pub fn output_of(&self, graph: &GraphDoc, reg: &Registry, id: NodeId) -> Option<PortRef> {
        let type_id = &graph.nodes.get(&id)?.type_id;
        let own = self.show.get(type_id).map(String::as_str);
        let port = own.or_else(|| crate::engine_bridge::output_of(graph, reg, id))?;
        Some(PortRef::new(id, port))
    }

    /// The output that the view shows after a try value of the node `id`: the one of
    /// [`Tour::try_show`], else the output of the step.
    pub fn output_of_try(&self, graph: &GraphDoc, reg: &Registry, id: NodeId) -> Option<PortRef> {
        match self.try_show.get(&graph.nodes.get(&id)?.type_id) {
            Some(port) => Some(PortRef::new(id, port.as_str())),
            None => self.output_of(graph, reg, id),
        }
    }

    /// The height to draw the output `port` of the node `id` on. `None` for an output that is no
    /// line and no point, because the view shows it alone.
    pub fn ground_of(
        &self,
        graph: &GraphDoc,
        reg: &Registry,
        id: NodeId,
        port: &PortRef,
    ) -> Option<PortRef> {
        if !matches!(
            kind_of(graph, reg, port)?,
            PortKind::Path | PortKind::Points
        ) {
            return None;
        }
        let own = self.ground.get(&graph.nodes.get(&id)?.type_id);
        let ground = match own.and_then(|t| node_of(graph, t)) {
            Some((g, _)) => self.output_of(graph, reg, g),
            None => before(graph, reg, id),
        };
        ground.filter(|g| kind_of(graph, reg, g) == Some(PortKind::Height))
    }

    /// The step of the first node of a chapter.
    pub fn first_of(&self, chapter: usize) -> usize {
        self.chapters
            .iter()
            .take(chapter)
            .map(|c| c.nodes.len())
            .sum()
    }

    /// The chapter of a step.
    pub fn chapter_of(&self, index: usize) -> usize {
        let mut end = 0;
        let after = self.chapters.iter().position(|c| {
            end += c.nodes.len();
            index < end
        });
        after.unwrap_or(self.chapters.len().saturating_sub(1))
    }

    /// The first step of the next chapter; `None` in the last chapter.
    pub fn next_chapter(&self, index: usize) -> Option<usize> {
        let next = self.chapter_of(index) + 1;
        (next < self.chapters.len()).then(|| self.first_of(next))
    }

    /// The types of a chapter whose name matches `query` as in the Node guide. An empty query
    /// matches each one.
    pub fn find<'a>(&'a self, chapter: &'a Chapter, reg: &Registry, query: &str) -> Vec<&'a str> {
        let q = query.trim();
        let found = |s| score_node(Catalog::builtin(), s, q).is_some();
        let fits = |t: &&str| q.is_empty() || reg.spec(t).is_some_and(found);
        chapter
            .nodes
            .iter()
            .map(|n| n.as_str())
            .filter(fits)
            .collect()
    }

    /// The lesson of the tour: one step without a condition for each node. The body is the
    /// help of the node, for screen readers; the card shows the guide page.
    pub fn lesson(&self, reg: &Registry) -> Lesson {
        let step = |type_id: &str| {
            let spec = reg.spec(type_id);
            Step {
                id: type_id.to_string(),
                title: spec.map_or(type_id, |s| s.label).to_string(),
                body: spec.map(|s| s.help.to_string()).into_iter().collect(),
                target: Some(LessonTarget::NodeType {
                    node_type: type_id.to_string(),
                    key: None,
                    port: None,
                }),
                look_for: None,
                done_when: Condition::Manual,
                skip_if: None,
                checkpoint: false,
                button: None,
            }
        };
        Lesson {
            id: LESSON_ID.into(),
            version: self.version,
            title: TITLE.into(),
            minutes: 0,
            summary: SUMMARY.map(String::from).to_vec(),
            steps: self.nodes().map(step).collect(),
        }
    }
}

/// The place of the user in the tour.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TourPlace {
    #[serde(default)]
    pub version: u32,
    /// The node types that the user saw, in the order of seeing them.
    #[serde(default)]
    pub seen: Vec<String>,
    /// The node type that was shown last.
    #[serde(default)]
    pub last: Option<String>,
    /// Where the user saved the project of the tour (`None`: the tour opens a new copy).
    #[serde(default)]
    pub file: Option<PathBuf>,
}

impl TourPlace {
    /// Read from the extra keys of the prefs. A value that is missing, not correct or of a
    /// later version is an empty place.
    pub fn from_prefs(extra: &Map<String, Value>) -> Self {
        extra
            .get(PREF_KEY)
            .and_then(|v| serde_json::from_value::<TourPlace>(v.clone()).ok())
            .filter(|p| p.version == PREF_VERSION)
            .unwrap_or_default()
    }

    /// Write into the extra keys of the prefs.
    pub fn write(&self, extra: &mut Map<String, Value>) {
        let value = TourPlace {
            version: PREF_VERSION,
            ..self.clone()
        };
        let value = serde_json::to_value(value).unwrap_or(Value::Null);
        extra.insert(PREF_KEY.into(), value);
    }

    /// The step of `type_id` is shown. True when the place changed.
    pub fn show(&mut self, type_id: &str) -> bool {
        let new = !self.has_seen(type_id);
        if new {
            self.seen.push(type_id.to_string());
        }
        let moved = self.last.as_deref() != Some(type_id);
        self.last = Some(type_id.to_string());
        new || moved
    }

    pub fn has_seen(&self, type_id: &str) -> bool {
        self.seen.iter().any(|s| s == type_id)
    }

    /// How many of `nodes` the user saw. A type that the program no longer has does not count.
    pub fn seen_of<'a>(&self, nodes: impl IntoIterator<Item = &'a str>) -> usize {
        nodes.into_iter().filter(|n| self.has_seen(n)).count()
    }

    /// The user saw every node.
    pub fn is_done(&self, tour: &Tour) -> bool {
        self.seen_of(tour.nodes()) == tour.len()
    }

    /// The step to go on at: the node shown last, else the first node not seen. A tour that is
    /// done starts again.
    pub fn resume(&self, tour: &Tour) -> usize {
        if self.is_done(tour) {
            return 0;
        }
        let last = self.last.as_deref().and_then(|t| tour.index_of(t));
        last.or_else(|| tour.nodes().position(|n| !self.has_seen(n)))
            .unwrap_or(0)
    }

    /// The step where a chapter starts: its first node not seen, else its first node.
    pub fn start_of(&self, tour: &Tour, chapter: usize) -> usize {
        let new = |c: &Chapter| c.nodes.iter().position(|n| !self.has_seen(n));
        tour.first_of(chapter) + tour.chapters.get(chapter).and_then(new).unwrap_or(0)
    }
}

/// "18 of 107 nodes seen".
pub fn seen_text(seen: usize, of: usize) -> String {
    format!("{seen} of {of} nodes seen")
}

/// The node of a type that the tour shows: the one with the lowest id, as in the lessons.
pub fn node_of<'a>(graph: &'a GraphDoc, type_id: &str) -> Option<(NodeId, &'a NodeDoc)> {
    let found = graph.nodes.iter().find(|(_, n)| n.type_id == type_id);
    found.map(|(id, n)| (*id, n))
}

/// What the view shows for "Before": the output behind the main input of `node`. The main input
/// is the one that the node changes; a node without one uses its first input that has a wire.
/// `None` for a node without a wire that comes in.
pub fn before(graph: &GraphDoc, reg: &Registry, node: NodeId) -> Option<PortRef> {
    let spec = reg.spec(&graph.nodes.get(&node)?.type_id)?;
    let wires = graph.incoming(node);
    let from = |input: &str| {
        let wire = wires.iter().find(|e| e.to.port == input);
        wire.map(|e| e.from.clone())
    };
    let main = spec.primary.and_then(|(input, _)| from(input));
    main.or_else(|| spec.inputs.iter().find_map(|i| from(i.id)))
}

/// The kind of an output of the graph.
fn kind_of(graph: &GraphDoc, reg: &Registry, port: &PortRef) -> Option<PortKind> {
    let spec = reg.spec(&graph.nodes.get(&port.node)?.type_id)?;
    spec.outputs
        .iter()
        .find(|o| o.id == port.port)
        .map(|o| o.kind)
}

/// Whether the view shows `port` without a color: each height, because the color of another node
/// would hide what this node does.
pub fn is_plain(graph: &GraphDoc, reg: &Registry, port: &PortRef) -> bool {
    kind_of(graph, reg, port) == Some(PortKind::Height)
}

/// The folder of the tour: `$TERRANE_ASSETS/tour`, else the first `assets/tour` above the
/// program or the working folder.
pub fn find_dir() -> Option<PathBuf> {
    if let Some(a) = std::env::var_os("TERRANE_ASSETS") {
        let d = PathBuf::from(a).join("tour");
        return d.is_dir().then_some(d);
    }
    let starts = [std::env::current_exe().ok(), std::env::current_dir().ok()];
    starts.into_iter().flatten().find_map(|s| dir_above(&s))
}

fn dir_above(start: &Path) -> Option<PathBuf> {
    start.ancestors().find_map(|a| {
        let d = a.join("assets").join("tour");
        d.is_dir().then_some(d)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeMap as Counts;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    fn small() -> Tour {
        Tour::parse(
            r#"{"version": 1, "project": "p", "closer": {}, "show": {}, "ground": {}, "chapters": [
                {"title": "One", "nodes": ["basic.noise", "basic.blur"]},
                {"title": "Two", "nodes": ["basic.clamp"]},
                {"title": "Three", "nodes": ["basic.output", "basic.switch"]}]}"#,
        )
        .unwrap()
    }

    /// A new node type needs a step in the tour: this test names each type without one.
    #[test]
    fn every_registered_node_is_in_the_tour_once() {
        let reg = registry();
        let tour = Tour::parse(FILE).unwrap();
        let mut count: Counts<&str, usize> = Counts::new();
        for n in tour.nodes() {
            *count.entry(n).or_default() += 1;
        }
        let mut errors = Vec::new();
        for n in reg.iter() {
            let id = n.spec().type_id;
            match count.remove(id) {
                Some(1) => {}
                Some(n) => errors.push(format!("{id}: {n} times in the tour")),
                None => errors.push(format!(
                    "{id}: this node type is in no chapter of assets/tour/all-nodes.tour.json"
                )),
            }
        }
        errors.extend(count.keys().map(|id| format!("{id}: not a node type")));
        assert!(errors.is_empty(), "{}", errors.join("\n"));
        assert_eq!(tour.chapters.len(), 14);
        assert_eq!(tour.for_registry(&reg), tour);
    }

    #[test]
    fn the_steps_go_through_the_chapters() {
        let t = small();
        assert_eq!(t.len(), 5);
        let chapters: Vec<usize> = (0..6).map(|i| t.chapter_of(i)).collect();
        assert_eq!(chapters, [0, 0, 1, 2, 2, 2]);
        assert_eq!((t.first_of(0), t.first_of(1), t.first_of(2)), (0, 2, 3));
        assert_eq!((t.next_chapter(1), t.next_chapter(2)), (Some(2), Some(3)));
        assert_eq!(t.next_chapter(3), None);
        let lesson = t.lesson(&registry());
        assert_eq!(lesson.steps.len(), 5);
        assert_eq!(lesson.steps[1].title, "Blur");
        assert_eq!(lesson.step_index("basic.clamp"), Some(2));
    }

    #[test]
    fn a_type_that_the_program_does_not_have_is_left_out() {
        let mut t = small();
        t.chapters[1].nodes = vec!["demo.gone".into()];
        let t = t.for_registry(&registry());
        assert_eq!(t.chapters.len(), 2);
        assert_eq!(t.len(), 4);
    }

    #[test]
    fn the_search_uses_the_words_of_the_node_guide() {
        let t = small();
        let reg = registry();
        assert_eq!(t.find(&t.chapters[0], &reg, " BLUR "), ["basic.blur"]);
        assert_eq!(
            t.find(&t.chapters[0], &reg, ""),
            ["basic.noise", "basic.blur"]
        );
        assert!(t.find(&t.chapters[1], &reg, "blur").is_empty());
    }

    #[test]
    fn the_place_goes_through_the_prefs_and_resumes() {
        let t = small();
        let mut p = TourPlace::default();
        assert_eq!(p.resume(&t), 0);
        assert!(p.show("basic.blur"));
        assert!(!p.show("basic.blur"), "nothing new");
        assert!(p.show("basic.output"));
        assert!(p.show("basic.blur"), "back to a node that was seen");
        assert_eq!(p.seen_of(t.nodes()), 2);
        assert_eq!(
            seen_text(p.seen_of(t.nodes()), t.len()),
            "2 of 5 nodes seen"
        );
        assert_eq!(p.resume(&t), 1);
        p.file = Some("/a/tour.terrane".into());
        let mut extra = Map::new();
        p.write(&mut extra);
        let q = TourPlace::from_prefs(&extra);
        assert_eq!((&q.seen, &q.last, &q.file), (&p.seen, &p.last, &p.file));
        assert_eq!(q.version, 1);
        extra[PREF_KEY]["version"] = json!(2);
        assert_eq!(TourPlace::from_prefs(&extra), TourPlace::default());
        extra.insert(PREF_KEY.into(), json!("broken"));
        assert_eq!(TourPlace::from_prefs(&extra), TourPlace::default());
    }

    #[test]
    fn a_node_type_that_is_gone_or_new_does_not_stop_the_tour() {
        let t = small();
        let mut p = TourPlace::default();
        p.show("basic.noise");
        p.show("demo.gone");
        assert_eq!(p.seen_of(t.nodes()), 1);
        assert_eq!(p.resume(&t), 1, "the first node not seen");
        for n in t.nodes() {
            p.show(n);
        }
        assert!(p.is_done(&t));
        assert_eq!(p.resume(&t), 0, "start again");
        let mut newer = t.clone();
        newer.chapters[1].nodes.push("basic.remap".into());
        assert!(!p.is_done(&newer));
        assert_eq!(p.start_of(&newer, 1), 3, "the new node");
        assert_eq!(
            p.start_of(&newer, 0),
            0,
            "a chapter that is done starts at its start"
        );
    }

    #[test]
    fn before_is_the_output_behind_the_main_input() {
        let reg = registry();
        let mut g = GraphDoc::new();
        let noise = g.add_node(NodeDoc::new("basic.noise"));
        let blur = g.add_node(NodeDoc::new("basic.blur"));
        assert_eq!(before(&g, &reg, blur), None);
        g.connect(terrane_core::graph::Edge {
            from: PortRef::new(noise, "height"),
            to: PortRef::new(blur, "height"),
            slot: 0,
        })
        .unwrap();
        assert_eq!(before(&g, &reg, blur), Some(PortRef::new(noise, "height")));
        assert_eq!(before(&g, &reg, noise), None);
    }
}
