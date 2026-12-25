//! The `ViewportBackend` trait (plan 2.1: panels never depend on wgpu; the viewport panel draws
//! through this trait and `terrane-app`'s render bridge implements it). Owner: A7.
//!
//! The host puts its backend into the core's extensions once ([`install`]); the panel takes it
//! out for the length of its frame. Each frame the panel calls [`ViewportBackend::update`]
//! (the bridge takes new preview results and tiles from the engine bridge and runs its CPU work
//! as jobs of the evaluation pool), then [`ViewportBackend::render`] with the camera and the view
//! options, and paints the returned egui texture. Without a backend (no graphics device) the
//! panel shows an empty state.

use egui::TextureId;
use serde::Serialize;
use terrane_app_core::panel::Extensions;
use terrane_app_core::state::AppState;

use crate::camera_ctrl::{Bounds, CameraState};
use crate::globe_ctrl::GlobeCameraState;
use crate::view_tab::ViewOptions;

/// One frame of the viewport.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameRequest {
    /// Size of the viewport rectangle in physical pixels.
    pub size: [u32; 2],
    pub camera: CameraState,
    /// The camera of the Globe view, `Some` while the globe is shown (`view.globe_shown()`).
    pub globe: Option<GlobeCameraState>,
    pub view: ViewOptions,
    /// A gesture is running: the backend may render at half scale.
    pub interacting: bool,
}

/// The image the backend rendered (registered with the host's egui renderer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportImage {
    pub texture: TextureId,
    /// Size of the rendered image in pixels (smaller than the request in software mode or
    /// during interaction; egui scales it to the rectangle).
    pub size: [u32; 2],
}

/// What the light maps are doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LightMapState {
    /// No terrain or the maps are off.
    #[default]
    None,
    /// A job computes them; the terrain shows without them meanwhile.
    Computing,
    /// In use.
    Ready,
}

/// Facts about the backend for the overlays, the status line and scripts.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct BackendStatus {
    /// Adapter name (`llvmpipe ...`).
    pub adapter: String,
    /// Software mode (CPU adapter or `TERRANE_SOFTWARE=1`).
    pub software: bool,
    /// The renderer could not start or the device was lost.
    pub error: Option<String>,
    /// Resolution (rung) of the terrain on screen, if any.
    pub res: Option<u32>,
    /// Preview generation of the terrain on screen.
    pub generation: Option<u64>,
    /// Pages uploaded and pages of the layout.
    pub pages_resident: u32,
    pub pages_total: u32,
    /// Tiles of a tiled rung received so far and in all (0 when none is filling).
    pub tiles_done: usize,
    pub tiles_total: usize,
    pub light_maps: LightMapState,
    /// CPU jobs of the backend still running or queued.
    pub jobs: usize,
    /// Why the viewed output shows no terrain (paths, points ...).
    pub message: Option<String>,
    /// Triangles and render size of the last frame.
    pub triangles: u64,
    pub render_size: [u32; 2],
    /// Frames rendered (a frame that changed nothing is not rendered again).
    pub renders: u64,
    /// Terrain nodes the water pass drew in the last frame (0: no water on screen; HA1).
    pub water_nodes: u32,
    /// Resolution (longer side, pixels) of the colour draped on the terrain (M4 viewport
    /// layers), `None` without one.
    pub color_res: Option<u32>,
    /// Colour pages of the terrain on screen (draped colour or the display mode's colours).
    pub color_pages: u32,
    /// The Globe view of the last frame, `None` in the flat view.
    pub globe: Option<GlobeStatus>,
}

/// Facts about the Globe view for the hint chip and scripts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct GlobeStatus {
    /// Sphere radius in metres (the map width / 2 pi).
    pub radius_m: f64,
    /// Relief factor in use (Auto or the slider's).
    pub relief: f64,
    /// The map is 2:1 (else the hint "Best with a 2:1 planet map" shows).
    pub planet_map: bool,
    /// Terrain nodes drawn in the last frame.
    pub nodes: u32,
}

