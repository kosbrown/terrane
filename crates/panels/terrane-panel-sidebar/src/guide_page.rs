//! The page of one node, as the Node guide (Help > Node guide) and the tour of all nodes show
//! it (plan 6.1). The content comes from `terrane_app_core::guide::pages`; this module draws it
//! and says what a click asks for ([`PageAsk`]).
//!
//! The order: what the node does, what it does in this graph (the tour only), what to look for,
//! at most three main settings with their effect and a "Try <value>" button. The other parts
//! are closed: All settings, How it works, Inputs and outputs, When to use it.
//!
//! A try button and "Use default" change the node of the graph that [`NodePage::node`] names;
//! without a node, the settings have only their texts. A change is one undo step, also when it
//! changes more than one setting. "Use default" is only there after a change. In the tour it
//! gives back the value that the tour has ([`NodePage::base`]): the tour uses small sizes, and
//! the default of the program can be slow there.
//!
//! Keyboard: Tab goes through the controls in the order of the page, and the page scrolls to
//! the control that gets the focus.

use egui::{Response, Ui};
use terrane_app_core::action::Action;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::guide::page_text::{TryValue, value_text};
use terrane_app_core::guide::pages::{ChainStep, GuidePage, PortLine, SettingLine, SimilarNode};
use terrane_core::graph::NodeId;
use terrane_core::params::{ParamSpec, ParamValue, Params};
use terrane_panel_graph::canvas::paint_port;
use terrane_panel_graph::model::{kind_color, shape};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::{Button, focus_ring, section_header};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::disclosure::Disclosure;

/// Headings of the open parts.
pub const WHAT: &str = "What it does";
pub const IN_THIS_GRAPH: &str = "In this graph";
pub const LOOK_FOR: &str = "Look for";
pub const MAIN_SETTINGS: &str = "Main settings";
/// Headings of the closed parts.
pub const ALL_SETTINGS: &str = "All settings";
pub const HOW: &str = "How it works";
pub const PORTS: &str = "Inputs and outputs";
pub const WHEN: &str = "When to use it";
/// Headings in the part [`WHEN`].
pub const WHEN_NOT: &str = "When not to use it";
pub const SIMILAR: &str = "Similar nodes";
pub const TIPS: &str = "Tips";
/// The button that gives a setting back its value from before the try.
pub const USE_DEFAULT: &str = "Use default";
/// The line for a text that the docs do not have.
pub const NOT_DESCRIBED: &str = "Not described yet.";

/// Left padding of a row's text in points.
pub const ROW_PADDING: f32 = 8.0;
/// Space between the blocks of a page, in points (8 pt grid).
pub const GAP: f32 = 8.0;
/// Radius of a port marker, in points.
const MARKER_RADIUS: f32 = 5.0;
/// Width of the marker column of a port row, in points.
const MARKER_WIDTH: f32 = 16.0;

/// The label of a try button.
pub fn try_label(value: &TryValue) -> String {
    format!("Try {}", value.label)
}

/// What a click on a page asked for.
#[derive(Debug)]
pub enum PageAsk {
    /// Show the page of this node type.
    Open(String),
    /// Change the graph.
    Do(Box<Action>),
}

/// The page of a node type.
pub struct NodePage<'a> {
    pub page: &'a GuidePage,
    /// The node of the graph that the try buttons change, with its values.
    pub node: Option<(NodeId, &'a Params)>,
    /// The values that "Use default" gives back. A setting that is not in it, or no `base`,
    /// gives the default of the program.
    pub base: Option<&'a Params>,
    /// What the node does in the graph of the tour.
    pub note: Option<&'a str>,
}

