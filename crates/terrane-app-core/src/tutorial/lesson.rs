//! Lessons of the guided tutorial (design C.3, C.8): the data of `assets/tutorials/*.json`, its
//! parser and its validation.
//!
//! A lesson is a list of steps. Each step has a title, one to four body sentences in
//! ASD-STE100 style (imperative, one instruction per sentence, at most 20 words), an optional
//! target that the card outlines, the words that name the target ("Look for: ..."), the
//! condition that completes it and optional extras (a condition that skips it, a checkpoint mark
//! for resuming, a button that runs an action). [`validate`] checks a lesson against the node
//! registry, the action list and the names the app knows; a lesson with errors is never run.

use serde::{Deserialize, Deserializer};
use serde_json::Value;
use terrane_core::data::Connect;
use terrane_core::params::ParamKind;
use terrane_core::registry::Registry;

use super::condition::{Condition, EdgeEnd};
use crate::action::{ACTIONS, ViewLayer, info};
use crate::automation::script::{Target, parse_target};
use crate::guide::maps::{MapType, Maps};

/// Fewest and most steps of a lesson.
pub const STEPS: std::ops::RangeInclusive<usize> = 6..=24;
/// Fewest and most minutes a lesson may announce.
pub const MINUTES: std::ops::RangeInclusive<u32> = 5..=15;
/// Fewest and most body sentences of a step.
pub const SENTENCES: std::ops::RangeInclusive<usize> = 1..=4;
/// Most words of a body sentence (ASD-STE100 rule 5.1 for procedures).
pub const MAX_SENTENCE_WORDS: usize = 20;
/// Most words of a lesson or step title.
pub const MAX_TITLE_WORDS: usize = 6;

/// What a step points at: a control by its label (as in UI scripts), a pane, or the first node
/// card of a type (or one port of that card).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LessonTarget {
    /// A HitRegistry entry by label, narrowed by role and pane.
    Label {
        label: String,
        role: Option<String>,
        pane: Option<String>,
    },
    /// A pane (`viewport`, `editor`, `inspector`, `sidebar`).
    Pane { pane: String },
    /// The card of the first node of this type in the graph (of the node with `key` in a map
    /// graph), or with `port` one of its ports by its HitRegistry name (`in:a`, `out:height`).
    NodeType {
        node_type: String,
        key: Option<String>,
        port: Option<String>,
    },
}

impl LessonTarget {
    /// Parse the script target syntax (`label`, `role`, `pane`) or
    /// `{"node_type": .., "key": .., "port": ..}` (`key` and `port` optional).
    pub fn parse(v: &Value) -> Result<Self, String> {
        if let Some(t) = v.get("node_type") {
            let text = |k: &str| v.get(k).map(|t| t.as_str().map(str::to_string).ok_or(()));
            let (key, port) = (text("key").transpose(), text("port").transpose());
            let known = |k: &String| ["node_type", "key", "port"].contains(&k.as_str());
            let only_keys = v.as_object().is_some_and(|o| o.keys().all(known));
            return match (t.as_str(), key, port) {
                (Some(t), Ok(key), Ok(port)) if only_keys => Ok(LessonTarget::NodeType {
                    node_type: t.to_string(),
                    key,
                    port,
                }),
                _ => Err("target: `node_type` takes only `key` and `port`, all text".into()),
            };
        }
        match parse_target(v)? {
            Target::Label {
                label,
                role,
                pane,
                index: None,
                uv: None,
            } => Ok(LessonTarget::Label { label, role, pane }),
            Target::Pane { pane, .. } if v.get("uv").is_none() => Ok(LessonTarget::Pane { pane }),
            _ => Err("target: lessons use label (role, pane), pane or node_type".into()),
        }
    }

