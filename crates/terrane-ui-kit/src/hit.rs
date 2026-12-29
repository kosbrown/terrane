//! HitRegistry (K1; plan 2.8 and section 4 "Automation").
//!
//! Every kit widget, and every canvas item of the panels (nodes, ports, panes), registers one
//! [`HitEntry`] per pass: label, role, screen rect and state. Scripts (A2) and tests resolve
//! their targets here (`label`, `node`/`port`, `pane` + `uv`) in both test tiers, without
//! AccessKit. The registry lives in the egui context's temporary data.
//!
//! Lifecycle: entries registered during pass N are collected; the first registration of pass
//! N+1 (or [`HitRegistry::begin_pass`]) makes them the completed frame that
//! [`HitRegistry::frame`] returns. A host may call `begin_pass` at the start of every pass so
//! that a pass that registers nothing also replaces the previous frame.

use egui::{Context, Id, Pos2, Rect, Response, Ui, Vec2};
use serde_json::{Value, json};

use crate::tokens::metrics;

/// What kind of thing an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HitRole {
    /// Push button (text or icon).
    Button,
    /// Toggle button or check box.
    Toggle,
    /// Slider (with or without a value field).
    Slider,
    /// Numeric field or stepper.
    NumberField,
    /// Single-line text field.
    TextField,
    /// Search field.
    Search,
    /// One option of a segmented control.
    Segment,
    /// Drop-down menu button (pop-up menu).
    MenuButton,
    /// Item of a menu, context menu or pop-up.
    MenuItem,
    /// Disclosure (collapsible section) header.
    Disclosure,
    /// Tab.
    Tab,
    /// Thumbnail.
    Thumbnail,
    /// Progress bar (not interactive).
    Progress,
    /// Banner (not interactive; its action button registers separately).
    Banner,
    /// Toast (not interactive; its buttons register separately).
    Toast,
    /// Sheet (modal dialog) surface.
    Sheet,
    /// Popover surface.
    Popover,
    /// Toolbar container.
    Toolbar,
    /// List row.
    Row,
    /// Node card of the graph canvas.
    Node,
    /// Port of a node card (register the 24 x 24 hit area, not the 10 px circle).
    Port,
    /// A pane (viewport, graph canvas): targets with `uv` inside its rect.
    Pane,
    /// Static text or other non-interactive item.
    Label,
}

impl HitRole {
    /// Whether the role is interactive (and must be at least 24 x 24).
    pub const fn is_interactive(self) -> bool {
        !matches!(
            self,
            HitRole::Progress
                | HitRole::Banner
                | HitRole::Toast
                | HitRole::Sheet
                | HitRole::Popover
                | HitRole::Toolbar
                | HitRole::Pane
                | HitRole::Label
        )
    }

    /// Lower-case name for dumps and scripts.
    pub const fn name(self) -> &'static str {
        match self {
            HitRole::Button => "button",
            HitRole::Toggle => "toggle",
            HitRole::Slider => "slider",
            HitRole::NumberField => "number_field",
            HitRole::TextField => "text_field",
            HitRole::Search => "search",
            HitRole::Segment => "segment",
            HitRole::MenuButton => "menu_button",
            HitRole::MenuItem => "menu_item",
            HitRole::Disclosure => "disclosure",
            HitRole::Tab => "tab",
            HitRole::Thumbnail => "thumbnail",
            HitRole::Progress => "progress",
            HitRole::Banner => "banner",
            HitRole::Toast => "toast",
            HitRole::Sheet => "sheet",
            HitRole::Popover => "popover",
            HitRole::Toolbar => "toolbar",
            HitRole::Row => "row",
            HitRole::Node => "node",
            HitRole::Port => "port",
            HitRole::Pane => "pane",
            HitRole::Label => "label",
        }
    }
}

