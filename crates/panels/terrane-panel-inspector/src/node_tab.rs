//! The Node tab: header (name, kind, status, backend), the "Last run" timing row (HL11),
//! the Presets menu (HL2), Resolution and Preview simulation pop-ups, error banner with a fix
//! button, parameter groups, mask inputs with "Paint...", action buttons from `NodeSpec.actions`,
//! outputs with thumbnails, an eye button and a context menu (View, Pin preview). Several
//! selected nodes of one type edit together; nodes of different types get a short list; with
//! nothing selected the tab shows the document's properties. Owner: A5.

use std::path::PathBuf;
use std::sync::Arc;

use egui::{Align, Layout, Ui, vec2};
use serde_json::{Value, json};
use terrane_app_core::action::{Action, Tool};
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::engine_bridge::NodeStatusInfo;
use terrane_app_core::file_browser::{FileBrowser, home_dir};
use terrane_app_core::guide::pages::guide_label;
use terrane_app_core::import::ImportHighlight;
use terrane_app_core::new_node_previews;
use terrane_app_core::panel::AppCtx;
use terrane_core::data::{Data, PortKind, ResourceId};
use terrane_core::graph::{NodeDoc, NodeId, PortRef};
use terrane_core::paint::PaintLayer;
use terrane_core::params::{ParamSpec, ParamValue};
use terrane_core::registry::Registry;
use terrane_core::spec::{NodeSpec, framework};
use terrane_ui_kit::fonts::{TextRole, Weight, inter};
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button, ButtonKind, IconButton, Link};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Category, Status};
use terrane_ui_kit::widgets::banner::Banner;
use terrane_ui_kit::widgets::context_menu::context_menu;
use terrane_ui_kit::widgets::disclosure::Disclosure;
use terrane_ui_kit::widgets::popup_menu::{MenuItem, PopupMenu};
use terrane_ui_kit::widgets::thumbnail::Thumbnail;

use crate::convert::{copy_value, time_text};
use crate::model::{
    BannerInfo, Fix, backend_tooltip, banner_for, common_type, effective_params, effective_value,
    folded_value, groups, is_changed, is_visible, lead_sentences, mask_inputs, mask_strength,
    mixed_params, paint_mask_plan, preview_sim_res, res_choices, res_label, rows, set_on_all,
    set_preview_sim_res, sim_choices, sim_label, state_tag, wires_into,
};
use crate::panel::{ACTION_TAG, InspectorPanel};
use crate::param_ui::{Change, Env, PaintInfo, PaletteChoice, param_row};
use crate::thumbs::{THUMB_PX, output_thumb_image, thumb_image};

/// The spec of the mask strength row of a maskable node (`fx.strength`).
pub static MASK_STRENGTH: ParamSpec =
    ParamSpec::float(framework::FX_STRENGTH, "Mask strength", 0.0, 1.0, 1.0);

/// Width of the label column of "Resolution" and "Preview sim." rows.
const ROW_LABEL_W: f32 = 110.0;

impl InspectorPanel {
    /// The Node tab; returns what it showed for the script probes.
    pub(crate) fn node_tab(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) -> Value {
        let sel: Vec<NodeId> = cx.app.selection.nodes().iter().copied().collect();
        let g = &cx.app.doc.project.graph;
        let sel: Vec<NodeId> = sel
            .into_iter()
            .filter(|n| g.nodes.contains_key(n))
            .collect();
        // the outline after an import goes away when another node is selected
        if let Some(h) = cx.ext.get_mut::<ImportHighlight>() {
            h.follow(&sel);
        }
        match sel.len() {
            0 => self.document_ui(ui, cx),
            1 => self.single_ui(ui, cx, sel[0]),
            _ => self.multi_ui(ui, cx, &sel),
        }
    }

