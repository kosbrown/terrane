//! The common chains (design part E): which output of a node usually goes to which input of
//! another node, with one sentence that says why. The table is `assets/guide/chains.json`,
//! built into the program.
//!
//! The order of the file is meaningful: the first entries for a port are the first suggestions
//! of the graph hints ("Connect to:", "Add next" and the quick-add list on a wire drop).
//!
//! `defaults` has the inputs that usually take an output of one kind. [`Chains::next`] uses them
//! for a port without an entry of its own, so that every node type has a next step.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use serde::Deserialize;
use terrane_core::data::{Connect, PortKind};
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
    /// The usual inputs for an output of each kind, best first; a table can leave them out.
    #[serde(default)]
    pub defaults: BTreeMap<PortKind, Vec<End>>,
    /// Inputs that get a wire by itself only from an entry of the table or from an output with
    /// the same label. The kind alone says too little: a height is not a water depth.
    #[serde(default)]
    pub only: Vec<End>,
    /// Inputs that belong to another input of their node.
    #[serde(default)]
    pub follow: Vec<Follow>,
}

/// An input that takes its wire only from the node that feeds another input of the same node:
/// the mask of a blend is the footprint of the shape in B, not of the ground in A.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Follow {
    #[serde(flatten)]
    pub input: End,
    /// The id of the other input.
    pub of: String,
}

/// A usual next step after an output ([`Chains::next`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Next<'a> {
    pub to: &'a End,
    /// The sentence of the entry; `None` for a default, which is too general for a reason.
    pub why: Option<&'a str>,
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

    /// True when input `port` of `type_id` gets a wire by itself only from an entry of the table
    /// or from an output with the same label.
    pub fn is_only(&self, type_id: &str, port: &str) -> bool {
        self.only
            .iter()
            .any(|e| e.type_id == type_id && e.port == port)
    }

    /// The input that input `port` of `type_id` follows ([`Follow`]).
    pub fn follows(&self, type_id: &str, port: &str) -> Option<&str> {
        self.follow
            .iter()
            .find(|f| f.input.type_id == type_id && f.input.port == port)
            .map(|f| f.of.as_str())
    }

    /// The usual next steps after output `port` of `type_id`, which has the kind `kind`: the
    /// entries of the table in file order, else the defaults of the kind. A default never names
    /// `type_id` itself: a second node of the same type is seldom the next step.
    pub fn next(&self, type_id: &str, port: &str, kind: PortKind) -> Vec<Next<'_>> {
        let of_port = |c: &&ChainLink| c.from.type_id == type_id && c.from.port == port;
        let table: Vec<Next<'_>> = self
            .chains
            .iter()
            .filter(of_port)
            .map(|c| Next {
                to: &c.to,
                why: Some(&c.why),
            })
            .collect();
        if !table.is_empty() {
            return table;
        }
        let defaults = self.defaults.get(&kind).into_iter().flatten();
        defaults
            .filter(|to| to.type_id != type_id)
            .map(|to| Next { to, why: None })
            .collect()
    }

    /// The problems of the table against `reg`: an unknown type or port, an output used as an
    /// input (or the other way), kinds that need a Convert node, an entry that is there twice,
    /// and a `why` that is not one short sentence. The defaults are checked in the same way.
    /// Empty when the table is good.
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
            match (out, input_kind(reg, &c.to)) {
                (None, _) => errors.push(format!("{name}: no such output")),
                (_, None) => errors.push(format!("{name}: no such input")),
                (Some(o), Some(i)) if o.kind.connect_to(i) == Connect::NeedsConvert => {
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
        for (kind, ends) in &self.defaults {
            let mut seen = BTreeSet::new();
            for to in ends {
                let name = format!("default {kind:?} -> {}:{}", to.type_id, to.port);
                if !seen.insert(to) {
                    errors.push(format!("{name}: the entry is there twice"));
                }
                match input_kind(reg, to) {
                    None => errors.push(format!("{name}: no such input")),
                    Some(i) if kind.connect_to(i) == Connect::NeedsConvert => {
                        errors.push(format!("{name}: the kinds need a Convert node"));
                    }
                    _ => {}
                }
            }
        }
        let known = |e: &End| input_kind(reg, e).is_some();
        for e in self.only.iter().filter(|e| !known(e)) {
            errors.push(format!("only {}:{}: no such input", e.type_id, e.port));
        }
        for f in &self.follow {
            let of = End {
                type_id: f.input.type_id.clone(),
                port: f.of.clone(),
            };
            if !known(&f.input) || !known(&of) || f.input == of {
                errors.push(format!(
                    "follow {}:{} -> {}: no such pair of inputs",
                    f.input.type_id, f.input.port, f.of
                ));
            }
        }
        errors
    }
}