impl NodePage<'_> {
    /// The open parts and then the closed parts.
    pub fn show(&self, ui: &mut Ui) -> Option<PageAsk> {
        let open = self.open_parts(ui);
        self.closed_parts(ui).or(open)
    }

    /// The parts that are always open.
    pub fn open_parts(&self, ui: &mut Ui) -> Option<PageAsk> {
        block(ui, WHAT);
        body(ui, self.page.what);
        if let Some(note) = self.note {
            block(ui, IN_THIS_GRAPH);
            body(ui, note);
        }
        block(ui, LOOK_FOR);
        text_or_missing(ui, self.page.look.as_deref());
        if self.page.main_settings.is_empty() {
            return None;
        }
        block(ui, MAIN_SETTINGS);
        self.settings(ui, &self.page.main_settings)
    }

    /// The parts that are closed at first.
    pub fn closed_parts(&self, ui: &mut Ui) -> Option<PageAsk> {
        let p = self.page;
        let mut ask = None;
        ui.add_space(GAP);
        if !p.more_settings.is_empty() {
            let more = self.part(ui, ALL_SETTINGS, |ui| self.settings(ui, &p.more_settings));
            ask = ask.or(more.flatten());
        }
        self.part(ui, HOW, |ui| text_or_missing(ui, p.how.as_deref()));
        self.part(ui, PORTS, |ui| {
            for (title, ports, input) in
                [("Inputs", &p.inputs, true), ("Outputs", &p.outputs, false)]
            {
                if ports.is_empty() {
                    continue;
                }
                section_header(ui, title);
                for port in ports {
                    port_row(ui, port, input);
                }
            }
        });
        let similar = self.part(ui, WHEN, |ui| {
            text_or_missing(ui, p.when.as_deref());
            block(ui, WHEN_NOT);
            text_or_missing(ui, p.not.as_deref());
            let ask = self.similar(ui);
            if !p.tips.is_empty() {
                block(ui, TIPS);
                for tip in &p.tips {
                    body(ui, &format!("\u{2022} {tip}"));
                }
            }
            ask
        });
        ask.or(similar.flatten())
    }

    /// One closed part.
    fn part<R>(&self, ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
        let r = Disclosure::new(title)
            .id_salt(("node-page", title, self.page.type_id))
            .default_open(false)
            .show(ui, add);
        follow_focus(&r.header);
        r.body
    }

    fn similar(&self, ui: &mut Ui) -> Option<PageAsk> {
        if self.page.similar.is_empty() {
            return None;
        }
        block(ui, SIMILAR);
        let mut ask = None;
        for SimilarNode {
            type_id,
            label,
            text,
        } in &self.page.similar
        {
            if link_row(ui, label, None, text).clicked() {
                ask = Some(PageAsk::Open(type_id.clone()));
            }
        }
        ask
    }

    fn settings(&self, ui: &mut Ui, lines: &[SettingLine]) -> Option<PageAsk> {
        let mut ask = None;
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                ui.add_space(GAP * 0.5);
            }
            ask = self.setting(ui, line).or(ask);
        }
        ask
    }

    /// The value of a setting before a change.
    fn base_value(&self, id: &str) -> Option<ParamValue> {
        let own = self.base.and_then(|b| b.get(id)).cloned();
        own.or_else(|| {
            let mut lines = (self.page.main_settings.iter()).chain(&self.page.more_settings);
            lines
                .find(|l| l.spec.id == id)
                .map(|l| l.spec.default_value())
        })
    }

    /// One setting: its name with the value it has now, its effect, and its buttons.
    fn setting(&self, ui: &mut Ui, line: &SettingLine) -> Option<PageAsk> {
        let t = tokens(ui.ctx());
        let spec = line.spec;
        let value_of = |id: &str| {
            let own = self.node.and_then(|(_, params)| params.get(id)).cloned();
            own.or_else(|| {
                let mut all = (self.page.main_settings.iter()).chain(&self.page.more_settings);
                // no node: what a new node has
                all.find(|l| l.spec.id == id).map(|l| match self.node {
                    Some(_) => l.spec.default_value(),
                    None => l.spec.new_value(),
                })
            })
        };
        let value = value_of(spec.id);
        ui.horizontal(|ui| {
            ui.label(TextRole::Label.rich(spec.label).color(t.text));
            if self.node.is_some()
                && let Some(v) = &value
            {
                let text = value_text(spec, v);
                ui.add(
                    egui::Label::new(TextRole::Value.rich(&text).color(t.text_secondary))
                        .truncate(),
                );
            }
        });
        match &line.effect {
            Some(e) => caption_text(ui, e),
            None => {
                if !spec.help.is_empty() {
                    caption_text(ui, spec.help);
                }
                caption_text(ui, NOT_DESCRIBED);
            }
        }
        let (node, _) = self.node?;
        let changed = value != self.base_value(spec.id);
        let tries = self.tries_that_show(line);
        if tries.is_empty() && !changed {
            return None;
        }
        let mut ask = None;
        ui.horizontal_wrapped(|ui| {
            let mut first = None;
            for v in tries {
                let r = self.button(ui, line, &try_label(v));
                // a try value that the node has already: the button stays (so the keyboard focus
                // stays too) and does nothing
                let news = v
                    .set
                    .iter()
                    .any(|(id, want)| value_of(id).as_ref() != Some(want));
                if r.clicked() && news {
                    let edits = (v.set.iter()).map(|(id, want)| (*id, Some(want.clone())));
                    ask = Some(set_all(node, edits));
                }
                first.get_or_insert(r.id);
            }
            if !changed {
                return;
            }
            let r = self.button(ui, line, USE_DEFAULT);
            if r.clicked() {
                // also the settings that a try button of this setting changed
                let with = line.tries.iter().flat_map(|t| &t.set).map(|(id, _)| *id);
                let mut ids: Vec<&'static str> = vec![spec.id];
                ids.extend(with.filter(|id| *id != spec.id));
                ids.dedup();
                let old = |id| (id, self.base.and_then(|b| b.get(id)).cloned());

                ask = Some(set_all(node, ids.into_iter().map(old)));
                // the button goes away: the keyboard goes on at the try button
                if let Some(id) = first.filter(|_| r.has_focus()) {
                    ui.memory_mut(|m| m.request_focus(id));
                }
            }
        });
        ask
    }

    /// The try values that the user can see in the properties of this node. Another value of the
    /// node can hide the setting: the button would change nothing then.
    fn tries_that_show<'l>(&self, line: &'l SettingLine) -> Vec<&'l TryValue> {
        if line.tries.is_empty() {
            return Vec::new();
        }
        let lines = (self.page.main_settings.iter()).chain(&self.page.more_settings);
        let settings: Vec<&ParamSpec> = lines.map(|l| l.spec).collect();
        let mut now = Params::default();
        for s in &settings {
            now.set(s.id, s.default_value());
        }
        for (id, v) in self.node.iter().flat_map(|(_, params)| params.iter()) {
            now.set(id, v.clone());
        }
        let shows = |t: &&TryValue| !t.hidden(&settings, now.clone());
        line.tries.iter().filter(shows).collect()
    }

    /// A small button of a setting. A screen reader says the setting too: more than one setting
    /// can have a button "Try 2".
    fn button(&self, ui: &mut Ui, line: &SettingLine, label: &str) -> Response {
        let r = ui.add(Button::new(label).dense(true));
        let name = format!("{}: {label}", line.spec.label);
        ui.ctx().accesskit_node_builder(r.id, |b| b.set_label(name));
        follow_focus(&r);
        r
    }
}

