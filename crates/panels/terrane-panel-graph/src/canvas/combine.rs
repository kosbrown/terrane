//! A wire on an input that has one already: what the drop will do, as text at the pointer, the
//! drop, the bar "Combine | Replace" after it, and the submenu "Combine input" of the card menu.
//!
//! The rules are in [`terrane_app_core::wiring`] ([`wiring::move_plan`]). Each way here queues
//! `graph.combine`, so a script can do the same.

use egui::Ui;
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::state::{AppState, Combined};
use terrane_app_core::wiring::{self, Choice, CombinePlan, Outcome};
use terrane_core::graph::{Edge, GraphDoc, PortRef};
use terrane_core::registry::Registry;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::widgets::context_menu::{MenuUi, submenu};
use terrane_ui_kit::widgets::popup_menu::MenuItem;

pub(super) use terrane_app_core::wiring::CombineInput;

use super::GraphPanel;
use crate::ops::{self, Plan};

/// The submenu of the card menu.
const MENU: &str = "Combine input";

/// A drop that would happen now.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    from: PortRef,
    to: PortRef,
    moved: Option<Edge>,
    choice: Choice,
    revision: u64,
}

/// The state of this part of the graph.
#[derive(Default)]
pub(super) struct CombineUi {
    /// The bar was drawn in the last frame.
    pub(super) bar: bool,
    /// The bar takes the keyboard focus when it shows: the user came from the keyboard.
    pub(super) focus: bool,
    /// The plan for the port under the wire: a plan walks the graph, so it is kept while the wire
    /// stays there.
    plan: Option<(Asked, Result<CombinePlan, String>)>,
    /// The text at the pointer in the last frame.
    text: Vec<String>,
}

/// The last drop, while the user can still take the other choice: until the next edit.
pub(super) fn open_choice(app: &AppState) -> Option<&Combined> {
    let last = app.ui.combined.as_ref()?;
    (last.revision == app.doc.revision()).then_some(last)
}

/// Shift while dropping always replaces. The drop has the keys of its own event: Shift can go up
/// in the same frame.
fn choice(ui: &Ui) -> Choice {
    let shift = ui.input(|i| {
        let mut events = i.events.iter();
        let drop = events.find_map(|e| match e {
            egui::Event::PointerButton {
                pressed: false,
                modifiers,
                ..
            } => Some(modifiers.shift),
            _ => None,
        });
        drop.unwrap_or(i.modifiers.shift)
    });
    if shift { Choice::Replace } else { Choice::Auto }
}

/// The plan for a wire that the user picked from the suggestions. A mask goes to a layer that has
/// none, and that layer covers its area fully then.
pub(super) fn suggested_wire(
    g: &GraphDoc,
    reg: &Registry,
    from: &PortRef,
    to: &PortRef,
) -> Result<Plan, String> {
    let mut plan = ops::plan_connect(g, reg, from, to)?;
    if plan.converted.is_none()
        && let Some(slot) = wiring::open_mask_slot(g, to)
    {
        plan.ops = wiring::connect_layer_mask(g, reg, from, to.node, slot);
    }
    Ok(plan)
}

impl GraphPanel {
    /// What a drop of the wire from `from` on the input `to` would do now.
    pub(super) fn drop_plan(
        &mut self,
        ui: &Ui,
        app: &AppState,
        reg: &Registry,
        from: PortRef,
        to: PortRef,
        moved: Option<Edge>,
    ) -> &Result<CombinePlan, String> {
        let lesson = app.ui.lesson_waits_for(&to);
        let asked = Asked {
            choice: if lesson { Choice::Replace } else { choice(ui) },
            from,
            to,
            moved,
            revision: app.doc.revision(),
        };
        let known = self.combine.plan.take().filter(|(a, _)| *a == asked);
        let known = known.unwrap_or_else(|| {
            let g = &app.doc.project.graph;
            let (moved, choice) = (asked.moved.as_ref(), asked.choice);
            let plan = wiring::move_plan(g, reg, &asked.from, &asked.to, moved, choice);
            (asked, plan)
        });
        &self.combine.plan.insert(known).1
    }