    fn palettes(&mut self, cx: &AppCtx<'_>) -> Vec<PaletteChoice> {
        let builtin = self.builtin_palettes.get_or_insert_with(|| {
            terrane_color::library::Library::builtin()
                .map(|l| {
                    l.palettes()
                        .iter()
                        .map(|p| PaletteChoice {
                            id: p.id.clone(),
                            name: p.name.clone(),
                            gradient: p.gradient.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default()
        });
        let mut v: Vec<PaletteChoice> = cx
            .app
            .doc
            .palettes
            .palettes()
            .iter()
            .map(|p| PaletteChoice {
                id: p.id.clone(),
                name: p.name.clone(),
                gradient: p.gradient.clone(),
            })
            .collect();
        v.extend(
            builtin
                .iter()
                .filter(|b| !v.iter().any(|p| p.id == b.id))
                .cloned()
                .collect::<Vec<_>>(),
        );
        v
    }

    /// Paint layer summaries for the document's current revision.
    fn paint_lookup(&mut self, cx: &AppCtx<'_>, params: &[(ResourceId, ())]) {
        let rev = cx.app.doc.revision();
        for (rid, _) in params {
            let fresh = self.paint_cache.get(rid).is_some_and(|(r, _)| *r == rev);
            if fresh {
                continue;
            }
            let info = cx.app.doc.project.resources.get(*rid).map(|res| {
                match PaintLayer::from_resource(&res) {
                    Ok(l) => PaintInfo {
                        strokes: l
                            .strokes()
                            .iter()
                            .map(|s| (s.points.clone(), s.radius))
                            .collect(),
                        damaged: false,
                    },
                    Err(_) => PaintInfo {
                        strokes: Vec::new(),
                        damaged: true,
                    },
                }
            });
            self.paint_cache.insert(*rid, (rev, info));
        }
    }

    /// Turn a row change of a single node into an action.
    pub(crate) fn apply_change(
        &mut self,
        cx: &mut AppCtx<'_>,
        ids: &[NodeId],
        label: &str,
        c: Change,
    ) {
        let key = format!("inspector/{}/{}", ids.first().map_or(0, |n| n.0), c.param);
        if c.drag {
            self.gesture = true;
        }
        if ids.len() == 1 && c.extra.is_empty() {
            cx.app.queue(Action::SetParam {
                node: ids[0],
                param: c.param,
                value: c.value,
                drag: c.drag.then_some(key),
            });
            return;
        }
        let mut tx = set_on_all(ids, &format!("Set {label}"), &c.param, c.value);
        for e in c.extra {
            tx.push(e);
        }
        if c.drag {
            tx = tx.coalescing(key);
        }
        cx.app.queue(Action::Apply(tx));
    }

    /// The rows of `spec` for the nodes `ids` (`raw` = the primary node's params).
    fn param_groups(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        spec: &'static NodeSpec,
        ids: &[NodeId],
        nodes: &[NodeDoc],
        mixed: &std::collections::BTreeSet<&'static str>,
    ) -> Vec<Value> {
        let mut shown = Vec::new();
        let Some(primary) = nodes.first() else {
            return shown;
        };
        let raw = &primary.params;
        let eff = effective_params(spec.params, raw);
        let palettes = self.palettes(cx);
        let rids: Vec<(ResourceId, ())> = spec
            .params
            .iter()
            .filter_map(|p| match eff.get(p.id) {
                Some(ParamValue::Paint(Some(r))) => Some((*r, ())),
                _ => None,
            })
            .collect();
        self.paint_lookup(cx, &rids);
        let paint_cache = self.paint_cache.clone();
        let paint = move |r: ResourceId| paint_cache.get(&r).and_then(|(_, i)| i.clone());
        let graph = cx.app.doc.project.graph.clone();
        let world = cx.app.doc.project.world.rect;
        let clipboard = self.clipboard.clone();
        let now = ui.input(|i| (i.time * 1000.0) as u64);
        let histogram = self.histogram_strip(ui.ctx(), cx, spec, ids, &eff);
        let mut changes: Vec<(String, Change)> = Vec::new();
        let mut env = Env {
            node: ids[0],
            world,
            graph: &graph,
            palettes: &palettes,
            paint: &paint,
            clipboard: clipboard.as_deref(),
            memory: &mut self.memory,
            requests: Vec::new(),
            now,
            histogram,
        };
        for grp in groups(spec.params) {
            let visible: Vec<&ParamSpec> = grp
                .params
                .iter()
                .copied()
                .filter(|p| is_visible(p, &eff))
                .collect();
            if visible.is_empty() {
                continue;
            }
            let mut body = |ui: &mut Ui, env: &mut Env| {
                for p in &visible {
                    let v = effective_value(p, raw);
                    if let Some(c) =
                        param_row(ui, p, &v, is_changed(p, raw), mixed.contains(p.id), env)
                    {
                        changes.push((p.label.to_string(), c));
                    }
                    ui.add_space(6.0);
                }
            };
            if grp.name.is_empty() {
                body(ui, &mut env);
            } else {
                // an open header counts its rows; a folded one shows the value (spec section 7)
                let d = Disclosure::new(grp.name)
                    .id_salt(("inspector-group", spec.type_id, grp.name))
                    .default_open(true);
                let trailing = if d.is_open(ui) {
                    visible.len().to_string()
                } else {
                    folded_value(spec, &visible, &eff, |port| {
                        !wires_into(&graph, ids[0], port).is_empty()
                    })
                };
                let open = d.is_open(ui);
                shown.push(json!({"name": grp.name, "open": open, "trailing": trailing}));
                d.trailing(trailing).show(ui, |ui| body(ui, &mut env));
            }
        }
        let reqs = std::mem::take(&mut env.requests);
        drop(env);
        self.handle_requests(ui, cx, Some(ids[0]), reqs);
        for (label, c) in changes {
            self.apply_change(cx, ids, &label, c);
        }
        shown
    }

    fn single_ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>, id: NodeId) -> Value {
        let Some(nd) = cx.app.doc.project.graph.nodes.get(&id).cloned() else {
            return json!({"mode": "missing"});
        };
        let reg: Arc<Registry> = cx.app.registry().clone();
        let spec = reg.spec(&nd.type_id);
        let status = cx.app.bridge.node_status(id).cloned();
        let issues: Vec<String> = cx
            .app
            .bridge
            .issues()
            .into_iter()
            .filter(|i| i.node == Some(id))
            .map(|i| i.text)
            .collect();
        let mut probe = json!({"mode": "node", "node": id.0, "type": nd.type_id});

        if header_ui(ui, cx, &nd, spec, status.as_ref(), &mut probe) {
            cx.app
                .queue(Action::NodeReference(Some(nd.type_id.clone())));
        }
        let Some(spec) = spec else {
            if let Some(b) = banner_for(None, &nd, status.as_ref(), &issues, |n| n.0.to_string()) {
                let _ = Banner::new(b.status, &b.text).show(ui);
                probe["banner"] = json!(b.text);
            }
            return probe;
        };
        ui.horizontal(|ui| {
            self.presets_ui(ui, cx, spec, id, &nd, &mut probe);
            card_preview_ui(ui, cx, spec, id, &mut probe);
        });
        ui.add_space(6.0);
        resolution_ui(ui, cx, spec, id, &nd, &mut probe);
        if let Some(b) = banner_ui(ui, cx, spec, id, &nd, status.as_ref(), &issues) {
            probe["banner"] = json!(b.text);
            probe["fix"] = json!(b.fix.as_ref().map(|f| f.0.clone()));
            ui.add_space(6.0);
        }

        if spec.type_id == crate::import_settings::IMPORT_TYPE {
            self.import_sections_ui(ui, cx, spec, id, &nd, &mut probe);
        }
        if let Some(record) = terrane_app_core::generate::generated_for(&cx.app.doc.project, id) {
            self.generated_section_ui(ui, cx, &record, &mut probe);
        } else if shows_map_style(&cx.app.doc.project, id, &nd) {
            crate::map_style_section::map_style_ui(ui, cx, &mut probe);
        }
        let none = std::collections::BTreeSet::new();
        probe["groups"] =
            json!(self.param_groups(ui, cx, spec, &[id], std::slice::from_ref(&nd), &none));
        probe["rows"] = rows_probe(spec, &nd);
        probe["histogram"] = self.histogram_probe();
        probe["values"] = values_probe(spec, &nd);

        self.adjust_group_ui(ui, cx, spec, id, &nd, &mut probe);
        self.mask_inputs_ui(ui, cx, spec, id, &nd, &mut probe);
        self.actions_ui(ui, cx, spec, id, &mut probe);
        self.outputs_ui(ui, cx, spec, id, &mut probe);
        probe
    }

    /// The mask input rows (the source of a connected mask, or "Paint…") and the mask strength
    /// of a maskable node.
    fn mask_inputs_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        spec: &NodeSpec,
        id: NodeId,
        nd: &NodeDoc,
        probe: &mut Value,
    ) {
        let masks = mask_inputs(spec);
        if masks.is_empty() {
            return;
        }
        let reg: Arc<Registry> = cx.app.registry().clone();
        let t = tokens(ui.ctx());
        controls::section_header(ui, "Mask");
        let mut mprobe = Vec::new();
        for (port, label) in &masks {
            let wires = wires_into(&cx.app.doc.project.graph, id, port);
            labelled(ui, label, |ui| match wires.first() {
                Some(e) => {
                    let src = label_of_node(cx, &reg, e.from.node);
                    controls::label(ui, TextRole::Body.rich(&src).color(t.text));
                }
                None => paint_mask_button(ui, cx, &reg, id, port, label),
            });
            mprobe.push(json!({"port": port, "connected": !wires.is_empty()}));
        }
        if spec.maskable {
            self.mask_strength_row(ui, cx, id, nd);
        }
        probe["mask_inputs"] = json!(mprobe);
        ui.add_space(6.0);
    }

    /// The "Mask strength" row of a maskable node.
    fn mask_strength_row(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>, id: NodeId, nd: &NodeDoc) {
        let v = ParamValue::Float(mask_strength(&nd.params));
        let changed = v != MASK_STRENGTH.default_value();
        let palettes: Vec<PaletteChoice> = Vec::new();
        let none_paint = |_: ResourceId| None;
        let graph = cx.app.doc.project.graph.clone();
        let mut env = Env {
            node: id,
            world: cx.app.doc.project.world.rect,
            graph: &graph,
            palettes: &palettes,
            paint: &none_paint,
            clipboard: self.clipboard.as_deref(),
            memory: &mut self.memory,
            requests: Vec::new(),
            now: 0,
            histogram: None,
        };
        let c = param_row(ui, &MASK_STRENGTH, &v, changed, false, &mut env);
        let reqs = std::mem::take(&mut env.requests);
        drop(env);
        self.handle_requests(ui, cx, Some(id), reqs);
        if let Some(c) = c {
            self.apply_change(cx, &[id], "Mask strength", c);
        }
    }

    /// The action buttons of `NodeSpec.actions` and the last file an action wrote. An action
    /// that writes files first asks for a folder.
    fn actions_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        spec: &NodeSpec,
        id: NodeId,
        probe: &mut Value,
    ) {
        if spec.actions.is_empty() {
            return;
        }
        controls::section_header(ui, "Actions");
        ui.horizontal_wrapped(|ui| {
            for a in spec.actions {
                let mut r = ui.add(Button::new(a.label).dense(true));
                if !a.help.is_empty() {
                    r = r.on_hover_text(a.help);
                }
                if r.clicked() {
                    if a.needs.out_dir {
                        let start = self
                            .last_folder
                            .clone()
                            .filter(|p| p.is_dir())
                            .or_else(|| self.doc_dir(cx))
                            .or_else(home_dir)
                            .unwrap_or_else(|| PathBuf::from("/"));
                        cx.open_file_browser(
                            ACTION_TAG,
                            FileBrowser::choose_folder(start)
                                .with_title(format!("{}: choose a folder", a.label)),
                        );
                        self.pending_action = Some((id, a.id.to_string()));
                    } else {
                        cx.app.queue(Action::RunNodeAction {
                            node: id,
                            action: a.id.to_string(),
                            out_dir: None,
                        });
                    }
                }
            }
        });
        probe["actions"] = json!(spec.actions.iter().map(|a| a.id).collect::<Vec<_>>());
        if let Some(p) = &cx.app.last_written {
            let t = tokens(ui.ctx());
            controls::label(
                ui,
                TextRole::Caption
                    .rich(&format!("Last file: {}", p.display()))
                    .color(t.text_secondary),
            );
            probe["last_written"] = json!(p.display().to_string());
        }
        ui.add_space(6.0);
    }

    fn outputs_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        spec: &NodeSpec,
        id: NodeId,
        probe: &mut Value,
    ) {
        let action_img = cx
            .app
            .action_image
            .as_ref()
            .filter(|(n, _)| *n == id)
            .map(|(_, f)| f.clone());
        if spec.outputs.is_empty() && action_img.is_none() {
            return;
        }
        controls::section_header(ui, "Outputs");
        let latest = cx.app.bridge.latest().cloned();
        let viewed = cx.app.viewed.clone();
        let pinned = cx.app.pinned.clone();
        let mut outs = Vec::new();
        let mut view: Option<PortRef> = None;
        let mut pin: Option<PortRef> = None;
        // one width for every cell of the node: wide enough for its longest caption word
        let cell_w = spec
            .outputs
            .iter()
            .map(|o| Thumbnail::widest_word(ui, o.label).ceil() + OUTPUT_CELL_PAD)
            .fold(OUTPUT_CELL_W, f32::max);
        ui.horizontal_wrapped(|ui| {
            for o in spec.outputs {
                let port = PortRef::new(id, o.id);
                let key = format!("{}/{}", id.0, o.id);
                let tex =
                    latest
                        .as_ref()
                        .filter(|l| l.target == port)
                        .and_then(|l| match &l.data {
                            Data::Field(f) => {
                                let f = f.clone();
                                let colors = self.output_colors;
                                let port_id = o.id;
                                self.thumbs.get(ui.ctx(), &key, l.generation, move || {
                                    Some(output_thumb_image(port_id, &f, colors, THUMB_PX))
                                })
                            }
                            _ => None,
                        });
                let is_viewed = viewed.as_ref() == Some(&port);
                // a child `vertical` does not wrap by itself: start a new row by hand when the
                // cell no longer fits (Layer Stack and Plant Cover have 9 and 14 outputs)
                wrap_cell(ui, cell_w);
                ui.vertical(|ui| {
                    ui.set_width(cell_w);
                    let r = ui.add(
                        Thumbnail::new(tex, o.label)
                            .size(vec2(56.0, 56.0))
                            .selected(is_viewed),
                    );
                    let eye = ui.add(
                        IconButton::new(Icon::Eye, format!("View {}", o.label)).selected(is_viewed),
                    );
                    let is_pinned = pinned.as_ref() == Some(&port);
                    match output_context_menu(ui, &r, is_pinned) {
                        Some(OutputMenu::View) => view = Some(port.clone()),
                        Some(OutputMenu::Pin) => pin = Some(port.clone()),
                        None => {}
                    }
                    if r.clicked() || eye.clicked() {
                        view = Some(port.clone());
                    }
                });
                outs.push(json!({"id": o.id, "thumbnail": tex.is_some(), "viewed": is_viewed}));
            }
            if let Some(f) = &action_img {
                let d = f.data();
                let version = d.len() as u64
                    ^ u64::from(d.first().map_or(0, |x| x.to_bits()))
                    ^ (u64::from(d.get(d.len() / 2).map_or(0, |x| x.to_bits())) << 32);
                let key = format!("{}/action-image", id.0);
                let f2 = f.clone();
                let tex = self.thumbs.get(ui.ctx(), &key, version, move || {
                    Some(thumb_image(&f2, THUMB_PX))
                });
                wrap_cell(ui, cell_w);
                ui.vertical(|ui| {
                    ui.set_width(cell_w);
                    ui.add(Thumbnail::new(tex, "Action image").size(vec2(56.0, 56.0)));
                });
                outs.push(
                    json!({"id": "action_image", "thumbnail": tex.is_some(), "viewed": false}),
                );
            }
        });
        if let Some(p) = view {
            cx.app.viewed = Some(p);
            cx.app.schedule_preview(false);
        }
        if let Some(p) = pin {
            // the check item toggles: pinning the pinned output unpins it
            cx.app.pinned = (cx.app.pinned.as_ref() != Some(&p)).then_some(p);
            cx.app.schedule_preview(false);
        }
        let live: std::collections::BTreeSet<String> = cx
            .app
            .doc
            .project
            .graph
            .nodes
            .keys()
            .map(|n| format!("{}/", n.0))
            .collect();
        self.thumbs
            .retain(|k| live.iter().any(|p| k.starts_with(p.as_str())));
        probe["outputs"] = json!(outs);
    }

