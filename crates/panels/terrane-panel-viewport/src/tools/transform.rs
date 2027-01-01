//! Move tool (plan 4 "Viewport tools": Move, translate/rotate/scale handles with snapping) and the
//! plumbing every A8 tool shares. Owner: A8.
//!
//! - [`ScreenMap`]: world metres to viewport points and back (the same maths as the renderer's
//!   `ViewParams`: orthographic views use parallel rays, perspective views rays from the eye).
//! - [`Heights`]: the displayed terrain height under a world point, found with a straight-down
//!   pick through the [`ViewportBackend`] and cached per shown rung. Overlays (knots, strokes,
//!   gizmos, region frames, the reference image) are draped with it.
//! - [`ToolCx`]: what a tool gets each frame (pointer response, screen map, backend, app state).
//! - [`find_target`]: the selected node and its first parameter of the tool's kind.
//! - [`ToolHost`]: owns the tools, takes the forwarded tool actions, routes the frame's input to
//!   the active tool, draws its overlay and gives its controls to the options bar. Every gesture
//!   commits through `Action::Apply` with a coalescing key and ends with `Action::EndGesture`,
//!   so one drag is one undo step.
//! - [`MoveTool`]: the gizmo for `Transform2D` / `Transform3D` parameters and for the world
//!   points of [`WORLD_POINTS`] (a `Vec2` in world metres, e.g. the flood point of Water Bodies;
//!   a point only moves). W moves, E rotates, R
//!   scales. Translation and scale follow the transformed axes of the placement; the centre square
//!   moves freely on the ground. Snap (or Ctrl held) rounds moves to a grid step, angles to 15
//!   degrees and scales to 0.1.

use std::collections::HashMap;

use egui::{Color32, Modifiers, PointerButton, Pos2, Rect, Response, Stroke, Ui, vec2};
use glam::{DVec2, DVec3};
use serde_json::{Value, json};
use terrane_app_core::action::{Action, MoveMode, Tool, is_places_table};
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::state::{AppState, PANES};
use terrane_core::graph::NodeId;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params, Transform2D, Transform3D};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::segmented::Segmented;

use crate::backend::ViewportBackend;
use crate::camera_ctrl::{Bounds, CameraState, Projection};
use crate::options_bar::ToolOptions;
use crate::picking;
use crate::tools::navigate::{self, Gesture, NavOutcome};
use crate::tools::paint::PaintTool;
use crate::tools::path::PathTool;
use crate::tools::places::PlacesTool;
use crate::tools::reference::ReferenceOverlay;
use crate::tools::region::RegionTool;
use crate::variations::VariationsSheet;
use crate::view_tab::ViewOptions;

/// Length of a gizmo axis on screen, in points.
pub const GIZMO_PT: f32 = 80.0;
/// Pointer distance that grabs a handle, in points.
pub const GRAB_PT: f32 = 8.0;
/// Snap step of angles in degrees.
pub const SNAP_DEG: f64 = 15.0;
/// Snap step of scales.
pub const SNAP_SCALE: f64 = 0.1;

// ---------------------------------------------------------------------------------------------
// Screen mapping

fn dv(a: [f64; 3]) -> DVec3 {
    DVec3::from_array(a)
}

/// World metres to viewport points and back for one camera and viewport rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenMap {
    pub camera: CameraState,
    /// The viewport in points.
    pub rect: Rect,
    /// The image size in physical pixels (its aspect is the renderer's).
    pub size: [u32; 2],
    pub pixels_per_point: f32,
}

impl ScreenMap {
    pub fn new(camera: CameraState, rect: Rect, pixels_per_point: f32) -> Self {
        Self {
            camera,
            rect,
            size: picking::pixel_size(rect, pixels_per_point),
            pixels_per_point,
        }
    }

    fn aspect(&self) -> f64 {
        f64::from(self.size[0].max(1)) / f64::from(self.size[1].max(1))
    }

    fn basis(&self) -> (DVec3, DVec3, DVec3) {
        let (r, u, f) = self.camera.basis();
        (dv(r), dv(u), dv(f))
    }

    fn half_tan(&self) -> f64 {
        (self.camera.fov_y_rad() * 0.5).tan()
    }

    /// Normalised device coordinates of a screen point (x right, y up).
    fn ndc(&self, p: Pos2) -> DVec2 {
        let w = f64::from(self.rect.width().max(1e-3));
        let h = f64::from(self.rect.height().max(1e-3));
        DVec2::new(
            2.0 * f64::from(p.x - self.rect.min.x) / w - 1.0,
            1.0 - 2.0 * f64::from(p.y - self.rect.min.y) / h,
        )
    }

    fn screen_of_ndc(&self, n: DVec2) -> Pos2 {
        Pos2::new(
            self.rect.min.x + ((n.x + 1.0) * 0.5) as f32 * self.rect.width(),
            self.rect.min.y + ((1.0 - n.y) * 0.5) as f32 * self.rect.height(),
        )
    }

    /// The screen point of a world point; `None` behind the eye or not finite.
    pub fn project(&self, p: DVec3) -> Option<Pos2> {
        let (r, u, f) = self.basis();
        let d = p - dv(self.camera.eye());
        let n = match self.camera.projection {
            Projection::Orthographic => {
                let hh = self.camera.ortho_height.max(1e-9) * 0.5;
                DVec2::new(d.dot(r) / (hh * self.aspect()), d.dot(u) / hh)
            }
            Projection::Perspective => {
                let z = d.dot(f);
                if z <= 1e-9 {
                    return None;
                }
                let t = self.half_tan();
                DVec2::new(d.dot(r) / (z * t * self.aspect()), d.dot(u) / (z * t))
            }
        };
        n.is_finite().then(|| self.screen_of_ndc(n))
    }

    /// The viewing ray through a screen point: `(origin, unit direction)`.
    pub fn ray(&self, p: Pos2) -> (DVec3, DVec3) {
        let n = self.ndc(p);
        let (r, u, f) = self.basis();
        let eye = dv(self.camera.eye());
        match self.camera.projection {
            Projection::Perspective => {
                let t = self.half_tan();
                let d = f + r * (n.x * t * self.aspect()) + u * (n.y * t);
                (eye, d.normalize_or(f))
            }
            Projection::Orthographic => {
                let hh = self.camera.ortho_height * 0.5;
                (eye + r * (n.x * hh * self.aspect()) + u * (n.y * hh), f)
            }
        }
    }

    /// Where the ray through `p` meets the horizontal plane at height `z` (displayed metres).
    pub fn on_plane(&self, p: Pos2, z: f64) -> Option<DVec2> {
        let (o, d) = self.ray(p);
        if d.z.abs() < 1e-9 {
            return None;
        }
        let t = (z - o.z) / d.z;
        if self.camera.projection == Projection::Perspective && t <= 0.0 {
            return None;
        }
        let hit = o + d * t;
        hit.is_finite().then(|| hit.truncate())
    }

    /// World metres per screen point at a world point.
    pub fn metres_per_point(&self, p: DVec3) -> f64 {
        let h = f64::from(self.rect.height().max(1.0));
        match self.camera.projection {
            Projection::Orthographic => self.camera.ortho_height / h,
            Projection::Perspective => {
                let (_, _, f) = self.basis();
                let depth = (p - dv(self.camera.eye())).dot(f).max(1e-3);
                2.0 * depth * self.half_tan() / h
            }
        }
    }
}

/// A straight-down camera over `xy` whose centre pixel looks at that point.
fn top_camera(xy: DVec2) -> CameraState {
    CameraState {
        pivot: [xy.x, xy.y, 0.0],
        azimuth_deg: 0.0,
        elevation_deg: 90.0,
        distance: 1.0,
        projection: Projection::Orthographic,
        fov_y_deg: 45.0,
        ortho_height: 1.0,
    }
}

/// The displayed terrain height at `xy` (exaggeration applied), by a straight-down pick.
pub fn height_at(backend: &dyn ViewportBackend, xy: DVec2) -> Option<f64> {
    backend
        .pick(&top_camera(xy), [3, 3], [1.5, 1.5])
        .map(|p| p[2])
        .filter(|z| z.is_finite())
}

/// Cached displayed heights, valid for one shown rung.
#[derive(Debug, Default)]
pub struct Heights {
    key: Option<(Option<u64>, Option<u32>, [u64; 6])>,
    map: HashMap<(u64, u64), Option<f64>>,
}

/// Most cached heights before the cache starts over.
const HEIGHT_CACHE_MAX: usize = 50_000;

impl Heights {
    /// Start over when the backend shows another rung or other bounds.
    pub fn sync(&mut self, backend: Option<&dyn ViewportBackend>) {
        let key = backend.map(|b| {
            let s = b.status();
            let bits = b.scene_bounds().map_or([0; 6], |bb| {
                [
                    bb.min[0].to_bits(),
                    bb.min[1].to_bits(),
                    bb.min[2].to_bits(),
                    bb.max[0].to_bits(),
                    bb.max[1].to_bits(),
                    bb.max[2].to_bits(),
                ]
            });
            (s.generation, s.res, bits)
        });
        if key != self.key || self.map.len() > HEIGHT_CACHE_MAX {
            self.map.clear();
            self.key = key;
        }
    }

    /// The displayed height at `xy`, if the terrain covers it.
    pub fn get(&mut self, backend: Option<&dyn ViewportBackend>, xy: DVec2) -> Option<f64> {
        let b = backend?;
        *self
            .map
            .entry((xy.x.to_bits(), xy.y.to_bits()))
            .or_insert_with(|| height_at(b, xy))
    }

    /// Number of cached heights.
    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

// ---------------------------------------------------------------------------------------------
// Frame context

/// What a tool sees in one frame.
pub struct ToolCx<'a> {
    pub ui: &'a Ui,
    pub response: &'a Response,
    pub map: ScreenMap,
    pub backend: Option<&'a dyn ViewportBackend>,
    pub heights: &'a mut Heights,
    pub app: &'a mut AppState,
    /// Vertical exaggeration of the displayed heights.
    pub exaggeration: f64,
    /// Height used where nothing is shown (the middle of the scene box).
    pub fallback_z: f64,
    /// The viewport takes keys this frame (pointer over it or its pane focused, no text field).
    pub keys: bool,
}

