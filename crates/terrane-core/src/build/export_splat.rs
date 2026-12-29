//! Splat map and normal map export (HL1; plan 5 "Formats", plan 11 "Change of 2026-12-20", L1).
//!
//! Two layouts of the Output node (`basic.output`, parameter `layout`):
//!
//! - **Splat RGBA** (`splat`): the masks wired into the variadic `layers` input, in slot order,
//!   become material weights. In every pixel the weights are made non-negative and normalised so
//!   that they sum to 1; a pixel whose weights are all 0 goes wholly to the first layer with a
//!   wire. The slot is the number of the material: it selects the file and the channel, and an
//!   empty slot leaves its channel at 0 and writes no file of its own. 8-bit
//!   and 16-bit files are quantised with the largest-remainder rule ([`largest_remainder`]), so
//!   the integer values of a pixel sum to exactly 255 or 65535 over all files of the set; float
//!   files (OpenEXR, 32-bit) sum to 1 within [`FLOAT_SUM_TOLERANCE`]. The presets only choose the
//!   file set ([`splat_images`]): Unity and Godot pack 4 layers per RGBA image (Unity
//!   `TerrainData.SetAlphamaps` alphamaps; the RGBA splat maps of Godot terrain add-ons), Unreal
//!   writes one greyscale weightmap per layer (the Landscape "import layer" weightmaps). A JSON
//!   sidecar `<name>_splat.json` lists which layer is in which file and channel.
//! - **Normal map** (`normal_map`): the tangent-space normal of the height by central
//!   differences (one-sided at the build border), `n = normalize(-s dh/dx, -s dh/dy, 1)` with the
//!   strength `s`, encoded as `0.5 + 0.5 n` in RGB, 8 or 16 bit. OpenGL (Y up) puts north in +G,
//!   DirectX (Y down) flips G. When the Output writes its Color input instead, that colour is
//!   taken as an already encoded normal map (for example Light Bake's `normal` output, which uses
//!   the OpenGL convention) and is only re-encoded, flipping G for DirectX.
//!
//! All files are linear data: the PNG files carry no sRGB, gAMA, cHRM or iCCP chunk and the
//! values are never sRGB-encoded. Rows are written north first, like every Terrane image. Both
//! layouts read the build's scratch store band by band, so a tiled build writes the same bytes
//! as a direct one (every step is per pixel, and the normal reads its neighbours from the store,
//! not from a tile).
//!
//! Sources: Unity Manual, "TerrainData.SetAlphamaps" (alphamap layers, weights summing to 1);
//! Unreal Engine documentation, "Landscape Technical Guide" (8-bit greyscale weightmaps, one per
//! layer); largest-remainder (Hamilton) apportionment for the quantisation; central differences
//! for the gradient (any numerical analysis text, e.g. Burden and Faires, "Numerical Analysis",
//! ch. 4.1).

use crate::build::export::{
    ExportError, ExportSource, OutDepth, OutFormat, OutPort, OutputSettings, PlannedOutput,
    WrittenFile, settings_error,
};
use crate::field::Field;
use crate::io::common::{IoError, MAX_PNG_PX, write_file_atomic};
use crate::io::image_out::{ExrPrecision, write_exr};
use crate::ops::par;
use crate::ops::resample::Filter;
use crate::region::Region;
use serde_json::json;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

/// Layers per image of the RGBA presets (R, G, B, A).
pub const RGBA_LAYERS: usize = 4;
/// Integer total of one pixel of an 8-bit splat set.
pub const U8_TOTAL: u32 = u8::MAX as u32;
/// Integer total of one pixel of a 16-bit splat set.
pub const U16_TOTAL: u32 = u16::MAX as u32;
/// Largest deviation of the sum of a float splat pixel from 1 (definition of done of HL1).
pub const FLOAT_SUM_TOLERANCE: f64 = 1e-6;
/// Suffix of the JSON sidecar of a splat set.
pub const SPLAT_SIDECAR_SUFFIX: &str = "_splat.json";
/// Suffix of the normal map file stem.
pub const NORMAL_SUFFIX: &str = "_normal";
/// Bytes of source values one band of rows may hold (keeps 16K builds in a few hundred MiB).
const BAND_BYTES: u64 = 256 << 20;
/// Channel names of the files, in channel order.
const RGBA_NAMES: [&str; 4] = ["R", "G", "B", "A"];
/// Channel name of a greyscale file.
const GREY_NAME: &str = "Y";

/// The file set of a splat map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SplatPreset {
    /// `<name>_alphamap<i>`: RGBA, layers 4i..4i+3 (Unity terrain alphamaps).
    Unity,
    /// `<name>_layer<k>`: one greyscale weightmap per layer (Unreal Landscape layers).
    Unreal,
    /// `<name>_splat<i>`: RGBA, layers 4i..4i+3 (Godot terrain add-on splat maps).
    Godot,
}