    fn multi_ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>, ids: &[NodeId]) -> Value {
        let t = tokens(ui.ctx());
        let reg = cx.app.registry().clone();
        let common = common_type(&cx.app.doc.project.graph, ids).map(str::to_string);
        let mut probe =
            json!({"mode": "multi", "nodes": ids.iter().map(|n| n.0).collect::<Vec<_>>()});
        controls::label(
            ui,
            TextRole::Title
                .rich(&format!("{} nodes selected", ids.len()))
                .color(t.text),
        )
        .hit(ui, "Node name", HitRole::Label);
        ui.horizontal_wrapped(|ui| {
            if ui.add(Button::new("Bypass").dense(true)).clicked() {
                cx.app.queue(Action::ToggleBypass);
            }
            if ui
                .add(Button::new("Reset parameters").dense(true))
                .clicked()
            {
                cx.app.queue(Action::ResetParams);
            }
        });
        ui.add_space(6.0);
        match common.as_deref().and_then(|c| reg.spec(c)) {
            Some(spec) => {
                controls::label(
                    ui,
                    TextRole::Caption
                        .rich(&format!(
                            "{} · changes apply to all {}",
                            spec.label,
                            ids.len()
                        ))
                        .color(t.text_secondary),
                );
                ui.add_space(6.0);
                let nodes: Vec<NodeDoc> = ids
                    .iter()
                    .filter_map(|n| cx.app.doc.project.graph.nodes.get(n).cloned())
                    .collect();
                let refs: Vec<&NodeDoc> = nodes.iter().collect();
                let mixed = mixed_params(spec, &refs);
                // the primary node first, so its values are shown
                let primary = cx
                    .app
                    .selection
                    .primary()
                    .filter(|p| ids.contains(p))
                    .unwrap_or(ids[0]);
                let mut ordered: Vec<NodeId> = vec![primary];
                ordered.extend(ids.iter().copied().filter(|n| *n != primary));
                let ordered_nodes: Vec<NodeDoc> = ordered
                    .iter()
                    .filter_map(|n| cx.app.doc.project.graph.nodes.get(n).cloned())
                    .collect();
                self.param_groups(ui, cx, spec, &ordered, &ordered_nodes, &mixed);
                probe["type"] = json!(spec.type_id);
                probe["mixed"] = json!(mixed.iter().collect::<Vec<_>>());
                if let Some(first) = ordered_nodes.first() {
                    probe["rows"] = rows_probe(spec, first);
                    probe["values"] = values_probe(spec, first);
                }
            }
            None => {
                controls::label(
                    ui,
                    TextRole::Caption
                        .rich("The nodes are of different types; select nodes of one type to edit them together.")
                        .color(t.text_secondary),
                );
                ui.add_space(4.0);
                for n in ids {
                    let name = label_of_node(cx, &reg, *n);
                    let r = ui.add(Button::new(&name).kind(ButtonKind::Plain).dense(true));
                    if r.clicked() {
                        cx.app.queue(Action::Select(vec![*n]));
                    }
                }
            }
        }
        probe
    }

    fn document_ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) -> Value {
        crate::doc_props::document_ui(self, ui, cx)
    }
}

