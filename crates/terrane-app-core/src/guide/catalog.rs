//! The catalog of the node types (`assets/guide/catalog.json`, built into the program): what a
//! node is for. The node list, its filters and the Node guide read it.
//!
//! - **functions**: the eight groups of the node list. The first function of a node is the group
//!   that lists it; a filter finds it under each of its functions.
//! - **graphs**: the types of graph that a node helps to make. A node is `main` in a type when
//!   the lesson graph of that type uses it, else `optional`. Import is `main` too, as the other
//!   choice for Noise. "Planet or tile" has no lesson, so its main nodes are a list of their own.
//! - **uses**: the terrain that a node is for.
//!
//! What a node takes, gives and needs is not here: that comes from its definition.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;
use terrane_core::data::PortKind;
use terrane_core::registry::Registry;

/// The built-in catalog.
pub const CATALOG_JSON: &str = include_str!("../../../../assets/guide/catalog.json");
/// The version of the format that this program reads.
pub const VERSION: u32 = 1;
/// The heading of the nodes that the catalog does not know, such as those of the trial pack.
pub const OTHER: &str = "Other";

/// One function, graph type or use, as a menu shows it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Named {
    pub id: String,
    pub label: String,
    /// One sentence for the hover text; only the functions have it.
    #[serde(default)]
    pub help: String,
}

/// How much a graph type needs a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Main,
    Optional,
}

/// What the catalog says about one node type.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Entry {
    /// The ids of its functions; the first one is its group.
    pub functions: Vec<String>,
    /// The ids of its graph types.
    pub graphs: BTreeMap<String, Role>,
    /// The ids of its uses.
    pub uses: Vec<String>,
}

/// The catalog.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Catalog {
    pub version: u32,
    pub functions: Vec<Named>,
    pub graphs: Vec<Named>,
    pub uses: Vec<Named>,
    pub nodes: BTreeMap<String, Entry>,
}

impl Catalog {
    /// Parse a catalog.
    pub fn parse(json: &str) -> Result<Catalog, String> {
        let c: Catalog = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if c.version != VERSION {
            return Err(format!(
                "catalog version {}; this program reads {VERSION}",
                c.version
            ));
        }
        Ok(c)
    }

