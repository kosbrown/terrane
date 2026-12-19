//! Values that panels publish for scripts (`state` conditions read them under `/panels`).
//!
//! A panel that wants its own state checked by scripts writes a JSON value under its name each
//! frame: `cx.ext.get_or_default::<ScriptProbes>().set("graph", json!({"zoom": 1.0}))`. A
//! script then asserts `{"state": "/panels/graph/zoom", "eq": 1.0}`.

use std::collections::BTreeMap;

use serde_json::Value;

/// Named JSON values for scripts, kept in `AppCtx::ext`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScriptProbes {
    values: BTreeMap<String, Value>,
}

impl ScriptProbes {
    /// No values.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set (replace) the value under `name`.
    pub fn set(&mut self, name: impl Into<String>, value: Value) {
        self.values.insert(name.into(), value);
    }

    /// The value under `name`.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }

    /// Remove the value under `name`.
    pub fn remove(&mut self, name: &str) -> Option<Value> {
        self.values.remove(name)
    }

    /// Every value as one JSON object.
    pub fn to_json(&self) -> Value {
        Value::Object(
            self.values
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn probes_set_get_remove_and_serialise() {
        let mut p = ScriptProbes::new();
        assert_eq!(p.to_json(), json!({}));
        p.set("graph", json!({"zoom": 1.5}));
        p.set("graph", json!({"zoom": 2.0}));
        p.set("stack", json!([1, 2]));
        assert_eq!(p.get("graph"), Some(&json!({"zoom": 2.0})));
        assert_eq!(
            p.to_json(),
            json!({"graph": {"zoom": 2.0}, "stack": [1, 2]})
        );
        assert_eq!(p.remove("stack"), Some(json!([1, 2])));
        assert_eq!(p.get("stack"), None);
    }
}