/// True when the Node tab of `nd` shows the Map style section on its own: a colour Output or a
/// node of the applied style (Import nodes and generated chains show it under Refine).
fn shows_map_style(
    project: &terrane_core::project::format::Project,
    id: NodeId,
    nd: &NodeDoc,
) -> bool {
    let colour_output = nd.type_id == terrane_app_core::import::OUTPUT_TYPE
        && terrane_app_core::import::writes(nd, "color");
    colour_output || terrane_app_core::map_style::style_for(project, id).is_some()
}

/// A row with a label on the left and a control on the right (mockup "Resolution").
pub(crate) fn labelled(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(
                ROW_LABEL_W,
                terrane_ui_kit::tokens::metrics::CONTROL_HEIGHT_DENSE,
            ),
            Layout::left_to_right(Align::Center),
            |ui| {
                controls::label(ui, TextRole::Label.rich(label).color(t.text_secondary));
            },
        );
        ui.with_layout(Layout::right_to_left(Align::Center), add);
    });
}

/// The header of the Node tab (workspace layout, spec section 7): the name (16 pt, 600) and the
/// status tag; the type (when the node is renamed), category and compute tags and "Last run"
/// with its time; the timing caption; the first two sentences of the help text and the link
/// "Open in Node Guide". Returns true when the link was clicked.
fn header_ui(
    ui: &mut Ui,
    cx: &AppCtx<'_>,
    nd: &NodeDoc,
    spec: Option<&NodeSpec>,
    status: Option<&NodeStatusInfo>,
    probe: &mut Value,
) -> bool {
    let t = tokens(ui.ctx());
    let title = nd
        .label
        .clone()
        .unwrap_or_else(|| spec.map_or(nd.type_id.clone(), |s| s.label.to_string()));
    let (word, st) = status
        .map(|s| state_tag(&s.state))
        .unwrap_or_else(|| ("Idle".to_string(), None));
    let mut guide = false;
    ui.horizontal(|ui| {
        let name = egui::RichText::new(&title)
            .font(inter(HEADER_TITLE_PT, Weight::SemiBold))
            .color(t.text);
        controls::label(ui, name).hit(ui, "Node name", HitRole::Label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            controls::tag(ui, &word, st);
        });
    });
    let timing = status.and_then(TimingRow::of);
    let mut last_run_own_line = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        match spec {
            Some(s) => {
                if nd.label.is_some() {
                    controls::tag(ui, s.label, None);
                }
                controls::tag(ui, &category_label(s.category), None);
            }
            None => {
                controls::label(
                    ui,
                    TextRole::Caption
                        .rich("Unknown node type")
                        .color(t.text_secondary),
                );
            }
        }
        if let Some(s) = status {
            let has_kernel = cx
                .gpu
                .compute
                .as_ref()
                .is_some_and(|c| c.kernels.lookup(&nd.type_id).is_some());
            let tip = backend_tooltip(s, has_kernel);
            let r = controls::tag(ui, s.backend.label(), None).on_hover_text(&tip);
            HitRegistry::register(
                ui.ctx(),
                HitEntry::from_response("Backend", HitRole::Label, &r)
                    .with_value(s.backend.label()),
            );
            probe["backend"] = json!(s.backend.label());
            probe["backend_tooltip"] = json!(tip);
        }
        if let Some(row) = &timing {
            // a narrow panel (280 pt) has no room beside the tags: "Last run" then takes a line
            // of its own, so the texts never overlap
            if ui.available_width() >= last_run_width(ui, row) {
                last_run_ui(ui, row);
            } else {
                last_run_own_line = true;
            }
        }
    });
    if let (true, Some(row)) = (last_run_own_line, &timing) {
        ui.horizontal(|ui| last_run_ui(ui, row));
    }
    // the caption line stays when the node has not run yet, so the rows below do not move when
    // the first time arrives
    match (&timing, status) {
        (Some(row), Some(s)) => timing_detail(ui, row, s, probe),
        _ => {
            ui.allocate_space(vec2(ui.available_width(), TIMING_DETAIL_H));
        }
    }
    if let Some(s) = spec {
        ui.add_space(4.0);
        if !s.help.is_empty() {
            let lead = lead_sentences(s.help, 2);
            let r = ui
                .add(egui::Label::new(TextRole::Caption.rich(lead).color(t.text_secondary)).wrap());
            if lead.len() < s.help.trim_end().len() {
                let _ = r.on_hover_text(s.help);
            }
            probe["help"] = json!(lead);
        }
        guide = ui
            .add(Link::new(GUIDE_LINK).icon(Icon::Help))
            .on_hover_text(guide_label(s.label))
            .clicked();
    }
    ui.add_space(6.0);
    guide
}