impl SplatPreset {
    /// Every preset, in option order.
    pub const ALL: [SplatPreset; 3] = [Self::Unity, Self::Unreal, Self::Godot];

    /// The option id of the Output node's `splat_preset` parameter.
    pub fn id(self) -> &'static str {
        match self {
            Self::Unity => "unity",
            Self::Unreal => "unreal",
            Self::Godot => "godot",
        }
    }

    /// The preset of an option id.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == s)
    }
}

/// The direction of the green channel of a normal map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NormalConvention {
    /// +G points north (up the image): OpenGL, Blender, Unity, Godot.
    OpenGl,
    /// +G points south (down the image): DirectX, Unreal.
    DirectX,
}

impl NormalConvention {
    /// Every convention, in option order.
    pub const ALL: [NormalConvention; 2] = [Self::OpenGl, Self::DirectX];

    /// The option id of the Output node's `normal_convention` parameter.
    pub fn id(self) -> &'static str {
        match self {
            Self::OpenGl => "opengl",
            Self::DirectX => "directx",
        }
    }

    /// The convention of an option id.
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == s)
    }
}

// ---- weights ----

/// Makes `w` a partition of 1: non-finite and negative weights become 0, the rest are divided
/// by their sum; when the sum is 0 the first layer gets the whole pixel.
pub fn normalize_weights(w: &mut [f64]) {
    for v in w.iter_mut() {
        if !v.is_finite() || *v < 0.0 {
            *v = 0.0;
        }
    }
    let sum: f64 = w.iter().sum();
    if sum > 0.0 {
        w.iter_mut().for_each(|v| *v /= sum);
    } else if let Some(first) = w.first_mut() {
        *first = 1.0;
    }
}

/// Quantises the normalised weights `w` to integers `out` that sum to exactly `total`
/// (largest-remainder, or Hamilton, apportionment): every layer gets `floor(w * total)`, then
/// the units still missing go one each to the layers with the largest remainders; equal
/// remainders go to the lower layer index first. The rule is fixed, so the result depends only
/// on `w`.
pub fn largest_remainder(w: &[f64], total: u32, out: &mut [u32]) {
    let n = w.len().min(out.len());
    if n == 0 {
        return;
    }
    let scaled = |i: usize| (w[i] * f64::from(total)).clamp(0.0, f64::from(total));
    let mut sum: u64 = 0;
    for (i, o) in out.iter_mut().enumerate().take(n) {
        *o = scaled(i).floor() as u32;
        sum += u64::from(*o);
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| {
        let ra = scaled(a) - f64::from(out[a]);
        let rb = scaled(b) - f64::from(out[b]);
        rb.total_cmp(&ra).then(a.cmp(&b))
    });
    let mut k = 0;
    while sum < u64::from(total) {
        out[order[k % n]] += 1;
        sum += 1;
        k += 1;
    }
    // Only reachable with weights that do not sum to 1: take back from the smallest remainders.
    let mut k = n;
    while sum > u64::from(total) {
        k = if k == 0 { n - 1 } else { k - 1 };
        let i = order[k];
        if out[i] > 0 {
            out[i] -= 1;
            sum -= 1;
        }
    }
}

/// The normalised weights `w` as f32 values whose f64 sum is 1 within [`FLOAT_SUM_TOLERANCE`]:
/// the largest weight takes `1 - (sum of the others)`, so the f32 rounding errors do not add up.
pub fn float_weights(w: &[f64], out: &mut [f32]) {
    let n = w.len().min(out.len());
    let Some(big) = (0..n).max_by(|&a, &b| w[a].total_cmp(&w[b]).then(b.cmp(&a))) else {
        return;
    };
    let mut others = 0.0f64;
    for i in (0..n).filter(|&i| i != big) {
        out[i] = w[i] as f32;
        others += f64::from(out[i]);
    }
    out[big] = (1.0 - others).max(0.0) as f32;
}

// ---- file sets ----

/// One file of a splat set. A channel without a layer is 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplatImage {
    /// File name without extension.
    pub stem: String,
    /// The channel and the index of each layer in the file. The index counts the wired layers
    /// ([`PlannedOutput::layers`]).
    pub layers: Vec<(usize, usize)>,
    /// RGBA (4 channels) or greyscale (1 channel).
    pub rgba: bool,
}

impl SplatImage {
    /// Channels of the file.
    pub fn channels(&self) -> usize {
        if self.rgba { RGBA_LAYERS } else { 1 }
    }

    /// The slots of the layers in the file, in channel order.
    fn slots(&self, out: &PlannedOutput) -> Vec<u32> {
        let slot = |(_, k): &(usize, usize)| out.layers[*k].slot;
        self.layers.iter().map(slot).collect()
    }

