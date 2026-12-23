//! Tempestarium weather export (plan 5.1, package X1).
//!
//! Tempestarium is the user's weather and climate sandbox. Its "Your own world" panel reads a
//! heightmap (light = high, luminance times alpha, 8 bits, fitted into a 1000 x 1000 square,
//! normalised from the darkest to the lightest pixel, refused below 2 % range) and four typed
//! values: sea level in % of the normalised range (1-90), highest peak in m (200-9000; land runs
//! from 0 m at the coast to this value), world width in km (200-5000) and centre latitude
//! (-70 to 70). Everything here follows the text of plan 5.1; no Tempestarium code was read.
//!
//! [`export`] turns a height field into that image and the values to type:
//!
//! 1. The world is fitted into a 1000 x 1000 square with an exact area filter ([`area_resample`]);
//!    space outside a non-square world is open sea at the lowest height.
//! 2. The sea level becomes a whole percent `p` (`round(100 x (sea - min) / (max - min))`,
//!    clamped to 1-90). The grey value of the sea is then fixed at `g_s = 255 x p / 100`, and the
//!    heights are mapped piecewise linearly: lowest height to 0, sea to `g_s`, highest to 255.
//!    Below the sea the relative depth is kept (Tempestarium makes sea deeper where the image is
//!    darker); above it the land runs linearly from the coast to the peak, as Tempestarium reads
//!    it. Without the split the rounding of `p` to a whole percent would move the coast by up
//!    to 1.3 grey levels; with it the coast moves by at most half a grey level (the 8-bit
//!    rounding). When `p` was clamped the coast cannot be kept, and the mapping is plain linear.
//!    No ordered dither (it would add noise to a 200-cell model).
//! 3. Warnings for the four cases of plan 5.1 (world under 200 km wide, sea level outside 1-90 %,
//!    peak outside 200-9000 m, terrain range under 2 %) and for a world wider than 5000 km or a
//!    latitude beyond +-70 degrees, which are clamped as well.
//!
//! [`read_as_tempestarium`] is the check: an independent Rust copy of Tempestarium's
//! normalisation and sea test, written from the plan text, that reads the PNG back with the
//! typed values and gives the land fraction, the sea and lake fractions and the land heights in
//! metres.

use crate::field::Field;
use crate::io::common::{IoError, IoResult};
use crate::io::image_in::{ChannelSel, decode_png};
use crate::io::image_out::write_png_gray8;
use serde::Serialize;
use std::fmt;

/// Side of the exported image in pixels (Tempestarium fits every image into this square).
pub const IMAGE_SIZE_PX: u32 = 1000;
/// File name of the heightmap.
pub const HEIGHT_FILE_NAME: &str = "tempestarium-height.png";
/// File name of the settings as text.
pub const SETTINGS_TEXT_FILE_NAME: &str = "tempestarium-settings.txt";
/// File name of the settings as JSON.
pub const SETTINGS_JSON_FILE_NAME: &str = "tempestarium-settings.json";

/// Tempestarium's accepted sea level in % of the normalised range (plan 5.1).
pub const SEA_LEVEL_PCT_RANGE: (f64, f64) = (1.0, 90.0);
/// Tempestarium's accepted highest peak in metres (plan 5.1).
pub const HIGHEST_PEAK_M_RANGE: (f64, f64) = (200.0, 9000.0);
/// Tempestarium's accepted world width in kilometres (plan 5.1).
pub const WORLD_WIDTH_KM_RANGE: (f64, f64) = (200.0, 5000.0);
/// Tempestarium's accepted centre latitude in degrees (plan 5.1).
pub const LATITUDE_DEG_RANGE: (f64, f64) = (-70.0, 70.0);
/// Smallest image range Tempestarium accepts, as a fraction of full white (plan 5.1: "less than
/// 2 % range is refused"). The export warns when the terrain range is below this fraction of
/// the world height range.
pub const MIN_RANGE_FRACTION: f64 = 0.02;

/// The largest 8-bit grey value.
const GREY_MAX: f64 = 255.0;
/// Decimal places of the typed latitude (a tenth of a degree is about 11 km).
const LATITUDE_DECIMALS: i32 = 1;

