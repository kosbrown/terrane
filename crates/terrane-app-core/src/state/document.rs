//! The open document: the project, its file, the user palettes made in this session and an
//! edit counter. Owner: A1.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use terrane_color::Library;
use terrane_core::graph::{GraphSnapshot, NodeId};
use terrane_core::project::format::Project;

/// Prefix of the document settings that hold view state rather than content: the viewport keeps
/// its camera and view mode there without an edit (`viewport.camera`, `viewport.view`), so they
/// do not count when the content is compared with the saved state.
pub const VIEW_STATE_PREFIX: &str = "viewport.";

/// One document per window (plan 4).
#[derive(Clone, Debug)]
pub struct Document {
    pub project: Project,
    /// The file it was opened from or last saved to; `None` until the first save.
    pub path: Option<PathBuf>,
    /// User palettes added in this session (`ActionResult::Palette`). The Colors panel (A10)
    /// stores them under `$XDG_DATA_HOME/terrane/palettes/`.
    pub palettes: Library,
    revision: u64,
    saved_revision: u64,
    /// [`Document::content_fingerprint`] of the state last loaded or saved; `None` after
    /// [`Document::mark_dirty`] (a recovered autosave differs from its file).
    saved_fingerprint: Option<Value>,
    /// Whether the content equals the saved state again (an undo back to it, HIG item 1).
    matches_saved: bool,
}

impl Default for Document {
    fn default() -> Self {
        Self::new("Untitled")
    }
}

impl Document {
    /// A new, empty, unsaved document.
    pub fn new(name: &str) -> Self {
        Self::from_project(Project::new(name), None)
    }

    /// A document for a loaded project (clean).
    pub fn from_project(project: Project, path: Option<PathBuf>) -> Self {
        let mut doc = Self {
            project,
            path,
            palettes: Library::new(),
            revision: 0,
            saved_revision: 0,
            saved_fingerprint: None,
            matches_saved: true,
        };
        doc.saved_fingerprint = Some(doc.content_fingerprint());
        doc
    }

    /// Edit counter: +1 on every applied edit (also on undo and redo).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Called by every applied edit. Compares the content with the saved state, so that an
    /// undo back to it clears the unsaved mark.
    pub(crate) fn touch(&mut self) {
        self.revision += 1;
        self.matches_saved = self
            .saved_fingerprint
            .as_ref()
            .is_some_and(|saved| *saved == self.content_fingerprint());
    }

