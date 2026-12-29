//! The script format: one JSON object per line (plan 4 "Automation").
//!
//! Every line is an object with exactly one step key and, optionally, the common keys
//! `timeout` (wall-clock seconds for steps that wait) and `comment`. Empty lines and lines
//! starting with `#` or `//` are skipped. Strings in the step may use `${name}` variables
//! ([`Vars`]): `${script_dir}`, `${fixtures}`, `${out}` and the process environment.
//!
//! ```text
//! {"action": "file.open_path", "args": {"path": "${fixtures}/trial-landscape.terrane"}}
//! {"wait": {"idle": true}}
//! {"click": {"label": "Edit", "role": "menu_button"}}
//! {"drag": {"from": {"node": 3}, "to": {"pane": "editor", "uv": [0.5, 0.5]}}}
//! {"drag": {"from": {"node": 3}, "to": {"node": 4}, "hold": true}}     {"drag": {"to": {"node": 4}}}
//! {"key": "Ctrl+Z"}
//! {"type": "noise"}
//! {"scroll": {"at": {"pane": "viewport", "uv": [0.5, 0.5]}, "delta": [0, -120]}}
//! {"wait": {"frames": 3}}            {"wait": {"seconds": 0.5}}
//! {"wait": {"until": {"state": "/doc/nodes", "eq": 10}}, "timeout": 20}
//! {"screenshot": "main.png"}
//! {"dump_ui": "main.json"}
//! {"caption": "Open a fixture", "seconds": 2}
//! {"assert": {"target": {"label": "Build"}, "enabled": true}}
//! {"assert": {"golden": "${script_dir}/golden/top.png", "pane": "viewport"}}
//! ```
//!
//! A drag to a port of a graph card that does not show it (a folded port) moves to the middle
//! of the card first; the card then shows every port, and the drag goes on to the port.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use egui::{Modifiers, PointerButton, Vec2};
use serde_json::{Map, Value};

use crate::keymap::Chord;

/// Default wall-clock limit of waiting steps, seconds.
pub const DEFAULT_TIMEOUT_S: f64 = 60.0;
/// Frames a click or drag may wait for its target to appear.
pub const TARGET_RETRY_FRAMES: u32 = 30;

/// Where a pointer step acts (resolved through the `HitRegistry`, see `target.rs`).
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// An entry by label, optionally narrowed by role, pane and index among the matches
    /// (registration order; default: the topmost, i.e. the last registered).
    Label {
        label: String,
        role: Option<String>,
        pane: Option<String>,
        index: Option<usize>,
        uv: Option<Vec2>,
    },
    /// A graph node card, or one of its ports.
    Node {
        node: u64,
        port: Option<String>,
        uv: Option<Vec2>,
    },
    /// A point of a pane (`uv` 0..1 in its rect; default centre).
    Pane { pane: String, uv: Vec2 },
    /// A screen position in points.
    Pos(egui::Pos2),
}

/// A comparison of `assert`, `wait until`.
#[derive(Clone, Debug, PartialEq)]
pub enum Compare {
    Eq(Value),
    Ne(Value),
    Gt(f64),
    Ge(f64),
    Lt(f64),
    Le(f64),
    /// Text contains, or array contains the value.
    Contains(Value),
    /// The pointer resolves to something (not `null`).
    Exists(bool),
}

/// An RGBA colour with a tolerance per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba(pub [u8; 4]);

/// A condition of `assert` and `wait until`.
#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    /// A HitRegistry entry: whether it exists and the given properties.
    Target {
        target: Target,
        exists: bool,
        enabled: Option<bool>,
        selected: Option<bool>,
        focused: Option<bool>,
        value: Option<String>,
    },
    /// A JSON pointer into the state snapshot (see `runner::state_json`).
    State { pointer: String, compare: Compare },
    /// The colour of the frame image at a target point.
    Pixel {
        at: Target,
        eq: Option<Rgba>,
        ne: Option<Rgba>,
        tolerance: u8,
    },
    /// The frame image, or the part a pane covers, matches a golden PNG (see `golden.rs`):
    /// at most `max_differ` of the pixels differ by more than `tolerance` in a channel.
    Golden {
        path: PathBuf,
        pane: Option<String>,
        tolerance: u8,
        max_differ: f64,
    },
    /// No preview, node action, file job or queued action runs (two frames in a row).
    Idle,
    /// Every sub-condition holds.
    All(Vec<Condition>),
    /// At least one sub-condition holds.
    Any(Vec<Condition>),
    /// The sub-condition does not hold.
    Not(Box<Condition>),
}

/// How long a `wait` waits.
#[derive(Clone, Debug, PartialEq)]
pub enum Wait {
    Frames(u32),
    /// Virtual seconds (frames of the fixed time step).
    Seconds(f64),
    Until(Condition),
}