    /// The name of channel `c`.
    pub fn channel_name(&self, c: usize) -> &'static str {
        if self.rgba {
            RGBA_NAMES[c % RGBA_LAYERS]
        } else {
            GREY_NAME
        }
    }
}

/// The files a preset writes for the layers in the slots `slots` (increasing) with base name
/// `name`. A slot is the number of a material: it gives the file and the channel, so an empty
/// slot leaves its channel at 0 and no other layer moves. A file without a layer is not written.
pub fn splat_images(preset: SplatPreset, name: &str, slots: &[u32]) -> Vec<SplatImage> {
    let packed = |word: &str| -> Vec<SplatImage> {
        let mut images: Vec<(u32, SplatImage)> = Vec::new();
        for (layer, slot) in slots.iter().enumerate() {
            let (file, channel) = (slot / RGBA_LAYERS as u32, *slot as usize % RGBA_LAYERS);
            if images.last().is_none_or(|(f, _)| *f != file) {
                images.push((
                    file,
                    SplatImage {
                        stem: format!("{name}_{word}{file}"),
                        layers: Vec::new(),
                        rgba: true,
                    },
                ));
            }
            if let Some((_, image)) = images.last_mut() {
                image.layers.push((channel, layer));
            }
        }
        images.into_iter().map(|(_, image)| image).collect()
    };
    match preset {
        SplatPreset::Unity => packed("alphamap"),
        SplatPreset::Godot => packed("splat"),
        SplatPreset::Unreal => slots
            .iter()
            .enumerate()
            .map(|(layer, slot)| SplatImage {
                stem: format!("{name}_layer{slot}"),
                layers: vec![(0, layer)],
                rgba: false,
            })
            .collect(),
    }
}

/// Sample encoding of a splat or normal map file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Samples {
    U8,
    U16,
    F32,
}

impl Samples {
    /// The integer total of a pixel (`None` for floats).
    fn total(self) -> Option<u32> {
        match self {
            Samples::U8 => Some(U8_TOTAL),
            Samples::U16 => Some(U16_TOTAL),
            Samples::F32 => None,
        }
    }
}

/// The samples of a splat set, or why the settings cannot write one.
fn splat_samples(out: &PlannedOutput) -> Result<Samples, ExportError> {
    let s = &out.settings;
    match (s.format, s.depth) {
        (OutFormat::Png, OutDepth::U8) => Ok(Samples::U8),
        (OutFormat::Png, OutDepth::U16) => Ok(Samples::U16),
        (OutFormat::Exr, OutDepth::F32) => Ok(Samples::F32),
        _ => Err(settings_error(
            out,
            "a splat set is written as 8-bit or 16-bit PNG, or as 32-bit float OpenEXR",
        )),
    }
}

/// The samples of a normal map, or why the settings cannot write one.
fn normal_samples(out: &PlannedOutput) -> Result<Samples, ExportError> {
    let s = &out.settings;
    match (s.format, s.depth) {
        (OutFormat::Png, OutDepth::U8) => Ok(Samples::U8),
        (OutFormat::Png, OutDepth::U16) => Ok(Samples::U16),
        _ => Err(settings_error(
            out,
            "a normal map is written as 8-bit or 16-bit PNG",
        )),
    }
}

// ---- PNG rows ----

/// A PNG written row by row (north first) with no colour-space chunk: linear data.
struct LinearPng {
    inner: png::StreamWriter<'static, BufWriter<File>>,
    bytes: Vec<u8>,
}

impl LinearPng {
    fn create(
        path: &Path,
        w: u32,
        h: u32,
        channels: usize,
        samples: Samples,
    ) -> Result<Self, IoError> {
        let f = File::create(path).map_err(|e| IoError::os(path, &e))?;
        let mut e = png::Encoder::new(BufWriter::with_capacity(1 << 16, f), w, h);
        e.set_color(match channels {
            1 => png::ColorType::Grayscale,
            3 => png::ColorType::Rgb,
            _ => png::ColorType::Rgba,
        });
        e.set_depth(match samples {
            Samples::U16 => png::BitDepth::Sixteen,
            _ => png::BitDepth::Eight,
        });
        e.set_compression(png::Compression::Fast);
        let png_err = |e: png::EncodingError| IoError::format("png", e);
        let inner = e
            .write_header()
            .map_err(png_err)?
            .into_stream_writer()
            .map_err(png_err)?;
        Ok(Self {
            inner,
            bytes: Vec::new(),
        })
    }