/// One registered target.
#[derive(Clone, Debug, PartialEq)]
pub struct HitEntry {
    /// Visible or accessible label (sentence case), the `label` target of scripts.
    pub label: String,
    /// Role.
    pub role: HitRole,
    /// Screen rect in points.
    pub rect: Rect,
    /// The part of `rect` that its pane shows (all of it when the caller gave only a rect). A
    /// control that is scrolled away has a negative or a smaller part.
    pub shown: Rect,
    /// egui id of the widget (`Id::NULL` when the item has none).
    pub id: Id,
    /// Enabled.
    pub enabled: bool,
    /// Has keyboard focus.
    pub focused: bool,
    /// Selected / checked / open, when the widget has such a state.
    pub selected: Option<bool>,
    /// Current value as text (slider value, field text, segment choice).
    pub value: Option<String>,
    /// Graph node id (canvas items).
    pub node: Option<u64>,
    /// Port name (canvas items).
    pub port: Option<String>,
    /// Pane name (viewport, graph canvas, ...).
    pub pane: Option<String>,
}

impl HitEntry {
    /// An entry with a label, role and rect; enabled, not focused, no id.
    pub fn new(label: impl Into<String>, role: HitRole, rect: Rect) -> Self {
        Self {
            label: label.into(),
            role,
            rect,
            shown: rect,
            id: Id::NULL,
            enabled: true,
            focused: false,
            selected: None,
            value: None,
            node: None,
            port: None,
            pane: None,
        }
    }

    /// An entry from a widget response (id, rect, enabled, focus).
    pub fn from_response(label: impl Into<String>, role: HitRole, response: &Response) -> Self {
        Self {
            id: response.id,
            enabled: response.enabled(),
            focused: response.has_focus(),
            shown: response.rect.intersect(response.interact_rect),
            ..Self::new(label, role, response.rect)
        }
    }

    /// Set the egui id.
    pub fn with_id(mut self, id: Id) -> Self {
        self.id = id;
        self
    }

    /// Set enabled.
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Set the selected state.
    pub fn with_selected(mut self, selected: bool) -> Self {
        self.selected = Some(selected);
        self
    }

    /// Set the value text.
    pub fn with_value(mut self, value: impl Into<String>) -> Self {
        self.value = Some(value.into());
        self
    }

    /// Set the graph node id.
    pub fn with_node(mut self, node: u64) -> Self {
        self.node = Some(node);
        self
    }

    /// Set the port name.
    pub fn with_port(mut self, port: impl Into<String>) -> Self {
        self.port = Some(port.into());
        self
    }

    /// Set the pane name.
    pub fn with_pane(mut self, pane: impl Into<String>) -> Self {
        self.pane = Some(pane.into());
        self
    }

    /// No part of the item is scrolled out of its pane.
    pub fn is_fully_shown(&self) -> bool {
        self.shown.contains_rect(self.rect)
    }

    /// The centre of the rect: where a script clicks.
    pub fn center(&self) -> Pos2 {
        self.rect.center()
    }

    /// The point at `uv` (0..1 in both axes) of the rect.
    pub fn point_at(&self, uv: Vec2) -> Pos2 {
        self.rect.min + self.rect.size() * uv
    }

    /// JSON object for `--dump-ui` and failure artefacts.
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "label": self.label,
            "role": self.role.name(),
            "rect": [self.rect.min.x, self.rect.min.y, self.rect.max.x, self.rect.max.y],
            "id": format!("{:016x}", self.id.value()),
            "enabled": self.enabled,
            "focused": self.focused,
        });
        if let Some(obj) = v.as_object_mut() {
            if let Some(s) = self.selected {
                obj.insert("selected".into(), json!(s));
            }
            if let Some(s) = &self.value {
                obj.insert("value".into(), json!(s));
            }
            if let Some(n) = self.node {
                obj.insert("node".into(), json!(n));
            }
            if let Some(p) = &self.port {
                obj.insert("port".into(), json!(p));
            }
            if let Some(p) = &self.pane {
                obj.insert("pane".into(), json!(p));
            }
        }
        v
    }
}

#[derive(Clone, Default)]
struct HitStore {
    pass: u64,
    current: Vec<HitEntry>,
    complete: Vec<HitEntry>,
}

fn store_id() -> Id {
    Id::unique("terrane-ui-kit::hit-registry")
}

/// The entries of one completed pass, in registration order (later entries are drawn on top).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HitRegistry {
    entries: Vec<HitEntry>,
}

impl HitRegistry {
    /// A registry holding `entries` (tests and tools).
    pub fn from_entries(entries: Vec<HitEntry>) -> Self {
        Self { entries }
    }

