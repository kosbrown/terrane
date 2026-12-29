//! Document properties, shown in the Node tab when no node is selected: name, world rectangle,
//! height range, sea level (a field and a side view with a line to drag, [`crate::sea_view`]) and
//! seed (one undo step each; a drag is one step). Owner: A5.

use egui::{DragValue, Ui, vec2};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::panel::AppCtx;
use terrane_core::world::{MAX_WORLD_COORD_M, WorldInfo};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{self, Button};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use crate::convert::{metres_text, next_seed, parse_seed};
use crate::node_tab::labelled;
use crate::panel::InspectorPanel;
use crate::param_ui::buffered_text;

/// Smallest world edge in metres.
pub const MIN_WORLD_M: f64 = 1.0;

/// The world with a new size, keeping its origin; sizes below [`MIN_WORLD_M`] are raised, and the
/// world stops at the limit of the coordinates.
pub fn with_size(w: &WorldInfo, size: [f64; 2]) -> WorldInfo {
    let mut n = w.clone();
    let end = |min: f64, size: f64| (min + size.max(MIN_WORLD_M)).min(MAX_WORLD_COORD_M);
    n.rect.max.x = end(n.rect.min.x, size[0]);
    n.rect.max.y = end(n.rect.min.y, size[1]);
    n
}

/// The world moved to a new origin, keeping its size, inside the limit of the coordinates.
pub fn with_origin(w: &WorldInfo, origin: [f64; 2]) -> WorldInfo {
    let mut n = w.clone();
    let size = n.rect.max - n.rect.min;
    let start = |v: f64, size: f64| v.min(MAX_WORLD_COORD_M - size).max(-MAX_WORLD_COORD_M);
    n.rect.min = glam::DVec2::new(start(origin[0], size.x), start(origin[1], size.y));
    n.rect.max = n.rect.min + size;
    n
}

/// The world with a new height range (`hi` at least `lo` + 1 m).
pub fn with_heights(w: &WorldInfo, lo: f32, hi: f32) -> WorldInfo {
    let mut n = w.clone();
    n.height_range = (lo, hi.max(lo + 1.0));
    n
}

/// A labelled number field (AccessKit name and HitRegistry entry `label`).
pub(crate) fn number(
    ui: &mut Ui,
    label: &str,
    v: &mut f64,
    speed: f64,
    suffix: &str,
) -> egui::Response {
    let r = ui.add_sized(
        vec2(110.0, metrics::CONTROL_HEIGHT_DENSE),
        DragValue::new(v)
            .speed(speed)
            .max_decimals(1)
            .suffix(suffix),
    );
    let r = r.accessible_name(label);
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::NumberField, &r).with_value(format!("{v}")),
    );
    r
}