    /// The script target of a label or pane target (`None` for a node type: the card finds the
    /// node first).
    pub fn script_target(&self) -> Option<Target> {
        match self {
            LessonTarget::Label { label, role, pane } => Some(Target::Label {
                label: label.clone(),
                role: role.clone(),
                pane: pane.clone(),
                index: None,
                uv: None,
            }),
            LessonTarget::Pane { pane } => Some(Target::Pane {
                pane: pane.clone(),
                uv: egui::Vec2::splat(0.5),
            }),
            LessonTarget::NodeType { .. } => None,
        }
    }

    /// A stable text key (for [`super::condition::Facts::shown`]).
    pub fn key(&self) -> String {
        match self {
            LessonTarget::Label { label, role, pane } => format!(
                "label:{label}|{}|{}",
                role.as_deref().unwrap_or(""),
                pane.as_deref().unwrap_or("")
            ),
            LessonTarget::Pane { pane } => format!("pane:{pane}"),
            LessonTarget::NodeType {
                node_type,
                key,
                port,
            } => {
                let part = |c: char, t: &Option<String>| {
                    t.as_ref().map_or(String::new(), |t| format!("{c}{t}"))
                };
                format!("node_type:{node_type}{}{}", part('#', key), part('|', port))
            }
        }
    }
}

impl<'de> Deserialize<'de> for LessonTarget {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let v = Value::deserialize(d)?;
        LessonTarget::parse(&v).map_err(serde::de::Error::custom)
    }
}

/// A button of a step that runs an action ("Use the sample image").
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepButton {
    pub label: String,
    /// An action id of [`ACTIONS`].
    pub action: String,
    /// Its arguments; text may name `${templates}`, the templates folder.
    #[serde(default)]
    pub args: Value,
}

/// One step of a lesson.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// Stable id: progress is stored by it.
    pub id: String,
    pub title: String,
    /// One sentence each.
    pub body: Vec<String>,
    #[serde(default)]
    pub target: Option<LessonTarget>,
    /// Where the target is, in words ("Layers, in the viewport toolbar."); needed with a target.
    #[serde(default)]
    pub look_for: Option<String>,
    pub done_when: Condition,
    /// Passed at once when this holds on entry.
    #[serde(default)]
    pub skip_if: Option<Condition>,
    /// A lesson resumes at or after a checkpoint whose condition holds.
    #[serde(default)]
    pub checkpoint: bool,
    #[serde(default)]
    pub button: Option<StepButton>,
}

/// One lesson (`assets/tutorials/<id>.json`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lesson {
    /// The file stem.
    pub id: String,
    pub version: u32,
    pub title: String,
    /// About how long it takes.
    pub minutes: u32,
    /// One or two sentences for the Tutorials window.
    pub summary: Vec<String>,
    pub steps: Vec<Step>,
}

impl Lesson {
    /// Parse a lesson file.
    pub fn parse(json: &str) -> Result<Lesson, String> {
        serde_json::from_str(json).map_err(|e| format!("not a lesson: {e}"))
    }

    /// The lesson makes a type of map (the group Maps of the Tutorials window).
    pub fn is_map(&self) -> bool {
        Maps::builtin().of_lesson(&self.id).is_some()
    }

    /// The index of the step with this id.
    pub fn step_index(&self, id: &str) -> Option<usize> {
        self.steps.iter().position(|s| s.id == id)
    }
}

/// The names the app knows, for [`validate`]. A `None` list is not checked (the caller has no
/// access to it); the app's own test passes every list.
pub struct Known<'a> {
    pub registry: &'a Registry,
    /// The approved template names.
    pub templates: Option<&'a [&'a str]>,
    /// The labels of the viewport display modes.
    pub display_modes: Option<&'a [&'a str]>,
}

