//! Display modes, the Flat 2D map and the shared V2 render state (plan 2.7). Owner: V2.
//!
//! [`DisplayMode`] picks how the terrain is shaded; [`DisplaySettings`] (a field of
//! [`crate::renderer::ViewSettings`]) holds the mode and the options of the overlays, the water
//! look and the tiling preview. All V2 shaders are composed with V1's `terrain.wgsl` into one
//! module ([`SCENE_WGSL`]) so they share its page look-ups; their resources are bind group 1
//! ([`FeaturePasses`]).
//!
//! Modes: Lit (sun, sky, light maps), Albedo (the surface colour, unlit), Height ramp,
//! Topographic (a topographic map draped on the terrain, [`crate::topographic`]), Slope (degrees
//! as a ramp), AO (sky visibility), Shadow (sun visibility times the cosine), Normal (normal as a
//! colour), LOD wireframe (CDLOD grid lines tinted by level), Mask overlay and Contour overlay
//! (Lit with the overlay), Flat 2D (a top-down map, north up, with an optional tiling preview
//! that repeats the terrain to check its edges; shaded like Lit, or like Topographic with
//! [`DisplaySettings::map_look`]).

use glam::{DMat4, DVec2, DVec4};

use crate::camera::{Camera, Projection};
use crate::topographic::{TopographicLook, TopographicUniform};
use crate::water::{WaterProbe, WaterStyle};

/// The terrain shader with every V2 shader: one module, one set of page look-ups.
pub const SCENE_WGSL: &str = concat!(
    include_str!("../shaders/terrain.wgsl"),
    "\n",
    include_str!("../shaders/overlay.wgsl"),
    "\n",
    include_str!("../shaders/topographic.wgsl"),
    "\n",
    include_str!("../shaders/water.wgsl"),
    "\n",
    include_str!("../shaders/points.wgsl"),
    "\n",
    include_str!("../shaders/lines.wgsl"),
    "\n",
    include_str!("../shaders/globe.wgsl"),
);

/// How the viewport shades the terrain (plan 2.7 "Display modes").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DisplayMode {
    /// Sun, sky and light maps on the terrain's colour.
    #[default]
    Lit,
    /// The surface colour without light.
    Albedo,
    /// Height as a colour ramp (low blue, high white), with a little relief shading.
    HeightRamp,
    /// A topographic map draped on the terrain: soft height tints, brown contours with darker
    /// major lines, a soft hillshade and the sea in pale blue ([`crate::topographic`]).
    Topographic,
    /// Slope as a colour ramp (flat green, steep red), with a little relief shading.
    Slope,
    /// Sky visibility (the AO light map) in grey.
    Ao,
    /// Sun visibility (the shadow light map) times the sun's cosine, in grey.
    Shadow,
    /// The surface normal as a colour (x red, y green, z blue).
    Normal,
    /// The CDLOD grid as lines, tinted by level.
    LodWireframe,
    /// Lit, with the overlay mask on top.
    MaskOverlay,
    /// Lit, with contour lines on top.
    ContourOverlay,
    /// A flat top-down map, north up (see [`FlatView`]); with the tiling preview the terrain
    /// repeats in every direction.
    Flat2d,
}

impl DisplayMode {
    /// Every mode in menu order.
    pub const ALL: [DisplayMode; 12] = [
        DisplayMode::Lit,
        DisplayMode::Albedo,
        DisplayMode::HeightRamp,
        DisplayMode::Topographic,
        DisplayMode::Slope,
        DisplayMode::Ao,
        DisplayMode::Shadow,
        DisplayMode::Normal,
        DisplayMode::LodWireframe,
        DisplayMode::MaskOverlay,
        DisplayMode::ContourOverlay,
        DisplayMode::Flat2d,
    ];

    /// The mode number of the shaders (overlay.wgsl `MODE_*`; the overlay modes and Flat 2D
    /// shade like Lit).
    pub fn shader_id(self) -> u32 {
        match self {
            DisplayMode::Lit
            | DisplayMode::MaskOverlay
            | DisplayMode::ContourOverlay
            | DisplayMode::Flat2d => 0,
            DisplayMode::Albedo => 1,
            DisplayMode::HeightRamp => 2,
            DisplayMode::Slope => 3,
            DisplayMode::Ao => 4,
            DisplayMode::Shadow => 5,
            DisplayMode::Normal => 6,
            DisplayMode::LodWireframe => 7,
            DisplayMode::Topographic => 8,
        }
    }

