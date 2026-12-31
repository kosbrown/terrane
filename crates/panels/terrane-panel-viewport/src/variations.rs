//! Variations sheet (plan 4 "Viewport tools": Variations sheet, 8 thumbnails, strength, one undo
//! step; plan 3 "Terrain mutations"). Owner: A8.
//!
//! Terrain > Variations (`terrain.variations`) opens a sheet with eight versions of the shown
//! terrain. Each is `terrane_core::variation::propose` on the selected nodes (all nodes when
//! none is selected) with its own seed: new seeds plus jitter of the parameters that declare a
//! mutation, scaled by Strength. The thumbnails are evaluated at [`THUMB_RES`] px on a worker
//! thread through the preview engine (results arrive one by one; closing or changing the
//! strength cancels the run). Apply commits the chosen patch as one `Edit::Graph`, so one undo
//! step brings the graph back. Shuffle draws eight new seeds.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Color32, ColorImage, Context, TextureHandle, vec2};
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::state::AppState;
use terrane_core::data::Data;
use terrane_core::eval::request::CancelToken;
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{GraphPatch, GraphSnapshot, NodeId, PortRef};
use terrane_core::variation;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::pace;
use terrane_ui_kit::press::click_pending;
use terrane_ui_kit::theme::controls;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};
use terrane_ui_kit::widgets::slider_field::SliderField;
use terrane_ui_kit::widgets::thumbnail::Thumbnail;

/// Number of variations on the sheet.
pub const COUNT: usize = 8;
/// Resolution of a thumbnail evaluation.
pub const THUMB_RES: u32 = 128;
/// Edge of a thumbnail on the sheet in points.
pub const THUMB_PT: f32 = 112.0;
/// Default strength.
pub const DEFAULT_STRENGTH: f64 = 0.3;

/// The eight patches for `rng_base` (variation `i` uses seed `rng_base + i`).
pub fn proposals(
    app: &AppState,
    selection: &[NodeId],
    strength: f64,
    rng_base: u64,
) -> Vec<GraphPatch> {
    (0..COUNT as u64)
        .map(|i| {
            variation::propose(
                &app.doc.project.graph,
                app.registry(),
                selection,
                strength as f32,
                rng_base.wrapping_add(i),
            )
        })
        .collect()
}

/// A small sRGB image of a field: heights shaded by a light from the north-west over a grey
/// ramp, masks and scalars grey, colours as they are.
pub fn field_image(f: &Field, size: usize) -> ColorImage {
    let size = size.max(1);
    let (w, h) = (f.w().max(1) as usize, f.h().max(1) as usize);
    let (lo, hi) = f.min_max(0).unwrap_or((0.0, 1.0));
    let span = if hi > lo { hi - lo } else { 1.0 };
    let at = |x: usize, y: usize, c: u8| -> f32 {
        let v = f
            .get(x.min(w - 1) as u32, y.min(h - 1) as u32, c)
            .unwrap_or(0.0);
        if v.is_finite() { v } else { 0.0 }
    };
    let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut px = Vec::with_capacity(size * size);
    for j in 0..size {
        // row 0 of the image is north (the field's last row)
        let sy = h - 1 - ((j * h) / size).min(h - 1);
        for i in 0..size {
            let sx = ((i * w) / size).min(w - 1);
            let c = match f.kind {
                FieldKind::Color if f.channels >= 3 => Color32::from_rgb(
                    egui::ecolor::gamma_u8_from_linear_f32(at(sx, sy, 0).clamp(0.0, 1.0)),
                    egui::ecolor::gamma_u8_from_linear_f32(at(sx, sy, 1).clamp(0.0, 1.0)),
                    egui::ecolor::gamma_u8_from_linear_f32(at(sx, sy, 2).clamp(0.0, 1.0)),
                ),
                FieldKind::Height => {
                    let v = (at(sx, sy, 0) - lo) / span;
                    let dx = (at(sx + 1, sy, 0) - at(sx.saturating_sub(1), sy, 0)) / span;
                    let dy = (at(sx, sy + 1, 0) - at(sx, sy.saturating_sub(1), 0)) / span;
                    let shade = (0.75 + 6.0 * (dy - dx)).clamp(0.2, 1.2);
                    let g = byte((0.25 + 0.6 * v) * shade);
                    Color32::from_rgb(g, g, byte((0.28 + 0.6 * v) * shade))
                }
                _ => Color32::from_gray(byte((at(sx, sy, 0) - lo) / span)),
            };
            px.push(c);
        }
    }
    ColorImage::new([size, size], px)
}

struct Run {
    rx: Receiver<(usize, Result<ColorImage, String>)>,
    cancel: CancelToken,
}

/// The sheet.
pub struct VariationsSheet {
    open: bool,
    strength: f64,
    rng_base: u64,
    selection: Vec<NodeId>,
    target: Option<PortRef>,
    patches: Vec<GraphPatch>,
    thumbs: Vec<Option<TextureHandle>>,
    errors: usize,
    selected: Option<usize>,
    run: Option<Run>,
    strength_dirty: bool,
    message: Option<String>,
    applied: u64,
}