/// Size of the node name in the header, points (spec section 7: 16 pt, weight 600).
const HEADER_TITLE_PT: f32 = 16.0;
/// The link of the header to the Node guide page of the node (approved word).
pub const GUIDE_LINK: &str = "Open in Node Guide";

/// What the timing row says (HL11): the time ("42 ms") and a detail line that names the preview
/// resolution and the session counts ("1024 px preview · 3 runs · 1 error"); `None` before the
/// node ran or failed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TimingRow {
    pub time: String,
    pub detail: String,
}

impl TimingRow {
    pub(crate) fn of(s: &NodeStatusInfo) -> Option<Self> {
        if s.time_ms.is_none() && s.errors == 0 {
            return None;
        }
        let time = s
            .time_ms
            .map_or_else(|| "Not computed".to_string(), time_text);
        let counts = [count_words(s.runs, "run"), count_words(s.errors, "error")];
        let detail = match s.time_res {
            Some(res) => format!("{res} px preview · {}", counts.join(" · ")),
            None => counts.join(" · "),
        };
        Some(Self { time, detail })
    }
}

/// Tooltip of the timing row: what the numbers measure.
const TIMING_TOOLTIP: &str = "Compute time of this node in the last preview pass that \
     computed it, at the resolution shown. A result from the cache keeps that time. Runs and \
     errors count the preview passes of this session; builds are not included.";

