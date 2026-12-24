//! The common chains (design part E): which output of a node usually goes to which input of
//! another node, with one sentence that says why. The table is `assets/guide/chains.json`,
//! built into the program.
//!
//! The order of the file is meaningful: the first entries for a port are the first suggestions
//! of the graph hints ("Connect to:", "Add next" and the quick-add list on a wire drop).

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::Deserialize;
use terrane_core::data::Connect;
use terrane_core::registry::Registry;

use crate::tutorial::lesson::MAX_SENTENCE_WORDS;

/// The built-in table.
pub const CHAINS_JSON: &str = include_str!("../../../../assets/guide/chains.json");
/// The version of the table format that this program reads.
pub const VERSION: u32 = 1;

/// One end of a chain entry: a node type and one of its ports.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
pub struct End {
    #[serde(rename = "type")]
    pub type_id: String,
    pub port: String,
}

/// One entry: the output `from` usually goes to the input `to`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct ChainLink {
    pub from: End,
    pub to: End,
    /// One sentence that says why.
    pub why: String,
}

/// The table of common chains.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Chains {
    pub version: u32,
    pub chains: Vec<ChainLink>,
}

impl Chains {
    /// Parse a table.
    pub fn parse(json: &str) -> Result<Chains, String> {
        let c: Chains = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if c.version != VERSION {
            return Err(format!(
                "chains version {}; this program reads {VERSION}",
                c.version
            ));
        }
        Ok(c)
    }

    /// The built-in table, parsed once. A table that does not parse gives an empty table (the
    /// test `the_built_in_table_parses` keeps it from shipping).
    pub fn builtin() -> &'static Chains {
        static TABLE: OnceLock<Chains> = OnceLock::new();
        TABLE.get_or_init(|| Chains::parse(CHAINS_JSON).unwrap_or_default())
    }

    /// The entries that start at output `port` of `type_id`, in file order.
    pub fn from<'a>(
        &'a self,
        type_id: &'a str,
        port: &'a str,
    ) -> impl Iterator<Item = &'a ChainLink> + 'a {
        self.chains
            .iter()
            .filter(move |c| c.from.type_id == type_id && c.from.port == port)
    }

    /// The entries that end at input `port` of `type_id`, in file order.
    pub fn to<'a>(
        &'a self,
        type_id: &'a str,
        port: &'a str,
    ) -> impl Iterator<Item = &'a ChainLink> + 'a {
        self.chains
            .iter()
            .filter(move |c| c.to.type_id == type_id && c.to.port == port)
    }

    /// The problems of the table against `reg`: an unknown type or port, an output used as an
    /// input (or the other way), kinds that need a Convert node, an entry that is there twice,
    /// and a `why` that is not one short sentence. Empty when the table is good.
    pub fn check(&self, reg: &Registry) -> Vec<String> {
        let mut errors = Vec::new();
        let mut seen = BTreeSet::new();
        for c in &self.chains {
            let name = format!(
                "{}:{} -> {}:{}",
                c.from.type_id, c.from.port, c.to.type_id, c.to.port
            );
            if !seen.insert((c.from.clone(), c.to.clone())) {
                errors.push(format!("{name}: the entry is there twice"));
            }
            let out = reg
                .spec(&c.from.type_id)
                .and_then(|s| s.output(&c.from.port));
            let inp = reg.spec(&c.to.type_id).and_then(|s| s.input(&c.to.port));
            match (out, inp) {
                (None, _) => errors.push(format!("{name}: no such output")),
                (_, None) => errors.push(format!("{name}: no such input")),
                (Some(o), Some(i)) if o.kind.connect_to(i.kind) == Connect::NeedsConvert => {
                    errors.push(format!("{name}: the kinds need a Convert node"));
                }
                _ => {}
            }
            errors.extend(
                check_why(&c.why)
                    .into_iter()
                    .map(|e| format!("{name}: {e}")),
            );
        }
        errors
    }
}

