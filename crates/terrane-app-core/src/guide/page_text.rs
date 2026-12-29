//! The long texts of a node page: the block between `<!-- guide-page -->` and
//! `<!-- /guide-page -->` in the docs section of a node ([`super::pages`] finds the section).
//!
//! Each line of the block is one text with a key in front:
//!
//! ```text
//! how: How the node works.
//! effect <setting id>: What the setting changes.
//! port <port id>: What comes in or goes out.
//! when: When to use it.
//! not: When not to use it.
//! similar <type id>: What the other node does.
//! look: What to look for in the view.
//! try <setting id>: <value>
//! with <setting id>: <other setting id> <value>
//! ```
//!
//! When an input and an output have the same id, the block has two `port` lines with that id,
//! and the input is first. A `with` line belongs to the `try` line before it: the try button
//! also changes this other setting, in the same undo step. A section with more than one node
//! writes the type id in the start mark: `<!-- guide-page: basic.send -->`.

use terrane_core::field::Unit;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::spec::NodeSpec;
use terrane_core::spec::framework::FX_MASK;

use crate::tutorial::lesson::MAX_SENTENCE_WORDS;

/// Start mark of the block of the one node of a section.
pub const PAGE_START: &str = "<!-- guide-page -->";
/// End mark of a block.
pub const PAGE_END: &str = "<!-- /guide-page -->";
/// Most words of a sentence in a block (a description: 5 more than an instruction).
pub const MAX_PAGE_WORDS: usize = MAX_SENTENCE_WORDS + 5;
/// Most try values of one node.
pub const MAX_TRIES: usize = 3;
/// Most similar nodes of one node.
pub const MAX_SIMILAR: usize = 4;

/// A value to try, as the docs write it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TryText {
    pub setting: String,
    pub value: String,
    /// Other settings that must change too: (setting id, value).
    pub with: Vec<(String, String)>,
}

/// The texts of one node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageText {
    pub how: Option<String>,
    /// (setting id, effect), in the order of the block.
    pub effects: Vec<(String, String)>,
    /// (port id, sentence): inputs, then outputs.
    pub ports: Vec<(String, String)>,
    pub when: Option<String>,
    pub not: Option<String>,
    /// (type id, what the other node does).
    pub similar: Vec<(String, String)>,
    pub look: Option<String>,
    pub tries: Vec<TryText>,
    /// Lines that are not correct.
    pub errors: Vec<String>,
}

impl PageText {
    /// The block of `type_id` in the lines of its docs section. `None` when it has none.
    pub fn find(section: &[&str], type_id: &str) -> Option<PageText> {
        let own = format!("<!-- guide-page: {type_id} -->");
        let start = section
            .iter()
            .position(|l| l.trim() == own)
            .or_else(|| section.iter().position(|l| l.trim() == PAGE_START))?;
        let lines = &section[start + 1..];
        let end = lines.iter().position(|l| l.trim() == PAGE_END);
        let mut text = Self::parse(&lines[..end.unwrap_or(lines.len())]);
        if end.is_none() {
            text.errors.push(format!("no {PAGE_END}"));
        }
        Some(text)
    }