    /// The label in menus.
    pub const fn label(self) -> &'static str {
        match self {
            DisplayMode::Lit => "Lit",
            DisplayMode::Albedo => "Albedo",
            DisplayMode::HeightRamp => "Height ramp",
            DisplayMode::Topographic => "Topographic",
            DisplayMode::Slope => "Slope",
            DisplayMode::Ao => "AO",
            DisplayMode::Shadow => "Shadow",
            DisplayMode::Normal => "Normal",
            DisplayMode::LodWireframe => "LOD wireframe",
            DisplayMode::MaskOverlay => "Mask overlay",
            DisplayMode::ContourOverlay => "Contour overlay",
            DisplayMode::Flat2d => "Flat 2D",
        }
    }
}

/// Contour lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContourStyle {
    /// Draw contours in every mode (the Contour overlay mode draws them anyway).
    pub always: bool,
    /// Height between lines in metres; 0 or less picks a round interval with about 20 lines over
    /// the height range ([`auto_contour_interval`]).
    pub interval_m: f32,
    /// Every n-th line is thicker (0: no major lines).
    pub major_every: u32,
    /// Colour (linear RGB) and opacity.
    pub color: [f32; 4],
}

impl Default for ContourStyle {
    fn default() -> Self {
        ContourStyle {
            always: false,
            interval_m: 0.0,
            major_every: 5,
            color: [0.02, 0.02, 0.02, 0.75],
        }
    }
}

/// The tiling preview of Flat 2D.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TilingPreview {
    /// Repeat the terrain in every direction.
    pub repeat: bool,
    /// Mark the tile edges with a thin line.
    pub borders: bool,
}

/// What the viewport shows on and around the terrain (V2 part of
/// [`crate::renderer::ViewSettings`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplaySettings {
    pub mode: DisplayMode,
    /// Height range of the Height ramp (`None`: the terrain's range).
    pub height_range: Option<(f32, f32)>,
    /// Slope (degrees) at the end of the Slope ramp.
    pub slope_max_deg: f32,
    pub contours: ContourStyle,
    /// Show the overlay mask in every mode (the Mask overlay mode shows it anyway).
    pub mask_always: bool,
    /// Show the reference image when one is set.
    pub reference: bool,
    /// Draw the water surface when water is set.
    pub water: bool,
    pub water_style: WaterStyle,
    /// Draw the points.
    pub points: bool,
    /// Draw the mesh proxy.
    pub mesh: bool,
    pub tiling: TilingPreview,
    /// Flat 2D draws the Topographic look instead of Lit (a map).
    pub map_look: bool,
    /// World sea level (metres, with the vertical exaggeration of the shown heights): the
    /// Topographic mode draws the ground below it as sea.
    pub sea_level_m: f32,
    /// Test probe: the water pass writes 24 bits of the height of its surface instead of its
    /// colour (see [`crate::water::probe_height`]). Needs an `Rgba8Unorm` target without MSAA.
    pub water_probe: Option<WaterProbe>,
}

impl Default for DisplaySettings {
    fn default() -> Self {
        DisplaySettings {
            mode: DisplayMode::Lit,
            height_range: None,
            slope_max_deg: 60.0,
            contours: ContourStyle::default(),
            mask_always: false,
            reference: true,
            water: true,
            water_style: WaterStyle::default(),
            points: true,
            mesh: true,
            tiling: TilingPreview::default(),
            map_look: false,
            sea_level_m: 0.0,
            water_probe: None,
        }
    }
}

impl DisplaySettings {
    /// How the terrain is shaded: the mode, except Flat 2D with the map look, which shades like
    /// Topographic.
    pub fn shading(&self) -> DisplayMode {
        if self.mode == DisplayMode::Flat2d && self.map_look {
            DisplayMode::Topographic
        } else {
            self.mode
        }
    }

    /// Whether the contour lines of [`ContourStyle`] are drawn over the shading (the
    /// Topographic look draws its own map contours instead).
    pub fn shows_contours(&self) -> bool {
        let overlay = self.contours.always || self.mode == DisplayMode::ContourOverlay;
        overlay && self.shading() != DisplayMode::Topographic
    }

