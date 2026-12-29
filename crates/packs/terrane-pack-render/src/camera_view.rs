//! `render.camera_view`: a camera that renders the terrain to image files (plan 3.20).
//!
//! The node holds the camera, sun, light, air and image settings. Its `eval` passes `height` and
//! `color` through unchanged (Pointwise), so it can sit anywhere in a graph and every conformance
//! rule applies. The work happens in the action **Render** (`render`): it bakes the light of the
//! whole terrain with terrane-light's texture-space bake (as Light Bake, without tiles), runs the
//! CPU ray-marcher ([`terrane_light::camera_render::render`]: max-pyramid ray walk, water with
//! Fresnel and absorption, aerial perspective, height fog with optional light shafts, 1, 4 or 16
//! samples per pixel) and writes the passes into the chosen folder as 16-bit PNG and 32-bit
//! float EXR ([`crate::output`]). With a point set connected, the extra pass `points` shows
//! where the points stand ([`crate::points`]).
//!
//! The action reads its inputs at [`render_input_res`] pixels across the world (the app and
//! `terrane eval --action`): fewer for a small picture, which cannot show more. `terrane render`
//! chooses the resolution with `--res`.
//! **Use viewport sun** copies the 3D view's sun into the sun params.

use std::path::PathBuf;
use std::sync::Arc;