/// The values the export needs besides the height field.
#[derive(Clone, Debug, PartialEq)]
pub struct ExportInputs {
    /// The sea level in metres.
    pub sea_level_m: f64,
    /// The width (west to east) of the exported square in kilometres: the longer side of the
    /// world, as a non-square world is centred in the square with open sea around it
    /// (Tempestarium's map is square).
    pub world_width_km: f64,
    /// The centre latitude in degrees, north positive.
    pub latitude_deg: f64,
    /// The world height range in metres (the scale of the flat-terrain warning).
    pub world_height_span_m: f64,
    /// Lines written to the settings file under "Sources" (where the sea level and the latitude
    /// came from).
    pub notes: Vec<String>,
}

/// One value to type into Tempestarium: the exact value of the terrain, the value to type
/// (rounded and clamped to Tempestarium's range) and whether it was clamped.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct TypedValue {
    pub exact: f64,
    pub typed: f64,
    pub clamped: bool,
    pub min: f64,
    pub max: f64,
}

impl TypedValue {
    /// `exact` rounded to `decimals` places and clamped to `range`.
    fn new(exact: f64, decimals: i32, range: (f64, f64)) -> Self {
        let rounded = round_to(exact, decimals);
        let typed = rounded.clamp(range.0, range.1);
        Self {
            exact,
            typed,
            clamped: typed != rounded,
            min: range.0,
            max: range.1,
        }
    }
}

/// The settings file: the four values to type and the terrain they come from.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TempestariumSettings {
    /// Sea level in % of the normalised range.
    pub sea_level_pct: TypedValue,
    /// Highest peak in metres above the sea.
    pub highest_peak_m: TypedValue,
    /// World width in kilometres.
    pub world_width_km: TypedValue,
    /// Centre latitude in degrees.
    pub latitude_deg: TypedValue,
    /// Lowest height of the exported square in metres.
    pub terrain_min_m: f64,
    /// Highest height of the exported square in metres.
    pub terrain_max_m: f64,
    /// The sea level the export used in metres.
    pub sea_level_m: f64,
    /// The grey value of the coast in the image (`255 x typed sea level / 100`).
    pub coast_grey: f64,
}

/// A value Tempestarium cannot take as it is (plan 5.1, "Warnings").
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExportWarning {
    /// The world is narrower than 200 km or wider than 5000 km.
    WorldWidth { km: f64, typed_km: f64 },
    /// The sea level is outside 1-90 % of the terrain range.
    SeaLevel { pct: f64, typed_pct: f64 },
    /// The highest peak above the sea is outside 200-9000 m.
    HighestPeak { m: f64, typed_m: f64 },
    /// The terrain range is under 2 % of the world height range (or zero).
    TerrainRange { range_m: f64, fraction: f64 },
    /// The latitude is beyond +-70 degrees.
    Latitude { deg: f64, typed_deg: f64 },
}

impl fmt::Display for ExportWarning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::WorldWidth { km, typed_km } => write!(
                f,
                "the world is {km:.1} km wide; Tempestarium takes 200-5000 km, so type \
                 {typed_km} km (the weather then acts as if the map were that wide; make the \
                 world larger for a true reading)"
            ),
            Self::SeaLevel { pct, typed_pct } => write!(
                f,
                "the sea level is {pct:.1} % of the terrain range; Tempestarium takes 1-90 %, so \
                 type {typed_pct} % (the coast in Tempestarium is not the coast of the terrain)"
            ),
            Self::HighestPeak { m, typed_m } => write!(
                f,
                "the highest peak is {m:.1} m above the sea; Tempestarium takes 200-9000 m, so \
                 type {typed_m} m (land heights are scaled to it)"
            ),
            Self::TerrainRange { range_m, fraction } => write!(
                f,
                "the terrain range is {range_m:.2} m, {:.2} % of the world height range (under \
                 2 %); the image stretches it to full contrast, and Tempestarium refuses a flat \
                 image",
                fraction * 100.0
            ),
            Self::Latitude { deg, typed_deg } => write!(
                f,
                "the latitude is {deg:.1}; Tempestarium takes -70 to 70, so type {typed_deg}"
            ),
        }
    }
}