/// One undo step that sets the settings of a node (`None`: the default of the program).
fn set_all(
    node: NodeId,
    values: impl Iterator<Item = (&'static str, Option<ParamValue>)>,
) -> PageAsk {
    let mut t = Transaction::new("Set parameter");
    for (param, value) in values {
        t.push(Edit::SetParam {
            node,
            param: param.to_string(),
            value,
        });
    }
    PageAsk::Do(Box::new(Action::Apply(t)))
}

/// Scroll the page to a control that just got the keyboard focus.
pub fn follow_focus(r: &Response) {
    if r.gained_focus() {
        r.scroll_to_me(None);
    }
}

/// A section header with the page gap above it.
pub fn block(ui: &mut Ui, title: &str) {
    ui.add_space(GAP);
    section_header(ui, title);
}

pub fn body(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Body.rich(text).color(t.text)).wrap());
}

pub fn caption_text(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Caption.rich(text).color(t.text_secondary)).wrap());
}

fn text_or_missing(ui: &mut Ui, text: Option<&str>) {
    match text {
        Some(text) => body(ui, text),
        None => caption_text(ui, NOT_DESCRIBED),
    }
}

/// One port: its marker (the shape and colour of the graph), label and summary, then what comes
/// in or goes out.
fn port_row(ui: &mut Ui, port: &PortLine, input: bool) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        let size = egui::vec2(MARKER_WIDTH, MARKER_WIDTH);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        paint_port(
            ui.painter(),
            rect.center(),
            MARKER_RADIUS,
            kind_color(&t, port.kind),
            shape(port.kind),
            true,
            t.card,
        );
        ui.label(TextRole::Label.rich(port.label).color(t.text));
        let summary = port.summary(input);
        ui.add(
            egui::Label::new(TextRole::Caption.rich(&summary).color(t.text_secondary)).truncate(),
        );
    });
    ui.horizontal(|ui| {
        ui.add_space(MARKER_WIDTH + ui.spacing().item_spacing.x);
        match &port.text {
            Some(text) => caption_text(ui, text),
            None => caption_text(ui, &format!("{} {NOT_DESCRIBED}", port.detail(input))),
        }
    });
}