impl ToolCx<'_> {
    /// The terrain point under a screen point: a pick through the backend, else the plane at
    /// the fallback height.
    pub fn ground(&self, p: Pos2) -> Option<DVec3> {
        if let Some(hit) = self.hit(p) {
            return Some(hit);
        }
        self.map
            .on_plane(p, self.fallback_z)
            .map(|xy| xy.extend(self.fallback_z))
    }

    /// The terrain under a screen point; `None` beside it.
    pub fn hit(&self, p: Pos2) -> Option<DVec3> {
        let m = &self.map;
        picking::pick_at(self.backend?, &m.camera, m.rect, p, m.pixels_per_point).map(dv)
    }

    /// The displayed height at `xy` (fallback height where nothing is shown).
    pub fn ground_z(&self, xy: DVec2) -> f64 {
        (self.backend.and_then(|b| height_at(b, xy))).unwrap_or(self.fallback_z)
    }

    /// The displayed point of the terrain at `xy` (fallback height where nothing is shown).
    pub fn drape(&mut self, xy: DVec2) -> DVec3 {
        let z = self
            .heights
            .get(self.backend, xy)
            .unwrap_or(self.fallback_z);
        xy.extend(z)
    }

    /// The screen point of the terrain at `xy`.
    pub fn screen_of(&mut self, xy: DVec2) -> Option<Pos2> {
        let p = self.drape(xy);
        self.map.project(p)
    }

    /// The real (not exaggerated) terrain height at `xy`, if shown.
    pub fn real_height(&mut self, xy: DVec2) -> Option<f64> {
        let k = if self.exaggeration.abs() > 1e-9 {
            self.exaggeration
        } else {
            1.0
        };
        self.heights.get(self.backend, xy).map(|z| z / k)
    }

    /// The pointer position over the viewport, if any.
    pub fn hover(&self) -> Option<Pos2> {
        self.response
            .hover_pos()
            .or_else(|| self.response.interact_pointer_pos())
            .filter(|p| self.map.rect.contains(*p))
    }

    /// The press position of the current primary drag.
    pub fn press_origin(&self) -> Option<Pos2> {
        self.ui.input(|i| i.pointer.press_origin())
    }

    /// The modifiers held this frame.
    pub fn mods(&self) -> Modifiers {
        self.ui.input(|i| i.modifiers)
    }

    /// A painter clipped to the viewport.
    pub fn painter(&self) -> egui::Painter {
        self.ui.painter_at(self.map.rect)
    }

    /// World size of the document (larger side).
    pub fn world_size(&self) -> f64 {
        let r = &self.app.doc.project.world.rect;
        (r.max.x - r.min.x).max(r.max.y - r.min.y)
    }

    /// World centre.
    pub fn world_centre(&self) -> DVec2 {
        self.app.doc.project.world.rect.center()
    }

    /// Queue a transaction (a gesture when `key` is given: later ones with the same key merge
    /// into one undo step until the gesture ends).
    pub fn commit(&mut self, mut tx: Transaction, key: Option<String>) {
        if let Some(k) = key {
            tx = tx.coalescing(k);
        }
        self.app.queue(Action::Apply(tx));
    }
}

/// Grid step for snapping moves: a 1-2-5 step near 1/100 of the world size.
pub fn snap_step(world_size: f64) -> f64 {
    let raw = (world_size / 100.0).max(1e-3);
    let p = 10f64.powf(raw.log10().floor());
    let m = raw / p;
    let k = if m < 2.0 {
        1.0
    } else if m < 5.0 {
        2.0
    } else {
        5.0
    };
    k * p
}

/// `v` rounded to a multiple of `step` (unchanged for a step that is not positive).
pub fn snap(v: f64, step: f64) -> f64 {
    if step > 0.0 && step.is_finite() {
        (v / step).round() * step
    } else {
        v
    }
}

/// Distance from `p` to the segment `a`-`b` in points.
pub fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_sq();
    let t = if l2 > 0.0 {
        ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a + ab * t).distance(p)
}

/// Draw a polyline of screen points, skipping breaks (`None`).
pub fn draw_polyline(painter: &egui::Painter, pts: &[Option<Pos2>], stroke: Stroke) {
    let mut run: Vec<Pos2> = Vec::new();
    for p in pts {
        match p {
            Some(p) => run.push(*p),
            None => {
                if run.len() > 1 {
                    painter.add(egui::Shape::line(std::mem::take(&mut run), stroke));
                }
                run.clear();
            }
        }
    }
    if run.len() > 1 {
        painter.add(egui::Shape::line(run, stroke));
    }
}

/// Draw a dashed polyline (the warning pattern of over-limit road segments).
pub fn draw_dashed(painter: &egui::Painter, pts: &[Pos2], stroke: Stroke, dash: f32, gap: f32) {
    if pts.len() > 1 {
        painter.extend(egui::Shape::dashed_line(pts, stroke, dash, gap));
    }
}

/// A small text label with a dark backing.
pub fn draw_tag(ui: &Ui, painter: &egui::Painter, at: Pos2, text: &str, color: Color32) {
    let t = tokens(ui.ctx());
    let g = painter.layout_no_wrap(text.to_owned(), TextRole::Caption.font(), color);
    let r = Rect::from_min_size(at, g.size()).expand2(vec2(4.0, 2.0));
    painter.rect_filled(r, 3.0, t.card.gamma_multiply(0.9));
    painter.galley(at, g, color);
}

/// Register a viewport handle for scripts and accessibility (a 24 x 24 target at `at`).
pub fn register_handle(ui: &Ui, label: impl Into<String>, at: Pos2) {
    terrane_ui_kit::hit::HitRegistry::register(
        ui.ctx(),
        terrane_ui_kit::hit::HitEntry::new(
            label,
            terrane_ui_kit::hit::HitRole::Button,
            Rect::from_center_size(at, vec2(24.0, 24.0)),
        )
        .with_pane("viewport"),
    );
}

// ---------------------------------------------------------------------------------------------
// Targets

/// The selected node and its first parameter of a tool's kind, with the current value.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamTarget {
    pub node: NodeId,
    /// The node's label (its own, else its type's).
    pub label: String,
    pub spec: &'static ParamSpec,
    /// The current value (the default when the node has none).
    pub value: ParamValue,
    /// All parameters of the node, normalised.
    pub params: Params,
}

/// `Vec2` parameters that hold a point in world metres, as `(node type id, parameter id)`: the
/// Move tool moves them on the ground (HR10: "the point is a Vec2 parameter in world metres,
/// moved with the Move tool"). Other `Vec2` parameters (ranges, fractions of the world) are not
/// points, and the node contract has no hint that tells them apart, so the points are listed
/// here. A point is a target only while it is shown (its `visible_when` holds).
pub const WORLD_POINTS: &[(&str, &str)] = &[("water.water_bodies", "flood_point")];

/// Whether `param` of the node type `type_id` is a world point the Move tool moves.
pub fn is_world_point(type_id: &str, param: &str) -> bool {
    WORLD_POINTS
        .iter()
        .any(|(t, p)| *t == type_id && *p == param)
}

/// Whether a parameter kind is the one a tool edits.
pub fn tool_wants(tool: Tool, k: &ParamKind) -> bool {
    match tool {
        Tool::Navigate => false,
        Tool::Move => matches!(k, ParamKind::Transform2D | ParamKind::Transform3D),
        Tool::Path => matches!(k, ParamKind::Paths { .. }),
        Tool::Paint => matches!(k, ParamKind::Paint { .. }),
        Tool::Region => matches!(k, ParamKind::Region),
        Tool::Places => is_places_table(k),
    }
}

fn kind_word(tool: Tool) -> &'static str {
    match tool {
        Tool::Move => "transform or point",
        Tool::Path => "path",
        Tool::Paint => "paint",
        Tool::Region => "region",
        Tool::Places => "places",
        Tool::Navigate => "",
    }
}

/// The selected node's parameter for `tool`, or the reason there is none (the same words as the
/// toolbar's tooltip).
pub fn find_target(app: &AppState, tool: Tool) -> Result<ParamTarget, String> {
    target_of(app, tool, app.selection.primary())
}

/// [`find_target`] for a node that need not be the selected one.
pub fn target_of(app: &AppState, tool: Tool, node: Option<NodeId>) -> Result<ParamTarget, String> {
    let what = kind_word(tool);
    let Some(id) = node else {
        return Err(format!(
            "{}: select a node with a {what} parameter first.",
            tool.label()
        ));
    };
    let Some(n) = app.doc.project.graph.nodes.get(&id) else {
        return Err(format!("{}: the selected node is gone.", tool.label()));
    };
    let Some(spec) = app.registry().spec(&n.type_id) else {
        return Err(format!(
            "{}: the node type `{}` is not installed.",
            tool.label(),
            n.type_id
        ));
    };
    let label = n.label.clone().unwrap_or_else(|| spec.label.to_string());
    let params = Params::normalize(spec.params, &n.params).unwrap_or_else(|_| {
        let mut p = Params::defaults(spec.params);
        for (k, v) in n.params.iter() {
            if let Some(s) = spec.params.iter().find(|s| s.id == k)
                && let Ok(v) = s.check(v)
            {
                p.set(k, v);
            }
        }
        p
    });
    // A transform (or path, paint, region) parameter first; for Move then a shown world point.
    let point = |p: &&ParamSpec| {
        tool == Tool::Move
            && matches!(p.kind, ParamKind::Vec2 { .. })
            && is_world_point(&n.type_id, p.id)
            && p.visible_when.is_none_or(|c| c.eval(&params))
    };
    let Some(ps) = spec
        .params
        .iter()
        .find(|p| tool_wants(tool, &p.kind))
        .or_else(|| spec.params.iter().find(point))
    else {
        return Err(format!(
            "{}: {} has no {what} parameter.",
            tool.label(),
            spec.label
        ));
    };
    let value = params
        .get(ps.id)
        .cloned()
        .unwrap_or_else(|| ps.default_value());
    Ok(ParamTarget {
        node: id,
        label,
        spec: ps,
        value,
        params,
    })
}

/// A transaction that sets one parameter.
pub fn set_param(label: &str, node: NodeId, param: &str, value: ParamValue) -> Transaction {
    Transaction::new(label).with(Edit::SetParam {
        node,
        param: param.to_string(),
        value: Some(value),
    })
}

/// Remove queued actions the viewport handled itself this frame (Delete removes a knot, not the
/// node; Escape ends the tool, not the selection).
pub fn strip_queued(app: &mut AppState, drop: impl Fn(&Action) -> bool) {
    for a in app.take_queue() {
        if !drop(&a) {
            app.queue(a);
        }
    }
}

/// True for an action that deletes nodes: the Delete key itself, or the delete transaction a panel
/// earlier in the frame (graph, stack) turned it into. A tool that uses Delete strips both.
pub fn is_node_delete(a: &Action) -> bool {
    match a {
        Action::Delete => true,
        Action::Apply(tx) => tx.edits.iter().any(|e| match e {
            Edit::RemoveNode { .. } => true,
            Edit::Graph(p) => p
                .ops
                .iter()
                .any(|o| matches!(o, terrane_core::graph::GraphOp::RemoveNode { .. })),
            _ => false,
        }),
        _ => false,
    }
}

