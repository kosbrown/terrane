//! The port names of every node of the app can be read: no name runs into another one or out of
//! the card. The names are measured with the real font, at several zooms.

use egui::{Color32, FontId};
use terrane_core::registry::Registry;
use terrane_panel_graph::model::{self, CARD_W, Show, Side};
use terrane_panel_graph::names;
use terrane_ui_kit::fonts::{self, Weight};
use terrane_ui_kit::tokens::metrics;

#[test]
fn no_port_name_runs_into_another_one() {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let ctx = egui::Context::default();
    fonts::install(&ctx);
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        ..egui::RawInput::default()
    };
    let mut wrong = Vec::new();
    let (mut names_seen, mut moved) = (0, 0);
    for _ in 0..2 {
        wrong.clear();
        let mut out = ctx.run_ui(raw.clone(), |ui| {
            for spec in reg.iter().map(|n| n.spec()) {
                for z in [0.5_f32, 1.0, 1.3, 2.0] {
                    let font =
                        FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular));
                    let real = |text: String| {
                        let g = ui
                            .painter()
                            .layout_no_wrap(text, font.clone(), Color32::WHITE);
                        g.size().x / z
                    };
                    for first in [false, true] {
                        let show = Show {
                            preview: false,
                            open: true,
                        };
                        let l = model::layout(Some(spec), show, |p| {
                            first && model::kept(spec, p, false)
                        });
                        assert!(l.size[1] <= model::max_height(Some(spec), false));
                        moved += usize::from(l.size[1] > model::open_height(Some(spec), false));
                        for row in 0..l.rows {
                            let at = |side| {
                                let p =
                                    l.ports.iter().find(|p| p.row == row && p.port.side == side);
                                p.map(|p| names::drawn(&p.port, false))
                            };
                            let (a, b) = (at(Side::In), at(Side::Out));
                            names_seen += usize::from(a.is_some()) + usize::from(b.is_some());
                            let space = if a.is_some() && b.is_some() { 6.0 } else { 0.0 };
                            let used: f32 = [&a, &b].into_iter().flatten().cloned().map(real).sum();
                            if used + space > CARD_W - 2.0 * names::INSET {
                                wrong.push(format!("{} {z}: {a:?} {b:?} {used}", spec.label));
                            }
                        }
                    }
                }
            }
        });
        out.textures_delta.clear();
    }
    assert!(names_seen > 1000 && moved > 0, "{names_seen} {moved}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}