/// The kind of the input `to`; an entry can also name the framework mask input.
fn input_kind(reg: &Registry, to: &End) -> Option<PortKind> {
    let spec = reg.spec(&to.type_id)?;
    spec.input(&to.port)
        .map(|i| i.kind)
        .or_else(|| spec.framework_input(&to.port))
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

    const ALL_KINDS: [PortKind; 8] = [
        PortKind::Height,
        PortKind::Mask,
        PortKind::Scalar,
        PortKind::Vector2,
        PortKind::Color,
        PortKind::Path,
        PortKind::Points,
        PortKind::Masks,
    ];

    #[test]
    fn every_kind_has_defaults() {
        let c = Chains::builtin();
        for kind in ALL_KINDS {
            assert!(!c.next("no.type", "o", kind).is_empty(), "{kind:?}");
        }
        assert_eq!(c.defaults.len(), ALL_KINDS.len());
    }

    #[test]
    fn a_table_entry_wins_over_the_default() {
        let c = Chains::builtin();
        let types = |t: &str, p: &str, k| -> Vec<&str> {
            let next = c.next(t, p, k);
            next.iter().map(|n| n.to.type_id.as_str()).collect()
        };
        // the table: Plane has no entry, River Channel has one of its own
        assert_eq!(
            types("landform.plane", "height", PortKind::Height),
            [
                "erosion.hydraulic_erosion",
                "color.palette_map",
                "basic.output"
            ]
        );
        let river = c.next("water.river_channel", "height", PortKind::Height);
        assert_eq!(
            types("water.river_channel", "height", PortKind::Height),
            ["color.palette_map", "basic.output"]
        );
        assert_eq!(
            river[0].why,
            Some("Palette Map turns the heights into colors.")
        );
        // a default has no sentence and never names the node's own type
        let own = c.next("basic.mask_morphology", "mask", PortKind::Mask);
        assert!(own.iter().all(|n| n.why.is_none()));
        assert_eq!(
            types("basic.mask_morphology", "mask", PortKind::Mask),
            ["basic.mask_blend", "basic.output"]
        );
    }

    #[test]
    fn the_check_finds_bad_only_and_follow_inputs() {
        let c = Chains::parse(
            r#"{"version": 1, "chains": [],
                "only": [
                    {"type": "color.water_tint", "port": "water_depth"},
                    {"type": "color.water_tint", "port": "nope"}
                ],
                "follow": [
                    {"type": "basic.mask_blend", "port": "mask", "of": "b"},
                    {"type": "basic.mask_blend", "port": "mask", "of": "nope"},
                    {"type": "basic.mask_blend", "port": "mask", "of": "mask"}
                ]
            }"#,
        )
        .expect("parses");
        let e = c.check(&registry());
        assert_eq!(e.len(), 3, "{e:?}");
        assert!(c.is_only("color.water_tint", "water_depth"));
        assert!(!c.is_only("color.water_tint", "color"));
        assert_eq!(c.follows("basic.mask_blend", "mask"), Some("b"));
        assert_eq!(c.follows("basic.mask_blend", "a"), None);
    }

    #[test]
    fn a_table_without_defaults_still_parses() {
        let c = Chains::parse(r#"{"version": 1, "chains": []}"#).expect("parses");
        assert!(c.next("a", "o", PortKind::Height).is_empty());
    }

    #[test]
    fn the_check_finds_bad_defaults() {
        let c = Chains::parse(
            r#"{"version": 1, "chains": [], "defaults": {
                "Height": [
                    {"type": "basic.blur", "port": "height"},
                    {"type": "basic.blur", "port": "height"},
                    {"type": "basic.blur", "port": "nope"},
                    {"type": "no.type", "port": "height"},
                    {"type": "basic.blur", "port": "fx.mask"}
                ],
                "Mask": [{"type": "basic.blur", "port": "fx.mask"}]
            }}"#,
        )
        .expect("parses");
        let e = c.check(&registry());
        assert_eq!(e.len(), 4, "{e:?}");
        assert!(e[0].contains("twice"), "{e:?}");
        assert!(e[1].contains("no such input"), "{e:?}");
        assert!(e[2].contains("no such input"), "{e:?}");
        assert!(e[3].contains("Convert node"), "{e:?}");
        let unknown = r#"{"version": 1, "chains": [], "defaults": {"Heat": []}}"#;
        assert!(Chains::parse(unknown).is_err());
    }
}