    /// Whether the overlay mask is drawn (when one is set).
    pub fn shows_mask(&self) -> bool {
        self.mask_always || self.mode == DisplayMode::MaskOverlay
    }

    /// The contour interval for a terrain whose heights span `range` (metres).
    pub fn contour_interval(&self, range: (f32, f32)) -> f32 {
        if self.contours.interval_m > 0.0 && self.contours.interval_m.is_finite() {
            self.contours.interval_m
        } else {
            auto_contour_interval(range)
        }
    }
}

/// A round contour interval (1, 2 or 5 times a power of ten) giving about 20 lines over `range`;
/// 1 m for an empty or flat range.
pub fn auto_contour_interval(range: (f32, f32)) -> f32 {
    let span = f64::from(range.1 - range.0);
    if !span.is_finite() || span <= 1e-3 {
        return 1.0;
    }
    let raw = span / 20.0;
    let p = 10f64.powf(raw.log10().floor());
    let m = raw / p;
    let step = if m < 1.5 {
        1.0
    } else if m < 3.5 {
        2.0
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    };
    (step * p) as f32
}

/// The view of Flat 2D: a top-down map, north up, centred on a world point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlatView {
    /// World point at the centre of the image.
    pub center: DVec2,
    /// Metres per image pixel.
    pub m_per_px: f64,
    /// Image size in pixels.
    pub size: [u32; 2],
}

impl FlatView {
    /// The map view of a camera: centred on the pivot; the scale shows the camera's visible
    /// height (orthographic: `ortho_height`; perspective: the height at the pivot distance).
    pub fn from_camera(cam: &Camera, size: [u32; 2]) -> FlatView {
        let size = [size[0].max(1), size[1].max(1)];
        let height = match cam.projection {
            Projection::Orthographic => cam.ortho_height,
            Projection::Perspective => 2.0 * cam.distance * (0.5 * cam.fov_y_rad()).tan(),
        };
        let height = if height.is_finite() && height > 0.0 {
            height
        } else {
            1.0
        };
        FlatView {
            center: cam.pivot.truncate(),
            m_per_px: height / f64::from(size[1]),
            size,
        }
    }

    /// A view that shows `rect` whole (with a 5 % margin), or 3 x 3 copies of it when
    /// `repeat` is set.
    pub fn framing(rect: terrane_core::region::DRect, size: [u32; 2], repeat: bool) -> FlatView {
        let size = [size[0].max(1), size[1].max(1)];
        let k = if repeat { 3.0 } else { 1.0 };
        let s = rect.size() * k * 1.05;
        let m = (s.x / f64::from(size[0])).max(s.y / f64::from(size[1]));
        FlatView {
            center: rect.center(),
            m_per_px: if m.is_finite() && m > 0.0 { m } else { 1.0 },
            size,
        }
    }

    /// World point of image position `px` (pixels from the top-left corner; pixel centres at
    /// `i + 0.5`).
    pub fn world_at(&self, px: DVec2) -> DVec2 {
        let half = DVec2::new(f64::from(self.size[0]), f64::from(self.size[1])) * 0.5;
        self.center + DVec2::new(px.x - half.x, half.y - px.y) * self.m_per_px
    }

    /// Image position of world point `p` (inverse of [`FlatView::world_at`]).
    pub fn pixel_of(&self, p: DVec2) -> DVec2 {
        let half = DVec2::new(f64::from(self.size[0]), f64::from(self.size[1])) * 0.5;
        let d = (p - self.center) / self.m_per_px;
        DVec2::new(half.x + d.x, half.y - d.y)
    }

    /// Clip-space matrix for positions relative to `origin` (z is ignored: depth 0).
    pub fn matrix(&self, origin: DVec2) -> DMat4 {
        let sx = 2.0 / (self.m_per_px * f64::from(self.size[0]));
        let sy = 2.0 / (self.m_per_px * f64::from(self.size[1]));
        let c = self.center - origin;
        DMat4::from_cols(
            DVec4::new(sx, 0.0, 0.0, 0.0),
            DVec4::new(0.0, sy, 0.0, 0.0),
            DVec4::new(0.0, 0.0, 0.0, 0.0),
            DVec4::new(-c.x * sx, -c.y * sy, 0.0, 1.0),
        )
    }
}

