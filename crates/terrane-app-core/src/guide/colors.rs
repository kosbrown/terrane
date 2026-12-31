//! The names of the colors in the pictures of nodes (`assets/guide/color_names.json`, built into
//! the program). A picture lies on the terrain in 3D, so it has no legend: the Inspector shows
//! these names below the settings of the node.
//!
//! An entry is for a node type, and when the picture has choices, for one choice of a setting.

use std::sync::OnceLock;

use serde::Deserialize;
use terrane_core::params::{ParamValue, Params};

/// The built-in table.
pub const COLORS_JSON: &str = include_str!("../../../../assets/guide/color_names.json");
/// The version of the format that this program reads.
pub const VERSION: u32 = 1;

/// A color (sRGB bytes) and what it means.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorName {
    pub name: String,
    pub rgb: [u8; 3],
}

/// The colors of one picture.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    /// The type id of the node.
    pub node: String,
    /// The setting that selects the picture, and its choice. Both or none.
    pub setting: Option<String>,
    pub choice: Option<String>,
    pub colors: Vec<ColorName>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Table {
    version: u32,
    pictures: Vec<Picture>,
}

/// The entries of a table; `Err` says what is wrong with it.
pub fn parse(json: &str) -> Result<Vec<Picture>, String> {
    let t: Table = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if t.version != VERSION {
        return Err(format!("version {} is not {VERSION}", t.version));
    }
    for p in &t.pictures {
        if p.setting.is_some() != p.choice.is_some() {
            return Err(format!("{}: a setting needs a choice", p.node));
        }
    }
    Ok(t.pictures)
}

/// The entries of the built-in table. A table that does not parse is empty; a test reads it.
pub fn pictures() -> &'static [Picture] {
    static TABLE: OnceLock<Vec<Picture>> = OnceLock::new();
    TABLE.get_or_init(|| parse(COLORS_JSON).unwrap_or_default())
}

/// The colors of the picture that a node with these settings makes; empty without an entry.
/// `params` holds the value of every setting, also of the ones that the user did not change.
pub fn of_node(type_id: &str, params: &Params) -> &'static [ColorName] {
    let is_shown = |p: &&Picture| match (&p.setting, &p.choice) {
        (Some(s), Some(c)) => matches!(params.get(s), Some(ParamValue::Enum(v)) if v == c),
        _ => true,
    };
    pictures()
        .iter()
        .filter(|p| p.node == type_id)
        .find(is_shown)
        .map_or(&[], |p| p.colors.as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::params::ParamKind;
    use terrane_core::registry::Registry;

    #[test]
    fn every_entry_is_a_real_picture_and_every_choice_has_one() {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let all = parse(COLORS_JSON).expect("the table parses");
        assert!(!all.is_empty());
        for p in &all {
            let spec = reg.spec(&p.node).expect("a node type");
            assert!(!p.colors.is_empty());
            for (i, c) in p.colors.iter().enumerate() {
                assert!(!c.name.trim().is_empty());
                let again = p.colors[..i].iter().any(|o| o.name == c.name);
                assert!(!again, "{}: {} two times", p.node, c.name);
            }
            let Some(setting) = &p.setting else { continue };
            let param = spec.params.iter().find(|x| x.id == setting);
            let ParamKind::Enum { options, .. } = &param.expect("a setting").kind else {
                panic!("{setting} has no choices");
            };
            for (id, _) in *options {
                let mut params = Params::defaults(spec.params);
                params.set(setting.clone(), ParamValue::Enum((*id).to_string()));
                assert!(!of_node(&p.node, &params).is_empty(), "{} {id}", p.node);
            }
        }
        // no picture, no colors
        assert!(of_node("resources.natural_ways", &Params::default()).is_empty());
    }

    #[test]
    fn a_wrong_table_says_what_is_wrong() {
        assert!(parse("{\"version\": 9, \"pictures\": []}").is_err());
        let half = "{\"version\": 1, \"pictures\": [{\"node\": \"a.b\", \"choice\": \"x\", \"colors\": []}]}";
        assert!(parse(half).unwrap_err().contains("a.b"));
    }
}