/// Navigation while a tool owns the primary button: middle drag pans, Alt + primary drag orbits,
/// Shift + middle drag orbits, the wheel zooms.
pub fn navigate_secondary(ui: &Ui, response: &Response, cam: &mut CameraState) -> NavOutcome {
    let mut out = NavOutcome::default();
    let height = response.rect.height().max(1.0);
    let mods = ui.input(|i| i.modifiers);
    if response.dragged_by(PointerButton::Middle) {
        out.interacting = true;
        let g = if mods.shift {
            Gesture::Orbit
        } else {
            Gesture::Pan
        };
        out.changed |= navigate::apply_drag(cam, g, response.drag_delta(), height);
    }
    if response.dragged_by(PointerButton::Primary) && mods.alt {
        out.interacting = true;
        out.changed |= navigate::apply_drag(cam, Gesture::Orbit, response.drag_delta(), height);
    }
    if response.drag_stopped_by(PointerButton::Middle)
        || (response.drag_stopped_by(PointerButton::Primary) && mods.alt)
    {
        out.ended = true;
    }
    if response.hovered() {
        let wheel = navigate::wheel_points(ui, height);
        if wheel != 0.0 {
            cam.zoom_scroll(f64::from(wheel));
            out.changed = true;
            out.ended = true;
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Move tool

/// A transform of either kind, as the gizmo edits it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Xf {
    D2(Transform2D),
    D3(Transform3D),
    /// A world point (`Vec2` in world metres, [`WORLD_POINTS`]) with the world centre the
    /// gizmo measures from: it only moves (no turn, no scale).
    Point {
        at: [f64; 2],
        centre: [f64; 2],
    },
}

impl Xf {
    /// From a parameter value.
    pub fn of(v: &ParamValue) -> Option<Xf> {
        match v {
            ParamValue::Transform2D(t) => Some(Xf::D2(*t)),
            ParamValue::Transform3D(t) => Some(Xf::D3(*t)),
            _ => None,
        }
    }

    /// A world point at `at` (world metres) in a world centred on `centre`.
    pub fn point(at: [f64; 2], centre: DVec2) -> Xf {
        Xf::Point {
            at,
            centre: centre.to_array(),
        }
    }

    /// The gizmo's transform of a target's value: a transform, or a world point when the
    /// value is a `Vec2` of [`WORLD_POINTS`] (`find_target` only returns such a `Vec2`).
    pub fn of_target(t: &ParamTarget, centre: DVec2) -> Option<Xf> {
        match (&t.value, &t.spec.kind) {
            (ParamValue::Vec2(a), ParamKind::Vec2 { .. }) => Some(Xf::point(*a, centre)),
            (v, _) => Xf::of(v),
        }
    }

    pub fn value(&self) -> ParamValue {
        match self {
            Xf::D2(t) => ParamValue::Transform2D(*t),
            Xf::D3(t) => ParamValue::Transform3D(*t),
            Xf::Point { at, .. } => ParamValue::Vec2(*at),
        }
    }

    /// The offset from the world centre (for a point: the point minus the centre).
    pub fn translate(&self) -> DVec3 {
        match self {
            Xf::D2(t) => DVec3::new(t.translate[0], t.translate[1], 0.0),
            Xf::D3(t) => dv(t.translate),
            Xf::Point { at, centre } => DVec3::new(at[0] - centre[0], at[1] - centre[1], 0.0),
        }
    }

    pub fn set_translate(&mut self, v: DVec3) {
        match self {
            Xf::D2(t) => t.translate = [v.x, v.y],
            Xf::D3(t) => t.translate = v.to_array(),
            Xf::Point { at, centre } => *at = [centre[0] + v.x, centre[1] + v.y],
        }
    }

    /// Turn about the vertical axis in degrees.
    pub fn angle(&self) -> f64 {
        match self {
            Xf::D2(t) => t.rotate_deg,
            Xf::D3(t) => t.rotate_deg[2],
            Xf::Point { .. } => 0.0,
        }
    }

    pub fn set_angle(&mut self, a: f64) {
        match self {
            Xf::D2(t) => t.rotate_deg = a,
            Xf::D3(t) => t.rotate_deg[2] = a,
            Xf::Point { .. } => {}
        }
    }

    pub fn scale(&self) -> DVec2 {
        match self {
            Xf::D2(t) => DVec2::from_array(t.scale),
            Xf::D3(t) => DVec2::new(t.scale[0], t.scale[1]),
            Xf::Point { .. } => DVec2::ONE,
        }
    }

    pub fn set_scale(&mut self, s: DVec2) {
        match self {
            Xf::D2(t) => t.scale = s.to_array(),
            Xf::D3(t) => {
                t.scale[0] = s.x;
                t.scale[1] = s.y;
            }
            Xf::Point { .. } => {}
        }
    }

    pub fn is_3d(&self) -> bool {
        matches!(self, Xf::D3(_))
    }

    /// A world point: it only moves.
    pub fn is_point(&self) -> bool {
        matches!(self, Xf::Point { .. })
    }

    /// The local x and y axes in the world (unit vectors turned by the angle).
    pub fn axes(&self) -> (DVec2, DVec2) {
        let a = self.angle().to_radians();
        let x = DVec2::new(a.cos(), a.sin());
        (x, x.perp())
    }

    /// Where the transform puts a world point (about the world centre `c`).
    pub fn apply(&self, c: DVec2, p: DVec2) -> DVec2 {
        let (ax, ay) = self.axes();
        let s = self.scale();
        let d = p - c;
        c + self.translate().truncate() + ax * (d.x * s.x) + ay * (d.y * s.y)
    }
}

/// A part of the gizmo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Centre square: move on the ground.
    Free,
    AxisX,
    AxisY,
    AxisZ,
    Ring,
    ScaleX,
    ScaleY,
    ScaleAll,
}

impl Part {
    pub fn label(self) -> &'static str {
        match self {
            Part::Free => "free",
            Part::AxisX => "x",
            Part::AxisY => "y",
            Part::AxisZ => "z",
            Part::Ring => "ring",
            Part::ScaleX => "scale x",
            Part::ScaleY => "scale y",
            Part::ScaleAll => "scale",
        }
    }
}

/// The screen layout of the gizmo in one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GizmoLayout {
    /// Origin on screen and in the world (draped).
    pub origin: Pos2,
    pub origin_w: DVec3,
    /// World length of an axis.
    pub len: f64,
    pub x_end: Pos2,
    pub y_end: Pos2,
    pub z_end: Option<Pos2>,
    /// Ring points (screen).
    pub ring: [Pos2; 48],
}

/// The new transform for a drag of `part` from `start` (screen) to `now`.
/// `on_plane(p)` maps a screen point onto the gizmo's ground plane.
#[allow(clippy::too_many_arguments)]
pub fn drag_transform(
    part: Part,
    start_xf: &Xf,
    layout: &GizmoLayout,
    start: Pos2,
    now: Pos2,
    on_plane: &dyn Fn(Pos2) -> Option<DVec2>,
    exaggeration: f64,
    snap_on: bool,
    step: f64,
) -> Xf {
    let mut xf = *start_xf;
    let d = now - start;
    let along = |end: Pos2| -> f64 {
        let a = end - layout.origin;
        let l2 = f64::from(a.length_sq());
        if l2 < 1e-6 {
            0.0
        } else {
            f64::from(d.dot(a)) / l2
        }
    };
    let t0 = start_xf.translate();
    let (ax, ay) = start_xf.axes();
    match part {
        Part::Free => {
            if let (Some(a), Some(b)) = (on_plane(start), on_plane(now)) {
                let mut t = t0 + (b - a).extend(0.0);
                if snap_on {
                    t.x = snap(t.x, step);
                    t.y = snap(t.y, step);
                }
                xf.set_translate(t);
            }
        }
        Part::AxisX | Part::AxisY => {
            let (end, dir) = if part == Part::AxisX {
                (layout.x_end, ax)
            } else {
                (layout.y_end, ay)
            };
            let mut m = along(end) * layout.len;
            if snap_on {
                m = snap(m, step);
            }
            xf.set_translate(t0 + (dir * m).extend(0.0));
        }
        Part::AxisZ => {
            if let Some(end) = layout.z_end {
                let k = if exaggeration.abs() > 1e-9 {
                    exaggeration
                } else {
                    1.0
                };
                let mut m = along(end) * layout.len / k;
                if snap_on {
                    m = snap(m, step);
                }
                xf.set_translate(t0 + DVec3::Z * m);
            }
        }
        Part::Ring => {
            let o = layout.origin_w.truncate();
            if let (Some(a), Some(b)) = (on_plane(start), on_plane(now)) {
                let (va, vb) = (a - o, b - o);
                if va.length() > 1e-9 && vb.length() > 1e-9 {
                    let mut ang = start_xf.angle() + va.angle_to(vb).to_degrees();
                    if snap_on {
                        ang = snap(ang, SNAP_DEG);
                    }
                    xf.set_angle(ang);
                }
            }
        }
        Part::ScaleX | Part::ScaleY | Part::ScaleAll => {
            let s0 = start_xf.scale();
            let f = |k: f64| {
                let mut v = (k).max(0.01);
                if snap_on {
                    v = snap(v, SNAP_SCALE).max(SNAP_SCALE);
                }
                v
            };
            let s = match part {
                Part::ScaleX => DVec2::new(f(s0.x * (1.0 + along(layout.x_end))), s0.y),
                Part::ScaleY => DVec2::new(s0.x, f(s0.y * (1.0 + along(layout.y_end)))),
                _ => {
                    let k = 1.0 + f64::from(d.x - d.y) / f64::from(GIZMO_PT);
                    DVec2::new(f(s0.x * k), f(s0.y * k))
                }
            };
            xf.set_scale(s);
        }
    }
    xf
}

/// Which part of the gizmo is under `p` in `mode`.
pub fn hit_part(layout: &GizmoLayout, mode: MoveMode, p: Pos2) -> Option<Part> {
    let near = |a: Pos2| a.distance(p) <= GRAB_PT;
    match mode {
        MoveMode::Translate => {
            if near(layout.origin) {
                return Some(Part::Free);
            }
            if let Some(z) = layout.z_end
                && seg_dist(p, layout.origin, z) <= GRAB_PT * 0.75
            {
                return Some(Part::AxisZ);
            }
            if seg_dist(p, layout.origin, layout.x_end) <= GRAB_PT * 0.75 {
                return Some(Part::AxisX);
            }
            if seg_dist(p, layout.origin, layout.y_end) <= GRAB_PT * 0.75 {
                return Some(Part::AxisY);
            }
            None
        }
        MoveMode::Rotate => {
            let r = &layout.ring;
            (0..r.len())
                .any(|i| seg_dist(p, r[i], r[(i + 1) % r.len()]) <= GRAB_PT * 0.75)
                .then_some(Part::Ring)
        }
        MoveMode::Scale => {
            if near(layout.origin) {
                Some(Part::ScaleAll)
            } else if near(layout.x_end) || seg_dist(p, layout.origin, layout.x_end) <= 4.0 {
                Some(Part::ScaleX)
            } else if near(layout.y_end) || seg_dist(p, layout.origin, layout.y_end) <= 4.0 {
                Some(Part::ScaleY)
            } else {
                None
            }
        }
    }
}