use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ActionResult, ConformanceCfg, Node, ParamEdit};
use terrane_core::params::{Cond, ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::spec::{
    ActionNeeds, ActionSpec, Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec,
};
use terrane_light::bake::{BakeInputs, DEFAULT_ALBEDO, bake};
use terrane_light::camera_render::{
    MAX_IMAGE_PX, RenderSettings, Samples, Scene, WaterLook, render,
};
use terrane_light::fog::{DEFAULT_MARCH_STEPS, HeightFog};
use terrane_light::passes::{Pass, PassSet};
use terrane_light::sky::Atmosphere;
use terrane_light::sun_pos::SunDir;

use crate::camera::{CAMERA_PARAMS, Orbit, Projector};
use crate::common::{SUN_PARAMS, channel0, number, on_region};
use crate::light::{LIGHT_PARAMS, LightSettings};
use crate::output::{FORMATS, Formats, Image, Look, write_images};
use crate::points::points_pass;

/// Id of the action "Render".
pub const RENDER: &str = "render";
/// Id of the action "Use viewport sun".
pub const USE_VIEWPORT_SUN: &str = "use_viewport_sun";
/// Pixels across the world at which the Render action reads its inputs for a large picture (2048
/// gives 8 m pixels on the default 16 km world).
pub const RENDER_INPUT_RES: u32 = 2048;
/// The same for a picture of at most [`SMALL_IMAGE_PX`]: a quarter of the terrain pixels, so a
/// quarter of the memory.
pub const SMALL_INPUT_RES: u32 = 1024;
/// Longest side of a small picture, in pixels (1280 x 720 is small, 1920 x 1080 is not).
pub const SMALL_IMAGE_PX: u32 = 1280;
/// File name stem of the rendered images (`render_beauty.png`, ...).
pub const FILE_STEM: &str = "render";
/// Single-scattering albedo of the fog (a bright, slightly blue-free grey: water droplets scatter
/// almost all light they meet; Bohren and Huffman, 1983).
pub const FOG_ALBEDO: [f32; 3] = [0.95, 0.95, 0.95];
/// Name of the extra pass of a connected point set.
pub const POINTS_PASS: &str = "points";

/// Group of the air params in the inspector.
const AIR_GROUP: &str = "Air";
/// Group of the image params in the inspector.
const IMAGE_GROUP: &str = "Image";

/// Options of "Samples".
pub const SAMPLES: &[(&str, &str)] = &[("one", "1"), ("four", "4"), ("sixteen", "16")];
/// Options of "Passes".
pub const PASS_SETS: &[(&str, &str)] = &[("beauty", "Beauty Only"), ("all", "All Passes")];

const FOG_ON: Cond = Cond::Greater {
    param: "fog",
    value: 0.0,
};

static PARAMS: &[ParamSpec] = &[
    CAMERA_PARAMS[0],
    CAMERA_PARAMS[1],
    CAMERA_PARAMS[2],
    CAMERA_PARAMS[3],
    CAMERA_PARAMS[4],
    CAMERA_PARAMS[5],
    CAMERA_PARAMS[6],
    CAMERA_PARAMS[7],
    SUN_PARAMS[0],
    SUN_PARAMS[1],
    SUN_PARAMS[2],
    SUN_PARAMS[3],
    SUN_PARAMS[4],
    SUN_PARAMS[5],
    SUN_PARAMS[6],
    LIGHT_PARAMS[0],
    LIGHT_PARAMS[1],
    LIGHT_PARAMS[2],
    number("haze", "Haze", (0.0, 50.0), (0.0, 8.0), 1.0, Unit::None)
        .group(AIR_GROUP)
        .help("Thickness of the air that makes far terrain pale and blue. 1 is real air; larger values give a small terrain the haze of a large one. 0 turns it off."),
    number("fog", "Fog", (0.0, 20.0), (0.0, 2.0), 0.0, Unit::None)
        .group(AIR_GROUP)
        .help("Density of the ground fog at the fog height, per kilometre of view. 0 is no fog."),
    number(
        "fog_height",
        "Fog Height",
        (-10_000.0, 10_000.0),
        (0.0, 1000.0),
        0.0,
        Unit::Metres,
    )
    .visible_when(FOG_ON)
    .group(AIR_GROUP)
    .help("Height above the lowest point of the terrain where the fog has the density set above, in metres."),
    number(
        "fog_thickness",
        "Fog Thickness",
        (1.0, 10_000.0),
        (20.0, 1000.0),
        150.0,
        Unit::Metres,
    )
    .visible_when(FOG_ON)
    .group(AIR_GROUP)
    .help("Height over which the fog thins out, in metres. Small values give a flat layer in the valleys."),
    ParamSpec::new("light_shafts", "Light Shafts", ParamKind::Bool { default: false })
        .visible_when(FOG_ON)
        .group(AIR_GROUP)
        .help("Lets the terrain cast shadows into the fog (rays of light). Slower."),
    ParamSpec::new(
        "width",
        "Width",
        ParamKind::Int {
            min: 16,
            max: MAX_IMAGE_PX as i64,
            default: 1920,
        },
    )
    .group(IMAGE_GROUP)
    .help("Width of the picture in pixels."),
    ParamSpec::new(
        "height",
        "Height",
        ParamKind::Int {
            min: 16,
            max: MAX_IMAGE_PX as i64,
            default: 1080,
        },
    )
    .group(IMAGE_GROUP)
    .help("Height of the picture in pixels."),
    ParamSpec::new(
        "samples",
        "Samples",
        ParamKind::Enum {
            options: SAMPLES,
            default: "four",
        },
    )
    .group(IMAGE_GROUP)
    .help("Rays per pixel. More rays give smoother edges and take longer."),
    number("exposure", "Exposure", (-10.0, 10.0), (-3.0, 3.0), 0.0, Unit::None)
        .group(IMAGE_GROUP)
        .help("Brightness of the PNG pictures in stops: +1 is twice as bright. The EXR files keep the light as rendered."),
    ParamSpec::new(
        "passes",
        "Passes",
        ParamKind::Enum {
            options: PASS_SETS,
            default: "beauty",
        },
    )
    .group(IMAGE_GROUP)
    .help("Beauty Only writes the finished picture. All Passes also writes albedo, direct, sky, bounce, shadow, occlusion, fog, depth, normal, water and, with points connected, points."),
    ParamSpec::new(
        "format",
        "Format",
        ParamKind::Enum {
            options: FORMATS,
            default: "png_exr",
        },
    )
    .group(IMAGE_GROUP)
    .help("PNG 16-bit pictures for viewing, EXR files with the exact values, or both."),
];

static ACTIONS: &[ActionSpec] = &[
    ActionSpec {
        id: RENDER,
        label: "Render",
        help: "Renders the picture this camera sees and writes it, with the chosen passes, into a folder you choose.",
        needs: ActionNeeds {
            inputs_res: Some(RENDER_INPUT_RES),
            viewport: true,
            out_dir: true,
        },
    },
    ActionSpec {
        id: USE_VIEWPORT_SUN,
        label: "Use viewport sun",
        help: "Copies the sun direction of the 3D view into this node.",
        needs: ActionNeeds {
            inputs_res: None,
            viewport: true,
            out_dir: false,
        },
    },
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "A camera that renders the terrain to pictures: sun and sky light with shadows, water, haze and fog. Height and Color pass through unchanged; run Render to write the picture and its passes as PNG and EXR files.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
        InputSpec::new("water", "Water depth", PortKind::Height)
            .optional()
            .combine(Combine::Max),
        InputSpec::new("points", "Points", PortKind::Points).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("color", "Color", PortKind::Color),
    ],
    actions: ACTIONS,
    locality: Locality::Pointwise,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 2.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("render.camera_view", "Camera View", "render")
};

