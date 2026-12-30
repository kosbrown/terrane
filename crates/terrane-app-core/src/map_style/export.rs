//! "Export color image": the colour Output as one image file, seen from the top, one pixel per
//! world pixel (design part A.4 and D.1). The colour that is wired into the colour Output is
//! evaluated on the whole world at the chosen size and the final quality on a worker thread and
//! written atomically: PNG and WebP as 8-bit sRGB, EXR as linear half floats. The world-wide
//! simulations (water, flow) solve at the context resolution of the built-in build profile of
//! that size ([`context_res_for`]), so the export needs the memory of that build. Waves need about 20 bytes per pixel more. The
//! command line does the same with `terrane eval <file> --node <Output> --res <size> --out
//! <file>` (which solves at a context resolution of 4096).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use terrane_core::build::profile::MIN_CONTEXT_RES;
use terrane_core::ctx::Quality;
use terrane_core::eval::budget::BudgetGuard;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, DEFAULT_CONTEXT_RES, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeId, PortRef};
use terrane_core::io::image_out::{ExrPrecision, FieldEncoding, encode_field};
use terrane_core::project::resources::write_atomic;

use super::relief;
use super::water_look::{
    DRY, LAVA_BYTES_PER_PX, LavaPixels, PAINT_BYTES_PER_PX, WaterMaps, WaterSources, paint,
};
use crate::generate::{HeightJob, evaluate_field, spawn_job};
use crate::import::{OUTPUT_TYPE, writes};
use crate::panel::PanelId;

/// Panel id of the export controller (the sidebar crate's `ExportColorPanel`); the dispatcher
/// forwards `file.export`, `file.export_color_image` and `file.export_color_image_to` to it.
pub const EXPORT_PANEL: PanelId = PanelId("export_color");

/// Title of the sheet (the File menu item adds "...").
pub const TITLE: &str = "Export color image";
/// The image widths the sheet offers, in pixels.
pub const SIZES_PX: [u32; 4] = [1024, 2048, 4096, 8192];
/// The width of a new sheet: the size of the reference pictures, rounded up to a power of two.
pub const DEFAULT_SIZE_PX: u32 = 2048;
/// Why the command cannot run in a document without a colour Output with a wire.
pub const NO_COLOUR_OUTPUT: &str = "There is no color output to export. Apply a map style first.";

/// The file format of the image.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImageFormat {
    /// 8-bit sRGB PNG.
    #[default]
    Png,
    /// Lossless 8-bit sRGB WebP.
    WebP,
    /// Linear half-float EXR (for more editing after the export).
    Exr,
}

impl ImageFormat {
    /// Every format, in the sheet's order.
    pub const ALL: [ImageFormat; 3] = [ImageFormat::Png, ImageFormat::WebP, ImageFormat::Exr];

    /// The id of scripts.
    pub const fn id(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::WebP => "webp",
            ImageFormat::Exr => "exr",
        }
    }

    /// The label of the sheet's segmented control.
    pub const fn label(self) -> &'static str {
        match self {
            ImageFormat::Png => "PNG",
            ImageFormat::WebP => "WebP",
            ImageFormat::Exr => "EXR",
        }
    }

    /// The file name extension.
    pub const fn extension(self) -> &'static str {
        self.id()
    }

    /// The format of an id, or of a file name extension (any letter case).
    pub fn parse(id: &str) -> Option<ImageFormat> {
        let id = id.to_ascii_lowercase();
        Self::ALL.into_iter().find(|f| f.id() == id)
    }

    /// The format a path's extension names.
    pub fn of_path(path: &Path) -> Option<ImageFormat> {
        Self::parse(path.extension()?.to_str()?)
    }

    fn encoding(self) -> FieldEncoding {
        match self {
            // ordered dither hides the 8-bit steps in smooth sea gradients
            ImageFormat::Png => FieldEncoding::PngRgba8 { dither: true },
            ImageFormat::WebP => FieldEncoding::WebP { dither: true },
            ImageFormat::Exr => FieldEncoding::Exr {
                precision: ExrPrecision::F16,
            },
        }
    }
}