/// The result of [`export`]: the image, the settings and the warnings.
#[derive(Clone, Debug, PartialEq)]
pub struct TempestariumExport {
    /// [`IMAGE_SIZE_PX`] squared grey values, rows north first.
    pub grey: Vec<u8>,
    /// The area-filtered heights of the square in metres, rows north first (the terrain the
    /// image shows; outside a non-square world: the lowest height).
    pub heights_m: Vec<f64>,
    pub settings: TempestariumSettings,
    pub warnings: Vec<ExportWarning>,
    /// The notes of the inputs.
    pub notes: Vec<String>,
}

impl TempestariumExport {
    /// The heightmap as an 8-bit grey PNG.
    pub fn encode_png(&self) -> IoResult<Vec<u8>> {
        let mut out = Vec::new();
        write_png_gray8(&mut out, IMAGE_SIZE_PX, IMAGE_SIZE_PX, &self.grey)?;
        Ok(out)
    }

    /// The settings file as text: the values to type, clamping, sources and warnings.
    pub fn settings_text(&self) -> String {
        let s = &self.settings;
        let mut out = String::from(
            "Tempestarium settings, exported by Terrane\n\
             Type these values in the \"Your own world\" panel of Tempestarium.\n\n",
        );
        out += &format!(
            "Height file:   {HEIGHT_FILE_NAME} ({IMAGE_SIZE_PX} x {IMAGE_SIZE_PX}, 8-bit grey)\n"
        );
        out += &value_line("Sea level:", &s.sea_level_pct, "%");
        out += &value_line("Highest peak:", &s.highest_peak_m, "m");
        out += &value_line("World width:", &s.world_width_km, "km");
        out += &value_line("Latitude:", &s.latitude_deg, "degrees (centre)");
        out += &format!(
            "\nTerrain: lowest {:.2} m, highest {:.2} m, sea level {:.2} m; coast at grey {:.2}\n",
            s.terrain_min_m, s.terrain_max_m, s.sea_level_m, s.coast_grey
        );
        out += &list_section("Sources", &self.notes);
        let warnings: Vec<String> = self.warnings.iter().map(ToString::to_string).collect();
        out += &list_section("Warnings", &warnings);
        out
    }

    /// The settings file as JSON (the same content as [`Self::settings_text`]).
    pub fn settings_json(&self) -> IoResult<String> {
        #[derive(Serialize)]
        struct SettingsFile<'a> {
            height_file: &'static str,
            image_size_px: u32,
            #[serde(flatten)]
            settings: &'a TempestariumSettings,
            sources: &'a [String],
            warnings: Vec<WarningEntry<'a>>,
        }
        #[derive(Serialize)]
        struct WarningEntry<'a> {
            #[serde(flatten)]
            warning: &'a ExportWarning,
            message: String,
        }
        let file = SettingsFile {
            height_file: HEIGHT_FILE_NAME,
            image_size_px: IMAGE_SIZE_PX,
            settings: &self.settings,
            sources: &self.notes,
            warnings: self
                .warnings
                .iter()
                .map(|w| WarningEntry {
                    warning: w,
                    message: w.to_string(),
                })
                .collect(),
        };
        serde_json::to_string_pretty(&file)
            .map(|s| s + "\n")
            .map_err(|e| IoError::Invalid(format!("cannot write the settings as JSON: {e}")))
    }
}

/// Builds the Tempestarium image and settings from a one-channel height field (row 0 south).
/// Non-finite heights count as the lowest finite height. Errors on an empty field, a field of
/// several channels, one without a finite height, or inputs that are not finite numbers.
pub fn export(height: &Field, inputs: &ExportInputs) -> IoResult<TempestariumExport> {
    check_inputs(inputs)?;
    let heights_m = fit_into_square(height)?;
    let (terrain_min_m, terrain_max_m) = finite_range(&heights_m)
        .ok_or_else(|| IoError::Invalid("the terrain has no finite height".into()))?;
    let settings = settings_for(terrain_min_m, terrain_max_m, inputs);
    let mapping = GreyMapping::new(&settings);
    let grey = heights_m.iter().map(|&h| mapping.grey(h)).collect();
    let warnings = warnings_for(&settings, inputs.world_height_span_m);
    Ok(TempestariumExport {
        grey,
        heights_m,
        settings,
        warnings,
        notes: inputs.notes.clone(),
    })
}