/// Every problem of `lesson`, each a short sentence that names the step; empty when the lesson
/// can run. `stem` is the file stem the lesson was read from.
pub fn validate(lesson: &Lesson, stem: &str, known: &Known<'_>) -> Vec<String> {
    let mut errors = Vec::new();
    if lesson.id != stem {
        errors.push(format!(
            "the id {:?} is not the file name {stem:?}",
            lesson.id
        ));
    }
    if lesson.version == 0 {
        errors.push("the version must be 1 or more".into());
    }
    if !STEPS.contains(&lesson.steps.len()) {
        errors.push(format!(
            "{} steps; a lesson has {} to {}",
            lesson.steps.len(),
            STEPS.start(),
            STEPS.end()
        ));
    }
    if !MINUTES.contains(&lesson.minutes) {
        errors.push(format!(
            "{} minutes is outside {} to {}",
            lesson.minutes,
            MINUTES.start(),
            MINUTES.end()
        ));
    }
    check_title(&lesson.title, "the lesson title", &mut errors);
    check_sentences(&lesson.summary, "the summary", &mut errors);
    if lesson.steps.first().is_some_and(|s| !s.checkpoint) {
        errors.push("step 1 must be a checkpoint".into());
    }
    for (i, step) in lesson.steps.iter().enumerate() {
        let at = format!("step {} ({})", i + 1, step.id);
        if lesson.steps[..i].iter().any(|s| s.id == step.id) {
            errors.push(format!("{at}: the id is used twice"));
        }
        check_step(step, &at, known, &mut errors);
        check_keys(
            step,
            &at,
            Maps::builtin().of_lesson(&lesson.id),
            &mut errors,
        );
    }
    errors
}

fn check_step(step: &Step, at: &str, known: &Known<'_>, errors: &mut Vec<String>) {
    check_title(&step.title, &format!("{at}: the title"), errors);
    check_sentences(&step.body, &format!("{at}: the body"), errors);
    match (&step.target, &step.look_for) {
        (Some(_), None) => errors.push(format!("{at}: a target needs look_for")),
        (None, Some(_)) => errors.push(format!("{at}: look_for without a target")),
        (Some(target), Some(words)) => {
            check_sentences(
                std::slice::from_ref(words),
                &format!("{at}: look_for"),
                errors,
            );
            check_target(target, at, known, errors);
        }
        (None, None) => {}
    }
    for c in step.done_when.walk() {
        check_condition(c, at, known, errors);
    }
    for c in step.skip_if.iter().flat_map(Condition::walk) {
        if matches!(c, Condition::Manual | Condition::Sequence { .. }) {
            errors.push(format!("{at}: skip_if cannot be manual or a sequence"));
        }
        check_condition(c, at, known, errors);
    }
    if step
        .done_when
        .children()
        .iter()
        .any(|c| matches!(c, Condition::Manual))
    {
        errors.push(format!("{at}: manual only stands alone"));
    }
    if let Some(b) = &step.button {
        check_title(&b.label, &format!("{at}: the button label"), errors);
        match info(&b.action) {
            None => errors.push(format!("{at}: unknown action {:?}", b.action)),
            Some(_) => {
                let args = expand_args(&b.args, "/templates");
                if let Err(e) = crate::action::Action::from_id(&b.action, &args) {
                    errors.push(format!("{at}: the button: {e}"));
                }
            }
        }
    }
}

/// Every `key` of a step is a node of the map of the lesson, of the type that stands beside it.
fn check_keys(step: &Step, at: &str, map: Option<&MapType>, errors: &mut Vec<String>) {
    let mut check = |key: &Option<String>, type_id: Option<&String>| {
        let Some(key) = key else { return };
        let node = map.and_then(|m| m.nodes.iter().find(|n| &n.key == key));
        if node.is_none_or(|n| type_id.is_some_and(|t| &n.type_id != t)) {
            errors.push(format!(
                "{at}: no node {key:?} of type {type_id:?} in the map"
            ));
        }
    };
    if let Some(LessonTarget::NodeType { node_type, key, .. }) = &step.target {
        check(key, Some(node_type));
    }
    let conditions = step.done_when.walk().into_iter();
    for c in conditions.chain(step.skip_if.iter().flat_map(Condition::walk)) {
        match c {
            Condition::NodeSelected { type_id, key } | Condition::NodeViewed { type_id, key } => {
                check(key, type_id.as_ref());
            }
            Condition::ParamChanged { type_id, key, .. }
            | Condition::ParamIs { type_id, key, .. } => check(key, Some(type_id)),
            Condition::BypassIs { key, .. } => check(&Some(key.clone()), None),
            _ => {}
        }
    }
}

