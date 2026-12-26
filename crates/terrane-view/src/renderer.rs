//! `ViewRenderer`: the wgpu viewport renderer (plan 2.7). No egui.
//!
//! Owner: V1. V2 adds water, points, overlays, lines, display modes, the mesh proxy and the
//! reference image on top of this core.
//!
//! The renderer draws into a colour texture the caller owns (normally an [`OffscreenTarget`]
//! that egui shows as an image; the same path works in a window, under Xvfb and in the kittest
//! host) with its own depth buffer: first the sky (full-screen triangle, 64 x 32 sky table), then
//! the terrain (CDLOD, see [`crate::cdlod`]; pages, see [`crate::pages`]).
//!
//! **One portable path, no optional wgpu features.** [`device_descriptor`] requests no feature
//! and the default limits. Heights are `R32Float` array layers read with `textureLoad` and a
//! bilinear interpolation in the shader; colour pages are `Rgba8UnormSrgb` array layers; light
//! maps are `R8Unorm`; the sky table is `Rgba32Float` read with `textureLoad`.
//!
//! **Software mode** ([`Caps`]): chosen on a `Cpu` adapter or with `TERRANE_SOFTWARE=1`:
//! viewport textures capped at 4096 (finer page levels are not kept), render scale 0.5, no MSAA,
//! baked light maps only, repaint on change, 30 fps cap, and a triangle budget derived from the
//! frame-time measurement of A0 ([`Caps::software_budget`]; 150k until a measurement exists).
//!
//! Threads: every method runs on the thread that owns the device (the UI thread). Uploads are
//! plain copies; CPU work that grows with the terrain (building [`TerrainLevels`], light maps,
//! [`SkyLighting`]) is done by the caller in jobs and handed over.

use bytemuck::{Pod, Zeroable};
use glam::{DVec2, DVec3};
use terrane_core::field::Field;
use terrane_core::region::Region;
use thiserror::Error;

use crate::camera::{Aabb, Camera, Projection, ViewParams};
use crate::cdlod::{self, LodParams, MeshDomain, NODE_TRIANGLES, Quadtree};
use crate::globe::{GlobeCamera, GlobeMap, GlobeSettings, PoleRows};
use crate::lighting::{GROUND_ALBEDO, LIGHT_MAP_CAP, LightMap, SkyLighting};
use crate::pages::{
    DEFAULT_PAGE_PX, GUTTER, MAX_LEVELS, NodeRanges, PageError, PageId, TerrainLayout,
    TerrainLevels,
};
use terrane_light::sky::{SKY_AZ, SKY_EL};

use crate::lines::LineVertex;
use crate::mesh_proxy::MeshProxy;
use crate::modes::{DisplayMode, DisplaySettings, FeaturePasses, FlatView, PipelineEnv};
use crate::overlay::{MASK_CAP, MaskImage};
use crate::points::{PointLayer, PreparedPoints};
use crate::reference::ReferenceImage;
use crate::water::{WATER_CAP, WaterInput, WaterMap};

/// Triangle budget on hardware adapters (plan 2.7).
pub const HARDWARE_TRIANGLE_BUDGET: u64 = 600_000;
/// Starting software triangle budget until A0's measurement is known (plan 2.7).
pub const SOFTWARE_START_BUDGET: u64 = 150_000;
/// Triangles of A0's software frame-time measurement scene (800 x 500).
pub const SOFTWARE_MEASURE_TRIANGLES: u64 = 150_000;
/// Frame time the software viewport may use of the 30 fps frame (ms); the rest is the UI.
pub const SOFTWARE_VIEWPORT_MS: f64 = 20.0;
/// Software budget bounds.
pub const SOFTWARE_BUDGET_RANGE: (u64, u64) = (40_000, 600_000);
/// Viewport texture cap in software mode (plan 2.7).
pub const SOFTWARE_TEXTURE_CAP: u32 = 4096;
/// Viewport texture cap on hardware.
pub const HARDWARE_TEXTURE_CAP: u32 = 16384;
/// Format of the depth buffer.
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// The environment variable that forces software mode.
pub const SOFTWARE_ENV: &str = "TERRANE_SOFTWARE";

/// Errors of the renderer.
#[derive(Debug, Error)]
pub enum ViewError {
    #[error(transparent)]
    Page(#[from] PageError),
    #[error("no terrain layout set")]
    NoLayout,
    #[error("the device cannot hold the terrain pages: {0}")]
    Limits(String),
    #[error("readback: {0}")]
    Readback(String),
}

/// What the renderer may use on this adapter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caps {
    /// Software mode (Cpu adapter or `TERRANE_SOFTWARE=1`).
    pub software: bool,
    /// Largest terrain level kept on the GPU (pixels per side).
    pub max_texture_px: u32,
    /// Render size / view size.
    pub render_scale: f32,
    /// MSAA sample count (1 = off).
    pub msaa: u32,
    /// Most triangles per frame.
    pub triangle_budget: u64,
    /// Page size in texels (without gutters).
    pub page_px: u32,
    /// Frame-rate cap of the viewport, if any.
    pub fps_cap: Option<u32>,
    /// Repaint only when something changed.
    pub repaint_on_change: bool,
    /// Light maps only (no real-time shadow or occlusion in the shader).
    pub baked_light_only: bool,
}

impl Caps {
    /// Hardware mode.
    pub fn hardware() -> Caps {
        Caps {
            software: false,
            max_texture_px: HARDWARE_TEXTURE_CAP,
            render_scale: 1.0,
            msaa: 4,
            triangle_budget: HARDWARE_TRIANGLE_BUDGET,
            page_px: DEFAULT_PAGE_PX,
            fps_cap: None,
            repaint_on_change: false,
            baked_light_only: true,
        }
    }

    /// Software mode with the triangle budget from A0's frame-time measurement (`None`: the
    /// starting value 150k).
    pub fn software(measured_ms_150k: Option<f64>) -> Caps {
        Caps {
            software: true,
            max_texture_px: SOFTWARE_TEXTURE_CAP,
            render_scale: 0.5,
            msaa: 1,
            triangle_budget: Caps::software_budget(measured_ms_150k),
            page_px: DEFAULT_PAGE_PX,
            fps_cap: Some(30),
            repaint_on_change: true,
            baked_light_only: true,
        }
    }

    /// The software triangle budget from the measured frame time (ms) of A0's 150k-triangle scene
    /// at 800 x 500: the triangles that fit in [`SOFTWARE_VIEWPORT_MS`], within
    /// [`SOFTWARE_BUDGET_RANGE`]. Without a usable measurement: [`SOFTWARE_START_BUDGET`].
    pub fn software_budget(measured_ms_150k: Option<f64>) -> u64 {
        match measured_ms_150k {
            Some(ms) if ms.is_finite() && ms > 0.0 => {
                let b = SOFTWARE_MEASURE_TRIANGLES as f64 * SOFTWARE_VIEWPORT_MS / ms;
                (b as u64).clamp(SOFTWARE_BUDGET_RANGE.0, SOFTWARE_BUDGET_RANGE.1)
            }
            _ => SOFTWARE_START_BUDGET,
        }
    }

    /// The mode for an adapter type and the value of `TERRANE_SOFTWARE` (`1`, `true`, `yes` or
    /// `on` force software mode).
    pub fn choose(
        device_type: wgpu::DeviceType,
        software_env: Option<&str>,
        measured_ms_150k: Option<f64>,
    ) -> Caps {
        let forced = matches!(
            software_env
                .map(|s| s.trim().to_ascii_lowercase())
                .as_deref(),
            Some("1" | "true" | "yes" | "on")
        );
        if forced || device_type == wgpu::DeviceType::Cpu {
            Caps::software(measured_ms_150k)
        } else {
            Caps::hardware()
        }
    }

    /// The mode for an adapter (reads `TERRANE_SOFTWARE`).
    pub fn for_adapter(info: &wgpu::AdapterInfo, measured_ms_150k: Option<f64>) -> Caps {
        let env = std::env::var(SOFTWARE_ENV).ok();
        Caps::choose(info.device_type, env.as_deref(), measured_ms_150k)
    }

    /// The render size for a view of `size` pixels (render scale applied, at least 1 x 1).
    pub fn render_size(&self, size: [u32; 2]) -> [u32; 2] {
        let s = self.render_scale.clamp(0.05, 4.0);
        [
            ((size[0] as f32 * s).round() as u32).max(1),
            ((size[1] as f32 * s).round() as u32).max(1),
        ]
    }

