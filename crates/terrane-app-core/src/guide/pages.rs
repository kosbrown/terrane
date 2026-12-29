//! The node guide (design `docs/dev/guide2/design.md` part D): one page per node type, made
//! from its definition (help text, ports, parameters), the common chains ([`super::chains`])
//! and the tips in `docs/nodes/<pack>.md`.
//!
//! The docs pages are built into the program ([`DOCS`]) and parsed once ([`NodeDocs::builtin`]),
//! so the guide and the docs cannot go out of step. In a docs page, the section of a node is
//! found from its example marker `<!-- example: <type id> -->`: it runs from the last `#` or
//! `##` heading before the marker to the next `##` heading. Its tips are the `- ` lines between
//! [`TIPS_START`] and [`TIPS_END`] in that section (one ASD-STE100 sentence each). Its long
//! texts are the `guide-page` block of the section ([`super::page_text`]).
//!
//! The pure functions here ([`page`], [`search`], [`kind_word`], [`kind_sentence`]) are drawn
//! by the page widget of the sidebar panel crate (Node guide and tour).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use terrane_core::data::PortKind;
use terrane_core::params::{ParamSpec, Params, UiHint};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_core::spec::framework::FX_MASK;

use super::chains::{ChainLink, Chains};
use super::page_text::{PageText, TryValue};
use crate::tutorial::lesson::{MAX_SENTENCE_WORDS, SENTENCES};

/// Marker before the tips of a node in its docs section.
pub const TIPS_START: &str = "<!-- guide-tips -->";
/// Marker after the tips of a node in its docs section.
pub const TIPS_END: &str = "<!-- /guide-tips -->";
/// How many settings the page shows open ("Main settings"); the rest are under "All settings".
pub const MAIN_SETTINGS: usize = 3;

/// The docs pages of the node packs: (pack, file content). The pack is the part of a type id
/// before the dot.
pub const DOCS: [(&str, &str); 21] = [
    ("aeolian", include_str!("../../../../docs/nodes/aeolian.md")),
    ("basic", include_str!("../../../../docs/nodes/basic.md")),
    ("carto", include_str!("../../../../docs/nodes/carto.md")),
    ("climate", include_str!("../../../../docs/nodes/climate.md")),
    ("color", include_str!("../../../../docs/nodes/color.md")),
    ("compose", include_str!("../../../../docs/nodes/compose.md")),
    (
        "datamaps",
        include_str!("../../../../docs/nodes/datamaps.md"),
    ),
    ("erosion", include_str!("../../../../docs/nodes/erosion.md")),
    ("form3d", include_str!("../../../../docs/nodes/form3d.md")),
    ("ice", include_str!("../../../../docs/nodes/ice.md")),
    ("import", include_str!("../../../../docs/nodes/import.md")),
    (
        "landform",
        include_str!("../../../../docs/nodes/landform.md"),
    ),
    ("life", include_str!("../../../../docs/nodes/life.md")),
    ("paint", include_str!("../../../../docs/nodes/paint.md")),
    ("path", include_str!("../../../../docs/nodes/path.md")),
    ("render", include_str!("../../../../docs/nodes/render.md")),
    ("rock", include_str!("../../../../docs/nodes/rock.md")),
    ("route", include_str!("../../../../docs/nodes/route.md")),
    ("surface", include_str!("../../../../docs/nodes/surface.md")),
    ("water", include_str!("../../../../docs/nodes/water.md")),
    ("weather", include_str!("../../../../docs/nodes/weather.md")),
];

/// What the docs page says about one node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocSection {
    /// The tips, one sentence each.
    pub tips: Vec<String>,
    /// The caption of the example picture ("Ridged noise: sharp crests, 3.5 km apart.").
    pub example: Option<String>,
    /// The long texts, when the section has them.
    pub text: Option<PageText>,
}

/// The sections of the docs pages, by node type id.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeDocs {
    sections: BTreeMap<String, DocSection>,
}

impl NodeDocs {
    /// Parse docs pages given as (pack, file content).
    pub fn parse(pages: &[(&str, &str)]) -> NodeDocs {
        let mut sections = BTreeMap::new();
        for (_, text) in pages {
            sections.extend(parse_page(text));
        }
        NodeDocs { sections }
    }