/// "Last run" and its time at the right of the row (the hover text explains the time).
fn last_run_ui(ui: &mut Ui, row: &TimingRow) {
    let t = tokens(ui.ctx());
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let r = controls::label(ui, TextRole::Value.rich(&row.time).color(t.text))
            .on_hover_text(TIMING_TOOLTIP);
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response("Last run", HitRole::Label, &r).with_value(&row.time),
        );
        controls::label(
            ui,
            TextRole::Caption.rich("Last run").color(t.text_secondary),
        );
    });
}

/// The width "Last run" and its time need beside the tags, with a gap of 8 pt.
fn last_run_width(ui: &Ui, row: &TimingRow) -> f32 {
    let width = |text: egui::RichText| {
        egui::WidgetText::from(text)
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Body,
            )
            .size()
            .x
    };
    width(TextRole::Value.rich(&row.time))
        + width(TextRole::Caption.rich("Last run"))
        + ui.spacing().item_spacing.x
        + 8.0
}

/// The caption under the "Last run" time (HL11): the resolution of the last computing preview
/// pass and the run and error counts of this session. Only reads the bridge's numbers.
fn timing_detail(ui: &mut Ui, row: &TimingRow, s: &NodeStatusInfo, probe: &mut Value) {
    let t = tokens(ui.ctx());
    let tone = if s.errors > 0 {
        t.status_text(Status::Error)
    } else {
        t.text_secondary
    };
    let line = vec2(ui.available_width(), TIMING_DETAIL_H);
    ui.allocate_ui_with_layout(line, Layout::left_to_right(Align::Center), |ui| {
        controls::label(ui, TextRole::Caption.rich(&row.detail).color(tone))
            .on_hover_text(TIMING_TOOLTIP);
    });
    probe["timing"] = json!({
        "time": row.time,
        "detail": row.detail,
        "time_ms": s.time_ms,
        "res": s.time_res,
        "runs": s.runs,
        "errors": s.errors,
    });
}

/// Height of the timing detail caption, points (one caption line, the kit's 11 px type plus
/// leading).
const TIMING_DETAIL_H: f32 = 16.0;