/// What to export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportSettings {
    /// Pixels across the world's width (the depth follows the world's shape).
    pub size_px: u32,
    pub format: ImageFormat,
    /// Shade the mountains ([`relief`]). A colour that already has a finished look stays as it
    /// is.
    pub relief: bool,
    /// Draw waves and foam on the water ([`super::water_look`]). A colour that already has a
    /// finished look, or that has no water, stays as it is.
    pub waves: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            size_px: DEFAULT_SIZE_PX,
            format: ImageFormat::Png,
            relief: true,
            waves: true,
        }
    }
}

impl ExportSettings {
    /// The settings with the size limited to the sheet's sizes (8 to the largest).
    pub fn clamped(self) -> Self {
        Self {
            size_px: self.size_px.clamp(8, SIZES_PX[SIZES_PX.len() - 1]),
            ..self
        }
    }
}

/// What [`export_color_image`] wrote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportedImage {
    pub path: PathBuf,
    pub size_px: [u32; 2],
    pub format: ImageFormat,
    /// The image has the relief shade.
    pub relief: bool,
    /// The image has waves and foam on its water.
    pub waves: bool,
}

/// The colour that the export writes: what is wired into the colour Output `preferred` (when it
/// is one), else into the first colour Output with a wire.
pub fn colour_source(g: &GraphDoc, preferred: Option<NodeId>) -> Option<PortRef> {
    let source_of = |out: NodeId| {
        let is_colour_output = g
            .nodes
            .get(&out)
            .is_some_and(|n| n.type_id == OUTPUT_TYPE && writes(n, "color"));
        if !is_colour_output {
            return None;
        }
        g.edges
            .iter()
            .find(|e| e.to.node == out && e.to.port == "color")
            .map(|e| e.from.clone())
    };
    preferred
        .and_then(source_of)
        .or_else(|| g.nodes.keys().find_map(|n| source_of(*n)))
}

/// The context resolution of an export `size_px` wide: that of the built-in build profile of
/// the same size (Draft 1K 1024, Preview 4K 2048, Final 8K 4096): the size itself up to 2048,
/// half the size above, at most [`DEFAULT_CONTEXT_RES`].
pub fn context_res_for(size_px: u32) -> u32 {
    let half_above = if size_px > 2048 { size_px / 2 } else { size_px };
    half_above.clamp(MIN_CONTEXT_RES, DEFAULT_CONTEXT_RES)
}

/// The default file name: the document's name and "color" ("Island-color.png").
pub fn default_name(document: &str, format: ImageFormat) -> String {
    let stem: String = document
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let stem = stem.trim_matches('-');
    let stem = if stem.is_empty() { "terrain" } else { stem };
    format!("{stem}-color.{}", format.extension())
}

/// `path` with the extension of `format` when it has none, or another one.
pub fn with_extension(path: &Path, format: ImageFormat) -> PathBuf {
    match ImageFormat::of_path(path) {
        Some(f) if f == format => path.to_path_buf(),
        _ => path.with_extension(format.extension()),
    }
}