    /// Same caps with another page size (tests use small pages).
    pub fn with_page_px(mut self, page_px: u32) -> Caps {
        self.page_px = page_px;
        self
    }
}

/// The device the viewport needs: no optional feature, the default limits (plan 2.7). Hosts
/// create the window's device with this.
pub fn device_descriptor() -> wgpu::DeviceDescriptor<'static> {
    wgpu::DeviceDescriptor {
        label: Some("terrane-viewport"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::default(),
        trace: wgpu::Trace::Off,
    }
}

/// Albedo of terrain that has no colour (linear RGB): no colour Output paired with the height,
/// or the Color layer off. A neutral grey (R = G = B), so the base mesh shows the shape and the
/// light without a tint. It is the value the CPU renders use when no colour is wired (the Light
/// Bake and Camera View default, [`terrane_light::bake::DEFAULT_ALBEDO`], 0.3: dry soil or
/// rock), so the viewport and a render agree. Its luminance is close to that of the brown-tan
/// it replaced ([0.30, 0.27, 0.22], Rec. 709 luminance 0.273; 0.3 is about 10 % brighter), so
/// the lit terrain keeps its brightness. The GLB and USD exporters write their own, lighter greys (0.6 and 0.5): a file
/// opened in another program is lit by that program's lights, not by Terrane's sky.
pub const NEUTRAL_BASE_ALBEDO: [f32; 3] = [terrane_light::bake::DEFAULT_ALBEDO; 3];

/// Settings of one render.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewSettings {
    /// Exposure of the tone curve `1 - exp(-c * exposure)`.
    pub exposure: f32,
    /// Strength of the closed-form aerial perspective (0 off, 1 physical; the default 0.4 keeps
    /// distant terrain readable in a design view).
    pub aerial: f32,
    /// Height fog density at `fog_base` (1/m; 0 off).
    pub fog_density: f32,
    /// Height fog falloff (1/m).
    pub fog_falloff: f32,
    /// Height of the fog base (m).
    pub fog_base: f32,
    /// Albedo where no colour page is loaded (linear RGB; default [`NEUTRAL_BASE_ALBEDO`]).
    pub albedo: [f32; 3],
    /// Scale of the sky irradiance in the ambient term.
    pub sky_scale: f32,
    /// Projected cell size target of CDLOD (pixels).
    pub lod_target_px: f32,
    /// Extra LOD bias (positive is coarser).
    pub lod_bias: f32,
    /// Draw the sky (else clear to `clear`).
    pub sky: bool,
    /// Clear colour when the sky is off (linear RGBA).
    pub clear: [f32; 4],
    /// Tint nodes by CDLOD level (debugging).
    pub lod_tint: bool,
    /// Display mode, overlays, water look and tiling preview (V2, [`crate::modes`]).
    pub display: DisplaySettings,
    /// The Globe view's settings, read by [`ViewRenderer::render_globe`] (`None`: the flat
    /// view; [`ViewRenderer::render`] always draws the flat view).
    pub globe: Option<GlobeSettings>,
}

impl Default for ViewSettings {
    fn default() -> Self {
        ViewSettings {
            exposure: 3.0,
            aerial: 0.4,
            fog_density: 0.0,
            fog_falloff: 0.002,
            fog_base: 0.0,
            albedo: NEUTRAL_BASE_ALBEDO,
            sky_scale: 1.0,
            lod_target_px: cdlod::DEFAULT_TARGET_PX as f32,
            lod_bias: 0.0,
            sky: true,
            clear: [0.07, 0.075, 0.086, 1.0],
            lod_tint: false,
            display: DisplaySettings::default(),
            globe: None,
        }
    }
}

/// Numbers of the last render.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RenderStats {
    pub nodes: u32,
    pub triangles: u64,
    /// LOD bias used after the budget loop.
    pub bias: f64,
    /// Finest and coarsest node level drawn.
    pub levels: Option<(u32, u32)>,
}

/// Numbers of the V2 passes of the last render.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FeatureStats {
    /// Point discs drawn (after decimation).
    pub points: u32,
    /// CDLOD nodes of the water pass.
    pub water_nodes: u32,
    /// Line segments drawn (the caller's and a mesh proxy's box).
    pub line_segments: u32,
    /// The mesh proxy has more triangles than the budget and is drawn as its box.
    pub mesh_as_box: bool,
}

/// Numbers of the last Globe view render.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlobeStats {
    /// Sphere radius (m).
    pub radius_m: f64,
    /// Relief factor used.
    pub relief: f64,
    /// The terrain is a 2:1 planet map.
    pub planet_map: bool,
    /// CDLOD nodes drawn.
    pub nodes: u32,
    /// CDLOD nodes of the sea shell.
    pub sea_nodes: u32,
}

/// A colour texture to render into and show (egui image) or read back.
#[derive(Debug)]
pub struct OffscreenTarget {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub size: [u32; 2],
    pub format: wgpu::TextureFormat,
}

impl OffscreenTarget {
    /// A target of `size` pixels (each at least 1) usable as attachment, texture and copy
    /// source.
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, size: [u32; 2]) -> Self {
        let size = [size[0].max(1), size[1].max(1)];
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("terrane-view-target"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        OffscreenTarget {
            texture,
            view,
            size,
            format,
        }
    }

    /// Reads the target back as RGBA8 rows, top row first (see [`read_rgba8`]).
    pub fn read_rgba8(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<Vec<u8>, ViewError> {
        read_rgba8(device, queue, &self.texture)
    }
}

/// Reads a 4-byte-per-texel colour texture (RGBA8 or BGRA8, sRGB or not) back as RGBA8 rows,
/// top row first. Blocks until the GPU is done (tests, screenshots).
pub fn read_rgba8(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
) -> Result<Vec<u8>, ViewError> {
    let order = ChannelOrder::of(texture.format())?;
    let (w, h) = (texture.width(), texture.height());
    let row = w * 4;
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buf = copy_to_staging(device, queue, texture, padded);
    let slice = buf.slice(..);
    map_blocking(device, &slice)?;
    let data = slice.get_mapped_range().map_err(readback_err)?;
    let out = unpad_rows(&data, row, padded, h, order);
    drop(data);
    buf.unmap();
    Ok(out)
}

/// The channel order of a readable colour texture.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChannelOrder {
    Rgba,
    Bgra,
}

impl ChannelOrder {
    fn of(format: wgpu::TextureFormat) -> Result<Self, ViewError> {
        use wgpu::TextureFormat as F;
        match format {
            F::Rgba8Unorm | F::Rgba8UnormSrgb => Ok(ChannelOrder::Rgba),
            F::Bgra8Unorm | F::Bgra8UnormSrgb => Ok(ChannelOrder::Bgra),
            f => Err(ViewError::Readback(format!(
                "format {f:?} is not RGBA8/BGRA8"
            ))),
        }
    }
}

fn readback_err(e: impl std::fmt::Display) -> ViewError {
    ViewError::Readback(e.to_string())
}

/// Copies `texture` into a new mappable buffer with rows of `padded` bytes and submits the copy.
fn copy_to_staging(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    padded: u32,
) -> wgpu::Buffer {
    let (w, h) = (texture.width(), texture.height());
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("terrane-view-readback"),
        size: u64::from(padded) * u64::from(h),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([enc.finish()]);
    buf
}

/// Maps `slice` for reading and waits until the device is done.
fn map_blocking(device: &wgpu::Device, slice: &wgpu::BufferSlice<'_>) -> Result<(), ViewError> {
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(readback_err)?;
    rx.recv().map_err(readback_err)?.map_err(readback_err)
}

