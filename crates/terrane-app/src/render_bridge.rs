//! The render bridge: the only file that talks to terrane-view (plan 2.8). Owner: A7.
//!
//! [`RenderBridge`] implements the viewport panel's [`ViewportBackend`] on the host's
//! egui-wgpu device:
//!
//! - **Preview data to pages.** Each frame it takes the engine bridge's latest rung and the
//!   tiles of a tiled rung. A rung is prepared in a job of the evaluation pool (classify the
//!   output, apply the exaggeration, build the CPU page levels with `TerrainLevels`, the colour
//!   pages of the display mode, the picker), then its pages are uploaded a few per frame. Tiles
//!   of a rung above 4096 are box-filtered into a mirror of the finest GPU level (in a chain of
//!   jobs, one at a time) and the pages they touch are uploaded at once, so an 8K rung fills
//!   page by page before it is assembled; the assembled rung then replaces every level.
//! - **Light maps** (sky visibility and sun shadow, terrane-light, capped at 2K) and the **sky
//!   table** are computed in jobs when the terrain, the sun or the softness change; the terrain
//!   shows without them meanwhile.
//! - **Layers** (M4 viewport layers, `docs/dev/m4/viewport-layers-design.md`): with the Color
//!   layer the colour that the engine bridge paired with the shown height
//!   ([`terrane_app_core::engine_bridge::PreviewResult::color`]) is draped on it as colour pages
//!   (resampled onto the height's grid in the prepare job); Shape off prepares flat heights;
//!   Light off takes an even light without light maps; Points and curves, Mask overlay and
//!   Contour overlay switch the renderer's display knobs. The layers combine.
//! - **Display modes** map onto the renderer's knobs: Lit (light maps, the output's colour),
//!   Albedo (no light maps), Height ramp, Slope and Normal (colour pages made from the heights),
//!   AO and Shadow (one light map on a white albedo), LOD levels (the renderer's level tint);
//!   Topographic, Mask overlay, Contour overlay and Flat 2D (with the tiling preview and the
//!   map look) are the renderer's own V2 modes. Topographic draws the ground below the world's
//!   sea level as sea.
//! - **V2 overlays** ([`overlay_of`]): a viewed output that is not a terrain is drawn on the
//!   height terrain on screen instead of replacing it: points as discs, paths as draped lines,
//!   a water depth (`water_depth`, with View > Water) as the water surface (the height it came
//!   with plus the depth, so a sea or a lake is drawn at one level), a mask (in the Mask
//!   overlay mode) as the overlay mask. Water and the mask stay while the document does not
//!   change; points and paths go when another output is shown. View > Grid drapes grid lines,
//!   View > Reference overlay drapes A8's reference image in the renderer.
//! - **Rendering** goes to an offscreen `Rgba8Unorm` target registered as an egui texture; a
//!   frame is rendered only when the camera, the look, the size or the content changed (repaint
//!   on change, plan 2.7); during a gesture at half the render scale.
//!
//! Non-height outputs without a terrain on screen: a mask, scalar or colour output is shown as a
//! flat plane coloured by its values; paths and points show a message.

use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, unbounded};
use glam::{DVec2, DVec3};
use terrane_app_core::action::ViewLayer;
use terrane_app_core::core::AppCore;
use terrane_app_core::engine_bridge::{PreviewTile, WATER_TYPE_PORT};
use terrane_app_core::panel::Panel;
use terrane_app_core::state::AppState;
use terrane_core::data::Data;
use terrane_core::eval::resample_adapter::{adapt_field, box_down};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::maskset::MaskSet;
use terrane_core::paths::PathSet;
use terrane_core::points::PointSet;
use terrane_core::region::{DRect, Region};
use terrane_core::spec::Upsample;
use terrane_light::horizon::{HorizonParams, horizon_scan};
use terrane_light::pick::Picker;
use terrane_light::sky::Atmosphere;
use terrane_light::sun_pos::SunDir;
use terrane_light::sun_sweep::{SunShadowParams, sun_shadow};
use terrane_panel_viewport::ViewportPanel;
use terrane_panel_viewport::backend::{
    BackendStatus, FrameRequest, GlobeStatus, LightMapState, LostCheck, ViewportBackend,
    ViewportImage, Wake,
};
use terrane_panel_viewport::camera_ctrl::{Bounds, CameraState};
use terrane_panel_viewport::globe_ctrl::GlobeCameraState;
use terrane_panel_viewport::tools::reference::{MAX_FILE_BYTES, ReferenceSettings};
use terrane_panel_viewport::view_tab::{DisplayMode, ViewOptions};
use terrane_view::camera::{Aabb, Camera, Projection};
use terrane_view::globe::{GlobeCamera, GlobeSettings};
use terrane_view::lighting::{LIGHT_MAP_CAP, SkyLighting};
use terrane_view::lines::{LineVertex, drape_polyline};
use terrane_view::modes::{DisplayMode as RenderMode, FlatView};
use terrane_view::overlay::{DEFAULT_MASK_COLOR, MASK_CAP, MaskImage};
use terrane_view::pages::{PageId, TerrainLayout, TerrainLevels};
use terrane_view::points::{PreparedPoints, ground_layers};
use terrane_view::reference::ReferenceImage;
use terrane_view::renderer::{Caps, OffscreenTarget, ViewRenderer, ViewSettings};
use terrane_view::uploads::UploadStats;
use terrane_view::water::{WATER_CAP, WaterInput, WaterKinds, WaterMap};

/// Format of the offscreen image (sRGB is encoded in the shader: egui-wgpu samples native
/// textures as gamma data, see A0's `Scene`).
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Texels uploaded per frame at most (after the first page of the frame): one page of 2048 px with
/// gutters, or 15 of 512 px. Four pages of 2048 px took about 250 ms on the UI thread on lavapipe.
/// The rest wait for the next frames.
pub const UPLOAD_TEXELS_PER_FRAME: usize = 2052 * 2052;
/// Largest radius of the AO scan in metres.
pub const AO_RADIUS_M: f64 = 2_000.0;
/// Albedo of the AO and Shadow modes (linear RGB): a light neutral grey, lighter than the base
/// mesh ([`terrane_view::renderer::NEUTRAL_BASE_ALBEDO`]), so the light map alone fills most of
/// the tonal range.
pub const LIGHT_MAP_ALBEDO: [f32; 3] = [0.75; 3];

/// Draped lines on the globe are split into pieces of the terrain width / this (1 degree of
/// longitude on a 2:1 planet map).
const GLOBE_LINE_SPLIT_PER_WIDTH: f64 = 360.0;

/// The renderer's camera for the panel's camera.
pub fn to_view_camera(c: &CameraState) -> Camera {
    Camera {
        pivot: DVec3::from_array(c.pivot),
        azimuth_deg: c.azimuth_deg,
        elevation_deg: c.elevation_deg,
        distance: c.distance,
        projection: to_view_projection(c.projection),
        fov_y_deg: c.fov_y_deg,
        ortho_height: c.ortho_height,
    }
}

/// The renderer's projection for the panel's.
fn to_view_projection(p: terrane_panel_viewport::camera_ctrl::Projection) -> Projection {
    match p {
        terrane_panel_viewport::camera_ctrl::Projection::Orthographic => Projection::Orthographic,
        terrane_panel_viewport::camera_ctrl::Projection::Perspective => Projection::Perspective,
    }
}

/// The renderer's globe camera for the panel's.
pub fn to_globe_camera(c: &GlobeCameraState) -> GlobeCamera {
    GlobeCamera {
        lon_deg: c.lon_deg,
        lat_deg: c.lat_deg,
        distance_r: c.distance_r,
        projection: to_view_projection(c.projection),
        fov_y_deg: c.fov_y_deg,
        ortho_height_r: c.ortho_height_r,
    }
}

/// Splits each draped line segment into pieces of at most `max_len` metres, so that on the
/// globe a segment follows the curved surface instead of cutting under it (1 degree of
/// longitude: the chord sags 0.004 % of the radius). Gizmo lines (not draped) stay as they are.
pub fn split_draped_lines(lines: &[LineVertex], max_len: f64) -> Vec<LineVertex> {
    let mut out = Vec::with_capacity(lines.len());
    for pair in lines.chunks_exact(2) {
        let (a, b) = (pair[0], pair[1]);
        let len = (b.pos - a.pos).truncate().length();
        if !(a.draped && b.draped && max_len > 0.0 && len > max_len) {
            out.extend_from_slice(pair);
            continue;
        }
        let n = (len / max_len).ceil().min(1e4) as u32;
        for i in 0..n {
            let at = |k: u32| LineVertex {
                pos: a.pos.lerp(b.pos, f64::from(k) / f64::from(n)),
                ..a
            };
            out.push(at(i));
            out.push(at(i + 1));
        }
    }
    out
}

/// The renderer's settings for a look; `min_z` is the lowest terrain height (fog base),
/// `sea_level` the world's sea level (metres, before the exaggeration).
pub fn view_settings(v: &ViewOptions, min_z: f32, sea_level: f32) -> ViewSettings {
    let mut s = ViewSettings {
        fog_density: (v.fog * 3e-4) as f32,
        fog_base: min_z,
        ..ViewSettings::default()
    };
    match v.mode {
        DisplayMode::Ao | DisplayMode::Shadow => s.albedo = LIGHT_MAP_ALBEDO,
        DisplayMode::LodLevels => s.lod_tint = true,
        _ => {}
    }
    s.display.mode = render_mode(v.mode);
    s.display.water = v.water;
    s.display.reference = v.reference;
    s.display.points = v.layer_shown(ViewLayer::Points);
    s.display.mask_always = v.layer_shown(ViewLayer::Mask);
    s.display.contours.always = v.layer_shown(ViewLayer::Contours);
    let flat = v.mode == DisplayMode::Flat2d;
    let tiling = v.tiling && flat;
    s.display.tiling.repeat = tiling;
    s.display.tiling.borders = tiling;
    s.display.map_look = v.map_look && flat;
    s.display.sea_level_m = sea_level * v.shown_exaggeration() as f32;
    if v.globe_shown() {
        s.globe = Some(GlobeSettings {
            relief: v.globe_relief,
        });
    }
    s
}

/// The renderer's own mode for a display mode: the V2 modes map onto the renderer; the other
/// modes are drawn as Lit with the knobs and colour pages of the bridge.
pub fn render_mode(m: DisplayMode) -> RenderMode {
    match m {
        DisplayMode::Topographic => RenderMode::Topographic,
        DisplayMode::MaskOverlay => RenderMode::MaskOverlay,
        DisplayMode::ContourOverlay => RenderMode::ContourOverlay,
        DisplayMode::Flat2d => RenderMode::Flat2d,
        _ => RenderMode::Lit,
    }
}

/// Port id of a water depth output (plan 2.2, standard output names).
pub const WATER_DEPTH_PORT: &str = terrane_app_core::engine_bridge::WATER_DEPTH_PORT;
/// Colour of viewed points that are no places (sRGB RGBA8).
pub const POINT_COLOR: [u8; 4] = [229, 167, 59, 255];
/// Colour of viewed paths (linear RGBA).
pub const PATH_COLOR: [f32; 4] = [0.80, 0.42, 0.95, 1.0];
/// Colour of the grid lines (linear RGBA).
pub const GRID_COLOR: [f32; 4] = [0.85, 0.85, 0.85, 0.6];
/// Longest edge of the reference image the bridge uploads.
pub const REFERENCE_CAP: u32 = 2048;

/// A water depth and what says which water is salt and which is fresh.
#[derive(Clone, Debug)]
pub struct WaterSource {
    /// The depth in metres.
    pub depth: Arc<Field>,
    pub kinds: Option<WaterKind>,
}

/// See [`WaterKinds`].
#[derive(Clone, Debug)]
pub enum WaterKind {
    /// A water type output.
    Types(Arc<Field>),
    /// The masks `salt_water` and `sea` of a mask set.
    Salt([Option<Arc<Field>>; 2]),
    /// The mask `fresh_water` of a mask set without salt water.
    Fresh(Arc<Field>),
}

impl WaterSource {
    /// The water depth of a mask set, with its kinds of water.
    fn of_masks(m: &MaskSet) -> Option<WaterSource> {
        let map = |k: &str| m.maps.get(k).cloned();
        let salt = [map("salt_water"), map("sea")];
        let kinds = if salt.iter().any(Option::is_some) {
            Some(WaterKind::Salt(salt))
        } else {
            map("fresh_water").map(WaterKind::Fresh)
        };
        Some(WaterSource {
            depth: map(WATER_DEPTH_PORT)?,
            kinds,
        })
    }

    fn kinds(&self) -> Option<WaterKinds<'_>> {
        Some(match self.kinds.as_ref()? {
            WaterKind::Types(f) => WaterKinds::Types(f),
            WaterKind::Salt([a, b]) => WaterKinds::Salt([a.as_deref(), b.as_deref()]),
            WaterKind::Fresh(f) => WaterKinds::Fresh(f),
        })
    }
}

/// What a viewed output adds on top of the height terrain on screen (V2).
#[derive(Clone, Debug)]
pub enum Overlay {
    /// A water depth in metres (drawn as the water surface).
    Water(WaterSource),
    /// A mask 0 ... 1 (the Mask overlay mode).
    Mask(Arc<Field>),
    Points(Arc<PointSet>),
    Paths(Arc<PathSet>),
}

/// The overlay of output `port` with `data` under the look `view`, if it is one: points and
/// paths always (the Points and curves layer only hides them); a water depth (port
/// `water_depth`, or the `water_depth` map of a mask set) when View > Water is on; a mask with
/// the Mask overlay layer on.
pub fn overlay_of(port: &str, data: &Data, view: &ViewOptions) -> Option<Overlay> {
    let mask_mode = view.mode == DisplayMode::MaskOverlay || view.layer_shown(ViewLayer::Mask);
    match data {
        Data::Points(p) => Some(Overlay::Points(p.clone())),
        Data::Paths(p) => Some(Overlay::Paths(p.clone())),
        Data::Field(f) if view.water && port == WATER_DEPTH_PORT => {
            Some(Overlay::Water(WaterSource {
                depth: f.clone(),
                kinds: None,
            }))
        }
        Data::Field(f) if mask_mode && f.kind == FieldKind::Mask => Some(Overlay::Mask(f.clone())),
        Data::Masks(m) => {
            if view.water
                && let Some(w) = WaterSource::of_masks(m)
            {
                return Some(Overlay::Water(w));
            }
            if mask_mode {
                return m
                    .maps
                    .values()
                    .find(|f| f.kind == FieldKind::Mask)
                    .map(|f| Overlay::Mask(f.clone()));
            }
            None
        }
        Data::Field(_) => None,
    }
}

/// The water depth among the further outputs `also` of a viewed height (HA1), under `view`, with
/// the water type next to it.
pub fn water_of(also: &[(String, Data)], view: &ViewOptions) -> Option<WaterSource> {
    let mut water = also
        .iter()
        .find_map(|(p, d)| match overlay_of(p, d, view) {
            Some(Overlay::Water(w)) => Some(w),
            _ => None,
        })?;
    let types = also.iter().find_map(|(p, d)| match d {
        Data::Field(f) if p == WATER_TYPE_PORT => Some(WaterKind::Types(f.clone())),
        _ => None,
    });
    water.kinds = types.or(water.kinds);
    Some(water)
}

/// Spacing of the grid lines over `extent` metres: a 1-2-5 step that gives about 8 lines.
pub fn grid_step(extent: f64) -> f64 {
    if !(extent.is_finite() && extent > 0.0) {
        return 0.0;
    }
    let raw = extent / 8.0;
    let p = 10f64.powf(raw.log10().floor());
    let m = raw / p;
    let k = if m < 1.5 {
        1.0
    } else if m < 3.5 {
        2.0
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    };
    k * p
}

/// Grid lines draped on the terrain over the rectangle `min` ... `max` (world metres), at
/// [`grid_step`] of the longer side, on multiples of the step.
pub fn grid_lines(min: DVec2, max: DVec2, color: [f32; 4]) -> Vec<LineVertex> {
    let ext = (max - min).max_element();
    let step = grid_step(ext);
    let mut out = Vec::new();
    if step <= 0.0 || !(min.is_finite() && max.is_finite()) {
        return out;
    }
    let seg = ext / 128.0;
    let (i0, i1) = ((min.x / step).ceil() as i64, (max.x / step).floor() as i64);
    for i in i0..=i1 {
        let x = i as f64 * step;
        let pts = [DVec2::new(x, min.y), DVec2::new(x, max.y)];
        out.extend(drape_polyline(&pts, false, seg, color));
    }
    let (j0, j1) = ((min.y / step).ceil() as i64, (max.y / step).floor() as i64);
    for j in j0..=j1 {
        let y = j as f64 * step;
        let pts = [DVec2::new(min.x, y), DVec2::new(max.x, y)];
        out.extend(drape_polyline(&pts, false, seg, color));
    }
    out
}

/// The paths of a set as lines draped on the terrain (`extent`: size of the terrain in metres,
/// for the flattening tolerance and the segment length).
pub fn path_lines(paths: &PathSet, extent: f64) -> Vec<LineVertex> {
    let extent = if extent.is_finite() && extent > 0.0 {
        extent
    } else {
        1.0
    };
    let tol = (extent / 4096.0).max(1e-3);
    paths
        .paths
        .iter()
        .flat_map(|p| drape_polyline(&p.flatten(tol), p.closed, extent / 256.0, PATH_COLOR))
        .collect()
}

/// The ground a viewed water depth stands on: the water surface is the ground plus the depth.
#[derive(Clone)]
pub enum WaterGround {
    /// The height the depth came with (the same rung, HA1), in metres.
    Height(Arc<Field>),
    /// The terrain on screen: the finest level of its scene (with the scene's exaggeration).
    Scene(Arc<Scene>),
}

/// The water surface of a depth on its ground with the vertical exaggeration applied, prepared
/// for the renderer. `None` without water (or without a level in the scene).
pub fn water_map(
    water: &WaterSource,
    ground: &WaterGround,
    exaggeration: f64,
    caps: &Caps,
) -> Option<WaterMap> {
    let cap = WATER_CAP.min(caps.max_texture_px);
    let min = ViewSettings::default().display.water_style.min_depth_m;
    let (ground, ground_scale) = match ground {
        WaterGround::Height(h) => (&**h, exaggeration),
        WaterGround::Scene(s) => {
            // The scene has its own exaggeration (it may be one of an older look).
            let rescale = if s.exaggeration > 0.0 {
                exaggeration / s.exaggeration
            } else {
                1.0
            };
            (s.levels.level(s.layout.min_level)?, rescale)
        }
    };
    let input = WaterInput {
        depth: &water.depth,
        ground,
        depth_scale: exaggeration as f32,
        ground_scale: ground_scale as f32,
        kinds: water.kinds(),
    };
    WaterMap::new(&input, cap, min)
}

/// Read a reference image file as sRGB RGBA8 rows (top row north), its longer side at most
/// `cap` pixels.
pub fn load_reference(path: &Path, cap: u32) -> Result<(Vec<u8>, [u32; 2]), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{}: the file is too large.", path.display()));
    }
    let img = image::ImageReader::open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .with_guessed_format()
        .map_err(|e| format!("{}: {e}", path.display()))?
        .decode()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let cap = cap.max(1);
    let img = if img.width().max(img.height()) > cap {
        img.thumbnail(cap, cap)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let size = [rgba.width(), rgba.height()];
    Ok((rgba.into_raw(), size))
}

/// Whether a look takes an even light from every direction: AO (the light map alone), and the
/// Light layer off in a mode that uses it (the old Albedo mode).
pub fn even_light(v: &ViewOptions) -> bool {
    let light_off = v.layer_disabled_reason(ViewLayer::Light).is_none() && !v.layers.light;
    matches!(v.mode, DisplayMode::Albedo | DisplayMode::Ao) || light_off
}

/// The scene light of a look from the sun's light: an [`even_light`] look takes an even light
/// from every direction (the same total as the sun and sky on flat ground), Shadow dims the sky
/// so the sun's shadows stand out.
pub fn mode_lighting(base: &SkyLighting, v: &ViewOptions) -> SkyLighting {
    let mut l = base.clone();
    match v.mode {
        _ if even_light(v) => {
            let s_el = (base.sun.elevation_deg.to_radians().sin()).max(0.0) as f32;
            let total = (0..3)
                .map(|c| base.sun_irradiance[c] * s_el + base.sky_irradiance[c])
                .sum::<f32>()
                / 3.0;
            l.sun_irradiance = [0.0; 3];
            l.sky_irradiance = [total; 3];
            l.ground_irradiance = [total; 3];
        }
        DisplayMode::Shadow => {
            for c in 0..3 {
                l.sky_irradiance[c] *= 0.25;
                l.ground_irradiance[c] *= 0.25;
            }
        }
        _ => {}
    }
    l
}

/// Which light maps a look uses: (ao, lit). Topographic shades with the normal and a little
/// AO, never with the sun's shadows; the Light layer off uses none.
pub fn light_maps_for(v: &ViewOptions) -> (bool, bool) {
    match v.mode {
        DisplayMode::Lit | DisplayMode::Flat2d if !v.layer_shown(ViewLayer::Light) => {
            (false, false)
        }
        DisplayMode::Topographic => (v.ao, false),
        DisplayMode::Albedo
        | DisplayMode::HeightRamp
        | DisplayMode::Slope
        | DisplayMode::Normal
        | DisplayMode::LodLevels => (false, false),
        DisplayMode::Ao => (true, false),
        DisplayMode::Shadow => (false, true),
        _ => (v.ao, v.shadows),
    }
}