    /// Register an entry for the current pass.
    pub fn register(ctx: &Context, entry: HitEntry) {
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            let s = d.get_temp_mut_or_default::<HitStore>(store_id());
            if s.pass != pass {
                s.complete = std::mem::take(&mut s.current);
                s.pass = pass;
            }
            s.current.push(entry);
        });
    }

    /// Start a new pass explicitly: what was registered so far becomes the completed frame.
    pub fn begin_pass(ctx: &Context) {
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            let s = d.get_temp_mut_or_default::<HitStore>(store_id());
            if s.pass != pass {
                s.complete = std::mem::take(&mut s.current);
                s.pass = pass;
            }
        });
    }

    /// The entries of the last completed pass.
    pub fn frame(ctx: &Context) -> Self {
        let pass = ctx.cumulative_pass_nr();
        let entries = ctx.data(|d| {
            d.get_temp::<HitStore>(store_id())
                .map(|s| {
                    if s.pass == pass {
                        s.complete
                    } else {
                        s.current
                    }
                })
                .unwrap_or_default()
        });
        Self { entries }
    }

    /// All entries.
    pub fn entries(&self) -> &[HitEntry] {
        &self.entries
    }

    /// Number of entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The topmost entry with exactly this label (the last registered one).
    pub fn by_label(&self, label: &str) -> Option<&HitEntry> {
        self.entries.iter().rev().find(|e| e.label == label)
    }

    /// Every entry with this label.
    pub fn all_by_label(&self, label: &str) -> Vec<&HitEntry> {
        self.entries.iter().filter(|e| e.label == label).collect()
    }

    /// Every entry of a role.
    pub fn by_role(&self, role: HitRole) -> Vec<&HitEntry> {
        self.entries.iter().filter(|e| e.role == role).collect()
    }

    /// The entry of a graph node.
    pub fn node(&self, node: u64) -> Option<&HitEntry> {
        self.entries
            .iter()
            .rev()
            .find(|e| e.node == Some(node) && e.role == HitRole::Node)
    }

    /// The entry of a port of a graph node.
    pub fn port(&self, node: u64, port: &str) -> Option<&HitEntry> {
        self.entries
            .iter()
            .rev()
            .find(|e| e.node == Some(node) && e.port.as_deref() == Some(port))
    }

    /// The entry of a pane.
    pub fn pane(&self, pane: &str) -> Option<&HitEntry> {
        self.entries
            .iter()
            .rev()
            .find(|e| e.pane.as_deref() == Some(pane) && e.role == HitRole::Pane)
    }

    /// The screen point at `uv` of a pane.
    pub fn pane_point(&self, pane: &str, uv: Vec2) -> Option<Pos2> {
        self.pane(pane).map(|e| e.point_at(uv))
    }

    /// The entry with keyboard focus.
    pub fn focused(&self) -> Option<&HitEntry> {
        self.entries.iter().rev().find(|e| e.focused)
    }

    /// The topmost entry whose rect contains `pos`.
    pub fn at(&self, pos: Pos2) -> Option<&HitEntry> {
        self.entries.iter().rev().find(|e| e.rect.contains(pos))
    }

    /// Interactive entries smaller than `min` points in width or height (the 24 x 24 rule).
    pub fn undersized(&self, min: f32) -> Vec<&HitEntry> {
        self.entries
            .iter()
            .filter(|e| {
                e.role.is_interactive()
                    && (e.rect.width() + 1e-3 < min || e.rect.height() + 1e-3 < min)
            })
            .collect()
    }

    /// Interactive entries under the plan's minimum target ([`metrics::MIN_TARGET`]).
    pub fn undersized_targets(&self) -> Vec<&HitEntry> {
        self.undersized(metrics::MIN_TARGET)
    }

    /// The whole frame as a JSON array.
    pub fn to_json(&self) -> Value {
        Value::Array(self.entries.iter().map(HitEntry::to_json).collect())
    }
}

/// Register a widget response in one call (used by every kit widget).
pub trait HitExt: Sized {
    /// Register `self` under `label` with `role`; returns `self` for chaining.
    fn hit(self, ui: &Ui, label: &str, role: HitRole) -> Self;
}

impl HitExt for Response {
    fn hit(self, ui: &Ui, label: &str, role: HitRole) -> Self {
        HitRegistry::register(ui.ctx(), HitEntry::from_response(label, role, &self));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
    }