/// The document properties; returns the probe.
pub(crate) fn document_ui(p: &mut InspectorPanel, ui: &mut Ui, cx: &mut AppCtx<'_>) -> Value {
    let t = tokens(ui.ctx());
    let doc = &cx.app.doc;
    let w = doc.project.world.clone();
    let name = doc.name().to_string();
    let (nodes, wires) = (doc.project.graph.nodes.len(), doc.project.graph.edges.len());
    controls::label(ui, TextRole::Title.rich("Document").color(t.text)).hit(
        ui,
        "Node name",
        HitRole::Label,
    );
    controls::label(
        ui,
        TextRole::Caption
            .rich(&format!(
                "{nodes} {} · {wires} {} · select a node to see its parameters",
                if nodes == 1 { "node" } else { "nodes" },
                if wires == 1 { "wire" } else { "wires" }
            ))
            .color(t.text_secondary),
    );
    ui.add_space(8.0);
    let mut world: Option<(WorldInfo, bool)> = None;
    let drag = ui.input(|i| i.pointer.any_down());

    controls::section_header(ui, "Document");
    let mut rename = None;
    labelled(ui, "Name", |ui| {
        let (_, t) = buffered_text(
            ui,
            "Document name",
            &name,
            "Name",
            false,
            ui.available_width(),
        );
        rename = t;
    });
    ui.add_space(6.0);

    controls::section_header(ui, "World");
    let image_size = p.image_size_ui(ui, cx, false);
    let size = w.rect.max - w.rect.min;
    let mut sz = [size.x, size.y];
    labelled(ui, "Width", |ui| {
        if number(ui, "World width", &mut sz[0], 16.0, " m").changed() {
            world = Some((with_size(&w, sz), drag));
        }
    });
    labelled(ui, "Depth", |ui| {
        if number(ui, "World depth", &mut sz[1], 16.0, " m").changed() {
            world = Some((with_size(&w, sz), drag));
        }
    });
    let mut org = [w.rect.min.x, w.rect.min.y];
    labelled(ui, "Origin x", |ui| {
        if number(ui, "World origin x", &mut org[0], 16.0, " m").changed() {
            world = Some((with_origin(&w, org), drag));
        }
    });
    labelled(ui, "Origin y", |ui| {
        if number(ui, "World origin y", &mut org[1], 16.0, " m").changed() {
            world = Some((with_origin(&w, org), drag));
        }
    });
    controls::label(
        ui,
        TextRole::Caption
            .rich(&format!(
                "{} × {}",
                metres_text(size.x),
                metres_text(size.y)
            ))
            .color(t.text_secondary),
    );
    ui.add_space(6.0);

    controls::section_header(ui, "Height");
    let (mut lo, mut hi) = (f64::from(w.height_range.0), f64::from(w.height_range.1));
    labelled(ui, "Lowest", |ui| {
        if number(ui, "Lowest height", &mut lo, 1.0, " m").changed() {
            world = Some((with_heights(&w, lo as f32, hi as f32), drag));
        }
    });
    labelled(ui, "Highest", |ui| {
        if number(ui, "Highest height", &mut hi, 1.0, " m").changed() {
            world = Some((with_heights(&w, lo as f32, hi as f32), drag));
        }
    });
    let mut sea = f64::from(w.sea_level);
    labelled(ui, "Sea level", |ui| {
        if number(ui, "Sea level", &mut sea, 1.0, " m").changed() {
            let mut n = w.clone();
            n.sea_level = sea as f32;
            world = Some((n, drag));
        }
    });
    ui.add_space(4.0);
    if p.sea_view
        .ui(ui, cx.app, w.height_range, &mut sea)
        .changed()
    {
        let mut n = w.clone();
        n.sea_level = sea as f32;
        world = Some((n, drag));
    }
    ui.add_space(6.0);

    controls::section_header(ui, "Seed");
    let now = ui.input(|i| (i.time * 1000.0) as u64);
    ui.horizontal(|ui| {
        let width = (ui.available_width() - 72.0).max(80.0);
        let (_, text) = buffered_text(
            ui,
            "Document seed",
            &w.seed.to_string(),
            "Seed",
            false,
            width,
        );
        if let Some(s) = text.and_then(|t| parse_seed(&t))
            && s != w.seed
        {
            let mut n = w.clone();
            n.seed = s;
            world = Some((n, false));
        }
        if ui
            .add(Button::new("Dice").icon(Icon::Dice).dense(true))
            .clicked()
        {
            let mut n = w.clone();
            n.seed = next_seed(w.seed, now);
            world = Some((n, false));
        }
    });

    if let Some(n) = rename.filter(|n| !n.trim().is_empty() && n.trim() != name) {
        cx.app.queue(Action::Apply(Transaction::single(Edit::Rename(
            n.trim().to_string(),
        ))));
    }
    if let Some((n, drag)) = world
        && n != w
    {
        let mut tx = Transaction::single(Edit::SetWorld(n));
        if drag {
            tx = tx.coalescing("inspector/world");
            p.gesture = true;
        }
        cx.app.queue(Action::Apply(tx));
    }
    json!({
        "mode": "document",
        "image_size": image_size,
        "name": name,
        "world": [w.rect.min.x, w.rect.min.y, w.rect.max.x, w.rect.max.y],
        "heights": [w.height_range.0, w.height_range.1],
        "sea_level": w.sea_level,
        "sea_view": p.sea_view.probe(f64::from(w.sea_level)),
        "seed": w.seed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_edits_keep_what_they_do_not_change() {
        let w = WorldInfo::default();
        let a = with_size(&w, [1000.0, 0.0]);
        assert_eq!(a.rect.min, w.rect.min);
        assert_eq!(a.rect.max.x - a.rect.min.x, 1000.0);
        assert_eq!(a.rect.max.y - a.rect.min.y, MIN_WORLD_M);
        let b = with_origin(&w, [10.0, -5.0]);
        assert_eq!(b.rect.min, glam::DVec2::new(10.0, -5.0));
        for far in [with_size(&w, [1e12, 1e12]), with_origin(&w, [1e12, -1e12])] {
            assert_eq!(far.validate(), Ok(()), "a file with this world opens again");
        }
        assert_eq!(b.rect.max - b.rect.min, w.rect.max - w.rect.min);
        let c = with_heights(&w, 100.0, 50.0);
        assert_eq!(c.height_range, (100.0, 101.0));
        assert_eq!(c.seed, w.seed);
    }
}