/// Bind group 1 of the scene module (overlay.wgsl `Features`). Field order and sizes match the
/// WGSL struct (every member is 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct FeatureUniform {
    pub view_proj: [[f32; 4]; 4],
    pub mode: [u32; 4],
    pub heights: [f32; 4],
    pub contour: [f32; 4],
    pub mask_color: [f32; 4],
    pub mask_rect: [f32; 4],
    pub ref_rect: [f32; 4],
    pub water_rect: [f32; 4],
    pub ref_params: [f32; 4],
    pub water_size: [u32; 4],
    pub water_absorb: [f32; 4],
    pub water_scatter: [f32; 4],
    pub water_ripple: [f32; 4],
    pub water_salt_absorb: [f32; 4],
    pub water_salt_scatter: [f32; 4],
    pub water_fresh_absorb: [f32; 4],
    pub water_fresh_scatter: [f32; 4],
    pub flat_view: [f32; 4],
    pub flat_size: [f32; 4],
    pub clear: [f32; 4],
    pub mesh_color: [f32; 4],
    pub misc: [f32; 4],
    pub topo: TopographicUniform,
}

/// Shader flags (overlay.wgsl `FLAG_*`).
pub(crate) mod flag {
    pub const MASK: u32 = 1;
    pub const CONTOURS: u32 = 2;
    pub const REFERENCE: u32 = 4;
    pub const WATER: u32 = 8;
    pub const TILING: u32 = 16;
    pub const TILE_BORDERS: u32 = 32;
    pub const WATER_TINT: u32 = 64;
    pub const WATER_PROBE: u32 = 128;
    pub const WATER_PROBE_LOW: u32 = 256;
}

/// The layout of bind group 1: the feature uniform, the mask (R8Unorm, filtered), the reference
/// image (RGBA8 sRGB, filtered) and the water surface (R32Float, read with `textureLoad`).
pub(crate) fn feature_bgl(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    use crate::renderer::{tex_entry, uniform_entry};
    use wgpu::TextureViewDimension::D2;
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("terrane-features"),
        entries: &[
            uniform_entry(0),
            tex_entry(1, true, D2, None),
            tex_entry(2, true, D2, None),
            tex_entry(3, false, D2, None),
        ],
    })
}

/// A 2D texture with `data` as its only level (rows bottom-up as given).
pub(crate) fn texture_2d(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    format: wgpu::TextureFormat,
    size: [u32; 2],
    bpp: u32,
    data: &[u8],
) -> wgpu::Texture {
    let t = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &t,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0].max(1) * bpp),
            rows_per_image: Some(size[1].max(1)),
        },
        wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
    );
    t
}

/// Common pipeline settings of the V2 passes.
pub(crate) struct PipelineEnv<'a> {
    pub device: &'a wgpu::Device,
    pub layout: &'a wgpu::PipelineLayout,
    pub module: &'a wgpu::ShaderModule,
    pub format: wgpu::TextureFormat,
    pub msaa: u32,
}