fn check_condition(c: &Condition, at: &str, known: &Known<'_>, errors: &mut Vec<String>) {
    let mut node_type = |t: &str| {
        if known.registry.spec(t).is_none() {
            errors.push(format!("{at}: unknown node type {t:?}"));
        }
    };
    match c {
        Condition::NodeAdded { type_id }
        | Condition::NodeExists { type_id }
        | Condition::NodeMissing { type_id } => node_type(type_id),
        Condition::NodeSelected { type_id, .. } | Condition::NodeViewed { type_id, .. } => {
            type_id.iter().for_each(|t| node_type(t));
        }
        Condition::ParamChanged { type_id, param, .. } => match known.registry.spec(type_id) {
            None => errors.push(format!("{at}: unknown node type {type_id:?}")),
            Some(spec) if spec.param(param).is_none() => {
                errors.push(format!("{at}: {type_id} has no parameter {param:?}"));
            }
            Some(_) => {}
        },
        Condition::ParamIs {
            type_id,
            param,
            value,
            ..
        } => check_param_is(type_id, param, value, at, known, errors),
        Condition::EdgeAdded { from, to } => check_edge(from, to, at, known, errors),
        Condition::DocumentOpened {
            template: Some(name),
        } => {
            if known.templates.is_some_and(|t| !t.contains(&name.as_str())) {
                errors.push(format!("{at}: unknown template {name:?}"));
            }
        }
        Condition::LayerIs { layer, .. } | Condition::LayerToggled { layer } => {
            if !ViewLayer::ALL.iter().any(|l| l.key() == layer) {
                errors.push(format!("{at}: unknown layer {layer:?}"));
            }
        }
        Condition::DisplayModeIs { mode } => {
            if known
                .display_modes
                .is_some_and(|m| !m.contains(&mode.as_str()))
            {
                errors.push(format!("{at}: unknown display mode {mode:?}"));
            }
        }
        Condition::TabIs { pane, .. } => {
            if !["sidebar", "inspector", "editor"].contains(&pane.as_str()) {
                errors.push(format!("{at}: tab_is knows sidebar, inspector and editor"));
            }
        }
        Condition::ActionRan { id, .. } if !ACTIONS.iter().any(|a| a.id == id) => {
            errors.push(format!("{at}: unknown action {id:?}"));
        }
        Condition::UiShown { target } => check_target(target, at, known, errors),
        Condition::All { of } | Condition::Any { of } | Condition::Sequence { of }
            if of.len() < 2 =>
        {
            errors.push(format!(
                "{at}: all, any and sequence need two parts or more"
            ));
        }
        _ => {}
    }
}

/// A `param_is`: the type and the parameter exist, and an Enum value is one of its option ids.
fn check_param_is(
    type_id: &str,
    param: &str,
    value: &Value,
    at: &str,
    known: &Known<'_>,
    errors: &mut Vec<String>,
) {
    let Some(spec) = known.registry.spec(type_id) else {
        errors.push(format!("{at}: unknown node type {type_id:?}"));
        return;
    };
    let Some(p) = spec.param(param) else {
        errors.push(format!("{at}: {type_id} has no parameter {param:?}"));
        return;
    };
    if let ParamKind::Enum { options, .. } = &p.kind
        && !options.iter().any(|(id, _)| Some(*id) == value.as_str())
    {
        errors.push(format!(
            "{at}: {value} is not an option of {type_id} {param}"
        ));
    }
}