/// The `h` rows of `row` bytes from `data` (rows of `padded` bytes), as RGBA.
fn unpad_rows(data: &[u8], row: u32, padded: u32, h: u32, order: ChannelOrder) -> Vec<u8> {
    let mut out = Vec::with_capacity((row * h) as usize);
    for y in 0..h as usize {
        let r = &data[y * padded as usize..y * padded as usize + row as usize];
        match order {
            ChannelOrder::Bgra => {
                for p in r.chunks_exact(4) {
                    out.extend_from_slice(&[p[2], p[1], p[0], p[3]]);
                }
            }
            ChannelOrder::Rgba => out.extend_from_slice(r),
        }
    }
    out
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    forward: [f32; 4],
    lod: [f32; 4],
    terrain: [f32; 4],
    levels: [f32; 4],
    level_rows: [[u32; 4]; 4],
    sun_dir: [f32; 4],
    sun_irr: [f32; 4],
    sky_irr: [f32; 4],
    ground_irr: [f32; 4],
    albedo: [f32; 4],
    atmo_r: [f32; 4],
    atmo_m: [f32; 4],
    fog: [f32; 4],
    output: [f32; 4],
    ao_rect: [f32; 4],
    lit_rect: [f32; 4],
    flags: [u32; 4],
    screen: [f32; 4],
    globe: [f32; 4],
    globe_map: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SkyUniform {
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
    proj: [f32; 4],
    sun_dir: [f32; 4],
    sun_disc: [f32; 4],
    ground: [f32; 4],
}

/// The terrain shader composed with V2's shaders (one module, see [`crate::modes`]).
const TERRAIN_WGSL: &str = crate::modes::SCENE_WGSL;
const SKY_WGSL: &str = include_str!("../shaders/sky.wgsl");

/// Light map on the GPU.
struct GpuLightMap {
    view: wgpu::TextureView,
    rect: terrane_core::region::DRect,
    present: bool,
}

/// Size-dependent attachments.
struct Attachments {
    size: [u32; 2],
    depth: wgpu::TextureView,
    msaa: Option<wgpu::TextureView>,
}

/// The viewport renderer.
pub struct ViewRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    caps: Caps,
    terrain_pipeline: wgpu::RenderPipeline,
    /// The terrain pass of the Globe view: as `terrain_pipeline`, with the outline blended.
    terrain_globe_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    terrain_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    grid_vb: wgpu::Buffer,
    grid_ib: wgpu::Buffer,
    grid_index_count: u32,
    instance_vb: wgpu::Buffer,
    instance_cap: u64,
    globals_ub: wgpu::Buffer,
    sky_ub: wgpu::Buffer,
    heights: wgpu::Texture,
    colors: Option<wgpu::Texture>,
    colors_placeholder: wgpu::Texture,
    page_table: wgpu::Texture,
    sky_table: wgpu::Texture,
    ao: GpuLightMap,
    lit: GpuLightMap,
    terrain_bg: Option<wgpu::BindGroup>,
    sky_bg: wgpu::BindGroup,
    layout: Option<TerrainLayout>,
    ranges: Option<NodeRanges>,
    table: Vec<[i32; 2]>,
    table_dirty: bool,
    lighting: SkyLighting,
    attachments: Option<Attachments>,
    stats: RenderStats,
    generation: u64,
    /// Water, points, overlays, lines, mesh proxy, reference image, Flat 2D (bind group 1).
    features: FeaturePasses,
    /// The pole heights of the Globe view.
    poles: PoleRows,
    /// The sea shell of the Globe view.
    globe_sea: crate::globe_sea::GlobeSeaPass,
    /// Numbers of the last render if it was a Globe view.
    globe_stats: Option<GlobeStats>,
}

/// A sampled texture of the scene's bind groups, seen by both stages; `sample` overrides the
/// float sample type.
pub(crate) fn tex_entry(
    binding: u32,
    filterable: bool,
    dim: wgpu::TextureViewDimension,
    sample: Option<wgpu::TextureSampleType>,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: sample.unwrap_or(wgpu::TextureSampleType::Float { filterable }),
            view_dimension: dim,
            multisampled: false,
        },
        count: None,
    }
}

/// A uniform buffer of the scene's bind groups, seen by both stages.
pub(crate) fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    format: wgpu::TextureFormat,
    size: [u32; 3],
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: size[2].max(1),
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn write_layer(
    queue: &wgpu::Queue,
    t: &wgpu::Texture,
    layer: u32,
    size: [u32; 2],
    bpp: u32,
    data: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: t,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * bpp),
            rows_per_image: Some(size[1]),
        },
        wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
    );
}

fn array_view(t: &wgpu::Texture) -> wgpu::TextureView {
    t.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    })
}

fn white_map(device: &wgpu::Device, queue: &wgpu::Queue) -> GpuLightMap {
    let t = texture(
        device,
        "terrane-light-map",
        wgpu::TextureFormat::R8Unorm,
        [1, 1, 1],
    );
    write_layer(queue, &t, 0, [1, 1], 1, &[255]);
    GpuLightMap {
        view: t.create_view(&wgpu::TextureViewDescriptor::default()),
        rect: terrane_core::region::DRect::new(DVec2::ZERO, DVec2::ONE),
        present: false,
    }
}

/// Multisample count used when the caps allow MSAA.
const MSAA_SAMPLES: u32 = 4;
/// Bytes of one grid vertex (`[u32; 4]`).
const GRID_VERTEX_BYTES: u64 = std::mem::size_of::<[u32; 4]>() as u64;
/// Bytes of one node instance (`[u32; 4]`).
const NODE_INSTANCE_BYTES: u64 = std::mem::size_of::<[u32; 4]>() as u64;
/// Node instances the instance buffer holds at first; it grows on demand.
const INITIAL_INSTANCE_CAP: u64 = 256;

/// Bind group 0 of the terrain pass: globals, heights, page table, colour pages, sampler, the
/// two light maps and the sky table.
fn terrain_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    use wgpu::TextureViewDimension as D;
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("terrane-terrain"),
        entries: &[
            uniform_entry(0),
            tex_entry(1, false, D::D2Array, None),
            tex_entry(2, false, D::D2, Some(wgpu::TextureSampleType::Sint)),
            tex_entry(3, true, D::D2Array, None),
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            tex_entry(5, true, D::D2, None),
            tex_entry(6, true, D::D2, None),
            tex_entry(7, false, D::D2, None),
        ],
    })
}

/// Bind group 0 of the sky pass: the sky uniform and the sky table.
fn sky_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("terrane-sky"),
        entries: &[
            uniform_entry(0),
            tex_entry(1, false, wgpu::TextureViewDimension::D2, None),
        ],
    })
}

fn pipeline_layout(
    device: &wgpu::Device,
    label: &str,
    bind_group_layouts: &[&wgpu::BindGroupLayout],
) -> wgpu::PipelineLayout {
    let layouts: Vec<Option<&wgpu::BindGroupLayout>> =
        bind_group_layouts.iter().map(|l| Some(*l)).collect();
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    })
}

fn shader_module(device: &wgpu::Device, label: &str, wgsl: &str) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
    })
}

/// The colour target format and the multisampling shared by the terrain and the sky pass.
struct PassTargets {
    format: wgpu::TextureFormat,
    multisample: wgpu::MultisampleState,
}

impl PassTargets {
    /// The colour target: no blending.
    fn color(&self) -> [Option<wgpu::ColorTargetState>; 1] {
        self.color_with(None)
    }

    /// The colour target with `blend`.
    fn color_with(&self, blend: Option<wgpu::BlendState>) -> [Option<wgpu::ColorTargetState>; 1] {
        [Some(wgpu::ColorTargetState {
            format: self.format,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        })]
    }
}

/// The terrain pass: the CDLOD grid (vertex buffer 0) instanced per node (buffer 1), depth
/// tested and written. `blend`: the Globe view blends its outline over the background (the
/// shader's outline coverage in the alpha); the flat and 3D views do not blend.
fn terrain_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    targets: &PassTargets,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    let attrs_v = [wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Uint32x4,
        offset: 0,
        shader_location: 0,
    }];
    let attrs_i = [wgpu::VertexAttribute {
        format: wgpu::VertexFormat::Uint32x4,
        offset: 0,
        shader_location: 1,
    }];
    let color = targets.color_with(blend);
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(if blend.is_some() {
            "terrane-terrain-globe"
        } else {
            "terrane-terrain"
        }),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: GRID_VERTEX_BYTES,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs_v,
                }),
                Some(wgpu::VertexBufferLayout {
                    array_stride: NODE_INSTANCE_BYTES,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs_i,
                }),
            ],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: targets.multisample,
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &color,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The sky pass: one full-screen triangle without vertex buffers, behind everything (depth
/// always passes and is not written).
fn sky_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    targets: &PassTargets,
) -> wgpu::RenderPipeline {
    let color = targets.color();
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("terrane-sky"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: targets.multisample,
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &color,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The clamped bilinear sampler of the colour pages and the light maps.
fn linear_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("terrane-linear"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    })
}

