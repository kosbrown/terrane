//! The open document: the project, its file, the user palettes made in this session and an
//! edit counter. Owner: A1.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use terrane_color::Library;
use terrane_core::graph::{GraphSnapshot, NodeId};
use terrane_core::project::format::Project;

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
        Self {
            project,
            path,
            palettes: Library::new(),
            revision: 0,
            saved_revision: 0,
        }
    }

    /// Edit counter: +1 on every applied edit (also on undo and redo).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Called by every applied edit.
    pub(crate) fn touch(&mut self) {
        self.revision += 1;
    }

    /// Unsaved changes (the dot in the title bar).
    pub fn is_dirty(&self) -> bool {
        self.revision != self.saved_revision
    }

    /// Mark the current state as saved (to `path`, if given).
    pub fn mark_saved(&mut self, path: Option<&Path>) {
        self.saved_revision = self.revision;
        if let Some(p) = path {
            self.path = Some(p.to_path_buf());
        }
    }

    /// Mark the document as changed without an edit (a recovered autosave).
    pub fn mark_dirty(&mut self) {
        self.revision += 1;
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