/// The colour pages a look needs, if any: the source of the colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorSource {
    /// The output's own colours (colour, mask and scalar outputs).
    Output,
    HeightRamp,
    Slope,
    Normal,
}

/// The colour source for a look on a terrain that has (`has_color`) its own colours: a flat
/// output's values, or the colour draped with the Color layer (Topographic colours the terrain
/// in the shader).
pub fn color_source(mode: DisplayMode, has_color: bool) -> Option<ColorSource> {
    match mode {
        DisplayMode::HeightRamp => Some(ColorSource::HeightRamp),
        DisplayMode::Slope => Some(ColorSource::Slope),
        DisplayMode::Normal => Some(ColorSource::Normal),
        DisplayMode::Ao | DisplayMode::Shadow | DisplayMode::Topographic => None,
        _ if has_color => Some(ColorSource::Output),
        _ => None,
    }
}

/// Linear 0 ... 1 to an sRGB byte.
pub fn srgb_byte(v: f32) -> u8 {
    let v = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

/// A colour ramp through `stops` (sRGB bytes) at `t` in 0 ... 1.
pub fn ramp(stops: &[[u8; 3]], t: f32) -> [u8; 4] {
    if stops.is_empty() {
        return [0, 0, 0, 255];
    }
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let x = t * (stops.len() - 1) as f32;
    let i = (x.floor() as usize).min(stops.len() - 1);
    let j = (i + 1).min(stops.len() - 1);
    let f = x - i as f32;
    let mix = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * f).round() as u8;
    [
        mix(stops[i][0], stops[j][0]),
        mix(stops[i][1], stops[j][1]),
        mix(stops[i][2], stops[j][2]),
        255,
    ]
}

/// Height ramp stops (low green to high white).
pub const HEIGHT_RAMP: [[u8; 3]; 5] = [
    [0x3E, 0x6B, 0x3A],
    [0x8F, 0xB8, 0x6A],
    [0xC9, 0xB4, 0x7A],
    [0xA5, 0x8F, 0x7A],
    [0xEE, 0xEE, 0xEE],
];
/// Slope ramp stops (flat to 60 degrees and steeper).
pub const SLOPE_RAMP: [[u8; 3]; 4] = [
    [0x58, 0xC2, 0x7D],
    [0xE5, 0xD2, 0x5B],
    [0xE5, 0xA7, 0x3B],
    [0xF0, 0x68, 0x5F],
];
/// Steepest slope of the ramp in degrees.
pub const SLOPE_RAMP_MAX_DEG: f32 = 60.0;