    /// Unsaved changes (the dot in the title bar): the content differs from the state last
    /// loaded or saved.
    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision && !self.matches_saved
    }

    /// Mark the current state as saved (to `path`, if given).
    pub fn mark_saved(&mut self, path: Option<&Path>) {
        self.saved_revision = self.revision;
        self.saved_fingerprint = Some(self.content_fingerprint());
        self.matches_saved = true;
        if let Some(p) = path {
            self.path = Some(p.to_path_buf());
        }
    }

    /// Mark the document as changed without an edit (a recovered autosave): it stays unsaved
    /// until saved, whatever is undone.
    pub fn mark_dirty(&mut self) {
        self.revision += 1;
        self.saved_fingerprint = None;
        self.matches_saved = false;
    }

    /// The name shown in the title bar.
    pub fn name(&self) -> &str {
        &self.project.name
    }

    /// `<name> - Terrane` with a dot before the name when there are unsaved changes (plan 4).
    pub fn window_title(&self) -> String {
        let dot = if self.is_dirty() { "\u{2022} " } else { "" };
        format!("{dot}{} - Terrane", self.project.name)
    }

    /// A snapshot of the graph for the evaluator.
    pub fn snapshot(&self) -> GraphSnapshot {
        GraphSnapshot::new(self.project.graph.clone(), self.revision)
    }

    /// True if the node exists.
    pub fn has_node(&self, id: NodeId) -> bool {
        self.project.graph.nodes.contains_key(&id)
    }

    /// [`Document::fingerprint`] without the view state (settings under [`VIEW_STATE_PREFIX`]):
    /// what decides whether there are unsaved changes.
    pub fn content_fingerprint(&self) -> Value {
        let mut f = self.fingerprint();
        if let Some(Value::Object(settings)) = f.get_mut("settings") {
            settings.retain(|k, _| !k.starts_with(VIEW_STATE_PREFIX));
        }
        f
    }

    /// What an undo must restore, as JSON: name, world, nodes, the set of edges, settings,
    /// resources by id, name and content hash, and the user palettes. Counters (next node id,
    /// resource revisions, the edit counter) are left out: they only grow.
    pub fn fingerprint(&self) -> Value {
        let p = &self.project;
        let mut edges: Vec<Value> = p
            .graph
            .edges
            .iter()
            .map(|e| serde_json::to_value(e).unwrap_or(Value::Null))
            .collect();
        edges.sort_by_key(|v| v.to_string());
        let resources: Vec<Value> = p
            .resources
            .metas()
            .map(|m| json!([m.id.0, m.name, m.hash]))
            .collect();
        let mut palettes: Vec<Value> = self
            .palettes
            .palettes()
            .iter()
            .map(|x| serde_json::to_value(x).unwrap_or(Value::Null))
            .collect();
        palettes.sort_by_key(|v| v.to_string());
        json!({
            "name": p.name,
            "world": serde_json::to_value(&p.world).unwrap_or(Value::Null),
            "nodes": serde_json::to_value(&p.graph.nodes).unwrap_or(Value::Null),
            "edges": edges,
            "settings": Value::Object(p.settings.clone()),
            "resources": resources,
            "palettes": palettes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::NodeDoc;

    #[test]
    fn dirty_title_and_snapshot() {
        let mut d = Document::new("Valley");
        assert!(!d.is_dirty());
        assert_eq!(d.window_title(), "Valley - Terrane");
        let id = d.project.graph.add_node(NodeDoc::new("x.y"));
        d.touch();
        assert!(d.is_dirty() && d.has_node(id));
        assert_eq!(d.window_title(), "\u{2022} Valley - Terrane");
        assert_eq!(d.snapshot().revision(), 1);
        d.mark_saved(Some(Path::new("/tmp/v.terrane")));
        assert!(!d.is_dirty());
        assert_eq!(d.path.as_deref(), Some(Path::new("/tmp/v.terrane")));
        d.mark_dirty();
        assert!(d.is_dirty());
        assert_eq!(d.name(), "Valley");
        assert_eq!(Document::default().name(), "Untitled");
    }

    #[test]
    fn an_undo_back_to_the_saved_state_clears_the_unsaved_mark() {
        let mut d = Document::new("Valley");
        let id = d.project.graph.add_node(NodeDoc::new("x.y"));
        d.touch();
        assert!(d.is_dirty());
        d.project.graph.nodes.remove(&id);
        d.touch();
        assert!(!d.is_dirty(), "back to the loaded state");
        assert_eq!(d.window_title(), "Valley - Terrane");
        let id = d.project.graph.add_node(NodeDoc::new("x.y"));
        d.touch();
        d.mark_saved(None);
        d.project.graph.nodes.remove(&id);
        d.touch();
        assert!(d.is_dirty(), "the saved state has the node");
        d.mark_dirty();
        d.project.graph.add_node(NodeDoc::new("x.y"));
        d.touch();
        assert!(d.is_dirty(), "a recovered document stays unsaved");
    }

    #[test]
    fn the_viewports_camera_is_not_content() {
        let mut d = Document::new("Valley");
        let id = d.project.graph.add_node(NodeDoc::new("x.y"));
        d.touch();
        // the viewport stores its camera without an edit
        d.project.settings.insert(
            format!("{VIEW_STATE_PREFIX}camera"),
            json!({"azimuth_deg": 10.0}),
        );
        d.project.graph.nodes.remove(&id);
        d.touch();
        assert!(
            !d.is_dirty(),
            "only the camera differs from the loaded state"
        );
        d.project.settings.insert("other".into(), json!(1));
        d.touch();
        assert!(d.is_dirty(), "other settings are content");
    }

    #[test]
    fn fingerprint_ignores_edge_order_and_counters() {
        let mut a = Document::new("A");
        let n = a.project.graph.add_node(NodeDoc::new("x"));
        let mut b = a.clone();
        b.project.graph.next_id += 5;
        b.touch();
        assert_eq!(a.fingerprint(), b.fingerprint());
        a.project.graph.nodes.remove(&n);
        assert_ne!(a.fingerprint(), b.fingerprint());
    }
}
