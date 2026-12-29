//! The image size in the inspector: the first row of the World section and of the nodes Landform
//! and Noise. It is one value for the project ([`terrane_app_core::image_size`]).

use egui::Ui;
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::image_size::{self, ALL_NODES_CAPTION, ImageSize, ProfileWidth};
use terrane_app_core::panel::AppCtx;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::{controls, tokens};
use terrane_ui_kit::widgets::image_size_field::image_size_field;

use crate::panel::InspectorPanel;

impl InspectorPanel {
    /// The size, the metres for each pixel and, `on_node`, the text that all nodes use the size.
    /// Returns the probe: `[width, height]`.
    pub(crate) fn image_size_ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCtx<'_>,
        on_node: bool,
    ) -> Value {
        let profile = *cx.ext.get_or_default::<ProfileWidth>();
        let project = &cx.app.doc.project;
        let size = image_size::shown(project, profile);
        let t = tokens(ui.ctx());
        controls::label(ui, TextRole::Label.rich("Image size").color(t.text));
        let new = image_size_field(ui, [size.width, size.height], image_size::side_range());
        let metres = image_size::caption(project, size);
        for text in [metres.as_str(), ALL_NODES_CAPTION]
            .into_iter()
            .take(if on_node { 2 } else { 1 })
        {
            ui.add(egui::Label::new(TextRole::Caption.rich(text).color(t.text_secondary)).wrap());
        }
        ui.add_space(6.0);
        let dragging = ui.input(|i| i.pointer.any_down());
        if let Some([w, h]) = new
            && let Some(tx) = image_size::set(project, ImageSize::new(w, h), dragging)
        {
            self.gesture |= dragging;
            cx.app.queue(Action::Apply(tx));
        }
        json!([size.width, size.height])
    }
}