#[derive(Clone, Debug)]
struct MoveDrag {
    part: Part,
    node: NodeId,
    param: &'static str,
    start_xf: Xf,
    layout: GizmoLayout,
    start: Pos2,
}

/// The Move tool.
#[derive(Debug, Default)]
pub struct MoveTool {
    /// Snap moves, angles and scales.
    pub snap: bool,
    drag: Option<MoveDrag>,
    hover: Option<Part>,
    /// The bar's mode control (applied after the bar).
    mode_pick: Option<MoveMode>,
    mode_shown: MoveMode,
    reset: bool,
    last: Option<(NodeId, Xf)>,
    message: Option<String>,
}

impl MoveTool {
    fn layout(cx: &mut ToolCx<'_>, xf: &Xf) -> Option<GizmoLayout> {
        let c = cx.world_centre();
        let o_xy = c + xf.translate().truncate();
        let origin_w = cx.drape(o_xy);
        let origin = cx.map.project(origin_w)?;
        let len = cx.map.metres_per_point(origin_w) * f64::from(GIZMO_PT);
        let (ax, ay) = xf.axes();
        let x_end = cx.map.project(origin_w + (ax * len).extend(0.0))?;
        let y_end = cx.map.project(origin_w + (ay * len).extend(0.0))?;
        let z_end = if xf.is_3d() {
            cx.map.project(origin_w + DVec3::Z * len)
        } else {
            None
        };
        let mut ring = [origin; 48];
        for (i, r) in ring.iter_mut().enumerate() {
            let a = i as f64 / 48.0 * std::f64::consts::TAU;
            if let Some(p) = cx
                .map
                .project(origin_w + DVec3::new(a.cos() * len, a.sin() * len, 0.0))
            {
                *r = p;
            }
        }
        Some(GizmoLayout {
            origin,
            origin_w,
            len,
            x_end,
            y_end,
            z_end,
            ring,
        })
    }

    /// One frame: input, then the overlay.
    pub fn frame(&mut self, cx: &mut ToolCx<'_>) {
        self.mode_shown = cx.app.ui.move_mode;
        let target = match find_target(cx.app, Tool::Move) {
            Ok(t) => t,
            Err(e) => {
                self.message = Some(e);
                self.drag = None;
                self.last = None;
                return;
            }
        };
        self.message = None;
        let Some(xf) = Xf::of_target(&target, cx.world_centre()) else {
            return;
        };
        self.last = Some((target.node, xf));
        // a point only moves: Rotate and Scale show the move gizmo for it
        let mode = if xf.is_point() {
            MoveMode::Translate
        } else {
            cx.app.ui.move_mode
        };
        let Some(layout) = Self::layout(cx, &xf) else {
            return;
        };
        let snap_on = self.snap || cx.mods().ctrl || cx.mods().command;
        let step = snap_step(cx.world_size());
        self.hover = cx.hover().and_then(|p| hit_part(&layout, mode, p));
        let r = cx.response;
        if r.drag_started_by(PointerButton::Primary) && !cx.mods().alt {
            let start = cx.press_origin().unwrap_or(layout.origin);
            if let Some(part) = hit_part(&layout, mode, start) {
                self.drag = Some(MoveDrag {
                    part,
                    node: target.node,
                    param: target.spec.id,
                    start_xf: xf,
                    layout,
                    start,
                });
            }
        }
        if let Some(d) = self.drag.clone() {
            if let Some(now) = r.interact_pointer_pos()
                && r.dragged_by(PointerButton::Primary)
            {
                let z = d.layout.origin_w.z;
                let map = cx.map;
                let plane = move |p: Pos2| map.on_plane(p, z);
                let nx = drag_transform(
                    d.part,
                    &d.start_xf,
                    &d.layout,
                    d.start,
                    now,
                    &plane,
                    cx.exaggeration,
                    snap_on,
                    step,
                );
                if nx != xf {
                    let label = match d.part {
                        Part::Ring => "Rotate",
                        Part::ScaleX | Part::ScaleY | Part::ScaleAll => "Scale",
                        _ => "Move",
                    };
                    cx.commit(
                        set_param(label, d.node, d.param, nx.value()),
                        Some(format!("move/{}/{}", d.node.0, d.param)),
                    );
                }
            }
            if r.drag_stopped_by(PointerButton::Primary) || !cx.ui.input(|i| i.pointer.any_down()) {
                self.drag = None;
                cx.app.queue(Action::EndGesture);
            }
        }
        self.draw(cx, &layout, &xf, mode);
    }

    fn draw(&self, cx: &mut ToolCx<'_>, l: &GizmoLayout, xf: &Xf, mode: MoveMode) {
        let t = tokens(cx.ui.ctx());
        let painter = cx.painter();
        let active = self.drag.as_ref().map(|d| d.part).or(self.hover);
        let w = |p: Part| if active == Some(p) { 3.0 } else { 2.0 };
        let col = |p: Part, c: Color32| if active == Some(p) { Color32::WHITE } else { c };
        let red = t.error;
        let green = t.ok;
        let blue = Color32::from_rgb(0x4A, 0xA8, 0xE8);
        if xf.is_point() {
            self.draw_point(cx, l, xf);
            return;
        }
        // the placed world square
        let c = cx.world_centre();
        let wr = cx.app.doc.project.world.rect;
        let corners = [
            DVec2::new(wr.min.x, wr.min.y),
            DVec2::new(wr.max.x, wr.min.y),
            DVec2::new(wr.max.x, wr.max.y),
            DVec2::new(wr.min.x, wr.max.y),
        ];
        let mut outline = Vec::new();
        for i in 0..4 {
            let (a, b) = (corners[i], corners[(i + 1) % 4]);
            for k in 0..16 {
                let p = xf.apply(c, a.lerp(b, k as f64 / 16.0));
                outline.push(cx.screen_of(p));
            }
        }
        outline.push(outline.first().copied().flatten());
        draw_polyline(
            &painter,
            &outline,
            Stroke::new(1.5, t.accent.gamma_multiply(0.8)),
        );
        match mode {
            MoveMode::Translate => {
                painter.line_segment(
                    [l.origin, l.x_end],
                    Stroke::new(w(Part::AxisX), col(Part::AxisX, red)),
                );
                painter.line_segment(
                    [l.origin, l.y_end],
                    Stroke::new(w(Part::AxisY), col(Part::AxisY, green)),
                );
                arrow_head(&painter, l.origin, l.x_end, col(Part::AxisX, red));
                arrow_head(&painter, l.origin, l.y_end, col(Part::AxisY, green));
                if let Some(z) = l.z_end {
                    painter.line_segment(
                        [l.origin, z],
                        Stroke::new(w(Part::AxisZ), col(Part::AxisZ, blue)),
                    );
                    arrow_head(&painter, l.origin, z, col(Part::AxisZ, blue));
                }
                let sq = Rect::from_center_size(l.origin, vec2(12.0, 12.0));
                painter.rect(
                    sq,
                    2.0,
                    col(Part::Free, t.accent).gamma_multiply(0.6),
                    Stroke::new(1.5, col(Part::Free, t.accent)),
                    egui::StrokeKind::Middle,
                );
            }
            MoveMode::Rotate => {
                let mut pts: Vec<Pos2> = l.ring.to_vec();
                pts.push(l.ring[0]);
                painter.add(egui::Shape::line(
                    pts,
                    Stroke::new(w(Part::Ring), col(Part::Ring, t.accent)),
                ));
                painter.line_segment([l.origin, l.x_end], Stroke::new(1.0, red));
                painter.circle_filled(l.origin, 3.0, t.accent);
            }
            MoveMode::Scale => {
                painter.line_segment(
                    [l.origin, l.x_end],
                    Stroke::new(w(Part::ScaleX), col(Part::ScaleX, red)),
                );
                painter.line_segment(
                    [l.origin, l.y_end],
                    Stroke::new(w(Part::ScaleY), col(Part::ScaleY, green)),
                );
                for (p, part, c) in [
                    (l.x_end, Part::ScaleX, red),
                    (l.y_end, Part::ScaleY, green),
                    (l.origin, Part::ScaleAll, t.accent),
                ] {
                    painter.rect_filled(
                        Rect::from_center_size(p, vec2(10.0, 10.0)),
                        1.0,
                        col(part, c),
                    );
                }
            }
        }
        let reg = |label: &str, at: Pos2| {
            if cx.map.rect.contains(at) {
                register_handle(cx.ui, label, at);
            }
        };
        match mode {
            MoveMode::Translate => {
                reg("Gizmo centre", l.origin);
                reg("Gizmo X", l.origin + (l.x_end - l.origin) * 0.8);
                reg("Gizmo Y", l.origin + (l.y_end - l.origin) * 0.8);
                if let Some(z) = l.z_end {
                    reg("Gizmo Z", l.origin + (z - l.origin) * 0.8);
                }
            }
            MoveMode::Rotate => reg("Gizmo ring", l.ring[0]),
            MoveMode::Scale => {
                reg("Gizmo scale", l.origin);
                reg("Gizmo scale X", l.x_end);
                reg("Gizmo scale Y", l.y_end);
            }
        }
        let tr = xf.translate();
        let s = xf.scale();
        let text = format!(
            "{} m, {} m \u{b7} {:.1}\u{b0} \u{b7} {:.2} x {:.2}",
            fmt_m(tr.x),
            fmt_m(tr.y),
            xf.angle(),
            s.x,
            s.y
        );
        draw_tag(cx.ui, &painter, l.origin + vec2(14.0, 10.0), &text, t.text);
    }