    #[test]
    fn frames_rotate_by_pass() {
        let ctx = Context::default();
        let mut label = "first";
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let r = ui.button(label);
                let _ = r.hit(ui, label, HitRole::Button);
                // Inside the pass, the frame is the previous completed one.
                let f = HitRegistry::frame(ui.ctx());
                assert!(f.by_label(label).is_none());
            });
            out.textures_delta.clear();
            let f = HitRegistry::frame(&ctx);
            assert_eq!(f.len(), 1);
            assert_eq!(f.by_label(label).map(|e| e.role), Some(HitRole::Button));
            label = "second";
        }
        // A pass that registers nothing replaces the frame only with begin_pass.
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            HitRegistry::begin_pass(ui.ctx());
        });
        out.textures_delta.clear();
        assert!(HitRegistry::frame(&ctx).is_empty());
    }

    #[test]
    fn queries() {
        let reg = HitRegistry::from_entries(vec![
            HitEntry::new("Build", HitRole::Button, rect(0.0, 0.0, 60.0, 28.0)),
            HitEntry::new("Viewport", HitRole::Pane, rect(0.0, 30.0, 200.0, 100.0))
                .with_pane("viewport"),
            HitEntry::new("Mountain", HitRole::Node, rect(10.0, 40.0, 150.0, 60.0)).with_node(7),
            HitEntry::new("out", HitRole::Port, rect(148.0, 53.0, 24.0, 24.0))
                .with_node(7)
                .with_port("out"),
            HitEntry::new("Build", HitRole::MenuItem, rect(0.0, 200.0, 120.0, 26.0))
                .with_selected(true)
                .with_value("x")
                .with_enabled(false)
                .with_id(Id::unique(3)),
            HitEntry::new("tiny", HitRole::Button, rect(0.0, 0.0, 20.0, 20.0)),
        ]);
        assert_eq!(reg.len(), 6);
        assert!(!reg.is_empty());
        assert_eq!(
            reg.by_label("Build").map(|e| e.role),
            Some(HitRole::MenuItem)
        );
        assert_eq!(reg.all_by_label("Build").len(), 2);
        assert_eq!(reg.by_role(HitRole::Pane).len(), 1);
        assert_eq!(reg.node(7).map(|e| e.label.as_str()), Some("Mountain"));
        assert_eq!(reg.port(7, "out").map(|e| e.rect.width()), Some(24.0));
        assert!(reg.port(7, "in").is_none());
        assert_eq!(
            reg.pane_point("viewport", egui::vec2(0.5, 0.5)),
            Some(egui::pos2(100.0, 80.0))
        );
        assert!(reg.focused().is_none());
        assert_eq!(
            reg.at(egui::pos2(50.0, 50.0)).map(|e| e.role),
            Some(HitRole::Node)
        );
        let small: Vec<_> = reg
            .undersized_targets()
            .iter()
            .map(|e| e.label.clone())
            .collect();
        assert_eq!(small, vec!["tiny".to_owned()]);
        assert_eq!(reg.entries()[0].center(), egui::pos2(30.0, 14.0));
        let j = reg.to_json();
        assert_eq!(j.as_array().map(Vec::len), Some(6));
        assert_eq!(j[4]["selected"], json!(true));
        assert_eq!(j[3]["port"], json!("out"));
        assert_eq!(j[1]["pane"], json!("viewport"));
        assert_eq!(j[2]["node"], json!(7));
        assert_eq!(j[4]["value"], json!("x"));
        assert_eq!(j[0]["role"], json!("button"));
    }

    #[test]
    fn roles() {
        assert!(HitRole::Button.is_interactive());
        assert!(!HitRole::Pane.is_interactive());
        assert!(!HitRole::Progress.is_interactive());
        assert_eq!(HitRole::NumberField.name(), "number_field");
    }

    #[test]
    fn from_response_takes_state() {
        let ctx = Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = ui.add_enabled(false, egui::Button::new("Off"));
            let e = HitEntry::from_response("Off", HitRole::Button, &r);
            assert!(!e.enabled);
            assert_eq!(e.id, r.id);
            assert_eq!(e.rect, r.rect);
        });
        out.textures_delta.clear();
    }
}