impl Default for VariationsSheet {
    fn default() -> Self {
        Self {
            open: false,
            strength: DEFAULT_STRENGTH,
            rng_base: 1,
            selection: Vec::new(),
            target: None,
            patches: Vec::new(),
            thumbs: Vec::new(),
            errors: 0,
            selected: None,
            run: None,
            strength_dirty: false,
            message: None,
            applied: 0,
        }
    }
}

impl VariationsSheet {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open the sheet for the current selection and preview target.
    pub fn open(&mut self, app: &mut AppState) {
        self.open = true;
        self.selection = app.selection.nodes().iter().copied().collect();
        self.target = app.preview_target();
        self.selected = None;
        self.start(app);
    }

    fn close(&mut self) {
        self.open = false;
        if let Some(r) = self.run.take() {
            r.cancel.cancel();
        }
        self.thumbs.clear();
    }

    /// Propose the patches and start evaluating their thumbnails.
    fn start(&mut self, app: &mut AppState) {
        if let Some(r) = self.run.take() {
            r.cancel.cancel();
        }
        self.patches = proposals(app, &self.selection, self.strength, self.rng_base);
        self.thumbs = vec![None; COUNT];
        self.errors = 0;
        self.message = None;
        let Some(target) = self.target.clone() else {
            self.message = Some("There is nothing to show yet: add a node first.".into());
            return;
        };
        let engine = app.bridge.engine().clone();
        let opts = app.bridge.opts(&app.doc);
        let graph = app.doc.project.graph.clone();
        let world = &app.doc.project.world;
        let region = world.preview_region(world.preview_res(THUMB_RES));
        let patches = self.patches.clone();
        let (tx, rx) = channel();
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let work = move || {
            for (i, p) in patches.iter().enumerate() {
                if token.is_cancelled() {
                    return;
                }
                let mut g = graph.clone();
                let res = p
                    .apply(&mut g)
                    .map_err(|e| e.to_string())
                    .and_then(|_| {
                        let snap = GraphSnapshot::new(g, u64::MAX - i as u64);
                        engine
                            .evaluate(&snap, &target, region, &opts, &token)
                            .map_err(|e| e.to_string())
                    })
                    .and_then(|d| match d {
                        Data::Field(f) => Ok(field_image(&f, THUMB_RES as usize)),
                        _ => Err("The shown output is not a map.".to_string()),
                    });
                if tx.send((i, res)).is_err() {
                    return;
                }
            }
        };
        match std::thread::Builder::new()
            .name("terrane-variations".into())
            .spawn(work)
        {
            Ok(_) => self.run = Some(Run { rx, cancel }),
            Err(e) => self.message = Some(format!("The variations could not start: {e}")),
        }
    }

    fn poll(&mut self, ctx: &Context) {
        let Some(run) = &self.run else {
            return;
        };
        if click_pending(ctx) {
            return;
        }
        loop {
            match run.rx.try_recv() {
                Ok((i, Ok(img))) => {
                    let tex = ctx.load_texture(
                        format!("variation-{i}"),
                        img,
                        egui::TextureOptions::LINEAR,
                    );
                    if let Some(t) = self.thumbs.get_mut(i) {
                        *t = Some(tex);
                    }
                }
                Ok((_, Err(e))) => {
                    self.errors += 1;
                    self.message = Some(e);
                }
                Err(TryRecvError::Empty) => {
                    pace::wait_frame(ctx);
                    break;
                }
                Err(TryRecvError::Disconnected) => {
                    self.run = None;
                    pace::settle(ctx);
                    break;
                }
            }
        }
    }

    /// Thumbnails received so far.
    pub fn ready(&self) -> usize {
        self.thumbs.iter().filter(|t| t.is_some()).count()
    }