    /// One row of integer samples (8 or 16 bit, by `samples`).
    fn write_row(&mut self, row: &[u16], samples: Samples) -> Result<(), IoError> {
        self.bytes.clear();
        match samples {
            Samples::U16 => self.bytes.extend(row.iter().flat_map(|v| v.to_be_bytes())),
            _ => self.bytes.extend(row.iter().map(|&v| v.min(255) as u8)),
        }
        self.inner
            .write_all(&self.bytes)
            .map_err(|e| IoError::format("png", e))
    }

    fn finish(self) -> Result<(), IoError> {
        self.inner.finish().map_err(|e| IoError::format("png", e))
    }
}

// ---- bands ----

/// Bands of rows of the build region, north first: `(first row from the south, rows)`.
fn bands(region: &Region, row_bytes: u64) -> Vec<(u32, u32)> {
    let rows = (BAND_BYTES / row_bytes.max(1)).clamp(1, u64::from(region.h.max(1))) as u32;
    let mut out = Vec::new();
    let mut top = region.h;
    while top > 0 {
        let h = rows.min(top);
        out.push((top - h, h));
        top -= h;
    }
    out
}

/// Rows `y0..y0 + h` (from the south) of the build region.
fn rows_region(region: &Region, y0: u32, h: u32) -> Region {
    let [ix, iy] = region.world_px();
    Region::on_grid(region.px, ix, iy + i64::from(y0), region.w, h)
}

fn check_png_size(out: &PlannedOutput, r: &Region) -> Result<(), ExportError> {
    if r.w > MAX_PNG_PX || r.h > MAX_PNG_PX {
        return Err(settings_error(
            out,
            format!("PNG holds at most {MAX_PNG_PX} pixels per side; build a region"),
        ));
    }
    Ok(())
}

// ---- splat export ----

/// The settings and wires a splat set can be written with.
pub(crate) fn check_splat(out: &PlannedOutput) -> Result<(), ExportError> {
    if out.layers.is_empty() {
        return Err(settings_error(
            out,
            "Splat RGBA needs at least one mask wired into Layers",
        ));
    }
    splat_samples(out).map(|_| ())
}

fn splat_sidecar_name(s: &OutputSettings) -> String {
    format!("{}{SPLAT_SIDECAR_SUFFIX}", s.name_or_default())
}

/// The file of the Normal map layout.
pub(crate) fn normal_file_name(s: &OutputSettings) -> String {
    format!("{}{NORMAL_SUFFIX}.png", s.name_or_default())
}

/// The file extension of the splat images.
fn splat_extension(samples: Samples) -> &'static str {
    if samples == Samples::F32 {
        "exr"
    } else {
        "png"
    }
}

/// The files of the Splat RGBA layout with the sidecar (none when the settings cannot be written).
pub(crate) fn splat_file_names(out: &PlannedOutput) -> Vec<String> {
    let Ok(samples) = splat_samples(out) else {
        return Vec::new();
    };
    let ext = splat_extension(samples);
    out.splat_files()
        .into_iter()
        .map(|image| format!("{}.{ext}", image.stem))
        .chain(std::iter::once(splat_sidecar_name(&out.settings)))
        .collect()
}

/// Writes the splat set of `out` (layout Splat RGBA) and its JSON sidecar.
pub fn export_splat(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
) -> Result<Vec<WrittenFile>, ExportError> {
    check_splat(out)?;
    let samples = splat_samples(out)?;
    let images = out.splat_files();
    let ext = splat_extension(samples);
    let r = src.region;
    let planes = match samples {
        Samples::F32 => write_splat_exr(src, out, &images)?,
        _ => {
            check_png_size(out, &r)?;
            write_splat_png(src, out, &images, samples)?;
            Vec::new()
        }
    };
    if samples == Samples::F32 {
        for (img, data) in images.iter().zip(&planes) {
            let channels: Vec<(&str, &[f32])> = data
                .iter()
                .enumerate()
                .map(|(c, v)| (img.channel_name(c), v.as_slice()))
                .collect();
            let path = src.out_dir.join(format!("{}.{ext}", img.stem));
            let mut c = std::io::Cursor::new(Vec::new());
            write_exr(&mut c, r.w, r.h, &channels, ExrPrecision::F32)?;
            write_file_atomic(&path, &c.into_inner())?;
        }
    }
    let mut files: Vec<WrittenFile> = images
        .iter()
        .map(|img| WrittenFile {
            rel: format!("{}.{ext}", img.stem),
            format: ext.into(),
            meta: vec![
                ("node".into(), json!(out.node.0)),
                ("width".into(), json!(r.w)),
                ("height".into(), json!(r.h)),
                ("splat_layers".into(), json!(img.slots(out))),
            ],
        })
        .collect();
    files.push(write_sidecar(src, out, &images, samples, ext)?);
    Ok(files)
}