/// The vertex and index buffers of the CDLOD grid (`idx` are its indices).
fn grid_buffers(device: &wgpu::Device, idx: &[u32]) -> (wgpu::Buffer, wgpu::Buffer) {
    let verts = cdlod::grid_vertices();
    let vb = buffer_init(
        device,
        "terrane-grid",
        bytemuck::cast_slice(&verts),
        wgpu::BufferUsages::VERTEX,
    );
    let ib = buffer_init(
        device,
        "terrane-grid-idx",
        bytemuck::cast_slice(idx),
        wgpu::BufferUsages::INDEX,
    );
    (vb, ib)
}

/// The per-node instance buffer for `cap` nodes.
fn instance_buffer(device: &wgpu::Device, cap: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("terrane-nodes"),
        size: cap * NODE_INSTANCE_BYTES,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// A uniform buffer that holds one `T`, written each frame.
fn uniform_buffer<T>(device: &wgpu::Device, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: std::mem::size_of::<T>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// The 1 x 1 textures bound until the terrain is set: heights, colour pages and a page table
/// whose only entry means "no page".
struct Placeholders {
    heights: wgpu::Texture,
    colors: wgpu::Texture,
    page_table: wgpu::Texture,
}

impl Placeholders {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let heights = texture(
            device,
            "terrane-heights",
            wgpu::TextureFormat::R32Float,
            [1, 1, 1],
        );
        let colors = texture(
            device,
            "terrane-colors",
            wgpu::TextureFormat::Rgba8UnormSrgb,
            [1, 1, 1],
        );
        let page_table = texture(
            device,
            "terrane-page-table",
            wgpu::TextureFormat::Rg32Sint,
            [1, 1, 1],
        );
        write_layer(
            queue,
            &page_table,
            0,
            [1, 1],
            8,
            bytemuck::cast_slice(&[[-1i32, -1i32]]),
        );
        Placeholders {
            heights,
            colors,
            page_table,
        }
    }
}

/// The sky table texture filled from `lighting`.
fn sky_table_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    lighting: &SkyLighting,
) -> wgpu::Texture {
    let sky_table = texture(
        device,
        "terrane-sky-table",
        wgpu::TextureFormat::Rgba32Float,
        [SKY_AZ as u32, SKY_EL as u32, 1],
    );
    write_layer(
        queue,
        &sky_table,
        0,
        [SKY_AZ as u32, SKY_EL as u32],
        16,
        bytemuck::cast_slice(&lighting.sky_texels),
    );
    sky_table
}

fn sky_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sky_ub: &wgpu::Buffer,
    sky_table: &wgpu::Texture,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("terrane-sky"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: sky_ub.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(
                    &sky_table.create_view(&wgpu::TextureViewDescriptor::default()),
                ),
            },
        ],
    })
}

