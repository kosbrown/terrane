//! Where a held wire fits, shown on the cards while the user drags it: a ring around each port
//! that takes it, and weak ports and cards where it does not go.
//!
//! What fits comes from [`wiring::port_fits`], which has the same rules as the drop and the text
//! at the pointer. It is asked once when the drag starts, and again only if the document changes.
//! The marks answer to what the user does now, so they do not depend on the Graph hints setting.

use egui::{Painter, Rect};
use serde_json::{Value, json};
use terrane_app_core::state::AppState;
use terrane_app_core::wiring::{self, Fit, Fits};
use terrane_core::graph::{Edge, NodeId, PortRef};
use terrane_core::registry::Registry;
use terrane_ui_kit::tokens::Tokens;

use super::suggest::paint_ring;
use super::{Card, Gesture, GraphPanel, port_target};
use crate::model::Side;

/// How strong a port that does not take the wire is, against 1.
const FADED: f32 = 0.35;
/// How much of the canvas colour lies over a card without a port for the wire.
const VEIL: f32 = 0.6;

/// The wire that the user holds, and what each port does with it.
pub(super) struct Held {
    anchor: PortRef,
    /// The side of the fixed end.
    side: Side,
    moved: Option<Edge>,
    revision: u64,
    fits: Fits,
}

impl Held {
    /// How strong the port is drawn, against 1. The fixed end of the wire stays as it is.
    pub(super) fn strength(&self, node: NodeId, side: Side, port: &str) -> f32 {
        let fixed = side == self.side && node == self.anchor.node && port == self.anchor.port;
        if fixed || self.fit(node, side, port) != Fit::No {
            1.0
        } else {
            FADED
        }
    }

    fn fit(&self, node: NodeId, side: Side, port: &str) -> Fit {
        if side == self.side {
            Fit::No
        } else {
            self.fits.of(node, port)
        }
    }

    /// No port of the card takes the wire. The card that the wire comes from is never weak.
    pub(super) fn veiled(&self, node: NodeId) -> bool {
        node != self.anchor.node && self.fits.of_node(node).is_empty()
    }

    fn target_side(&self) -> Side {
        match self.side {
            Side::In => Side::Out,
            Side::Out => Side::In,
        }
    }
}

impl GraphPanel {
    /// Ask where the held wire fits, if that is not known yet; forget it after the drop.
    pub(super) fn update_held(&mut self, app: &AppState, reg: &Registry) {
        let Gesture::Wire {
            anchor,
            side,
            detached,
            ..
        } = &self.gesture
        else {
            self.held = None;
            return;
        };
        let revision = app.doc.revision();
        let known = self.held.as_ref().is_some_and(|h| {
            h.revision == revision && h.side == *side && h.anchor == *anchor && h.moved == *detached
        });
        if known {
            return;
        }
        let g = &app.doc.project.graph;
        let (from_output, moved) = (*side == Side::Out, detached.as_ref());
        let wanted = |to: &PortRef| app.ui.lesson_waits_for(to);
        self.held = Some(Held {
            anchor: anchor.clone(),
            side: *side,
            moved: detached.clone(),
            revision,
            fits: wiring::port_fits(g, reg, anchor, from_output, moved, wanted),
        });
    }

    /// The veil over a card that does not take the held wire, under its ports.
    pub(super) fn paint_veil(&self, painter: &Painter, r: Rect, t: &Tokens, id: NodeId, rad: u8) {
        if self.held.as_ref().is_some_and(|h| h.veiled(id)) {
            painter.rect_filled(r, rad, t.canvas.gamma_multiply(VEIL));
        }
    }

    /// The rings around the ports of card `c` that take the held wire. For ports that are folded
    /// away there is one ring on the folded row, where the wire would end.
    pub(super) fn paint_fit_rings(&self, painter: &Painter, rect: Rect, t: &Tokens, c: &Card) {
        let Some(h) = &self.held else {
            return;
        };
        let side = h.target_side();
        let pos = [c.rect[0], c.rect[1]];
        let mut rows: Vec<usize> = Vec::new();
        for (port, fit) in h.fits.of_node(c.id) {
            if *fit != Fit::Fits {
                continue;
            }
            let row = c.layout.placed(side, port).map_or(c.layout.rows, |p| p.row);
            if !rows.contains(&row) {
                rows.push(row);
            }
        }
        for row in rows {
            let at = self.view.to_screen(rect, c.layout.row_pos(pos, side, row));
            paint_ring(painter, t, at, self.view.zoom);
        }
    }

    /// The probe `/panels/graph/wire_fit`: the ports that take the held wire, as `2:in:height`.
    pub(super) fn held_probe(&self) -> Value {
        let Some(h) = &self.held else {
            return Value::Null;
        };
        let side = h.target_side();
        let of = |fit: Fit| -> Vec<String> {
            let ports = h.fits.iter().filter(|(_, _, f)| *f == fit);
            ports
                .map(|(id, p, _)| format!("{}:{}", id.0, port_target(side, p)))
                .collect()
        };
        json!({
            "fits": of(Fit::Fits),
            "converts": of(Fit::Converts),
            "replaces": of(Fit::Replaces),
        })
    }
}