    /// Parse the lines between the two marks.
    fn parse(lines: &[&str]) -> PageText {
        let mut p = PageText::default();
        for line in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
            if !p.take(line) {
                p.errors.push(format!("not a line of a page: {line:?}"));
            }
        }
        p
    }

    /// Take one line; false when it has no legal key.
    fn take(&mut self, line: &str) -> bool {
        let Some((key, text)) = line.split_once(": ") else {
            return false;
        };
        let text = text.trim().to_string();
        let (word, id) = key.split_once(' ').unwrap_or((key, ""));
        if id.is_empty() {
            let one = match word {
                "how" => &mut self.how,
                "when" => &mut self.when,
                "not" => &mut self.not,
                "look" => &mut self.look,
                _ => return false,
            };
            return one.replace(text).is_none();
        }
        let id = id.to_string();
        match word {
            "effect" => self.effects.push((id, text)),
            "port" => self.ports.push((id, text)),
            "similar" => self.similar.push((id, text)),
            "try" => self.tries.push(TryText {
                setting: id,
                value: text,
                with: Vec::new(),
            }),
            "with" => match (self.tries.last_mut(), text.split_once(' ')) {
                (Some(t), Some((other, value))) if t.setting == id => {
                    t.with.push((other.into(), value.trim().into()));
                }
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// The effect of a setting.
    pub fn effect(&self, setting: &str) -> Option<&str> {
        let found = self.effects.iter().find(|(id, _)| id == setting);
        found.map(|(_, t)| t.as_str())
    }

    /// The sentences of a port. Of two lines with one id, the second one is the output.
    pub fn port(&self, id: &str, input: bool) -> Option<&str> {
        let mut same = self.ports.iter().filter(|(p, _)| p == id);
        let first = same.next();
        let line = if input { first } else { same.next().or(first) };
        line.map(|(_, t)| t.as_str())
    }

    /// Each problem of the texts for the node `spec`: a missing or an unknown text, a sentence
    /// that is too long, a try value that the setting cannot take. Empty when the page is
    /// complete. `known` says if a type id exists.
    pub fn check(&self, spec: &NodeSpec, known: impl Fn(&str) -> bool) -> Vec<String> {
        let mut e = self.errors.clone();
        for (key, text) in [
            ("how", &self.how),
            ("when", &self.when),
            ("not", &self.not),
            ("look", &self.look),
        ] {
            if text.is_none() {
                e.push(format!("no {key} line"));
            }
        }
        let want: Vec<&str> = spec.params.iter().map(|p| p.id).collect();
        same_ids("effect", &want, &self.effects, &mut e);
        let mask = spec.maskable.then_some(FX_MASK);
        let want: Vec<&str> = (spec.inputs.iter().map(|i| i.id))
            .chain(mask)
            .chain(spec.outputs.iter().map(|o| o.id))
            .collect();
        same_ids("port", &want, &self.ports, &mut e);
        if self.similar.is_empty() || self.similar.len() > MAX_SIMILAR {
            e.push(format!("{} similar nodes", self.similar.len()));
        }
        for (id, _) in &self.similar {
            if !known(id) || id == spec.type_id {
                e.push(format!("similar {id}: not another node"));
            }
        }
        if self.tries.len() > MAX_TRIES {
            e.push(format!("{} try values", self.tries.len()));
        }
        for t in &self.tries {
            match TryValue::read(spec, t) {
                Err(why) => e.push(format!("try {}: {why}", t.setting)),
                // the user must see the setting that the button changes
                Ok(v) if v.hidden(spec, Params::defaults(spec.params)) => {
                    e.push(format!("try {}: the setting is hidden", t.setting));
                }
                Ok(_) => {}
            }
        }
        let long = (self.how.iter())
            .chain(self.when.iter())
            .chain(self.not.iter())
            .chain(self.look.iter())
            .chain(self.effects.iter().map(|(_, t)| t))
            .chain(self.ports.iter().map(|(_, t)| t))
            .chain(self.similar.iter().map(|(_, t)| t));
        for text in long {
            check_text(text, &mut e);
        }
        e
    }
}

/// The ids of `have` must be `want`, in the same order.
fn same_ids(word: &str, want: &[&str], have: &[(String, String)], errors: &mut Vec<String>) {
    let have: Vec<&str> = have.iter().map(|(id, _)| id.as_str()).collect();
    if want == have {
        return;
    }
    let mut named = false;
    for id in want.iter().filter(|id| !have.contains(id)) {
        errors.push(format!("no {word} line for {id}"));
        named = true;
    }
    for id in have.iter().filter(|id| !want.contains(id)) {
        errors.push(format!("{word} {id}: the node does not have it"));
        named = true;
    }
    if !named {
        errors.push(format!("{word} lines: {have:?}, not {want:?}"));
    }
}

/// A text ends with a full stop and its sentences are short.
fn check_text(text: &str, errors: &mut Vec<String>) {
    if !text.ends_with(['.', '!', '?']) {
        errors.push(format!("{text:?} must end with a full stop"));
    }
    for s in text.split_inclusive(". ") {
        let words = s.split_whitespace().count();
        if words > MAX_PAGE_WORDS {
            errors.push(format!("{words} words in {s:?}; at most {MAX_PAGE_WORDS}"));
        }
    }
}

/// A value of a try button, ready for the node.
#[derive(Clone, Debug, PartialEq)]
pub struct TryValue {
    /// The settings to change: the setting of the button first, then the others.
    pub set: Vec<(&'static str, ParamValue)>,
    /// The value of the first setting as text, for the button.
    pub label: String,
}

impl TryValue {
    /// Read a try line for the node `spec`.
    pub fn read(spec: &NodeSpec, text: &TryText) -> Result<TryValue, String> {
        let one = |id: &str, value: &str| {
            let p = spec.param(id).ok_or("the node does not have it")?;
            read_value(p, value).map(|v| (p, v))
        };
        let (first, value) = one(&text.setting, &text.value)?;
        let label = value_text(first, &value);
        let mut set = vec![(first.id, value)];
        for (id, value) in &text.with {
            let (p, v) = one(id, value)?;
            set.push((p.id, v));
        }
        Ok(TryValue { set, label })
    }

    /// The properties do not show the setting of the button after the try, when the node had the
    /// values `now`: the setting has no effect then, or the user cannot see what changed.
    pub fn hidden(&self, spec: &NodeSpec, mut now: Params) -> bool {
        for (id, v) in &self.set {
            now.set(*id, v.clone());
        }
        (self.set.iter()).any(|(id, _)| {
            let when = spec.param(id).and_then(|p| p.visible_when);
            when.is_some_and(|c| !c.eval(&now))
        })
    }
}

/// A value from its text in the docs. An error when the setting cannot hold exactly this value.
fn read_value(p: &ParamSpec, text: &str) -> Result<ParamValue, String> {
    let bad = |e: &dyn std::fmt::Display| format!("{text:?}: {e}");
    let v = match p.kind {
        ParamKind::Float { .. } => ParamValue::Float(text.parse().map_err(|e| bad(&e))?),
        ParamKind::Angle { .. } => ParamValue::Angle(text.parse().map_err(|e| bad(&e))?),
        ParamKind::Int { .. } => ParamValue::Int(text.parse().map_err(|e| bad(&e))?),
        ParamKind::Seed => ParamValue::Seed(text.parse().map_err(|e| bad(&e))?),
        ParamKind::Bool { .. } => ParamValue::Bool(text.parse().map_err(|e| bad(&e))?),
        ParamKind::Enum { .. } => ParamValue::Enum(text.into()),
        ParamKind::Text => ParamValue::Text(text.into()),
        _ => return Err(bad(&"this kind of setting has no try value")),
    };
    match p.check(&v) {
        Ok(c) if c == v => Ok(v),
        Ok(_) => Err(bad(&"outside the range")),
        Err(e) => Err(bad(&e)),
    }
}

/// A short text of a value: "200 m", "Cone", "On". Empty for values without a short text
/// (lists, colors, curves).
pub fn value_text(p: &ParamSpec, v: &ParamValue) -> String {
    match (&p.kind, v) {
        (ParamKind::Enum { options, .. }, ParamValue::Enum(id)) => options
            .iter()
            .find(|(o, _)| o == id)
            .map_or_else(|| id.clone(), |(_, label)| (*label).to_string()),
        (ParamKind::Float { unit, .. }, ParamValue::Float(x)) => {
            format!("{}{}", number(*x), unit_suffix(*unit))
        }
        (_, ParamValue::Int(i)) => number(*i as f64),
        (_, ParamValue::Seed(s)) => s.to_string(),
        (_, ParamValue::Angle(a)) => format!("{}\u{b0}", number(*a)),
        (_, ParamValue::Bool(b)) => if *b { "On" } else { "Off" }.into(),
        (_, ParamValue::Text(t)) => t.clone(),
        _ => String::new(),
    }
}

/// `1234.5` as "1,234.5": at most three decimals and no zeros at the end.
fn number(x: f64) -> String {
    let text = format!("{:.3}", x.abs());
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let mut out = String::new();
    if x < 0.0 && text != "0" {
        out.push('-');
    }
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if !part.is_empty() {
        out.push('.');
        out.push_str(part);
    }
    out
}

/// The unit as the inspector writes it after a number.
fn unit_suffix(u: Unit) -> &'static str {
    match u {
        Unit::None | Unit::Ratio | Unit::Count => "",
        Unit::Metres => " m",
        Unit::Kilometres => " km",
        Unit::Millimetres => " mm",
        Unit::Percent => " %",
        Unit::Degrees => "\u{b0}",
        Unit::Radians => " rad",
        Unit::MetresPerSecond => " m/s",
        Unit::Celsius => " \u{b0}C",
        Unit::Seconds => " s",
        Unit::Years => " yr",
        Unit::Pixels => " px",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::registry::Registry;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    fn block(text: &str) -> PageText {
        let lines: Vec<&str> = text.lines().collect();
        PageText::find(&lines, "demo.one").expect("a block")
    }

    #[test]
    fn a_block_gives_its_texts_by_key() {
        let p = block(
            "Text.\n<!-- guide-page -->\nhow: It works.\neffect a: More: a lot.\nport h: In.\n\
             port h: Out.\nport m: Mask.\nwhen: Now.\nnot: Never.\nsimilar demo.two: Other.\n\
             look: Hills.\ntry a: 3\nwith a: b 64\n<!-- /guide-page -->\nhow: Not this.\n",
        );
        assert_eq!(p.errors, [""; 0]);
        assert_eq!(p.how.as_deref(), Some("It works."));
        assert_eq!(p.effect("a"), Some("More: a lot."));
        assert_eq!(
            (p.port("h", true), p.port("h", false)),
            (Some("In."), Some("Out."))
        );
        assert_eq!(p.port("m", false), Some("Mask."));
        assert_eq!(p.port("x", true), None);
        assert_eq!(p.tries[0].with, [("b".to_string(), "64".to_string())]);
    }

    #[test]
    fn a_bad_line_and_a_missing_end_are_named() {
        let p = block("<!-- guide-page -->\nhow: One.\nhow: Two.\nwhat: X.\nwith a: b 1\nplain\n");
        assert_eq!(p.errors.len(), 5, "{:?}", p.errors);
        assert!(p.errors[4].contains("/guide-page"));
    }

    #[test]
    fn a_section_of_two_nodes_names_the_node_in_the_mark() {
        let text = "<!-- guide-page: demo.zero -->\nhow: Zero.\n<!-- /guide-page -->\n\
                    <!-- guide-page: demo.one -->\nhow: One.\n<!-- /guide-page -->\n";
        assert_eq!(block(text).how.as_deref(), Some("One."));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(PageText::find(&lines, "demo.two"), None);
    }

    #[test]
    fn values_have_a_short_text() {
        let reg = registry();
        let text = |t: &str, p: &str, v: ParamValue| {
            value_text(reg.spec(t).unwrap().param(p).unwrap(), &v)
        };
        let noise = "basic.noise";
        assert_eq!(
            text(noise, "period", ParamValue::Float(12000.0)),
            "12,000 m"
        );
        assert_eq!(text(noise, "roughness", ParamValue::Float(0.70)), "0.7");
        assert_eq!(
            text(noise, "base", ParamValue::Float(-1550.5)),
            "-1,550.5 m"
        );
        assert_eq!(text(noise, "octaves", ParamValue::Int(7)), "7");
        assert_eq!(
            text(noise, "kind", ParamValue::Enum("ridged".into())),
            "Ridged"
        );
        assert_eq!(text(noise, "octave_fade", ParamValue::Bool(true)), "On");
        assert_eq!(number(-0.0001), "0");
    }

    #[test]
    fn a_try_value_must_fit_the_setting() {
        let reg = registry();
        let spec = reg.spec("basic.noise").unwrap();
        let read = |setting: &str, value: &str| {
            let text = TryText {
                setting: setting.into(),
                value: value.into(),
                with: Vec::new(),
            };
            TryValue::read(spec, &text)
        };
        assert_eq!(read("roughness", "0.7").unwrap().label, "0.7");
        for (setting, value) in [
            ("roughness", "70"),
            ("roughness", "much"),
            ("octaves", "2.5"),
            ("kind", "none"),
            ("no_setting", "1"),
        ] {
            assert!(read(setting, value).is_err(), "{setting} {value}");
        }
    }

    #[test]
    fn tiles_of_output_also_set_a_small_tile_size() {
        let reg = registry();
        let spec = reg.spec("basic.output").unwrap();
        let docs = super::super::pages::NodeDocs::builtin();
        let text = docs.section("basic.output").unwrap().text.as_ref().unwrap();
        let tiles = text.tries.iter().find(|t| t.value == "tiles").unwrap();
        assert_eq!(
            TryValue::read(spec, tiles).unwrap().set,
            [
                ("layout", ParamValue::Enum("tiles".into())),
                ("tile_size", ParamValue::Int(64))
            ]
        );
    }
}