impl ViewRenderer {
    /// A renderer drawing into targets of `format` on `device`, with the default light (call
    /// [`ViewRenderer::set_lighting`] with a [`SkyLighting`] computed off the UI thread to change
    /// the sun).
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        caps: Caps,
    ) -> Self {
        let caps = Caps {
            msaa: if caps.msaa >= MSAA_SAMPLES {
                MSAA_SAMPLES
            } else {
                1
            },
            ..caps
        };
        let terrain_bgl = terrain_bind_group_layout(device);
        let sky_bgl = sky_bind_group_layout(device);
        let feature_bgl = crate::modes::feature_bgl(device);
        let terrain_pl = pipeline_layout(device, "terrane-terrain", &[&terrain_bgl, &feature_bgl]);
        let sky_pl = pipeline_layout(device, "terrane-sky", &[&sky_bgl]);
        let terrain_sm = shader_module(device, "terrane-terrain", TERRAIN_WGSL);
        let sky_sm = shader_module(device, "terrane-sky", SKY_WGSL);
        let targets = PassTargets {
            format,
            multisample: wgpu::MultisampleState {
                count: caps.msaa,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
        };
        let terrain_globe_pipeline = terrain_pipeline(
            device,
            &terrain_pl,
            &terrain_sm,
            &targets,
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );
        let terrain_pipeline = terrain_pipeline(device, &terrain_pl, &terrain_sm, &targets, None);
        let sky_pipeline = sky_pipeline(device, &sky_pl, &sky_sm, &targets);
        let idx = cdlod::grid_indices();
        let (grid_vb, grid_ib) = grid_buffers(device, &idx);
        let instance_cap = INITIAL_INSTANCE_CAP;
        let instance_vb = instance_buffer(device, instance_cap);
        let globals_ub = uniform_buffer::<Globals>(device, "terrane-globals");
        let sky_ub = uniform_buffer::<SkyUniform>(device, "terrane-sky");
        let placeholders = Placeholders::new(device, queue);
        let lighting = SkyLighting::default();
        let sky_table = sky_table_texture(device, queue, &lighting);
        let sky_bg = sky_bind_group(device, &sky_bgl, &sky_ub, &sky_table);
        let env = PipelineEnv {
            device,
            layout: &terrain_pl,
            module: &terrain_sm,
            format,
            msaa: caps.msaa,
        };
        let features = FeaturePasses::new(device, queue, feature_bgl, &env);
        let globe_sea = crate::globe_sea::GlobeSeaPass::new(device, &env);
        ViewRenderer {
            device: device.clone(),
            queue: queue.clone(),
            format,
            caps,
            terrain_pipeline,
            terrain_globe_pipeline,
            sky_pipeline,
            terrain_bgl,
            sampler: linear_sampler(device),
            grid_vb,
            grid_ib,
            grid_index_count: idx.len() as u32,
            instance_vb,
            instance_cap,
            globals_ub,
            sky_ub,
            heights: placeholders.heights,
            colors: None,
            colors_placeholder: placeholders.colors,
            page_table: placeholders.page_table,
            sky_table,
            ao: white_map(device, queue),
            lit: white_map(device, queue),
            terrain_bg: None,
            sky_bg,
            layout: None,
            ranges: None,
            table: Vec::new(),
            table_dirty: false,
            lighting,
            attachments: None,
            stats: RenderStats::default(),
            generation: 0,
            features,
            poles: PoleRows::default(),
            globe_sea,
            globe_stats: None,
        }
    }

    /// The caps in use.
    pub fn caps(&self) -> &Caps {
        &self.caps
    }

    /// The target format.
    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    /// The terrain layout, if set.
    pub fn layout(&self) -> Option<&TerrainLayout> {
        self.layout.as_ref()
    }

    /// Statistics of the last render.
    pub fn stats(&self) -> RenderStats {
        self.stats
    }

    /// A counter that grows with every change of content (pages, light maps, lighting); hosts
    /// in "repaint on change" mode repaint when it or the camera changed.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Sets where the terrain is (level-0 pixel grid). Allocates the page textures (all pages
    /// missing). The same layout again keeps the pages.
    pub fn set_terrain_layout(&mut self, region: Region) -> Result<TerrainLayout, ViewError> {
        let layout = TerrainLayout::new(region, self.caps.page_px, self.caps.max_texture_px)?;
        if self.layout == Some(layout) {
            return Ok(layout);
        }
        let lim = self.device.limits();
        let n = layout.page_count();
        let t = layout.texels();
        if n > lim.max_texture_array_layers || t > lim.max_texture_dimension_2d {
            return Err(ViewError::Limits(format!(
                "{n} pages of {t} texels (device: {} layers, {} texels)",
                lim.max_texture_array_layers, lim.max_texture_dimension_2d
            )));
        }
        if layout.max_level() >= MAX_LEVELS {
            return Err(ViewError::Limits("too many page levels".into()));
        }
        self.heights = texture(
            &self.device,
            "terrane-heights",
            wgpu::TextureFormat::R32Float,
            [t, t, n],
        );
        self.colors = None;
        let [tw, th] = layout.table_size();
        self.page_table = texture(
            &self.device,
            "terrane-page-table",
            wgpu::TextureFormat::Rg32Sint,
            [tw, th, 1],
        );
        self.table = vec![[-1, -1]; (tw * th) as usize];
        self.table_dirty = true;
        self.ranges = Some(NodeRanges::new(&layout));
        self.poles = PoleRows::default();
        self.layout = Some(layout);
        self.terrain_bg = None;
        self.generation += 1;
        Ok(layout)
    }

    /// Removes the terrain (nothing but the sky is drawn).
    pub fn clear_terrain(&mut self) {
        self.layout = None;
        self.ranges = None;
        self.table.clear();
        self.terrain_bg = None;
        self.generation += 1;
    }

    fn table_index(&self, layout: &TerrainLayout, id: PageId) -> usize {
        let w = layout.table_size()[0];
        ((layout.table_row(id.level) + id.y) * w + id.x) as usize
    }

    /// Uploads height page `id` from `height` (channel 0; a field on the page's level grid that
    /// should cover the page and its gutters, see [`TerrainLayout::page_region_with_gutter`];
    /// missing texels take the nearest pixel of the field). Returns `false` for a page finer than
    /// the software texture cap (ignored).
    pub fn set_terrain_page(&mut self, page: PageId, height: &Field) -> Result<bool, ViewError> {
        let layout = self.layout.ok_or(ViewError::NoLayout)?;
        if page.level < layout.min_level {
            return Ok(false);
        }
        let texels = layout.height_page(page, height)?;
        self.upload_height(&layout, page, &texels)?;
        Ok(true)
    }

    /// Uploads one height page given as its texels with gutters (`layout.texels()` squared,
    /// row-major, as [`TerrainLevels::page`] or [`TerrainLayout::extract_page`] make them), so a
    /// caller that cut the page in a job does not copy it again on the UI thread. `Ok(false)` for
    /// a page below the software cap (ignored), an error for a wrong size or an unknown page.
    pub fn set_terrain_page_texels(
        &mut self,
        page: PageId,
        texels: &[f32],
    ) -> Result<bool, ViewError> {
        let layout = self.layout.ok_or(ViewError::NoLayout)?;
        if page.level < layout.min_level {
            return Ok(false);
        }
        let t = layout.texels() as usize;
        if texels.len() != t * t {
            return Err(ViewError::Page(PageError::BadLayout(format!(
                "a height page has {} texels, expected {}",
                texels.len(),
                t * t
            ))));
        }
        self.upload_height(&layout, page, texels)?;
        Ok(true)
    }

    fn upload_height(
        &mut self,
        layout: &TerrainLayout,
        page: PageId,
        texels: &[f32],
    ) -> Result<(), ViewError> {
        let layer = layout.layer_of(page).ok_or(PageError::NoSuchPage(page))?;
        let t = layout.texels();
        write_layer(
            &self.queue,
            &self.heights,
            layer,
            [t, t],
            4,
            bytemuck::cast_slice(texels),
        );
        if let Some(r) = self.ranges.as_mut() {
            r.update(page, texels);
        }
        self.poles.update(layout, page, texels);
        let i = self.table_index(layout, page);
        if let Some(e) = self.table.get_mut(i) {
            e[0] = layer as i32;
        }
        self.table_dirty = true;
        self.generation += 1;
        Ok(())
    }

    /// Uploads every page of every GPU level (sets the layout first if it differs).
    pub fn set_terrain_levels(&mut self, levels: &TerrainLevels) -> Result<(), ViewError> {
        let layout = self.set_terrain_layout(levels.layout.region())?;
        if layout != levels.layout {
            return Err(ViewError::Page(PageError::BadLayout(
                "levels were built for another page size or texture cap".into(),
            )));
        }
        for id in layout.page_ids() {
            let texels = levels.page(id)?;
            self.upload_height(&layout, id, &texels)?;
        }
        Ok(())
    }

    /// Builds the levels of `height` on this thread and uploads them (tests and small terrains;
    /// large fields should build [`TerrainLevels`] in a job).
    pub fn set_terrain_field(&mut self, height: &Field) -> Result<TerrainLayout, ViewError> {
        let layout =
            TerrainLayout::new(height.region, self.caps.page_px, self.caps.max_texture_px)?;
        let levels = TerrainLevels::build(&layout, height)?;
        self.set_terrain_levels(&levels)?;
        Ok(layout)
    }

    /// Uploads colour page `page`: `rgba8` holds `texels x texels` sRGB RGBA8 values with the
    /// gutters, rows south to north (cut one with
    /// `layout.extract_page(page, &image_region, rgba, 4)`). Returns `false` for a page finer
    /// than the software cap (ignored).
    pub fn set_color_page(&mut self, page: PageId, rgba8: &[u8]) -> Result<bool, ViewError> {
        let layout = self.layout.ok_or(ViewError::NoLayout)?;
        if page.level < layout.min_level {
            return Ok(false);
        }
        let layer = layout.layer_of(page).ok_or(PageError::NoSuchPage(page))?;
        let t = layout.texels();
        let want = (t * t * 4) as usize;
        if rgba8.len() != want {
            return Err(PageError::ColorBytes {
                want,
                got: rgba8.len(),
            }
            .into());
        }
        if self.colors.is_none() {
            self.colors = Some(texture(
                &self.device,
                "terrane-colors",
                wgpu::TextureFormat::Rgba8UnormSrgb,
                [t, t, layout.page_count()],
            ));
            self.terrain_bg = None;
        }
        if let Some(c) = &self.colors {
            write_layer(&self.queue, c, layer, [t, t], 4, rgba8);
        }
        let i = self.table_index(&layout, page);
        if let Some(e) = self.table.get_mut(i) {
            e[1] = layer as i32;
        }
        self.table_dirty = true;
        self.generation += 1;
        Ok(true)
    }

    /// Removes the colour pages (the terrain uses the settings' albedo).
    pub fn clear_color_pages(&mut self) {
        self.colors = None;
        for e in &mut self.table {
            e[1] = -1;
        }
        self.table_dirty = true;
        self.terrain_bg = None;
        self.generation += 1;
    }

    /// Sets the light maps (values 0 ... 1; `ao` = sky visibility, `lit` = sun visibility),
    /// capped at 2K (box-filtered when larger). `None` removes a map.
    pub fn set_light_maps(&mut self, ao: Option<&Field>, lit: Option<&Field>) {
        self.ao = self.light_map(ao);
        self.lit = self.light_map(lit);
        self.terrain_bg = None;
        self.generation += 1;
    }

    fn light_map(&self, f: Option<&Field>) -> GpuLightMap {
        let cap = LIGHT_MAP_CAP.min(self.caps.max_texture_px);
        match f.and_then(|f| LightMap::from_field(f, cap)) {
            Some(m) => {
                let t = texture(
                    &self.device,
                    "terrane-light-map",
                    wgpu::TextureFormat::R8Unorm,
                    [m.w, m.h, 1],
                );
                write_layer(&self.queue, &t, 0, [m.w, m.h], 1, &m.texels);
                GpuLightMap {
                    view: t.create_view(&wgpu::TextureViewDescriptor::default()),
                    rect: m.rect,
                    present: true,
                }
            }
            None => white_map(&self.device, &self.queue),
        }
    }

    /// Sets the sun and sky (build the [`SkyLighting`] off the UI thread).
    pub fn set_lighting(&mut self, l: SkyLighting) {
        write_layer(
            &self.queue,
            &self.sky_table,
            0,
            [SKY_AZ as u32, SKY_EL as u32],
            16,
            bytemuck::cast_slice(&l.sky_texels),
        );
        self.lighting = l;
        self.generation += 1;
    }

    /// The current lighting.
    pub fn lighting(&self) -> &SkyLighting {
        &self.lighting
    }

    /// Sets the water: a depth on its ground ([`WaterInput`]; `None` removes the water). Builds
    /// the GPU surface image on this thread: for a large field build a [`WaterMap`] in a job and
    /// call [`ViewRenderer::set_water_map`].
    pub fn set_water(&mut self, water: Option<WaterInput<'_>>) {
        let cap = WATER_CAP.min(self.caps.max_texture_px);
        let min = ViewSettings::default().display.water_style.min_depth_m;
        let m = water.and_then(|w| WaterMap::new(&w, cap, min));
        self.set_water_map(m);
    }

    /// Sets a prepared water surface image (`None` removes the water).
    pub fn set_water_map(&mut self, m: Option<WaterMap>) {
        self.features.water.set(&self.device, &self.queue, m);
        self.features.invalidate();
        self.generation += 1;
    }

    /// Sets the overlay mask and its colour (linear RGB and opacity); `None` removes it. Shown in
    /// the Mask overlay mode (or with `display.mask_always`).
    pub fn set_overlay_mask(&mut self, m: Option<(&Field, [f32; 4])>) {
        let cap = MASK_CAP.min(self.caps.max_texture_px);
        let img = m.and_then(|(f, c)| MaskImage::from_field(f, c, cap));
        self.set_overlay_mask_image(img.as_ref());
    }

    /// Sets a prepared overlay mask (`None` removes it).
    pub fn set_overlay_mask_image(&mut self, m: Option<&MaskImage>) {
        self.features.mask.set(&self.device, &self.queue, m);
        self.features.invalidate();
        self.generation += 1;
    }

    /// Sets the point layers (sorted for decimation on this thread: for large sets build
    /// [`PreparedPoints`] in a job and call [`ViewRenderer::set_prepared_points`]).
    pub fn set_points(&mut self, layers: &[PointLayer]) {
        self.set_prepared_points(PreparedPoints::build(layers));
    }

    /// Sets prepared point layers.
    pub fn set_prepared_points(&mut self, p: PreparedPoints) {
        self.features.points.set(p);
        self.generation += 1;
    }

    /// The points that are drawn (indices into each layer's point set), the same for every
    /// camera.
    pub fn drawn_points(&self) -> Vec<Vec<u32>> {
        self.features
            .points
            .prepared()
            .drawn(crate::points::point_limit(&self.caps))
    }

    /// Sets the draped reference image (`None` removes it).
    pub fn set_reference(&mut self, r: Option<ReferenceImage>) {
        let cap = self
            .caps
            .max_texture_px
            .min(self.device.limits().max_texture_dimension_2d);
        self.features
            .reference
            .set(&self.device, &self.queue, r.as_ref(), cap);
        self.features.invalidate();
        self.generation += 1;
    }

    /// Sets the mesh proxy (`None` removes it).
    pub fn set_mesh_proxy(&mut self, m: Option<MeshProxy>) {
        self.features.mesh.set(m);
        self.generation += 1;
    }

    /// Sets the lines (pairs of vertices) drawn by the following renders; an empty slice clears
    /// them.
    pub fn draw_lines(&mut self, lines: &[LineVertex]) {
        self.features.lines.set(lines);
        self.generation += 1;
    }

    /// Numbers of the V2 passes of the last render.
    pub fn feature_stats(&self) -> FeatureStats {
        FeatureStats {
            points: self.features.points.count(),
            water_nodes: self.features.water.node_count(),
            line_segments: self.features.lines.segments() as u32,
            mesh_as_box: self.features.mesh.drawn_as_box(),
        }
    }

    /// The scene box: the terrain mesh with its height range (a unit box without terrain).
    pub fn scene_bounds(&self) -> Aabb {
        match (&self.layout, self.ranges.as_ref().and_then(|r| r.total())) {
            (Some(l), Some((lo, hi))) => {
                let m = l.mesh_rect();
                Aabb::new(
                    DVec3::new(m.min.x, m.min.y, f64::from(lo)),
                    DVec3::new(m.max.x, m.max.y, f64::from(hi).max(f64::from(lo) + 1.0)),
                )
            }
            (Some(l), None) => {
                let m = l.mesh_rect();
                Aabb::new(
                    DVec3::new(m.min.x, m.min.y, 0.0),
                    DVec3::new(m.max.x, m.max.y, 1.0),
                )
            }
            _ => Aabb::new(DVec3::ZERO, DVec3::ONE),
        }
    }

    /// The CDLOD selection the renderer would draw for this view (also used by tests).
    pub fn select(&self, view: &ViewParams, s: &ViewSettings) -> cdlod::Selection {
        self.select_on(view, s, MeshDomain::Flat)
    }

    /// The CDLOD selection on a mesh domain.
    pub fn select_on(
        &self,
        view: &ViewParams,
        s: &ViewSettings,
        domain: MeshDomain,
    ) -> cdlod::Selection {
        let (Some(layout), Some(ranges)) = (&self.layout, &self.ranges) else {
            return cdlod::Selection::default();
        };
        let lod = self.lod_params(s);
        Quadtree::new(layout, ranges).with_domain(domain).select(
            view,
            &lod,
            self.caps.triangle_budget,
        )
    }

    /// The lowest and the highest shown terrain height (0 ... 1 before any page).
    fn height_span(&self) -> (f64, f64) {
        self.ranges
            .as_ref()
            .and_then(|r| r.total())
            .map_or((0.0, 1.0), |(a, b)| (f64::from(a), f64::from(b)))
    }

    /// The globe of the terrain for the settings `s` (relief from `s.globe`, Auto if unset;
    /// the sea at `s.display.sea_level_m`), `None` without a terrain.
    pub fn globe_map(&self, s: &ViewSettings) -> Option<GlobeMap> {
        let layout = self.layout.as_ref()?;
        let mut map = GlobeMap::of_layout(layout, 1.0, f64::from(s.display.sea_level_m));
        let manual = s.globe.and_then(|g| g.relief);
        map.relief = crate::globe::resolve_relief(map.radius(), manual, self.height_span());
        Some(map)
    }

    /// The view of a globe camera and the globe it shows, `None` without a terrain.
    pub fn globe_view(
        &self,
        cam: &GlobeCamera,
        s: &ViewSettings,
        size: [u32; 2],
    ) -> Option<(ViewParams, GlobeMap)> {
        let map = self.globe_map(s)?;
        let r_max = map
            .radius_at(self.height_span().1)
            .max(map.sea_radius())
            .max(map.radius());
        let size = [size[0].max(1), size[1].max(1)];
        Some((cam.view_params(size, &map, r_max), map))
    }

    /// Numbers of the last render if it was a Globe view.
    pub fn globe_stats(&self) -> Option<GlobeStats> {
        self.globe_stats
    }

    fn lod_params(&self, s: &ViewSettings) -> LodParams {
        let z_ref = self
            .ranges
            .as_ref()
            .and_then(|r| r.total())
            .map_or(0.0, |(a, b)| 0.5 * (f64::from(a) + f64::from(b)));
        LodParams {
            target_px: f64::from(s.lod_target_px.max(0.25)),
            bias: f64::from(s.lod_bias),
            z_ref,
        }
    }

    fn ensure_attachments(&mut self, size: [u32; 2]) {
        if self.attachments.as_ref().is_some_and(|a| a.size == size) {
            return;
        }
        let mk = |format, samples| {
            self.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("terrane-view-attachment"),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let depth = mk(DEPTH_FORMAT, self.caps.msaa);
        let msaa = (self.caps.msaa > 1).then(|| mk(self.format, self.caps.msaa));
        self.attachments = Some(Attachments { size, depth, msaa });
    }

    fn ensure_terrain_bg(&mut self) {
        if self.terrain_bg.is_some() {
            return;
        }
        let hv = array_view(&self.heights);
        let cv = array_view(self.colors.as_ref().unwrap_or(&self.colors_placeholder));
        let tv = self
            .page_table
            .create_view(&wgpu::TextureViewDescriptor::default());
        let sv = self
            .sky_table
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.terrain_bg = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("terrane-terrain"),
            layout: &self.terrain_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.globals_ub.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&hv),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&tv),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&cv),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.ao.view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&self.lit.view),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::TextureView(&sv),
                },
            ],
        }));
    }

    /// Renders the view of `cam` into `target` (a view of a texture of this renderer's format
    /// and exactly `size` pixels).
    pub fn render(
        &mut self,
        cam: &Camera,
        s: &ViewSettings,
        target: &wgpu::TextureView,
        size: [u32; 2],
    ) {
        let size = [size[0].max(1), size[1].max(1)];
        let view = cam.view_params(size, self.scene_bounds());
        let flat =
            (s.display.mode == DisplayMode::Flat2d).then(|| FlatView::from_camera(cam, size));
        self.render_frame(&view, flat, None, s, target, size);
    }

    /// Renders the Globe view of `cam` into `target` (as [`ViewRenderer::render`]): the terrain
    /// wrapped onto a sphere (`docs/dev/globe/design.md`). Without a terrain it draws the
    /// empty flat view.
    pub fn render_globe(
        &mut self,
        cam: &GlobeCamera,
        s: &ViewSettings,
        target: &wgpu::TextureView,
        size: [u32; 2],
    ) {
        match self.globe_view(cam, s, size) {
            Some((view, map)) => {
                let size = view.size;
                self.render_frame(&view, None, Some(map), s, target, size);
            }
            None => self.render(&Camera::default(), s, target, size),
        }
    }

    /// Renders one frame of `view`: the Flat 2D map with `flat`, the Globe view with `globe`,
    /// else the 3D view.
    fn render_frame(
        &mut self,
        view: &ViewParams,
        flat: Option<FlatView>,
        globe: Option<GlobeMap>,
        s: &ViewSettings,
        target: &wgpu::TextureView,
        size: [u32; 2],
    ) {
        self.ensure_attachments(size);
        let cam = &view.camera;
        let srgb_in_shader = if self.format.is_srgb() { 0.0 } else { 1.0 };
        let l = &self.lighting;

        // Sky uniform.
        let tan = match cam.projection {
            Projection::Perspective => (cam.fov_y_rad() * 0.5).tan(),
            Projection::Orthographic => (22.5f64).to_radians().tan(),
        } as f32;
        let albedo_ground = [
            s.albedo[0] / std::f32::consts::PI * (l.ground_irradiance[0] / GROUND_ALBEDO as f32),
            s.albedo[1] / std::f32::consts::PI * (l.ground_irradiance[1] / GROUND_ALBEDO as f32),
            s.albedo[2] / std::f32::consts::PI * (l.ground_irradiance[2] / GROUND_ALBEDO as f32),
        ];
        // Orthographic views show the sky of a level camera with the same heading (a horizon
        // gradient); looking down at 35 degrees would show only the ground.
        let (sr, su, sf) = match cam.projection {
            Projection::Perspective => (view.right, view.up, view.forward),
            Projection::Orthographic => {
                let f = DVec3::new(view.forward.x, view.forward.y, 0.0);
                let f = if f.length() > 1e-9 {
                    f.normalize()
                } else {
                    view.up
                };
                let f = (f + DVec3::new(0.0, 0.0, 0.25)).normalize();
                (view.right, view.right.cross(f), f)
            }
        };
        let sky_u = SkyUniform {
            right: v4(sr, 0.0),
            up: v4(su, 0.0),
            forward: v4(sf, 0.0),
            proj: [tan, view.aspect() as f32, s.exposure, srgb_in_shader],
            sun_dir: [
                l.sun_dir[0],
                l.sun_dir[1],
                l.sun_dir[2],
                (0.6f32).to_radians().cos(),
            ],
            sun_disc: [
                l.sun_irradiance[0] * 40.0,
                l.sun_irradiance[1] * 40.0,
                l.sun_irradiance[2] * 40.0,
                1.0,
            ],
            ground: [albedo_ground[0], albedo_ground[1], albedo_ground[2], 0.0],
        };
        self.queue
            .write_buffer(&self.sky_ub, 0, bytemuck::bytes_of(&sky_u));

        // Terrain.
        let mut instances: Vec<[u32; 4]> = Vec::new();
        let mut stats = RenderStats::default();
        let mut sea_nodes: Vec<[u32; 4]> = Vec::new();
        let domain = globe.map_or(MeshDomain::Flat, MeshDomain::Globe);
        if let Some(layout) = self.layout {
            let sel = self.select_on(view, s, domain);
            instances = sel
                .nodes
                .iter()
                .map(|n| [n.level, n.x, n.y, n.flags])
                .collect();
            stats = RenderStats {
                nodes: sel.nodes.len() as u32,
                triangles: sel.triangles,
                bias: sel.bias,
                levels: sel.nodes.iter().map(|n| n.level).fold(None, |a, v| {
                    Some(a.map_or((v, v), |(p, q): (u32, u32)| (p.min(v), q.max(v))))
                }),
            };
            if self.table_dirty {
                let [tw, th] = layout.table_size();
                write_layer(
                    &self.queue,
                    &self.page_table,
                    0,
                    [tw, th],
                    8,
                    bytemuck::cast_slice(&self.table),
                );
                self.table_dirty = false;
            }
            let lod = LodParams {
                bias: sel.bias,
                ..self.lod_params(s)
            };
            let origin = DVec3::new(layout.origin.x, layout.origin.y, 0.0);
            // The globe frame has its origin at the globe centre: no terrain offset.
            let scene_vp = match globe {
                Some(_) => view.view_proj(),
                None => view.view_proj_relative(origin),
            };
            let vp = crate::camera::to_f32_cols(&scene_vp);
            let eye = match globe {
                Some(_) => view.eye,
                None => view.eye - origin,
            };
            let sun = match globe {
                Some(_) => {
                    let d = l.sun;
                    let v = crate::globe::sun_following_view(view, d.azimuth_deg, d.elevation_deg);
                    [v.x as f32, v.y as f32, v.z as f32]
                }
                None => l.sun_dir,
            };
            let (a, b) = view.pixel_size_coeffs();
            let mut rows = [[0u32; 4]; 4];
            for lv in layout.levels() {
                rows[(lv / 4) as usize][(lv % 4) as usize] = layout.table_row(lv);
            }
            let rect = |m: &GpuLightMap| {
                [
                    (m.rect.min.x - origin.x) as f32,
                    (m.rect.min.y - origin.y) as f32,
                    (m.rect.max.x - m.rect.min.x) as f32,
                    (m.rect.max.y - m.rect.min.y) as f32,
                ]
            };
            let atm = &l.atmosphere;
            let gl = Globals {
                view_proj: vp,
                eye: v4(
                    eye,
                    if cam.projection == Projection::Perspective {
                        1.0
                    } else {
                        0.0
                    },
                ),
                forward: v4(view.forward, view.near as f32),
                lod: [
                    a as f32,
                    b as f32,
                    lod.offset(layout.px) as f32,
                    lod.z_ref as f32,
                ],
                terrain: [
                    layout.px as f32,
                    layout.w as f32,
                    layout.h as f32,
                    layout.page_px as f32,
                ],
                levels: [
                    layout.min_level as f32,
                    layout.max_level() as f32,
                    GUTTER as f32,
                    (1.0 / layout.px).log2() as f32,
                ],
                level_rows: rows,
                sun_dir: [sun[0], sun[1], sun[2], 0.0],
                sun_irr: [
                    l.sun_irradiance[0],
                    l.sun_irradiance[1],
                    l.sun_irradiance[2],
                    0.0,
                ],
                sky_irr: [
                    l.sky_irradiance[0],
                    l.sky_irradiance[1],
                    l.sky_irradiance[2],
                    0.0,
                ],
                ground_irr: [
                    l.ground_irradiance[0],
                    l.ground_irradiance[1],
                    l.ground_irradiance[2],
                    0.0,
                ],
                albedo: [s.albedo[0], s.albedo[1], s.albedo[2], 0.0],
                atmo_r: [
                    atm.rayleigh[0] as f32,
                    atm.rayleigh[1] as f32,
                    atm.rayleigh[2] as f32,
                    atm.rayleigh_height as f32,
                ],
                atmo_m: [
                    atm.mie_scatter as f32,
                    atm.mie_extinction as f32,
                    atm.mie_height as f32,
                    atm.mie_g as f32,
                ],
                // No height fog on the globe: it is a layer over a flat ground.
                fog: [
                    if globe.is_some() { 0.0 } else { s.fog_density },
                    s.fog_falloff,
                    s.fog_base,
                    s.aerial,
                ],
                output: [s.exposure, srgb_in_shader, s.sky_scale, 0.0],
                ao_rect: rect(&self.ao),
                lit_rect: rect(&self.lit),
                // The baked sun shadow is cast by the flat view's sun: not on the globe.
                flags: [
                    u32::from(self.ao.present),
                    u32::from(self.lit.present && globe.is_none()),
                    u32::from(self.colors.is_some()),
                    u32::from(s.lod_tint),
                ],
                // z, w: the lowest and the highest shown height, read by the sea shell and the
                // outline of the Globe view only.
                screen: [
                    1.0 / size[0] as f32,
                    1.0 / size[1] as f32,
                    globe.map_or(0.0, |_| self.height_span().0 as f32),
                    globe.map_or(0.0, |_| self.height_span().1 as f32),
                ],
                // w: 0 flat, 1 globe, 2 globe with the sea shell drawn (globe.wgsl).
                globe: globe.map_or([0.0; 4], |m| {
                    let w = if s.display.water { 2.0 } else { 1.0 };
                    [m.radius() as f32, m.relief as f32, m.sea_m as f32, w]
                }),
                globe_map: globe.map_or([0.0; 4], |m| {
                    let [south, north] = self.poles.heights();
                    [m.width_m as f32, m.height_m as f32, south, north]
                }),
            };
            self.queue
                .write_buffer(&self.globals_ub, 0, bytemuck::bytes_of(&gl));
            if instances.len() as u64 > self.instance_cap {
                self.instance_cap = (instances.len() as u64).next_power_of_two();
                self.instance_vb = instance_buffer(&self.device, self.instance_cap);
            }
            if !instances.is_empty() {
                self.queue
                    .write_buffer(&self.instance_vb, 0, bytemuck::cast_slice(&instances));
            }
            self.ensure_terrain_bg();
            // V2: feature uniform, water nodes, points, lines, mesh proxy. The Globe view has
            // its own sea (the sea shell below) and no mesh proxy (it is placed on the flat
            // terrain).
            let nodes: Vec<([u32; 4], (DVec2, DVec2))> = match (&self.ranges, globe) {
                (Some(ranges), None) => {
                    let q = Quadtree::new(&layout, ranges);
                    instances
                        .iter()
                        .map(|n| (*n, q.footprint(n[0], n[1], n[2])))
                        .collect()
                }
                _ => Vec::new(),
            };
            // The sea shell is the Water layer of the Globe view.
            if let (Some(ranges), Some(map), true) = (&self.ranges, globe, s.display.water) {
                sea_nodes =
                    crate::globe_sea::below_sea(ranges, layout.max_level(), &instances, map.sea_m);
            }
            let mut display = s.display;
            if globe.is_some() {
                display.mesh = false;
            }
            let heights = self
                .ranges
                .as_ref()
                .and_then(|r| r.total())
                .unwrap_or((0.0, 1.0));
            let clear_lin = s.clear;
            let frame = crate::modes::Frame {
                settings: &display,
                flat,
                view_proj: scene_vp,
                origin: origin.truncate(),
                extent: DVec2::new(layout.w as f64 * layout.px, layout.h as f64 * layout.px),
                heights,
                clear: clear_lin,
                nodes: &nodes,
                point_limit: crate::points::point_limit(&self.caps),
                triangle_budget: self.caps.triangle_budget,
                render_scale: self.caps.render_scale,
            };
            self.features.prepare(&self.device, &self.queue, &frame);
        }
        self.globe_sea
            .prepare(&self.device, &self.queue, &sea_nodes);
        self.globe_stats = globe.map(|m| GlobeStats {
            radius_m: m.radius(),
            relief: m.relief,
            planet_map: m.is_planet_map(),
            nodes: stats.nodes,
            sea_nodes: sea_nodes.len() as u32,
        });
        self.stats = stats;
        let flat_mode = flat.is_some();

        let Some(att) = self.attachments.as_ref() else {
            return;
        };
        let (color_view, resolve) = match &att.msaa {
            Some(m) => (m, Some(target)),
            None => (target, None),
        };
        let clear = wgpu::Color {
            r: f64::from(s.clear[0]),
            g: f64::from(s.clear[1]),
            b: f64::from(s.clear[2]),
            a: f64::from(s.clear[3]),
        };
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("terrane-view"),
            });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("terrane-view"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    depth_slice: None,
                    resolve_target: resolve,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &att.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let feature_bg = self.features.bind_group().filter(|_| self.layout.is_some());
            // The Globe view shows the globe in space: the clear colour around it.
            if s.sky && !flat_mode && globe.is_none() {
                pass.set_pipeline(&self.sky_pipeline);
                pass.set_bind_group(0, &self.sky_bg, &[]);
                pass.draw(0..3, 0..1);
            }
            if let (Some(bg), Some(fbg)) = (&self.terrain_bg, feature_bg) {
                pass.set_bind_group(0, bg, &[]);
                pass.set_bind_group(1, fbg, &[]);
                if flat_mode {
                    self.features.draw_flat(&mut pass);
                } else if !instances.is_empty() {
                    pass.set_pipeline(if globe.is_some() {
                        &self.terrain_globe_pipeline
                    } else {
                        &self.terrain_pipeline
                    });
                    pass.set_vertex_buffer(0, self.grid_vb.slice(..));
                    pass.set_vertex_buffer(1, self.instance_vb.slice(..));
                    pass.set_index_buffer(self.grid_ib.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..self.grid_index_count, 0, 0..instances.len() as u32);
                    self.features.water.draw(
                        &mut pass,
                        &self.grid_vb,
                        &self.grid_ib,
                        self.grid_index_count,
                    );
                    self.globe_sea.draw(
                        &mut pass,
                        &self.grid_vb,
                        &self.grid_ib,
                        self.grid_index_count,
                    );
                }
                self.features.draw_geometry(&mut pass);
            }
        }
        self.queue.submit([enc.finish()]);
    }

    /// Triangles one node draws.
    pub fn triangles_per_node() -> u32 {
        NODE_TRIANGLES
    }
}