    /// The built-in catalog, parsed once. One that does not parse gives an empty catalog (the
    /// test `the_built_in_catalog_parses` keeps it from shipping).
    pub fn builtin() -> &'static Catalog {
        static TABLE: OnceLock<Catalog> = OnceLock::new();
        TABLE.get_or_init(|| Catalog::parse(CATALOG_JSON).unwrap_or_default())
    }

    /// The entry of a node type.
    pub fn entry(&self, type_id: &str) -> Option<&Entry> {
        self.nodes.get(type_id)
    }

    /// The place of the group that lists `type_id`, in the order of the menus; one past the last
    /// for a node without an entry.
    pub fn group(&self, type_id: &str) -> usize {
        self.entry(type_id)
            .and_then(|e| e.functions.first())
            .and_then(|f| self.functions.iter().position(|n| n.id == *f))
            .unwrap_or(self.functions.len())
    }

    /// The heading of group `at` ([`Catalog::group`]).
    pub fn heading(&self, at: usize) -> &str {
        self.functions.get(at).map_or(OTHER, |f| f.label.as_str())
    }

    /// The heading that lists `type_id`: "Color and light".
    pub fn group_label(&self, type_id: &str) -> &str {
        self.heading(self.group(type_id))
    }

    /// The problems of the catalog against `reg`; empty when it is good.
    ///
    /// Each installed node type has an entry and each entry has its type. The ids exist. A node
    /// under "Color and light" gives a color. A node under "Masks and measures" gives something
    /// to select or measure with; Value Lines is there for its lines, which are a color.
    pub fn check(&self, reg: &Registry) -> Vec<String> {
        let mut errors = Vec::new();
        for node in reg.iter() {
            let id = node.spec().type_id;
            if !self.nodes.contains_key(id) {
                errors.push(format!(
                    "{id} ({}) has no entry in assets/guide/catalog.json: add its functions, \
                     graphs and uses",
                    node.spec().label
                ));
            }
        }
        for (list, what) in [
            (&self.functions, "function"),
            (&self.graphs, "graph type"),
            (&self.uses, "use"),
        ] {
            for (i, n) in list.iter().enumerate() {
                if n.id.is_empty() || n.label.is_empty() {
                    errors.push(format!("a {what} has no id or no label"));
                }
                if list[..i].iter().any(|m| m.id == n.id || m.label == n.label) {
                    errors.push(format!("the {what} {} is there twice", n.id));
                }
            }
        }
        let known = |list: &[Named], id: &str| list.iter().any(|n| n.id == id);
        for (id, e) in &self.nodes {
            let Some(spec) = reg.spec(id) else {
                errors.push(format!("{id}: no such node type"));
                continue;
            };
            for f in e.functions.iter().filter(|f| !known(&self.functions, f)) {
                errors.push(format!("{id}: no function {f}"));
            }
            for g in e.graphs.keys().filter(|g| !known(&self.graphs, g)) {
                errors.push(format!("{id}: no graph type {g}"));
            }
            for u in e.uses.iter().filter(|u| !known(&self.uses, u)) {
                errors.push(format!("{id}: no use {u}"));
            }
            if e.functions.is_empty() || e.graphs.is_empty() || e.uses.is_empty() {
                errors.push(format!("{id}: needs a function, a graph type and a use"));
            }
            let gives = |kinds: &[PortKind]| spec.outputs.iter().any(|o| kinds.contains(&o.kind));
            let measures = [
                PortKind::Mask,
                PortKind::Scalar,
                PortKind::Masks,
                PortKind::Vector2,
            ];
            match e.functions.first().map(String::as_str) {
                Some("color") if !gives(&[PortKind::Color]) => {
                    errors.push(format!("{id}: a color node must give a Color"));
                }
                Some("mask") if !gives(&measures) && id != "carto.value_lines" => {
                    errors.push(format!("{id}: a mask node must give a mask or a number"));
                }
                _ => {}
            }
        }
        errors
    }

    /// The ids of the graph types that have every one of `types`.
    pub fn graphs_of<'a>(&self, types: impl IntoIterator<Item = &'a str>) -> Vec<&str> {
        let types: Vec<&str> = types.into_iter().collect();
        let has = |g: &str| {
            types
                .iter()
                .all(|t| self.entry(t).is_some_and(|e| e.graphs.contains_key(g)))
        };
        self.graphs
            .iter()
            .map(|g| g.id.as_str())
            .filter(|g| has(g))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use terrane_core::project::format::Project;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    #[test]
    fn the_built_in_catalog_parses() {
        let c = Catalog::parse(CATALOG_JSON).expect("assets/guide/catalog.json parses");
        assert_eq!(c.functions.len(), 8);
        assert_eq!(Catalog::builtin(), &c);
        assert!(Catalog::parse(&CATALOG_JSON.replacen("1", "2", 1)).is_err());
    }

    #[test]
    fn every_node_has_a_good_entry() {
        let errors = Catalog::builtin().check(&registry());
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }

    #[test]
    fn a_missing_or_wrong_entry_is_named() {
        let mut c = Catalog::builtin().clone();
        c.nodes.remove("basic.blur");
        let blur = Entry {
            functions: vec!["color".into()],
            graphs: BTreeMap::from([("nope".into(), Role::Main)]),
            uses: Vec::new(),
        };
        c.nodes.insert("basic.clamp".into(), blur.clone());
        c.nodes.insert("no.such".into(), blur);
        let e = c.check(&registry()).join("\n");
        for part in [
            "basic.blur (Blur) has no entry",
            "basic.clamp: no graph type nope",
            "basic.clamp: needs a function, a graph type and a use",
            "basic.clamp: a color node must give a Color",
            "no.such: no such node type",
        ] {
            assert!(e.contains(part), "{part} is not in\n{e}");
        }
    }

    /// Each template can be made with the nodes of one graph type.
    #[test]
    fn every_template_fits_one_graph_type() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/templates");
        let mut n = 0;
        for f in std::fs::read_dir(dir).expect("the templates") {
            let path = f.expect("a file").path();
            if path.extension().is_none_or(|e| e != "terrane") {
                continue;
            }
            n += 1;
            let project = Project::load(&path).expect("loads").project;
            let types = project.graph.nodes.values().map(|n| n.type_id.as_str());
            let graphs = Catalog::builtin().graphs_of(types);
            assert!(!graphs.is_empty(), "{} fits no type", path.display());
        }
        assert!(n >= 13, "{n} templates");
    }

    #[test]
    fn a_node_without_an_entry_is_under_other() {
        let c = Catalog::builtin();
        assert_eq!(c.group_label("trial.blur"), OTHER);
        assert_eq!(c.group_label("color.palette_map"), "Color and light");
        assert_eq!(c.group_label("carto.value_lines"), "Masks and measures");
        assert_eq!(c.group("landform.landform"), 0);
    }
}