/// An `edge_added`: both types exist, `from` names an output and `to` an input, and the kinds
/// connect with no Convert node (a wire through one would not count).
fn check_edge(from: &EdgeEnd, to: &EdgeEnd, at: &str, known: &Known<'_>, errors: &mut Vec<String>) {
    let mut spec = |t: &str| {
        let s = known.registry.spec(t);
        if s.is_none() {
            errors.push(format!("{at}: unknown node type {t:?}"));
        }
        s
    };
    let (Some(a), Some(b)) = (spec(&from.type_id), spec(&to.type_id)) else {
        return;
    };
    let out = a.output(&from.port).map(|o| o.kind);
    let inp = b.input(&to.port).map(|i| i.kind);
    if out.is_none() {
        errors.push(format!(
            "{at}: {} has no output {:?}",
            from.type_id, from.port
        ));
    }
    if inp.is_none() {
        errors.push(format!("{at}: {} has no input {:?}", to.type_id, to.port));
    }
    if let (Some(o), Some(i)) = (out, inp)
        && o.connect_to(i) == Connect::NeedsConvert
    {
        errors.push(format!(
            "{at}: {}:{} to {}:{} needs a Convert node",
            from.type_id, from.port, to.type_id, to.port
        ));
    }
}

fn check_target(target: &LessonTarget, at: &str, known: &Known<'_>, errors: &mut Vec<String>) {
    let LessonTarget::NodeType {
        node_type, port, ..
    } = target
    else {
        return;
    };
    let Some(spec) = known.registry.spec(node_type) else {
        errors.push(format!(
            "{at}: unknown node type {node_type:?} in the target"
        ));
        return;
    };
    let found = match port.as_deref().map(|p| p.split_once(':')) {
        None => true,
        Some(Some(("in", id))) => spec.input(id).is_some(),
        Some(Some(("out", id))) => spec.output(id).is_some(),
        Some(_) => false,
    };
    if !found {
        errors.push(format!(
            "{at}: {node_type} has no port {:?} (in:<id> or out:<id>)",
            port.as_deref().unwrap_or_default()
        ));
    }
}

/// A title: one to [`MAX_TITLE_WORDS`] words, sentence case (a capital first letter), no
/// final period.
fn check_title(title: &str, what: &str, errors: &mut Vec<String>) {
    let words = title.split_whitespace().count();
    if words == 0 || words > MAX_TITLE_WORDS {
        errors.push(format!("{what} has {words} words; 1 to {MAX_TITLE_WORDS}"));
    }
    if !title.chars().next().is_some_and(char::is_uppercase) {
        errors.push(format!("{what} must start with a capital letter"));
    }
    if title.ends_with('.') {
        errors.push(format!("{what} must not end with a period"));
    }
}

/// Body sentences: [`SENTENCES`] of them, each ending with a period and at most
/// [`MAX_SENTENCE_WORDS`] words.
fn check_sentences(sentences: &[String], what: &str, errors: &mut Vec<String>) {
    if !SENTENCES.contains(&sentences.len()) {
        errors.push(format!(
            "{what} has {} sentences; 1 to {}",
            sentences.len(),
            SENTENCES.end()
        ));
    }
    for s in sentences {
        let words = s.split_whitespace().count();
        if words > MAX_SENTENCE_WORDS {
            errors.push(format!(
                "{what}: {words} words in {s:?}; at most {MAX_SENTENCE_WORDS}"
            ));
        }
        if !s.ends_with('.') {
            errors.push(format!("{what}: {s:?} must end with a period"));
        }
    }
}

