//! The "Adjust" group of the Node tab (HL18): the Output-adjust settings of a node's height
//! output (invert, gain, gamma, remap, clamp, mix with the input), in a section that starts
//! collapsed. The settings are framework parameters (`fx.adjust.*`) the evaluator applies after
//! the node's eval (`terrane_core::eval::adjust`). Nodes without a height output and
//! volume-rule nodes do not show the group. "Mix with input" shows only on nodes whose primary
//! input is a height.
//!
//! Owner: HL18. Scripts read `/panels/inspector/adjust`: `shown`, `open`, `active` (a setting
//! is not at its default), `rows` (the parameter ids shown) and `values` (parameter id to the
//! value's JSON, `{"t": .., "v": ..}`).

use egui::Ui;
use serde_json::{Value, json};
use terrane_app_core::panel::AppCtx;
use terrane_core::data::ResourceId;
use terrane_core::eval::adjust::{self, Adjust, GROUP_LABEL, MIX, PARAMS};
use terrane_core::graph::{NodeDoc, NodeId};
use terrane_core::params::{ParamSpec, ParamValue};
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::widgets::disclosure::Disclosure;

use crate::panel::InspectorPanel;
use crate::param_ui::{Change, Env, PaletteChoice, param_row};

/// Space between two rows of the group (the same as the node's own parameter rows).
const ROW_GAP: f32 = 6.0;

/// The rows the group shows for `spec`: every setting, "Mix with input" only with a height
/// primary input. Empty when the node has no group.
pub fn visible_rows(spec: &NodeSpec) -> Vec<&'static ParamSpec> {
    if !adjust::supports(spec) {
        return Vec::new();
    }
    let has_mix = adjust::mix_input(spec).is_some();
    PARAMS.iter().filter(|p| p.id != MIX || has_mix).collect()
}

/// The value the row of `p` shows for `nd` (its default when the node has none).
pub fn row_value(nd: &NodeDoc, p: &ParamSpec) -> ParamValue {
    adjust::raw_value(&nd.params, p.id).unwrap_or_else(|| p.default_value())
}

/// True if a setting of the group in `nd` is not at its default (the evaluator changes the
/// output). A value of the wrong type also counts: the node then shows an error.
pub fn is_active(nd: &NodeDoc) -> bool {
    !matches!(Adjust::from_raw(&nd.params), Ok(None))
}

impl InspectorPanel {
    /// The collapsed "Adjust" section of one node; writes its probe into `probe["adjust"]`.
    pub(crate) fn adjust_group_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        spec: &NodeSpec,
        id: NodeId,
        nd: &NodeDoc,
        probe: &mut Value,
    ) {
        let rows = visible_rows(spec);
        if rows.is_empty() {
            probe["adjust"] = json!({"shown": false});
            return;
        }
        let active = is_active(nd);
        let mut changes: Vec<(&'static str, Change)> = Vec::new();
        let mut disclosure = Disclosure::new(GROUP_LABEL)
            .id_salt(("inspector-adjust", spec.type_id))
            .default_open(false);
        if active {
            disclosure = disclosure.trailing("On");
        }
        let open = disclosure.is_open(ui);
        disclosure.show(ui, |ui| {
            changes = self.adjust_rows(ui, cx, id, nd, &rows);
        });
        for (label, c) in changes {
            self.apply_change(cx, &[id], label, c);
        }
        let values: serde_json::Map<String, Value> = rows
            .iter()
            .map(|p| (p.id.to_string(), json!(row_value(nd, p))))
            .collect();
        probe["adjust"] = json!({
            "shown": true,
            "open": open,
            "active": active,
            "rows": rows.iter().map(|p| p.id).collect::<Vec<_>>(),
            "values": values,
        });
        ui.add_space(ROW_GAP);
    }

    /// One row per setting; returns the edits with the label of their row.
    fn adjust_rows(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        id: NodeId,
        nd: &NodeDoc,
        rows: &[&'static ParamSpec],
    ) -> Vec<(&'static str, Change)> {
        let palettes: Vec<PaletteChoice> = Vec::new();
        let no_paint = |_: ResourceId| None;
        let graph = cx.app.doc.project.graph.clone();
        let mut env = Env {
            node: id,
            world: cx.app.doc.project.world.rect,
            graph: &graph,
            palettes: &palettes,
            paint: &no_paint,
            clipboard: self.clipboard.as_deref(),
            memory: &mut self.memory,
            requests: Vec::new(),
            tool: cx.app.ui.tool,
            now: 0,
            histogram: None,
        };
        let mut changes = Vec::new();
        for p in rows {
            let value = row_value(nd, p);
            let changed = value != p.default_value();
            if let Some(c) = param_row(ui, p, &value, changed, false, &mut env) {
                changes.push((p.label, c));
            }
            ui.add_space(ROW_GAP);
        }
        let requests = std::mem::take(&mut env.requests);
        drop(env);
        self.handle_requests(ui, cx, Some(id), requests);
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::data::PortKind;
    use terrane_core::eval::adjust::{GAMMA, INVERT};
    use terrane_core::spec::{InputSpec, OutputSpec};

    static HEIGHT_OUT: [OutputSpec; 1] = [OutputSpec::new("height", "Height", PortKind::Height)];
    static HEIGHT_IN: [InputSpec; 1] = [InputSpec::new("a", "A", PortKind::Height)];
    static SOURCE: NodeSpec = NodeSpec {
        outputs: &HEIGHT_OUT,
        ..NodeSpec::new("t.source", "Source", "t")
    };
    static FILTER: NodeSpec = NodeSpec {
        inputs: &HEIGHT_IN,
        primary: Some(("a", "height")),
        ..SOURCE
    };
    static VOLUME: NodeSpec = NodeSpec {
        output_adjust: false,
        ..FILTER
    };

    fn ids(rows: &[&ParamSpec]) -> Vec<&'static str> {
        rows.iter().map(|p| p.id).collect()
    }

    #[test]
    fn a_filter_shows_every_row_and_a_source_has_no_mix() {
        assert_eq!(visible_rows(&FILTER).len(), PARAMS.len());
        let source = ids(&visible_rows(&SOURCE));
        assert_eq!(source.len(), PARAMS.len() - 1);
        assert!(!source.contains(&MIX));
    }

    #[test]
    fn volume_rule_nodes_do_not_show_the_group() {
        assert!(visible_rows(&VOLUME).is_empty());
    }

    #[test]
    fn the_group_is_active_only_off_its_defaults() {
        let mut nd = NodeDoc::new("t.filter");
        assert!(!is_active(&nd));
        nd.params.set(GAMMA, ParamValue::Float(1.0));
        assert!(!is_active(&nd));
        nd.params.set(INVERT, ParamValue::Bool(true));
        assert!(is_active(&nd));
        assert_eq!(row_value(&nd, &PARAMS[0]), ParamValue::Bool(true));
    }
}