/// What Tempestarium makes of an image and the typed values, by [`read_as_tempestarium`].
#[derive(Clone, Debug, PartialEq)]
pub struct TempestariumReading {
    /// The luminance range of the image as a fraction of full white.
    pub range: f64,
    /// True when the range is under 2 % (Tempestarium refuses the image; the other fields are
    /// then empty).
    pub refused: bool,
    /// Fraction of pixels that are land.
    pub land_fraction: f64,
    /// Fraction of pixels that are water joined to the map edge.
    pub sea_fraction: f64,
    /// Fraction of pixels that are closed water (lakes).
    pub lake_fraction: f64,
    /// Height of each land pixel above the coast in metres, `None` for water; rows north first.
    pub land_height_m: Vec<Option<f64>>,
    /// The highest land height in metres (0 without land).
    pub peak_m: f64,
}

/// Reads a heightmap PNG of [`IMAGE_SIZE_PX`] square the way Tempestarium's "Your own world"
/// panel does (plan 5.1): luminance times alpha, normalised from the darkest to the lightest
/// pixel, refused below a 2 % range. A pixel whose normalised value is above
/// `sea_level_pct / 100` is land, with the height `(n - t) / (1 - t) x highest_peak_m`; water
/// joined to the map edge (4-neighbours) is sea, other water is a lake. Tempestarium also calls
/// a large closed water body sea; the plan gives no size for that, so this reader counts every
/// closed water body as a lake. The model's 200 x 200 grid is not formed: the fractions are per
/// image pixel. Only the square image of this export is read (no fitting of other sizes).
pub fn read_as_tempestarium(
    png: &[u8],
    sea_level_pct: f64,
    highest_peak_m: f64,
) -> IoResult<TempestariumReading> {
    let image = decode_png(png)?;
    if image.w != IMAGE_SIZE_PX || image.h != IMAGE_SIZE_PX {
        return Err(IoError::Invalid(format!(
            "the reader takes the {IMAGE_SIZE_PX} x {IMAGE_SIZE_PX} image of this export, not \
             {} x {}",
            image.w, image.h
        )));
    }
    let luminance: Vec<f64> = image
        .select(ChannelSel::LumaAlpha)?
        .into_iter()
        .map(f64::from)
        .collect();
    let (lo, hi) = finite_range(&luminance).unwrap_or((0.0, 0.0));
    let range = hi - lo;
    if range < MIN_RANGE_FRACTION {
        return Ok(TempestariumReading {
            range,
            refused: true,
            land_fraction: 0.0,
            sea_fraction: 0.0,
            lake_fraction: 0.0,
            land_height_m: Vec::new(),
            peak_m: 0.0,
        });
    }
    let threshold = sea_level_pct / 100.0;
    let land_height_m: Vec<Option<f64>> = luminance
        .iter()
        .map(|&v| {
            let n = (v - lo) / range;
            (n > threshold).then(|| (n - threshold) / (1.0 - threshold) * highest_peak_m)
        })
        .collect();
    let water: Vec<bool> = land_height_m.iter().map(Option::is_none).collect();
    let sea_px = count_edge_joined(&water, IMAGE_SIZE_PX as usize);
    let water_px = water.iter().filter(|&&w| w).count();
    let total = water.len() as f64;
    Ok(TempestariumReading {
        range,
        refused: false,
        land_fraction: (water.len() - water_px) as f64 / total,
        sea_fraction: sea_px as f64 / total,
        lake_fraction: (water_px - sea_px) as f64 / total,
        peak_m: land_height_m.iter().flatten().fold(0.0, |a, &b| a.max(b)),
        land_height_m,
    })
}