/// RGBA8 (sRGB) colours of one height level for `src` (`range` is the terrain's height range).
pub fn level_colors(h: &Field, src: ColorSource, range: (f32, f32)) -> Vec<u8> {
    let (w, hh) = (h.region.w as i64, h.region.h as i64);
    let px = h.region.px as f32;
    let mut out = Vec::with_capacity((w * hh * 4) as usize);
    let span = (range.1 - range.0).max(1e-3);
    for y in 0..hh {
        for x in 0..w {
            let z = h.get_clamped(x, y, 0);
            let c = match src {
                ColorSource::HeightRamp | ColorSource::Output => {
                    ramp(&HEIGHT_RAMP, (z - range.0) / span)
                }
                ColorSource::Slope | ColorSource::Normal => {
                    let dx = (h.get_clamped(x + 1, y, 0) - h.get_clamped(x - 1, y, 0)) / (2.0 * px);
                    let dy = (h.get_clamped(x, y + 1, 0) - h.get_clamped(x, y - 1, 0)) / (2.0 * px);
                    if src == ColorSource::Slope {
                        let deg = (dx * dx + dy * dy).sqrt().atan().to_degrees();
                        ramp(&SLOPE_RAMP, deg / SLOPE_RAMP_MAX_DEG)
                    } else {
                        let l = (dx * dx + dy * dy + 1.0).sqrt();
                        let enc =
                            |v: f32| ((v / l * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
                        [enc(-dx), enc(-dy), enc(1.0), 255]
                    }
                }
            };
            out.extend_from_slice(&c);
        }
    }
    out
}

/// RGBA8 (sRGB) of an output's own values on its grid: colour as is, a mask or scalar as grey
/// (scalars stretched to their range).
pub fn output_colors(f: &Field) -> Vec<u8> {
    let ch = f.channels.max(1) as usize;
    match f.kind {
        FieldKind::Color => f
            .data()
            .chunks(ch)
            .flat_map(|c| {
                let g = |i: usize| c.get(i).copied().unwrap_or(0.0);
                [srgb_byte(g(0)), srgb_byte(g(1)), srgb_byte(g(2)), 255]
            })
            .collect(),
        _ => {
            let (lo, hi) = match f.kind {
                FieldKind::Mask => (0.0, 1.0),
                _ => f.min_max(0).unwrap_or((0.0, 1.0)),
            };
            let span = (hi - lo).max(1e-9);
            f.data()
                .chunks(ch)
                .flat_map(|c| {
                    let v = srgb_byte((c[0] - lo) / span);
                    [v, v, v, 255]
                })
                .collect()
        }
    }
}

/// RGBA8 (sRGB) of output port `port`'s values: its default display (plan 3.16, the datamaps
/// pack's gradient or direction hue) when it has one, else [`output_colors`].
pub fn output_colors_for(port: &str, f: &Field) -> Vec<u8> {
    terrane_nodes::data_display::display_rgba(port, f).unwrap_or_else(|| output_colors(f))
}

/// How an output is shown.
#[derive(Clone, Debug)]
pub enum Shown {
    /// Heights (channel 0 of a height field).
    Height(Arc<Field>),
    /// A flat plane coloured by the output (mask, scalar, vector, colour).
    Flat(Arc<Field>),
    /// Nothing to show (paths, points): the message.
    Nothing(String),
}

/// Classify preview data.
pub fn classify(d: &Data) -> Shown {
    match d {
        Data::Field(f) if f.kind == FieldKind::Height => Shown::Height(f.clone()),
        Data::Field(f) => Shown::Flat(f.clone()),
        Data::Masks(m) => match m.maps.values().next() {
            Some(f) => Shown::Flat(f.clone()),
            None => Shown::Nothing("This output has no masks.".into()),
        },
        Data::Paths(_) => Shown::Nothing("Paths are drawn by a later viewport version.".into()),
        Data::Points(_) => Shown::Nothing("Points are drawn by a later viewport version.".into()),
    }
}

/// The CPU side of the terrain on screen.
pub struct Scene {
    pub layout: TerrainLayout,
    pub levels: TerrainLevels,
    /// Colours of the output on the finest GPU level's grid (flat outputs, or the draped
    /// colour of a height).
    pub output_rgba: Option<Arc<Vec<u8>>>,
    /// Region of `output_rgba`.
    pub output_region: Option<Region>,
    /// `output_rgba` is a colour draped on the heights (the Color layer), not a flat output.
    pub draped: bool,
    /// Height range of the displayed heights.
    pub range: (f32, f32),
    pub picker: Option<Picker>,
    /// The vertical exaggeration applied to the heights.
    pub exaggeration: f64,
}

impl Scene {
    /// Every height page of the GPU levels, coarsest level first (cut in the prepare job, so
    /// the UI thread only uploads).
    pub fn height_pages(&self) -> Vec<(PageId, Vec<f32>)> {
        self.layout
            .page_ids()
            .into_iter()
            .rev()
            .filter_map(|id| self.levels.page(id).ok().map(|t| (id, t)))
            .collect()
    }

    /// The level field the light maps are computed on (the finest of at most 2K pixels).
    pub fn light_field(&self) -> Option<&Field> {
        self.layout
            .levels()
            .filter_map(|l| self.levels.level(l))
            .find(|f| f.region.w.max(f.region.h) <= LIGHT_MAP_CAP)
    }

    /// Colour pages for `src`.
    pub fn color_pages(&self, src: ColorSource) -> Vec<(PageId, Vec<u8>)> {
        let mut out = Vec::new();
        for l in self.layout.levels() {
            let Some(h) = self.levels.level(l) else {
                continue;
            };
            let (rgba, region) = match (src, &self.output_rgba, self.output_region) {
                (ColorSource::Output, Some(rgba), Some(r)) => {
                    let f = (1u32 << (l - self.layout.min_level)).max(1);
                    if f == 1 {
                        (rgba.as_ref().clone(), r)
                    } else {
                        // box-filter the RGBA of the finest level (in linear 0..255, fine for a preview)
                        let mut fld = Field::with_channels(FieldKind::Scalar, r, 4);
                        for (d, s) in fld.data_mut().iter_mut().zip(rgba.iter()) {
                            *d = f32::from(*s);
                        }
                        let c = reduce(&fld, f);
                        (
                            c.data()
                                .iter()
                                .map(|v| v.round().clamp(0.0, 255.0) as u8)
                                .collect(),
                            c.region,
                        )
                    }
                }
                (ColorSource::Output, _, _) => continue,
                _ => (level_colors(h, src, self.range), h.region),
            };
            for id in self.layout.pages_of_level(l) {
                if let Ok(p) = self.layout.extract_page(id, &region, &rgba, 4) {
                    out.push((id, p));
                }
            }
        }
        out
    }
}

/// Test helper: [`prepare_scene_draped`] with port "" (no default display) and no drape.
#[cfg(test)]
pub fn prepare_scene(shown: &Shown, caps: &Caps, exaggeration: f64) -> Result<Scene, String> {
    prepare_scene_for(shown, "", caps, exaggeration)
}

/// Test helper: [`prepare_scene_draped`] without a drape.
#[cfg(test)]
pub fn prepare_scene_for(
    shown: &Shown,
    port: &str,
    caps: &Caps,
    exaggeration: f64,
) -> Result<Scene, String> {
    prepare_scene_draped(shown, port, None, caps, exaggeration)
}

/// `f` on the grid of a coarser level: `factor` pixels become one ([`box_down`]). A strip that is
/// narrower than one block of `factor` pixels gets the mean of the pixels that exist, like the
/// height levels ([`TerrainLevels::build`]).
fn reduce(f: &Field, factor: u32) -> Field {
    if let Ok(c) = box_down(f, factor) {
        return c;
    }
    let r = f.region;
    let coarse = Region {
        origin: r.origin,
        px: r.px * f64::from(factor),
        w: r.w.div_ceil(factor),
        h: r.h.div_ceil(factor),
    };
    let mut out = Field::with_channels(f.kind, coarse, f.channels);
    let ch = f.channels.max(1) as usize;
    let block = |i: usize, len: u32| {
        let at = i as u32 * factor;
        at..(at + factor).min(len)
    };
    for (i, d) in out.data_mut().iter_mut().enumerate() {
        let (px, c) = (i / ch, (i % ch) as u8);
        let (x, y) = (px % coarse.w as usize, px / coarse.w as usize);
        let (mut sum, mut n) = (0.0f64, 0u32);
        for yy in block(y, r.h) {
            for xx in block(x, r.w) {
                sum += f64::from(f.get_clamped(i64::from(xx), i64::from(yy), c));
                n += 1;
            }
        }
        *d = (sum / f64::from(n.max(1))) as f32;
    }
    out
}

/// The colour `color` on the grid of `region` (the drape on the shown heights): as is on the
/// same region, else resampled smoothly (area average going down). A colour of another grid
/// comes from a tiled rung, which keeps the colour of the last direct rung.
pub fn drape_onto(color: &Field, region: Region) -> Result<Field, String> {
    adapt_field(color, region, Upsample::Smooth, None).map_err(|e| e.to_string())
}

/// Build the scene of a rung of output port `port` (in a job): exaggeration applied, levels,
/// output colours, picker. A flat output takes the port's default display
/// ([`output_colors_for`]); port "" has none. With the colour `drape` (the Color layer) on a
/// height, its colours go into the scene's colour pages.
pub fn prepare_scene_draped(
    shown: &Shown,
    port: &str,
    drape: Option<&Field>,
    caps: &Caps,
    exaggeration: f64,
) -> Result<Scene, String> {
    let (height, color) = match shown {
        Shown::Height(f) => {
            let mut h = Field::new(FieldKind::Height, f.region);
            let ch = f.channels.max(1) as usize;
            let k = exaggeration as f32;
            for (d, s) in h.data_mut().iter_mut().zip(f.data().chunks(ch)) {
                *d = if s[0].is_finite() { s[0] * k } else { 0.0 };
            }
            let draped = match drape {
                Some(c) => Some(Arc::new(drape_onto(c, f.region)?)),
                None => None,
            };
            (h, draped)
        }
        Shown::Flat(f) => (
            Field::filled(FieldKind::Height, f.region, 0.0),
            Some(f.clone()),
        ),
        Shown::Nothing(m) => return Err(m.clone()),
    };
    let layout = TerrainLayout::fitted(height.region, caps.page_px, caps.max_texture_px)
        .map_err(|e| e.to_string())?;
    let levels = TerrainLevels::build(&layout, &height).map_err(|e| e.to_string())?;
    let finest = levels.level(layout.min_level).ok_or("no GPU level")?;
    let range = finest.min_max(0).unwrap_or((0.0, 1.0));
    let (output_rgba, output_region) = match color {
        Some(c) => {
            let target = layout.level_region(layout.min_level);
            let c = if c.region.same_grid(&target) {
                (*c).clone()
            } else {
                reduce(&c, 1 << layout.min_level)
            };
            let rgba = if drape.is_some() {
                output_colors(&c)
            } else {
                output_colors_for(port, &c)
            };
            (Some(Arc::new(rgba)), Some(c.region))
        }
        None => (None, None),
    };
    // the finest GPU level of a very narrow strip can be one pixel wide: pick on the full grid
    let picker = Picker::new(finest).or_else(|_| Picker::new(&height)).ok();
    Ok(Scene {
        layout,
        levels,
        draped: drape.is_some() && output_rgba.is_some(),
        output_rgba,
        output_region,
        range,
        picker,
        exaggeration,
    })
}

/// The finest GPU level of a tiled rung, filled tile by tile.
pub struct Mirror {
    pub layout: TerrainLayout,
    pub field: Field,
}

impl Mirror {
    /// A mirror of `layout`'s finest level, filled from `seed` (the terrain on screen,
    /// sampled at the nearest pixel; zero without a seed).
    pub fn new(layout: TerrainLayout, seed: Option<&Field>) -> Self {
        let r = layout.level_region(layout.min_level);
        let field = match seed {
            Some(s) if s.region.px > 0.0 => {
                let sp = s.region.px;
                let (so, ro) = (s.region.origin, r.origin);
                Field::from_fn(FieldKind::Height, r, |x, y, _| {
                    let wx = ro.x + (f64::from(x) + 0.5) * r.px;
                    let wy = ro.y + (f64::from(y) + 0.5) * r.px;
                    let sx = ((wx - so.x) / sp).floor() as i64;
                    let sy = ((wy - so.y) / sp).floor() as i64;
                    s.get_clamped(sx, sy, 0)
                })
            }
            _ => Field::filled(FieldKind::Height, r, 0.0),
        };
        Mirror { layout, field }
    }

    /// The pages of every GPU level, coarsest level first.
    pub fn all_pages(&self) -> Vec<(PageId, Vec<f32>)> {
        let mut out = Vec::new();
        for l in self.layout.levels().rev() {
            let f = 1u32 << (l - self.layout.min_level);
            let coarse;
            let lf = if f == 1 {
                &self.field
            } else {
                coarse = reduce(&self.field, f);
                &coarse
            };
            for id in self.layout.pages_of_level(l) {
                if let Ok(p) = self.layout.height_page(id, lf) {
                    out.push((id, p));
                }
            }
        }
        out
    }

    /// Put a tile (level-0 heights, already exaggerated) in and return the pages of the finest
    /// GPU level it touches (coarser levels wait for the assembled rung).
    pub fn add_tile(&mut self, tile: &Field) -> Vec<(PageId, Vec<f32>)> {
        let f = 1u32 << self.layout.min_level;
        let block = reduce(tile, f);
        let _ = self.field.paste(&block);
        let l = self.layout.min_level;
        let mut out = Vec::new();
        for id in self.layout.pages_of_level(l) {
            let pr = self.layout.page_region_with_gutter(id);
            if pr.intersect(&block.region).is_some()
                && let Ok(t) = self.layout.height_page(id, &self.field)
            {
                out.push((id, t));
            }
        }
        out
    }
}

/// Light maps of a terrain (in a job): (ao, lit), each `None` when not wanted.
pub fn light_maps(
    h: &Field,
    sun: SunDir,
    softness_deg: f64,
    want: (bool, bool),
) -> Result<(Option<Field>, Option<Field>), String> {
    let r = h.region;
    let ao = if want.0 {
        let radius =
            (r.px * f64::from(r.w.max(r.h)) / 8.0).clamp(r.px * 4.0, AO_RADIUS_M.max(r.px * 4.0));
        let p = HorizonParams::for_quality(terrane_core::ctx::Quality::Draft, radius);
        Some(
            horizon_scan(h, r, None, &p, None)
                .map_err(|e| e.to_string())?
                .ao,
        )
    } else {
        None
    };
    let lit = if want.1 {
        let p = SunShadowParams {
            sun,
            disc_radius_deg: softness_deg,
            window_px: u32::MAX,
        };
        Some(sun_shadow(h, r, None, &p, None).map_err(|e| e.to_string())?)
    } else {
        None
    };
    Ok((ao, lit))
}

/// Height pages with gutters, as uploaded.
type HeightPages = Vec<(PageId, Vec<f32>)>;

enum Done {
    Prepared {
        epoch: u64,
        /// The scene and its height pages (coarsest level first), cut in the job.
        result: Result<(Arc<Scene>, HeightPages), String>,
    },
    Colors {
        epoch: u64,
        scene: u64,
        src: Option<ColorSource>,
        pages: Vec<(PageId, Vec<u8>)>,
    },
    Light {
        epoch: u64,
        scene: u64,
        key: LightKey,
        result: Result<(Option<Field>, Option<Field>), String>,
    },
    Sky {
        key: (u64, u64),
        sky: Box<SkyLighting>,
    },
    Tile {
        epoch: u64,
        mirror: Box<Mirror>,
        pages: Vec<(PageId, Vec<f32>)>,
    },
    Overlay {
        kind: OverlayKind,
        serial: u64,
        ready: OverlayReady,
    },
    Reference {
        path: PathBuf,
        result: Result<(Arc<Vec<u8>>, [u32; 2]), String>,
    },
    Panicked(String),
}

/// The kinds of overlay, each with its own job serial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OverlayKind {
    Water = 0,
    Mask = 1,
    Points = 2,
    Paths = 3,
}

/// An overlay prepared in a job.
enum OverlayReady {
    Water(Option<WaterMap>),
    Mask(Option<MaskImage>),
    Points(PreparedPoints),
    Paths(Vec<LineVertex>),
}

/// The reference image of the renderer (A8's overlay, drawn by V2).
#[derive(Default)]
struct RefState {
    /// The file being read.
    loading: Option<PathBuf>,
    /// The last file read: path, RGBA8 and size.
    image: Option<(PathBuf, Arc<Vec<u8>>, [u32; 2])>,
    /// A file that could not be read (not tried again until the path changes).
    failed: Option<PathBuf>,
    /// What the renderer has: path, rect bits, opacity bits.
    applied: Option<(PathBuf, [u64; 4], u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LightKey {
    sun: (f64, f64),
    softness: f64,
    want: (bool, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RungKey {
    generation: u64,
    res: u32,
    exaggeration: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RenderKey {
    camera: CameraState,
    globe: Option<GlobeCameraState>,
    settings: ViewSettings,
    size: [u32; 2],
    generation: u64,
}

/// The tiled rung being filled.
struct Fill {
    generation: u64,
    res: u32,
    done: usize,
    total: usize,
    /// Tiles waiting for the mirror (the mirror is in a job while `busy`).
    queue: VecDeque<PreviewTile>,
    mirror: Option<Box<Mirror>>,
    busy: bool,
}

/// The message of a job that panicked.
const PANICKED: &str = "a viewport job panicked";

/// The result of `job`; a panic is an error. The jobs that the view waits for use it: without a
/// result of their own kind the view would wait for ever.
fn no_panic<T>(job: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(AssertUnwindSafe(job)).unwrap_or_else(|_| Err(PANICKED.into()))
}

/// What the engine bridge says about its preview requests.
#[derive(Clone, Copy, Debug)]
struct PreviewNow {
    /// No request runs.
    idle: bool,
    /// Generation of the newest request.
    issued: u64,
    /// Generation and resolution of the newest picture.
    latest: Option<(u64, u32)>,
}

impl PreviewNow {
    fn of(app: &AppState) -> Self {
        let b = &app.bridge;
        PreviewNow {
            idle: b.is_idle(),
            issued: b.generation_issued(),
            latest: b.latest().map(|l| (l.generation, l.res)),
        }
    }
}

/// The viewport backend on the host's wgpu device.
pub struct RenderBridge {
    rs: egui_wgpu::RenderState,
    renderer: Option<ViewRenderer>,
    caps: Caps,
    adapter: String,
    error: Option<String>,
    target: Option<OffscreenTarget>,
    texture: Option<egui::TextureId>,
    last_render: Option<RenderKey>,
    renders: u64,
    triangles: u64,
    render_size: [u32; 2],
    pool: Option<Arc<EvalPool>>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    jobs: usize,
    /// Terrain epoch: every prepared rung and every new layout of a tiled rung; results of
    /// older epochs are dropped.
    epoch: u64,
    scene: Option<Arc<Scene>>,
    /// Counts the scenes put on screen; light and colour results of another scene are dropped
    /// (a filled rung keeps the epoch, so the epoch alone does not tell).
    scene_serial: u64,
    shown_key: Option<RungKey>,
    preparing: Option<RungKey>,
    message: Option<String>,
    uploads: VecDeque<(PageId, Vec<f32>)>,
    /// Colour pages waiting for upload (coarsest level first), after the height pages.
    color_uploads: VecDeque<(PageId, Vec<u8>)>,
    resident: std::collections::BTreeSet<PageId>,
    colors: Option<ColorSource>,
    color_job: bool,
    light: LightMapState,
    light_key: Option<LightKey>,
    light_job: Option<LightKey>,
    sky_key: (u64, u64),
    sky_job: Option<(u64, u64)>,
    fill: Option<Fill>,
    view: ViewOptions,
    /// Counts changes of the scene's light, colour and sky (part of the render key).
    content: u64,
    /// The sun's light of `sky_key`, before the display mode.
    sky_base: Option<Box<SkyLighting>>,
    /// The sun, mode and even light of the light the renderer has.
    sky_applied: Option<((u64, u64), DisplayMode, bool)>,
    /// See [`RenderBridge::measured_ms`].
    measured_ms: Option<f64>,
    /// Whether the scene on screen is a height terrain overlays can be drawn on.
    scene_base: bool,
    /// `scene_base` of the rung being prepared.
    preparing_base: bool,
    /// The rung shown as an overlay last.
    overlay_key: Option<RungKey>,
    /// Document revision of the water and mask overlays.
    overlay_revision: u64,
    /// Job serial per [`OverlayKind`] (older results are dropped).
    overlay_serial: [u64; 4],
    /// The water depth on screen.
    water_src: Option<WaterSource>,
    /// The height that the water depth on screen came with (metres); `None`: the depth stands
    /// on the terrain on screen.
    water_height: Option<Arc<Field>>,
    /// The rung whose further outputs (the water next to the viewed height, HA1) were applied.
    also_key: Option<RungKey>,
    mask_on: bool,
    points_on: bool,
    path_lines: Vec<LineVertex>,
    grid_lines: Vec<LineVertex>,
    /// Bounds the grid lines were made for (`None`: no grid).
    grid_key: Option<[u64; 4]>,
    reference: RefState,
    /// The document's world sea level (metres; the Topographic sea).
    sea_level: f32,
    /// The colour to drape on the next height rung (the Color layer; see
    /// [`RenderBridge::set_drape`]).
    drape: Option<Arc<Field>>,
    /// Colour pages uploaded since the renderer's colour pages were last cleared.
    color_pages: u32,
    /// Draws the window when a job is ready (`None`: a host without a window).
    wake: Option<Wake>,
    /// Asks whether the device is lost (`None`: a host that cannot say).
    lost: Option<LostCheck>,
    /// The device was lost, and what was sent to it until then. Nothing is drawn any more.
    stopped: Option<UploadStats>,
}

impl RenderBridge {
    /// A bridge on `rs` with the caps of its adapter (`measured_ms`: A0's software frame time of
    /// 150k triangles, if known).
    pub fn new(rs: &egui_wgpu::RenderState, measured_ms: Option<f64>) -> Self {
        let caps = Caps::for_adapter(&rs.adapter.get_info(), measured_ms);
        let mut b = Self::with_caps(rs, caps);
        b.measured_ms = measured_ms.filter(|_| caps.software);
        b
    }

    /// The bridge's caps (software mode, triangle budget, render scale).
    pub fn caps(&self) -> &Caps {
        &self.caps
    }

    /// The software frame time of 150k triangles the triangle budget came from (`None`: the
    /// starting budget, or hardware mode).
    pub fn measured_ms(&self) -> Option<f64> {
        self.measured_ms
    }

    /// What was sent to the GPU for the 3D view, and how much is there now.
    pub fn upload_stats(&self) -> UploadStats {
        let now = self.renderer.as_ref().map(|r| r.upload_stats());
        now.or(self.stopped).unwrap_or_default()
    }

    /// A bridge with given caps (tests use small pages).
    pub fn with_caps(rs: &egui_wgpu::RenderState, caps: Caps) -> Self {
        let info = rs.adapter.get_info();
        let renderer = ViewRenderer::new(&rs.device, &rs.queue, TARGET_FORMAT, caps);
        let (tx, rx) = unbounded();
        let d = ViewOptions::default();
        Self {
            rs: rs.clone(),
            renderer: Some(renderer),
            caps,
            adapter: info.name,
            error: None,
            target: None,
            texture: None,
            last_render: None,
            renders: 0,
            triangles: 0,
            render_size: [0, 0],
            pool: None,
            tx,
            rx,
            jobs: 0,
            epoch: 0,
            scene: None,
            scene_serial: 0,
            shown_key: None,
            preparing: None,
            message: None,
            uploads: VecDeque::new(),
            color_uploads: VecDeque::new(),
            resident: Default::default(),
            colors: None,
            color_job: false,
            light: LightMapState::None,
            light_key: None,
            light_job: None,
            sky_key: (u64::MAX, u64::MAX),
            sky_job: None,
            fill: None,
            view: d,
            content: 0,
            sky_base: None,
            sky_applied: None,
            measured_ms: None,
            scene_base: false,
            preparing_base: false,
            overlay_key: None,
            overlay_revision: 0,
            overlay_serial: [0; 4],
            water_src: None,
            water_height: None,
            also_key: None,
            mask_on: false,
            points_on: false,
            path_lines: Vec::new(),
            grid_lines: Vec::new(),
            grid_key: None,
            reference: RefState::default(),
            sea_level: 0.0,
            drape: None,
            color_pages: 0,
            wake: None,
            lost: None,
            stopped: None,
        }
    }

    fn spawn(&mut self, job: impl FnOnce() -> Done + Send + 'static) {
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        let run = move || {
            let d = std::panic::catch_unwind(AssertUnwindSafe(job))
                .unwrap_or_else(|_| Done::Panicked(PANICKED.into()));
            let _ = tx.send(d);
            // The next job of a picture starts in a frame, so do not wait for one.
            if let Some(wake) = wake {
                wake();
            }
        };
        self.jobs += 1;
        match &self.pool {
            Some(p) => p.spawn(run),
            None => run(), // no pool yet (tests): run here
        }
    }

    fn new_layout(&mut self, layout: &TerrainLayout) -> bool {
        let r = layout.region();
        let Some(rd) = self.renderer.as_mut() else {
            return false;
        };
        match rd.set_terrain_layout(r) {
            Ok(l) => {
                if l != *layout {
                    self.error = Some("The viewport pages do not match the terrain.".into());
                    return false;
                }
                true
            }
            Err(e) => {
                self.error = Some(format!("The terrain does not fit the viewport: {e}"));
                false
            }
        }
    }

    /// Take the result of a finished job. Light maps, colours and the sky do not all move the
    /// renderer's generation, so every result counts as new content.
    fn apply_done(&mut self, d: Done) {
        self.jobs = self.jobs.saturating_sub(1);
        self.content += 1;
        match d {
            Done::Prepared { epoch, result } => self.apply_prepared(epoch, result),
            Done::Colors {
                epoch,
                scene,
                src,
                pages,
            } => self.apply_colors(epoch, scene, src, pages),
            Done::Light {
                epoch,
                scene,
                key,
                result,
            } => self.apply_light(epoch, scene, key, result),
            Done::Sky { key, sky } => {
                self.sky_job = None;
                self.sky_base = Some(sky);
                self.sky_key = key;
            }
            Done::Tile {
                epoch,
                mirror,
                pages,
            } => self.apply_tile(epoch, mirror, pages),
            Done::Overlay {
                kind,
                serial,
                ready,
            } => self.apply_overlay(kind, serial, ready),
            Done::Reference { path, result } => self.apply_reference(path, result),
            Done::Panicked(m) => {
                self.error = Some(m);
                // the mirror can be lost with its job: the next tile starts a new fill
                self.fill = None;
            }
        }
    }

    /// A prepared rung: its scene replaces the shown one (a new page layout when it changed)
    /// and its height pages queue for upload; colours and light maps start again. A failed
    /// preparation clears the terrain and shows its message.
    fn apply_prepared(&mut self, epoch: u64, result: Result<(Arc<Scene>, HeightPages), String>) {
        if epoch != self.epoch {
            return;
        }
        let key = self.preparing.take();
        match result {
            Ok((scene, pages)) => {
                // The renderer's layout, not the last scene's: a tiled rung may have
                // set up its own layout since.
                let same = self.renderer.as_ref().and_then(|r| r.layout()) == Some(&scene.layout);
                if !same {
                    self.resident.clear();
                    if !self.new_layout(&scene.layout) {
                        return;
                    }
                }
                self.uploads = pages.into();
                self.scene = Some(scene);
                self.scene_base = self.preparing_base;
                self.scene_serial += 1;
                self.shown_key = key;
                self.message = None;
                self.colors = None;
                self.light_key = None;
                self.light = LightMapState::None;
                self.color_uploads.clear();
                if let Some(rd) = self.renderer.as_mut() {
                    rd.clear_color_pages();
                    self.color_pages = 0;
                    rd.set_light_maps(None, None);
                }
            }
            Err(m) => {
                self.message = Some(m);
                self.shown_key = key;
                self.scene = None;
                self.scene_base = false;
                self.scene_serial += 1;
                self.resident.clear();
                self.uploads.clear();
                self.color_uploads.clear();
                if let Some(rd) = self.renderer.as_mut() {
                    rd.clear_terrain();
                }
            }
        }
    }

    /// The colour pages of the shown scene.
    fn apply_colors(
        &mut self,
        epoch: u64,
        scene: u64,
        src: Option<ColorSource>,
        pages: Vec<(PageId, Vec<u8>)>,
    ) {
        self.color_job = false;
        if epoch != self.epoch || scene != self.scene_serial || !self.scene_has_the_pages() {
            return;
        }
        if let Some(rd) = self.renderer.as_mut() {
            rd.clear_color_pages();
            self.color_pages = 0;
        }
        // Uploaded a few per frame, coarsest level first (a missing page shows the
        // next coarser level's colours meanwhile).
        self.color_uploads = pages.into_iter().rev().collect();
        self.colors = src;
    }

    /// The light maps of the shown scene (an error is reported and the terrain stays unlit).
    fn apply_light(
        &mut self,
        epoch: u64,
        scene: u64,
        key: LightKey,
        result: Result<(Option<Field>, Option<Field>), String>,
    ) {
        self.light_job = None;
        if epoch != self.epoch || scene != self.scene_serial {
            return;
        }
        match result {
            Ok((ao, lit)) => {
                if let Some(rd) = self.renderer.as_mut() {
                    rd.set_light_maps(ao.as_ref(), lit.as_ref());
                }
                self.light_key = Some(key);
                self.light = if key.want == (false, false) {
                    LightMapState::None
                } else {
                    LightMapState::Ready
                };
            }
            Err(e) => {
                self.light_key = Some(key);
                self.light = LightMapState::None;
                self.error = Some(format!("Light maps: {e}"));
            }
        }
    }

    /// A tile filled into the mirror: its pages replace queued copies, after the coarser seed
    /// pages.
    fn apply_tile(&mut self, epoch: u64, mirror: Box<Mirror>, pages: HeightPages) {
        let Some(f) = self.fill.as_mut() else { return };
        if epoch != self.epoch {
            return;
        }
        f.busy = false;
        f.mirror = Some(mirror);
        for p in pages {
            match self.uploads.iter_mut().find(|(id, _)| *id == p.0) {
                Some(q) => *q = p,
                None => self.uploads.push_back(p),
            }
        }
    }

    /// A prepared overlay, unless a newer job of its kind started since.
    fn apply_overlay(&mut self, kind: OverlayKind, serial: u64, ready: OverlayReady) {
        if serial != self.overlay_serial[kind as usize] {
            return;
        }
        let Some(rd) = self.renderer.as_mut() else {
            return;
        };
        match ready {
            OverlayReady::Water(m) => rd.set_water_map(m),
            OverlayReady::Mask(m) => rd.set_overlay_mask_image(m.as_ref()),
            OverlayReady::Points(p) => rd.set_prepared_points(p),
            OverlayReady::Paths(l) => {
                self.path_lines = l;
                self.push_lines();
            }
        }
    }

    /// A loaded reference image, unless another one was asked for since.
    fn apply_reference(&mut self, path: PathBuf, result: Result<(Arc<Vec<u8>>, [u32; 2]), String>) {
        if self.reference.loading.as_ref() != Some(&path) {
            return;
        }
        self.reference.loading = None;
        match result {
            Ok((rgba, size)) => {
                self.reference.image = Some((path, rgba, size));
                self.reference.failed = None;
            }
            Err(e) => {
                crate::log::warn(&format!("reference overlay: {e}"));
                self.reference.failed = Some(path);
            }
        }
    }

    /// Lines to the renderer: the grid, then the viewed paths (with the Points and curves
    /// layer).
    fn push_lines(&mut self) {
        let mut all = self.grid_lines.clone();
        if self.view.layer_shown(ViewLayer::Points) {
            all.extend_from_slice(&self.path_lines);
        }
        if self.view.globe_shown() {
            all = split_draped_lines(&all, self.terrain_extent() / GLOBE_LINE_SPLIT_PER_WIDTH);
        }
        if let Some(rd) = self.renderer.as_mut() {
            rd.draw_lines(&all);
        }
    }

    /// Prepare `o` in a job and put it on the terrain (`revision`: the document's edit counter
    /// of the output).
    fn set_overlay(&mut self, o: Overlay, revision: u64) {
        let caps = self.caps;
        type Job = Box<dyn FnOnce() -> OverlayReady + Send>;
        let (kind, job): (OverlayKind, Job) = match o {
            Overlay::Water(f) => return self.set_water(f, None, revision),
            Overlay::Mask(f) => {
                self.overlay_revision = revision;
                self.mask_on = true;
                (
                    OverlayKind::Mask,
                    Box::new(move || {
                        let cap = MASK_CAP.min(caps.max_texture_px);
                        OverlayReady::Mask(MaskImage::from_field(&f, DEFAULT_MASK_COLOR, cap))
                    }),
                )
            }
            Overlay::Points(p) => {
                self.points_on = true;
                (
                    OverlayKind::Points,
                    Box::new(move || {
                        OverlayReady::Points(PreparedPoints::build(&ground_layers(p, POINT_COLOR)))
                    }),
                )
            }
            Overlay::Paths(p) => {
                let extent = self.terrain_extent();
                (
                    OverlayKind::Paths,
                    Box::new(move || OverlayReady::Paths(path_lines(&p, extent))),
                )
            }
        };
        self.overlay_serial[kind as usize] += 1;
        let serial = self.overlay_serial[kind as usize];
        self.spawn(move || Done::Overlay {
            kind,
            serial,
            ready: job(),
        });
    }

    /// Prepare the water surface of `water` in a job: on `height` (the height it came with, in
    /// metres), else on the terrain on screen.
    fn set_water(&mut self, water: WaterSource, height: Option<Arc<Field>>, revision: u64) {
        let ground = match (&height, &self.scene) {
            (Some(h), _) => WaterGround::Height(h.clone()),
            (None, Some(s)) => WaterGround::Scene(s.clone()),
            (None, None) => return self.clear_water(),
        };
        self.overlay_revision = revision;
        self.water_src = Some(water.clone());
        self.water_height = height;
        let (caps, k) = (self.caps, self.view.shown_exaggeration());
        self.overlay_serial[OverlayKind::Water as usize] += 1;
        let serial = self.overlay_serial[OverlayKind::Water as usize];
        self.spawn(move || Done::Overlay {
            kind: OverlayKind::Water,
            serial,
            ready: OverlayReady::Water(water_map(&water, &ground, k, &caps)),
        });
    }

    /// The longer side of the terrain on screen in metres.
    fn terrain_extent(&self) -> f64 {
        self.renderer.as_ref().map_or(1.0, |rd| {
            let b = rd.scene_bounds();
            (b.max - b.min).truncate().max_element()
        })
    }

    /// Remove the points and paths (they belong to the output shown).
    fn clear_geometry_overlays(&mut self) {
        // a job still preparing them is dropped
        self.overlay_serial[OverlayKind::Points as usize] += 1;
        self.overlay_serial[OverlayKind::Paths as usize] += 1;
        if self.points_on {
            self.points_on = false;
            if let Some(rd) = self.renderer.as_mut() {
                rd.set_prepared_points(PreparedPoints::default());
            }
        }
        if !self.path_lines.is_empty() {
            self.path_lines.clear();
            self.push_lines();
        }
    }

    /// Remove the water and the overlay mask.
    fn clear_surface_overlays(&mut self) {
        if self.water_src.is_some() {
            self.clear_water();
        }
        if self.mask_on {
            self.mask_on = false;
            self.overlay_serial[OverlayKind::Mask as usize] += 1;
            if let Some(rd) = self.renderer.as_mut() {
                rd.set_overlay_mask_image(None);
            }
        }
    }

    /// The grid lines for the look and the terrain on screen.
    fn want_grid(&mut self) {
        let bounds = self
            .renderer
            .as_ref()
            .filter(|rd| rd.layout().is_some())
            .map(|rd| rd.scene_bounds());
        let key = match bounds {
            Some(b) if self.view.grid => Some([
                b.min.x.to_bits(),
                b.min.y.to_bits(),
                b.max.x.to_bits(),
                b.max.y.to_bits(),
            ]),
            _ => None,
        };
        if key == self.grid_key {
            return;
        }
        self.grid_key = key;
        self.grid_lines = match bounds {
            Some(b) if key.is_some() => grid_lines(b.min.truncate(), b.max.truncate(), GRID_COLOR),
            _ => Vec::new(),
        };
        self.push_lines();
    }

    /// The reference image of the document (A8's settings) for the renderer: read in a job,
    /// placed and faded as the settings say; removed when View > Reference overlay is off.
    fn want_reference(&mut self, app: &AppState) {
        let want = if self.view.reference {
            ReferenceSettings::of(app).map(|s| (s.file(app.doc.path.as_deref()), s))
        } else {
            None
        };
        self.set_reference_from(want);
    }

    /// [`RenderBridge::want_reference`] for a file and its settings (`None`: no overlay).
    pub fn set_reference_from(&mut self, want: Option<(PathBuf, ReferenceSettings)>) {
        let Some((file, s)) = want else {
            self.drop_reference();
            return;
        };
        let loaded = self
            .reference
            .image
            .as_ref()
            .filter(|(p, _, _)| *p == file)
            .map(|(_, rgba, size)| (rgba.clone(), *size));
        let Some((rgba, size)) = loaded else {
            self.drop_reference();
            if self.reference.loading.as_ref() != Some(&file)
                && self.reference.failed.as_ref() != Some(&file)
            {
                self.reference.loading = Some(file.clone());
                self.spawn(move || Done::Reference {
                    result: load_reference(&file, REFERENCE_CAP)
                        .map(|(rgba, size)| (Arc::new(rgba), size)),
                    path: file,
                });
            }
            return;
        };
        let r = s.drect();
        let key = (
            file,
            [
                r.min.x.to_bits(),
                r.min.y.to_bits(),
                r.max.x.to_bits(),
                r.max.y.to_bits(),
            ],
            s.opacity.to_bits(),
        );
        if self.reference.applied.as_ref() == Some(&key) {
            return;
        }
        let Some(rd) = self.renderer.as_mut() else {
            return;
        };
        match ReferenceImage::new(rgba, size, DRect::new(r.min, r.max), s.opacity) {
            Ok(img) => {
                rd.set_reference(Some(img));
                self.reference.applied = Some(key);
            }
            Err(e) => {
                rd.set_reference(None);
                self.reference.applied = None;
                self.reference.image = None;
                self.reference.failed = Some(key.0);
                crate::log::warn(&format!("reference overlay: {e}"));
            }
        }
    }

    fn drop_reference(&mut self) {
        if self.reference.applied.take().is_some()
            && let Some(rd) = self.renderer.as_mut()
        {
            rd.set_reference(None);
        }
    }

    /// Tiles of a rung above 4096: start the fill on the first one, then feed the mirror.
    fn take_tiles(&mut self, app: &mut AppState) {
        let mut tiles = app.bridge.take_tiles();
        if self.scene_base {
            // an overlay output (a water depth) is drawn on the terrain once whole, not as tiles
            let view = self.view;
            tiles.retain(|t| overlay_of(&t.target.port, &t.data, &view).is_none());
        }
        let world = app.doc.project.world.clone();
        self.feed_tiles(tiles, |res| world.preview_region(res));
    }

    /// Tiles of a tiled rung (`region_of(res)`: the terrain region of a rung): the first tile
    /// of a new rung sets its page layout up (seeded from the terrain on screen), then each
    /// tile goes into the finest level's mirror in a job and its pages are uploaded first.
    pub fn feed_tiles(&mut self, tiles: Vec<PreviewTile>, region_of: impl Fn(u32) -> Region) {
        for t in tiles {
            if !matches!(&t.data, Data::Field(f) if f.kind == FieldKind::Height) {
                continue;
            }
            let fresh = self
                .fill
                .as_ref()
                .is_none_or(|f| f.generation != t.generation || f.res != t.res);
            if fresh {
                let region = region_of(t.res);
                let Ok(layout) =
                    TerrainLayout::fitted(region, self.caps.page_px, self.caps.max_texture_px)
                else {
                    continue;
                };
                self.epoch += 1;
                self.preparing = None;
                self.resident.clear();
                self.uploads.clear();
                self.color_uploads.clear();
                if !self.new_layout(&layout) {
                    continue;
                }
                self.fill = Some(Fill {
                    generation: t.generation,
                    res: t.res,
                    done: 0,
                    total: t.total,
                    queue: VecDeque::new(),
                    mirror: None,
                    busy: true,
                });
                self.light = LightMapState::None;
                // The mirror and every level's pages from the terrain on screen, in a job
                // (coarsest level first, so the terrain stays whole while the rung fills).
                let scene = self.scene.clone();
                let epoch = self.epoch;
                self.spawn(move || {
                    let seed = scene
                        .as_ref()
                        .and_then(|s| s.levels.level(s.layout.min_level));
                    let mirror = Mirror::new(layout, seed);
                    let pages = mirror.all_pages();
                    Done::Tile {
                        epoch,
                        mirror: Box::new(mirror),
                        pages,
                    }
                });
            }
            if let Some(f) = self.fill.as_mut() {
                f.total = t.total;
                f.queue.push_back(t);
            }
        }
        self.feed_next();
    }

    /// Feed the next queued tile to the mirror (one job at a time).
    fn feed_next(&mut self) {
        let epoch = self.epoch;
        let k = self.view.shown_exaggeration() as f32;
        let next = self.fill.as_mut().and_then(|f| {
            if f.busy {
                return None;
            }
            let t = f.queue.pop_front()?;
            let m = f.mirror.take()?;
            f.busy = true;
            f.done = t.done;
            Some((t, m))
        });
        if let Some((t, mut mirror)) = next {
            self.spawn(move || {
                let pages = match &t.data {
                    Data::Field(f) => {
                        let mut h = Field::new(FieldKind::Height, f.region);
                        let ch = f.channels.max(1) as usize;
                        for (d, s) in h.data_mut().iter_mut().zip(f.data().chunks(ch)) {
                            *d = if s[0].is_finite() { s[0] * k } else { 0.0 };
                        }
                        mirror.add_tile(&h)
                    }
                    _ => Vec::new(),
                };
                Done::Tile {
                    epoch,
                    mirror,
                    pages,
                }
            });
        }
    }

    fn take_rung(&mut self, app: &AppState) {
        let Some(latest) = app.bridge.latest() else {
            return;
        };
        let (generation, res, revision) = (latest.generation, latest.res, latest.revision);
        let port = latest.target.port.clone();
        let data = latest.data.clone();
        let also = latest.also.clone();
        let color = latest.color().cloned();
        self.set_drape(color.as_ref());
        self.show_output_with(generation, res, &port, revision, &data, &also);
    }

    /// [`RenderBridge::show_output`] with the further outputs of the viewed node from the same
    /// rung (HA1): when the viewed output is a height and View > Water is on, the water depth
    /// among `also` is drawn on it; a rung without one removes the water (a node without water
    /// shows none). Anything else is left to `show_output`.
    pub fn show_output_with(
        &mut self,
        generation: u64,
        res: u32,
        port: &str,
        revision: u64,
        data: &Data,
        also: &[(String, Data)],
    ) {
        self.show_output(generation, res, port, revision, data);
        let height = matches!(data, Data::Field(f) if f.kind == FieldKind::Height)
            && port != WATER_DEPTH_PORT;
        if !height || !self.view.water {
            return;
        }
        let key = RungKey {
            generation,
            res,
            exaggeration: self.view.shown_exaggeration().to_bits(),
        };
        if self.also_key == Some(key) {
            return;
        }
        self.also_key = Some(key);
        match (water_of(also, &self.view), data) {
            (Some(water), Data::Field(h)) => self.set_water(water, Some(h.clone()), revision),
            _ => self.clear_water(),
        }
    }

    /// Remove the water.
    fn clear_water(&mut self) {
        self.overlay_serial[OverlayKind::Water as usize] += 1;
        self.water_height = None;
        if self.water_src.take().is_some()
            && let Some(rd) = self.renderer.as_mut()
        {
            rd.set_water_map(None);
        }
    }

    /// Show output `port` of preview rung `generation` (`revision`: the document's edit counter
    /// of the request): an [`Overlay`] is drawn on the height terrain on screen; anything else
    /// replaces the terrain ([`RenderBridge::show_rung_of`]).
    pub fn show_output(
        &mut self,
        generation: u64,
        res: u32,
        port: &str,
        revision: u64,
        data: &Data,
    ) {
        let key = RungKey {
            generation,
            res,
            exaggeration: self.view.shown_exaggeration().to_bits(),
        };
        if self.scene_base
            && self.scene.is_some()
            && let Some(o) = overlay_of(port, data, &self.view)
        {
            if self.overlay_key != Some(key) {
                self.overlay_key = Some(key);
                // points and paths belong to the output shown: one set at a time
                self.clear_geometry_overlays();
                self.set_overlay(o, revision);
            }
            return;
        }
        self.overlay_key = None;
        self.clear_geometry_overlays();
        let height = matches!(data, Data::Field(f) if f.kind == FieldKind::Height);
        if !height || revision != self.overlay_revision {
            self.clear_surface_overlays();
        }
        self.show_rung_of(generation, res, port, data);
    }

    /// Test helper: [`Self::show_rung_of`] with port "" (no default display).
    #[cfg(test)]
    pub fn show_rung(&mut self, generation: u64, res: u32, data: &Data) {
        self.show_rung_of(generation, res, "", data);
    }

    /// Show preview rung `generation` of `res` pixels of output port `port`: prepares it in a
    /// job (at most one at a time; a rung that arrives meanwhile is taken on a later frame). A
    /// flat output takes the port's default display (plan 3.16). The app shows rungs through
    /// [`RenderBridge::show_output`].
    pub fn show_rung_of(&mut self, generation: u64, res: u32, port: &str, data: &Data) {
        let key = RungKey {
            generation,
            res,
            exaggeration: self.view.shown_exaggeration().to_bits(),
        };
        if Some(key) == self.shown_key || Some(key) == self.preparing || self.preparing.is_some() {
            return;
        }
        if let Some(f) = &self.fill {
            // A lower rung of the request being filled tile by tile (taken late) or a rung of an
            // older request is superseded by the fill; a newer request (an edit) or a higher
            // rung ends the fill.
            if (f.generation, f.res) > (generation, res) {
                return;
            }
            if (f.generation, f.res) != (generation, res) {
                self.fill = None;
            }
        }
        // A rung that was filled tile by tile keeps its layout (the epoch stays).
        let filled = self
            .fill
            .as_ref()
            .is_some_and(|f| f.generation == generation && f.res == res);
        if filled {
            if let Some(f) = self.fill.as_mut() {
                f.done = f.total;
            }
        } else {
            self.epoch += 1;
        }
        self.preparing = Some(key);
        // a water depth shown as heights is no terrain to draw overlays on
        self.preparing_base = matches!(data, Data::Field(f) if f.kind == FieldKind::Height)
            && port != WATER_DEPTH_PORT;
        let shown = classify(data);
        let port = port.to_string();
        let caps = self.caps;
        let k = self.view.shown_exaggeration();
        let epoch = self.epoch;
        let drape = self.drape.clone().filter(|_| self.preparing_base);
        self.spawn(move || Done::Prepared {
            epoch,
            result: no_panic(|| {
                let scene = prepare_scene_draped(&shown, &port, drape.as_deref(), &caps, k)?;
                let pages = scene.height_pages();
                Ok((Arc::new(scene), pages))
            }),
        });
    }

    /// Ends the fill of a tiled rung: when the whole rung is on screen; when a newer request
    /// exists; and when no more tiles come because one failed. Without this the viewport would
    /// stay busy, and the window would be drawn without end. True when a fill ended.
    fn end_fill(&mut self, now: PreviewNow) -> bool {
        if self.preparing.is_some() {
            return false;
        }
        let on_screen =
            |k: &Option<RungKey>, rung| k.is_some_and(|k| (k.generation, k.res) == rung);
        let taken = |rung| on_screen(&self.shown_key, rung) || on_screen(&self.overlay_key, rung);
        // A picture that came and is not on screen yet.
        let waiting = now.latest.filter(|rung| !taken(*rung));
        let had_fill = self.fill.is_some();
        if let Some(f) = self.fill.as_mut() {
            let rung = (f.generation, f.res);
            let newer = now.issued > f.generation;
            if newer {
                f.queue.clear();
            }
            // a lower picture does not count: the fill keeps it away from the screen
            let no_more_tiles = now.idle && waiting.is_none_or(|w| w < rung);
            if f.busy || !f.queue.is_empty() || !(newer || taken(rung) || no_more_tiles) {
                return false;
            }
            self.fill = None;
        }
        if now.idle && waiting.is_none() {
            self.show_scene_again();
        }
        had_fill
    }

    /// Whether the page textures are cut for the grid of the scene. They are not while a tiled
    /// rung fills: the scene is still the terrain before it.
    fn scene_has_the_pages(&self) -> bool {
        let pages = self.renderer.as_ref().and_then(|r| r.layout());
        self.scene
            .as_ref()
            .is_some_and(|s| Some(&s.layout) == pages)
    }

    /// Puts the last whole terrain on screen again after a fill that did not reach its end. The
    /// half-filled pages can have no colours and no light, because those belong to the scene.
    fn show_scene_again(&mut self) {
        let Some(scene) = self.scene.clone().filter(|_| !self.scene_has_the_pages()) else {
            return;
        };
        let old = RungKey {
            generation: 0,
            res: scene.layout.w.max(scene.layout.h),
            exaggeration: scene.exaggeration.to_bits(),
        };
        self.preparing = Some(self.shown_key.unwrap_or(old));
        self.preparing_base = self.scene_base;
        self.epoch += 1;
        let epoch = self.epoch;
        self.spawn(move || {
            let pages = scene.height_pages();
            Done::Prepared {
                epoch,
                result: Ok((scene, pages)),
            }
        });
    }

    /// Whether the device is lost. At the first time everything on it goes and all work ends: a
    /// call on a dead device can stop the program.
    fn stop_on_loss(&mut self) -> bool {
        if self.stopped.is_some() {
            return true;
        }
        let Some(message) = self.lost.as_ref().and_then(|lost| lost()) else {
            return false;
        };
        self.stopped = Some(UploadStats {
            live_bytes: 0,
            ..self.upload_stats()
        });
        self.error = Some(message);
        self.renderer = None;
        self.target = None;
        // the results of running jobs go nowhere
        (self.tx, self.rx) = unbounded();
        self.jobs = 0;
        self.color_job = false;
        (self.light, self.light_job) = (LightMapState::None, None);
        self.sky_job = None;
        self.reference = RefState::default();
        self.clear_scene();
        true
    }

    /// Forgets the terrain and everything that waits for it.
    fn clear_scene(&mut self) {
        self.preparing = None;
        self.fill = None;
        self.scene = None;
        self.scene_base = false;
        self.shown_key = None;
        self.resident.clear();
        self.uploads.clear();
        self.color_uploads.clear();
    }

    /// Set the look without an app (tests and tools).
    pub fn set_view(&mut self, view: &ViewOptions) {
        let k_changed = self.view.shown_exaggeration() != view.shown_exaggeration();
        let points_changed = self.view.layer_shown(ViewLayer::Points)
            != view.layer_shown(ViewLayer::Points)
            || self.view.globe_shown() != view.globe_shown();
        if k_changed {
            self.shown_key = None;
        }
        self.view = *view;
        if !view.water {
            // switched on again, the latest rung's water is applied anew
            self.also_key = None;
        }
        if !view.water && self.water_src.is_some() {
            self.overlay_key = None;
            self.clear_water();
        } else if k_changed && let Some(f) = self.water_src.clone() {
            // the water surface follows the exaggerated terrain
            let rev = self.overlay_revision;
            self.set_water(f, self.water_height.clone(), rev);
        }
        if points_changed {
            self.push_lines();
        }
    }

    /// The colour to drape on the next height rung shown (the Color layer: the colour the engine
    /// bridge paired with the height), `None` for none. The app sets it from each preview rung.
    pub fn set_drape(&mut self, color: Option<&Data>) {
        self.drape = match color {
            Some(Data::Field(f)) if f.kind == FieldKind::Color => Some(f.clone()),
            _ => None,
        };
    }

    /// Advance the background work once (what `update` does after taking new preview data).
    /// Returns true while work is left.
    pub fn pump(&mut self) -> bool {
        if self.stop_on_loss() {
            return false;
        }
        while let Ok(d) = self.rx.try_recv() {
            self.apply_done(d);
        }
        self.feed_next();
        self.upload_some();
        if self.uploads.is_empty() && self.preparing.is_none() {
            self.want_colors();
            self.want_light();
        }
        self.want_sky();
        self.want_grid();
        self.jobs > 0
            || !self.uploads.is_empty()
            || !self.color_uploads.is_empty()
            || self.preparing.is_some()
    }

    /// The offscreen image of the last render as RGBA8 (sRGB) rows (tests).
    #[cfg(test)]
    pub fn read_back(&self) -> Option<([u32; 2], Vec<u8>)> {
        let t = self.target.as_ref()?;
        let px = t.read_rgba8(&self.rs.device, &self.rs.queue).ok()?;
        Some((t.size, px))
    }

    fn want_colors(&mut self) {
        let Some(scene) = self.scene.clone().filter(|_| self.scene_has_the_pages()) else {
            return;
        };
        // a draped colour shows only with the Color layer; a flat output always shows its own
        let own_colors = scene.output_rgba.is_some()
            && (!scene.draped || self.view.layer_shown(ViewLayer::Color));
        let src = color_source(self.view.mode, own_colors);
        if self.colors == src || self.color_job {
            return;
        }
        if src.is_none() {
            self.color_uploads.clear();
            if let Some(rd) = self.renderer.as_mut() {
                rd.clear_color_pages();
                self.color_pages = 0;
            }
            self.colors = None;
            self.content += 1;
            return;
        }
        self.color_job = true;
        let epoch = self.epoch;
        let serial = self.scene_serial;
        self.spawn(move || Done::Colors {
            epoch,
            scene: serial,
            src,
            pages: src.map(|s| scene.color_pages(s)).unwrap_or_default(),
        });
    }

    fn want_light(&mut self) {
        let Some(scene) = self.scene.clone() else {
            return;
        };
        let v = self.view;
        let key = LightKey {
            sun: (v.sun_azimuth_deg, v.sun_elevation_deg),
            softness: v.softness_deg,
            want: light_maps_for(&v),
        };
        if self.light_key == Some(key) || self.light_job.is_some() {
            if self.light_job.is_some() {
                self.light = LightMapState::Computing;
            }
            return;
        }
        if key.want == (false, false) {
            if let Some(rd) = self.renderer.as_mut() {
                rd.set_light_maps(None, None);
            }
            self.light_key = Some(key);
            self.light = LightMapState::None;
            self.content += 1;
            return;
        }
        let Some(h) = scene.light_field().cloned() else {
            return;
        };
        self.light_job = Some(key);
        self.light = LightMapState::Computing;
        let epoch = self.epoch;
        let serial = self.scene_serial;
        self.spawn(move || Done::Light {
            epoch,
            scene: serial,
            key,
            result: no_panic(|| {
                let sun = SunDir::new(key.sun.0, key.sun.1);
                light_maps(&h, sun, key.softness, key.want)
            }),
        });
    }

    fn want_sky(&mut self) {
        let v = self.view;
        let key = (v.sun_azimuth_deg.to_bits(), v.sun_elevation_deg.to_bits());
        if key == self.sky_key {
            let want = (key, v.mode, even_light(&v));
            if self.sky_applied != Some(want)
                && let (Some(base), Some(rd)) = (self.sky_base.as_ref(), self.renderer.as_mut())
            {
                rd.set_lighting(mode_lighting(base, &v));
                self.sky_applied = Some(want);
                self.content += 1;
            }
            return;
        }
        if self.sky_job.is_some() {
            return;
        }
        self.sky_job = Some(key);
        self.spawn(move || Done::Sky {
            key,
            sky: Box::new(SkyLighting::new(
                SunDir::new(f64::from_bits(key.0), f64::from_bits(key.1)),
                Atmosphere::default(),
            )),
        });
    }

    /// Uploads queued pages, after the first one at most [`UPLOAD_TEXELS_PER_FRAME`] texels, so a
    /// large rung arrives over a few frames instead of stalling one.
    fn upload_some(&mut self) {
        let mut texels_sent = 0usize;
        loop {
            if texels_sent > 0
                && texels_sent + self.uploads.front().map_or(0, |p| p.1.len())
                    > UPLOAD_TEXELS_PER_FRAME
            {
                break;
            }
            let Some((id, texels)) = self.uploads.pop_front() else {
                break;
            };
            let Some(rd) = self.renderer.as_mut() else {
                break;
            };
            texels_sent += texels.len();
            let res = rd
                .set_terrain_page_texels(id, &texels)
                .map_err(|e| e.to_string());
            match res {
                Ok(true) => {
                    self.resident.insert(id);
                }
                Ok(false) => {}
                Err(e) => self.error = Some(e),
            }
        }
        // Colour pages share the frame's budget (an RGBA8 texel counts as one).
        loop {
            if texels_sent > 0
                && texels_sent + self.color_uploads.front().map_or(0, |p| p.1.len() / 4)
                    > UPLOAD_TEXELS_PER_FRAME
            {
                break;
            }
            let Some((id, rgba)) = self.color_uploads.pop_front() else {
                break;
            };
            let Some(rd) = self.renderer.as_mut() else {
                break;
            };
            texels_sent += rgba.len() / 4;
            match rd.set_color_page(id, &rgba) {
                Ok(true) => self.color_pages += 1,
                Ok(false) => {}
                Err(e) => self.error = Some(e.to_string()),
            }
        }
    }
}

impl ViewportBackend for RenderBridge {
    fn update(&mut self, app: &mut AppState, view: &ViewOptions) {
        if self.stop_on_loss() {
            drop(app.bridge.take_tiles());
            return;
        }
        // The engine's own pool (its solo pool while a build child runs), refreshed every
        // frame: an older pool is dropped once its jobs end, so the viewport never adds threads.
        if let Some(p) = app.bridge.eval_pool() {
            self.pool = Some(p);
        }
        while let Ok(d) = self.rx.try_recv() {
            self.apply_done(d);
        }
        self.set_view(view);
        self.sea_level = app.doc.project.world.sea_level;
        // HA1: with View > Water the preview asks for the water next to the viewed height
        if app.bridge.set_water_wanted(view.water, &app.doc) {
            app.schedule_preview(false);
        }
        self.take_tiles(app);
        self.take_rung(app);
        self.want_reference(app);
        self.pump();
        if self.end_fill(PreviewNow::of(app)) {
            // the fill can have kept a lower picture away from the screen
            self.take_rung(app);
        }
    }

    fn render(&mut self, req: &FrameRequest) -> Option<ViewportImage> {
        if self.stop_on_loss() {
            return None;
        }
        let mut size = self.caps.render_size(req.size);
        if req.interacting {
            size = [(size[0] / 2).max(1), (size[1] / 2).max(1)];
        }
        let rd = self.renderer.as_mut()?;
        let bounds = rd.scene_bounds();
        let settings = view_settings(&req.view, bounds.min.z as f32, self.sea_level);
        let key = RenderKey {
            camera: req.camera,
            globe: req.globe,
            settings,
            size,
            generation: rd.generation().wrapping_add(self.content << 32),
        };
        if self.last_render != Some(key) || self.texture.is_none() {
            let target_ok = self.target.as_ref().is_some_and(|t| t.size == size);
            if !target_ok {
                self.target = Some(OffscreenTarget::new(&self.rs.device, TARGET_FORMAT, size));
            }
            let target = self.target.as_ref()?;
            match &req.globe {
                Some(g) => rd.render_globe(&to_globe_camera(g), &settings, &target.view, size),
                None => rd.render(&to_view_camera(&req.camera), &settings, &target.view, size),
            }
            self.triangles = rd.stats().triangles;
            self.renders += 1;
            self.render_size = size;
            let mut r = self.rs.renderer.write();
            match self.texture {
                Some(id) => {
                    r.update_egui_texture_from_wgpu_texture(
                        &self.rs.device,
                        &target.view,
                        wgpu::FilterMode::Linear,
                        id,
                    );
                }
                None => {
                    self.texture = Some(r.register_native_texture(
                        &self.rs.device,
                        &target.view,
                        wgpu::FilterMode::Linear,
                    ));
                }
            }
            self.last_render = Some(key);
        }
        Some(ViewportImage {
            texture: self.texture?,
            size: self.render_size,
        })
    }

    fn scene_bounds(&self) -> Option<Bounds> {
        let rd = self.renderer.as_ref()?;
        rd.layout()?;
        if self.resident.is_empty() {
            return None;
        }
        Some(bounds_of(&rd.scene_bounds()))
    }

    fn pick(&self, camera: &CameraState, size: [u32; 2], px: [f32; 2]) -> Option<[f64; 3]> {
        let scene = self.scene.as_ref()?;
        let picker = scene.picker.as_ref()?;
        let rd = self.renderer.as_ref()?;
        if self.view.mode == DisplayMode::Flat2d {
            // Flat 2D: the map pixel's world point, then straight down onto the terrain
            let fv = FlatView::from_camera(&to_view_camera(camera), size);
            let w = fv.world_at(DVec2::new(f64::from(px[0]), f64::from(px[1])));
            let b = rd.scene_bounds();
            let at = flat_ground(w, &b, self.view.tiling)?;
            let top = b.max.z.abs() + 1e4;
            let hit = picker.pick(DVec3::new(at.x, at.y, top), DVec3::NEG_Z)?;
            return Some(hit.pos.to_array());
        }
        let vp = to_view_camera(camera).view_params(size, rd.scene_bounds());
        let hit = vp.pick(picker, DVec2::new(f64::from(px[0]), f64::from(px[1])))?;
        Some(hit.pos.to_array())
    }

    fn pick_globe(
        &self,
        camera: &GlobeCameraState,
        view: &ViewOptions,
        size: [u32; 2],
        px: [f32; 2],
    ) -> Option<[f64; 3]> {
        let picker = self.scene.as_ref()?.picker.as_ref()?;
        let rd = self.renderer.as_ref()?;
        let b = rd.scene_bounds();
        let settings = view_settings(view, b.min.z as f32, self.sea_level);
        let (vp, map) = rd.globe_view(&to_globe_camera(camera), &settings, size)?;
        let origin = rd.layout()?.origin;
        let top = b.max.z.abs() + 1e4;
        let mean = 0.5 * (b.min.z + b.max.z);
        let height_at = |xy: DVec2| {
            let w = origin + xy;
            picker
                .pick(DVec3::new(w.x, w.y, top), DVec3::NEG_Z)
                .map_or(mean, |h| h.pos.z)
        };
        let pixel = DVec2::new(f64::from(px[0]), f64::from(px[1]));
        let (xy, h) = terrane_view::globe::pick(&vp, &map, pixel, mean, height_at)?;
        let (lon, lat) = map.lon_lat(xy);
        Some([lon.to_degrees(), lat.to_degrees(), h])
    }

    fn set_wake(&mut self, wake: Wake) {
        self.wake = Some(wake);
    }

    fn set_lost(&mut self, lost: LostCheck) {
        self.lost = Some(lost);
    }

    fn draws_reference(&self) -> bool {
        self.reference.applied.is_some()
    }

    fn status(&self) -> BackendStatus {
        let sent = self.upload_stats();
        let total = self
            .renderer
            .as_ref()
            .and_then(|r| r.layout())
            .map_or(0, |l| {
                l.levels().map(|lv| l.pages_of_level(lv).len() as u32).sum()
            });
        BackendStatus {
            adapter: self.adapter.clone(),
            software: self.caps.software,
            error: self.error.clone(),
            res: self
                .shown_key
                .map(|k| k.res)
                .or(self.fill.as_ref().map(|f| f.res)),
            generation: self.shown_key.map(|k| k.generation),
            pages_resident: self.resident.len() as u32,
            pages_total: total,
            tiles_done: self.fill.as_ref().map_or(0, |f| f.done),
            tiles_total: self.fill.as_ref().map_or(0, |f| f.total),
            light_maps: self.light,
            jobs: self.jobs + self.uploads.len() + self.color_uploads.len(),
            uploads: self.uploads.len() + self.color_uploads.len(),
            sent_bytes: sent.sent_bytes(),
            texture_bytes: sent.live_bytes,
            message: self.message.clone(),
            triangles: self.triangles,
            render_size: self.render_size,
            renders: self.renders,
            water_nodes: self
                .renderer
                .as_ref()
                .map_or(0, |r| r.feature_stats().water_nodes),
            color_res: self
                .scene
                .as_ref()
                .filter(|s| s.draped && self.colors == Some(ColorSource::Output))
                .and_then(|s| s.output_region)
                .map(|r| r.w.max(r.h)),
            color_pages: self.color_pages,
            globe: self
                .renderer
                .as_ref()
                .and_then(|r| r.globe_stats())
                .filter(|_| self.view.globe_shown())
                .map(|g| GlobeStatus {
                    radius_m: g.radius_m,
                    relief: g.relief,
                    planet_map: g.planet_map,
                    nodes: g.nodes,
                }),
        }
    }
}

/// The terrain point of Flat 2D's world point `w` (with the tiling preview: wrapped into the
/// terrain), `None` outside the terrain.
pub fn flat_ground(w: DVec2, b: &Aabb, tiling: bool) -> Option<DVec2> {
    let (min, max) = (b.min.truncate(), b.max.truncate());
    let size = max - min;
    if !(w.is_finite() && size.x > 0.0 && size.y > 0.0) {
        return None;
    }
    if tiling {
        return Some(min + (w - min).rem_euclid(size));
    }
    (w.x >= min.x && w.y >= min.y && w.x <= max.x && w.y <= max.y).then_some(w)
}

/// Bounds of the renderer's scene as the panel's type.
pub fn bounds_of(b: &Aabb) -> Bounds {
    Bounds::new(b.min.to_array(), b.max.to_array())
}

/// The app's panels: A0's shell with the viewport panel in the Viewport slot.
pub fn panels() -> Vec<Box<dyn Panel>> {
    let mut v = crate::panels::all();
    let at = v
        .iter()
        .position(|p| p.id() == terrane_panel_viewport::PANEL_ID)
        .unwrap_or(v.len());
    v.retain(|p| p.id() != terrane_panel_viewport::PANEL_ID);
    v.insert(at.min(v.len()), Box::new(ViewportPanel::new()));
    v
}

/// Put a render bridge on `rs` into `core` (hosts call this once they have a device).
pub fn install(core: &mut AppCore, rs: &egui_wgpu::RenderState) {
    terrane_panel_viewport::backend::install(core.extensions(), Box::new(bridge_for(rs)));
}

/// The bridge the hosts install: on a software adapter its triangle budget comes from A0's
/// frame-time measurement ([`software_frame_ms`]); on hardware the hardware caps.
pub fn bridge_for(rs: &egui_wgpu::RenderState) -> RenderBridge {
    let info = rs.adapter.get_info();
    let software = Caps::for_adapter(&info, None).software;
    let measured = if software {
        software_frame_ms(rs)
    } else {
        None
    };
    let b = RenderBridge::new(rs, measured);
    if b.caps().software {
        static NOTED: std::sync::Once = std::sync::Once::new();
        NOTED.call_once(|| {
            crate::log::info(&format!(
                "software viewport on {}: {} per 150k triangles, budget {} triangles",
                info.name,
                b.measured_ms()
                    .map_or("not measured".to_string(), |ms| format!("{ms:.1} ms")),
                b.caps().triangle_budget
            ));
        });
    }
    b
}

/// The software frame time (ms) of A0's 150k-triangle scene to use instead of measuring it: a
/// number of milliseconds, or `off` / `none` for no measurement (the starting budget). The UI
/// script harness pins it so screenshots do not depend on the machine's speed.
pub const FRAME_MS_ENV: &str = "TERRANE_SOFTWARE_FRAME_MS";
/// Frames A0's scene is timed for at start-up (after one warm-up frame).
pub const STARTUP_MEASURE_FRAMES: usize = 8;

/// What [`FRAME_MS_ENV`] says: `None` (unset or not understood: measure), `Some(None)` (no
/// measurement), `Some(Some(ms))` (use `ms`).
pub fn pinned_frame_ms(value: Option<&str>) -> Option<Option<f64>> {
    let v = value?.trim().to_ascii_lowercase();
    match v.as_str() {
        "off" | "none" | "0" => Some(None),
        _ => v
            .parse::<f64>()
            .ok()
            .filter(|ms| ms.is_finite() && *ms > 0.0)
            .map(Some),
    }
}

/// A0's measurement as the frame time of 150k triangles (the median, scaled from the scene's
/// 150,152).
pub fn frame_ms_150k(stats: &crate::gpu::FrameStats) -> Option<f64> {
    let ms = stats.median_ms * terrane_view::renderer::SOFTWARE_MEASURE_TRIANGLES as f64
        / f64::from(stats.triangles.max(1));
    (ms.is_finite() && ms > 0.0).then_some(ms)
}

/// The software frame time of 150k triangles on `rs`'s device (plan 2.7): [`FRAME_MS_ENV`] if
/// set, else A0's scene timed for [`STARTUP_MEASURE_FRAMES`] frames at 800 x 500, once per
/// adapter and process (about a third of a second on lavapipe). `None` when the measurement
/// fails (the starting budget then applies).
pub fn software_frame_ms(rs: &egui_wgpu::RenderState) -> Option<f64> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock, PoisonError};
    if let Some(p) = pinned_frame_ms(std::env::var(FRAME_MS_ENV).ok().as_deref()) {
        return p;
    }
    static CACHE: OnceLock<Mutex<HashMap<String, Option<f64>>>> = OnceLock::new();
    let info = rs.adapter.get_info();
    let key = format!("{}|{}|{}", info.name, info.driver, info.driver_info);
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
    *cache.entry(key).or_insert_with(|| {
        match crate::gpu::measure_frame_time(
            &rs.device,
            &rs.queue,
            crate::gpu::MEASURE_SIZE,
            STARTUP_MEASURE_FRAMES,
        ) {
            Ok(st) => frame_ms_150k(&st),
            Err(e) => {
                crate::log::warn(&format!(
                    "frame-time measurement failed ({e}); starting budget"
                ));
                None
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use terrane_core::paths::PathSet;
    use terrane_panel_viewport::camera_ctrl::{Preset, Projection as CamProjection};

    const SIZE: [u32; 2] = [320, 200];

    /// A 2:1 planet map of 256 x 128 pixels (64 m): a ridge band around the equator.
    fn planet() -> Field {
        let r = Region::on_grid(64.0, 0, 0, 256, 128);
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let lon = x as f32 / 256.0 * std::f32::consts::TAU;
            let lat = (y as f32 / 128.0 - 0.5) * std::f32::consts::PI;
            400.0 * (3.0 * lon).sin() * lat.cos() + 100.0
        })
    }

    #[test]
    fn gpu_the_globe_is_drawn_reported_and_picked() {
        let Some(mut b) = bridge_with(None) else {
            return;
        };
        shown(&mut b, planet());
        let globe_view = ViewOptions {
            globe: true,
            ..ViewOptions::default()
        };
        b.set_view(&globe_view);
        let camera = GlobeCameraState::default();
        let img = b.render(&FrameRequest {
            size: SIZE,
            camera: CameraState::isometric(Bounds::default_world(), 1.6),
            view: globe_view,
            interacting: false,
            globe: Some(camera),
        });
        assert!(img.is_some(), "an image");
        let st = b.status().globe.expect("globe status");
        assert!(st.planet_map && st.nodes > 0, "{st:?}");
        let radius = 256.0 * 64.0 / std::f64::consts::TAU;
        assert!((st.radius_m - radius).abs() < 1e-6, "{st:?}");
        let centre = [SIZE[0] as f32 / 2.0, SIZE[1] as f32 / 2.0];
        let hit = b
            .pick_globe(&camera, &globe_view, SIZE, centre)
            .expect("the globe under the centre");
        assert!(hit[0].abs() < 1.0, "longitude {hit:?}");
        assert!((hit[1] - camera.lat_deg).abs() < 1.0, "latitude {hit:?}");
        assert!(
            b.pick_globe(&camera, &globe_view, SIZE, [1.0, 1.0])
                .is_none()
        );
        // Back in the flat view the status has no globe.
        b.set_view(&ViewOptions::default());
        assert!(b.status().globe.is_none());
    }

    #[test]
    fn draped_lines_are_split_for_the_globe() {
        let c = [1.0; 4];
        let mut draped = LineVertex::at(DVec3::ZERO, c);
        draped.draped = true;
        let end = LineVertex {
            pos: DVec3::new(10.0, 0.0, 0.0),
            ..draped
        };
        let split = split_draped_lines(&[draped, end], 3.0);
        assert_eq!(split.len(), 8, "four pieces of at most 3 m");
        assert_eq!(split.first().map(|v| v.pos), Some(DVec3::ZERO));
        assert_eq!(split.last().map(|v| v.pos), Some(end.pos));
        assert!(split.chunks(2).all(|p| p[0].pos.distance(p[1].pos) <= 3.0));
        let gizmo = [LineVertex::at(DVec3::ZERO, c), LineVertex::at(end.pos, c)];
        assert_eq!(
            split_draped_lines(&gizmo, 3.0).len(),
            2,
            "gizmo lines are kept"
        );
    }

    fn terrain(res: u32) -> Field {
        let px = 16_384.0 / f64::from(res);
        let r = Region::on_grid(px, 0, 0, res, res);
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (u, v) = (x as f32 / res as f32, y as f32 / res as f32);
            let ridge = (u * 9.0).sin() * (v * 7.0).cos();
            600.0 + 900.0 * (1.0 - ((u - 0.5).powi(2) + (v - 0.4).powi(2)) * 3.0) + 220.0 * ridge
        })
    }

    fn bridge_with(caps: Option<Caps>) -> Option<RenderBridge> {
        match crate::kittest_host::render_state() {
            Ok(rs) => Some(match caps {
                Some(c) => RenderBridge::with_caps(&rs, c),
                None => RenderBridge::new(&rs, None),
            }),
            Err(e) => {
                eprintln!("{e}: skipped");
                None
            }
        }
    }

    #[test]
    fn the_frame_time_setting_is_read() {
        assert_eq!(pinned_frame_ms(None), None);
        assert_eq!(pinned_frame_ms(Some("35")), Some(Some(35.0)));
        assert_eq!(pinned_frame_ms(Some(" 32.5 ")), Some(Some(32.5)));
        assert_eq!(pinned_frame_ms(Some("off")), Some(None));
        assert_eq!(pinned_frame_ms(Some("None")), Some(None));
        assert_eq!(pinned_frame_ms(Some("0")), Some(None));
        assert_eq!(pinned_frame_ms(Some("-3")), None);
        assert_eq!(pinned_frame_ms(Some("NaN")), None);
        assert_eq!(pinned_frame_ms(Some("fast")), None);
    }

    #[test]
    fn the_frame_time_is_scaled_to_150k_triangles() {
        let st = |triangles, median_ms| crate::gpu::FrameStats {
            triangles,
            size: crate::gpu::MEASURE_SIZE,
            frames: 8,
            first_ms: 500.0,
            median_ms,
            p90_ms: median_ms,
            min_ms: median_ms,
            max_ms: median_ms,
        };
        assert_eq!(frame_ms_150k(&st(150_000, 35.0)), Some(35.0));
        assert_eq!(frame_ms_150k(&st(300_000, 40.0)), Some(20.0));
        assert_eq!(frame_ms_150k(&st(150_152, 0.0)), None);
        assert_eq!(frame_ms_150k(&st(0, f64::NAN)), None);
    }

    /// V1's definition of done: software mode on a Cpu adapter, and the triangle budget of the
    /// bridge the hosts install comes from A0's measurement (not the 150k starting value).
    #[test]
    fn gpu_the_installed_bridge_takes_its_budget_from_the_measurement() {
        let rs = match crate::kittest_host::render_state() {
            Ok(rs) => rs,
            Err(e) => {
                eprintln!("{e}: skipped");
                return;
            }
        };
        let info = rs.adapter.get_info();
        let b = bridge_for(&rs);
        if info.device_type != wgpu::DeviceType::Cpu && !b.caps().software {
            assert_eq!(b.measured_ms(), None, "hardware mode measures nothing");
            return;
        }
        assert!(b.caps().software, "{info:?}: software mode");
        let env = std::env::var(FRAME_MS_ENV).ok();
        let pinned = pinned_frame_ms(env.as_deref());
        let ms = match pinned {
            Some(p) => p,
            None => Some(b.measured_ms().expect("lavapipe can be measured")),
        };
        assert_eq!(b.measured_ms(), ms);
        assert_eq!(b.caps().triangle_budget, Caps::software_budget(ms));
        if pinned.is_none() {
            let ms = ms.unwrap_or_default();
            eprintln!(
                "{}: {ms:.1} ms per 150k triangles -> budget {}",
                info.name,
                b.caps().triangle_budget
            );
            // measured once per adapter and process: the second bridge reuses the value
            assert_eq!(bridge_for(&rs).measured_ms(), Some(ms));
            // lavapipe with 2 threads draws 150k triangles in well over the 20 ms frame
            if ms > terrane_view::renderer::SOFTWARE_VIEWPORT_MS {
                assert!(b.caps().triangle_budget < 150_000);
            }
        }
        // the hosts install this bridge: the panel's backend reports software mode
        let mut core = AppCore::new(panels(), Default::default());
        install(&mut core, &rs);
        let status = core
            .extensions()
            .get::<terrane_panel_viewport::backend::BackendSlot>()
            .map(|s| s.0.status());
        assert!(status.is_some_and(|s| s.software && s.adapter == info.name));
    }

    fn settle(b: &mut RenderBridge) {
        for _ in 0..10_000 {
            if !b.pump() {
                return;
            }
        }
        panic!("the bridge did not settle");
    }

    fn shot(b: &mut RenderBridge, camera: CameraState, view: ViewOptions) -> Vec<u8> {
        shot_sized(b, camera, view).1
    }

    fn shot_sized(
        b: &mut RenderBridge,
        camera: CameraState,
        view: ViewOptions,
    ) -> ([u32; 2], Vec<u8>) {
        b.set_view(&view);
        settle(b);
        let img = b.render(&FrameRequest {
            size: SIZE,
            camera,
            view,
            interacting: false,
            globe: None,
        });
        assert!(img.is_some(), "an image");
        b.read_back().expect("read back")
    }

    fn mean_diff(a: &[u8], b: &[u8]) -> f64 {
        let s: u64 = a
            .iter()
            .zip(b)
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum();
        s as f64 / a.len().max(1) as f64
    }

    fn shown(b: &mut RenderBridge, f: Field) -> Bounds {
        b.show_rung(1, f.region.w, &Data::Field(Arc::new(f)));
        settle(b);
        b.scene_bounds().expect("terrain bounds")
    }

    #[test]
    fn colour_helpers_are_exact_at_the_ends() {
        assert_eq!(srgb_byte(0.0), 0);
        assert_eq!(srgb_byte(1.0), 255);
        assert_eq!(srgb_byte(f32::NAN), 0);
        assert_eq!(srgb_byte(0.214), 127);
        assert_eq!(ramp(&HEIGHT_RAMP, 0.0)[..3], HEIGHT_RAMP[0]);
        assert_eq!(ramp(&HEIGHT_RAMP, 1.0)[..3], HEIGHT_RAMP[4]);
        assert_eq!(ramp(&[], 0.5), [0, 0, 0, 255]);
        assert_eq!(ramp(&SLOPE_RAMP, 2.0)[..3], SLOPE_RAMP[3]);
    }

    #[test]
    fn modes_choose_their_light_maps_colours_and_settings() {
        let mut v = ViewOptions::default();
        assert_eq!(light_maps_for(&v), (true, true));
        v.ao = false;
        assert_eq!(light_maps_for(&v), (false, true));
        v.mode = DisplayMode::Ao;
        assert_eq!(light_maps_for(&v), (true, false));
        assert_eq!(view_settings(&v, 0.0, 0.0).albedo, LIGHT_MAP_ALBEDO);
        v.mode = DisplayMode::Albedo;
        assert_eq!(light_maps_for(&v), (false, false));
        assert_eq!(
            view_settings(&v, 0.0, 0.0).albedo,
            terrane_view::renderer::NEUTRAL_BASE_ALBEDO
        );
        v.mode = DisplayMode::LodLevels;
        assert!(view_settings(&v, 0.0, 0.0).lod_tint);
        v.mode = DisplayMode::Lit;
        v.fog = 1.0;
        let s = view_settings(&v, 12.0, 0.0);
        assert!(s.fog_density > 0.0);
        assert_eq!(s.fog_base, 12.0);
        assert_eq!(color_source(DisplayMode::Lit, false), None);
        assert_eq!(
            color_source(DisplayMode::Lit, true),
            Some(ColorSource::Output)
        );
        assert_eq!(
            color_source(DisplayMode::Slope, true),
            Some(ColorSource::Slope)
        );
        assert_eq!(color_source(DisplayMode::Ao, true), None);
    }

    #[test]
    fn layers_choose_light_maps_light_and_knobs() {
        let v = ViewOptions::default();
        let s = view_settings(&v, 0.0, 0.0);
        assert!(s.display.points && !s.display.mask_always && !s.display.contours.always);
        assert!(!even_light(&v));
        // Light off in Lit: even light, no light maps (the old Albedo)
        let mut dark = v;
        dark.layers.light = false;
        assert_eq!(light_maps_for(&dark), (false, false));
        assert!(even_light(&dark));
        let old = ViewOptions {
            mode: DisplayMode::Albedo,
            ..v
        }
        .clamped();
        assert_eq!(light_maps_for(&old), light_maps_for(&dark));
        assert_eq!(even_light(&old), even_light(&dark));
        // Light off does nothing in a mode that does not use it
        let ramp = ViewOptions {
            mode: DisplayMode::Shadow,
            ..dark
        };
        assert_eq!(light_maps_for(&ramp), (false, true));
        assert!(!even_light(&ramp));
        // the overlays and the points switch the renderer's knobs, and combine
        let mut all = v;
        all.layers.mask = true;
        all.layers.contours = true;
        all.layers.points = false;
        let s = view_settings(&all, 0.0, 0.0);
        assert!(!s.display.points && s.display.mask_always && s.display.contours.always);
        assert_eq!(s.display.mode, RenderMode::Lit);
        let old = ViewOptions {
            mode: DisplayMode::ContourOverlay,
            ..v
        }
        .clamped();
        assert!(view_settings(&old, 0.0, 0.0).display.contours.always);
        // a mask is an overlay with the Mask overlay layer on
        let m = Data::Field(Arc::new(Field::filled(
            FieldKind::Mask,
            Region::on_grid(1.0, 0, 0, 8, 8),
            0.5,
        )));
        assert!(overlay_of("mask", &m, &v).is_none());
        assert!(matches!(
            overlay_of("mask", &m, &all),
            Some(Overlay::Mask(_))
        ));
        // Shape off: the sea level follows the flat terrain
        let mut flat = v;
        flat.layers.shape = false;
        assert_eq!(view_settings(&flat, 0.0, 15.0).display.sea_level_m, 0.0);
    }

    /// A colour field of `res` pixels over the 16 km world of [`terrain`], red to the east.
    fn colour(res: u32) -> Field {
        let px = 16_384.0 / f64::from(res);
        let r = Region::on_grid(px, 0, 0, res, res);
        Field::from_fn(FieldKind::Color, r, |x, _, c| match c {
            0 => x as f32 / res as f32,
            1 => 0.3,
            _ => 0.1,
        })
    }

    #[test]
    fn a_drape_colours_the_scene_of_a_height() {
        let caps = Caps::software(None).with_page_px(64);
        let h = Shown::Height(Arc::new(terrain(128)));
        // same grid: the colours as they are
        let c = colour(128);
        let s = prepare_scene_draped(&h, "height", Some(&c), &caps, 1.0).unwrap();
        assert!(s.draped);
        let rgba = s.output_rgba.as_ref().expect("drape");
        assert_eq!(
            rgba[0..4],
            [srgb_byte(0.0), srgb_byte(0.3), srgb_byte(0.1), 255]
        );
        assert_eq!(
            s.color_pages(ColorSource::Output).len(),
            s.layout.page_ids().len()
        );
        // a coarser colour (a tiled rung keeps the last direct rung's) is resampled onto the
        // heights' grid
        let coarse = colour(32);
        let s2 = prepare_scene_draped(&h, "height", Some(&coarse), &caps, 1.0).unwrap();
        assert_eq!(s2.output_region, s.output_region);
        assert_eq!(s2.output_rgba.as_ref().map(|v| v.len()), Some(rgba.len()));
        let finer = drape_onto(&coarse, terrain(128).region).unwrap();
        assert_eq!(finer.region, terrain(128).region);
        // no drape: no colours of its own
        let bare = prepare_scene_draped(&h, "height", None, &caps, 1.0).unwrap();
        assert!(!bare.draped && bare.output_rgba.is_none());
        // a flat colour output is not a drape
        let plate = prepare_scene_draped(&Shown::Flat(Arc::new(c)), "color", None, &caps, 1.0);
        assert!(!plate.unwrap().draped);
    }

    #[test]
    fn shape_off_gives_a_flat_scene() {
        let caps = Caps::software(None).with_page_px(64);
        let h = Shown::Height(Arc::new(terrain(128)));
        let mut v = ViewOptions::default();
        v.layers.shape = false;
        let s = prepare_scene(&h, &caps, v.shown_exaggeration()).unwrap();
        assert_eq!(s.range, (0.0, 0.0));
        v.layers.shape = true;
        let s = prepare_scene(&h, &caps, v.shown_exaggeration()).unwrap();
        assert!(s.range.1 > s.range.0);
    }

    #[test]
    fn camera_conversion_keeps_every_number() {
        let c = CameraState::isometric(Bounds::default_world(), 1.6);
        let v = to_view_camera(&c);
        assert_eq!(v.azimuth_deg, c.azimuth_deg);
        assert_eq!(v.elevation_deg, c.elevation_deg);
        assert_eq!(v.distance, c.distance);
        assert_eq!(v.ortho_height, c.ortho_height);
        assert_eq!(v.pivot.to_array(), c.pivot);
        assert_eq!(v.projection, Projection::Orthographic);
        let mut p = c;
        p.set_projection(CamProjection::Perspective);
        assert_eq!(to_view_camera(&p).projection, Projection::Perspective);
    }

    #[test]
    fn outputs_are_classified_and_prepared() {
        let f = Arc::new(terrain(128));
        assert!(matches!(
            classify(&Data::Field(f.clone())),
            Shown::Height(_)
        ));
        let m = Arc::new(Field::filled(FieldKind::Mask, f.region, 0.5));
        assert!(matches!(classify(&Data::Field(m.clone())), Shown::Flat(_)));
        assert!(matches!(
            classify(&Data::Paths(Arc::new(PathSet::default()))),
            Shown::Nothing(_)
        ));
        let caps = Caps::software(None).with_page_px(64);
        let s = prepare_scene(&Shown::Height(f.clone()), &caps, 2.0).unwrap();
        let (lo, hi) = f.min_max(0).unwrap();
        assert!((s.range.0 - lo * 2.0).abs() < 1.0 && (s.range.1 - hi * 2.0).abs() < 1.0);
        assert!(s.picker.is_some());
        assert!(s.output_rgba.is_none());
        assert_eq!(
            s.color_pages(ColorSource::Slope).len(),
            s.layout.page_ids().len()
        );
        assert!(s.light_field().is_some());
        let flat = prepare_scene(&Shown::Flat(m), &caps, 1.0).unwrap();
        let rgba = flat.output_rgba.as_ref().unwrap();
        assert_eq!(
            rgba[0..4],
            [srgb_byte(0.5), srgb_byte(0.5), srgb_byte(0.5), 255]
        );
        assert_eq!(flat.range, (0.0, 0.0));
        assert!(prepare_scene(&Shown::Nothing("x".into()), &caps, 1.0).is_err());
    }

    /// The previews of the narrowest worlds: 2 pixels across and more pixels than a texture holds
    /// along the other side.
    #[test]
    fn the_narrowest_strips_are_prepared_with_their_colour() {
        let caps = Caps::software(None).with_page_px(64);
        for (w, h) in [(2, 11_916), (11_916, 2)] {
            let r = Region::on_grid(8.0, 0, 0, w, h);
            let height = Arc::new(Field::filled(FieldKind::Height, r, 100.0));
            let mut color = Field::with_channels(FieldKind::Color, r, 3);
            color.data_mut().fill(0.5);
            let shown = Shown::Height(height);
            let s = prepare_scene_draped(&shown, "height", Some(&color), &caps, 1.0).unwrap();
            assert!(s.layout.min_level >= 2, "a level narrower than one block");
            let all = s.layout.page_ids().len();
            assert_eq!(s.height_pages().len(), all);
            assert_eq!(s.color_pages(ColorSource::Output).len(), all);
            let c = srgb_byte(0.5);
            let rgba = s.output_rgba.as_ref().unwrap();
            assert!(rgba.chunks(4).all(|p| p == [c, c, c, 255]));
            assert_eq!(s.range, (100.0, 100.0));
            assert!(s.picker.is_some());
            // the tiles of a large preview reach the finest level
            let mut mirror = Mirror::new(s.layout, None);
            let tile = Region::on_grid(8.0, 0, 0, w.min(256), h.min(256));
            assert!(
                !mirror
                    .add_tile(&Field::filled(FieldKind::Height, tile, 50.0))
                    .is_empty()
            );
            assert_eq!(mirror.field.data()[0], 50.0);
            assert_eq!(mirror.all_pages().len(), all);
        }
    }

    #[test]
    fn standard_outputs_take_their_default_display() {
        // plan 3.16: a flat geological output is shown through the datamaps pack's gradient
        let r = Region::on_grid(1.0, 0, 0, 64, 64);
        let m = Arc::new(Field::from_fn(FieldKind::Mask, r, |x, _, _| {
            x as f32 / 63.0
        }));
        let caps = Caps::software(None).with_page_px(64);
        let grey = prepare_scene(&Shown::Flat(m.clone()), &caps, 1.0).unwrap();
        for port in ["sediment", "soil_flow", "wear", "snow_depth"] {
            let want = terrane_nodes::data_display::display_rgba(port, &m).expect(port);
            let s = prepare_scene_for(&Shown::Flat(m.clone()), port, &caps, 1.0).unwrap();
            let got = s.output_rgba.as_ref().unwrap();
            assert_eq!(got.as_ref(), &want, "{port}");
            assert_eq!(output_colors_for(port, &m), want, "{port}");
            assert!(
                mean_diff(got, grey.output_rgba.as_ref().unwrap()) > 5.0,
                "{port}"
            );
        }
        // a flow direction shows its hue; an output without a default display stays grey
        let v = Arc::new(Field::from_fn(FieldKind::Vector2, r, |x, y, c| {
            if c == 0 {
                x as f32 - 32.0
            } else {
                y as f32 - 32.0
            }
        }));
        let hue = output_colors_for("flow_dir", &v);
        assert_eq!(
            Some(hue.clone()),
            terrane_nodes::data_display::display_rgba("flow_dir", &v)
        );
        assert_ne!(hue, output_colors(&v));
        assert_eq!(output_colors_for("height", &m), output_colors(&m));
        assert_eq!(output_colors_for("", &m), output_colors(&m));
    }

    #[test]
    fn gpu_the_colour_layer_drapes_the_colour_on_the_lit_terrain() {
        let Some(mut b) = bridge_with(Some(Caps::software(None).with_page_px(64))) else {
            return;
        };
        let view = ViewOptions::default();
        b.set_view(&view);
        let height = Data::Field(Arc::new(terrain(128)));
        b.show_rung(1, 128, &height);
        settle(&mut b);
        let cam = CameraState::isometric(b.scene_bounds().expect("bounds"), 1.6);
        let bare = shot(&mut b, cam, view);
        assert_eq!(b.status().color_res, None);
        b.set_drape(Some(&Data::Field(Arc::new(colour(128)))));
        b.show_rung(2, 128, &height);
        let draped = shot(&mut b, cam, view);
        assert!(
            mean_diff(&bare, &draped) > 2.0,
            "the colour changes the image"
        );
        assert_eq!(b.status().color_res, Some(128));
        assert!(b.status().color_pages > 0);
        // Color off: the neutral albedo again, without a new rung
        let mut off = view;
        off.layers.color = false;
        let neutral = shot(&mut b, cam, off);
        assert!(
            mean_diff(&bare, &neutral) < 0.5,
            "Color off shows no colour"
        );
        assert_eq!(b.status().color_res, None);
        // Light off keeps the colour, under an even light
        let mut unlit = view;
        unlit.layers.light = false;
        let flat_light = shot(&mut b, cam, unlit);
        assert!(
            mean_diff(&draped, &flat_light) > 1.0,
            "Light off changes the image"
        );
        assert_eq!(b.status().color_res, Some(128));
    }

    #[test]
    fn gpu_a_standard_output_is_drawn_with_its_gradient() {
        let Some(mut b) = bridge_with(None) else {
            return;
        };
        let r = Region::on_grid(1.0, 0, 0, 256, 256);
        let m = Field::from_fn(FieldKind::Mask, r, |x, y, _| ((x + y) % 64) as f32 / 63.0);
        let data = Data::Field(Arc::new(m));
        let albedo = ViewOptions {
            mode: DisplayMode::Albedo,
            ..ViewOptions::default()
        };
        b.set_view(&albedo);
        b.show_rung(1, 256, &data);
        settle(&mut b);
        let bounds = b.scene_bounds().expect("bounds");
        let cam = CameraState::isometric(bounds, 1.6);
        let grey = shot(&mut b, cam, albedo);
        b.show_rung_of(2, 256, "snow_depth", &data);
        let snow = shot(&mut b, cam, albedo);
        assert!(
            mean_diff(&grey, &snow) > 2.0,
            "the gradient changes the image"
        );
    }

    #[test]
    fn colour_pages_of_slope_and_normal_differ_from_the_height_ramp() {
        let f = terrain(64);
        let r = f.min_max(0).unwrap();
        let a = level_colors(&f, ColorSource::HeightRamp, r);
        let b = level_colors(&f, ColorSource::Slope, r);
        let c = level_colors(&f, ColorSource::Normal, r);
        assert_eq!(a.len(), 64 * 64 * 4);
        assert!(mean_diff(&a, &b) > 1.0 && mean_diff(&b, &c) > 1.0);
        // flat ground: a normal pointing up, the first slope colour
        let flat = Field::filled(FieldKind::Height, f.region, 3.0);
        assert_eq!(
            level_colors(&flat, ColorSource::Normal, r)[0..3],
            [128, 128, 255]
        );
        assert_eq!(
            level_colors(&flat, ColorSource::Slope, r)[0..3],
            SLOPE_RAMP[0]
        );
    }

    #[test]
    fn mirror_takes_tiles_and_returns_their_pages() {
        let r = Region::on_grid(32.0, 0, 0, 512, 512);
        let layout = TerrainLayout::new(r, 64, 256).unwrap();
        assert_eq!(layout.min_level, 1);
        let mut m = Mirror::new(layout, None);
        assert!(m.field.data().iter().all(|v| *v == 0.0));
        let seed = Field::filled(
            FieldKind::Height,
            Region::on_grid(64.0, 0, 0, 256, 256),
            7.0,
        );
        let seeded = Mirror::new(layout, Some(&seed));
        assert!(seeded.field.data().iter().all(|v| *v == 7.0));
        let tile = Field::filled(
            FieldKind::Height,
            Region::on_grid(32.0, 0, 0, 256, 256),
            100.0,
        );
        let all = m.all_pages();
        assert_eq!(all.len(), layout.page_ids().len());
        assert_eq!(all[0].0.level, layout.max_level());
        let pages = m.add_tile(&tile);
        assert!(!pages.is_empty());
        assert!(pages.iter().all(|(id, _)| id.level == 1));
        // the tile covers the first quarter of level 1 (128 x 128 px = 2 x 2 pages, plus gutters)
        assert!(pages.len() >= 4 && pages.len() < layout.pages_of_level(1).len());
        assert_eq!(m.field.get(0, 0, 0), Some(100.0));
        assert_eq!(m.field.get(255, 255, 0), Some(0.0));
    }

    #[test]
    fn light_maps_follow_the_request() {
        let f = terrain(64);
        let (ao, lit) = light_maps(&f, SunDir::new(315.0, 35.0), 0.3, (true, false)).unwrap();
        assert!(ao.is_some() && lit.is_none());
        let (ao, lit) = light_maps(&f, SunDir::new(315.0, 10.0), 0.3, (false, true)).unwrap();
        assert!(ao.is_none());
        let lit = lit.unwrap();
        assert!(
            lit.data().iter().any(|v| *v < 0.5),
            "a low sun casts shadows"
        );
    }

    #[test]
    fn gpu_terrain_shows_and_picks() {
        let Some(mut b) = bridge_with(None) else {
            return;
        };
        let cam0 = CameraState::isometric(Bounds::default_world(), 1.6);
        let sky = shot(&mut b, cam0, ViewOptions::default());
        assert!(b.scene_bounds().is_none());
        let bounds = shown(&mut b, terrain(256));
        let st = b.status();
        assert_eq!(st.pages_resident, st.pages_total);
        assert_eq!(st.light_maps, LightMapState::Ready);
        assert_eq!(st.res, Some(256));
        let cam = CameraState::isometric(bounds, 1.6);
        let img = shot(&mut b, cam, ViewOptions::default());
        assert!(mean_diff(&sky, &img) > 5.0, "terrain changes the image");
        let renders = b.status().renders;
        let _ = shot(&mut b, cam, ViewOptions::default());
        assert_eq!(b.status().renders, renders, "no change, no render");
        let hit = b
            .pick(&cam, SIZE, [160.0, 100.0])
            .expect("terrain under the centre");
        assert!(hit[2] > 0.0 && hit[0] > 0.0 && hit[0] < 16_384.0);
        assert!(
            b.pick(&cam, SIZE, [1.0, 1.0]).is_none(),
            "sky in the corner"
        );
        // half scale while interacting
        let img = b.render(&FrameRequest {
            size: SIZE,
            camera: cam,
            view: ViewOptions::default(),
            interacting: true,
            globe: None,
        });
        assert!(img.is_some());
        let full = b.caps.render_size(SIZE);
        assert_eq!(b.status().render_size, [full[0] / 2, full[1] / 2]);
        // paths show a message, no terrain
        b.show_rung(2, 256, &Data::Paths(Arc::new(PathSet::default())));
        settle(&mut b);
        assert!(b.status().message.is_some());
        assert!(b.scene_bounds().is_none());
    }

    fn points_on(f: &Field, n: usize) -> Arc<PointSet> {
        let r = f.region;
        let (w, h) = (f64::from(r.w) * r.px, f64::from(r.h) * r.px);
        let mut p = PointSet::default();
        for i in 0..n {
            let t = (i as f64 + 0.5) / n as f64;
            p.push(terrane_core::points::Point::at([
                r.origin.x + w * (0.2 + 0.6 * t),
                r.origin.y + h * (0.5 + 0.3 * (t * 12.0).sin()),
            ]));
        }
        Arc::new(p)
    }

    fn a_path(f: &Field) -> Arc<PathSet> {
        use terrane_core::paths::{CurveKind, Knot, PathCurve};
        let r = f.region;
        let s = f64::from(r.w) * r.px;
        let knots = [(0.1, 0.1), (0.5, 0.8), (0.9, 0.3)]
            .iter()
            .map(|(x, y)| Knot::at(DVec2::new(r.origin.x + s * x, r.origin.y + s * y)))
            .collect();
        Arc::new(PathSet {
            paths: vec![PathCurve {
                knots,
                closed: false,
                kind: CurveKind::Polyline,
            }],
        })
    }

    /// The default look with the Water layer off.
    fn no_water() -> ViewOptions {
        ViewOptions {
            water: false,
            ..ViewOptions::default()
        }
    }

    fn lake(f: &Field) -> Field {
        let r = f.region;
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (u, v) = (x as f32 / r.w as f32 - 0.3, y as f32 / r.h as f32 - 0.7);
            (60.0 - 600.0 * (u * u + v * v)).max(0.0)
        })
    }

    #[test]
    fn v2_options_map_onto_the_renderer() {
        let s = view_settings(&ViewOptions::default(), 0.0, 0.0);
        assert_eq!(s.display.mode, RenderMode::Lit);
        assert!(s.display.water && !s.display.reference && !s.display.tiling.repeat);
        for (m, r) in [
            (DisplayMode::MaskOverlay, RenderMode::MaskOverlay),
            (DisplayMode::ContourOverlay, RenderMode::ContourOverlay),
            (DisplayMode::Flat2d, RenderMode::Flat2d),
            (DisplayMode::Slope, RenderMode::Lit),
        ] {
            assert_eq!(render_mode(m), r);
        }
        let v = ViewOptions {
            mode: DisplayMode::Flat2d,
            water: true,
            reference: true,
            tiling: true,
            ..ViewOptions::default()
        };
        let s = view_settings(&v, 0.0, 0.0);
        assert_eq!(s.display.mode, RenderMode::Flat2d);
        assert!(s.display.water && s.display.reference);
        assert!(s.display.tiling.repeat && s.display.tiling.borders);
        // the tiling preview belongs to Flat 2D only
        let s = view_settings(
            &ViewOptions {
                mode: DisplayMode::Lit,
                ..v
            },
            0.0,
            0.0,
        );
        assert!(!s.display.tiling.repeat);
    }

    #[test]
    fn topographic_maps_onto_the_renderer_with_the_sea_level() {
        assert_eq!(
            render_mode(DisplayMode::Topographic),
            RenderMode::Topographic
        );
        let v = ViewOptions {
            mode: DisplayMode::Topographic,
            exaggeration: 2.0,
            ..ViewOptions::default()
        };
        let s = view_settings(&v, 0.0, 15.0);
        assert_eq!(s.display.mode, RenderMode::Topographic);
        // the sea level follows the exaggeration of the shown heights
        assert_eq!(s.display.sea_level_m, 30.0);
        assert_eq!(light_maps_for(&v), (true, false));
        assert_eq!(color_source(DisplayMode::Topographic, true), None);
    }

    #[test]
    fn the_map_look_belongs_to_flat_2d() {
        let v = ViewOptions {
            mode: DisplayMode::Flat2d,
            map_look: true,
            ..ViewOptions::default()
        };
        let s = view_settings(&v, 0.0, 0.0);
        assert!(s.display.map_look);
        assert_eq!(s.display.shading(), RenderMode::Topographic);
        let lit = ViewOptions {
            mode: DisplayMode::Lit,
            ..v
        };
        assert!(!view_settings(&lit, 0.0, 0.0).display.map_look);
    }

    #[test]
    fn overlays_are_recognised() {
        let f = Arc::new(terrain(32));
        let v = no_water();
        let water = ViewOptions { water: true, ..v };
        let mask_mode = ViewOptions {
            mode: DisplayMode::MaskOverlay,
            ..v
        };
        let pts = Data::Points(points_on(&f, 3));
        assert!(matches!(
            overlay_of("points", &pts, &v),
            Some(Overlay::Points(_))
        ));
        let paths = Data::Paths(a_path(&f));
        assert!(matches!(
            overlay_of("path", &paths, &v),
            Some(Overlay::Paths(_))
        ));
        let depth = Data::Field(f.clone());
        assert!(
            overlay_of(WATER_DEPTH_PORT, &depth, &v).is_none(),
            "Water is off"
        );
        assert!(matches!(
            overlay_of(WATER_DEPTH_PORT, &depth, &water),
            Some(Overlay::Water(_))
        ));
        assert!(overlay_of("height", &depth, &water).is_none());
        let m = Arc::new(Field::filled(FieldKind::Mask, f.region, 0.5));
        let mask = Data::Field(m.clone());
        assert!(
            overlay_of("mask", &mask, &v).is_none(),
            "Lit shows the mask flat"
        );
        assert!(matches!(
            overlay_of("mask", &mask, &mask_mode),
            Some(Overlay::Mask(_))
        ));
        let mut set = MaskSet::default();
        set.insert("snow", m).unwrap();
        set.insert(WATER_DEPTH_PORT, f.clone()).unwrap();
        let set = Data::Masks(Arc::new(set));
        assert!(matches!(
            overlay_of("masks", &set, &water),
            Some(Overlay::Water(_))
        ));
        assert!(matches!(
            overlay_of("masks", &set, &mask_mode),
            Some(Overlay::Mask(m)) if m.kind == FieldKind::Mask
        ));
        assert!(overlay_of("masks", &set, &v).is_none());
    }

    #[test]
    fn grid_paths_and_flat_ground() {
        assert_eq!(grid_step(16_384.0), 2_000.0);
        assert_eq!(grid_step(1_000.0), 100.0);
        assert_eq!(grid_step(0.0), 0.0);
        assert_eq!(grid_step(f64::NAN), 0.0);
        let g = grid_lines(DVec2::ZERO, DVec2::splat(16_384.0), GRID_COLOR);
        // 9 lines (0, 2000 ... 16000) each way, 128 draped pieces each, 2 vertices a piece
        assert_eq!(g.len(), 2 * 9 * 128 * 2);
        assert!(g.iter().all(|v| v.draped));
        assert!(grid_lines(DVec2::ZERO, DVec2::ZERO, GRID_COLOR).is_empty());
        let f = terrain(32);
        let l = path_lines(&a_path(&f), 16_384.0);
        assert!(!l.is_empty() && l.len().is_multiple_of(2));
        assert!(l.iter().all(|v| v.color == PATH_COLOR));
        assert!(path_lines(&PathSet::default(), f64::NAN).is_empty());
        let b = Aabb::new(DVec3::ZERO, DVec3::new(100.0, 50.0, 10.0));
        assert_eq!(
            flat_ground(DVec2::new(10.0, 10.0), &b, false),
            Some(DVec2::new(10.0, 10.0))
        );
        assert_eq!(flat_ground(DVec2::new(110.0, 10.0), &b, false), None);
        assert_eq!(
            flat_ground(DVec2::new(110.0, -10.0), &b, true),
            Some(DVec2::new(10.0, 40.0))
        );
        assert_eq!(flat_ground(DVec2::NAN, &b, true), None);
        // the water surface follows the exaggeration
        let caps = Caps::software(None);
        let source = |depth: Field| WaterSource {
            depth: Arc::new(depth),
            kinds: None,
        };
        let d = source(lake(&f));
        let rung = WaterGround::Height(Arc::new(f.clone()));
        let a = water_map(&d, &rung, 1.0, &caps).expect("water");
        let b2 = water_map(&d, &rung, 2.0, &caps).expect("water");
        assert_ne!(a, b2);
        let dry = source(Field::new(FieldKind::Height, f.region));
        assert!(water_map(&dry, &rung, 1.0, &caps).is_none());
        // on the terrain on screen: the same surface, whatever exaggeration the scene has
        let scene = prepare_scene(&Shown::Height(Arc::new(f.clone())), &caps, 3.0).unwrap();
        let on_screen = WaterGround::Scene(Arc::new(scene));
        let c = water_map(&d, &on_screen, 2.0, &caps).expect("water");
        assert_eq!((c.w, c.h, c.rect), (b2.w, b2.h, b2.rect));
        for (y, x) in (0..c.h).flat_map(|y| (0..c.w).map(move |x| (y, x))) {
            assert!((c.level(x, y) - b2.level(x, y)).abs() < 1e-3);
            assert_eq!(c.allows_water(x, y), b2.allows_water(x, y));
        }
    }

    #[test]
    fn a_reference_file_is_read_and_capped() {
        let dir = std::env::temp_dir().join(format!("terrane-ref-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("ref.png");
        image::RgbaImage::from_fn(300, 100, |x, _| image::Rgba([(x % 256) as u8, 0, 0, 255]))
            .save(&p)
            .unwrap();
        let (rgba, size) = load_reference(&p, 2048).unwrap();
        assert_eq!(size, [300, 100]);
        assert_eq!(rgba.len(), 300 * 100 * 4);
        let (_, small) = load_reference(&p, 150).unwrap();
        assert_eq!(small, [150, 50]);
        assert!(load_reference(&dir.join("missing.png"), 64).is_err());
        std::fs::write(dir.join("bad.png"), b"not an image").unwrap();
        assert!(load_reference(&dir.join("bad.png"), 64).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// V2 wired into the app: overlays on the terrain, the V2 modes, grid and reference.
    #[test]
    fn water_is_found_among_the_further_outputs() {
        let f = terrain(64);
        let depth = Data::Field(Arc::new(lake(&f)));
        let water = ViewOptions {
            water: true,
            ..ViewOptions::default()
        };
        let also = vec![(WATER_DEPTH_PORT.to_string(), depth.clone())];
        assert!(water_of(&also, &water).is_some());
        assert!(water_of(&also, &no_water()).is_none(), "Water off");
        assert!(water_of(&[("lakes".into(), depth)], &water).is_none());
        assert!(water_of(&[], &water).is_none());
    }

    /// The kinds of water come from the water type output next to the depth, else from the masks
    /// next to it in its mask set; a depth alone says nothing.
    #[test]
    fn the_water_says_what_is_salt_and_what_is_fresh() {
        let f = terrain(64);
        let depth = Arc::new(lake(&f));
        let types = Arc::new(Field::filled(FieldKind::Scalar, f.region, 4.0));
        let on = ViewOptions {
            water: true,
            ..ViewOptions::default()
        };
        let d = (WATER_DEPTH_PORT.to_string(), Data::Field(depth.clone()));
        let t = (WATER_TYPE_PORT.to_string(), Data::Field(types.clone()));
        assert!(
            water_of(std::slice::from_ref(&d), &on)
                .unwrap()
                .kinds
                .is_none()
        );
        assert!(
            water_of(std::slice::from_ref(&t), &on).is_none(),
            "no depth"
        );
        let w = water_of(&[d, t], &on).unwrap();
        assert!(matches!(&w.kinds, Some(WaterKind::Types(k)) if Arc::ptr_eq(k, &types)));
        let ground = WaterGround::Height(Arc::new(f.clone()));
        let map = water_map(&w, &ground, 1.0, &Caps::hardware()).expect("water");
        assert_eq!(map.is_fresh(0, 0), Some(false));
        let of = |keys: &[&'static str]| {
            let mut m = MaskSet::default();
            m.maps.insert(WATER_DEPTH_PORT.into(), depth.clone());
            for k in keys {
                m.maps.insert((*k).into(), types.clone());
            }
            WaterSource::of_masks(&m).unwrap().kinds
        };
        assert!(of(&[]).is_none());
        assert!(matches!(of(&["fresh_water"]), Some(WaterKind::Fresh(_))));
        assert!(matches!(
            of(&["fresh_water", "salt_water"]),
            Some(WaterKind::Salt([Some(_), None]))
        ));
        assert!(matches!(
            of(&["fresh_water", "sea"]),
            Some(WaterKind::Salt([None, Some(_)]))
        ));
    }

    /// HA1: the water depth that comes with a viewed height is drawn with View > Water only;
    /// a height without one shows no water.
    #[test]
    fn gpu_water_comes_with_the_viewed_height() {
        let Some(mut b) = bridge_with(None) else {
            return;
        };
        let f = terrain(256);
        let bounds = shown(&mut b, f.clone());
        let cam = CameraState::isometric(bounds, 1.6);
        let lit = shot(&mut b, cam, no_water());
        let stats = |b: &RenderBridge| b.renderer.as_ref().unwrap().feature_stats();
        let height = Data::Field(Arc::new(f.clone()));
        let also = vec![(
            WATER_DEPTH_PORT.to_string(),
            Data::Field(Arc::new(lake(&f))),
        )];
        // Water off: the water depth next to the height is not drawn
        b.show_output_with(2, 256, "height", 1, &height, &also);
        let _ = shot(&mut b, cam, no_water());
        assert_eq!(stats(&b).water_nodes, 0);
        assert_eq!(b.status().water_nodes, 0);
        // Water on: drawn on the height
        let dry_bytes = b.status().texture_bytes;
        let water = ViewOptions {
            water: true,
            ..ViewOptions::default()
        };
        b.set_view(&water);
        b.show_output_with(3, 256, "height", 1, &height, &also);
        let wet = shot(&mut b, cam, water);
        // one texture instead of the empty one of one pixel
        assert_eq!(b.status().texture_bytes, dry_bytes - 4 + 256 * 256 * 4);
        assert!(stats(&b).water_nodes > 0);
        assert!(b.status().water_nodes > 0, "the probe counts it");
        assert!(mean_diff(&lit, &wet) > 0.2, "water changes the image");
        // the same rung again (every frame) keeps it
        b.show_output_with(3, 256, "height", 1, &height, &also);
        let _ = shot(&mut b, cam, water);
        assert!(stats(&b).water_nodes > 0);
        // off: gone; on again: the latest rung's water comes back
        b.set_view(&no_water());
        let _ = shot(&mut b, cam, no_water());
        assert_eq!(stats(&b).water_nodes, 0);
        b.set_view(&water);
        b.show_output_with(3, 256, "height", 1, &height, &also);
        let _ = shot(&mut b, cam, water);
        assert!(stats(&b).water_nodes > 0);
        // a height without water (another node): no water, no error
        b.show_output_with(4, 256, "height", 1, &height, &[]);
        let dry = shot(&mut b, cam, water);
        assert_eq!(stats(&b).water_nodes, 0);
        assert_eq!(
            b.status().texture_bytes,
            dry_bytes,
            "no memory for water that is not there"
        );
        assert!(mean_diff(&lit, &dry) < 0.05, "the dry terrain again");
        assert!(b.status().error.is_none() && b.status().message.is_none());
    }

    #[test]
    fn gpu_v2_features_reach_the_viewport() {
        let Some(mut b) = bridge_with(None) else {
            return;
        };
        let f = terrain(256);
        let bounds = shown(&mut b, f.clone());
        let cam = CameraState::isometric(bounds, 1.6);
        let lit = shot(&mut b, cam, ViewOptions::default());
        let stats = |b: &RenderBridge| b.renderer.as_ref().unwrap().feature_stats();
        // points are drawn on the terrain, which stays
        b.show_output(2, 256, "points", 1, &Data::Points(points_on(&f, 500)));
        let img = shot(&mut b, cam, ViewOptions::default());
        assert_eq!(stats(&b).points, 500);
        assert!(mean_diff(&lit, &img) > 0.05, "the points change the image");
        assert_eq!(b.scene_bounds(), Some(bounds));
        assert!(b.status().message.is_none());
        // paths replace the points
        b.show_output(3, 256, "path", 1, &Data::Paths(a_path(&f)));
        let _ = shot(&mut b, cam, ViewOptions::default());
        assert_eq!(stats(&b).points, 0);
        assert!(stats(&b).line_segments > 0);
        // a water depth with View > Water
        let water = ViewOptions {
            water: true,
            ..ViewOptions::default()
        };
        b.set_view(&water);
        b.show_output(
            4,
            256,
            WATER_DEPTH_PORT,
            1,
            &Data::Field(Arc::new(lake(&f))),
        );
        let wet = shot(&mut b, cam, water);
        assert!(stats(&b).water_nodes > 0);
        assert_eq!(stats(&b).line_segments, 0, "the paths went");
        assert!(mean_diff(&lit, &wet) > 0.2, "water changes the image");
        // back to the heights of the same document: the water stays; an edit removes it
        b.show_output(5, 256, "height", 1, &Data::Field(Arc::new(f.clone())));
        let _ = shot(&mut b, cam, water);
        assert!(stats(&b).water_nodes > 0);
        b.show_output(6, 256, "height", 2, &Data::Field(Arc::new(f.clone())));
        let dry = shot(&mut b, cam, water);
        assert_eq!(stats(&b).water_nodes, 0);
        assert!(mean_diff(&lit, &dry) < 0.05, "the dry terrain again");
        // the Mask overlay mode drapes a viewed mask
        let mask_mode = ViewOptions {
            mode: DisplayMode::MaskOverlay,
            ..ViewOptions::default()
        };
        b.set_view(&mask_mode);
        let m = Field::from_fn(
            FieldKind::Mask,
            f.region,
            |x, _, _| {
                if x < 128 { 1.0 } else { 0.0 }
            },
        );
        b.show_output(7, 256, "mask", 2, &Data::Field(Arc::new(m)));
        let masked = shot(&mut b, cam, mask_mode);
        assert_eq!(b.scene_bounds(), Some(bounds), "the terrain stays");
        assert!(mean_diff(&lit, &masked) > 1.0, "the mask shows");
        // the grid
        let grid = ViewOptions {
            grid: true,
            ..ViewOptions::default()
        };
        let gridded = shot(&mut b, cam, grid);
        assert!(stats(&b).line_segments > 0);
        assert!(mean_diff(&lit, &gridded) > 0.05);
        let _ = shot(&mut b, cam, ViewOptions::default());
        assert_eq!(stats(&b).line_segments, 0);
        // Flat 2D picks straight down; the tiling preview repeats the terrain
        let flat = ViewOptions {
            mode: DisplayMode::Flat2d,
            ..ViewOptions::default()
        };
        let top = CameraState {
            ortho_height: 3.0 * (bounds.max[1] - bounds.min[1]),
            ..cam
        };
        let one = shot(&mut b, top, flat);
        let hit = b
            .pick(&top, SIZE, [160.0, 100.0])
            .expect("the pivot is on the terrain");
        assert!((hit[0] - top.pivot[0]).abs() < 1e-6 && (hit[1] - top.pivot[1]).abs() < 1e-6);
        assert!(
            b.pick(&top, SIZE, [1.0, 100.0]).is_none(),
            "beside the terrain"
        );
        let tiled_view = ViewOptions {
            tiling: true,
            ..flat
        };
        let tiled = shot(&mut b, top, tiled_view);
        assert!(mean_diff(&one, &tiled) > 1.0, "copies around the terrain");
        assert!(
            b.pick(&top, SIZE, [1.0, 100.0]).is_some(),
            "a copy of the terrain"
        );
        // the reference overlay is drawn by the renderer
        let dir = std::env::temp_dir().join(format!("terrane-v2ref-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("ref.png");
        image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 0, 0, 255]))
            .save(&file)
            .unwrap();
        let settings = ReferenceSettings {
            path: file.display().to_string(),
            rect: [bounds.min[0], bounds.min[1], bounds.max[0], bounds.max[1]],
            opacity: 0.8,
            locked: false,
        };
        let with_ref = ViewOptions {
            reference: true,
            ..ViewOptions::default()
        };
        b.set_view(&with_ref);
        b.set_reference_from(Some((file.clone(), settings.clone())));
        settle(&mut b);
        b.set_reference_from(Some((file.clone(), settings)));
        assert!(b.draws_reference());
        let red = shot(&mut b, cam, with_ref);
        assert!(mean_diff(&lit, &red) > 2.0, "the image is draped");
        b.set_reference_from(None);
        assert!(!b.draws_reference());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gpu_display_modes_change_the_image() {
        let Some(mut b) = bridge_with(None) else {
            return;
        };
        let bounds = shown(&mut b, terrain(256));
        let cam = CameraState::isometric(bounds, 1.6);
        let lit = shot(&mut b, cam, ViewOptions::default());
        for m in DisplayMode::available_modes() {
            // Mask overlay without a mask looks like Lit (gpu_v2_features_reach_the_viewport)
            if m == DisplayMode::Lit || m == DisplayMode::MaskOverlay {
                continue;
            }
            let v = ViewOptions {
                mode: m,
                ..ViewOptions::default()
            };
            let img = shot(&mut b, cam, v);
            assert!(mean_diff(&lit, &img) > 0.5, "{m:?} looks like Lit");
        }
        // sun and exaggeration change the image too
        let low_sun = shot(
            &mut b,
            cam,
            ViewOptions {
                sun_elevation_deg: 8.0,
                ..ViewOptions::default()
            },
        );
        assert!(mean_diff(&lit, &low_sun) > 0.5);
        let tall = ViewOptions {
            exaggeration: 3.0,
            ..ViewOptions::default()
        };
        b.set_view(&tall);
        b.show_rung(1, 256, &Data::Field(Arc::new(terrain(256))));
        let img = shot(&mut b, cam, tall);
        assert!(mean_diff(&lit, &img) > 0.5);
        assert!(b.scene_bounds().unwrap().max[2] > bounds.max[2] * 2.0);
    }

    #[test]
    fn gpu_tiled_rung_fills_page_by_page() {
        let caps = Caps {
            max_texture_px: 256,
            ..Caps::software(None).with_page_px(64)
        };
        let Some(mut b) = bridge_with(Some(caps)) else {
            return;
        };
        // the 256 rung on screen first
        let _ = shown(&mut b, terrain(256));
        let full = terrain(512);
        let region = full.region;
        let tiles: Vec<PreviewTile> = (0..4)
            .map(|i| {
                let sub = Region::on_grid(region.px, (i % 2) * 256, (i / 2) * 256, 256, 256);
                PreviewTile {
                    generation: 2,
                    res: 512,
                    target: terrane_core::graph::PortRef::new(
                        terrane_core::graph::NodeId(0),
                        "height",
                    ),
                    region: sub,
                    data: Data::Field(Arc::new(full.crop(&sub).unwrap())),
                    done: i as usize + 1,
                    total: 4,
                    attempt: 0,
                }
            })
            .collect();
        let mut resident = Vec::new();
        for t in tiles {
            b.feed_tiles(vec![t], |_| region);
            settle(&mut b);
            let s = b.status();
            resident.push((s.tiles_done, s.pages_resident, s.pages_total));
        }
        assert_eq!(resident.last().unwrap().0, 4);
        assert!(
            resident.iter().all(|r| r.1 == r.2),
            "seeded pages stay resident: {resident:?}"
        );
        // The layout is the 512 one now, and the seed came from the 256 rung.
        let total = resident[0].2;
        assert!(total > 0);
        let mid = b.scene_bounds().unwrap();
        assert!(mid.max[2] > 1000.0);
        b.show_rung(2, 512, &Data::Field(Arc::new(full)));
        settle(&mut b);
        let s = b.status();
        assert_eq!(s.res, Some(512));
        assert_eq!(s.pages_resident, s.pages_total);
        assert_eq!(s.tiles_done, s.tiles_total);
    }

    fn tiles_of(full: &Field, generation: u64) -> Vec<PreviewTile> {
        let region = full.region;
        let half = region.w / 2;
        (0..4)
            .map(|i| {
                let sub = Region::on_grid(
                    region.px,
                    i64::from((i % 2) * half),
                    i64::from((i / 2) * half),
                    half,
                    half,
                );
                PreviewTile {
                    generation,
                    res: region.w,
                    target: terrane_core::graph::PortRef::new(
                        terrane_core::graph::NodeId(0),
                        "height",
                    ),
                    region: sub,
                    data: Data::Field(Arc::new(full.crop(&sub).unwrap())),
                    done: i as usize + 1,
                    total: 4,
                    attempt: 0,
                }
            })
            .collect()
    }

    fn small_caps() -> Caps {
        Caps {
            max_texture_px: 256,
            ..Caps::software(None).with_page_px(64)
        }
    }

    #[test]
    fn gpu_an_edit_during_a_tiled_rung_abandons_the_fill() {
        // Cancel on edit: a tiled rung of generation 2 is filling (its seed job still on the
        // way back) when the edit's first rung (generation 3) arrives. The fill must end: no
        // "Tiles n of m" and no busy viewport left behind, the new rung on screen.
        let Some(mut b) = bridge_with(Some(small_caps())) else {
            return;
        };
        let _ = shown(&mut b, terrain(256));
        let full = terrain(512);
        let region = full.region;
        let mut tiles = tiles_of(&full, 2).into_iter();
        b.feed_tiles(vec![tiles.next().unwrap()], |_| region);
        // the seed job has finished but its result is not taken yet: the edit's rung arrives
        b.show_rung(3, 256, &Data::Field(Arc::new(terrain(256))));
        settle(&mut b);
        let s = b.status();
        assert_eq!((s.generation, s.res), (Some(3), Some(256)));
        assert!(
            s.tiles_total == 0 || s.tiles_done >= s.tiles_total,
            "a stale fill is left: {} of {}",
            s.tiles_done,
            s.tiles_total
        );
        assert!(!s.busy(), "the viewport stays busy: {s:?}");
        assert!(s.error.is_none(), "{:?}", s.error);
        assert_eq!(s.pages_resident, s.pages_total);
    }

    /// A bridge with the 256 rung of generation 2 on screen, and `n` of the 4 tiles of its 512
    /// rung.
    fn partly_filled(n: usize) -> Option<(RenderBridge, Field)> {
        // no texture cap: the 512 rung has page numbers that the 256 rung has too
        let mut b = bridge_with(Some(Caps::software(None).with_page_px(64)))?;
        b.show_rung(2, 256, &Data::Field(Arc::new(terrain(256))));
        settle(&mut b);
        let full = terrain(512);
        let region = full.region;
        for t in tiles_of(&full, 2).into_iter().take(n) {
            b.feed_tiles(vec![t], |_| region);
        }
        settle(&mut b);
        assert!(b.status().busy(), "tiles are to come");
        Some((b, full))
    }

    /// The scene and the page textures are of the same terrain grid.
    fn layouts_agree(b: &RenderBridge) -> bool {
        let shown = b.renderer.as_ref().and_then(|r| r.layout());
        b.scene.as_ref().map(|s| &s.layout) == shown
    }

    #[test]
    fn gpu_a_fill_that_fails_ends_with_the_last_whole_picture() {
        let Some((mut b, _)) = partly_filled(1) else {
            return;
        };
        let running = PreviewNow {
            idle: false,
            issued: 2,
            latest: Some((2, 256)),
        };
        b.end_fill(running);
        assert!(b.status().busy(), "the next tile is still to come");
        // the tile failed: the engine bridge is idle, the newest picture is the 256 rung
        b.end_fill(PreviewNow {
            idle: true,
            ..running
        });
        settle(&mut b);
        let s = b.status();
        assert!(!s.busy(), "busy for ever: {s:?}");
        assert_eq!((s.generation, s.res), (Some(2), Some(256)));
        assert!(layouts_agree(&b), "the colours need the scene's own pages");
        assert_eq!(s.pages_resident, s.pages_total);
        // and at rest nothing starts again
        let sent = b.upload_stats();
        b.end_fill(PreviewNow {
            idle: true,
            ..running
        });
        assert!(!b.pump());
        assert_eq!(b.upload_stats(), sent);
    }

    #[test]
    fn gpu_a_fill_that_fails_ends_after_a_change_of_exaggeration() {
        let Some((mut b, _)) = partly_filled(1) else {
            return;
        };
        let mut view = b.view;
        view.exaggeration = 2.0;
        b.set_view(&view);
        let failed = PreviewNow {
            idle: true,
            issued: 2,
            latest: Some((2, 256)),
        };
        assert!(b.end_fill(failed), "the fill keeps the lower rung away");
        // what `update` does then
        b.show_rung(2, 256, &Data::Field(Arc::new(terrain(256))));
        settle(&mut b);
        assert!(!b.status().busy());
        assert!(layouts_agree(&b));
        assert_eq!(b.scene.as_ref().map(|s| s.exaggeration), Some(2.0));
    }

    #[test]
    fn gpu_a_mask_during_a_fill_ends_it() {
        let Some((mut b, _)) = partly_filled(1) else {
            return;
        };
        let view = ViewOptions {
            mode: DisplayMode::MaskOverlay,
            ..ViewOptions::default()
        };
        b.set_view(&view);
        // the user views a mask: request 3 runs, then its picture comes
        let mut now = PreviewNow {
            idle: false,
            issued: 3,
            latest: Some((2, 256)),
        };
        b.end_fill(now);
        settle(&mut b);
        assert!(!b.status().busy(), "{:?}", b.status());
        let mask = Field::filled(FieldKind::Mask, terrain(256).region, 1.0);
        b.show_output(3, 256, "mask", 1, &Data::Field(Arc::new(mask)));
        now.idle = true;
        now.latest = Some((3, 256));
        b.end_fill(now);
        settle(&mut b);
        assert!(!b.status().busy(), "{:?}", b.status());
        assert!(layouts_agree(&b), "the terrain under the mask is whole");
        assert!(b.mask_on);
    }

    #[test]
    fn gpu_colours_wait_while_a_fill_has_other_pages() {
        let Some((mut b, full)) = partly_filled(1) else {
            return;
        };
        let sent = b.upload_stats().color_bytes;
        let mut view = b.view;
        view.mode = DisplayMode::HeightRamp;
        b.set_view(&view);
        settle(&mut b);
        assert_eq!(
            b.upload_stats().color_bytes,
            sent,
            "colours of the old grid"
        );
        assert!(b.error.is_none(), "{:?}", b.error);
        // the whole rung: colours for its pages
        let region = full.region;
        for t in tiles_of(&full, 2).into_iter().skip(1) {
            b.feed_tiles(vec![t], |_| region);
            settle(&mut b);
        }
        let now = PreviewNow {
            idle: true,
            issued: 2,
            latest: Some((2, 512)),
        };
        // the last picture can wait for a job: its fill stays until it is on screen
        b.end_fill(now);
        assert!(b.fill.is_some(), "a normal end is not cut short");
        b.show_rung(2, 512, &Data::Field(Arc::new(full)));
        settle(&mut b);
        b.end_fill(now);
        assert!(b.fill.is_none());
        let s = b.status();
        assert_eq!((s.res, s.busy()), (Some(512), false));
        assert_eq!(s.color_pages, s.pages_total);
    }

    #[test]
    fn gpu_the_view_does_not_wait_for_a_job_that_panicked() {
        let Some(mut b) = bridge_with(Some(small_caps())) else {
            return;
        };
        let _ = shown(&mut b, terrain(256));
        // the light maps
        let key = b.light_key.take().expect("light maps");
        (b.light_job, b.light) = (Some(key), LightMapState::Computing);
        assert!(b.status().busy());
        b.apply_light(b.epoch, b.scene_serial, key, no_panic(|| panic!("light")));
        assert!(!b.pump() && !b.status().busy(), "{:?}", b.status());
        assert!(b.error.as_ref().is_some_and(|e| e.contains(PANICKED)));
        // the terrain
        b.preparing = b.shown_key.take();
        assert!(b.pump(), "it waits for the terrain");
        b.apply_prepared(b.epoch, no_panic(|| panic!("terrain")));
        assert!(!b.pump() && !b.status().busy(), "{:?}", b.status());
        assert_eq!(b.message.as_deref(), Some(PANICKED));
        // the next picture comes
        b.show_rung(2, 256, &Data::Field(Arc::new(terrain(256))));
        settle(&mut b);
        assert!(b.scene_bounds().is_some() && b.message.is_none());
    }

    #[test]
    fn gpu_a_job_wakes_the_window_when_its_result_is_there() {
        let Some(mut b) = bridge_with(None) else {
            return;
        };
        b.pool = Some(Arc::new(EvalPool::new("view", 1, 0).expect("pool")));
        let (tx, woken) = std::sync::mpsc::channel();
        b.set_wake(Arc::new(move || {
            let _ = tx.send(());
        }));
        b.show_rung(1, 256, &Data::Field(Arc::new(terrain(256))));
        // no frame asks: the wake alone says that a result is there
        let limit = std::time::Duration::from_secs(30);
        while b.status().light_maps != LightMapState::Ready {
            woken.recv_timeout(limit).expect("a wake");
            b.pump();
        }
    }

    /// Loses the device of `b`: bytes sent and jobs started after it, over some frames in which
    /// new pictures come.
    fn work_after_a_loss(b: &mut RenderBridge) -> (u64, usize) {
        b.set_lost(Arc::new(|| Some("the device is gone".into())));
        let sent = b.upload_stats().sent_bytes();
        let view = ViewOptions {
            mode: DisplayMode::HeightRamp,
            ..b.view
        };
        let request = FrameRequest {
            size: SIZE,
            camera: CameraState::isometric(Bounds::default_world(), 1.6),
            globe: None,
            view,
            interacting: false,
        };
        let mut app = AppState::default();
        let mut jobs = 0;
        for _ in 0..5 {
            b.update(&mut app, &view);
            jobs += b.jobs;
            b.pump();
            jobs += b.jobs;
            assert!(b.render(&request).is_none(), "no image of a dead device");
        }
        let s = b.status();
        assert!(!s.busy(), "{s:?}");
        assert_eq!(s.error.as_deref(), Some("the device is gone"));
        assert_eq!((s.texture_bytes, s.pages_total), (0, 0), "{s:?}");
        assert!(b.scene_bounds().is_none());
        (b.upload_stats().sent_bytes() - sent, jobs)
    }

    #[test]
    fn gpu_the_view_stops_on_a_dead_device() {
        // at rest
        let Some(mut b) = bridge_with(Some(small_caps())) else {
            return;
        };
        let _ = shown(&mut b, terrain(256));
        assert_eq!(work_after_a_loss(&mut b), (0, 0));
        // while pages wait for their upload
        let Some(mut b) = bridge_with(None) else {
            return;
        };
        b.show_rung(1, 2048, &Data::Field(Arc::new(terrain(2048))));
        b.pump();
        assert!(!b.uploads.is_empty());
        assert_eq!(work_after_a_loss(&mut b), (0, 0));
        // during a fill
        let Some((mut b, full)) = partly_filled(1) else {
            return;
        };
        let region = full.region;
        b.feed_tiles(tiles_of(&full, 2).split_off(1), |_| region);
        assert_eq!(work_after_a_loss(&mut b), (0, 0));
    }

    #[test]
    fn gpu_a_lower_rung_arriving_after_the_tiles_does_not_stop_the_fill() {
        // The 256 rung of generation 2 is taken late, after the tiles of its 512 rung started:
        // the fill must go on (it supersedes the lower rung) and reach every tile.
        let Some(mut b) = bridge_with(Some(small_caps())) else {
            return;
        };
        let _ = shown(&mut b, terrain(128));
        let full = terrain(512);
        let region = full.region;
        let mut tiles = tiles_of(&full, 2).into_iter();
        b.feed_tiles(vec![tiles.next().unwrap()], |_| region);
        b.show_rung(2, 256, &Data::Field(Arc::new(terrain(256))));
        settle(&mut b);
        for t in tiles {
            b.feed_tiles(vec![t], |_| region);
            settle(&mut b);
        }
        let s = b.status();
        assert_eq!((s.tiles_done, s.tiles_total), (4, 4), "{s:?}");
        b.show_rung(2, 512, &Data::Field(Arc::new(full)));
        settle(&mut b);
        let s = b.status();
        assert_eq!(s.res, Some(512));
        assert!(!s.busy(), "{s:?}");
        assert_eq!(s.pages_resident, s.pages_total);
    }

    #[test]
    fn gpu_light_maps_of_the_seed_terrain_are_not_kept_for_the_filled_rung() {
        // While a tiled rung fills, the user moves the sun: a light job starts on the terrain
        // on screen (the seed). The assembled rung is prepared before that slower job ends; its
        // result must not stand as the light maps of the new terrain.
        let Some(mut b) = bridge_with(Some(small_caps())) else {
            return;
        };
        // a seed terrain unlike the rung (mirrored), so its shadows differ
        let seed = terrain(256);
        let r = seed.region;
        let seed = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            seed.get(r.w - 1 - x, r.h - 1 - y, 0).unwrap_or(0.0)
        });
        let _ = shown(&mut b, seed);
        let full = terrain(512);
        let region = full.region;
        for t in tiles_of(&full, 2) {
            b.feed_tiles(vec![t], |_| region);
            settle(&mut b);
        }
        let mut v = b.view;
        v.sun_azimuth_deg = 100.0;
        v.sun_elevation_deg = 12.0;
        b.set_view(&v);
        b.want_light(); // the job runs (inline here) and its result waits in the channel
        b.show_rung(2, 512, &Data::Field(Arc::new(full.clone())));
        // the pool finishes the prepare first: deliver in that order
        let light = b.rx.try_recv().expect("light result");
        let prepared = b.rx.try_recv().expect("prepared result");
        assert!(matches!(light, Done::Light { .. }) && matches!(prepared, Done::Prepared { .. }));
        b.tx.send(prepared).unwrap();
        b.tx.send(light).unwrap();
        settle(&mut b);
        // the image equals that of a bridge that showed the rung directly with this sun
        let cam = CameraState::isometric(b.scene_bounds().expect("bounds"), 1.6);
        let got = shot(&mut b, cam, v);
        let Some(mut fresh) = bridge_with(Some(small_caps())) else {
            return;
        };
        fresh.set_view(&v);
        let _ = shown(&mut fresh, full);
        let want = shot(&mut fresh, cam, v);
        let d = mean_diff(&got, &want);
        assert!(
            d < 0.05,
            "light maps of the seed terrain kept (mean diff {d})"
        );
    }

    /// What one edit costs: every step of the preview up to `cap`, height and colour.
    struct EditCost {
        height_bytes: u64,
        color_bytes: u64,
        writes: u64,
        /// Bytes of the page textures of the last step.
        page_bytes: u64,
        /// Frames that sent pages.
        frames: usize,
        /// The slowest frame and all frames, milliseconds.
        slowest_ms: f64,
        all_ms: f64,
    }

    impl EditCost {
        fn mb(&self) -> f64 {
            (self.height_bytes + self.color_bytes) as f64 / 1e6
        }
    }

    fn edit_cost(b: &mut RenderBridge, cap: u32) -> EditCost {
        // light maps are not counted here
        let mut view = b.view;
        (view.ao, view.shadows) = (false, false);
        b.set_view(&view);
        let before = b.upload_stats();
        let (mut frames, mut slowest_ms, mut all_ms) = (0, 0.0f64, 0.0);
        let steps = std::iter::successors(Some(256), |r| (r * 2 <= cap).then_some(r * 2));
        for (i, res) in steps.enumerate() {
            let height = terrain(res);
            let color = Field::with_channels(FieldKind::Color, height.region, 4);
            b.set_drape(Some(&Data::Field(Arc::new(color))));
            b.show_rung(i as u64 + 1, res, &Data::Field(Arc::new(height)));
            loop {
                // a pump in its parts: without a pool the jobs run in it, and only the uploads
                // are timed
                let sent = b.upload_stats().writes;
                while let Ok(d) = b.rx.try_recv() {
                    b.apply_done(d);
                }
                let start = std::time::Instant::now();
                b.upload_some();
                let ms = start.elapsed().as_secs_f64() * 1e3;
                if b.upload_stats().writes > sent {
                    frames += 1;
                    slowest_ms = slowest_ms.max(ms);
                    all_ms += ms;
                }
                if b.uploads.is_empty() {
                    b.want_colors();
                }
                if b.jobs == 0 && b.uploads.is_empty() && b.color_uploads.is_empty() {
                    break;
                }
            }
            assert_eq!(
                b.status().color_res,
                Some(res),
                "the colour is on the terrain"
            );
        }
        let after = b.upload_stats();
        let layout = *b
            .renderer
            .as_ref()
            .and_then(|r| r.layout())
            .expect("layout");
        let texels = u64::from(layout.texels()).pow(2) * u64::from(layout.page_count());
        EditCost {
            height_bytes: after.height_bytes - before.height_bytes,
            color_bytes: after.color_bytes - before.color_bytes,
            writes: after.writes - before.writes,
            page_bytes: texels * 8,
            frames,
            slowest_ms,
            all_ms,
        }
    }

    #[test]
    fn gpu_uploads_of_an_edit_are_counted() {
        let page = |px: u64| (px + 4) * (px + 4) * 4;
        let to_512 = page(256) + 2 * page(512);
        for (cap, bytes) in [(512, to_512), (1024, to_512 + 6 * page(512))] {
            let Some(mut b) = bridge_with(Some(Caps::hardware())) else {
                return;
            };
            let cost = edit_cost(&mut b, cap);
            assert_eq!(cost.height_bytes, bytes, "{cap}");
            assert_eq!(cost.color_bytes, bytes, "{cap}");
            // the textures of the steps before are gone
            let live = b.upload_stats().live_bytes;
            let small = 1 << 20; // the page table and other small textures
            assert!(live >= cost.page_bytes && live < cost.page_bytes + small);
            assert_eq!(b.status().texture_bytes, live);
            assert_eq!(b.status().sent_bytes, b.upload_stats().sent_bytes());
        }
    }

    /// The table of the plan for 1.1.7. Needs about 2 GB; run alone, with `--ignored --nocapture`.
    #[test]
    #[ignore = "a measurement"]
    fn gpu_measure_the_uploads_of_an_edit() {
        for cap in [512, 1024, 2048, 4096] {
            let Some(mut b) = bridge_with(Some(Caps::hardware())) else {
                return;
            };
            let cost = edit_cost(&mut b, cap);
            println!(
                "{cap}: {:.1} MB in {} writes and {} frames; upload calls {:.1} ms, slowest \
                 frame {:.1} ms",
                cost.mb(),
                cost.writes,
                cost.frames,
                cost.all_ms,
                cost.slowest_ms
            );
        }
    }

    #[test]
    fn gpu_large_pages_upload_over_several_frames() {
        // UI-thread work per frame stays bounded: pages arrive cut (from the job) and at most
        // UPLOAD_TEXELS_PER_FRAME texels go up per frame after the first page.
        let Some(mut b) = bridge_with(Some(Caps::software(None))) else {
            return;
        };
        b.show_rung(1, 2048, &Data::Field(Arc::new(terrain(2048))));
        let page = 516usize * 516;
        let mut steps = Vec::new();
        let mut last = 0;
        for _ in 0..1000 {
            let more = b.pump();
            let n = b.status().pages_resident as usize;
            if n != last {
                steps.push(n - last);
                last = n;
            }
            if !more {
                break;
            }
        }
        let s = b.status();
        assert_eq!(s.pages_resident, s.pages_total, "{s:?}");
        assert!(steps.len() > 1, "all pages in one frame: {steps:?}");
        for n in &steps {
            assert!(
                *n == 1 || n * page <= UPLOAD_TEXELS_PER_FRAME,
                "{n} pages of {page} texels in one frame: {steps:?}"
            );
        }
        assert!(b.uploads.is_empty() && b.error.is_none());
        // colour pages (Height ramp) arrive the same way, coarsest level first
        let mut v = b.view;
        v.mode = DisplayMode::HeightRamp;
        b.set_view(&v);
        let mut frames = 0;
        for _ in 0..1000 {
            let queued = b.color_uploads.len();
            // what is left waits coarsest level first
            let levels: Vec<u32> = b.color_uploads.iter().map(|p| p.0.level).collect();
            assert!(levels.windows(2).all(|w| w[0] >= w[1]), "{levels:?}");
            let more = b.pump();
            if queued > 0 {
                frames += 1;
                let sent = queued - b.color_uploads.len();
                assert!(
                    sent == 1 || sent * page <= UPLOAD_TEXELS_PER_FRAME,
                    "{sent}"
                );
            }
            if !more {
                break;
            }
        }
        assert!(frames >= 1, "colour pages in one frame");
        assert!(b.color_uploads.is_empty() && b.error.is_none());
        assert_eq!(b.colors, Some(ColorSource::HeightRamp));
    }

    fn golden_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden/viewport")
    }

    /// Compare with the golden `name` (lavapipe): at most 1% of the pixels may differ by more
    /// than 12 in a channel. `TERRANE_BLESS=1` writes the goldens.
    fn check_golden(name: &str, size: [u32; 2], px: &[u8]) -> Result<(), String> {
        let path = golden_dir().join(format!("{name}.png"));
        if std::env::var_os("TERRANE_BLESS").is_some() {
            std::fs::create_dir_all(golden_dir()).map_err(|e| e.to_string())?;
            image::save_buffer(&path, px, size[0], size[1], image::ColorType::Rgba8)
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        let g = image::open(&path)
            .map_err(|e| format!("{}: {e} (TERRANE_BLESS=1 writes it)", path.display()))?
            .to_rgba8();
        if g.dimensions() != (size[0], size[1]) {
            return Err(format!("{name}: golden size differs"));
        }
        let bad = g
            .as_raw()
            .chunks(4)
            .zip(px.chunks(4))
            .filter(|(a, b)| {
                a.iter()
                    .zip(b.iter())
                    .take(3)
                    .any(|(x, y)| x.abs_diff(*y) > 12)
            })
            .count();
        let n = (size[0] * size[1]) as usize;
        if bad * 100 > n {
            let out = std::env::temp_dir().join(format!("terrane-golden-{name}.png"));
            let _ = image::save_buffer(&out, px, size[0], size[1], image::ColorType::Rgba8);
            return Err(format!(
                "{name}: {bad} of {n} pixels differ (got {})",
                out.display()
            ));
        }
        Ok(())
    }

    #[test]
    fn gpu_camera_presets_and_a_free_angle_match_the_goldens() {
        let Some(mut b) = bridge_with(None) else {
            return;
        };
        let bounds = shown(&mut b, terrain(256));
        let aspect = f64::from(SIZE[0]) / f64::from(SIZE[1]);
        let mut errors = Vec::new();
        let mut names = Vec::new();
        for proj in [CamProjection::Orthographic, CamProjection::Perspective] {
            let mut cams: Vec<(String, CameraState)> = Preset::ALL
                .iter()
                .map(|p| {
                    let mut c = p.camera(bounds, aspect, 45.0);
                    c.set_projection(proj);
                    (p.label().to_lowercase().replace(' ', "_"), c)
                })
                .collect();
            let mut free = CameraState::isometric(bounds, aspect);
            free.set_projection(proj);
            free.set_angles(200.0, 55.0);
            free.frame(bounds, aspect);
            cams.push(("free_200_55".into(), free));
            for (name, c) in cams {
                let n = format!("{}_{name}", proj.label().to_lowercase());
                let (size, px) = shot_sized(&mut b, c, ViewOptions::default());
                if let Err(e) = check_golden(&n, size, &px) {
                    errors.push(e);
                }
                names.push(n);
            }
        }
        assert_eq!(names.len(), 22);
        if std::env::var_os("TERRANE_BLESS").is_some() {
            let m = serde_json::json!({
                "adapter": b.status().adapter,
                "size": b.status().render_size,
                "terrain": "render_bridge::tests::terrain(256)",
                "tolerance": "at most 1% of the pixels differ by more than 12 in a channel",
                "images": names,
            });
            let text = serde_json::to_string_pretty(&m).unwrap_or_default();
            std::fs::write(golden_dir().join("manifest.json"), text).unwrap();
        }
        assert!(errors.is_empty(), "{errors:#?}");
    }
}