/// Write the colour `source` of `snap` as an image at `path` on a worker thread, at the final
/// quality. `height` shades it when the settings ask for the relief ([`relief::height_for`]).
/// `water` gets waves and foam when the settings ask for them
/// ([`super::water_look::sources_for`]); they are painted over the shaded image, so the
/// document does not change.
#[allow(clippy::too_many_arguments)]
pub fn export_color_image(
    engine: &Arc<Engine>,
    snap: GraphSnapshot,
    source: PortRef,
    height: Option<PortRef>,
    water: Option<WaterSources>,
    mut opts: EvalOpts,
    settings: ExportSettings,
    path: &Path,
) -> Result<HeightJob<ExportedImage>, String> {
    let settings = settings.clamped();
    opts.quality = Quality::Final;
    opts.context_res = context_res_for(settings.size_px);
    let path = with_extension(path, settings.format);
    let height = height.filter(|_| settings.relief);
    let water = water.filter(|_| settings.waves);
    let engine = engine.clone();
    spawn_job(move |token| {
        let region = opts.world.grid_region(settings.size_px);
        let pixels = u64::from(region.w) * u64::from(region.h);
        // the water first: only its maps and the lava stay while the colour is evaluated
        let maps = match water {
            Some(w) => {
                let bytes = MAPS_BYTES_PER_PX + MASK_BYTES_PER_PX * w.lava.len() as u64;
                let memory = reserve(&engine, pixels * bytes);
                let maps = water_maps(&engine, &snap, &w, settings.size_px, &opts, token)?;
                Some((maps, memory))
            }
            None => None,
        };
        // Water Bodies can find no water: then there is nothing to paint
        let maps = maps.filter(|((m, _), _)| m.kind.iter().any(|&k| k != DRY));
        // from here on `snap` and `source` are what the image shows: with the relief that is
        // the end of the added nodes, not the colour of the document
        let (snap, source) = match &height {
            Some(h) => with_relief(&engine, &snap, &source, h, settings.size_px, &opts, token)?,
            None => (snap, source),
        };
        let mut f = evaluate_field(&engine, &snap, &source, settings.size_px, &opts, token)?;
        let waves = maps.is_some();
        // the charge for the image, once the cache does not have it
        let _image = if let Some(((maps, lava), _memory)) = maps {
            forget(&engine, &snap, &source, settings.size_px, &opts)?;
            let image = reserve(&engine, f.bytes());
            let _work = reserve(&engine, pixels * PAINT_BYTES_PER_PX);
            // the pixels with lava as they are without waves
            let masks: Vec<&Field> = lava.iter().map(Arc::as_ref).collect();
            let before = LavaPixels::of(&f, &masks);
            let _before = reserve(&engine, before.len() as u64 * LAVA_BYTES_PER_PX);
            let colour = Arc::make_mut(&mut f);
            let mut work = || {
                paint(colour, &maps, token);
                before.put_back(colour);
            };
            match opts.threads {
                Some(n) => engine.pool_for(n).map_err(|e| e.to_string())?.install(work),
                None => work(),
            }
            Some(image)
        } else {
            None
        };
        if token.is_cancelled() {
            return Err("the export was cancelled".to_string());
        }
        let bytes = encode_field(&f, settings.format.encoding()).map_err(|e| e.to_string())?;
        write_atomic(&path, &bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(ExportedImage {
            path,
            size_px: [f.w(), f.h()],
            format: settings.format,
            relief: height.is_some(),
            waves,
        })
    })
}

/// `snap` with the nodes of the relief added, and the shaded colour. The exaggeration comes from
/// a small picture of `height`.
fn with_relief(
    engine: &Engine,
    snap: &GraphSnapshot,
    source: &PortRef,
    height: &PortRef,
    res: u32,
    opts: &EvalOpts,
    token: &CancelToken,
) -> Result<(GraphSnapshot, PortRef), String> {
    let px = relief::MEASURE_PX.min(res);
    let small = evaluate_field(engine, snap, height, px, opts, token)?;
    let k = relief::exaggeration(&small, opts.world.sea_level);
    let mut g = snap.doc().clone();
    let shaded = relief::add_relief(&mut g, engine.registry(), source, height, &opts.world, k)?;
    Ok((GraphSnapshot::new(g, snap.revision()), shaded))
}

/// Bytes per pixel of [`WaterMaps`].
const MAPS_BYTES_PER_PX: u64 = 5;
/// Bytes per pixel of a mask.
const MASK_BYTES_PER_PX: u64 = 4;

/// Charge `bytes` of the export's own memory to the engine's budget, so that the engine gives
/// that much of its cache back. The export runs even when they do not fit.
fn reserve(engine: &Engine, bytes: u64) -> BudgetGuard {
    engine.cache().make_room(bytes);
    engine.budget().force_guard(bytes)
}

/// Take the field `target` out of the engine's cache. The export then paints over the only
/// copy, and does not need the memory of a second one (1 GB at 8192 pixels).
fn forget(
    engine: &Engine,
    snap: &GraphSnapshot,
    target: &PortRef,
    res: u32,
    opts: &EvalOpts,
) -> Result<(), String> {
    let plan = engine
        .plan(snap, target, opts.world.grid_region(res), opts)
        .map_err(|e| e.to_string())?;
    engine.cache().remove(&plan.steps[plan.target].key);
    Ok(())
}

/// The water of `sources` on the pixels of the image, and the lava that stays over it.
fn water_maps(
    engine: &Engine,
    snap: &GraphSnapshot,
    sources: &WaterSources,
    res: u32,
    opts: &EvalOpts,
    token: &CancelToken,
) -> Result<(WaterMaps, Vec<Arc<Field>>), String> {
    let of = |port: &PortRef| evaluate_field(engine, snap, port, res, opts, token);
    let field = |node: NodeId, port: &str| of(&PortRef::new(node, port));
    let depth = field(sources.bodies, "water_depth")?;
    let kind = field(sources.bodies, "water_type")?;
    let streams = field(sources.bodies, "streams")?;
    let channels = sources
        .channels
        .iter()
        .map(|&n| field(n, "water"))
        .collect::<Result<Vec<_>, _>>()?;
    let channels: Vec<&Field> = channels.iter().map(Arc::as_ref).collect();
    let maps = WaterMaps::from_fields(&depth, &kind, &streams, &channels)?;
    let lava = sources.lava.iter().map(of).collect::<Result<_, _>>()?;
    Ok((maps, lava))
}

#[cfg(test)]
mod tests {
    use super::super::height_end;
    use super::super::tests::registry;
    use super::super::water_look::{RIVER, sources_for};
    use super::*;
    use crate::import::output_node;
    use terrane_core::eval::budget::Budget;
    use terrane_core::graph::{Edge, NodeDoc};
    use terrane_core::params::ParamValue;
    use terrane_core::project::format::Project;

    /// The engine and the example project of a river valley (it has a River Channel).
    fn river_valley() -> (Engine, Project, EvalOpts) {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/templates/river-valley.terrane"
        );
        let project = Project::load(Path::new(path)).expect("template").project;
        let opts = EvalOpts {
            world: project.world.clone(),
            context_res: 128,
            ..EvalOpts::default()
        };
        let engine = Engine::new(Arc::new(registry()), Budget::default());
        (engine, project, opts)
    }

    #[test]
    fn river_channels_are_rivers_of_the_export() {
        let (engine, project, opts) = river_valley();
        let colour = colour_source(&project.graph, None).expect("colour");
        let water = sources_for(&project.graph, &registry(), &colour, None).expect("water");
        assert_eq!(water.channels.len(), 1);
        let snap = GraphSnapshot::new(project.graph.clone(), 1);
        let rivers = |channels: Vec<NodeId>| {
            let water = WaterSources {
                bodies: water.bodies,
                channels,
                lava: vec![],
            };
            let token = CancelToken::new();
            let maps = water_maps(&engine, &snap, &water, 128, &opts, &token);
            let (m, _) = maps.expect("maps");
            assert!(m.kind.contains(&DRY));
            m.kind.iter().filter(|&&k| k == RIVER).count()
        };
        let (with, without) = (rivers(water.channels.clone()), rivers(vec![]));
        assert!(with > without + 20, "{with} with, {without} without");
    }

    #[test]
    fn the_export_paints_over_the_only_copy_of_the_colour() {
        let (engine, project, opts) = river_valley();
        let token = CancelToken::new();
        let plain = GraphSnapshot::new(project.graph.clone(), 1);
        let colour = colour_source(&project.graph, None).expect("colour");
        let height = height_end(&project.graph).expect("height");
        let shaded = with_relief(&engine, &plain, &colour, &height, 64, &opts, &token);
        let (relief, shaded) = shaded.expect("relief");
        assert_ne!(shaded, colour);
        for (snap, target) in [(&plain, &colour), (&relief, &shaded)] {
            let f = evaluate_field(&engine, snap, target, 64, &opts, &token);
            let mut f = f.expect("field");
            assert!(Arc::get_mut(&mut f).is_none(), "the cache has it, too");
            let used = engine.budget().used();
            forget(&engine, snap, target, 64, &opts).expect("planned");
            assert!(Arc::get_mut(&mut f).is_some());
            // the cache gave the charge back; the export takes it over
            assert!(engine.budget().used() + f.bytes() <= used);
            let image = reserve(&engine, f.bytes());
            assert!(engine.budget().used() <= used);
            drop(image);
        }
    }

    #[test]
    fn the_export_takes_the_image_that_it_paints_out_of_the_cache() {
        let (engine, project, opts) = river_valley();
        let engine = Arc::new(engine);
        let snap = GraphSnapshot::new(project.graph.clone(), 1);
        let colour = colour_source(&project.graph, None).expect("colour");
        let height = height_end(&project.graph).expect("height");
        let water = sources_for(&project.graph, &registry(), &colour, None).expect("water");
        let dir = tempfile::tempdir().expect("tmp");
        // the options of the export
        let at = EvalOpts {
            quality: Quality::Final,
            context_res: context_res_for(64),
            ..opts.clone()
        };
        let token = CancelToken::new();
        let shaded = with_relief(&engine, &snap, &colour, &height, 64, &at, &token);
        let (relief_snap, shaded) = shaded.expect("relief");
        for (relief, waves) in [(false, false), (false, true), (true, false), (true, true)] {
            engine.cache().clear();
            let settings = ExportSettings {
                size_px: 64,
                format: ImageFormat::Exr,
                relief,
                waves,
            };
            let done = export_color_image(
                &engine,
                snap.clone(),
                colour.clone(),
                Some(height.clone()),
                Some(water.clone()),
                opts.clone(),
                settings,
                &dir.path().join("image"),
            )
            .expect("job")
            .wait(std::time::Duration::from_secs(300))
            .expect("in time")
            .expect("exported");
            assert_eq!((done.relief, done.waves), (relief, waves));
            let cached = |snap: &GraphSnapshot, target: &PortRef| {
                let region = at.world.grid_region(64);
                let plan = engine.plan(snap, target, region, &at).expect("planned");
                engine.cache().contains(&plan.steps[plan.target].key)
            };
            let image = if relief {
                cached(&relief_snap, &shaded)
            } else {
                cached(&snap, &colour)
            };
            assert_eq!(image, !waves, "relief {relief}, waves {waves}");
            // the export gave its own memory back
            assert_eq!(engine.budget().used(), engine.cache().bytes());
        }
    }

    #[test]
    fn dry_ground_with_water_bodies_exports_without_waves() {
        let (engine, _, opts) = river_valley();
        let mut g = GraphDoc::default();
        let mut ground = NodeDoc::new("basic.constant");
        ground.params.set("height", ParamValue::Float(100.0));
        let ground = g.add_node(ground);
        let bodies = g.add_node(NodeDoc::new(super::super::WATER_BODIES_TYPE));
        let palette = g.add_node(NodeDoc::new(crate::import::PALETTE_MAP_TYPE));
        for (from, to, input) in [(ground, bodies, "height"), (bodies, palette, "value")] {
            let (from, to) = (PortRef::new(from, "height"), PortRef::new(to, input));
            g.connect(Edge { from, to, slot: 0 }).expect("wire");
        }
        let colour = PortRef::new(palette, "color");
        let water = sources_for(&g, engine.registry(), &colour, None).expect("water");
        let dir = tempfile::tempdir().expect("tmp");
        let engine = Arc::new(engine);
        let export = |waves: bool| {
            let settings = ExportSettings {
                size_px: 64,
                format: ImageFormat::Exr,
                relief: false,
                waves,
            };
            let (snap, path) = (GraphSnapshot::new(g.clone(), 1), dir.path().join("dry"));
            let (source, water) = (colour.clone(), Some(water.clone()));
            let opts = opts.clone();
            let done =
                export_color_image(&engine, snap, source, None, water, opts, settings, &path)
                    .expect("job")
                    .wait(std::time::Duration::from_secs(300))
                    .expect("in time")
                    .expect("exported");
            (done.waves, std::fs::read(&done.path).expect("file"))
        };
        let (waves, asked) = export(true);
        assert!(!waves, "nothing was painted");
        assert!(asked == export(false).1);
        assert_eq!(engine.budget().used(), engine.cache().bytes());
    }

    #[test]
    fn the_memory_of_the_export_makes_the_cache_smaller() {
        let (engine, project, opts) = river_valley();
        let target = PortRef::new(NodeId(0), "height");
        let snap = GraphSnapshot::new(project.graph.clone(), 1);
        evaluate_field(&engine, &snap, &target, 64, &opts, &CancelToken::new()).expect("field");
        let used = engine.budget().used();
        assert!(used > 0);
        let all = engine.budget().limit();
        let memory = reserve(&engine, all);
        assert_eq!((engine.cache().bytes(), engine.budget().used()), (0, all));
        drop(memory);
        assert_eq!(engine.budget().used(), 0);
    }

    #[test]
    fn formats_parse_their_ids_and_extensions_in_any_case() {
        for f in ImageFormat::ALL {
            assert_eq!(ImageFormat::parse(f.id()), Some(f));
            assert_eq!(ImageFormat::parse(&f.id().to_uppercase()), Some(f));
        }
        assert_eq!(ImageFormat::parse("jpg"), None);
        assert_eq!(
            ImageFormat::of_path(Path::new("/a/map.WebP")),
            Some(ImageFormat::WebP)
        );
    }

    #[test]
    fn the_file_gets_the_extension_of_its_format() {
        let p = Path::new("/a/map");
        assert_eq!(with_extension(p, ImageFormat::Png), Path::new("/a/map.png"));
        let p = Path::new("/a/map.png");
        assert_eq!(with_extension(p, ImageFormat::Png), p);
        assert_eq!(with_extension(p, ImageFormat::Exr), Path::new("/a/map.exr"));
    }

    #[test]
    fn the_default_name_is_the_document_name_and_color() {
        assert_eq!(default_name("Island", ImageFormat::Png), "Island-color.png");
        assert_eq!(
            default_name("My map 2", ImageFormat::WebP),
            "My-map-2-color.webp"
        );
        assert_eq!(default_name("..", ImageFormat::Png), "terrain-color.png");
    }

    #[test]
    fn the_context_resolution_follows_the_build_profiles() {
        assert_eq!(context_res_for(1024), 1024);
        assert_eq!(context_res_for(2048), 2048);
        assert_eq!(context_res_for(4096), 2048);
        assert_eq!(context_res_for(8192), 4096);
        assert_eq!(context_res_for(8), MIN_CONTEXT_RES);
    }

    #[test]
    fn sizes_are_limited_to_the_offered_range() {
        let s = ExportSettings {
            size_px: 100_000,
            ..ExportSettings::default()
        };
        assert_eq!(s.clamped().size_px, 8192);
        assert_eq!(ExportSettings::default().size_px, DEFAULT_SIZE_PX);
    }

    #[test]
    fn the_source_is_what_the_colour_output_receives() {
        let mut g = GraphDoc::default();
        let colour = g.add_node(NodeDoc::new("color.palette_map"));
        let height_out = g.add_node(output_node("height", "height", [0.0, 0.0]));
        let colour_out = g.add_node(output_node("color", "colour", [0.0, 0.0]));
        assert_eq!(colour_source(&g, None), None, "nothing wired yet");
        g.connect(Edge {
            from: PortRef::new(colour, "color"),
            to: PortRef::new(colour_out, "color"),
            slot: 0,
        })
        .expect("wire");
        let want = Some(PortRef::new(colour, "color"));
        assert_eq!(colour_source(&g, None), want);
        assert_eq!(colour_source(&g, Some(colour_out)), want);
        // a height Output is not a colour Output: the first colour Output is used
        assert_eq!(colour_source(&g, Some(height_out)), want);
    }
}