/// The ASD checks of a `why` text: one sentence, at most [`MAX_SENTENCE_WORDS`] words, a final
/// period.
fn check_why(why: &str) -> Vec<String> {
    let mut errors = Vec::new();
    let why = why.trim();
    if !why.ends_with('.') {
        errors.push(format!("{why:?} must end with a period"));
    }
    if why.trim_end_matches('.').contains(". ") {
        errors.push(format!("{why:?} must be one sentence"));
    }
    let words = why.split_whitespace().count();
    if words == 0 || words > MAX_SENTENCE_WORDS {
        errors.push(format!(
            "{why:?} has {words} words; 1 to {MAX_SENTENCE_WORDS}"
        ));
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    #[test]
    fn the_built_in_table_parses() {
        let c = Chains::parse(CHAINS_JSON).expect("assets/guide/chains.json parses");
        assert!(!c.chains.is_empty());
        assert_eq!(Chains::builtin(), &c);
    }

    #[test]
    fn every_chain_fits_the_registry() {
        let errors = Chains::builtin().check(&registry());
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }

    /// The wires of lesson 4, "Build a terrain from scratch" (design A.1).
    #[test]
    fn the_lesson_chain_is_in_the_table() {
        let lesson = [
            ("landform.landform:height", "compose.layer_stack:layers"),
            ("basic.noise:height", "compose.layer_stack:layers"),
            (
                "compose.layer_stack:height",
                "erosion.hydraulic_erosion:height",
            ),
            (
                "erosion.hydraulic_erosion:height",
                "erosion.thermal_erosion:height",
            ),
            (
                "erosion.thermal_erosion:height",
                "water.water_bodies:height",
            ),
            ("water.water_bodies:height", "color.palette_map:value"),
            ("erosion.hydraulic_erosion:flow", "color.palette_map:flow"),
            ("color.palette_map:color", "color.water_tint:color"),
            (
                "water.water_bodies:water_depth",
                "color.water_tint:water_depth",
            ),
            (
                "water.water_bodies:water_type",
                "color.water_tint:water_type",
            ),
            ("water.water_bodies:height", "basic.output:height"),
            ("color.water_tint:color", "basic.output:color"),
        ];
        let c = Chains::builtin();
        for (from, to) in lesson {
            let (ft, fp) = from.split_once(':').expect("type:port");
            let (tt, tp) = to.split_once(':').expect("type:port");
            assert!(
                c.from(ft, fp)
                    .any(|l| l.to.type_id == tt && l.to.port == tp),
                "{from} -> {to} is not in assets/guide/chains.json"
            );
        }
    }

    #[test]
    fn from_and_to_keep_the_file_order() {
        let c = Chains::parse(
            r#"{"version": 1, "chains": [
                {"from": {"type": "a", "port": "o"}, "to": {"type": "b", "port": "i"}, "why": "One."},
                {"from": {"type": "x", "port": "o"}, "to": {"type": "b", "port": "i"}, "why": "Two."},
                {"from": {"type": "a", "port": "o"}, "to": {"type": "c", "port": "i"}, "why": "Three."}
            ]}"#,
        )
        .expect("parses");
        let to: Vec<&str> = c.from("a", "o").map(|l| l.to.type_id.as_str()).collect();
        assert_eq!(to, ["b", "c"]);
        let from: Vec<&str> = c.to("b", "i").map(|l| l.from.type_id.as_str()).collect();
        assert_eq!(from, ["a", "x"]);
        assert_eq!(c.from("a", "other").count(), 0);
    }

    #[test]
    fn the_check_finds_bad_entries() {
        let c = Chains::parse(
            r#"{"version": 1, "chains": [
                {"from": {"type": "basic.noise", "port": "nope"}, "to": {"type": "basic.blur", "port": "height"}, "why": "Bad port."},
                {"from": {"type": "basic.noise", "port": "height"}, "to": {"type": "basic.blur", "port": "height"}, "why": "no period"},
                {"from": {"type": "basic.noise", "port": "height"}, "to": {"type": "basic.blur", "port": "height"}, "why": "Twice."},
                {"from": {"type": "color.palette_map", "port": "color"}, "to": {"type": "basic.blur", "port": "height"}, "why": "Two. Sentences."}
            ]}"#,
        )
        .expect("parses");
        let e = c.check(&registry()).join("\n");
        assert!(e.contains("no such output"), "{e}");
        assert!(e.contains("must end with a period"), "{e}");
        assert!(e.contains("twice"), "{e}");
        assert!(e.contains("Convert node"), "{e}");
        assert!(e.contains("one sentence"), "{e}");
        assert!(Chains::parse(r#"{"version": 2, "chains": []}"#).is_err());
    }
}
