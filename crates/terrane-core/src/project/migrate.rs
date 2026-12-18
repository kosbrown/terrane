//! Migrations of the `.terrane` project file (plan 2.8).
//!
//! Owner: E6.
//!
//! A project file is read as a JSON value, brought to [`CURRENT_VERSION`] by the steps of
//! [`MIGRATIONS`] (one step per version, applied in order), and only then decoded
//! (`project::format`). A step works on the JSON value, so it never needs the types of an old
//! version. A file of a newer version than this program is refused ([`MigrateError::TooNew`]):
//! reading it would lose what the newer version added.
//!
//! Versions:
//! - **0**: the draft layout of early M0 tools: no `version` key; `graph` is the serde form of
//!   `GraphDoc` (`nodes` an object keyed by node id, each node with `type_id`).
//! - **1**: `version: 1`; `graph.nodes` is a list of node objects with `id` and `type`; a
//!   `resources` list. Layout in `project::format`.
//!
//! Adding a version: raise [`CURRENT_VERSION`] (and `format::VERSION`, which is the same
//! number), append a step `from = n, to = n + 1`, and add a test that reads a fixture of version n.

use serde_json::{Map, Value};
use thiserror::Error;

/// The version this program writes.
pub const CURRENT_VERSION: u32 = 1;

/// The `format` value of a project file.
pub const FORMAT_ID: &str = "terrane.project";

/// Errors of a migration.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum MigrateError {
    #[error("the file is not a JSON object")]
    NotAnObject,
    #[error("not a Terrane project (format is {0:?})")]
    NotAProject(String),
    #[error("bad version: {0}")]
    BadVersion(String),
    #[error(
        "the project was written by a newer Terrane (file version {found}, this program reads up to {supported})"
    )]
    TooNew { found: u32, supported: u32 },
    #[error("migration from version {from}: {msg}")]
    Step { from: u32, msg: String },
}

/// One migration step.
pub struct Migration {
    pub from: u32,
    pub to: u32,
    /// What the step changes, for the load report.
    pub what: &'static str,
    pub apply: fn(&mut Map<String, Value>) -> Result<(), String>,
}

impl std::fmt::Debug for Migration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Migration")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("what", &self.what)
            .finish()
    }
}

/// All steps, in order.
pub static MIGRATIONS: &[Migration] = &[Migration {
    from: 0,
    to: 1,
    what: "graph nodes: object keyed by id becomes a list with `id`; `type_id` becomes `type`; \
           `resources` list added",
    apply: v0_to_v1,
}];

/// What [`migrate`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MigrationReport {
    /// Version of the file as read.
    pub from: u32,
    /// Version after migration ([`CURRENT_VERSION`]).
    pub to: u32,
    /// The steps applied (their `what`), in order.
    pub steps: Vec<&'static str>,
}

impl MigrationReport {
    /// True if at least one step ran.
    pub fn migrated(&self) -> bool {
        !self.steps.is_empty()
    }
}

/// The version of a project value: the `version` key, or 0 if there is none. Also checks
/// `format`.
pub fn file_version(v: &Value) -> Result<u32, MigrateError> {
    let o = v.as_object().ok_or(MigrateError::NotAnObject)?;
    match o.get("format") {
        Some(Value::String(s)) if s == FORMAT_ID => {}
        Some(other) => return Err(MigrateError::NotAProject(other.to_string())),
        None => return Err(MigrateError::NotAProject("missing".into())),
    }
    match o.get("version") {
        None => Ok(0),
        Some(Value::Number(n)) => n
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| MigrateError::BadVersion(n.to_string())),
        Some(other) => Err(MigrateError::BadVersion(other.to_string())),
    }
}

/// Brings a project value to [`CURRENT_VERSION`].
pub fn migrate(mut v: Value) -> Result<(Value, MigrationReport), MigrateError> {
    let from = file_version(&v)?;
    if from > CURRENT_VERSION {
        return Err(MigrateError::TooNew {
            found: from,
            supported: CURRENT_VERSION,
        });
    }
    let mut report = MigrationReport {
        from,
        to: CURRENT_VERSION,
        steps: Vec::new(),
    };
    let mut at = from;
    while at < CURRENT_VERSION {
        let step = MIGRATIONS
            .iter()
            .find(|m| m.from == at)
            .ok_or_else(|| MigrateError::Step {
                from: at,
                msg: "no migration step".into(),
            })?;
        let o = v.as_object_mut().ok_or(MigrateError::NotAnObject)?;
        (step.apply)(o).map_err(|msg| MigrateError::Step { from: at, msg })?;
        o.insert("version".into(), Value::from(step.to));
        report.steps.push(step.what);
        at = step.to;
    }
    Ok((v, report))
}