/// "1 run", "0 errors".
fn count_words(count: u32, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// The Resolution pop-up and, for a simulation, the Preview simulation pop-up.
fn resolution_ui(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    spec: &NodeSpec,
    id: NodeId,
    nd: &NodeDoc,
    probe: &mut Value,
) {
    let choices = res_choices(nd.override_res);
    let labels: Vec<String> = choices.iter().map(|c| res_label(*c)).collect();
    let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    let cur = choices
        .iter()
        .position(|c| *c == nd.override_res)
        .unwrap_or(0);
    let mut idx = cur;
    labelled(ui, "Resolution", |ui| {
        ui.add(PopupMenu::new("Resolution", &mut idx, &refs).width(120.0));
    });
    if idx != cur {
        cx.app.queue(Action::SetResolution {
            node: id,
            res: choices[idx],
        });
    }
    probe["resolution"] = json!(labels[cur]);
    if let Some(sims) = sim_choices(&spec.locality) {
        let cur_sim = preview_sim_res(&nd.params);
        let labels: Vec<String> = sims.iter().map(|c| sim_label(*c)).collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let cur = sims.iter().position(|c| *c == cur_sim).unwrap_or(0);
        let mut idx = cur;
        labelled(ui, "Preview sim.", |ui| {
            ui.add(PopupMenu::new("Preview simulation", &mut idx, &refs).width(120.0));
        });
        if idx != cur {
            cx.app
                .queue(Action::Apply(Transaction::single(set_preview_sim_res(
                    id, sims[idx],
                ))));
        }
        probe["sim"] = json!(labels[cur]);
    }
    ui.add_space(6.0);
}

/// The error or warning banner of the node, with its fix button; returns the banner shown.
fn banner_ui(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    spec: &NodeSpec,
    id: NodeId,
    nd: &NodeDoc,
    status: Option<&NodeStatusInfo>,
    issues: &[String],
) -> Option<BannerInfo> {
    let reg: Arc<Registry> = cx.app.registry().clone();
    let label_of = |n: NodeId| label_of_node(cx, &reg, n);
    let b = banner_for(Some(spec), nd, status, issues, label_of)?;
    let mut banner = Banner::new(b.status, &b.text);
    if let Some((l, _)) = &b.fix {
        banner = banner.action(l, ButtonKind::Secondary);
    }
    let r = banner.show(ui);
    if r.action
        && let Some((_, fix)) = &b.fix
    {
        match fix {
            Fix::ResetParams => {
                cx.app.queue(Action::Select(vec![id]));
                cx.app.queue(Action::ResetParams);
            }
            Fix::Select(n) => cx.app.queue(Action::Select(vec![*n])),
            Fix::Retry => cx.app.schedule_preview(false),
        }
    }
    Some(b)
}

/// The "Paint…" button of an unconnected mask input: adds a paint node wired into the port,
/// selects it and switches to the paint tool.
fn paint_mask_button(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    reg: &Registry,
    id: NodeId,
    port: &str,
    label: &str,
) {
    let b = ui
        .add(Button::new("Paint…").icon(Icon::Paintbrush).dense(true))
        .on_hover_text("Paint this mask in the viewport");
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(format!("Paint {label}"), HitRole::Button, &b),
    );
    if b.clicked() {
        match paint_mask_plan(&cx.app.doc.project.graph, reg, id, port) {
            Ok((tx, new)) => {
                cx.app.queue(Action::Apply(tx));
                cx.app.queue(Action::Select(vec![new]));
                cx.app.queue(Action::Tool(Tool::Paint));
            }
            Err(e) => cx.app.toast(Status::Warning, e),
        }
    }
}

fn label_of_node(cx: &AppCtx<'_>, reg: &Registry, n: NodeId) -> String {
    cx.app
        .doc
        .project
        .graph
        .nodes
        .get(&n)
        .map(|d| {
            d.label.clone().unwrap_or_else(|| {
                reg.spec(&d.type_id)
                    .map_or(d.type_id.clone(), |s| s.label.to_string())
            })
        })
        .unwrap_or_else(|| format!("Node {}", n.0))
}

fn rows_probe(spec: &NodeSpec, nd: &NodeDoc) -> Value {
    json!(
        rows(spec, &nd.params)
            .iter()
            .map(|r| json!({
                "id": r.id,
                "label": r.label,
                "group": r.group,
                "kind": r.kind,
                "widget": r.widget.map(|w| w.name()),
                "visible": r.visible,
            }))
            .collect::<Vec<_>>()
    )
}

fn values_probe(spec: &NodeSpec, nd: &NodeDoc) -> Value {
    let mut m = serde_json::Map::new();
    for p in spec.params {
        let v = effective_value(p, &nd.params);
        m.insert(
            p.id.to_string(),
            serde_json::from_str(&copy_value(&v)).unwrap_or(Value::Null),
        );
    }
    Value::Object(m)
}

/// Width of one output cell (thumbnail and eye button) in the outputs row, at least.
const OUTPUT_CELL_W: f32 = 60.0;

/// Space right of the widest caption word in a cell (the 56 px image has 4 px in a 60 px cell).
const OUTPUT_CELL_PAD: f32 = 4.0;

/// In a `horizontal_wrapped` row: end the row when one more output cell of `cell_w` does not fit.
fn wrap_cell(ui: &mut Ui, cell_w: f32) {
    // `available_width` is the whole row in a wrapping layout; the space left in this row is
    // the rect before the wrap, less the gap egui puts before the next item
    let left = ui.available_rect_before_wrap().width() - ui.spacing().item_spacing.x;
    if left < cell_w && ui.cursor().min.x > ui.min_rect().min.x + 0.5 {
        ui.end_row();
    }
}