/// `args` with `${templates}` in every text replaced by `templates`.
pub fn expand_args(args: &Value, templates: &str) -> Value {
    match args {
        Value::String(s) => Value::String(s.replace("${templates}", templates)),
        Value::Array(a) => Value::Array(a.iter().map(|v| expand_args(v, templates)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, v)| (k.clone(), expand_args(v, templates)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    fn step(id: &str) -> Value {
        json!({"id": id, "title": "Do a thing", "body": ["Click the button."],
               "done_when": {"kind": "manual"}})
    }

    fn lesson(steps: Vec<Value>) -> Value {
        json!({"id": "test", "version": 1, "title": "A test lesson", "minutes": 5,
               "summary": ["Learn a thing."], "steps": steps})
    }

    fn errors_of(v: Value) -> Vec<String> {
        let mut v = v;
        if let Some(first) = v["steps"].get_mut(0) {
            first["checkpoint"] = json!(true);
        }
        let lesson = Lesson::parse(&v.to_string()).expect("parses");
        let reg = registry();
        let known = Known {
            registry: &reg,
            templates: Some(&["Mountain Range"]),
            display_modes: Some(&["Lit", "Topographic"]),
        };
        validate(&lesson, "test", &known)
    }

    fn six() -> Vec<Value> {
        (0..6).map(|i| step(&format!("s{i}"))).collect()
    }

    #[test]
    fn a_good_lesson_has_no_errors() {
        assert_eq!(errors_of(lesson(six())), Vec::<String>::new());
    }

    #[test]
    fn bad_lessons_fail_with_a_clear_message() {
        let mut steps = six();
        steps[2]["body"] = json!([
            "One two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty twentyone."
        ]);
        steps[3]["id"] = json!("s0");
        steps[4]["done_when"] =
            json!({"kind": "param_changed", "type": "landform.landform", "param": "colour"});
        steps[5]["done_when"] = json!({"kind": "document_opened", "template": "Moon Base"});
        let e = errors_of(lesson(steps));
        let has = |s: &str| e.iter().any(|m| m.contains(s));
        assert!(has("step 3 (s2): the body: 21 words"), "{e:?}");
        assert!(has("step 4 (s0): the id is used twice"), "{e:?}");
        assert!(has("has no parameter \"colour\""), "{e:?}");
        assert!(has("unknown template \"Moon Base\""), "{e:?}");
        assert_eq!(e.len(), 4, "{e:?}");
        let bad_kind = lesson(vec![json!({"id": "a", "title": "A", "body": ["B."],
            "done_when": {"kind": "teleport"}})]);
        let e = Lesson::parse(&bad_kind.to_string()).expect_err("unknown kind");
        assert!(e.contains("teleport"), "{e}");
    }

    #[test]
    fn titles_counts_targets_and_buttons_are_checked() {
        let mut steps = six();
        steps[0]["title"] = json!("this title has far too many words in it.");
        steps[1]["target"] = json!({"label": "Layers", "role": "button"});
        steps[2]["target"] = json!({"node_type": "no.such"});
        steps[2]["look_for"] = json!("The node card, in the graph.");
        steps[3]["button"] = json!({"label": "Use it", "action": "file.import_path", "args": {}});
        steps[4]["done_when"] =
            json!({"kind": "all", "of": [{"kind": "manual"}, {"kind": "world_changed"}]});
        steps[5]["done_when"] = json!({"kind": "layer_is", "layer": "glitter", "on": true});
        let e = errors_of(lesson(steps));
        let has = |s: &str| e.iter().any(|m| m.contains(s));
        assert!(has("the title has 9 words"), "{e:?}");
        assert!(has("start with a capital letter"), "{e:?}");
        assert!(has("must not end with a period"), "{e:?}");
        assert!(has("a target needs look_for"), "{e:?}");
        assert!(has("unknown node type \"no.such\" in the target"), "{e:?}");
        assert!(has("needs the argument `path`"), "{e:?}");
        assert!(has("manual only stands alone"), "{e:?}");
        assert!(has("unknown layer \"glitter\""), "{e:?}");
        let e = errors_of(lesson(six()[..5].to_vec()));
        assert!(e.iter().any(|m| m.contains("5 steps")), "{e:?}");
    }

    #[test]
    fn targets_use_the_script_syntax_or_a_node_type() {
        let t =
            LessonTarget::parse(&json!({"label": "Build", "role": "button", "pane": "toolbar"}))
                .expect("label");
        assert_eq!(t.key(), "label:Build|button|toolbar");
        assert!(t.script_target().is_some());
        let p = LessonTarget::parse(&json!({"pane": "viewport"})).expect("pane");
        assert_eq!(
            p,
            LessonTarget::Pane {
                pane: "viewport".into()
            }
        );
        let n = LessonTarget::parse(&json!({"node_type": "basic.blur"})).expect("node type");
        assert!(n.script_target().is_none());
        let port = LessonTarget::parse(&json!({"node_type": "basic.blur", "port": "out:height"}))
            .expect("port");
        assert_eq!(port.key(), "node_type:basic.blur|out:height");
        assert_ne!(port.key(), n.key());
        for bad in [
            json!({"node": 3}),
            json!({"pos": [1, 2]}),
            json!({"label": "A", "index": 1}),
            json!({"node_type": "a", "role": "node"}),
            json!({"node_type": "a", "port": 3}),
            json!({"node_type": "a", "port": "in:x", "pane": "editor"}),
            json!({"label": "A", "role": "wizard"}),
        ] {
            assert!(LessonTarget::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn wires_values_and_ports_are_checked_against_the_registry() {
        let mut steps = six();
        steps[0]["done_when"] = json!({"kind": "edge_added",
            "from": {"type": "landform.landform", "port": "height"},
            "to": {"type": "basic.field_math", "port": "a"}});
        steps[1]["done_when"] = json!({"kind": "edge_added",
            "from": {"type": "landform.landform", "port": "a"},
            "to": {"type": "basic.field_math", "port": "height"}});
        steps[2]["done_when"] = json!({"kind": "edge_added",
            "from": {"type": "color.palette_map", "port": "color"},
            "to": {"type": "basic.field_math", "port": "a"}});
        steps[3]["done_when"] = json!({"kind": "param_is", "type": "water.water_bodies",
            "param": "sea", "value": "custom"});
        steps[4]["done_when"] = json!({"kind": "param_is", "type": "water.water_bodies",
            "param": "sea", "value": "ocean"});
        steps[5]["target"] = json!({"node_type": "basic.field_math", "port": "in:c"});
        steps[5]["look_for"] = json!("C, on the left side of the node.");
        let e = errors_of(lesson(steps.clone()));
        let has = |s: &str| e.iter().any(|m| m.contains(s));
        assert!(
            has("step 2 (s1): landform.landform has no output \"a\""),
            "{e:?}"
        );
        assert!(
            has("step 2 (s1): basic.field_math has no input \"height\""),
            "{e:?}"
        );
        assert!(
            has("step 3 (s2): color.palette_map:color to basic.field_math:a needs a Convert node"),
            "{e:?}"
        );
        assert!(has("step 5 (s4): \"ocean\" is not an option"), "{e:?}");
        assert!(
            has("step 6 (s5): basic.field_math has no port \"in:c\""),
            "{e:?}"
        );
        assert_eq!(e.len(), 5, "{e:?}");
        steps[5]["target"] = json!({"node_type": "basic.field_math", "port": "in:b"});
        steps[1] = step("s1");
        steps[2] = step("s2");
        steps[4] = step("s4");
        assert_eq!(errors_of(lesson(steps)), Vec::<String>::new());
    }

    #[test]
    fn button_arguments_name_the_templates_folder() {
        let a = json!({"path": "${templates}/x.png", "into": "new", "n": [1, "${templates}"]});
        assert_eq!(
            expand_args(&a, "/t"),
            json!({"path": "/t/x.png", "into": "new", "n": [1, "/t"]})
        );
    }
}
