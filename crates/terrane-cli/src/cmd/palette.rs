//! `terrane palette extract`: palettes from the user's own pictures (plan 3.21, plan 5 "CLI").
//!
//! ```text
//! terrane palette extract <image>... [--out DIR] [--colors N] [--method kmeans|quantiles]
//!                                    [--seed N] [--name NAME]
//! ```
//!
//! Each image (PNG, JPEG, WebP, TIFF, EXR) becomes one palette file `<stem>.tpal.json` (a
//! repeated stem gets `-2`, `-3`, ...) in `--out` (default: the current folder): the colours of the picture clustered in Oklab, either
//! by k-means++ (`kmeans`, default; Arthur and Vassilvitskii, "k-means++: the advantages of
//! careful seeding", 2007) or as the mean colours of equal-count lightness bands (`quantiles`),
//! sorted darkest first, with a gradient through them (terrane-color's
//! [`extract_palette`]). Pixels with alpha 0 are left out; 8- and 16-bit images are decoded from
//! sRGB, float images are read as linear. The palette's id is `extracted.<stem>`, its name the
//! file stem (or `--name`), its tag `extracted`. The same image and options give the same file.
//! The JSON summary on stdout lists each file with its number of colours.
//!
//! Owner: N20.

use crate::{CliError, emit};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use terrane_color::kmeans::{
    ExtractMethod, KMeansOpts, MAX_CLUSTERS, extract_palette, pixels_to_oklab,
};
use terrane_color::oklab::{Rgba, srgb_decode};
use terrane_color::palette::{Palette, TPAL_EXTENSION, write_tpal};
use terrane_core::io::image_in::{RasterImage, read_image};

/// Default number of colours.
pub const DEFAULT_COLORS: usize = 6;

/// `terrane palette extract`.
#[derive(Args, Debug)]
pub struct ExtractArgs {
    /// Image files.
    #[arg(required = true)]
    pub images: Vec<PathBuf>,
    /// Folder for the `.tpal.json` files (created if needed). Default: the current folder.
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Colours per palette.
    #[arg(long, default_value_t = DEFAULT_COLORS, value_parser = parse_colors)]
    pub colors: usize,
    /// How the colours are found.
    #[arg(long, value_enum, default_value_t = MethodArg::Kmeans)]
    pub method: MethodArg,
    /// Seed of the k-means++ start.
    #[arg(long, default_value_t = 0)]
    pub seed: u64,
    /// Palette name (default: the file stem). With several images, the stem is appended.
    #[arg(long)]
    pub name: Option<String>,
}

/// `--method`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum MethodArg {
    Kmeans,
    Quantiles,
}

/// `--colors` value parser: 1 ... [`MAX_CLUSTERS`].
fn parse_colors(s: &str) -> Result<usize, String> {
    match s.parse::<usize>() {
        Ok(n) if (1..=MAX_CLUSTERS).contains(&n) => Ok(n),
        _ => Err(format!("use a number of colours from 1 to {MAX_CLUSTERS}")),
    }
}

/// Runs `terrane palette extract`: prints the JSON summary.
pub fn main(a: &ExtractArgs) -> Result<(), CliError> {
    let summary = run(a)?;
    emit(&format!("{summary}\n"))
}

/// Extracts one palette per image and writes the files; returns the summary.
pub fn run(a: &ExtractArgs) -> Result<Value, CliError> {
    let out = a.out.clone().unwrap_or_else(|| PathBuf::from("."));
    std::fs::create_dir_all(&out)
        .map_err(|e| CliError::Failed(format!("{}: {e}", out.display())))?;
    let method = match a.method {
        MethodArg::Kmeans => ExtractMethod::KMeans(KMeansOpts {
            k: a.colors,
            seed: a.seed,
            ..KMeansOpts::default()
        }),
        MethodArg::Quantiles => ExtractMethod::Quantiles(a.colors),
    };
    let mut files = Vec::new();
    let mut seen = std::collections::BTreeMap::new();
    for img in &a.images {
        let stem = unique_stem(&mut seen, file_stem(img)?);
        let name = palette_name(a.name.as_deref(), &stem, a.images.len());
        let palette = palette_of(img, &stem, &name, method)?;
        let path = out.join(format!("{stem}{TPAL_EXTENSION}"));
        write_tpal(&path, std::slice::from_ref(&palette))
            .map_err(|e| CliError::Failed(format!("{}: {e}", path.display())))?;
        files.push(json!({
            "image": img.display().to_string(),
            "file": path.display().to_string(),
            "id": palette.id,
            "colors": palette.swatches.len(),
        }));
    }
    Ok(json!({ "palettes": files }))
}

/// The file name without `.png`, `.jpg`, ... (usage error for a path without a name).
fn file_stem(p: &Path) -> Result<String, CliError> {
    p.file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .ok_or_else(|| CliError::Usage(format!("{}: not an image file name", p.display())))
}

/// `stem`, or `stem-2`, `stem-3`, ... when an earlier image of this run had the same stem (two
/// files of the same name in different folders do not overwrite each other's palette).
fn unique_stem(seen: &mut std::collections::BTreeMap<String, u32>, stem: String) -> String {
    let n = seen.entry(stem.clone()).or_insert(0);
    *n += 1;
    if *n == 1 { stem } else { format!("{stem}-{n}") }
}