    /// The gizmo of a world point: the two move axes, the centre square, a ring on the ground
    /// and a tag with the point in world metres.
    fn draw_point(&self, cx: &mut ToolCx<'_>, l: &GizmoLayout, xf: &Xf) {
        let t = tokens(cx.ui.ctx());
        let painter = cx.painter();
        let active = self.drag.as_ref().map(|d| d.part).or(self.hover);
        let w = |p: Part| if active == Some(p) { 3.0 } else { 2.0 };
        let col = |p: Part, c: Color32| if active == Some(p) { Color32::WHITE } else { c };
        let mut ring: Vec<Pos2> = l
            .ring
            .iter()
            .map(|p| l.origin + (*p - l.origin) * 0.2)
            .collect();
        ring.push(ring[0]);
        painter.add(egui::Shape::line(
            ring,
            Stroke::new(1.5, t.accent.gamma_multiply(0.8)),
        ));
        painter.line_segment(
            [l.origin, l.x_end],
            Stroke::new(w(Part::AxisX), col(Part::AxisX, t.error)),
        );
        painter.line_segment(
            [l.origin, l.y_end],
            Stroke::new(w(Part::AxisY), col(Part::AxisY, t.ok)),
        );
        arrow_head(&painter, l.origin, l.x_end, col(Part::AxisX, t.error));
        arrow_head(&painter, l.origin, l.y_end, col(Part::AxisY, t.ok));
        let sq = Rect::from_center_size(l.origin, vec2(12.0, 12.0));
        painter.rect(
            sq,
            2.0,
            col(Part::Free, t.accent).gamma_multiply(0.6),
            Stroke::new(1.5, col(Part::Free, t.accent)),
            egui::StrokeKind::Middle,
        );
        for (label, at) in [
            ("Gizmo centre", l.origin),
            ("Gizmo X", l.origin + (l.x_end - l.origin) * 0.8),
            ("Gizmo Y", l.origin + (l.y_end - l.origin) * 0.8),
        ] {
            if cx.map.rect.contains(at) {
                register_handle(cx.ui, label, at);
            }
        }
        if let Xf::Point { at, .. } = xf {
            let text = format!("{} m, {} m", fmt_m(at[0]), fmt_m(at[1]));
            draw_tag(cx.ui, &painter, l.origin + vec2(14.0, 10.0), &text, t.text);
        }
    }

    /// Apply the bar's choices.
    pub fn after_bar(&mut self, app: &mut AppState) {
        if let Some(m) = self.mode_pick.take() {
            app.ui.move_mode = m;
        }
        if std::mem::take(&mut self.reset)
            && let Ok(t) = find_target(app, Tool::Move)
        {
            let v = match t.value {
                ParamValue::Transform3D(_) => ParamValue::Transform3D(Transform3D::default()),
                ParamValue::Vec2(_) => t.spec.default_value(),
                _ => ParamValue::Transform2D(Transform2D::default()),
            };
            app.queue(Action::Apply(set_param(
                "Reset transform",
                t.node,
                t.spec.id,
                v,
            )));
        }
    }

    pub fn probe(&self) -> Value {
        let (node, xf) = match &self.last {
            Some((n, x)) => (Some(n.0), Some(*x)),
            None => (None, None),
        };
        json!({
            "node": node,
            "mode": format!("{:?}", self.mode_shown).to_lowercase(),
            "translate": xf.map(|x| x.translate().to_array()),
            "point": xf.and_then(|x| match x {
                Xf::Point { at, .. } => Some(at),
                _ => None,
            }),
            "rotate": xf.map(|x| x.angle()),
            "scale": xf.map(|x| x.scale().to_array()),
            "dragging": self.drag.as_ref().map(|d| d.part.label()),
            "hover": self.hover.map(Part::label),
            "snap": self.snap,
            "message": self.message,
        })
    }
}

/// A metres value with thousands separators.
pub fn fmt_m(v: f64) -> String {
    let r = v.round();
    if r.abs() < 1e15 {
        crate::overlay::thousands(r)
    } else {
        format!("{v:.0}")
    }
}

fn arrow_head(painter: &egui::Painter, from: Pos2, to: Pos2, c: Color32) {
    let d = to - from;
    if d.length() < 1.0 {
        return;
    }
    let u = d.normalized();
    let n = vec2(-u.y, u.x);
    painter.add(egui::Shape::convex_polygon(
        vec![to + u * 6.0, to - u * 4.0 + n * 5.0, to - u * 4.0 - n * 5.0],
        c,
        Stroke::NONE,
    ));
}