/// Area-weighted resampling of a `src_w x src_h` grid (rows in any order, kept) to
/// `dst_w x dst_h`: every output pixel is the mean of the source over its footprint, with
/// partly covered source pixels weighted by their covered fraction. Separable: rows first,
/// then columns. Errors when a size is zero or `src` has the wrong length.
pub fn area_resample(
    src: &[f64],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> IoResult<Vec<f64>> {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 || src.len() != src_w * src_h {
        return Err(IoError::Invalid(format!(
            "area resample of {src_w} x {src_h} ({} values) to {dst_w} x {dst_h}",
            src.len()
        )));
    }
    let across = footprints(src_w, dst_w);
    let down = footprints(src_h, dst_h);
    let rows: Vec<f64> = src
        .chunks_exact(src_w)
        .flat_map(|row| across.iter().map(move |fp| fp.mean(|i| row[i])))
        .collect();
    let mut out = vec![0.0; dst_w * dst_h];
    for (y, fp) in down.iter().enumerate() {
        for x in 0..dst_w {
            out[y * dst_w + x] = fp.mean(|i| rows[i * dst_w + x]);
        }
    }
    Ok(out)
}

/// Refuses inputs that are not finite: a NaN or infinite sea level, width or latitude would
/// give values to type such as "NaN %" and an image that does not show the terrain.
fn check_inputs(inputs: &ExportInputs) -> IoResult<()> {
    let values = [
        ("sea level", inputs.sea_level_m),
        ("world width", inputs.world_width_km),
        ("latitude", inputs.latitude_deg),
        ("world height range", inputs.world_height_span_m),
    ];
    match values.iter().find(|(_, v)| !v.is_finite()) {
        Some((name, v)) => Err(IoError::Invalid(format!(
            "the {name} must be a finite number, not {v}"
        ))),
        None => Ok(()),
    }
}

/// One line of the settings text: label, typed value, exact value, clamping.
fn value_line(label: &str, v: &TypedValue, unit: &str) -> String {
    let clamp = if v.clamped {
        format!("; clamped to Tempestarium's range {} to {}", v.min, v.max)
    } else {
        String::new()
    };
    format!(
        "{label:<15}{} {unit}   (exact {:.3}{clamp})\n",
        v.typed, v.exact
    )
}

/// A titled list for the settings text, or "none".
fn list_section(title: &str, lines: &[String]) -> String {
    let mut out = format!("\n{title}:\n");
    if lines.is_empty() {
        out += "- none\n";
    }
    for l in lines {
        out += &format!("- {l}\n");
    }
    out
}

/// `v` rounded to `decimals` decimal places.
fn round_to(v: f64, decimals: i32) -> f64 {
    let scale = (0..decimals).fold(1.0, |s, _| s * 10.0);
    (v * scale).round() / scale
}

/// The finite min and max of `values`, `None` when there is none.
fn finite_range(values: &[f64]) -> Option<(f64, f64)> {
    values
        .iter()
        .filter(|v| v.is_finite())
        .fold(None, |acc, &v| match acc {
            None => Some((v, v)),
            Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
        })
}

/// The height field fitted into the [`IMAGE_SIZE_PX`] square by area filter, rows north first;
/// a non-square world is centred and the rest filled with its lowest height (open sea).
fn fit_into_square(height: &Field) -> IoResult<Vec<f64>> {
    if height.channels != 1 || height.w() == 0 || height.h() == 0 {
        return Err(IoError::Invalid(format!(
            "the Tempestarium export takes a one-channel height field, not {} x {} with {} \
             channels",
            height.w(),
            height.h(),
            height.channels
        )));
    }
    let (w, h) = (height.w() as usize, height.h() as usize);
    let raw: Vec<f64> = (0..h)
        .rev()
        .flat_map(|y| height.row(y as u32).iter().map(|&v| f64::from(v)))
        .collect();
    let (lowest, _) = finite_range(&raw)
        .ok_or_else(|| IoError::Invalid("the terrain has no finite height".into()))?;
    let src: Vec<f64> = raw
        .into_iter()
        .map(|v| if v.is_finite() { v } else { lowest })
        .collect();
    let size = IMAGE_SIZE_PX as usize;
    let long = w.max(h) as f64;
    let content_w = ((size as f64 * w as f64 / long).round() as usize).clamp(1, size);
    let content_h = ((size as f64 * h as f64 / long).round() as usize).clamp(1, size);
    let content = area_resample(&src, w, h, content_w, content_h)?;
    let mut square = vec![lowest; size * size];
    let (x0, y0) = ((size - content_w) / 2, (size - content_h) / 2);
    for (row, dst) in content
        .chunks_exact(content_w)
        .zip(square.chunks_exact_mut(size).skip(y0))
    {
        dst[x0..x0 + content_w].copy_from_slice(row);
    }
    Ok(square)
}

/// The source pixels under one output pixel with their covered widths.
struct Footprint {
    first: usize,
    weights: Vec<f64>,
}

impl Footprint {
    /// The weighted mean of `value(i)` over the footprint.
    fn mean(&self, value: impl Fn(usize) -> f64) -> f64 {
        let (sum, total) = self
            .weights
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(s, t), (k, &wt)| {
                (s + wt * value(self.first + k), t + wt)
            });
        sum / total
    }
}

