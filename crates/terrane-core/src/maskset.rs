//! MaskSet: named mask fields with fixed and open user keys (plan 2.2).
//!
//! Owner: E0b.

use crate::error::NodeError;
use crate::field::Field;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The fixed keys of a mask set.
pub const FIXED_KEYS: &[&str] = &[
    "snow",
    "snow_depth",
    "water",
    "water_depth",
    "fresh_water",
    "salt_water",
    "sea",
    "sand",
    "sand_depth",
    "ice",
    "ice_depth",
    "debris",
    "debris_depth",
    "trees",
    "vegetation",
    "wear",
    "deposit",
    "flow",
];

/// Prefix of open keys, for example `user.species.pine`.
pub const USER_PREFIX: &str = "user.";

/// True for a fixed key, or `user.` followed by one or more non-empty segments of
/// `a-z 0-9 _ -` separated by dots.
pub fn is_valid_key(key: &str) -> bool {
    if FIXED_KEYS.contains(&key) {
        return true;
    }
    let Some(rest) = key.strip_prefix(USER_PREFIX) else {
        return false;
    };
    !rest.is_empty()
        && rest.split('.').all(|seg| {
            !seg.is_empty()
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
        })
}

/// Why `key` is not a mask key; `None` for a valid one. The preview shows it as a notice, and a
/// build stops with it.
pub fn key_problem(key: &str) -> Option<String> {
    (!is_valid_key(key)).then(|| format!("`{key}` is not a mask key (a fixed key or user.<name>)"))
}

/// Named mask fields, ordered by key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaskSet {
    pub maps: BTreeMap<Cow<'static, str>, Arc<Field>>,
}

impl MaskSet {
    /// Insert or replace a map; errors on an invalid key.
    pub fn insert(
        &mut self,
        key: impl Into<Cow<'static, str>>,
        f: Arc<Field>,
    ) -> Result<(), NodeError> {
        let key = key.into();
        if !is_valid_key(&key) {
            return Err(NodeError::Contract(format!(
                "invalid mask key `{key}` (fixed key or user.<name>)"
            )));
        }
        self.maps.insert(key, f);
        Ok(())
    }

    pub fn get(&self, key: &str) -> Option<&Arc<Field>> {
        self.maps.get(key)
    }

    pub fn remove(&mut self, key: &str) -> Option<Arc<Field>> {
        self.maps.remove(key)
    }

    /// Keys in order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.maps.keys().map(|k| k.as_ref())
    }

    pub fn len(&self) -> usize {
        self.maps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.maps.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;
    use crate::region::Region;

    #[test]
    fn keys() {
        assert!(is_valid_key("snow"));
        assert!(is_valid_key("user.species.pine"));
        assert!(is_valid_key("user.layer.2"));
        assert!(!is_valid_key("user."));
        assert!(!is_valid_key("user..x"));
        assert!(!is_valid_key("user.Pine"));
        assert!(!is_valid_key("rock"));
    }

    #[test]
    fn insert_get_remove() {
        let f = Arc::new(Field::new(
            FieldKind::Mask,
            Region::on_grid(1.0, 0, 0, 2, 2),
        ));
        let mut m = MaskSet::default();
        m.insert("water", f.clone()).unwrap();
        m.insert(String::from("user.a"), f.clone()).unwrap();
        assert!(m.insert("nope", f).is_err());
        assert_eq!(m.keys().collect::<Vec<_>>(), vec!["user.a", "water"]);
        assert_eq!(m.len(), 2);
        assert!(m.get("water").is_some());
        assert!(m.remove("water").is_some());
        assert!(!m.is_empty());
    }
}