/// The weights of one pixel of a band: `w[k]` from layer `k`.
fn pixel_weights(fields: &[Field], x: u32, y: u32, w: &mut [f64]) {
    for (k, f) in fields.iter().enumerate() {
        w[k] = f64::from(f.get(x, y, 0).unwrap_or(0.0));
    }
    normalize_weights(w);
}

/// Reads the band rows of every layer of `out`.
fn read_layers(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    band: Region,
) -> Result<Vec<Field>, ExportError> {
    out.layers
        .iter()
        .map(|l| Ok(src.store.read_region(&l.layer, band, Filter::Nearest)?))
        .collect()
}

/// Integer splat rows of one band, north first: `rows[y][image]` = interleaved samples.
fn quantised_band(fields: &[Field], images: &[SplatImage], total: u32) -> Vec<Vec<Vec<u16>>> {
    let (w, h) = (fields[0].w(), fields[0].h());
    let n = fields.len();
    par::map_chunks(h as usize, 1, |rows| {
        let mut wt = vec![0.0f64; n];
        let mut q = vec![0u32; n];
        rows.map(|i| {
            let y = h - 1 - i as u32;
            let mut out: Vec<Vec<u16>> = images
                .iter()
                .map(|img| vec![0u16; w as usize * img.channels()])
                .collect();
            for x in 0..w {
                pixel_weights(fields, x, y, &mut wt);
                largest_remainder(&wt, total, &mut q);
                for (img, row) in images.iter().zip(out.iter_mut()) {
                    let base = x as usize * img.channels();
                    for &(c, k) in &img.layers {
                        row[base + c] = q[k] as u16;
                    }
                }
            }
            out
        })
        .collect::<Vec<_>>()
    })
    .into_iter()
    .flatten()
    .collect()
}

