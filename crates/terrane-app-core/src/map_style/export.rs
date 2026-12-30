//! "Export color image": the colour Output as one image file, seen from the top, one pixel per
//! world pixel (design part A.4 and D.1). The colour that is wired into the colour Output is
//! evaluated on the whole world at the chosen size and the final quality on a worker thread and
//! written atomically: PNG and WebP as 8-bit sRGB, EXR as linear half floats. The world-wide
//! simulations (water, flow) solve at the context resolution of the built-in build profile of
//! that size ([`context_res_for`]), so the export needs the memory of that build, not more. The
//! command line does the same with `terrane eval <file> --node <Output> --res <size> --out
//! <file>` (which solves at a context resolution of 4096).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use terrane_core::build::profile::MIN_CONTEXT_RES;
use terrane_core::ctx::Quality;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{DEFAULT_CONTEXT_RES, EvalOpts};
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeId, PortRef};
use terrane_core::io::image_out::{ExrPrecision, FieldEncoding, encode_field};
use terrane_core::project::resources::write_atomic;

use super::relief;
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
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            size_px: DEFAULT_SIZE_PX,
            format: ImageFormat::Png,
            relief: true,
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
pub fn export_color_image(
    engine: &Arc<Engine>,
    snap: GraphSnapshot,
    source: PortRef,
    height: Option<PortRef>,
    mut opts: EvalOpts,
    settings: ExportSettings,
    path: &Path,
) -> Result<HeightJob<ExportedImage>, String> {
    let settings = settings.clamped();
    opts.quality = Quality::Final;
    opts.context_res = context_res_for(settings.size_px);
    let path = with_extension(path, settings.format);
    let height = height.filter(|_| settings.relief);
    let engine = engine.clone();
    spawn_job(move |token| {
        let (mut snap, mut source) = (snap, source);
        if let Some(height) = &height {
            let px = relief::MEASURE_PX.min(settings.size_px);
            let small = evaluate_field(&engine, &snap, height, px, &opts, token)?;
            let k = relief::exaggeration(&small, opts.world.sea_level);
            let mut g = snap.doc().clone();
            source = relief::add_relief(&mut g, &source, height, &opts.world, k)?;
            snap = GraphSnapshot::new(g, snap.revision());
        }
        let f = evaluate_field(&engine, &snap, &source, settings.size_px, &opts, token)?;
        let bytes = encode_field(&f, settings.format.encoding()).map_err(|e| e.to_string())?;
        write_atomic(&path, &bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(ExportedImage {
            path,
            size_px: [f.w(), f.h()],
            format: settings.format,
            relief: height.is_some(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::output_node;
    use terrane_core::graph::{Edge, NodeDoc};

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