impl ToolOptions for MoveTool {
    fn title(&self) -> &str {
        "Move"
    }
    fn ui(&mut self, ui: &mut Ui) {
        if let Some(m) = &self.message {
            controls::label(ui, TextRole::Body.rich(m));
            return;
        }
        let modes = ["Move", "Rotate", "Scale"];
        let mut i = match self.mode_shown {
            MoveMode::Translate => 0,
            MoveMode::Rotate => 1,
            MoveMode::Scale => 2,
        };
        if ui
            .add(Segmented::new("Move mode", &mut i, &modes))
            .changed()
        {
            self.mode_pick = Some(match i {
                1 => MoveMode::Rotate,
                2 => MoveMode::Scale,
                _ => MoveMode::Translate,
            });
        }
        ui.add_space(8.0);
        controls::checkbox(ui, &mut self.snap, "Snap");
        ui.add_space(8.0);
        if ui
            .add(terrane_ui_kit::theme::controls::Button::new("Reset").dense(true))
            .clicked()
        {
            self.reset = true;
        }
        ui.add_space(8.0);
        let hint = match self.mode_shown {
            MoveMode::Translate => "Drag an arrow or the centre \u{b7} Ctrl snaps",
            MoveMode::Rotate => "Drag the ring \u{b7} Ctrl snaps to 15\u{b0}",
            MoveMode::Scale => "Drag a handle; the centre scales both",
        };
        controls::label(
            ui,
            TextRole::Caption
                .rich(hint)
                .color(tokens(ui.ctx()).text_secondary),
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Tool host

/// What the host did with the pointer this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostFrame {
    /// A tool owns the primary button (Navigate only gets the middle button, Alt and the wheel).
    pub claims_primary: bool,
}

/// The tools of the viewport and the Variations sheet.
#[derive(Default)]
pub struct ToolHost {
    pub move_tool: MoveTool,
    pub path: PathTool,
    pub paint: PaintTool,
    pub region: RegionTool,
    pub places: PlacesTool,
    pub reference: ReferenceOverlay,
    pub variations: VariationsSheet,
    pub heights: Heights,
    tool: Tool,
}

impl ToolHost {
    /// Handle a forwarded action; `false` when it is not a tool action.
    pub fn handle_action(&mut self, a: &Action, app: &mut AppState) -> bool {
        match a {
            Action::Tool(t) => {
                self.enter(*t, app);
                true
            }
            Action::MoveMode(m) => {
                if self.enter(Tool::Move, app) {
                    app.ui.move_mode = *m;
                }
                true
            }
            Action::ReferenceOverlay => {
                self.reference.toggle();
                true
            }
            Action::Variations => {
                self.variations.open(app);
                true
            }
            _ => false,
        }
    }

    /// Switch to `tool` when the selected node has a parameter for it; else a toast says why.
    pub fn enter(&mut self, tool: Tool, app: &mut AppState) -> bool {
        if tool == Tool::Navigate {
            app.ui.tool = Tool::Navigate;
            return true;
        }
        match find_target(app, tool) {
            Ok(_) => {
                app.ui.tool = tool;
                true
            }
            Err(e) => {
                app.toast(Status::Warning, e);
                false
            }
        }
    }

    /// The active tool's frame: input and overlay. Call after the image is painted.
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        ui: &Ui,
        response: &Response,
        map: ScreenMap,
        backend: Option<&dyn ViewportBackend>,
        app: &mut AppState,
        view: &mut ViewOptions,
        bounds: Bounds,
        keys: bool,
    ) {
        self.heights.sync(backend);
        let tool = app.ui.tool;
        if tool != self.tool {
            self.path.reset();
            self.paint.reset();
            self.region.reset();
            self.places.reset();
            self.tool = tool;
        }
        self.places.check_pending(app);
        let mut cx = ToolCx {
            ui,
            response,
            map,
            backend,
            heights: &mut self.heights,
            app,
            exaggeration: view.exaggeration,
            fallback_z: bounds.center()[2],
            keys,
        };
        // the reference image lies under every tool's overlay
        self.reference.frame(&mut cx, view, tool == Tool::Navigate);
        match tool {
            Tool::Navigate => {}
            Tool::Move => self.move_tool.frame(&mut cx),
            Tool::Path => self.path.frame(&mut cx),
            Tool::Paint => self.paint.frame(&mut cx),
            Tool::Region => self.region.frame(&mut cx),
            Tool::Places => self.places.frame(&mut cx),
        }
    }

    /// Runs `f` with the tool Places and the context of this frame, also when another tool is on.
    #[allow(clippy::too_many_arguments)]
    pub fn with_cx<R>(
        &mut self,
        ui: &Ui,
        response: &Response,
        map: ScreenMap,
        backend: Option<&dyn ViewportBackend>,
        app: &mut AppState,
        view: &ViewOptions,
        bounds: Bounds,
        f: impl FnOnce(&mut PlacesTool, &mut ToolCx<'_>) -> R,
    ) -> R {
        let mut cx = ToolCx {
            ui,
            response,
            map,
            backend,
            heights: &mut self.heights,
            app,
            exaggeration: view.exaggeration,
            fallback_z: bounds.center()[2],
            keys: false,
        };
        f(&mut self.places, &mut cx)
    }

    /// Whether the active tool owns the primary button this frame (decided before navigation).
    pub fn claims_primary(&self, app: &AppState, ui: &Ui) -> bool {
        let alt = ui.input(|i| i.modifiers.alt);
        if alt {
            return false;
        }
        match app.ui.tool {
            Tool::Navigate => self.reference.claims_primary(app),
            _ => true,
        }
    }

    /// The active tool's options for the bar.
    pub fn options(&mut self, tool: Tool) -> Option<&mut dyn ToolOptions> {
        match tool {
            Tool::Navigate => None,
            Tool::Move => Some(&mut self.move_tool),
            Tool::Path => Some(&mut self.path),
            Tool::Paint => Some(&mut self.paint),
            Tool::Region => Some(&mut self.region),
            Tool::Places => Some(&mut self.places),
        }
    }

    /// Apply what the bar asked for (buttons, mode changes).
    pub fn after_bar(&mut self, app: &mut AppState) {
        self.move_tool.after_bar(app);
        self.path.after_bar(app);
        self.paint.after_bar(app);
        self.region.after_bar(app);
    }

    /// The Escape key with the pointer over the viewport: the tool deselects first. `true` when
    /// the tool used it (the bar must not end the tool).
    pub fn escape(&mut self, app: &AppState) -> bool {
        match app.ui.tool {
            Tool::Path => self.path.escape(),
            Tool::Places => self.places.escape(),
            _ => false,
        }
    }

    /// Where [`ToolHost::cards`] draws its cards in the viewport `rect`.
    pub fn card_rects(&self, rect: Rect) -> Vec<Rect> {
        let path = (self.tool == Tool::Path)
            .then(|| self.path.card_rect(rect))
            .flatten();
        let place = (self.tool == Tool::Places)
            .then(|| self.places.card_rect(rect))
            .flatten();
        self.reference
            .card_rect(rect)
            .into_iter()
            .chain(path)
            .chain(place)
            .collect()
    }

    /// Draw the floating cards and sheets (reference card, Variations sheet).
    pub fn cards(&mut self, ui: &mut Ui, rect: Rect, app: &mut AppState, view: &mut ViewOptions) {
        self.reference.card(ui, rect, app, view);
        if self.tool == Tool::Path {
            self.path.card(ui, rect);
        }
        if self.tool == Tool::Places {
            self.places.card(ui, rect, app);
        }
        self.variations.show(ui.ctx(), app);
    }

    /// What scripts read under `/panels/viewport/tool` and `/panels/viewport/variations`.
    pub fn probe(&self, app: &AppState) -> (Value, Value) {
        let tool = app.ui.tool;
        let detail = match tool {
            Tool::Navigate => Value::Null,
            Tool::Move => self.move_tool.probe(),
            Tool::Path => self.path.probe(),
            Tool::Paint => self.paint.probe(),
            Tool::Region => self.region.probe(),
            Tool::Places => self.places.probe(),
        };
        (
            json!({
                "name": tool.label(),
                "detail": detail,
                "reference": self.reference.probe(app),
                "heights_cached": self.heights.len(),
            }),
            self.variations.probe(),
        )
    }
}

/// Whether the viewport takes single-key input this frame.
pub fn viewport_keys(ui: &Ui, hovered: bool, app: &AppState) -> bool {
    let focused = PANES.get(app.ui.pane) == Some(&"viewport");
    (hovered || focused) && !ui.ctx().egui_wants_keyboard_input()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{BackendStatus, FrameRequest, ViewportImage};
    use egui::pos2;

    fn map(proj: Projection) -> ScreenMap {
        let mut c = CameraState::isometric(Bounds::default_world(), 1.6);
        c.projection = proj;
        c.azimuth_deg = 120.0;
        c.elevation_deg = 50.0;
        c.frame(Bounds::default_world(), 1.6);
        ScreenMap::new(
            c,
            Rect::from_min_size(pos2(10.0, 20.0), vec2(800.0, 500.0)),
            1.0,
        )
    }

    #[test]
    fn projection_and_rays_agree_in_both_projections() {
        for proj in [Projection::Orthographic, Projection::Perspective] {
            let m = map(proj);
            for p in [
                DVec3::new(100.0, 200.0, 30.0),
                DVec3::new(9000.0, 5000.0, 1500.0),
                DVec3::new(8192.0, 8192.0, 0.0),
            ] {
                let s = m.project(p).expect("on screen");
                let (o, d) = m.ray(s);
                // the point lies on the ray
                let t = (p - o).dot(d);
                let q = o + d * t;
                assert!(
                    q.distance(p) < 1e-3 * p.length().max(1.0),
                    "{proj:?} {p} {q}"
                );
                let xy = m.on_plane(s, p.z).expect("plane");
                assert!(xy.distance(p.truncate()) < 1e-2, "{xy} {p}");
            }
            let c = dv(m.camera.pivot);
            let sc = m.project(c).expect("pivot");
            assert!(sc.distance(m.rect.center()) < 1e-3);
            assert!(m.metres_per_point(c) > 0.0);
        }
        // behind the eye in perspective
        let m = map(Projection::Perspective);
        let behind = dv(m.camera.eye()) - dv(m.camera.forward()) * 10.0;
        assert_eq!(m.project(behind), None);
    }

    #[test]
    fn snapping_steps() {
        assert_eq!(snap_step(16_384.0), 100.0);
        assert_eq!(snap_step(1000.0), 10.0);
        assert_eq!(snap_step(30_000.0), 200.0);
        assert_eq!(snap_step(60_000.0), 500.0);
        assert_eq!(snap(123.0, 50.0), 100.0);
        assert_eq!(snap(126.0, 50.0), 150.0);
        assert_eq!(snap(7.0, 0.0), 7.0);
        assert_eq!(
            seg_dist(pos2(5.0, 5.0), pos2(0.0, 0.0), pos2(10.0, 0.0)),
            5.0
        );
        assert_eq!(
            seg_dist(pos2(-3.0, 4.0), pos2(0.0, 0.0), pos2(10.0, 0.0)),
            5.0
        );
    }

    #[test]
    fn transforms_turn_and_scale_about_the_centre() {
        let xf = Xf::D2(Transform2D {
            translate: [100.0, -50.0],
            rotate_deg: 90.0,
            scale: [2.0, 1.0],
        });
        let c = DVec2::new(1000.0, 1000.0);
        let p = xf.apply(c, DVec2::new(1010.0, 1000.0));
        assert!((p - DVec2::new(1100.0, 970.0)).length() < 1e-9, "{p}");
        assert_eq!(xf.apply(c, c), c + DVec2::new(100.0, -50.0));
        let mut x3 = Xf::D3(Transform3D::default());
        x3.set_translate(DVec3::new(1.0, 2.0, 3.0));
        x3.set_angle(30.0);
        x3.set_scale(DVec2::new(2.0, 3.0));
        match x3.value() {
            ParamValue::Transform3D(t) => {
                assert_eq!(t.translate, [1.0, 2.0, 3.0]);
                assert_eq!(t.rotate_deg, [0.0, 0.0, 30.0]);
                assert_eq!(t.scale, [2.0, 3.0, 1.0]);
            }
            v => panic!("{v:?}"),
        }
        assert_eq!(Xf::of(&ParamValue::Float(1.0)), None);
    }

    fn layout() -> GizmoLayout {
        let o = pos2(100.0, 100.0);
        let mut ring = [o; 48];
        for (i, r) in ring.iter_mut().enumerate() {
            let a = i as f32 / 48.0 * std::f32::consts::TAU;
            *r = o + vec2(a.cos() * 80.0, -a.sin() * 80.0);
        }
        GizmoLayout {
            origin: o,
            origin_w: DVec3::new(0.0, 0.0, 0.0),
            len: 80.0,
            x_end: pos2(180.0, 100.0),
            y_end: pos2(100.0, 20.0),
            z_end: None,
            ring,
        }
    }

    /// A top view: one point per metre, y up.
    fn plane(p: Pos2) -> Option<DVec2> {
        Some(DVec2::new(f64::from(p.x - 100.0), f64::from(100.0 - p.y)))
    }

    #[test]
    fn gizmo_parts_are_hit_and_dragged() {
        let l = layout();
        assert_eq!(
            hit_part(&l, MoveMode::Translate, pos2(101.0, 99.0)),
            Some(Part::Free)
        );
        assert_eq!(
            hit_part(&l, MoveMode::Translate, pos2(150.0, 102.0)),
            Some(Part::AxisX)
        );
        assert_eq!(
            hit_part(&l, MoveMode::Translate, pos2(98.0, 50.0)),
            Some(Part::AxisY)
        );
        assert_eq!(hit_part(&l, MoveMode::Translate, pos2(150.0, 150.0)), None);
        assert_eq!(
            hit_part(&l, MoveMode::Rotate, pos2(100.0, 21.0)),
            Some(Part::Ring)
        );
        assert_eq!(
            hit_part(&l, MoveMode::Scale, pos2(180.0, 100.0)),
            Some(Part::ScaleX)
        );
        let x0 = Xf::D2(Transform2D::default());
        let a = pos2(140.0, 100.0);
        let moved = drag_transform(
            Part::AxisX,
            &x0,
            &l,
            a,
            a + vec2(40.0, 7.0),
            &plane,
            1.0,
            false,
            100.0,
        );
        assert_eq!(moved.translate(), DVec3::new(40.0, 0.0, 0.0));
        let snapped = drag_transform(
            Part::AxisX,
            &x0,
            &l,
            a,
            a + vec2(40.0, 0.0),
            &plane,
            1.0,
            true,
            100.0,
        );
        assert_eq!(snapped.translate(), DVec3::ZERO);
        let free = drag_transform(
            Part::Free,
            &x0,
            &l,
            pos2(100.0, 100.0),
            pos2(130.0, 80.0),
            &plane,
            1.0,
            false,
            1.0,
        );
        assert_eq!(free.translate(), DVec3::new(30.0, 20.0, 0.0));
        // a quarter turn counter-clockwise
        let turned = drag_transform(
            Part::Ring,
            &x0,
            &l,
            pos2(180.0, 100.0),
            pos2(100.0, 20.0),
            &plane,
            1.0,
            false,
            1.0,
        );
        assert!((turned.angle() - 90.0).abs() < 1e-9, "{}", turned.angle());
        let snapped = drag_transform(
            Part::Ring,
            &x0,
            &l,
            pos2(180.0, 100.0),
            pos2(180.0, 90.0),
            &plane,
            1.0,
            true,
            1.0,
        );
        assert_eq!(snapped.angle(), 0.0);
        let scaled = drag_transform(
            Part::ScaleX,
            &x0,
            &l,
            pos2(180.0, 100.0),
            pos2(260.0, 100.0),
            &plane,
            1.0,
            false,
            1.0,
        );
        assert_eq!(scaled.scale(), DVec2::new(2.0, 1.0));
        let shrunk = drag_transform(
            Part::ScaleAll,
            &x0,
            &l,
            pos2(100.0, 100.0),
            pos2(0.0, 300.0),
            &plane,
            1.0,
            false,
            1.0,
        );
        assert_eq!(shrunk.scale(), DVec2::splat(0.01));
    }

    struct Flat(f64);
    impl ViewportBackend for Flat {
        fn update(&mut self, _a: &mut AppState, _v: &ViewOptions) {}
        fn render(&mut self, _r: &FrameRequest) -> Option<ViewportImage> {
            None
        }
        fn scene_bounds(&self) -> Option<Bounds> {
            Some(Bounds::default_world())
        }
        fn pick(&self, c: &CameraState, _s: [u32; 2], _px: [f32; 2]) -> Option<[f64; 3]> {
            Some([c.pivot[0], c.pivot[1], self.0 + c.pivot[0] * 0.01])
        }
        fn status(&self) -> BackendStatus {
            BackendStatus::default()
        }
    }

    #[test]
    fn heights_come_from_a_top_pick_and_are_cached() {
        let b = Flat(5.0);
        assert_eq!(height_at(&b, DVec2::new(100.0, 3.0)), Some(6.0));
        let mut h = Heights::default();
        h.sync(Some(&b));
        assert_eq!(h.get(Some(&b), DVec2::new(200.0, 0.0)), Some(7.0));
        assert_eq!(h.len(), 1);
        assert_eq!(h.get(None, DVec2::ZERO), None);
        h.sync(None);
        assert!(h.is_empty());
    }

    #[test]
    fn targets_need_a_selected_node_with_the_kind() {
        let app = AppState::default();
        let e = find_target(&app, Tool::Path).unwrap_err();
        assert!(e.contains("select a node with a path parameter"), "{e}");
        assert!(tool_wants(
            Tool::Paint,
            &ParamKind::Paint {
                kind: terrane_core::field::FieldKind::Mask
            }
        ));
        assert!(!tool_wants(Tool::Navigate, &ParamKind::Region));
        assert!(tool_wants(Tool::Region, &ParamKind::Region));
        assert!(tool_wants(Tool::Move, &ParamKind::Transform3D));
        assert!(!tool_wants(
            Tool::Move,
            &ParamKind::Vec2 { default: [0.0; 2] }
        ));
        assert_eq!(fmt_m(12_345.4), "12,345");
    }

    /// Every listed world point is a `Vec2` parameter of a registered node, in world metres.
    #[test]
    fn world_points_are_vec2_parameters_in_metres() {
        let mut r = terrane_core::registry::Registry::new();
        terrane_pack_water::register(&mut r);
        for (ty, id) in WORLD_POINTS {
            let spec = r.spec(ty).unwrap_or_else(|| panic!("{ty} not registered"));
            let p = spec.params.iter().find(|p| p.id == *id).expect("param");
            assert!(matches!(p.kind, ParamKind::Vec2 { .. }), "{ty}.{id}");
            assert!(p.help.contains("world metres"), "{ty}.{id}: {}", p.help);
        }
        assert!(is_world_point("water.water_bodies", "flood_point"));
        assert!(!is_world_point("surface.surface_style", "slope_range"));
    }

    #[test]
    fn a_point_only_moves() {
        let c = DVec2::new(8192.0, 8192.0);
        let mut xf = Xf::point([1000.0, 2000.0], c);
        assert_eq!(xf.translate(), DVec3::new(-7192.0, -6192.0, 0.0));
        xf.set_translate(DVec3::new(10.0, -20.0, 5.0));
        assert_eq!(xf.value(), ParamValue::Vec2([8202.0, 8172.0]));
        xf.set_angle(30.0);
        xf.set_scale(DVec2::splat(2.0));
        assert_eq!(xf.angle(), 0.0);
        assert_eq!(xf.scale(), DVec2::ONE);
        assert!(xf.is_point() && !xf.is_3d());
    }
}

/// The tools inside the whole panel: an `AppCore` with the trial pack and a backend whose terrain
/// is the plane z = 0.
#[cfg(test)]
pub(super) mod host_tests {
    use super::*;
    use crate::ViewportPanel;
    use crate::backend::{BackendStatus, FrameRequest, ViewportImage, install};
    use egui::{Context, Event, Key, RawInput, TextureId, pos2};
    use std::sync::Arc;
    use terrane_app_core::core::AppCore;
    use terrane_app_core::ctx::{GpuHandles, HostInfo};
    use terrane_core::graph::{Edge, NodeDoc, PortRef};
    use terrane_core::registry::Registry;
    use terrane_core::spec::framework::FX_MASK;
    use terrane_ui_kit::hit::HitRegistry;

    pub(in crate::tools) struct Plane;
    impl ViewportBackend for Plane {
        fn update(&mut self, _a: &mut AppState, _v: &ViewOptions) {}
        fn render(&mut self, r: &FrameRequest) -> Option<ViewportImage> {
            Some(ViewportImage {
                texture: TextureId::User(3),
                size: r.size,
            })
        }
        fn scene_bounds(&self) -> Option<Bounds> {
            Some(Bounds::new([0.0, 0.0, 0.0], [16_384.0, 16_384.0, 1.0]))
        }
        fn pick(&self, c: &CameraState, s: [u32; 2], px: [f32; 2]) -> Option<[f64; 3]> {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(s[0] as f32, s[1] as f32));
            let m = ScreenMap::new(*c, rect, 1.0);
            m.on_plane(pos2(px[0], px[1]), 0.0).map(|p| [p.x, p.y, 0.0])
        }
        fn status(&self) -> BackendStatus {
            BackendStatus {
                generation: Some(1),
                res: Some(1024),
                ..BackendStatus::default()
            }
        }
    }

    pub(in crate::tools) fn core() -> AppCore {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        terrane_pack_water::register(&mut r);
        let mut core = AppCore::new(vec![Box::new(ViewportPanel::new())], HostInfo::default())
            .with_state(AppState::new(Arc::new(r)));
        install(core.extensions(), Box::new(Plane));
        core
    }

    pub(in crate::tools) fn run(ctx: &Context, core: &mut AppCore, events: Vec<Event>) {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            events,
            ..RawInput::default()
        };
        let mut out = ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
        out.textures_delta.clear();
    }