/// The footprints of `dst` output pixels over `src` source pixels along one axis.
fn footprints(src: usize, dst: usize) -> Vec<Footprint> {
    let scale = src as f64 / dst as f64;
    (0..dst)
        .map(|d| {
            let (start, end) = (d as f64 * scale, (d + 1) as f64 * scale);
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(src).max(first + 1);
            let weights = (first..last)
                .map(|i| (end.min((i + 1) as f64) - start.max(i as f64)).max(0.0))
                .collect();
            Footprint { first, weights }
        })
        .collect()
}

/// The values to type for a terrain of `min..max` metres and the inputs.
fn settings_for(min: f64, max: f64, inputs: &ExportInputs) -> TempestariumSettings {
    let range = max - min;
    let sea_exact_pct = if range > 0.0 {
        100.0 * (inputs.sea_level_m - min) / range
    } else {
        0.0
    };
    let sea_level_pct = TypedValue::new(sea_exact_pct, 0, SEA_LEVEL_PCT_RANGE);
    TempestariumSettings {
        sea_level_pct,
        highest_peak_m: TypedValue::new(max - inputs.sea_level_m, 0, HIGHEST_PEAK_M_RANGE),
        world_width_km: TypedValue::new(inputs.world_width_km, 0, WORLD_WIDTH_KM_RANGE),
        latitude_deg: TypedValue::new(inputs.latitude_deg, LATITUDE_DECIMALS, LATITUDE_DEG_RANGE),
        terrain_min_m: min,
        terrain_max_m: max,
        sea_level_m: inputs.sea_level_m,
        coast_grey: GREY_MAX * sea_level_pct.typed / 100.0,
    }
}

/// The warnings of plan 5.1 for `s`.
fn warnings_for(s: &TempestariumSettings, world_height_span_m: f64) -> Vec<ExportWarning> {
    let mut out = Vec::new();
    let width = &s.world_width_km;
    if width.clamped {
        out.push(ExportWarning::WorldWidth {
            km: width.exact,
            typed_km: width.typed,
        });
    }
    if s.sea_level_pct.clamped {
        out.push(ExportWarning::SeaLevel {
            pct: s.sea_level_pct.exact,
            typed_pct: s.sea_level_pct.typed,
        });
    }
    if s.highest_peak_m.clamped {
        out.push(ExportWarning::HighestPeak {
            m: s.highest_peak_m.exact,
            typed_m: s.highest_peak_m.typed,
        });
    }
    let range_m = s.terrain_max_m - s.terrain_min_m;
    let fraction = if world_height_span_m > 0.0 {
        range_m / world_height_span_m
    } else {
        0.0
    };
    if range_m <= 0.0 || fraction < MIN_RANGE_FRACTION {
        out.push(ExportWarning::TerrainRange { range_m, fraction });
    }
    if s.latitude_deg.clamped {
        out.push(ExportWarning::Latitude {
            deg: s.latitude_deg.exact,
            typed_deg: s.latitude_deg.typed,
        });
    }
    out
}

/// Heights to grey values: lowest to 0, coast to the coast grey, highest to 255, linear on each
/// side (see the module docs).
struct GreyMapping {
    min: f64,
    coast_m: f64,
    max: f64,
    coast_grey: f64,
}