    /// The built-in pages ([`DOCS`]), parsed once.
    pub fn builtin() -> &'static NodeDocs {
        static DOCS_TABLE: OnceLock<NodeDocs> = OnceLock::new();
        DOCS_TABLE.get_or_init(|| NodeDocs::parse(&DOCS))
    }

    /// The section of a node type, if its docs page has one.
    pub fn section(&self, type_id: &str) -> Option<&DocSection> {
        self.sections.get(type_id)
    }
}

/// The sections of one docs page, by the example markers in it.
fn parse_page(text: &str) -> Vec<(String, DocSection)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let Some(type_id) = example_marker(line) else {
            continue;
        };
        let start = (0..=at)
            .rev()
            .find(|&i| lines[i].starts_with("# ") || lines[i].starts_with("## "))
            .unwrap_or(0);
        let end = (at + 1..lines.len())
            .find(|&i| lines[i].starts_with("## "))
            .unwrap_or(lines.len());
        let section = &lines[start..end];
        out.push((
            type_id.to_string(),
            DocSection {
                tips: tips_of(section),
                example: lines.get(at + 1..end).and_then(example_caption),
                text: PageText::find(section, type_id),
            },
        ));
    }
    out
}

/// The type id of an example marker line `<!-- example: <type id> -->`.
fn example_marker(line: &str) -> Option<&str> {
    line.trim()
        .strip_prefix("<!-- example: ")?
        .strip_suffix(" -->")
        .map(str::trim)
}

/// The `- ` lines between the tips markers of a section.
fn tips_of(section: &[&str]) -> Vec<String> {
    let Some(start) = section.iter().position(|l| l.trim() == TIPS_START) else {
        return Vec::new();
    };
    section[start + 1..]
        .iter()
        .take_while(|l| l.trim() != TIPS_END)
        .filter_map(|l| l.trim().strip_prefix("- "))
        .map(|s| s.trim().to_string())
        .collect()
}

/// The caption of the first example picture: the text after `): ` in a line
/// `*Example (<file>): <caption>*`.
fn example_caption(lines: &[&str]) -> Option<String> {
    lines.iter().find_map(|l| {
        let body = l.trim().strip_prefix("*Example (")?.strip_suffix('*')?;
        let (_, caption) = body.split_once("): ")?;
        Some(caption.trim().to_string())
    })
}

/// The problems of a list of tips: the count ([`SENTENCES`]), the words of each sentence
/// (at most [`MAX_SENTENCE_WORDS`]) and the final period. Empty when the tips are good.
pub fn check_tips(tips: &[String]) -> Vec<String> {
    let mut errors = Vec::new();
    if !SENTENCES.contains(&tips.len()) {
        errors.push(format!(
            "{} tips; {} to {}",
            tips.len(),
            SENTENCES.start(),
            SENTENCES.end()
        ));
    }
    for t in tips {
        let words = t.split_whitespace().count();
        if words > MAX_SENTENCE_WORDS {
            errors.push(format!(
                "{words} words in {t:?}; at most {MAX_SENTENCE_WORDS}"
            ));
        }
        if !t.ends_with('.') {
            errors.push(format!("{t:?} must end with a period"));
        }
    }
    errors
}

/// The word of a port kind, as the graph shows it.
pub fn kind_word(kind: PortKind) -> &'static str {
    match kind {
        PortKind::Height => "Height",
        PortKind::Mask => "Mask",
        PortKind::Scalar => "Scalar",
        PortKind::Vector2 => "Vector",
        PortKind::Color => "Color",
        PortKind::Path => "Path",
        PortKind::Points => "Points",
        PortKind::Masks => "Mask set",
    }
}

/// What a port kind carries, in one or two short sentences (design G.2).
pub fn kind_sentence(kind: PortKind) -> &'static str {
    match kind {
        PortKind::Height => "Heights in metres.",
        PortKind::Mask => "A value from 0 to 1 at each point. White is 1, black is 0.",
        PortKind::Scalar => "One number at each point.",
        PortKind::Vector2 => "A direction at each point.",
        PortKind::Color => "A color at each point.",
        PortKind::Path => "Lines and curves, such as roads and rivers.",
        PortKind::Points => "Single points, such as trees and rocks.",
        PortKind::Masks => "Many named masks in one wire.",
    }
}