impl PipelineEnv<'_> {
    /// A pipeline of the scene module.
    #[allow(clippy::too_many_arguments)]
    pub fn pipeline(
        &self,
        label: &str,
        vs: &str,
        fs: &str,
        buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
        topology: wgpu::PrimitiveTopology,
        depth_write: bool,
        depth_compare: wgpu::CompareFunction,
        blend: Option<wgpu::BlendState>,
    ) -> wgpu::RenderPipeline {
        let target = [Some(wgpu::ColorTargetState {
            format: self.format,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(self.layout),
                vertex: wgpu::VertexState {
                    module: self.module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: crate::renderer::DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(depth_compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: self.msaa,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                fragment: Some(wgpu::FragmentState {
                    module: self.module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &target,
                }),
                multiview_mask: None,
                cache: None,
            })
    }
}

/// Everything V2 adds to the renderer: bind group 1, its images and the extra passes.
pub(crate) struct FeaturePasses {
    bgl: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    bind_group: Option<wgpu::BindGroup>,
    pub mask: crate::overlay::MaskOverlay,
    pub reference: crate::reference::ReferenceLayer,
    pub water: crate::water::WaterPass,
    pub points: crate::points::PointPass,
    pub lines: crate::lines::LinePass,
    pub mesh: crate::mesh_proxy::MeshPass,
    flat: wgpu::RenderPipeline,
    topographic: TopographicLook,
}

/// What [`FeaturePasses::prepare`] needs from the renderer.
pub(crate) struct Frame<'a> {
    pub settings: &'a DisplaySettings,
    pub flat: Option<FlatView>,
    /// Terrain-relative world-to-clip matrix of the 3D view.
    pub view_proj: DMat4,
    /// Terrain origin (local coordinates are relative to it).
    pub origin: DVec2,
    /// Terrain extent in metres (the tiling period).
    pub extent: DVec2,
    /// Terrain height range.
    pub heights: (f32, f32),
    /// Clear colour (linear RGB).
    pub clear: [f32; 4],
    /// CDLOD nodes drawn by the terrain pass, with their footprints (world min, max).
    pub nodes: &'a [([u32; 4], (DVec2, DVec2))],
    /// Point instance limit of this adapter.
    pub point_limit: usize,
    /// Triangle budget (the mesh proxy above it draws as a box).
    pub triangle_budget: u64,
    /// Render pixels per screen pixel (Topographic line widths are in screen pixels).
    pub render_scale: f32,
}

impl FeaturePasses {
    /// The V2 state for a renderer whose scene pipelines use `layout` (bind groups 0 and 1)
    /// and `module` ([`SCENE_WGSL`]).
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        bgl: wgpu::BindGroupLayout,
        env: &PipelineEnv<'_>,
    ) -> FeaturePasses {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-features"),
            size: std::mem::size_of::<FeatureUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let flat = env.pipeline(
            "terrane-flat",
            "vs_flat",
            "fs_flat",
            &[],
            wgpu::PrimitiveTopology::TriangleList,
            false,
            wgpu::CompareFunction::Always,
            None,
        );
        FeaturePasses {
            bgl,
            uniform,
            bind_group: None,
            mask: crate::overlay::MaskOverlay::new(device, queue),
            reference: crate::reference::ReferenceLayer::new(device, queue),
            water: crate::water::WaterPass::new(device, queue, env),
            points: crate::points::PointPass::new(device, env),
            lines: crate::lines::LinePass::new(device, env),
            mesh: crate::mesh_proxy::MeshPass::new(device, env),
            flat,
            topographic: TopographicLook::new(),
        }
    }

    /// Drops bind group 1 (an image changed).
    pub fn invalidate(&mut self) {
        self.bind_group = None;
    }

    /// Writes the uniform and the per-frame buffers and makes bind group 1 if it is missing.
    pub fn prepare(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, f: &Frame<'_>) {
        let (flags, water) = self.feature_flags(f);
        let u = self.frame_uniform(f, flags);
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        self.prepare_passes(device, queue, f, water);
        self.ensure_bind_group(device);
    }

    /// The shader flags of this frame ([`flag`]) and whether the water pass draws.
    fn feature_flags(&self, f: &Frame<'_>) -> (u32, bool) {
        let s = f.settings;
        let mut flags = 0;
        if s.shows_mask() && self.mask.present() {
            flags |= flag::MASK;
        }
        if s.shows_contours() {
            flags |= flag::CONTOURS;
        }
        if s.reference && self.reference.present() {
            flags |= flag::REFERENCE;
        }
        let water = s.water && self.water.present() && f.flat.is_none();
        if water {
            flags |= flag::WATER;
        }
        if s.tiling.repeat {
            flags |= flag::TILING;
        }
        if s.tiling.borders {
            flags |= flag::TILE_BORDERS;
        }
        if s.shading() == DisplayMode::Topographic && s.water && self.water.present() {
            flags |= flag::WATER_TINT;
        }
        match s.water_probe {
            Some(WaterProbe::HighBits) => flags |= flag::WATER_PROBE,
            Some(WaterProbe::LowBits) => flags |= flag::WATER_PROBE | flag::WATER_PROBE_LOW,
            None => {}
        }
        (flags, water)
    }

    /// The feature uniform of this frame.
    fn frame_uniform(&self, f: &Frame<'_>, flags: u32) -> FeatureUniform {
        let s = f.settings;
        let shading = s.shading();
        let range = s.height_range.unwrap_or(f.heights);
        let rel = |r: Option<terrane_core::region::DRect>| match r {
            Some(r) => [
                (r.min.x - f.origin.x) as f32,
                (r.min.y - f.origin.y) as f32,
                (r.max.x - r.min.x) as f32,
                (r.max.y - r.min.y) as f32,
            ],
            None => [0.0, 0.0, 1.0, 1.0],
        };
        let vp = match f.flat {
            Some(fv) => fv.matrix(f.origin),
            None => f.view_proj,
        };
        let ws = &s.water_style;
        let (fc, fm, fsz) = match f.flat {
            Some(fv) => (
                fv.center - f.origin,
                fv.m_per_px,
                [fv.size[0] as f32, fv.size[1] as f32],
            ),
            None => (DVec2::ZERO, 1.0, [1.0, 1.0]),
        };
        let wsize = self.water.size();
        let vec4 = |c: [f32; 3]| [c[0], c[1], c[2], 0.0];
        let interval = s.contour_interval(range);
        FeatureUniform {
            view_proj: crate::camera::to_f32_cols(&vp),
            mode: [shading.shader_id(), flags, s.contours.major_every, 0],
            heights: [range.0, range.1, s.slope_max_deg, interval],
            contour: s.contours.color,
            mask_color: self.mask.color(),
            mask_rect: rel(self.mask.rect()),
            ref_rect: rel(self.reference.rect()),
            water_rect: rel(self.water.rect()),
            ref_params: [self.reference.opacity(), 0.0, 0.0, 0.0],
            water_size: [wsize[0], wsize[1], u32::from(self.water.has_kinds()), 0],
            water_absorb: [
                ws.absorption[0],
                ws.absorption[1],
                ws.absorption[2],
                ws.min_depth_m,
            ],
            water_scatter: [
                ws.scatter[0],
                ws.scatter[1],
                ws.scatter[2],
                ws.ripple_strength,
            ],
            water_ripple: [ws.ripple_wavelength_m, ws.time_s, ws.glint, 0.0],
            water_salt_absorb: vec4(ws.salt.absorption),
            water_salt_scatter: vec4(ws.salt.scatter),
            water_fresh_absorb: vec4(ws.fresh.absorption),
            water_fresh_scatter: vec4(ws.fresh.scatter),
            flat_view: [fc.x as f32, fc.y as f32, fm as f32, 0.0],
            flat_size: [fsz[0], fsz[1], f.extent.x as f32, f.extent.y as f32],
            clear: f.clear,
            mesh_color: self.mesh.color(),
            misc: [if f.flat.is_some() { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
            topo: self
                .topographic
                .uniform(range, s.sea_level_m, interval, f.render_scale),
        }
    }

    /// Prepares the per-frame buffers of the water, points, mesh proxy and lines passes.
    fn prepare_passes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        f: &Frame<'_>,
        water: bool,
    ) {
        let s = f.settings;
        if water {
            self.water.prepare(device, queue, f.nodes);
        } else {
            self.water.skip();
        }
        let points = if s.points { f.point_limit } else { 0 };
        self.points.prepare(device, queue, f.origin, points);
        self.mesh
            .prepare(device, queue, f.origin, s.mesh, f.triangle_budget);
        let outline = if s.mesh {
            self.mesh.box_outline()
        } else {
            Vec::new()
        };
        self.lines.set_extra(outline);
        self.lines.prepare(device, queue, f.origin);
    }

    /// Makes bind group 1 if it is missing (after [`FeaturePasses::invalidate`]).
    fn ensure_bind_group(&mut self, device: &wgpu::Device) {
        if self.bind_group.is_none() {
            self.bind_group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("terrane-features"),
                layout: &self.bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(self.mask.view()),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(self.reference.view()),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(self.water.view()),
                    },
                ],
            }));
        }
    }

    /// Bind group 1 (after [`FeaturePasses::prepare`]).
    pub fn bind_group(&self) -> Option<&wgpu::BindGroup> {
        self.bind_group.as_ref()
    }

    /// Draws the Flat 2D map (bind groups 0 and 1 set by the caller).
    pub fn draw_flat(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.flat);
        pass.draw(0..3, 0..1);
    }

    /// Draws the mesh proxy, the points and the lines (after the terrain and the water).
    pub fn draw_geometry(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.mesh.draw(pass);
        self.points.draw(pass);
        self.lines.draw(pass);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn modes_have_labels_and_shader_ids() {
        let mut labels: Vec<_> = DisplayMode::ALL.iter().map(|m| m.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 12);
        assert_eq!(DisplayMode::default(), DisplayMode::Lit);
        assert_eq!(DisplayMode::Flat2d.shader_id(), 0);
        assert_eq!(DisplayMode::MaskOverlay.shader_id(), 0);
        assert_eq!(DisplayMode::LodWireframe.shader_id(), 7);
        assert_eq!(DisplayMode::Topographic.shader_id(), 8);
        assert_eq!(DisplayMode::Topographic.label(), "Topographic");
        let ids: std::collections::BTreeSet<u32> =
            DisplayMode::ALL.iter().map(|m| m.shader_id()).collect();
        assert_eq!(ids.len(), 9);
    }

    #[test]
    fn topographic_comes_after_the_height_ramp_in_the_menu() {
        let at = |m| DisplayMode::ALL.iter().position(|x| *x == m);
        let ramp = at(DisplayMode::HeightRamp).expect("height ramp");
        assert_eq!(at(DisplayMode::Topographic), Some(ramp + 1));
    }

    #[test]
    fn flat_2d_shades_like_lit_or_with_the_map_look() {
        let mut s = DisplaySettings {
            mode: DisplayMode::Flat2d,
            ..DisplaySettings::default()
        };
        assert_eq!(s.shading(), DisplayMode::Flat2d);
        assert_eq!(s.shading().shader_id(), DisplayMode::Lit.shader_id());
        s.map_look = true;
        assert_eq!(s.shading(), DisplayMode::Topographic);
        // The map look belongs to Flat 2D only.
        s.mode = DisplayMode::Slope;
        assert_eq!(s.shading(), DisplayMode::Slope);
    }

    #[test]
    fn topographic_draws_its_own_contours() {
        let mut s = DisplaySettings {
            mode: DisplayMode::Topographic,
            ..DisplaySettings::default()
        };
        s.contours.always = true;
        assert!(!s.shows_contours());
        s.mode = DisplayMode::Flat2d;
        assert!(s.shows_contours());
        s.map_look = true;
        assert!(!s.shows_contours());
    }

    #[test]
    fn overlays_follow_the_mode_or_their_switch() {
        let mut s = DisplaySettings::default();
        assert!(!s.shows_contours() && !s.shows_mask());
        s.mode = DisplayMode::ContourOverlay;
        assert!(s.shows_contours() && !s.shows_mask());
        s.mode = DisplayMode::MaskOverlay;
        assert!(s.shows_mask() && !s.shows_contours());
        s.mode = DisplayMode::Slope;
        s.contours.always = true;
        s.mask_always = true;
        assert!(s.shows_mask() && s.shows_contours());
    }

    #[test]
    fn contour_interval_is_round() {
        assert_eq!(auto_contour_interval((0.0, 1000.0)), 50.0);
        assert_eq!(auto_contour_interval((0.0, 4096.0)), 200.0);
        assert_eq!(auto_contour_interval((100.0, 130.0)), 2.0);
        assert_eq!(auto_contour_interval((0.0, 0.0)), 1.0);
        assert_eq!(auto_contour_interval((0.0, f32::NAN)), 1.0);
        let mut s = DisplaySettings::default();
        assert_eq!(s.contour_interval((0.0, 1000.0)), 50.0);
        s.contours.interval_m = 25.0;
        assert_eq!(s.contour_interval((0.0, 1000.0)), 25.0);
        for r in [1.0f32, 3.0, 7.0, 13.0, 77.0, 999.0, 12345.0] {
            let i = auto_contour_interval((0.0, r));
            let lines = r / i;
            assert!((6.0..=40.0).contains(&lines), "{r}: {i} gives {lines}");
        }
    }

    #[test]
    fn flat_view_maps_pixels_and_world_both_ways() {
        let v = FlatView {
            center: DVec2::new(1000.0, 2000.0),
            m_per_px: 2.0,
            size: [200, 100],
        };
        assert_eq!(
            v.world_at(DVec2::new(100.0, 50.0)),
            DVec2::new(1000.0, 2000.0)
        );
        // Top-left corner: west and north of the centre.
        assert_eq!(v.world_at(DVec2::ZERO), DVec2::new(800.0, 2100.0));
        let p = DVec2::new(1234.5, 1950.25);
        assert!((v.world_at(v.pixel_of(p)) - p).length() < 1e-9);
        // The matrix sends world points to the clip position of their pixel.
        let origin = DVec2::new(500.0, 500.0);
        let m = v.matrix(origin);
        let c = m * DVec4::new(p.x - origin.x, p.y - origin.y, 77.0, 1.0);
        let px = v.pixel_of(p);
        assert!((c.x - (px.x / 100.0 - 1.0)).abs() < 1e-9);
        assert!((c.y - (1.0 - px.y / 50.0)).abs() < 1e-9);
        assert_eq!(c.z, 0.0);
        assert_eq!(c.w, 1.0);
    }

    #[test]
    fn flat_view_from_camera_and_framing() {
        let mut cam = Camera::isometric(
            crate::camera::Aabb::new(DVec3::ZERO, DVec3::new(1000.0, 1000.0, 100.0)),
            2.0,
        );
        cam.ortho_height = 500.0;
        let v = FlatView::from_camera(&cam, [400, 250]);
        assert_eq!(v.m_per_px, 2.0);
        assert_eq!(v.center, DVec2::new(500.0, 500.0));
        cam.projection = Projection::Perspective;
        cam.fov_y_deg = 90.0;
        cam.distance = 100.0;
        let p = FlatView::from_camera(&cam, [400, 200]);
        assert!((p.m_per_px - 1.0).abs() < 1e-9);
        let r = terrane_core::region::DRect::new(DVec2::ZERO, DVec2::new(1000.0, 500.0));
        let f = FlatView::framing(r, [200, 200], false);
        assert!((f.m_per_px - 5.25).abs() < 1e-9);
        let t = FlatView::framing(r, [200, 200], true);
        assert!((t.m_per_px - 3.0 * 5.25).abs() < 1e-9);
        assert_eq!(t.center, DVec2::new(500.0, 250.0));
    }

    #[test]
    fn feature_uniform_is_a_multiple_of_16() {
        assert_eq!(std::mem::size_of::<FeatureUniform>() % 16, 0);
        assert_eq!(
            std::mem::size_of::<FeatureUniform>(),
            64 + 21 * 16 + std::mem::size_of::<TopographicUniform>()
        );
    }

    #[test]
    fn scene_module_contains_every_entry_point() {
        for e in [
            "fn vs_main",
            "fn fs_main",
            "fn vs_flat",
            "fn fs_flat",
            "fn vs_water",
            "fn fs_water",
            "fn vs_point",
            "fn fs_point",
            "fn vs_line",
            "fn fs_line",
            "fn fs_line_hidden",
            "fn vs_mesh",
            "fn fs_mesh",
            "fn v2_finish",
            "fn v2_topographic",
        ] {
            assert!(SCENE_WGSL.contains(e), "{e}");
        }
    }

    #[test]
    fn scene_module_parses_and_validates() {
        let module = naga::front::wgsl::parse_str(SCENE_WGSL)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SCENE_WGSL)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(SCENE_WGSL)));
    }

    #[test]
    fn shader_mode_numbers_match_the_shaders() {
        for (m, name) in [
            (DisplayMode::HeightRamp, "MODE_HEIGHT"),
            (DisplayMode::LodWireframe, "MODE_WIRE"),
            (DisplayMode::Topographic, "MODE_TOPOGRAPHIC"),
        ] {
            let decl = format!("const {name}: u32 = {}u;", m.shader_id());
            assert!(SCENE_WGSL.contains(&decl), "{decl}");
        }
    }

    #[test]
    fn shader_land_table_matches_the_uniform() {
        let stops = crate::topographic::LAND_STOPS;
        for decl in [
            format!("const TOPO_LAND_STOPS: u32 = {stops}u;"),
            format!("land: array<vec4<f32>, {stops}>,"),
        ] {
            assert!(SCENE_WGSL.contains(&decl), "{decl}");
        }
    }
}