fn write_splat_png(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    images: &[SplatImage],
    samples: Samples,
) -> Result<(), ExportError> {
    let r = src.region;
    let total = samples.total().unwrap_or(U8_TOTAL);
    let mut writers = images
        .iter()
        .map(|img| {
            let path = src.out_dir.join(format!("{}.png", img.stem));
            LinearPng::create(&path, r.w, r.h, img.channels(), samples)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let row_bytes = u64::from(r.w) * 4 * out.layers.len() as u64;
    for (y0, h) in bands(&r, row_bytes) {
        let fields = read_layers(src, out, rows_region(&r, y0, h))?;
        for row in quantised_band(&fields, images, total) {
            for (wr, data) in writers.iter_mut().zip(&row) {
                wr.write_row(data, samples)?;
            }
        }
    }
    for wr in writers {
        wr.finish()?;
    }
    Ok(())
}

/// Float splat planes, north first: `planes[image][channel]`.
fn write_splat_exr(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    images: &[SplatImage],
) -> Result<Vec<Vec<Vec<f32>>>, ExportError> {
    let r = src.region;
    let n = out.layers.len();
    let bytes = r.pixel_count() * 4 * (images.len() * RGBA_LAYERS) as u64;
    if bytes > crate::build::export::MAX_IN_MEMORY_BYTES {
        return Err(settings_error(
            out,
            "this splat set is too large to encode as OpenEXR in memory; use PNG",
        ));
    }
    let px = r.pixel_count() as usize;
    let mut planes: Vec<Vec<Vec<f32>>> = images
        .iter()
        .map(|img| vec![vec![0.0f32; px]; img.channels()])
        .collect();
    let mut north_row = 0usize;
    let row_bytes = u64::from(r.w) * 4 * n as u64;
    for (y0, h) in bands(&r, row_bytes) {
        let fields = read_layers(src, out, rows_region(&r, y0, h))?;
        let rows: Vec<Vec<f32>> = par::map_chunks(h as usize, 1, |rows| {
            let mut wt = vec![0.0f64; n];
            rows.map(|i| {
                let y = h - 1 - i as u32;
                let mut row = vec![0.0f32; r.w as usize * n];
                for x in 0..r.w {
                    pixel_weights(&fields, x, y, &mut wt);
                    let at = x as usize * n;
                    float_weights(&wt, &mut row[at..at + n]);
                }
                row
            })
            .collect::<Vec<_>>()
        })
        .into_iter()
        .flatten()
        .collect();
        for row in rows {
            let base = north_row * r.w as usize;
            for (img, plane) in images.iter().zip(planes.iter_mut()) {
                for &(c, k) in &img.layers {
                    for x in 0..r.w as usize {
                        plane[c][base + x] = row[x * n + k];
                    }
                }
            }
            north_row += 1;
        }
    }
    Ok(planes)
}

/// `<name>_splat.json`: which layer is in which file and channel, and how the values sum.
fn write_sidecar(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    images: &[SplatImage],
    samples: Samples,
    ext: &str,
) -> Result<WrittenFile, ExportError> {
    let s = &out.settings;
    let mut layers = Vec::new();
    for img in images {
        for &(c, k) in &img.layers {
            let source = out.layers[k].source.as_ref();
            layers.push(json!({
                "index": out.layers[k].slot,
                "file": format!("{}.{ext}", img.stem),
                "channel": img.channel_name(c),
                "source_node": source.map(|p| p.node.0),
                "source_port": source.map(|p| p.port.clone()),
            }));
        }
    }
    let doc = json!({
        "layout": "splat",
        "preset": s.splat_preset.id(),
        "format": ext,
        "depth": s.depth.id(),
        "sum": samples.total().map_or(json!(1.0), |t| json!(t)),
        "width": src.region.w,
        "height": src.region.h,
        "rows": "north first",
        "color_space": "linear",
        "empty_pixels": "first layer",
        "layers": layers,
    });
    let rel = splat_sidecar_name(s);
    let text = serde_json::to_string_pretty(&doc)
        .map_err(|e| settings_error(out, format!("splat sidecar: {e}")))?;
    write_file_atomic(&src.out_dir.join(&rel), text.as_bytes())?;
    Ok(WrittenFile {
        rel,
        format: "json".into(),
        meta: vec![("node".into(), json!(out.node.0))],
    })
}

// ---- normal map ----

/// The unit normal of a surface with gradient `(dx, dy)` (metres per metre, y north) scaled by
/// `strength`: `normalize(-s dx, -s dy, 1)`. A non-finite gradient counts as flat.
pub fn normal_of_gradient(dx: f64, dy: f64, strength: f64) -> [f64; 3] {
    let (gx, gy) = (strength * dx, strength * dy);
    if !(gx.is_finite() && gy.is_finite()) {
        return [0.0, 0.0, 1.0];
    }
    let len = (gx * gx + gy * gy + 1.0).sqrt();
    [-gx / len, -gy / len, 1.0 / len]
}

/// A unit normal as a colour in 0..1: `0.5 + 0.5 n`, green flipped for DirectX.
pub fn encode_normal(n: [f64; 3], convention: NormalConvention) -> [f64; 3] {
    let g = match convention {
        NormalConvention::OpenGl => n[1],
        NormalConvention::DirectX => -n[1],
    };
    [0.5 + 0.5 * n[0], 0.5 + 0.5 * g, 0.5 + 0.5 * n[2]]
}

/// An encoded colour (0..1) as an integer sample of `total`, rounded to nearest.
fn quantise_unit(v: f64, total: u32) -> u16 {
    let v = if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.5
    };
    (v * f64::from(total)).round() as u16
}

/// The derivative along one axis at index `i` of `n` samples from `at(i)`: central difference
/// inside, one-sided at the ends, 0 for a single sample.
fn derivative(i: u32, n: u32, step_m: f64, at: impl Fn(u32) -> f64) -> f64 {
    if n < 2 {
        return 0.0;
    }
    let lo = i.saturating_sub(1);
    let hi = (i + 1).min(n - 1);
    (at(hi) - at(lo)) / (f64::from(hi - lo) * step_m)
}

/// The settings a normal map can be written with.
pub(crate) fn check_normal_map(out: &PlannedOutput) -> Result<(), ExportError> {
    if !matches!(out.settings.port, OutPort::Height | OutPort::Color) {
        return Err(settings_error(
            out,
            "a normal map is made from Height, or encodes a normal wired into Color",
        ));
    }
    normal_samples(out).map(|_| ())
}

/// Writes the normal map of `out` (layout Normal map).
pub fn export_normal_map(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
) -> Result<Vec<WrittenFile>, ExportError> {
    check_normal_map(out)?;
    let samples = normal_samples(out)?;
    let s = &out.settings;
    let from_color = s.port == OutPort::Color;
    let layer = out
        .layers
        .first()
        .ok_or_else(|| settings_error(out, "no raster layer"))?;
    let r = src.region;
    check_png_size(out, &r)?;
    let rel = normal_file_name(s);
    let mut png = LinearPng::create(&src.out_dir.join(&rel), r.w, r.h, 3, samples)?;
    let total = samples.total().unwrap_or(U8_TOTAL);
    let channels = if from_color { 4 } else { 1 };
    for (y0, h) in bands(&r, u64::from(r.w) * 4 * channels) {
        let rows = if from_color {
            let f = src
                .store
                .read_region(&layer.layer, rows_region(&r, y0, h), Filter::Nearest)?;
            encoded_rows(&f, s.normal_convention, total)
        } else {
            height_normal_rows(
                src,
                &layer.layer,
                y0,
                h,
                s.normal_strength,
                s.normal_convention,
                total,
            )?
        };
        for row in rows {
            png.write_row(&row, samples)?;
        }
    }
    png.finish()?;
    Ok(vec![WrittenFile {
        rel,
        format: "png".into(),
        meta: vec![
            ("node".into(), json!(out.node.0)),
            ("width".into(), json!(r.w)),
            ("height".into(), json!(r.h)),
            ("convention".into(), json!(s.normal_convention.id())),
            ("strength".into(), json!(s.normal_strength)),
            (
                "source".into(),
                json!(if from_color { "color" } else { "height" }),
            ),
        ],
    }])
}

/// Normal map rows (north first, RGB interleaved) of rows `y0..y0 + h` of the height layer.
/// One row above and below the band is read when it lies inside the build region.
fn height_normal_rows(
    src: &ExportSource<'_>,
    layer: &str,
    y0: u32,
    h: u32,
    strength: f64,
    convention: NormalConvention,
    total: u32,
) -> Result<Vec<Vec<u16>>, ExportError> {
    let r = src.region;
    let lo = y0.saturating_sub(1);
    let hi = (y0 + h + 1).min(r.h);
    let f = src
        .store
        .read_region(layer, rows_region(&r, lo, hi - lo), Filter::Nearest)?;
    let at = |x: u32, y: u32| f64::from(f.get(x, y - lo, 0).unwrap_or(f32::NAN));
    let rows = par::map_chunks(h as usize, 1, |range| {
        range
            .map(|i| {
                let y = y0 + h - 1 - i as u32;
                let mut row = vec![0u16; r.w as usize * 3];
                for x in 0..r.w {
                    let dx = derivative(x, r.w, r.px, |xx| at(xx, y));
                    let dy = derivative(y, r.h, r.px, |yy| at(x, yy));
                    let c = encode_normal(normal_of_gradient(dx, dy, strength), convention);
                    for (k, v) in c.into_iter().enumerate() {
                        row[x as usize * 3 + k] = quantise_unit(v, total);
                    }
                }
                row
            })
            .collect::<Vec<_>>()
    });
    Ok(rows.into_iter().flatten().collect())
}

/// Normal map rows (north first) of an already encoded normal colour (OpenGL convention).
fn encoded_rows(f: &Field, convention: NormalConvention, total: u32) -> Vec<Vec<u16>> {
    (0..f.h())
        .rev()
        .map(|y| {
            let mut row = vec![0u16; f.w() as usize * 3];
            for x in 0..f.w() {
                for c in 0..3u8 {
                    let mut v = f64::from(f.get(x, y, c).unwrap_or(0.5));
                    if c == 1 && convention == NormalConvention::DirectX {
                        v = 1.0 - v;
                    }
                    row[x as usize * 3 + usize::from(c)] = quantise_unit(v, total);
                }
            }
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn weights_are_normalised_and_empty_pixels_go_to_the_first_layer() {
        let mut w = [2.0, 0.0, 6.0];
        normalize_weights(&mut w);
        assert_eq!(w, [0.25, 0.0, 0.75]);
        let mut w = [0.0, -1.0, f64::NAN];
        normalize_weights(&mut w);
        assert_eq!(w, [1.0, 0.0, 0.0]);
        let mut empty: [f64; 0] = [];
        normalize_weights(&mut empty);
    }

    #[test]
    fn largest_remainder_breaks_ties_by_layer_order() {
        let mut q = [0u32; 3];
        largest_remainder(&[1.0 / 3.0; 3], 255, &mut q);
        assert_eq!(q, [85, 85, 85]);
        largest_remainder(&[0.5, 0.5, 0.0], 255, &mut q);
        assert_eq!(q, [128, 127, 0]);
        largest_remainder(&[0.25; 4], 255, &mut q);
        assert_eq!(q.iter().sum::<u32>(), 255);
        let mut q4 = [0u32; 4];
        largest_remainder(&[0.25; 4], 255, &mut q4);
        assert_eq!(q4, [64, 64, 64, 63]);
        // weights that do not sum to 1 are still forced to the total
        largest_remainder(&[0.9, 0.9, 0.0], 255, &mut q);
        assert_eq!(q.iter().sum::<u32>(), 255);
        largest_remainder(&[0.1, 0.1, 0.1], 255, &mut q);
        assert_eq!(q.iter().sum::<u32>(), 255);
    }

    proptest! {
        #[test]
        fn quantised_pixels_sum_to_the_total(raw in prop::collection::vec(-1.0f64..10.0, 1..12)) {
            let mut w = raw.clone();
            normalize_weights(&mut w);
            for total in [U8_TOTAL, U16_TOTAL] {
                let mut q = vec![0u32; w.len()];
                largest_remainder(&w, total, &mut q);
                prop_assert_eq!(q.iter().sum::<u32>(), total);
                for (qi, wi) in q.iter().zip(&w) {
                    prop_assert!((f64::from(*qi) - wi * f64::from(total)).abs() < 1.0 + 1e-9);
                }
            }
            let mut f = vec![0.0f32; w.len()];
            float_weights(&w, &mut f);
            let sum: f64 = f.iter().map(|&v| f64::from(v)).sum();
            prop_assert!((sum - 1.0).abs() <= FLOAT_SUM_TOLERANCE, "{}", sum);
            prop_assert!(f.iter().all(|&v| v >= 0.0));
        }
    }

    #[test]
    fn presets_write_their_file_sets() {
        let unity = splat_images(SplatPreset::Unity, "t", &[0, 1, 2, 3, 4, 5]);
        assert_eq!(
            unity.iter().map(|i| i.stem.as_str()).collect::<Vec<_>>(),
            ["t_alphamap0", "t_alphamap1"]
        );
        assert_eq!(unity[1].layers, [(0, 4), (1, 5)]);
        assert_eq!(unity[0].channels(), 4);
        let godot = splat_images(SplatPreset::Godot, "t", &[0, 1, 2, 3]);
        assert_eq!(godot.len(), 1);
        assert_eq!(godot[0].stem, "t_splat0");
        let unreal = splat_images(SplatPreset::Unreal, "t", &[0, 1, 2]);
        assert_eq!(
            unreal.iter().map(|i| i.stem.as_str()).collect::<Vec<_>>(),
            ["t_layer0", "t_layer1", "t_layer2"]
        );
        assert_eq!((unreal[2].channels(), unreal[2].channel_name(0)), (1, "Y"));
        for p in SplatPreset::ALL {
            assert_eq!(SplatPreset::parse(p.id()), Some(p));
        }
        for c in NormalConvention::ALL {
            assert_eq!(NormalConvention::parse(c.id()), Some(c));
        }
        assert_eq!(SplatPreset::parse("x"), None);
    }

    #[test]
    fn an_empty_slot_keeps_its_file_and_channel() {
        let unity = splat_images(SplatPreset::Unity, "t", &[0, 2, 9]);
        let files: Vec<_> = unity.iter().map(|i| (i.stem.as_str(), &i.layers)).collect();
        // slots 4 to 7 are empty: no `t_alphamap1`
        assert_eq!(
            files,
            [
                ("t_alphamap0", &vec![(0, 0), (2, 1)]),
                ("t_alphamap2", &vec![(1, 2)])
            ]
        );
        let unreal = splat_images(SplatPreset::Unreal, "t", &[0, 2]);
        assert_eq!(unreal[1].stem, "t_layer2");
        assert_eq!(unreal[1].layers, [(0, 1)]);
    }

    #[test]
    fn normals_of_a_tilted_plane() {
        // h = 0.5 x: slope 0.5 to the east, the normal leans west.
        let n = normal_of_gradient(0.5, 0.0, 1.0);
        let len = (1.25f64).sqrt();
        assert!((n[0] + 0.5 / len).abs() < 1e-12 && n[1] == 0.0);
        let gl = encode_normal(n, NormalConvention::OpenGl);
        let dx = encode_normal(n, NormalConvention::DirectX);
        assert_eq!(gl, dx, "no y component: both conventions agree");
        assert_eq!(quantise_unit(gl[1], U8_TOTAL), 128);
        // a slope to the north flips green between the conventions
        let n = normal_of_gradient(0.0, 1.0, 1.0);
        let gl = encode_normal(n, NormalConvention::OpenGl);
        let dx = encode_normal(n, NormalConvention::DirectX);
        assert!(gl[1] < 0.5 && dx[1] > 0.5);
        assert!((gl[1] + dx[1] - 1.0).abs() < 1e-12);
        assert_eq!(normal_of_gradient(f64::NAN, 0.0, 1.0), [0.0, 0.0, 1.0]);
        assert_eq!(quantise_unit(f64::NAN, 255), 128);
    }

    #[test]
    fn derivatives_are_central_inside_and_one_sided_at_the_ends() {
        let h = [0.0, 1.0, 4.0, 9.0];
        let at = |i: u32| h[i as usize];
        assert_eq!(derivative(0, 4, 1.0, at), 1.0);
        assert_eq!(derivative(1, 4, 1.0, at), 2.0);
        assert_eq!(derivative(3, 4, 2.0, at), 2.5);
        assert_eq!(derivative(0, 1, 1.0, at), 0.0);
    }

    #[test]
    fn bands_cover_the_region_north_first() {
        let r = Region::on_grid(1.0, 0, 0, 10, 7);
        let b = bands(&r, BAND_BYTES / 3);
        assert_eq!(b, [(4, 3), (1, 3), (0, 1)]);
        assert_eq!(bands(&r, 1), [(0, 7)]);
    }
}