/// One port on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortLine {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: PortKind,
    /// An input that the node needs (always false for an output).
    pub required: bool,
    /// An input that takes many wires (always false for an output).
    pub many: bool,
    /// What comes in or goes out here (`None`: not described yet).
    pub text: Option<String>,
}

impl PortLine {
    /// The words after the label: "Height, required, one wire" for an input, "Height" for an
    /// output.
    pub fn summary(&self, input: bool) -> String {
        if !input {
            return kind_word(self.kind).to_string();
        }
        let need = if self.required {
            "required"
        } else {
            "optional"
        };
        let wires = if self.many { "many wires" } else { "one wire" };
        format!("{}, {need}, {wires}", kind_word(self.kind))
    }

    /// The sentences under the label: the kind sentence, and for a Scalar input that it also
    /// takes Height and Mask wires.
    pub fn detail(&self, input: bool) -> String {
        let s = kind_sentence(self.kind);
        if input && self.kind == PortKind::Scalar {
            format!("{s} Takes Height and Mask wires too.")
        } else {
            s.to_string()
        }
    }
}

/// One setting (parameter) on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingLine {
    pub spec: &'static ParamSpec,
    /// What the setting changes (`None`: not described yet).
    pub effect: Option<String>,
    /// The values of its try buttons.
    pub tries: Vec<TryValue>,
}

/// A node that is like the node of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimilarNode {
    pub type_id: String,
    pub label: String,
    /// What this other node does.
    pub text: String,
}

/// One common link to or from the node of a page: the other node and the two ports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainStep {
    /// The other node's type id (the link of the page opens its page).
    pub type_id: String,
    /// The other node's label.
    pub label: String,
    /// The label of the output that the wire starts at.
    pub from_port: String,
    /// The label of the input that the wire ends at.
    pub to_port: String,
    /// Why the two nodes go together (one sentence).
    pub why: String,
}

impl ChainStep {
    /// "Height to Value. Palette Map colors the stream beds."
    pub fn line(&self) -> String {
        format!("{} to {}. {}", self.from_port, self.to_port, self.why)
    }
}

/// The node guide page of one node type.
#[derive(Clone, Debug, PartialEq)]
pub struct GuidePage {
    pub type_id: &'static str,
    pub label: &'static str,
    /// The pack: the part of the type id before the dot.
    pub pack: &'static str,
    pub category: &'static str,
    /// "What it does": the help text of the node definition.
    pub what: &'static str,
    pub inputs: Vec<PortLine>,
    pub outputs: Vec<PortLine>,
    /// At most [`MAIN_SETTINGS`]: the settings with a try value, then the first settings that the
    /// inspector shows for the defaults.
    pub main_settings: Vec<SettingLine>,
    /// The other parameters ("All settings").
    pub more_settings: Vec<SettingLine>,
    /// Nodes that usually come before this one ("Comes after").
    pub after: Vec<ChainStep>,
    /// Nodes that usually come after this one ("Goes before").
    pub before: Vec<ChainStep>,
    /// The tips of the docs page.
    pub tips: Vec<String>,
    /// The caption of the example picture of the docs page.
    pub example: Option<String>,
    /// What to look for in the view.
    pub look: Option<String>,
    pub how: Option<String>,
    pub when: Option<String>,
    pub not: Option<String>,
    pub similar: Vec<SimilarNode>,
}

/// The tooltip of a control that opens the Node guide on a node (the link "Open in Node Guide"):
/// "Node guide for <label>".
pub fn guide_label(label: &str) -> String {
    format!("Node guide for {label}")
}

/// The pack of a type id: the part before the dot.
pub fn pack_of(type_id: &str) -> &str {
    type_id.split_once('.').map_or(type_id, |(p, _)| p)
}