/// The category's label from names.md when it is one of the kit's categories, else the
/// category id with a capital first letter.
/// The label of the card preview toggle (the word of the card menu item).
pub const CARD_PREVIEW: &str = "Card preview";

/// The preview mode a card preview starts in when the header's toggle turns it on: the mode of
/// a new node (`hillshade` for a height output, `grey` for others); `grey` for a Convert node;
/// `None` when the main output is paths or points (no picture, no toggle).
pub fn card_preview_start(spec: &NodeSpec) -> Option<&'static str> {
    if let Some(m) = new_node_previews::start_mode(spec) {
        return Some(m);
    }
    let port = spec
        .primary
        .map(|(_, o)| o)
        .or_else(|| spec.outputs.first().map(|o| o.id))?;
    match spec.output(port)?.kind {
        PortKind::Path | PortKind::Points => None,
        _ => Some("grey"),
    }
}

/// The card previews of the document with node `id` turned on (`mode`) or off (`None`): the
/// edit of the document setting `graph.card_previews`.
pub fn card_preview_edit(settings: Option<&Value>, id: NodeId, mode: Option<&str>) -> Edit {
    let mut map = match settings {
        Some(Value::Object(m)) => m.clone(),
        _ => serde_json::Map::new(),
    };
    let key = id.0.to_string();
    match mode {
        Some(m) => {
            map.insert(key, json!(m));
        }
        None => {
            map.remove(&key);
        }
    }
    Edit::SetSetting {
        key: new_node_previews::SETTING.to_string(),
        value: (!map.is_empty()).then_some(Value::Object(map)),
    }
}

/// The "Card preview" toggle beside Presets: the picture of the node's output on its graph card
/// (the card menu item of the same name). One undo step "Card preview".
fn card_preview_ui(
    ui: &mut Ui,
    cx: &mut AppCtx<'_>,
    spec: &NodeSpec,
    id: NodeId,
    probe: &mut Value,
) {
    let Some(start) = card_preview_start(spec) else {
        return;
    };
    let settings = cx.app.doc.project.settings.get(new_node_previews::SETTING);
    let on = matches!(settings, Some(Value::Object(m)) if m.contains_key(&id.0.to_string()));
    let r = ui.add(
        Button::new(CARD_PREVIEW)
            .icon(Icon::Image)
            .dense(true)
            .selected(on),
    );
    if r.clicked() {
        let edit = card_preview_edit(settings, id, (!on).then_some(start));
        cx.app.history.seal();
        cx.app
            .queue(Action::Apply(Transaction::new(CARD_PREVIEW).with(edit)));
    }
    probe["card_preview"] = json!(on);
}

pub fn category_label(cat: &str) -> String {
    let norm = |x: &str| x.to_ascii_lowercase().replace([' ', '_', '-'], "");
    if let Some(c) = Category::ALL
        .iter()
        .find(|c| norm(c.label()) == norm(cat) || norm(&format!("{c:?}")) == norm(cat))
    {
        return c.label().to_string();
    }
    crate::model::sentence(cat)
        .trim_end_matches('.')
        .to_string()
}

/// Item of an output thumbnail's context menu that shows this output in the viewport.
const VIEW_OUTPUT_ITEM: &str = "View";
/// Check item that pins the preview to this output (the Graph menu's Pin preview, Ctrl+P, pins
/// the selected node's first output).
const PIN_OUTPUT_ITEM: &str = "Pin preview";

/// What an output thumbnail's context menu asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputMenu {
    View,
    Pin,
}

/// The context menu of an output thumbnail (HIG checklist row 4): View (the same as a click or
/// the eye button) and Pin preview, checked while this output is pinned. Opens on a right
/// click, the Menu key or Shift+F10 on the focused thumbnail.
fn output_context_menu(ui: &Ui, thumb: &egui::Response, is_pinned: bool) -> Option<OutputMenu> {
    let clicked = context_menu(ui, thumb, |m| {
        m.item(VIEW_OUTPUT_ITEM, Some("Click"));
        m.add(
            MenuItem::new(PIN_OUTPUT_ITEM).checked(is_pinned),
            PIN_OUTPUT_ITEM,
        );
    })?;
    match clicked.as_str() {
        VIEW_OUTPUT_ITEM => Some(OutputMenu::View),
        PIN_OUTPUT_ITEM => Some(OutputMenu::Pin),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_use_the_kit_labels() {
        let c = Category::ALL[0];
        assert_eq!(category_label(c.label()), c.label());
        assert_eq!(category_label(&format!("{c:?}").to_lowercase()), c.label());
        assert_eq!(category_label("trial"), "Trial");
    }

    #[test]
    fn the_timing_row_names_the_preview_resolution_and_counts() {
        assert_eq!(TimingRow::of(&NodeStatusInfo::default()), None);
        let s = NodeStatusInfo {
            time_ms: Some(42.0),
            time_res: Some(1024),
            runs: 3,
            errors: 1,
            ..Default::default()
        };
        assert_eq!(
            TimingRow::of(&s),
            Some(TimingRow {
                time: "42 ms".into(),
                detail: "1024 px preview · 3 runs · 1 error".into(),
            })
        );
    }

    #[test]
    fn a_node_that_only_failed_says_not_computed() {
        let s = NodeStatusInfo {
            errors: 2,
            ..Default::default()
        };
        let row = TimingRow::of(&s).expect("row");
        assert_eq!(row.time, "Not computed");
        assert_eq!(row.detail, "0 runs · 2 errors");
    }
}