/// One step.
#[derive(Clone, Debug, PartialEq)]
pub enum StepKind {
    Action {
        id: String,
        args: Value,
    },
    Click {
        target: Target,
        button: PointerButton,
        count: u32,
        modifiers: Modifiers,
        force: bool,
    },
    Drag {
        /// `None`: go on with the drag that the last step held.
        from: Option<Target>,
        to: Target,
        button: PointerButton,
        steps: u32,
        modifiers: Modifiers,
        /// Keep the button down at the end, so that the next steps see the drag.
        hold: bool,
    },
    Key {
        chord: Chord,
        text: String,
    },
    Type(String),
    Scroll {
        at: Target,
        delta: Vec2,
        modifiers: Modifiers,
    },
    Wait(Wait),
    Screenshot(PathBuf),
    DumpUi(PathBuf),
    Caption {
        text: String,
        seconds: f64,
    },
    Assert(Condition),
}

impl StepKind {
    /// The step key ("click").
    pub fn name(&self) -> &'static str {
        match self {
            StepKind::Action { .. } => "action",
            StepKind::Click { .. } => "click",
            StepKind::Drag { .. } => "drag",
            StepKind::Key { .. } => "key",
            StepKind::Type(_) => "type",
            StepKind::Scroll { .. } => "scroll",
            StepKind::Wait(_) => "wait",
            StepKind::Screenshot(_) => "screenshot",
            StepKind::DumpUi(_) => "dump_ui",
            StepKind::Caption { .. } => "caption",
            StepKind::Assert(_) => "assert",
        }
    }
}

/// One step with its source line.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// 1-based line number in the script.
    pub line: usize,
    pub kind: StepKind,
    /// Wall-clock limit in seconds for waiting.
    pub timeout: f64,
    /// The line as written (for messages).
    pub source: String,
}

/// A parse error with its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(f, "line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ScriptError {}

/// `${name}` variables of a script.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vars {
    map: BTreeMap<String, String>,
}

impl Vars {
    /// No variables (the environment is still read).
    pub fn new() -> Self {
        Self::default()
    }

    /// The standard set for a script file: `script_dir`, `out`, and `fixtures` (the
    /// `tests/fixtures` folder found by walking up from the script, else from the working
    /// folder; `TERRANE_FIXTURES` overrides).
    pub fn for_script(script: &Path, out: &Path) -> Self {
        let mut v = Self::new();
        let dir = script
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let dir = std::fs::canonicalize(&dir).unwrap_or(dir);
        v.set("script_dir", dir.display().to_string());
        v.set("out", out.display().to_string());
        let fixtures = std::env::var_os("TERRANE_FIXTURES")
            .map(PathBuf::from)
            .or_else(|| find_fixtures(&dir))
            .or_else(|| std::env::current_dir().ok().and_then(|d| find_fixtures(&d)));
        if let Some(f) = fixtures {
            v.set("fixtures", f.display().to_string());
        }
        v
    }

    /// Set a variable.
    pub fn set(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.map.insert(name.into(), value.into());
    }

    /// The value of a variable (own ones first, then the environment).
    pub fn get(&self, name: &str) -> Option<String> {
        self.map
            .get(name)
            .cloned()
            .or_else(|| std::env::var(name).ok())
    }

    /// Replace every `${name}` in `s`; an unknown name is an error.
    pub fn expand(&self, s: &str) -> Result<String, String> {
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(i) = rest.find("${") {
            out.push_str(&rest[..i]);
            let after = &rest[i + 2..];
            let Some(j) = after.find('}') else {
                return Err(format!("unclosed `${{` in {s:?}"));
            };
            let name = &after[..j];
            match self.get(name) {
                Some(v) => out.push_str(&v),
                None => return Err(format!("unknown variable `${{{name}}}`")),
            }
            rest = &after[j + 1..];
        }
        out.push_str(rest);
        Ok(out)
    }

    /// Expand every string inside a JSON value.
    pub fn expand_json(&self, v: &Value) -> Result<Value, String> {
        Ok(match v {
            Value::String(s) => Value::String(self.expand(s)?),
            Value::Array(a) => Value::Array(
                a.iter()
                    .map(|x| self.expand_json(x))
                    .collect::<Result<_, _>>()?,
            ),
            Value::Object(o) => {
                let mut m = Map::new();
                for (k, x) in o {
                    m.insert(k.clone(), self.expand_json(x)?);
                }
                Value::Object(m)
            }
            other => other.clone(),
        })
    }
}

/// `<dir or an ancestor>/tests/fixtures`, if it exists.
pub fn find_fixtures(start: &Path) -> Option<PathBuf> {
    start.ancestors().find_map(|d| {
        let f = d.join("tests").join("fixtures");
        f.is_dir().then_some(f)
    })
}