/// The Camera View node.
pub struct CameraView;

impl Node for CameraView {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let height = pass_through(ctx, "height", r)?
            .ok_or_else(|| NodeError::MissingInput("height".into()))?;
        ctx.set("height", height);
        if ctx.wants("color") {
            let color = match pass_through(ctx, "color", r)? {
                Some(c) => c,
                None => Arc::new(default_color(r)),
            };
            ctx.set("color", color);
        }
        Ok(())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        ctx.cancelled()?;
        match id {
            RENDER => run_render(ctx),
            USE_VIEWPORT_SUN => viewport_sun(ctx),
            _ => Err(NodeError::Contract(format!("unknown action `{id}`"))),
        }
    }

    fn action_inputs_res(&self, id: &str, p: &Params) -> Option<u32> {
        if id != RENDER {
            return SPEC.action(id)?.needs.inputs_res;
        }
        // a size that is not valid fails in the action, with its message
        let side = |k| image_side(p, k).unwrap_or(MAX_IMAGE_PX);
        Some(render_input_res(side("width"), side("height")))
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg::for_locality(Locality::Pointwise)
    }
}

/// The input field `id` on exactly `r` (shared when it already is).
fn pass_through(
    ctx: &EvalCtx,
    id: &str,
    r: terrane_core::region::Region,
) -> Result<Option<Arc<Field>>, NodeError> {
    let Some(f) = ctx.fields(id).first() else {
        return Ok(None);
    };
    if f.region == r {
        return Ok(Some(f.clone()));
    }
    Ok(Some(Arc::new(f.crop(&r)?)))
}

/// The colour without a colour input: the bake's default albedo, opaque.
fn default_color(r: terrane_core::region::Region) -> Field {
    crate::common::opaque(Field::filled(FieldKind::Color, r, DEFAULT_ALBEDO))
}

/// All settings of one render.
#[derive(Clone, Debug)]
pub struct RenderJob {
    pub orbit: Orbit,
    pub light: LightSettings,
    pub haze: f64,
    pub fog_per_km: f64,
    pub fog_height_m: f64,
    pub fog_thickness_m: f64,
    pub light_shafts: bool,
    pub width: u32,
    pub height: u32,
    pub samples: Samples,
    pub exposure_ev: f32,
    pub all_passes: bool,
    pub formats: Formats,
}