fn v4(v: DVec3, w: f32) -> [f32; 4] {
    [v.x as f32, v.y as f32, v.z as f32, w]
}

fn buffer_init(
    device: &wgpu::Device,
    label: &str,
    data: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    use wgpu::util::DeviceExt;
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents: data,
        usage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_mode_on_cpu_adapters_and_by_env() {
        let c = Caps::choose(wgpu::DeviceType::Cpu, None, None);
        assert!(c.software);
        assert_eq!(c.max_texture_px, 4096);
        assert_eq!(c.render_scale, 0.5);
        assert_eq!(c.msaa, 1);
        assert_eq!(c.fps_cap, Some(30));
        assert!(c.repaint_on_change && c.baked_light_only);
        assert_eq!(c.triangle_budget, SOFTWARE_START_BUDGET);
        let h = Caps::choose(wgpu::DeviceType::DiscreteGpu, None, None);
        assert!(!h.software);
        assert_eq!(h.triangle_budget, HARDWARE_TRIANGLE_BUDGET);
        assert!(Caps::choose(wgpu::DeviceType::DiscreteGpu, Some(" yes "), None).software);
        assert!(!Caps::choose(wgpu::DeviceType::IntegratedGpu, Some("0"), None).software);
    }

    #[test]
    fn software_budget_comes_from_the_measurement() {
        assert_eq!(Caps::software_budget(None), 150_000);
        assert_eq!(Caps::software_budget(Some(f64::NAN)), 150_000);
        assert_eq!(Caps::software_budget(Some(20.0)), 150_000);
        assert_eq!(Caps::software_budget(Some(40.0)), 75_000);
        assert_eq!(Caps::software_budget(Some(1.0)), 600_000);
        assert_eq!(Caps::software_budget(Some(1000.0)), 40_000);
        assert_eq!(Caps::software(Some(40.0)).triangle_budget, 75_000);
    }

    #[test]
    fn render_size_applies_the_scale() {
        assert_eq!(Caps::software(None).render_size([801, 500]), [401, 250]);
        assert_eq!(Caps::hardware().render_size([801, 500]), [801, 500]);
        assert_eq!(Caps::software(None).render_size([1, 1]), [1, 1]);
        assert_eq!(Caps::hardware().with_page_px(64).page_px, 64);
    }

    #[test]
    fn device_descriptor_requests_no_optional_feature() {
        let d = device_descriptor();
        assert_eq!(d.required_features, wgpu::Features::empty());
        assert_eq!(d.required_limits, wgpu::Limits::default());
    }

    #[test]
    fn uniform_sizes_are_multiples_of_16() {
        assert_eq!(std::mem::size_of::<Globals>() % 16, 0);
        assert_eq!(std::mem::size_of::<SkyUniform>() % 16, 0);
        assert_eq!(std::mem::size_of::<Globals>(), 448);
    }

    #[test]
    fn default_settings_are_sane() {
        let s = ViewSettings::default();
        assert!(s.exposure > 0.0 && s.sky && !s.lod_tint);
        assert_eq!(ViewRenderer::triangles_per_node(), NODE_TRIANGLES);
    }

    #[test]
    fn uncoloured_terrain_is_the_neutral_grey_of_the_cpu_renders() {
        let [r, g, b] = NEUTRAL_BASE_ALBEDO;
        assert!(r == g && g == b, "the base colour has no tint");
        assert_eq!(r, terrane_light::bake::DEFAULT_ALBEDO);
        assert_eq!(ViewSettings::default().albedo, NEUTRAL_BASE_ALBEDO);
    }
}