/// The palette's name: `--name` (with the stem when there are several images) or the stem.
fn palette_name(given: Option<&str>, stem: &str, images: usize) -> String {
    match given {
        Some(n) if images > 1 => format!("{n} {stem}"),
        Some(n) => n.to_string(),
        None => stem.to_string(),
    }
}

/// The palette of one image file.
fn palette_of(
    path: &Path,
    stem: &str,
    name: &str,
    method: ExtractMethod,
) -> Result<Palette, CliError> {
    let image =
        read_image(path).map_err(|e| CliError::Failed(format!("{}: {e}", path.display())))?;
    let samples = pixels_to_oklab(&linear_pixels(&image));
    if samples.is_empty() {
        return Err(CliError::Failed(format!(
            "{}: no visible pixels",
            path.display()
        )));
    }
    extract_palette(&format!("extracted.{stem}"), name, &samples, method)
        .map_err(|e| CliError::Failed(format!("{}: {e}", path.display())))
}

/// The pixels of an image as linear RGBA (grey images give grey colours; alpha 1 without an
/// alpha channel).
pub fn linear_pixels(im: &RasterImage) -> Vec<Rgba> {
    let ch = im.channels.max(1) as usize;
    let decode = |v: f32| if im.srgb { srgb_decode(v) } else { v };
    im.data
        .chunks_exact(ch)
        .map(|px| {
            let (rgb, a) = match ch {
                1 => ([px[0]; 3], 1.0),
                2 => ([px[0]; 3], px[1]),
                3 => ([px[0], px[1], px[2]], 1.0),
                _ => ([px[0], px[1], px[2]], px[3]),
            };
            let [r, g, b] = rgb.map(decode);
            Rgba::new(r, g, b, a)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::Cli;
    use clap::Parser;
    use terrane_color::palette::read_tpal;
    use terrane_core::io::image_out::write_png_rgba8;

    fn args(v: &[&str]) -> ExtractArgs {
        match Cli::try_parse_from(v).unwrap().command {
            crate::Command::Palette(crate::PaletteCommand::Extract(a)) => a,
            other => panic!("{other:?}"),
        }
    }

    /// A 16 x 16 picture: dark green left half, sand right half, one clear pixel.
    fn picture(path: &Path) {
        let mut px = Vec::new();
        for y in 0..16 {
            for x in 0..16 {
                let c = if x < 8 {
                    [40, 70, 30, 255]
                } else {
                    [210, 190, 140, 255]
                };
                px.extend(if x == 0 && y == 0 { [255, 0, 0, 0] } else { c });
            }
        }
        let f = std::fs::File::create(path).unwrap();
        write_png_rgba8(f, 16, 16, &px).unwrap();
    }

    #[test]
    fn extracts_palette_files() {
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("valley.png");
        picture(&img);
        let out = dir.path().join("pal");
        let a = args(&[
            "terrane",
            "palette",
            "extract",
            img.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--colors",
            "2",
        ]);
        let v = run(&a).unwrap();
        assert_eq!(v["palettes"][0]["colors"], 2);
        let file = out.join("valley.tpal.json");
        let p = read_tpal(&file).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].id, "extracted.valley");
        assert_eq!(p[0].name, "valley");
        // Darkest first: the green, then the sand; the clear red pixel is left out.
        let s: Vec<[u8; 4]> = p[0].swatches.iter().map(|s| s.color.to_srgb8()).collect();
        assert!(s[0][1] < 90 && s[1][0] > 190, "{s:?}");
        // Same image and options: the same file.
        let before = std::fs::read(&file).unwrap();
        run(&a).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let q = args(&[
            "terrane",
            "palette",
            "extract",
            img.to_str().unwrap(),
            "--out",
            out.to_str().unwrap(),
            "--method",
            "quantiles",
            "--name",
            "Valley",
        ]);
        run(&q).unwrap();
        assert_eq!(read_tpal(&file).unwrap()[0].name, "Valley");
    }

    #[test]
    fn bad_inputs_are_errors() {
        assert!(
            Cli::try_parse_from(["terrane", "palette", "extract", "a.png", "--colors", "0"])
                .is_err()
        );
        assert!(Cli::try_parse_from(["terrane", "palette", "extract"]).is_err());
        let a = args(&["terrane", "palette", "extract", "/nonexistent/x.png"]);
        assert!(run(&a).is_err());
        assert_eq!(palette_name(Some("N"), "a", 2), "N a");
        assert_eq!(palette_name(None, "a", 2), "a");
        let mut seen = std::collections::BTreeMap::new();
        let stems: Vec<String> = ["a", "b", "a"]
            .iter()
            .map(|s| unique_stem(&mut seen, s.to_string()))
            .collect();
        assert_eq!(stems, ["a", "b", "a-2"]);
        let grey = RasterImage {
            w: 1,
            h: 1,
            channels: 1,
            sample: terrane_core::io::image_in::SampleType::U8,
            srgb: false,
            data: vec![0.5],
        };
        assert_eq!(linear_pixels(&grey)[0], Rgba::new(0.5, 0.5, 0.5, 1.0));
    }
}