/// The guide page of `spec`.
pub fn page(
    spec: &'static NodeSpec,
    reg: &Registry,
    chains: &Chains,
    docs: &NodeDocs,
) -> GuidePage {
    let section = docs.section(spec.type_id).cloned().unwrap_or_default();
    let text = section.text.unwrap_or_default();
    let port = |id: &str, input: bool| text.port(id, input).map(str::to_string);
    let mut inputs: Vec<PortLine> = spec
        .inputs
        .iter()
        .map(|i| PortLine {
            id: i.id,
            label: i.label,
            kind: i.kind,
            required: i.required,
            many: i.variadic,
            text: port(i.id, true),
        })
        .collect();
    if spec.maskable {
        // the input that the program adds to a node with a mask; the graph calls it Mask
        inputs.push(PortLine {
            id: FX_MASK,
            label: "Mask",
            kind: PortKind::Mask,
            required: false,
            many: false,
            text: port(FX_MASK, true),
        });
    }
    let outputs = spec
        .outputs
        .iter()
        .map(|o| PortLine {
            id: o.id,
            label: o.label,
            kind: o.kind,
            required: false,
            many: false,
            text: port(o.id, false),
        })
        .collect();
    let (main_settings, more_settings) = settings(spec, &text);
    let similar = text.similar.iter().filter_map(|(id, what)| {
        Some(SimilarNode {
            type_id: id.clone(),
            label: reg.spec(id)?.label.to_string(),
            text: what.clone(),
        })
    });
    GuidePage {
        type_id: spec.type_id,
        label: spec.label,
        pack: pack_of(spec.type_id),
        category: spec.category,
        what: spec.help,
        inputs,
        outputs,
        main_settings,
        more_settings,
        after: chain_steps(reg, chains, spec.type_id, Toward::Before),
        before: chain_steps(reg, chains, spec.type_id, Toward::After),
        tips: section.tips,
        example: section.example,
        similar: similar.collect(),
        look: text.look,
        how: text.how,
        when: text.when,
        not: text.not,
    }
}

/// The main settings (see [`GuidePage::main_settings`]) and the others. Hidden parameters are
/// left out of both.
fn settings(spec: &'static NodeSpec, text: &PageText) -> (Vec<SettingLine>, Vec<SettingLine>) {
    let defaults = Params::defaults(spec.params);
    let mut lines: Vec<SettingLine> = (spec.params.iter())
        .filter(|p| p.ui != UiHint::Hidden)
        .map(|p| SettingLine {
            spec: p,
            effect: text.effect(p.id).map(str::to_string),
            tries: (text.tries.iter())
                .filter(|t| t.setting == p.id)
                .filter_map(|t| TryValue::read(spec, t).ok())
                .collect(),
        })
        .collect();
    let mut main = Vec::new();
    let mut take = |wanted: &dyn Fn(&SettingLine) -> bool| {
        if main.len() < MAIN_SETTINGS
            && let Some(at) = lines.iter().position(wanted)
        {
            main.push(lines.remove(at));
        }
    };
    for t in &text.tries {
        take(&|l| l.spec.id == t.setting);
    }
    for _ in 0..MAIN_SETTINGS {
        take(&|l| l.spec.visible_when.is_none_or(|c| c.eval(&defaults)));
    }
    (main, lines)
}

/// Which side of the node the chain steps are on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Toward {
    /// The links that end at the node: the nodes before it.
    Before,
    /// The links that start at the node: the nodes after it.
    After,
}

/// The chain links to or from `type_id`, in file order, as steps with labels. Links to a type
/// that is not registered are left out.
fn chain_steps(reg: &Registry, chains: &Chains, type_id: &str, toward: Toward) -> Vec<ChainStep> {
    chains
        .chains
        .iter()
        .filter(|c| match toward {
            Toward::Before => c.to.type_id == type_id,
            Toward::After => c.from.type_id == type_id,
        })
        .filter_map(|c| step(reg, c, toward))
        .collect()
}

fn step(reg: &Registry, c: &ChainLink, toward: Toward) -> Option<ChainStep> {
    let from = reg.spec(&c.from.type_id)?;
    let to = reg.spec(&c.to.type_id)?;
    let other = if toward == Toward::Before { from } else { to };
    Some(ChainStep {
        type_id: other.type_id.to_string(),
        label: other.label.to_string(),
        from_port: from.output(&c.from.port)?.label.to_string(),
        to_port: to.input(&c.to.port)?.label.to_string(),
        why: c.why.clone(),
    })
}