impl BackendStatus {
    /// Whether the backend has work in flight (scripts wait for it).
    pub fn busy(&self) -> bool {
        self.jobs > 0
            || self.light_maps == LightMapState::Computing
            || (self.tiles_total > 0 && self.tiles_done < self.tiles_total)
    }
}

/// The viewport's renderer, as the panel sees it.
pub trait ViewportBackend {
    /// Take new preview data from the app state and advance the backend's background work
    /// (never waits). `view` is the current look (display mode, sun ...).
    fn update(&mut self, app: &mut AppState, view: &ViewOptions);
    /// Render one frame (only when something changed, in software mode) and return the image.
    fn render(&mut self, req: &FrameRequest) -> Option<ViewportImage>;
    /// The box of the terrain on screen (`None` without terrain).
    fn scene_bounds(&self) -> Option<Bounds>;
    /// The terrain point under pixel `px` (physical pixels of an image of `size`), if any.
    fn pick(&self, camera: &CameraState, size: [u32; 2], px: [f32; 2]) -> Option<[f64; 3]>;
    /// The map point `[longitude, latitude, height]` (degrees, metres) under pixel `px` in the
    /// Globe view, if the pointer is on the globe.
    fn pick_globe(
        &self,
        _camera: &GlobeCameraState,
        _view: &ViewOptions,
        _size: [u32; 2],
        _px: [f32; 2],
    ) -> Option<[f64; 3]> {
        None
    }
    /// The backend's facts.
    fn status(&self) -> BackendStatus;
    /// Whether the backend draws the reference overlay itself (draped and depth-tested in the
    /// renderer); the reference tool then paints only its placement frame.
    fn draws_reference(&self) -> bool {
        false
    }
}

/// The backend in the core's extensions.
pub struct BackendSlot(pub Box<dyn ViewportBackend>);

/// Put `backend` into the extensions (the host does this once after creating its device).
pub fn install(ext: &mut Extensions, backend: Box<dyn ViewportBackend>) {
    ext.insert(BackendSlot(backend));
}

/// A backend without a device: no image, no terrain (tests and hosts without wgpu).
#[derive(Debug, Default)]
pub struct NullBackend {
    pub updates: u64,
}

impl ViewportBackend for NullBackend {
    fn update(&mut self, _app: &mut AppState, _view: &ViewOptions) {
        self.updates += 1;
    }
    fn render(&mut self, _req: &FrameRequest) -> Option<ViewportImage> {
        None
    }
    fn scene_bounds(&self) -> Option<Bounds> {
        None
    }
    fn pick(&self, _c: &CameraState, _s: [u32; 2], _px: [f32; 2]) -> Option<[f64; 3]> {
        None
    }
    fn status(&self) -> BackendStatus {
        BackendStatus {
            error: Some("No graphics device.".into()),
            ..BackendStatus::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_puts_the_backend_into_the_extensions() {
        let mut ext = Extensions::new();
        install(&mut ext, Box::new(NullBackend::default()));
        let slot = ext.get_mut::<BackendSlot>().expect("slot");
        let mut app = AppState::default();
        slot.0.update(&mut app, &ViewOptions::default());
        let req = FrameRequest {
            size: [10, 10],
            camera: CameraState::default(),
            globe: None,
            view: ViewOptions::default(),
            interacting: false,
        };
        assert!(slot.0.render(&req).is_none());
        assert!(slot.0.scene_bounds().is_none());
        assert!(slot.0.pick(&req.camera, [10, 10], [1.0, 1.0]).is_none());
        assert!(slot.0.status().error.is_some());
    }

    #[test]
    fn busy_counts_jobs_light_maps_and_filling_tiles() {
        let mut s = BackendStatus::default();
        assert!(!s.busy());
        s.jobs = 1;
        assert!(s.busy());
        s.jobs = 0;
        s.light_maps = LightMapState::Computing;
        assert!(s.busy());
        s.light_maps = LightMapState::Ready;
        s.tiles_total = 16;
        s.tiles_done = 3;
        assert!(s.busy());
        s.tiles_done = 16;
        assert!(!s.busy());
        let j = serde_json::to_value(&s).unwrap();
        assert_eq!(j["light_maps"], "ready");
    }
}