    /// Show the sheet (while open); Apply queues the chosen patch as one transaction.
    pub fn show(&mut self, ctx: &Context, app: &mut AppState) {
        if !self.open {
            return;
        }
        self.poll(ctx);
        let what = match self.selection.len() {
            0 => "all nodes".to_string(),
            1 => "the selected node".to_string(),
            n => format!("the {n} selected nodes"),
        };
        let mut picked = self.selected;
        let mut strength = self.strength;
        let ready = self.ready();
        let msg = self.message.clone();
        let thumbs: Vec<Option<egui::TextureId>> = self
            .thumbs
            .iter()
            .map(|t| t.as_ref().map(TextureHandle::id))
            .collect();
        let resp = Sheet::new("variations", "Variations")
            .message(format!(
                "Eight versions of {what} with new seeds and some jitter. Pick one and apply it."
            ))
            .button("Cancel", SheetButtonRole::Cancel)
            .button("Shuffle", SheetButtonRole::Other)
            .button("Apply", SheetButtonRole::Default)
            .width(4.0 * (THUMB_PT + 12.0))
            .show(ctx, |ui| {
                let t = tokens(ui.ctx());
                ui.horizontal(|ui| {
                    controls::label(ui, TextRole::Label.rich("Strength").color(t.text_secondary));
                    ui.allocate_ui(vec2(260.0, 26.0), |ui| {
                        ui.add(
                            SliderField::new("Strength", &mut strength, 0.0..=1.0)
                                .show_label(false)
                                .decimals(2),
                        );
                    });
                });
                for row in 0..2 {
                    ui.horizontal(|ui| {
                        for col in 0..4 {
                            let i = row * 4 + col;
                            let tex = thumbs.get(i).copied().flatten();
                            let r = ui.add(
                                Thumbnail::new(tex, format!("Variation {}", i + 1))
                                    .size(vec2(THUMB_PT, THUMB_PT))
                                    .selected(picked == Some(i)),
                            );
                            if r.clicked() {
                                picked = Some(i);
                            }
                        }
                    });
                }
                let status = match (&msg, ready) {
                    (Some(m), _) => m.clone(),
                    (None, n) if n < COUNT => format!("Computing {n} of {COUNT}\u{2026}"),
                    _ => "Applying is one step; Undo brings the graph back.".into(),
                };
                controls::label(ui, TextRole::Caption.rich(&status).color(t.text_secondary));
            });
        self.selected = picked;
        if strength != self.strength {
            self.strength = strength;
            self.strength_dirty = true;
        }
        if self.strength_dirty && !ctx.input(|i| i.pointer.any_down()) {
            self.strength_dirty = false;
            self.start(app);
        }
        match resp.pressed {
            Some(1) => {
                self.rng_base = self.rng_base.wrapping_add(COUNT as u64);
                self.selected = None;
                self.start(app);
            }
            Some(2) => match self.selected.and_then(|i| self.patches.get(i)) {
                Some(p) if !p.ops.is_empty() => {
                    let tx = Transaction::new("Apply variation").with(Edit::Graph(p.clone()));
                    app.queue(Action::Apply(tx));
                    self.applied += 1;
                    self.close();
                }
                Some(_) => {
                    app.toast(
                        Status::Info,
                        "This variation changes nothing: the nodes have no seeds or mutations.",
                    );
                }
                None => app.toast(Status::Info, "Variations: pick one first."),
            },
            _ => {}
        }
        if resp.cancelled || resp.pressed == Some(0) {
            self.close();
        }
    }

    pub fn probe(&self) -> Value {
        json!({
            "open": self.open,
            "ready": self.ready(),
            "errors": self.errors,
            "selected": self.selected,
            "strength": self.strength,
            "seed": self.rng_base,
            "running": self.run.is_some(),
            "applied": self.applied,
            "ops": self.patches.iter().map(|p| p.ops.len()).collect::<Vec<_>>(),
            "message": self.message,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::region::Region;

    #[test]
    fn field_images_are_square_and_north_up() {
        let r = Region::on_grid(1.0, 0, 0, 4, 2);
        let mut f = Field::new(FieldKind::Mask, r);
        // the last row (north) is white
        for x in 0..4 {
            f.set(x, 1, 0, 1.0);
        }
        let img = field_image(&f, 4);
        assert_eq!(img.resolution(), [4, 4]);
        assert_eq!(img.pixels()[0], Color32::from_gray(255));
        assert_eq!(img.pixels()[15], Color32::from_gray(0));
        let h = Field::new(FieldKind::Height, r);
        let img = field_image(&h, 8);
        assert_eq!(img.pixels().len(), 64);
    }

    #[test]
    fn proposals_are_deterministic() {
        let app = AppState::default();
        let a = proposals(&app, &[], 0.5, 7);
        let b = proposals(&app, &[], 0.5, 7);
        assert_eq!(a.len(), COUNT);
        assert_eq!(a, b);
        let mut s = VariationsSheet::default();
        assert!(!s.is_open());
        assert_eq!(s.ready(), 0);
        assert_eq!(s.probe()["open"], false);
        s.close();
    }
    /// The sheet waits for its pictures at the rate of a wait, and the frame that sees the end
    /// asks for one more.
    #[test]
    fn the_pictures_wait_slowly() {
        use std::time::Duration;
        use terrane_ui_kit::pace::WORK_FRAME;
        let ctx = Context::default();
        let step = |s: &mut VariationsSheet| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| s.poll(ui.ctx()));
            out.textures_delta.clear();
            out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
        };
        let mut s = VariationsSheet::default();
        for _ in 0..4 {
            step(&mut s);
        }
        assert_eq!(step(&mut s), Duration::MAX, "at rest");
        let (tx, rx) = channel();
        let cancel = CancelToken::new();
        s.run = Some(Run { rx, cancel });
        assert_eq!(step(&mut s), WORK_FRAME);
        tx.send((0, Err("no".into()))).expect("send");
        assert_eq!(step(&mut s), WORK_FRAME);
        assert_eq!(s.errors, 1);
        drop(tx);
        assert_eq!(step(&mut s), Duration::ZERO, "one more frame");
        assert!(s.run.is_none());
    }
}