/// The nodes of one pack in the guide's list.
#[derive(Clone, Debug)]
pub struct PackGroup {
    pub pack: &'static str,
    pub specs: Vec<&'static NodeSpec>,
}

/// Every registered node whose label, pack, category, type id or tags contain `query` (any
/// case), grouped by pack. Packs and the nodes in a pack are sorted by name.
pub fn search(reg: &Registry, query: &str) -> Vec<PackGroup> {
    let q = query.trim().to_lowercase();
    let mut specs: Vec<&'static NodeSpec> = reg
        .iter()
        .map(|n| n.spec())
        .filter(|s| q.is_empty() || matches_query(s, &q))
        .collect();
    specs.sort_by_key(|s| (pack_of(s.type_id), s.label));
    let mut groups: Vec<PackGroup> = Vec::new();
    for s in specs {
        let pack = pack_of(s.type_id);
        match groups.last_mut() {
            Some(g) if g.pack == pack => g.specs.push(s),
            _ => groups.push(PackGroup {
                pack,
                specs: vec![s],
            }),
        }
    }
    groups
}

/// Whether a lower-case `query` is in the label, pack, category, type id or tags of `s`.
pub fn matches_query(s: &NodeSpec, query: &str) -> bool {
    [s.label, s.category, s.type_id]
        .iter()
        .chain(s.tags.iter())
        .any(|t| t.to_lowercase().contains(query))
}

/// The example project of a node type, `<examples>/<type id>.terrane`, if it is there. The
/// folder is `$TERRANE_ASSETS/examples`, else the first `assets/examples` above the program
/// or the working folder.
pub fn example_path(type_id: &str) -> Option<PathBuf> {
    let file = format!("{type_id}.terrane");
    examples_dir().map(|d| d.join(file)).filter(|p| p.is_file())
}

fn examples_dir() -> Option<PathBuf> {
    if let Some(a) = std::env::var_os("TERRANE_ASSETS") {
        let d = PathBuf::from(a).join("examples");
        return d.is_dir().then_some(d);
    }
    let starts = [std::env::current_exe().ok(), std::env::current_dir().ok()];
    starts
        .into_iter()
        .flatten()
        .find_map(|s| examples_above(&s))
}