impl RenderJob {
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        let samples = match p.choice("samples")? {
            "one" => Samples::One,
            "four" => Samples::Four,
            "sixteen" => Samples::Sixteen,
            o => return Err(NodeError::bad_param("samples", format!("unknown `{o}`"))),
        };
        let all_passes = match p.choice("passes")? {
            "beauty" => false,
            "all" => true,
            o => return Err(NodeError::bad_param("passes", format!("unknown `{o}`"))),
        };
        Ok(RenderJob {
            orbit: Orbit::read(p)?,
            light: LightSettings::read(p)?,
            haze: p.float("haze")?,
            fog_per_km: p.float("fog")?,
            fog_height_m: p.float("fog_height")?,
            fog_thickness_m: p.float("fog_thickness")?,
            light_shafts: p.bool("light_shafts")?,
            width: image_side(p, "width")?,
            height: image_side(p, "height")?,
            samples,
            exposure_ev: p.float32("exposure")?,
            all_passes,
            formats: Formats::from_id(p.choice("format")?)?,
        })
    }

    /// The passes the ray-marcher computes (depth too when points are drawn).
    pub fn passes(&self, with_points: bool) -> Vec<Pass> {
        let mut v = if self.all_passes {
            Pass::ALL.to_vec()
        } else {
            vec![Pass::Beauty]
        };
        if with_points && !v.contains(&Pass::Depth) {
            v.push(Pass::Depth);
        }
        v
    }

    /// The ray-marcher's settings for a terrain whose heights span `lo ... hi`.
    pub fn render_settings(
        &self,
        camera: terrane_light::camera_render::Camera,
        with_points: bool,
        lowest_m: f64,
    ) -> RenderSettings {
        let fog = (self.fog_per_km > 0.0).then(|| HeightFog {
            density_per_m: self.fog_per_km / 1000.0,
            base_height_m: lowest_m + self.fog_height_m,
            falloff_m: self.fog_thickness_m,
            albedo: FOG_ALBEDO,
        });
        RenderSettings {
            camera,
            width: self.width,
            height: self.height,
            samples: self.samples,
            passes: self.passes(with_points),
            atmosphere: (self.haze > 0.0).then(Atmosphere::default),
            aerial_scale: self.haze,
            fog_steps: (fog.is_some() && self.light_shafts).then_some(DEFAULT_MARCH_STEPS),
            fog,
            water: WaterLook::default(),
        }
    }
}

/// Pixels across the world at which a picture of `width` x `height` pixels reads its inputs.
pub fn render_input_res(width: u32, height: u32) -> u32 {
    if width.max(height) <= SMALL_IMAGE_PX {
        SMALL_INPUT_RES
    } else {
        RENDER_INPUT_RES
    }
}

/// An image side param as a pixel count.
fn image_side(p: &Params, id: &str) -> Result<u32, NodeError> {
    let v = p.int(id)?;
    u32::try_from(v)
        .ok()
        .filter(|v| (1..=MAX_IMAGE_PX).contains(v))
        .ok_or_else(|| NodeError::bad_param(id, format!("must be 1 ... {MAX_IMAGE_PX} pixels")))
}

/// The inputs of a render, on the height's region.
struct RenderInputs {
    height: Field,
    albedo: Option<Field>,
    water: Option<Field>,
    points: Option<terrane_core::points::PointSet>,
}

impl RenderInputs {
    fn read(ctx: &ActionCtx) -> Result<Self, NodeError> {
        let h = ctx
            .field("height")
            .ok_or_else(|| NodeError::MissingInput("height".into()))?;
        let height = channel0(h).into_owned();
        let r = height.region;
        let albedo = match ctx.field("color") {
            Some(c) => Some(on_region(c, &r)?.into_owned()),
            None => None,
        };
        let water = match ctx.field("water") {
            Some(w) => Some(channel0(on_region(w, &r)?.as_ref()).into_owned()),
            None => None,
        };
        Ok(RenderInputs {
            height,
            albedo,
            water,
            points: ctx.points("points").cloned(),
        })
    }
}