/// Parse a whole script.
pub fn parse_script(text: &str, vars: &Vars) -> Result<Vec<Step>, ScriptError> {
    let mut steps = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let line = i + 1;
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("//") {
            continue;
        }
        let v: Value = serde_json::from_str(t).map_err(|e| ScriptError {
            line,
            message: format!("not a JSON object: {e}"),
        })?;
        let v = vars
            .expand_json(&v)
            .map_err(|message| ScriptError { line, message })?;
        let (kind, timeout) = parse_step(&v).map_err(|message| ScriptError { line, message })?;
        steps.push(Step {
            line,
            kind,
            timeout,
            source: t.to_string(),
        });
    }
    Ok(steps)
}

/// Read and parse a script file.
pub fn load_script(path: &Path, vars: &Vars) -> Result<Vec<Step>, ScriptError> {
    let text = std::fs::read_to_string(path).map_err(|e| ScriptError {
        line: 0,
        message: format!("cannot read {}: {e}", path.display()),
    })?;
    parse_script(&text, vars)
}

const STEP_KEYS: [&str; 11] = [
    "action",
    "click",
    "drag",
    "key",
    "type",
    "scroll",
    "wait",
    "screenshot",
    "dump_ui",
    "caption",
    "assert",
];
const COMMON_KEYS: [&str; 2] = ["timeout", "comment"];

/// Parse one step object; returns the step and its timeout.
pub fn parse_step(v: &Value) -> Result<(StepKind, f64), String> {
    let o = v.as_object().ok_or("a step must be a JSON object")?;
    let keys: Vec<&str> = o
        .keys()
        .map(String::as_str)
        .filter(|k| STEP_KEYS.contains(k))
        .collect();
    let key = match keys.as_slice() {
        [k] => *k,
        [] => {
            return Err(format!("no step key; use one of {}", STEP_KEYS.join(", ")));
        }
        many => return Err(format!("more than one step key: {}", many.join(", "))),
    };
    let timeout = match o.get("timeout") {
        None => DEFAULT_TIMEOUT_S,
        Some(t) => t
            .as_f64()
            .filter(|t| t.is_finite() && *t > 0.0)
            .ok_or("`timeout` must be a positive number of seconds")?,
    };
    let body = &o[key];
    let extra = |allowed: &[&str]| -> Result<(), String> {
        for k in o.keys() {
            if k != key && !COMMON_KEYS.contains(&k.as_str()) && !allowed.contains(&k.as_str()) {
                return Err(format!("`{key}` step: unknown key `{k}`"));
            }
        }
        Ok(())
    };
    let kind = match key {
        "action" => {
            extra(&["args"])?;
            let id = body.as_str().ok_or("`action` must be an action id")?;
            StepKind::Action {
                id: id.to_string(),
                args: o.get("args").cloned().unwrap_or(Value::Null),
            }
        }
        "click" => {
            extra(&["button", "count", "modifiers", "force"])?;
            parse_click(o, body)?
        }
        "drag" => {
            extra(&[])?;
            parse_drag(body)?
        }
        "key" => {
            extra(&[])?;
            parse_key(body)?
        }
        "type" => {
            extra(&[])?;
            StepKind::Type(body.as_str().ok_or("`type` must be text")?.to_string())
        }
        "scroll" => {
            extra(&[])?;
            parse_scroll(body)?
        }
        "wait" => {
            extra(&[])?;
            StepKind::Wait(parse_wait(body)?)
        }
        "screenshot" => {
            extra(&[])?;
            StepKind::Screenshot(PathBuf::from(
                body.as_str().ok_or("`screenshot` must be a file name")?,
            ))
        }
        "dump_ui" => {
            extra(&[])?;
            StepKind::DumpUi(PathBuf::from(
                body.as_str().ok_or("`dump_ui` must be a file name")?,
            ))
        }
        "caption" => {
            extra(&["seconds"])?;
            parse_caption(o, body)?
        }
        "assert" => {
            extra(&[])?;
            StepKind::Assert(parse_condition(body)?)
        }
        _ => unreachable!("key is one of STEP_KEYS"),
    };
    Ok((kind, timeout))
}