fn v0_to_v1(o: &mut Map<String, Value>) -> Result<(), String> {
    if let Some(g) = o.get_mut("graph") {
        let g = g.as_object_mut().ok_or("`graph` is not an object")?;
        let nodes = match g.remove("nodes") {
            None => Value::Array(Vec::new()),
            Some(Value::Object(map)) => {
                let mut list = Vec::with_capacity(map.len());
                for (key, node) in map {
                    let id: u64 = key
                        .parse()
                        .map_err(|_| format!("node key `{key}` is not an id"))?;
                    let Value::Object(mut n) = node else {
                        return Err(format!("node {id} is not an object"));
                    };
                    if let Some(t) = n.remove("type_id") {
                        n.insert("type".into(), t);
                    }
                    n.insert("id".into(), Value::from(id));
                    list.push((id, Value::Object(n)));
                }
                // Keys of a JSON object sort as text; list the nodes by id.
                list.sort_by_key(|(id, _)| *id);
                Value::Array(list.into_iter().map(|(_, n)| n).collect())
            }
            Some(Value::Array(a)) => Value::Array(a),
            Some(_) => return Err("`graph.nodes` is neither an object nor a list".into()),
        };
        g.insert("nodes".into(), nodes);
    }
    o.entry("resources")
        .or_insert_with(|| Value::Array(Vec::new()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v0() -> Value {
        json!({
            "format": "terrane.project",
            "name": "old",
            "graph": {
                "nodes": {
                    "10": {"type_id": "trial.b", "params": {}, "pos": [1.0, 2.0]},
                    "2": {"type_id": "trial.a", "params": {"k": {"t": "Float", "v": 0.5}}}
                },
                "edges": [{"from": {"node": 2, "port": "height"}, "to": {"node": 10, "port": "in"}}],
                "next_id": 11
            },
            "extra_key": [1, 2, 3]
        })
    }

    #[test]
    fn version_detection() {
        assert_eq!(file_version(&v0()), Ok(0));
        assert_eq!(
            file_version(&json!({"format": FORMAT_ID, "version": 1})),
            Ok(1)
        );
        assert_eq!(file_version(&json!([1])), Err(MigrateError::NotAnObject));
        assert!(matches!(
            file_version(&json!({"version": 1})),
            Err(MigrateError::NotAProject(_))
        ));
        assert!(matches!(
            file_version(&json!({"format": "other", "version": 1})),
            Err(MigrateError::NotAProject(_))
        ));
        assert!(matches!(
            file_version(&json!({"format": FORMAT_ID, "version": -1})),
            Err(MigrateError::BadVersion(_))
        ));
        assert!(matches!(
            file_version(&json!({"format": FORMAT_ID, "version": "1"})),
            Err(MigrateError::BadVersion(_))
        ));
    }

    #[test]
    fn v0_becomes_v1() {
        let (v, rep) = migrate(v0()).unwrap();
        assert_eq!(rep.from, 0);
        assert_eq!(rep.to, CURRENT_VERSION);
        assert!(rep.migrated());
        assert_eq!(rep.steps.len(), 1);
        assert_eq!(v["version"], json!(1));
        let nodes = v["graph"]["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 2);
        // Ordered by numeric id (2 before 10), `type_id` renamed, other keys kept.
        assert_eq!(nodes[0]["id"], json!(2));
        assert_eq!(nodes[0]["type"], json!("trial.a"));
        assert!(nodes[0].get("type_id").is_none());
        assert_eq!(nodes[0]["params"]["k"], json!({"t": "Float", "v": 0.5}));
        assert_eq!(nodes[1]["id"], json!(10));
        assert_eq!(nodes[1]["pos"], json!([1.0, 2.0]));
        assert_eq!(v["graph"]["edges"], v0()["graph"]["edges"]);
        assert_eq!(v["resources"], json!([]));
        assert_eq!(v["extra_key"], json!([1, 2, 3]));
    }

    #[test]
    fn current_version_is_untouched_and_newer_is_refused() {
        let cur = json!({"format": FORMAT_ID, "version": CURRENT_VERSION, "graph": {"nodes": []}});
        let (v, rep) = migrate(cur.clone()).unwrap();
        assert_eq!(v, cur);
        assert!(!rep.migrated());
        let newer = json!({"format": FORMAT_ID, "version": CURRENT_VERSION + 1});
        assert_eq!(
            migrate(newer).unwrap_err(),
            MigrateError::TooNew {
                found: CURRENT_VERSION + 1,
                supported: CURRENT_VERSION
            }
        );
    }

    #[test]
    fn broken_v0_reports_the_step() {
        let bad = json!({"format": FORMAT_ID, "graph": {"nodes": {"x": {}}}});
        assert!(matches!(
            migrate(bad),
            Err(MigrateError::Step { from: 0, .. })
        ));
        let bad = json!({"format": FORMAT_ID, "graph": {"nodes": {"1": 5}}});
        assert!(matches!(
            migrate(bad),
            Err(MigrateError::Step { from: 0, .. })
        ));
        let bad = json!({"format": FORMAT_ID, "graph": 3});
        assert!(matches!(
            migrate(bad),
            Err(MigrateError::Step { from: 0, .. })
        ));
        let bad = json!({"format": FORMAT_ID, "graph": {"nodes": 3}});
        assert!(matches!(
            migrate(bad),
            Err(MigrateError::Step { from: 0, .. })
        ));
        // A v0 file without a graph still migrates.
        let (v, _) = migrate(json!({"format": FORMAT_ID})).unwrap();
        assert_eq!(v["version"], json!(1));
    }

    #[test]
    fn steps_form_a_chain_to_current() {
        let mut at = 0;
        for m in MIGRATIONS {
            assert_eq!(m.from, at);
            assert_eq!(m.to, at + 1);
            at = m.to;
        }
        assert_eq!(at, CURRENT_VERSION);
        assert!(format!("{:?}", MIGRATIONS[0]).contains("from: 0"));
    }
}