/// A link to the page of another node in a chain: the node, the two ports and the reason.
pub fn chain_row(ui: &mut Ui, step: &ChainStep) -> Response {
    let ports = format!("{} to {}", step.from_port, step.to_port);
    link_row(ui, &step.label, Some(&ports), &step.why)
}

/// A link to the page of another node: a full-width row with the node's label and `detail`, and
/// a sentence under it.
fn link_row(ui: &mut Ui, label: &str, detail: Option<&str>, text: &str) -> Response {
    let t = tokens(ui.ctx());
    let size = egui::vec2(ui.available_width(), metrics::MIN_TARGET);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let name = detail.map_or_else(|| label.to_string(), |d| format!("{label}: {d}"));
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &name));
    let radius = egui::CornerRadius::same(metrics::RADIUS_CONTROL);
    if r.hovered() {
        ui.painter().rect_filled(rect, radius, t.row_hover);
    }
    let mut x = rect.left() + ROW_PADDING;
    let parts = [
        (Some(label), TextRole::Label, t.accent),
        (detail, TextRole::Caption, t.text_secondary),
    ];
    for (part, role, color) in parts {
        let Some(part) = part else {
            continue;
        };
        let painter = ui.painter();
        let g = painter.layout_no_wrap(part.to_string(), role.font(), color);
        let at = egui::pos2(x, rect.center().y - g.size().y * 0.5);
        x += g.size().x + GAP;
        painter.galley(at, g, color);
    }
    focus_ring(ui, rect, &r);
    follow_focus(&r);
    register_visible(ui, HitEntry::from_response(&name, HitRole::Button, &r), &r);
    ui.horizontal(|ui| {
        ui.add_space(ROW_PADDING);
        caption_text(ui, text);
    });
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Register the part of a row that its scroll area shows, so that scripts and tests click only
/// what is on the screen. A row that is scrolled out of view is not registered.
pub fn register_visible(ui: &Ui, entry: HitEntry, r: &Response) {
    if r.interact_rect.is_positive() {
        HitRegistry::register(
            ui.ctx(),
            HitEntry {
                rect: r.interact_rect,
                ..entry
            },
        );
    }
}