/// A `click` step: the target in `body`, `button`, `count` (1 to 3), `modifiers` and `force`.
fn parse_click(o: &Map<String, Value>, body: &Value) -> Result<StepKind, String> {
    let count = match o.get("count") {
        None => 1,
        Some(c) => c
            .as_u64()
            .filter(|c| (1..=3).contains(c))
            .ok_or("`count` must be 1, 2 or 3")? as u32,
    };
    Ok(StepKind::Click {
        target: parse_target(body)?,
        button: parse_button(o.get("button"))?,
        count,
        modifiers: parse_modifiers(o.get("modifiers"))?,
        force: o.get("force").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// A `drag` step: `{"from", "to", "button", "steps", "modifiers", "hold"}`. With `hold` the button
/// stays down, and a later `drag` without `from` goes on from there.
fn parse_drag(body: &Value) -> Result<StepKind, String> {
    let b = body.as_object().ok_or("`drag` must be an object")?;
    for k in b.keys() {
        if !["from", "to", "button", "steps", "modifiers", "hold"].contains(&k.as_str()) {
            return Err(format!("`drag`: unknown key `{k}`"));
        }
    }
    let steps = match b.get("steps") {
        None => 8,
        Some(s) => s
            .as_u64()
            .filter(|s| (1..=1000).contains(s))
            .ok_or("`drag.steps` must be 1 ... 1000")? as u32,
    };
    Ok(StepKind::Drag {
        from: b.get("from").map(parse_target).transpose()?,
        to: parse_target(b.get("to").ok_or("`drag` needs `to`")?)?,
        button: parse_button(b.get("button"))?,
        steps,
        modifiers: parse_modifiers(b.get("modifiers"))?,
        hold: b.get("hold").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// A `key` step: a chord like "Ctrl+Z".
fn parse_key(body: &Value) -> Result<StepKind, String> {
    let s = body
        .as_str()
        .ok_or("`key` must be a chord like \"Ctrl+Z\"")?;
    let chord = Chord::parse(s).ok_or_else(|| format!("`key`: unknown chord {s:?}"))?;
    Ok(StepKind::Key {
        chord,
        text: s.to_string(),
    })
}

/// A `scroll` step: `{"at": target, "delta": [dx, dy], "modifiers"}`.
fn parse_scroll(body: &Value) -> Result<StepKind, String> {
    let b = body.as_object().ok_or("`scroll` must be an object")?;
    let at = match b.get("at") {
        Some(t) => parse_target(t)?,
        None => return Err("`scroll` needs `at` (a target)".into()),
    };
    let delta = parse_vec2(b.get("delta").ok_or("`scroll` needs `delta` [dx, dy]")?)
        .ok_or("`scroll.delta` must be [dx, dy] in points")?;
    Ok(StepKind::Scroll {
        at,
        delta,
        modifiers: parse_modifiers(b.get("modifiers"))?,
    })
}

/// A `caption` step: the text in `body` and `seconds` (default 3).
fn parse_caption(o: &Map<String, Value>, body: &Value) -> Result<StepKind, String> {
    let seconds = match o.get("seconds") {
        None => 3.0,
        Some(s) => s
            .as_f64()
            .filter(|s| s.is_finite() && *s >= 0.0)
            .ok_or("`seconds` must be 0 or more")?,
    };
    Ok(StepKind::Caption {
        text: body.as_str().ok_or("`caption` must be text")?.to_string(),
        seconds,
    })
}

fn parse_wait(v: &Value) -> Result<Wait, String> {
    let o = v
        .as_object()
        .ok_or("`wait` must be an object: {\"frames\": n}, {\"seconds\": s}, {\"idle\": true} or {\"until\": condition}")?;
    if o.len() != 1 {
        return Err("`wait` takes exactly one of frames, seconds, idle, until".into());
    }
    if let Some(f) = o.get("frames") {
        let n = f
            .as_u64()
            .filter(|n| *n <= 100_000)
            .ok_or("`wait.frames` must be 0 ... 100000")?;
        return Ok(Wait::Frames(n as u32));
    }
    if let Some(s) = o.get("seconds") {
        let s = s
            .as_f64()
            .filter(|s| s.is_finite() && (0.0..=3600.0).contains(s))
            .ok_or("`wait.seconds` must be 0 ... 3600")?;
        return Ok(Wait::Seconds(s));
    }
    if let Some(i) = o.get("idle") {
        if i.as_bool() != Some(true) {
            return Err("`wait.idle` must be true".into());
        }
        return Ok(Wait::Until(Condition::Idle));
    }
    if let Some(c) = o.get("until") {
        return Ok(Wait::Until(parse_condition(c)?));
    }
    Err("`wait` takes one of frames, seconds, idle, until".into())
}

/// Parse a target object: `{"label": ..}`, `{"node": n, "port"?}`, `{"pane": .., "uv"?}` or
/// `{"pos": [x, y]}`.
pub fn parse_target(v: &Value) -> Result<Target, String> {
    let o = v
        .as_object()
        .ok_or("a target must be an object with label, node, pane or pos")?;
    let uv = match o.get("uv") {
        None => None,
        Some(u) => Some(parse_vec2(u).ok_or("`uv` must be [u, v]")?),
    };
    let allowed: &[&str] = if o.contains_key("label") {
        &["label", "role", "pane", "index", "uv"]
    } else if o.contains_key("node") {
        &["node", "port", "uv"]
    } else if o.contains_key("pane") {
        &["pane", "uv"]
    } else if o.contains_key("pos") {
        &["pos"]
    } else {
        return Err("a target needs label, node, pane or pos".into());
    };
    for k in o.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!("target: unexpected key `{k}`"));
        }
    }
    let text = |k: &str| -> Result<Option<String>, String> {
        match o.get(k) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(format!("target: `{k}` must be text")),
        }
    };
    if let Some(label) = text("label")? {
        let role = text("role")?;
        if let Some(r) = &role
            && !ROLE_NAMES.contains(&r.as_str())
        {
            return Err(format!("target: unknown role {r:?}"));
        }
        let index = match o.get("index") {
            None => None,
            Some(i) => Some(i.as_u64().ok_or("target: `index` must be a number")? as usize),
        };
        return Ok(Target::Label {
            label,
            role,
            pane: text("pane")?,
            index,
            uv,
        });
    }
    if let Some(n) = o.get("node") {
        return Ok(Target::Node {
            node: n.as_u64().ok_or("target: `node` must be a node id")?,
            port: text("port")?,
            uv,
        });
    }
    if let Some(pane) = text("pane")? {
        return Ok(Target::Pane {
            pane,
            uv: uv.unwrap_or(Vec2::splat(0.5)),
        });
    }
    let p = o
        .get("pos")
        .and_then(parse_vec2)
        .ok_or("target: `pos` must be [x, y] in points")?;
    Ok(Target::Pos(p.to_pos2()))
}

/// The role names of the ui-kit `HitRole`s.
pub const ROLE_NAMES: [&str; 23] = [
    "button",
    "toggle",
    "slider",
    "number_field",
    "text_field",
    "search",
    "segment",
    "menu_button",
    "menu_item",
    "disclosure",
    "tab",
    "thumbnail",
    "progress",
    "banner",
    "toast",
    "sheet",
    "popover",
    "toolbar",
    "row",
    "node",
    "port",
    "pane",
    "label",
];

/// Parse a condition: `{"target": .., "exists"?, "enabled"?, ..}`, `{"state": "/ptr", "eq":
/// ..}`, `{"pixel": target, "eq"|"ne": "#rrggbb", "tolerance"?}`, `{"golden": "x.png", "pane"?,
/// "tolerance"?, "max_differ"?}`, `{"idle": true}`,
/// `{"all": [..]}`, `{"any": [..]}`, `{"not": ..}`, and the short form `{"label": ..}` (the
/// entry exists).
pub fn parse_condition(v: &Value) -> Result<Condition, String> {
    let o = v.as_object().ok_or("a condition must be an object")?;
    if let Some(a) = o.get("all").or_else(|| o.get("any")) {
        only_keys(o, &["all", "any"])?;
        let list = a
            .as_array()
            .ok_or("`all` / `any` must be a list of conditions")?
            .iter()
            .map(parse_condition)
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(if o.contains_key("all") {
            Condition::All(list)
        } else {
            Condition::Any(list)
        });
    }
    if let Some(n) = o.get("not") {
        only_keys(o, &["not"])?;
        return Ok(Condition::Not(Box::new(parse_condition(n)?)));
    }
    if let Some(i) = o.get("idle") {
        only_keys(o, &["idle"])?;
        return match i.as_bool() {
            Some(true) => Ok(Condition::Idle),
            Some(false) => Ok(Condition::Not(Box::new(Condition::Idle))),
            None => Err("`idle` must be true or false".into()),
        };
    }
    if let Some(p) = o.get("state") {
        return parse_state_condition(o, p);
    }
    if let Some(g) = o.get("golden") {
        return parse_golden_condition(o, g);
    }
    if let Some(t) = o.get("pixel") {
        return parse_pixel_condition(o, t);
    }
    parse_target_condition(o, v)
}

/// Fail on a key of the condition object `o` that is not in `allowed`.
fn only_keys(o: &Map<String, Value>, allowed: &[&str]) -> Result<(), String> {
    for k in o.keys() {
        if !allowed.contains(&k.as_str()) {
            return Err(format!("condition: unexpected key `{k}`"));
        }
    }
    Ok(())
}

/// `{"state": pointer, <compare>: value}`.
fn parse_state_condition(o: &Map<String, Value>, p: &Value) -> Result<Condition, String> {
    only_keys(
        o,
        &[
            "state", "eq", "ne", "gt", "ge", "lt", "le", "contains", "exists",
        ],
    )?;
    let pointer = p
        .as_str()
        .ok_or("`state` must be a JSON pointer like \"/doc/nodes\"")?;
    if !(pointer.is_empty() || pointer.starts_with('/')) {
        return Err("`state` must be a JSON pointer starting with /".into());
    }
    Ok(Condition::State {
        pointer: pointer.to_string(),
        compare: parse_compare(o)?,
    })
}

/// `{"golden": path, "pane"?, "tolerance"?, "max_differ"?}`.
fn parse_golden_condition(o: &Map<String, Value>, g: &Value) -> Result<Condition, String> {
    only_keys(o, &["golden", "pane", "tolerance", "max_differ"])?;
    let path = g
        .as_str()
        .filter(|p| !p.is_empty())
        .ok_or("`golden` must be the path of a PNG")?;
    let pane = match o.get("pane") {
        None => None,
        Some(p) => Some(p.as_str().ok_or("`pane` must be a pane name")?.to_string()),
    };
    let tolerance = match o.get("tolerance") {
        None => super::golden::DEFAULT_TOLERANCE,
        Some(t) => t
            .as_u64()
            .filter(|t| *t <= 255)
            .ok_or("`tolerance` must be 0 ... 255")? as u8,
    };
    let max_differ = match o.get("max_differ") {
        None => super::golden::DEFAULT_MAX_DIFFER,
        Some(m) => m
            .as_f64()
            .filter(|m| (0.0..=1.0).contains(m))
            .ok_or("`max_differ` must be a share of the pixels, 0 ... 1")?,
    };
    Ok(Condition::Golden {
        path: PathBuf::from(path),
        pane,
        tolerance,
        max_differ,
    })
}

/// `{"pixel": target, "eq" | "ne": colour, "tolerance"?}`.
fn parse_pixel_condition(o: &Map<String, Value>, t: &Value) -> Result<Condition, String> {
    only_keys(o, &["pixel", "eq", "ne", "tolerance"])?;
    let colour = |k: &str| -> Result<Option<Rgba>, String> {
        o.get(k)
            .map(|c| {
                c.as_str()
                    .and_then(parse_colour)
                    .ok_or_else(|| format!("`{k}` must be a colour like \"#121316\""))
            })
            .transpose()
    };
    let (eq, ne) = (colour("eq")?, colour("ne")?);
    if eq.is_none() == ne.is_none() {
        return Err("`pixel` takes exactly one of eq, ne".into());
    }
    let tolerance = match o.get("tolerance") {
        None => 2,
        Some(t) => t
            .as_u64()
            .filter(|t| *t <= 255)
            .ok_or("`tolerance` must be 0 ... 255")? as u8,
    };
    Ok(Condition::Pixel {
        at: parse_target(t)?,
        eq,
        ne,
        tolerance,
    })
}

/// A target condition: `{"target": target, "exists"?, "enabled"?, "selected"?, "focused"?,
/// "value"?}`, or the short form, a target object itself (the entry exists).
fn parse_target_condition(o: &Map<String, Value>, v: &Value) -> Result<Condition, String> {
    let (target, props) = if let Some(t) = o.get("target") {
        (parse_target(t)?, true)
    } else if o.contains_key("label") || o.contains_key("node") || o.contains_key("pane") {
        (parse_target(v)?, false)
    } else {
        return Err(
            "a condition needs target, state, pixel, golden, idle, all, any, not or a label".into(),
        );
    };
    if props {
        only_keys(
            o,
            &[
                "target", "exists", "enabled", "selected", "focused", "value",
            ],
        )?;
    }
    let flag = |k: &str| -> Result<Option<bool>, String> {
        match o.get(k) {
            None => Ok(None),
            Some(b) => b
                .as_bool()
                .map(Some)
                .ok_or_else(|| format!("`{k}` must be true or false")),
        }
    };
    let exists = flag("exists")?.unwrap_or(true);
    Ok(Condition::Target {
        target,
        exists,
        enabled: flag("enabled")?,
        selected: flag("selected")?,
        focused: flag("focused")?,
        value: match o.get("value") {
            None => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(x) => Some(x.to_string()),
        },
    })
}

fn parse_compare(o: &Map<String, Value>) -> Result<Compare, String> {
    let ops: Vec<&str> = ["eq", "ne", "gt", "ge", "lt", "le", "contains", "exists"]
        .into_iter()
        .filter(|k| o.contains_key(*k))
        .collect();
    let [op] = ops.as_slice() else {
        return Err(
            "a state condition takes exactly one of eq, ne, gt, ge, lt, le, contains, exists"
                .into(),
        );
    };
    let v = &o[*op];
    let num = || v.as_f64().ok_or_else(|| format!("`{op}` needs a number"));
    Ok(match *op {
        "eq" => Compare::Eq(v.clone()),
        "ne" => Compare::Ne(v.clone()),
        "gt" => Compare::Gt(num()?),
        "ge" => Compare::Ge(num()?),
        "lt" => Compare::Lt(num()?),
        "le" => Compare::Le(num()?),
        "contains" => Compare::Contains(v.clone()),
        _ => Compare::Exists(v.as_bool().ok_or("`exists` must be true or false")?),
    })
}

/// `"#rrggbb"` or `"#rrggbbaa"` (alpha defaults to 255).
pub fn parse_colour(s: &str) -> Option<Rgba> {
    let h = s.trim().strip_prefix('#')?;
    if !(h.len() == 6 || h.len() == 8) || !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some(Rgba([
        byte(0)?,
        byte(2)?,
        byte(4)?,
        if h.len() == 8 { byte(6)? } else { 255 },
    ]))
}

fn parse_vec2(v: &Value) -> Option<Vec2> {
    let a = v.as_array()?;
    match a.as_slice() {
        [x, y] => {
            let (x, y) = (x.as_f64()? as f32, y.as_f64()? as f32);
            (x.is_finite() && y.is_finite()).then(|| Vec2::new(x, y))
        }
        _ => None,
    }
}

fn parse_button(v: Option<&Value>) -> Result<PointerButton, String> {
    match v.map(|b| b.as_str()) {
        None => Ok(PointerButton::Primary),
        Some(Some("primary" | "left")) => Ok(PointerButton::Primary),
        Some(Some("secondary" | "right")) => Ok(PointerButton::Secondary),
        Some(Some("middle")) => Ok(PointerButton::Middle),
        _ => Err("`button` must be primary, secondary or middle".into()),
    }
}

fn parse_modifiers(v: Option<&Value>) -> Result<Modifiers, String> {
    let mut m = Modifiers::NONE;
    let Some(v) = v else { return Ok(m) };
    let list = v
        .as_array()
        .ok_or("`modifiers` must be a list like [\"ctrl\", \"shift\"]")?;
    for x in list {
        match x.as_str().map(str::to_ascii_lowercase).as_deref() {
            Some("ctrl" | "control" | "command" | "cmd") => {
                m.ctrl = true;
                m.command = true;
            }
            Some("shift") => m.shift = true,
            Some("alt") => m.alt = true,
            _ => return Err(format!("unknown modifier {x}")),
        }
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_step_kind_parses() {
        let text = r##"
# comment
// another comment

{"action": "file.open_path", "args": {"path": "${fixtures}/a.terrane"}}
{"click": {"label": "Edit", "role": "menu_button"}, "button": "secondary", "count": 2, "modifiers": ["ctrl"]}
{"drag": {"from": {"node": 3, "port": "out"}, "to": {"pane": "editor", "uv": [0.2, 0.8]}, "steps": 4}}
{"key": "Ctrl+Shift+Z"}
{"type": "noise"}
{"scroll": {"at": {"pos": [10, 20]}, "delta": [0, -120]}}
{"wait": {"frames": 3}}
{"wait": {"seconds": 0.5}}
{"wait": {"idle": true}, "timeout": 5}
{"wait": {"until": {"state": "/doc/nodes", "eq": 10}}}
{"screenshot": "${out}/a.png"}
{"dump_ui": "b.json"}
{"caption": "Hello", "seconds": 1.5}
{"assert": {"target": {"label": "Build"}, "enabled": true}}
"##;
        let mut vars = Vars::new();
        vars.set("fixtures", "/fx");
        vars.set("out", "/o");
        let steps = parse_script(text, &vars).unwrap();
        let names: Vec<_> = steps.iter().map(|s| s.kind.name()).collect();
        assert_eq!(
            names,
            [
                "action",
                "click",
                "drag",
                "key",
                "type",
                "scroll",
                "wait",
                "wait",
                "wait",
                "wait",
                "screenshot",
                "dump_ui",
                "caption",
                "assert"
            ]
        );
        assert_eq!(steps[0].line, 5);
        assert_eq!(
            steps[0].kind,
            StepKind::Action {
                id: "file.open_path".into(),
                args: json!({"path": "/fx/a.terrane"})
            }
        );
        match &steps[1].kind {
            StepKind::Click {
                target,
                button,
                count,
                modifiers,
                force,
            } => {
                assert_eq!(
                    *target,
                    Target::Label {
                        label: "Edit".into(),
                        role: Some("menu_button".into()),
                        pane: None,
                        index: None,
                        uv: None
                    }
                );
                assert_eq!(*button, PointerButton::Secondary);
                assert_eq!(*count, 2);
                assert!(modifiers.ctrl && !force);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(steps[8].timeout, 5.0);
        assert_eq!(steps[7].timeout, DEFAULT_TIMEOUT_S);
        assert_eq!(steps[10].kind, StepKind::Screenshot("/o/a.png".into()));
        assert_eq!(
            steps[12].kind,
            StepKind::Caption {
                text: "Hello".into(),
                seconds: 1.5
            }
        );
        assert_eq!(steps[8].kind, StepKind::Wait(Wait::Until(Condition::Idle)));
    }

    #[test]
    fn errors_name_the_line_and_the_problem() {
        let e = parse_script("{\"wait\": {\"frames\": 1}}\n{nope", &Vars::new()).unwrap_err();
        assert_eq!(e.line, 2);
        assert!(e.message.contains("JSON"), "{e}");
        assert!(e.to_string().starts_with("line 2:"));
        let e = parse_script(
            "{\"click\": {\"label\": \"${missing_var_x}\"}}",
            &Vars::new(),
        )
        .unwrap_err();
        assert!(e.message.contains("missing_var_x"), "{e}");
        for (bad, word) in [
            (json!({}), "no step key"),
            (
                json!({"click": {"label": "a"}, "key": "A"}),
                "more than one",
            ),
            (json!({"click": {"label": "a"}, "bogus": 1}), "unknown key"),
            (json!({"click": {"label": "a", "role": "widget"}}), "role"),
            (json!({"click": {"what": 1}}), "label, node, pane or pos"),
            (json!({"click": {"label": "a"}, "count": 9}), "count"),
            (json!({"key": "Hyper+Q"}), "chord"),
            (json!({"wait": {"frames": -1}}), "frames"),
            (json!({"wait": {"idle": false}}), "idle"),
            (json!({"wait": {"frames": 1, "seconds": 1}}), "exactly one"),
            (json!({"assert": {"state": "doc"}}), "pointer"),
            (
                json!({"assert": {"state": "/doc", "eq": 1, "ne": 2}}),
                "exactly one",
            ),
            (json!({"assert": {"pixel": {"pos": [1, 1]}}}), "eq, ne"),
            (
                json!({"assert": {"pixel": {"pos": [1, 1]}, "eq": "red"}}),
                "colour",
            ),
            (json!({"assert": {"whatever": 1}}), "condition needs"),
            (json!({"scroll": {"delta": [0, 1]}}), "at"),
            (json!({"drag": {"from": {"pos": [0, 0]}}}), "to"),
            (json!({"wait": {"frames": 1}, "timeout": 0}), "timeout"),
            (
                json!({"click": {"label": "a"}, "button": "fourth"}),
                "button",
            ),
            (
                json!({"click": {"label": "a"}, "modifiers": ["hyper"]}),
                "modifier",
            ),
            (json!(3), "object"),
        ] {
            let e = parse_step(&bad).unwrap_err();
            assert!(e.contains(word), "{bad}: {e}");
        }
    }

    #[test]
    fn targets_and_conditions() {
        assert_eq!(
            parse_target(&json!({"pane": "viewport"})).unwrap(),
            Target::Pane {
                pane: "viewport".into(),
                uv: Vec2::splat(0.5)
            }
        );
        assert_eq!(
            parse_target(&json!({"pos": [3, 4]})).unwrap(),
            Target::Pos(egui::pos2(3.0, 4.0))
        );
        assert!(parse_target(&json!({"pos": [3, 4], "uv": [0, 0]})).is_err());
        assert!(matches!(
            parse_target(&json!({"node": 7, "port": "out"})).unwrap(),
            Target::Node { node: 7, port: Some(p), uv: None } if p == "out"
        ));
        // short form: a label condition means "exists"
        assert!(matches!(
            parse_condition(&json!({"label": "Build"})).unwrap(),
            Condition::Target { exists: true, .. }
        ));
        assert!(matches!(
            parse_condition(&json!({"target": {"label": "X"}, "exists": false})).unwrap(),
            Condition::Target { exists: false, .. }
        ));
        assert!(matches!(
            parse_condition(&json!({"all": [{"idle": true}, {"not": {"label": "A"}}]})).unwrap(),
            Condition::All(v) if v.len() == 2
        ));
        assert!(matches!(
            parse_condition(&json!({"any": [{"idle": false}]})).unwrap(),
            Condition::Any(_)
        ));
        assert_eq!(
            parse_condition(&json!({"state": "/doc/nodes", "ge": 3})).unwrap(),
            Condition::State {
                pointer: "/doc/nodes".into(),
                compare: Compare::Ge(3.0)
            }
        );
        assert!(matches!(
            parse_condition(
                &json!({"pixel": {"pane": "viewport"}, "ne": "#121316", "tolerance": 6})
            )
            .unwrap(),
            Condition::Pixel {
                ne: Some(Rgba([0x12, 0x13, 0x16, 255])),
                tolerance: 6,
                ..
            }
        ));
        assert_eq!(parse_colour("#01020304"), Some(Rgba([1, 2, 3, 4])));
        assert_eq!(parse_colour("#0102"), None);
        assert_eq!(parse_colour("121316"), None);
        assert_eq!(parse_colour("#zz0000"), None);
    }

    #[test]
    fn variables_expand_and_fixtures_are_found() {
        let mut v = Vars::new();
        v.set("a", "1");
        assert_eq!(v.expand("x${a}y${a}").unwrap(), "x1y1");
        assert!(v.expand("${a").is_err());
        assert!(v.expand("${nope_not_set_anywhere}").is_err());
        assert_eq!(v.expand("plain").unwrap(), "plain");
        assert_eq!(
            v.expand_json(&json!({"k": ["${a}", 2, null]})).unwrap(),
            json!({"k": ["1", 2, null]})
        );
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("tests/fixtures")).unwrap();
        std::fs::create_dir_all(d.path().join("tests/ui/x")).unwrap();
        let script = d.path().join("tests/ui/x/s.jsonl");
        assert_eq!(
            find_fixtures(&d.path().join("tests/ui/x")),
            Some(d.path().join("tests/fixtures"))
        );
        let vars = Vars::for_script(&script, Path::new("/out"));
        assert_eq!(vars.get("out").as_deref(), Some("/out"));
        assert!(vars.get("script_dir").unwrap().ends_with("tests/ui/x"));
        if std::env::var_os("TERRANE_FIXTURES").is_none() {
            assert!(vars.get("fixtures").unwrap().ends_with("tests/fixtures"));
        }
        let e = load_script(&d.path().join("none.jsonl"), &vars).unwrap_err();
        assert_eq!(e.line, 0);
        assert!(e.to_string().contains("cannot read"));
    }
}