/// The action "Render": bake, ray-march, write the files.
fn run_render(ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
    let dir = ctx
        .out_dir
        .clone()
        .ok_or_else(|| NodeError::Failed("no output folder chosen".into()))?;
    let job = RenderJob::read(ctx.p())?;
    let inputs = RenderInputs::read(ctx)?;
    let view = match (ctx.view.camera_pos, ctx.view.camera_target) {
        (Some(e), Some(t)) => Some((e, t)),
        _ => None,
    };
    let cancel = ctx.cancel_handle();
    let (images, stats) = render_images(&job, &inputs, view, ctx.quality(), cancel.as_deref())?;
    ctx.cancelled()?;
    let files = write_named(&dir, &images, &job)?;
    ctx.stat("files", files.len() as f64);
    ctx.stat("bake_seconds", stats.bake_s);
    ctx.stat("render_seconds", stats.render_s);
    let first = files
        .into_iter()
        .next()
        .ok_or_else(|| NodeError::Failed("the render wrote no file".into()))?;
    Ok(ActionResult::FileWritten(first))
}

/// A rendered image: file name part, values and PNG encoding.
type NamedImage = (String, Field, Look);

/// Seconds spent in the two stages.
struct Timing {
    bake_s: f64,
    render_s: f64,
}

/// The rendered passes (plus the points pass) of a job.
fn render_images(
    job: &RenderJob,
    inputs: &RenderInputs,
    view: Option<([f64; 3], [f64; 3])>,
    quality: terrane_core::ctx::Quality,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<(Vec<NamedImage>, Timing), NodeError> {
    let h = &inputs.height;
    let t0 = std::time::Instant::now();
    let settings = job.light.bake_settings(quality, h.region.px, None)?;
    let light = job.light.sky_light(1.0);
    let baked = bake(
        &BakeInputs {
            height: h,
            albedo: inputs.albedo.as_ref(),
            coarse_heights: None,
            coarse_shadow: None,
            light: &light,
        },
        h.region,
        &settings,
        cancel,
    )?;
    let bake_s = t0.elapsed().as_secs_f64();
    let camera = job.orbit.camera(h, view);
    let with_points = job.all_passes && inputs.points.as_ref().is_some_and(|p| !p.is_empty());
    let lowest = h.min_max(0).map_or(0.0, |(lo, _)| lo as f64);
    let rs = job.render_settings(camera, with_points, lowest);
    let t1 = std::time::Instant::now();
    let set = render(
        &Scene {
            height: h,
            albedo: inputs.albedo.as_ref(),
            light: &baked,
            sky: &light,
            water_depth: inputs.water.as_ref(),
        },
        &rs,
        cancel,
    )?;
    let render_s = t1.elapsed().as_secs_f64();
    let mut images = pass_images(&set, job);
    if let (true, Some(points), Some(depth)) =
        (with_points, inputs.points.as_ref(), set.get(Pass::Depth))
    {
        let pr = Projector::new(&camera, job.width, job.height);
        images.push((
            POINTS_PASS.to_string(),
            points_pass(points, &pr, depth),
            Look::Data,
        ));
    }
    Ok((images, Timing { bake_s, render_s }))
}

/// The images of the requested passes (a depth pass computed only for the points is left out).
fn pass_images(set: &PassSet, job: &RenderJob) -> Vec<NamedImage> {
    set.iter()
        .filter(|(p, _)| job.all_passes || *p == Pass::Beauty)
        .map(|(p, f)| {
            (
                p.name().to_string(),
                f.clone(),
                Look::of_pass(p, job.exposure_ev),
            )
        })
        .collect()
}

fn write_named(
    dir: &std::path::Path,
    images: &[NamedImage],
    job: &RenderJob,
) -> Result<Vec<PathBuf>, NodeError> {
    let list: Vec<Image> = images
        .iter()
        .map(|(name, field, look)| Image {
            name,
            field,
            look: *look,
        })
        .collect();
    write_images(dir, FILE_STEM, &list, job.formats)
}

/// The action "Use viewport sun".
fn viewport_sun(ctx: &ActionCtx) -> Result<ActionResult, NodeError> {
    let v = ctx.view;
    if !(v.sun_azimuth_deg.is_finite() && v.sun_elevation_deg.is_finite()) {
        return Err(NodeError::bad_param("sun", "the viewport sun is not set"));
    }
    let sun = SunDir::new(v.sun_azimuth_deg as f64, v.sun_elevation_deg as f64);
    Ok(ActionResult::ParamEdits(vec![
        ParamEdit {
            param: "sun_from".into(),
            value: ParamValue::Enum("direction".into()),
        },
        ParamEdit {
            param: "azimuth".into(),
            value: ParamValue::Angle(sun.azimuth_deg),
        },
        ParamEdit {
            param: "elevation".into(),
            value: ParamValue::Float(sun.elevation_deg.clamp(-10.0, 90.0)),
        },
    ]))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::{MemBackend, ViewInfo};
    use terrane_core::points::{Point, PointSet};
    use terrane_core::region::Region;

    fn defaults() -> Params {
        Params::normalize(PARAMS, &Params::new()).unwrap()
    }

    /// A small hill with a lake around its foot on a 64 x 64 grid of 20 m.
    fn hill(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (dx, dy) = (x as f32 - 32.0, y as f32 - 30.0);
            300.0 * terrane_core::ops::fmath::exp(-(dx * dx + dy * dy) / 200.0) + 10.0
        })
    }

    fn small(p: Params) -> Params {
        p.with("width", ParamValue::Int(48))
            .with("height", ParamValue::Int(32))
            .with("samples", ParamValue::Enum("one".into()))
    }

    #[test]
    fn a_small_picture_reads_fewer_terrain_pixels() {
        assert_eq!(render_input_res(1280, 720), 1024);
        assert_eq!(render_input_res(720, 1281), 2048);
        let mut p = Params::default();
        let at = |p: &Params| CameraView.action_inputs_res(RENDER, p);
        assert_eq!(at(&p), Some(2048), "the default is 1920 x 1080");
        p.set("width", ParamValue::Int(1280));
        p.set("height", ParamValue::Int(720));
        assert_eq!(at(&p), Some(1024));
        assert_eq!(CameraView.action_inputs_res(USE_VIEWPORT_SUN, &p), None);
    }

    #[test]
    fn eval_passes_height_and_colour_through() {
        let r = Region::on_grid(20.0, 2, -3, 16, 8);
        let h = hill(r);
        let mut b = MemBackend::new(&SPEC, r).input("height", h.clone());
        b.run(&CameraView).unwrap();
        assert_eq!(b.output_field("height").unwrap().data(), h.data());
        let c = b.output_field("color").unwrap();
        assert_eq!(c.get(3, 3, 0), Some(DEFAULT_ALBEDO));
        assert_eq!(c.get(3, 3, 3), Some(1.0));
        let col = Field::filled(FieldKind::Color, r, 0.7);
        let mut b = MemBackend::new(&SPEC, r)
            .input("height", h)
            .input("color", col.clone());
        b.run(&CameraView).unwrap();
        assert_eq!(b.output_field("color").unwrap().data(), col.data());
    }

    #[test]
    fn render_writes_every_pass_as_png_and_exr() {
        let dir = tempfile::tempdir().unwrap();
        let r = Region::on_grid(20.0, 0, 0, 64, 64);
        let h = hill(r);
        let water = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            (12.0 - h.get(x, y, 0).unwrap()).max(0.0) + if x < 8 { 5.0 } else { 0.0 }
        });
        let mut pts = PointSet::default();
        let mut p0 = Point::at([640.0, 600.0]);
        p0.z = h.get(32, 30, 0).unwrap();
        p0.scale = 20.0;
        pts.push(p0);
        let p = small(defaults()).with("passes", ParamValue::Enum("all".into()));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", h)
            .input("water", water)
            .input("points", pts);
        let res = b
            .run_action(
                &CameraView,
                RENDER,
                ViewInfo::default(),
                Some(dir.path().to_path_buf()),
            )
            .unwrap();
        let ActionResult::FileWritten(first) = res else {
            panic!("not FileWritten")
        };
        assert!(first.ends_with("render_beauty.png"), "{first:?}");
        let mut names: Vec<String> = Pass::ALL.iter().map(|p| p.name().to_string()).collect();
        names.push(POINTS_PASS.into());
        for n in &names {
            for ext in ["png", "exr"] {
                let path = dir.path().join(format!("render_{n}.{ext}"));
                let im = terrane_core::io::image_in::read_image(&path).unwrap();
                assert_eq!((im.w, im.h), (48, 32), "{n}.{ext}");
                assert!(im.data.iter().all(|v| !v.is_nan()), "{n}.{ext}");
            }
        }
        let beauty = terrane_core::io::image_in::read_image(&first).unwrap();
        let mean = beauty.data.iter().sum::<f32>() / beauty.data.len() as f32;
        assert!(mean > 0.05 && mean < 0.95, "{mean}");
        let points =
            terrane_core::io::image_in::read_image(&dir.path().join("render_points.exr")).unwrap();
        assert!(points.data.contains(&1.0));
    }

    #[test]
    fn beauty_only_and_formats() {
        let dir = tempfile::tempdir().unwrap();
        let r = Region::on_grid(20.0, 0, 0, 32, 32);
        let p = small(defaults())
            .with("format", ParamValue::Enum("exr".into()))
            .with("fog", ParamValue::Float(1.0))
            .with("light_shafts", ParamValue::Bool(true))
            .with("projection", ParamValue::Enum("orthographic".into()));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", hill(r));
        b.run_action(
            &CameraView,
            RENDER,
            ViewInfo::default(),
            Some(dir.path().to_path_buf()),
        )
        .unwrap();
        let files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(files, vec!["render_beauty.exr".to_string()]);
        // Without a folder the render is refused.
        assert!(
            b.run_action(&CameraView, RENDER, ViewInfo::default(), None)
                .is_err()
        );
        assert!(
            b.run_action(&CameraView, "x", ViewInfo::default(), None)
                .is_err()
        );
    }

    #[test]
    fn use_viewport_sun_sets_the_direction() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let mut b = MemBackend::new(&SPEC, r);
        let view = ViewInfo {
            sun_azimuth_deg: 120.0,
            sun_elevation_deg: 95.0,
            ..ViewInfo::default()
        };
        let res = b
            .run_action(&CameraView, USE_VIEWPORT_SUN, view, None)
            .unwrap();
        let ActionResult::ParamEdits(e) = res else {
            panic!("not ParamEdits")
        };
        assert_eq!(e[1].value, ParamValue::Angle(120.0));
        assert_eq!(e[2].value, ParamValue::Float(90.0));
    }

    #[test]
    fn job_settings() {
        let p = defaults();
        let job = RenderJob::read(&p).unwrap();
        assert_eq!((job.width, job.height), (1920, 1080));
        assert_eq!(job.passes(false), vec![Pass::Beauty]);
        assert_eq!(job.passes(true), vec![Pass::Beauty, Pass::Depth]);
        let r = Region::on_grid(10.0, 0, 0, 8, 8);
        let cam = job.orbit.camera(&hill(r), None);
        let rs = job.render_settings(cam, false, 5.0);
        assert!(rs.fog.is_none() && rs.fog_steps.is_none() && rs.atmosphere.is_some());
        let fog = RenderJob::read(&p.clone().with("fog", ParamValue::Float(2.0))).unwrap();
        let rs = fog.render_settings(cam, false, 5.0);
        let f = rs.fog.unwrap();
        assert_eq!((f.density_per_m, f.base_height_m), (0.002, 5.0));
        let bad = p.with("samples", ParamValue::Enum("x".into()));
        assert!(RenderJob::read(&bad).is_err());
    }
}