    /// Keep the text that is at the pointer, for the probe.
    pub(super) fn drop_text(&mut self, text: Vec<String>) {
        self.combine.text = text;
    }

    /// Drop the wire from `from` on the input `to`.
    pub(super) fn drop_on_input(
        &mut self,
        ui: &Ui,
        app: &mut AppState,
        reg: &Registry,
        from: PortRef,
        to: PortRef,
        moved: Option<Edge>,
    ) {
        if moved.as_ref().is_some_and(|m| m.to == to) {
            return; // put back where it was
        }
        let plan = self.drop_plan(ui, app, reg, from.clone(), to.clone(), moved.clone());
        let (outcome, converted) = match plan {
            Ok(p) => (p.outcome, p.converted),
            Err(e) => {
                let e = e.clone();
                return self.refuse(app, &e);
            }
        };
        if let Some(c) = converted {
            self.message = Some(format!("Convert node {} inserted", c.0));
        }
        app.history.seal();
        // a free input takes the wire as before, with the Convert node half-way
        if outcome == Outcome::Free && moved.is_none() {
            match ops::plan_connect(&app.doc.project.graph, reg, &from, &to) {
                Ok(plan) => app.queue(Action::Apply(plan.into_tx())),
                Err(e) => self.refuse(app, &e),
            }
            return;
        }
        app.queue(Action::Combine {
            from,
            to,
            moved,
            choice: choice(ui),
        });
    }

    /// A click on the bar: the other choice, in place of the one that is there.
    pub(super) fn take_choice(&mut self, app: &mut AppState, replace: bool) {
        let Some(last) = open_choice(app).cloned() else {
            return;
        };
        app.queue(Action::Combine {
            from: last.from,
            to: last.to,
            moved: last.moved,
            choice: if replace {
                Choice::Replace
            } else {
                Choice::Combine
            },
        });
    }

    /// Another selection ends the choice.
    pub(super) fn end_choice(&mut self, app: &mut AppState) {
        let node = Self::sole_selected(app);
        if app
            .ui
            .combined
            .as_ref()
            .is_some_and(|c| Some(c.node) != node || c.revision != app.doc.revision())
        {
            app.ui.combined = None;
        }
    }

    /// The probe `/panels/graph/combine`: the choice under the card and the text at the pointer.
    pub(super) fn combine_probe(&self, app: &AppState) -> Value {
        let last = open_choice(app).filter(|_| self.combine.bar);
        json!({
            "bar": last.map(|c| if c.replaced { "replace" } else { "combine" }),
            "node": last.map(|c| c.node.0),
            "label": self.combine.text,
        })
    }
}

/// The submenu "Combine input": the inputs that have a wire, and for each the sources of the
/// graph that can come to it. A clicked one is put in `picked`.
pub(super) fn menu(m: &mut MenuUi<'_>, inputs: &[CombineInput], picked: &mut Option<Action>) {
    if inputs.is_empty() {
        return;
    }
    let register = |r: &egui::Response, name: &str| {
        HitRegistry::register(
            &r.ctx,
            HitEntry::from_response(name, HitRole::MenuItem, r).with_value("combine"),
        );
    };
    let r = m.submenu(MENU, |ui| {
        for i in inputs {
            let r = submenu(ui, i.label, |ui| {
                for (from, name) in &i.sources {
                    let r = ui.add(MenuItem::new(name));
                    register(&r, name);
                    if r.clicked() {
                        *picked = Some(Action::Combine {
                            from: from.clone(),
                            to: i.to.clone(),
                            moved: None,
                            choice: Choice::Combine,
                        });
                        ui.close();
                    }
                }
            });
            register(&r, i.label);
        }
    });
    register(&r, MENU);
}