    pub(in crate::tools) fn frames(ctx: &Context, core: &mut AppCore, n: usize) {
        for _ in 0..n {
            run(ctx, core, vec![]);
        }
    }

    pub(in crate::tools) fn probe(core: &mut AppCore) -> Value {
        core.extensions()
            .get::<terrane_app_core::automation::probes::ScriptProbes>()
            .and_then(|p| p.get("viewport").cloned())
            .expect("viewport probe")
    }

    fn at(ctx: &Context, u: f32, v: f32) -> Pos2 {
        let r = HitRegistry::frame(ctx).pane("viewport").expect("pane").rect;
        pos2(r.min.x + r.width() * u, r.min.y + r.height() * v)
    }

    pub(in crate::tools) fn button(p: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers,
        }
    }

    pub(in crate::tools) fn click(ctx: &Context, core: &mut AppCore, p: Pos2, m: Modifiers) {
        run(ctx, core, vec![Event::PointerMoved(p)]);
        run(
            ctx,
            core,
            vec![Event::ModifiersChanged(m), button(p, true, m)],
        );
        run(ctx, core, vec![button(p, false, m)]);
        run(ctx, core, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        frames(ctx, core, 2);
    }

    pub(in crate::tools) fn drag(
        ctx: &Context,
        core: &mut AppCore,
        a: Pos2,
        b: Pos2,
        m: Modifiers,
    ) {
        run(ctx, core, vec![Event::PointerMoved(a)]);
        run(
            ctx,
            core,
            vec![Event::ModifiersChanged(m), button(a, true, m)],
        );
        for i in 1..=8 {
            let p = a + (b - a) * (i as f32 / 8.0);
            run(ctx, core, vec![Event::PointerMoved(p)]);
        }
        run(ctx, core, vec![button(b, false, m)]);
        run(ctx, core, vec![Event::ModifiersChanged(Modifiers::NONE)]);
        frames(ctx, core, 2);
    }

    pub(in crate::tools) fn key(ctx: &Context, core: &mut AppCore, k: Key) {
        let ev = |pressed| Event::Key {
            key: k,
            physical_key: Some(k),
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        run(ctx, core, vec![ev(true), ev(false)]);
        frames(ctx, core, 2);
    }

    fn add(core: &mut AppCore, ty: &str) -> NodeId {
        core.app_mut().doc.project.graph.add_node(NodeDoc::new(ty))
    }

    fn start(core: &mut AppCore, ctx: &Context, node: NodeId, tool: Tool) {
        core.app_mut().selection.select(node);
        core.app_mut().queue(Action::Tool(tool));
        frames(ctx, core, 3);
        assert_eq!(core.app().ui.tool, tool);
    }

    fn handle(ctx: &Context, label: &str) -> Pos2 {
        HitRegistry::frame(ctx)
            .by_label(label)
            .unwrap_or_else(|| panic!("{label}"))
            .rect
            .center()
    }

    #[test]
    fn path_gestures_are_one_undo_step_each() {
        let ctx = Context::default();
        let mut core = core();
        let n = add(&mut core, "trial.param_paths");
        frames(&ctx, &mut core, 2);
        start(&mut core, &ctx, n, Tool::Path);
        for (u, v) in [(0.3, 0.6), (0.5, 0.35), (0.7, 0.6)] {
            let p = at(&ctx, u, v);
            click(&ctx, &mut core, p, Modifiers::NONE);
        }
        let d = probe(&mut core)["tool"]["detail"].clone();
        assert_eq!(d["knots"], json!([3]), "{d}");
        assert_eq!(core.app().history.len(), 3);
        // shift-click inserts between knots 1 and 2
        let p = at(&ctx, 0.4, 0.5);
        click(&ctx, &mut core, p, Modifiers::SHIFT);
        let d = probe(&mut core)["tool"]["detail"].clone();
        assert_eq!(d["knots"], json!([4]));
        assert_eq!(d["knot"], 1);
        assert_eq!(core.app().history.undo_label(), Some("Insert knot"));
        // a drag is one step
        let k = handle(&ctx, "Knot 4");
        let to = at(&ctx, 0.75, 0.7);
        drag(&ctx, &mut core, k, to, Modifiers::NONE);
        assert_eq!(core.app().history.len(), 5);
        assert_eq!(core.app().history.undo_label(), Some("Move knot"));
        // Ctrl-drag pulls the handles: one step
        let k = handle(&ctx, "Knot 2");
        let to = k + vec2(60.0, 0.0);
        drag(&ctx, &mut core, k, to, Modifiers::CTRL);
        assert_eq!(core.app().history.len(), 6);
        let d = probe(&mut core)["tool"]["detail"].clone();
        assert!(
            d["selected"]["handle_out"][0].as_f64().unwrap_or(0.0) > 0.0,
            "{d}"
        );
        // Delete removes the knot, not the node
        key(&ctx, &mut core, Key::Delete);
        let d = probe(&mut core)["tool"]["detail"].clone();
        assert_eq!(d["knots"], json!([3]), "{d}");
        assert!(core.app().doc.has_node(n));
        assert_eq!(core.app().history.undo_label(), Some("Delete knot"));
        // Escape: deselect, then back to Navigate with the node still selected
        key(&ctx, &mut core, Key::Escape);
        assert_eq!(core.app().ui.tool, Tool::Path);
        key(&ctx, &mut core, Key::Escape);
        assert_eq!(core.app().ui.tool, Tool::Navigate);
        assert_eq!(core.app().selection.primary(), Some(n));
    }

    #[test]
    fn painting_on_a_pinned_downstream_node_edits_the_selected_layer() {
        let ctx = Context::default();
        let mut core = core();
        let noise = add(&mut core, "trial.noise");
        let blur = add(&mut core, "trial.blur");
        let paint = add(&mut core, "trial.param_paint");
        let g = &mut core.app_mut().doc.project.graph;
        for e in [
            Edge {
                from: PortRef::new(noise, "height"),
                to: PortRef::new(blur, "height"),
                slot: 0,
            },
            Edge {
                from: PortRef::new(paint, "mask"),
                to: PortRef::new(blur, FX_MASK),
                slot: 0,
            },
        ] {
            g.connect(e).expect("connect");
        }
        core.app_mut().pinned = Some(PortRef::new(blur, "height"));
        frames(&ctx, &mut core, 2);
        start(&mut core, &ctx, paint, Tool::Paint);
        let (a, b) = (at(&ctx, 0.3, 0.5), at(&ctx, 0.7, 0.5));
        drag(&ctx, &mut core, a, b, Modifiers::NONE);
        let app = core.app();
        assert_eq!(app.history.len(), 1, "one stroke is one step");
        assert_eq!(app.history.undo_label(), Some("Paint stroke"));
        let rid = match app.doc.project.graph.nodes[&paint].params.get("value") {
            Some(ParamValue::Paint(Some(r))) => *r,
            v => panic!("{v:?}"),
        };
        let layer = app.doc.project.resources.paint(rid).expect("layer");
        assert_eq!(layer.len(), 1);
        let s = &layer.strokes()[0];
        assert!(s.points.len() > 3, "{}", s.points.len());
        // the points lie on the ground under the pointer, in world metres
        assert!(
            s.points
                .iter()
                .all(|p| p[0].is_finite() && p[1].is_finite())
        );
        assert_eq!(app.pinned.as_ref().map(|p| p.node), Some(blur));
        assert!(
            app.doc.project.graph.nodes[&blur]
                .params
                .get("value")
                .is_none()
        );
        // a second stroke and a dab; undo takes one away
        drag(
            &ctx,
            &mut core,
            at(&ctx, 0.3, 0.3),
            at(&ctx, 0.6, 0.4),
            Modifiers::NONE,
        );
        click(&ctx, &mut core, at(&ctx, 0.5, 0.7), Modifiers::NONE);
        let l = core.app().doc.project.resources.paint(rid).expect("layer");
        assert_eq!(l.len(), 3);
        assert_eq!(core.app().history.len(), 3);
        core.app_mut().queue(Action::Undo);
        frames(&ctx, &mut core, 2);
        assert_eq!(
            core.app()
                .doc
                .project
                .resources
                .paint(rid)
                .map(|l| l.len())
                .ok(),
            Some(2)
        );
        // undoing the first stroke removes the new layer and the parameter
        for _ in 0..2 {
            core.app_mut().queue(Action::Undo);
            frames(&ctx, &mut core, 1);
        }
        assert!(!core.app().doc.project.resources.contains(rid));
        assert!(
            core.app().doc.project.graph.nodes[&paint]
                .params
                .get("value")
                .is_none()
        );
    }

    #[test]
    fn the_gizmo_moves_turns_and_scales_in_one_step_each() {
        let ctx = Context::default();
        let mut core = core();
        let n = add(&mut core, "trial.param_transform2d");
        frames(&ctx, &mut core, 2);
        core.app_mut().queue(Action::CameraPreset(5));
        frames(&ctx, &mut core, 2);
        core.set_virtual_clock(Some(10.0));
        frames(&ctx, &mut core, 2);
        start(&mut core, &ctx, n, Tool::Move);
        let x = handle(&ctx, "Gizmo X");
        drag(&ctx, &mut core, x, x + vec2(50.0, 0.0), Modifiers::NONE);
        let t = |core: &AppCore| match core.app().doc.project.graph.nodes[&n].params.get("value") {
            Some(ParamValue::Transform2D(t)) => *t,
            _ => Transform2D::default(),
        };
        let t1 = t(&core);
        assert!(t1.translate[0] > 100.0, "{t1:?}");
        assert!(t1.translate[1].abs() < 1e-6, "{t1:?}");
        assert_eq!(core.app().history.len(), 1);
        assert_eq!(core.app().history.undo_label(), Some("Move"));
        // rotate
        core.app_mut().queue(Action::MoveMode(MoveMode::Rotate));
        frames(&ctx, &mut core, 3);
        let r = handle(&ctx, "Gizmo ring");
        let c = handle(&ctx, "Gizmo ring") - vec2(GIZMO_PT, 0.0);
        drag(
            &ctx,
            &mut core,
            r,
            c + vec2(0.0, -GIZMO_PT),
            Modifiers::NONE,
        );
        let t2 = t(&core);
        assert!((t2.rotate_deg - 90.0).abs() < 2.0, "{t2:?}");
        assert_eq!(core.app().history.len(), 2);
        // scale, snapped with Ctrl
        core.app_mut().queue(Action::MoveMode(MoveMode::Scale));
        frames(&ctx, &mut core, 3);
        let s = handle(&ctx, "Gizmo scale");
        drag(&ctx, &mut core, s, s + vec2(40.0, 0.0), Modifiers::CTRL);
        let t3 = t(&core);
        assert!(
            t3.scale[0] > 1.0 && (t3.scale[0] * 10.0).fract().abs() < 1e-9,
            "{t3:?}"
        );
        assert_eq!(core.app().history.len(), 3);
        assert_eq!(core.app().history.undo_label(), Some("Scale"));
    }

    /// HR10 gap fix: the flood point of Water Bodies (a `Vec2` in world metres) is moved with
    /// the Move tool while Flood is From point; each drag is one undo step.
    #[test]
    fn the_move_tool_moves_a_world_point() {
        let ctx = Context::default();
        let mut core = core();
        let n = add(&mut core, "water.water_bodies");
        frames(&ctx, &mut core, 2);
        core.app_mut().queue(Action::CameraPreset(5));
        frames(&ctx, &mut core, 2);
        core.set_virtual_clock(Some(10.0));
        frames(&ctx, &mut core, 2);
        // Flood is Fill basins: the point is hidden, so the tool has nothing to move
        core.app_mut().selection.select(n);
        let e = find_target(core.app(), Tool::Move).unwrap_err();
        assert!(e.contains("no transform or point parameter"), "{e}");
        core.app_mut().queue(Action::Tool(Tool::Move));
        frames(&ctx, &mut core, 3);
        assert_eq!(core.app().ui.tool, Tool::Navigate);
        core.app_mut()
            .doc
            .project
            .graph
            .nodes
            .get_mut(&n)
            .unwrap()
            .params
            .set("flood", ParamValue::Enum("point".into()));
        let t = find_target(core.app(), Tool::Move).unwrap();
        assert_eq!(t.spec.id, "flood_point");
        start(&mut core, &ctx, n, Tool::Move);
        let point = |core: &AppCore| match core.app().doc.project.graph.nodes[&n]
            .params
            .get("flood_point")
        {
            Some(ParamValue::Vec2(a)) => *a,
            other => panic!("{other:?}"),
        };
        let p0 = match t.value {
            ParamValue::Vec2(a) => a,
            ref v => panic!("{v:?}"),
        };
        let x = handle(&ctx, "Gizmo X");
        drag(&ctx, &mut core, x, x + vec2(50.0, 0.0), Modifiers::NONE);
        let p1 = point(&core);
        assert!(p1[0] > p0[0] + 100.0, "{p0:?} -> {p1:?}");
        assert!((p1[1] - p0[1]).abs() < 1e-6, "{p0:?} -> {p1:?}");
        assert_eq!(core.app().history.len(), 1);
        assert_eq!(core.app().history.undo_label(), Some("Move"));
        let v = probe(&mut core)["tool"]["detail"].clone();
        assert_eq!(v["point"][0].as_f64(), Some(p1[0]), "{v}");
        // Rotate mode: a point has no ring, the move gizmo stays
        core.app_mut().queue(Action::MoveMode(MoveMode::Rotate));
        frames(&ctx, &mut core, 3);
        assert!(HitRegistry::frame(&ctx).by_label("Gizmo ring").is_none());
        let c = handle(&ctx, "Gizmo centre");
        drag(&ctx, &mut core, c, c + vec2(0.0, -40.0), Modifiers::NONE);
        let p2 = point(&core);
        assert!((p2[0] - p1[0]).abs() < 1e-6, "{p1:?} -> {p2:?}");
        assert!(p2[1] > p1[1] + 50.0, "{p1:?} -> {p2:?}");
        assert_eq!(core.app().history.len(), 2);
        core.app_mut().queue(Action::Undo);
        frames(&ctx, &mut core, 2);
        assert_eq!(point(&core), p1);
    }

    #[test]
    fn a_region_drag_is_one_step_and_tools_need_their_parameter() {
        let ctx = Context::default();
        let mut core = core();
        let n = add(&mut core, "trial.param_region");
        let other = add(&mut core, "trial.noise");
        frames(&ctx, &mut core, 2);
        // a node without a region: the tool refuses with a toast
        core.app_mut().selection.select(other);
        core.app_mut().queue(Action::Tool(Tool::Region));
        frames(&ctx, &mut core, 3);
        assert_eq!(core.app().ui.tool, Tool::Navigate);
        start(&mut core, &ctx, n, Tool::Region);
        drag(
            &ctx,
            &mut core,
            at(&ctx, 0.3, 0.3),
            at(&ctx, 0.6, 0.7),
            Modifiers::NONE,
        );
        assert_eq!(core.app().history.len(), 1);
        let d = probe(&mut core)["tool"]["detail"].clone();
        assert!(d["rect"].is_array(), "{d}");
        let c = handle(&ctx, "Corner 3");
        drag(&ctx, &mut core, c, c + vec2(30.0, 30.0), Modifiers::NONE);
        assert_eq!(core.app().history.len(), 2);
        assert_eq!(core.app().history.undo_label(), Some("Set region"));
    }

    #[test]
    fn a_variation_applies_as_one_step() {
        let ctx = Context::default();
        let mut core = core();
        let n = add(&mut core, "trial.noise");
        frames(&ctx, &mut core, 2);
        core.app_mut().selection.select(n);
        core.app_mut().queue(Action::Variations);
        frames(&ctx, &mut core, 3);
        assert_eq!(probe(&mut core)["variations"]["open"], true);
        let before = core.app().doc.project.graph.nodes[&n].params.clone();
        let v = handle(&ctx, "Variation 3");
        click(&ctx, &mut core, v, Modifiers::NONE);
        assert_eq!(probe(&mut core)["variations"]["selected"], 2);
        let a = handle(&ctx, "Apply");
        click(&ctx, &mut core, a, Modifiers::NONE);
        assert_eq!(probe(&mut core)["variations"]["open"], false);
        assert_eq!(core.app().history.len(), 1);
        assert_eq!(core.app().history.undo_label(), Some("Apply variation"));
        assert_ne!(core.app().doc.project.graph.nodes[&n].params, before);
        core.app_mut().queue(Action::Undo);
        frames(&ctx, &mut core, 2);
        assert_eq!(core.app().doc.project.graph.nodes[&n].params, before);
    }
}

#[cfg(test)]
mod delete_tests {
    use super::*;
    use terrane_core::graph::{GraphOp, GraphPatch};

    #[test]
    fn node_deletes_are_recognised_in_every_form() {
        assert!(is_node_delete(&Action::Delete));
        let id = NodeId(3);
        let a = Transaction::new("Delete node").with(Edit::RemoveNode { id });
        assert!(is_node_delete(&Action::Apply(a)));
        let b = Transaction::new("Delete node").with(Edit::Graph(GraphPatch {
            ops: vec![GraphOp::RemoveNode { id }],
        }));
        assert!(is_node_delete(&Action::Apply(b)));
        let c = Transaction::new("Move knot");
        assert!(!is_node_delete(&Action::Apply(c)));
        assert!(!is_node_delete(&Action::Undo));
    }
}