impl GreyMapping {
    fn new(s: &TempestariumSettings) -> Self {
        let (min, max) = (s.terrain_min_m, s.terrain_max_m);
        // A clamped sea level cannot keep the coast: the coast Tempestarium will draw is the
        // typed percentage of the range, which makes the mapping linear.
        let coast_m = if s.sea_level_pct.clamped {
            min + (max - min) * s.sea_level_pct.typed / 100.0
        } else {
            s.sea_level_m
        };
        Self {
            min,
            coast_m,
            max,
            coast_grey: s.coast_grey,
        }
    }

    fn grey(&self, h: f64) -> u8 {
        if self.max <= self.min {
            return 0;
        }
        let g = if h <= self.coast_m {
            self.coast_grey * (h - self.min) / (self.coast_m - self.min)
        } else {
            self.coast_grey
                + (GREY_MAX - self.coast_grey) * (h - self.coast_m) / (self.max - self.coast_m)
        };
        g.round().clamp(0.0, GREY_MAX) as u8
    }
}

/// The number of `true` cells of a `width`-wide grid joined to its edge through 4-neighbours.
fn count_edge_joined(cells: &[bool], width: usize) -> usize {
    let height = cells.len() / width;
    let mut seen = vec![false; cells.len()];
    let mut stack: Vec<usize> = (0..cells.len())
        .filter(|&i| {
            let (x, y) = (i % width, i / width);
            cells[i] && (x == 0 || y == 0 || x + 1 == width || y + 1 == height)
        })
        .collect();
    for &i in &stack {
        seen[i] = true;
    }
    let mut count = 0;
    while let Some(i) = stack.pop() {
        count += 1;
        let (x, y) = (i % width, i / width);
        let neighbours = [
            (x > 0).then(|| i - 1),
            (x + 1 < width).then(|| i + 1),
            (y > 0).then(|| i - width),
            (y + 1 < height).then(|| i + width),
        ];
        for n in neighbours.into_iter().flatten() {
            if cells[n] && !seen[n] {
                seen[n] = true;
                stack.push(n);
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_resample_halves_by_averaging_pairs() {
        let src = [1.0, 3.0, 5.0, 7.0, 1.0, 3.0, 5.0, 7.0];
        let out = area_resample(&src, 4, 2, 2, 1).unwrap();
        assert_eq!(out, vec![2.0, 6.0]);
    }

    #[test]
    fn area_resample_weights_partly_covered_pixels() {
        // 3 -> 2: output 0 covers pixel 0 and half of pixel 1.
        let out = area_resample(&[0.0, 3.0, 6.0], 3, 1, 2, 1).unwrap();
        assert!((out[0] - 1.0).abs() < 1e-12 && (out[1] - 5.0).abs() < 1e-12);
    }

    #[test]
    fn area_resample_keeps_the_mean() {
        let src: Vec<f64> = (0..35).map(|i| (i * 7 % 11) as f64).collect();
        let out = area_resample(&src, 7, 5, 3, 2).unwrap();
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        // equal-area footprints (7/3 x 5/2 each) keep the mean exactly
        assert!((mean(&src) - mean(&out)).abs() < 1e-9);
    }

    #[test]
    fn area_resample_refuses_bad_sizes() {
        assert!(area_resample(&[1.0], 1, 1, 0, 1).is_err());
        assert!(area_resample(&[1.0, 2.0], 1, 1, 1, 1).is_err());
    }

    #[test]
    fn typed_value_rounds_then_clamps() {
        let v = TypedValue::new(0.4, 0, SEA_LEVEL_PCT_RANGE);
        assert_eq!((v.typed, v.clamped), (1.0, true));
        let v = TypedValue::new(36.6, 0, SEA_LEVEL_PCT_RANGE);
        assert_eq!((v.typed, v.clamped), (37.0, false));
        let v = TypedValue::new(-71.26, 1, LATITUDE_DEG_RANGE);
        assert_eq!((v.typed, v.clamped), (-70.0, true));
    }

    #[test]
    fn edge_joined_water_is_sea_and_closed_water_is_a_lake() {
        // a 5 x 5 grid: water on the left edge and one closed pool in the middle
        let mut cells = vec![false; 25];
        for y in 0..5 {
            cells[y * 5] = true;
        }
        cells[12] = true;
        assert_eq!(count_edge_joined(&cells, 5), 5);
    }
}