/// The first `assets/examples` folder at or above `start`.
fn examples_above(start: &Path) -> Option<PathBuf> {
    start.ancestors().find_map(|a| {
        let d = a.join("assets").join("examples");
        d.is_dir().then_some(d)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    const PAGE: &str = "# Pack demo (N99)

Intro.

<!-- example: demo.one -->
*Example (`assets/examples/demo.one.terrane`): One hill.*
<!-- /example -->

<!-- guide-tips -->
Tips:

- Use it first.
- Connect it to Two.
<!-- /guide-tips -->

## Two

<!-- example: demo.two -->
*Example (`assets/examples/demo.two.terrane`): Two hills.*
<!-- /example -->

Text.

### More

<!-- guide-tips -->
- Use it after One.
<!-- /guide-tips -->

## Three

<!-- example: demo.three -->
";

    #[test]
    fn a_section_runs_from_its_heading_to_the_next_level_two_heading() {
        let d = NodeDocs::parse(&[("demo", PAGE)]);
        let one = d.section("demo.one").expect("intro section");
        assert_eq!(one.tips, ["Use it first.", "Connect it to Two."]);
        assert_eq!(one.example.as_deref(), Some("One hill."));
        let two = d.section("demo.two").expect("section two");
        assert_eq!(two.tips, ["Use it after One."]);
        assert_eq!(two.example.as_deref(), Some("Two hills."));
        let three = d.section("demo.three").expect("section three");
        assert!(three.tips.is_empty() && three.example.is_none());
        assert!(d.section("demo.four").is_none());
    }

    #[test]
    fn the_tip_check_counts_sentences_words_and_periods() {
        let ok = vec!["Use it first.".to_string()];
        assert!(check_tips(&ok).is_empty());
        assert!(!check_tips(&[]).is_empty());
        let long = vec![format!("{}.", ["word"; 21].join(" "))];
        assert!(check_tips(&long)[0].contains("21 words"));
        let no_period = vec!["Use it".to_string()];
        assert!(check_tips(&no_period)[0].contains("period"));
        let five = vec!["A.".to_string(); 5];
        assert!(check_tips(&five)[0].contains("5 tips"));
    }

    #[test]
    fn every_registered_node_has_a_docs_section_with_good_tips_and_an_example() {
        let reg = registry();
        let docs = NodeDocs::builtin();
        let mut errors = Vec::new();
        for n in reg.iter() {
            let id = n.spec().type_id;
            match docs.section(id) {
                None => errors.push(format!("{id}: no section in docs/nodes/{}.md", pack_of(id))),
                Some(s) => {
                    errors.extend(
                        check_tips(&s.tips)
                            .into_iter()
                            .map(|e| format!("{id}: {e}")),
                    );
                    if s.example.is_none() {
                        errors.push(format!("{id}: no example caption"));
                    }
                }
            }
        }
        assert!(errors.is_empty(), "{}", errors.join("\n"));
        assert_eq!(DOCS.len(), 21);
    }

    /// A new node type needs a page before a release: this test names each one without.
    #[test]
    fn every_registered_node_has_a_complete_guide_page() {
        let reg = registry();
        let mut errors = Vec::new();
        for n in reg.iter() {
            let s = n.spec();
            let file = format!("docs/nodes/{}.md", pack_of(s.type_id));
            match NodeDocs::builtin().section(s.type_id).map(|d| &d.text) {
                Some(Some(text)) => {
                    let problems = text.check(s, |id| reg.spec(id).is_some());
                    errors.extend(problems.iter().map(|p| format!("{}: {p}", s.type_id)));
                }
                _ => errors.push(format!(
                    "{}: this node type has no guide-page block in {file}",
                    s.type_id
                )),
            }
        }
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }

    #[test]
    fn the_settings_with_a_try_value_are_the_main_settings() {
        let reg = registry();
        for n in reg.iter() {
            let s = n.spec();
            let p = page(s, &reg, Chains::builtin(), NodeDocs::builtin());
            let shown = s.params.iter().filter(|p| p.ui != UiHint::Hidden).count();
            assert_eq!(p.main_settings.len() + p.more_settings.len(), shown);
            for l in &p.more_settings {
                assert!(l.tries.is_empty(), "{} {}", s.type_id, l.spec.id);
            }
        }
    }

    #[test]
    fn every_page_builds_with_what_it_does_and_its_ports() {
        let reg = registry();
        for n in reg.iter() {
            let s = n.spec();
            let p = page(s, &reg, Chains::builtin(), NodeDocs::builtin());
            assert!(!p.what.trim().is_empty(), "{}: no help text", s.type_id);
            assert_eq!(p.inputs.len(), s.inputs.len() + usize::from(s.maskable));
            assert_eq!(p.outputs.len(), s.outputs.len());
            assert!(p.main_settings.len() <= MAIN_SETTINGS);
            assert!(!p.tips.is_empty(), "{}: no tips", s.type_id);
            assert_eq!(p.pack, s.type_id.split('.').next().unwrap_or_default());
        }
    }

    #[test]
    fn every_node_of_the_chains_table_has_a_page_and_its_links_resolve() {
        let reg = registry();
        let chains = Chains::builtin();
        for c in &chains.chains {
            for t in [&c.from.type_id, &c.to.type_id] {
                let s = reg
                    .spec(t)
                    .unwrap_or_else(|| panic!("{t} is not registered"));
                let p = page(s, &reg, chains, NodeDocs::builtin());
                assert!(
                    !p.after.is_empty() || !p.before.is_empty(),
                    "{t}: no chain step"
                );
            }
            let from = reg.spec(&c.from.type_id).expect("registered");
            let p = page(from, &reg, chains, NodeDocs::builtin());
            assert!(
                p.before
                    .iter()
                    .any(|s| s.type_id == c.to.type_id && s.why == c.why),
                "{} -> {}: not on the page",
                c.from.type_id,
                c.to.type_id
            );
        }
    }

    #[test]
    fn the_hydraulic_erosion_page_names_its_chain_with_port_labels() {
        let reg = registry();
        let s = reg.spec("erosion.hydraulic_erosion").expect("registered");
        let p = page(s, &reg, Chains::builtin(), NodeDocs::builtin());
        assert_eq!(p.label, "Hydraulic Erosion");
        assert_eq!(p.pack, "erosion");
        assert!(p.after.iter().any(|s| s.label == "Field Math"));
        let flow = p
            .before
            .iter()
            .find(|s| s.label == "Palette Map" && s.from_port == "Flow")
            .expect("Flow to Palette Map");
        assert_eq!(flow.to_port, "Flow");
        assert!(flow.line().starts_with("Flow to Flow. "));
        assert_eq!(p.inputs[0].summary(true), "Height, required, one wire");
        assert_eq!(p.outputs[0].summary(false), "Height");
        assert_eq!(p.main_settings.len(), MAIN_SETTINGS);
        assert_eq!(p.main_settings[0].spec.label, "Iterations");
        assert_eq!(p.main_settings[0].tries[0].label, "80");
        assert!(!p.more_settings.is_empty());
    }

    #[test]
    fn port_lines_say_the_kind_the_need_and_the_wires() {
        let reg = registry();
        let s = reg.spec("color.palette_map").expect("registered");
        let p = page(s, &reg, Chains::builtin(), NodeDocs::builtin());
        let value = &p.inputs[0];
        assert_eq!(value.summary(true), "Scalar, required, one wire");
        assert_eq!(
            value.detail(true),
            "One number at each point. Takes Height and Mask wires too."
        );
        let out = reg.spec("basic.output").expect("registered");
        let p = page(out, &reg, Chains::builtin(), NodeDocs::builtin());
        let layers = p.inputs.iter().find(|i| i.id == "layers").expect("layers");
        assert_eq!(layers.summary(true), "Mask, optional, many wires");
        assert_eq!(layers.detail(true), kind_sentence(PortKind::Mask));
    }

    #[test]
    fn kind_words_and_sentences_cover_every_kind() {
        for k in [
            PortKind::Height,
            PortKind::Mask,
            PortKind::Scalar,
            PortKind::Vector2,
            PortKind::Color,
            PortKind::Path,
            PortKind::Points,
            PortKind::Masks,
        ] {
            assert!(!kind_word(k).is_empty());
            let s = kind_sentence(k);
            assert!(s.ends_with('.') && s.split_whitespace().count() <= MAX_SENTENCE_WORDS);
        }
        assert_eq!(kind_word(PortKind::Masks), "Mask set");
    }

    #[test]
    fn the_search_groups_by_pack_and_matches_label_category_type_id_and_tags() {
        let reg = registry();
        let all = search(&reg, "");
        assert_eq!(all.len(), 21);
        assert_eq!(all.iter().map(|g| g.specs.len()).sum::<usize>(), reg.len());
        let packs: Vec<&str> = all.iter().map(|g| g.pack).collect();
        let mut sorted = packs.clone();
        sorted.sort_unstable();
        assert_eq!(packs, sorted);
        let erosion = search(&reg, "EROSION");
        assert!(erosion.iter().any(|g| g.pack == "erosion"));
        let tagged = search(&reg, "convert");
        assert!(
            tagged
                .iter()
                .flat_map(|g| &g.specs)
                .any(|s| s.type_id == "basic.convert")
        );
        assert!(search(&reg, "no such node at all").is_empty());
        assert_eq!(pack_of("basic.noise"), "basic");
        assert_eq!(pack_of("nodot"), "nodot");
        assert_eq!(guide_label("Water Bodies"), "Node guide for Water Bodies");
    }

    #[test]
    fn the_example_of_a_node_is_found_in_the_assets() {
        // the tests run in the crate folder; `assets/examples` is above it
        assert!(example_path("basic.noise").is_some_and(|p| p.ends_with("basic.noise.terrane")));
        assert!(example_path("demo.no_such_node").is_none());
    }
}
